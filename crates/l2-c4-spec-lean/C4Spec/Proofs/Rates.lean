import C4Spec.Rates

set_option linter.unusedVariables false
set_option linter.deprecated false
set_option linter.unusedSimpArgs false

namespace C4Spec.Proofs.Rates

open C4Spec.Rates

/-! Clean-room proofs for the C4 rate-profile and preset-normalization rules.
    Every theorem is audited in `C4Spec/CheckAxioms.lean`. -/

-- Named `[General]` rate configurations used by the known-value theorems.
def cfgDefault : GeneralRates := {}

def cfgX10 : GeneralRates := { progressionPreset := some "x10" }

def cfgX50 : GeneralRates := { progressionPreset := some "x50" }

def cfgAllOverrides : GeneralRates := {
  progressionPreset := some "x50", expRate := .value 2, spRate := .value 3,
  adenaRate := .value 4, dropChanceRate := .value 5, epicDropChanceRate := .value 6,
  spoilRate := .value 7, questRewardRate := .value 8, questAdenaRate := .value 9,
  questExpRate := .value 10, questSpRate := .value 11 }

def cfgZeroRates : GeneralRates := {
  progressionPreset := some "x10", expRate := .value 0, adenaRate := .value 0,
  questRewardRate := .value 0, questAdenaRate := .value 0 }

def cfgInvalidRates : GeneralRates := {
  progressionPreset := some "x10", expRate := .value (-1), spRate := .invalid,
  adenaRate := .absent, dropChanceRate := .invalid, epicDropChanceRate := .value (-5),
  spoilRate := .invalid, questRewardRate := .value (-2), questAdenaRate := .invalid,
  questExpRate := .absent, questSpRate := .value (-3) }

-- Preset normalization table (the 18 oracle-vector inputs).
theorem normalizePreset_known_values :
    normalizePreset "x1" = .x1 ∧ normalizePreset "x10" = .x10 ∧
    normalizePreset "x50" = .x50 ∧ normalizePreset " X10 " = .x10 ∧
    normalizePreset "X50" = .x50 ∧ normalizePreset "x2" = .x1 ∧
    normalizePreset "x5" = .x1 ∧ normalizePreset "x0" = .x1 ∧
    normalizePreset "x-1" = .x1 ∧ normalizePreset "x" = .x1 ∧
    normalizePreset "" = .x1 ∧ normalizePreset "banana" = .x1 ∧
    normalizePreset "xNaN" = .x1 ∧ normalizePreset "xInfinity" = .x1 ∧
    normalizePreset "x1e1" = .x1 ∧ normalizePreset "x10.0" = .x1 ∧
    normalizePreset "x01" = .x1 ∧ normalizePreset "x 10" = .x1 := by
  decide

theorem jsPresetMultiplier_known_values :
    jsPresetMultiplier "x1" = 1 ∧ jsPresetMultiplier "x10" = 10 ∧
    jsPresetMultiplier "x50" = 50 ∧ jsPresetMultiplier " X10 " = 10 ∧
    jsPresetMultiplier "X50" = 50 ∧ jsPresetMultiplier "x2" = 1 ∧
    jsPresetMultiplier "x5" = 1 ∧ jsPresetMultiplier "x0" = 1 ∧
    jsPresetMultiplier "x-1" = 1 ∧ jsPresetMultiplier "x" = 1 ∧
    jsPresetMultiplier "" = 1 ∧ jsPresetMultiplier "banana" = 1 ∧
    jsPresetMultiplier "xNaN" = 1 ∧ jsPresetMultiplier "xInfinity" = 1 ∧
    jsPresetMultiplier "x1e1" = 1 ∧ jsPresetMultiplier "x10.0" = 1 ∧
    jsPresetMultiplier "x01" = 1 ∧ jsPresetMultiplier "x 10" = 1 := by
  decide

/-- Every accepted preset is one of the three table keys. -/
theorem normalizePreset_mem (raw : String) :
    normalizePreset raw = .x1 ∨ normalizePreset raw = .x10 ∨
      normalizePreset raw = .x50 := by
  unfold normalizePreset
  cases parsePresetKey (normalizePresetKey raw) with
  | none => simp
  | some p => cases p <;> simp

/-- The JavaScript preset multiplier is always 1, 10 or 50. -/
theorem jsPresetMultiplier_mem (raw : String) :
    jsPresetMultiplier raw = 1 ∨ jsPresetMultiplier raw = 10 ∨
      jsPresetMultiplier raw = 50 := by
  unfold jsPresetMultiplier
  rcases normalizePreset_mem raw with h | h | h
  · rw [h]; exact Or.inl rfl
  · rw [h]; exact Or.inr (Or.inl rfl)
  · rw [h]; exact Or.inr (Or.inr rfl)

/-- Canonical keys normalize to themselves. -/
theorem normalizePreset_key_roundtrip (p : Preset) :
    normalizePreset p.key = p := by
  cases p <;> decide

-- Native G-07 preset parser (abstract suffix parse).

/-- A representative suffix parser agreeing with Rust `f64::parse` on the
oracle-vector literals (non-finite values are `none`). -/
def testPresetParse : String → Option Rat
  | "1" => some 1
  | "10" => some 10
  | "50" => some 50
  | "2" => some 2
  | "5" => some 5
  | "1e1" => some 10
  | "10.0" => some 10
  | "01" => some 1
  | _ => none

/-- Native preset parser fallback when the normalized key has no `x` prefix. -/
theorem nativePresetMultiplierFromKey_non_x (key : String) (parse : String → Option Rat)
    (h : key.toList = [] ∨ ∃ c rest, key.toList = c :: rest ∧ c ≠ 'x') :
    nativePresetMultiplierFromKey key parse = 1 := by
  unfold nativePresetMultiplierFromKey
  rcases h with h | ⟨c, rest, h, hc⟩
  · rw [h]
  · rw [h]; simp [hc]

/-- Native preset parser fallback when the suffix is not a finite number. -/
theorem nativePresetMultiplierFromKey_x_none (key : String) (rest : List Char)
    (parse : String → Option Rat) (hk : key.toList = 'x' :: rest)
    (h : parse (String.ofList rest) = none) :
    nativePresetMultiplierFromKey key parse = 1 := by
  unfold nativePresetMultiplierFromKey
  rw [hk]; simp [h]

/-- Native preset parser fallback when the parsed suffix is non-positive. -/
theorem nativePresetMultiplierFromKey_x_nonpos (key : String) (rest : List Char)
    (parse : String → Option Rat) (v : Rat) (hk : key.toList = 'x' :: rest)
    (h : parse (String.ofList rest) = some v) (hv : v ≤ 0) :
    nativePresetMultiplierFromKey key parse = 1 := by
  unfold nativePresetMultiplierFromKey
  rw [hk]
  have hnot : ¬ 0 < v := by grind
  simp [h, hnot]

/-- Native preset parser accepts a positive finite `x<number>` suffix. -/
theorem nativePresetMultiplierFromKey_x_pos (key : String) (rest : List Char)
    (parse : String → Option Rat) (v : Rat) (hk : key.toList = 'x' :: rest)
    (h : parse (String.ofList rest) = some v) (hv : 0 < v) :
    nativePresetMultiplierFromKey key parse = v := by
  unfold nativePresetMultiplierFromKey
  rw [hk]; simp [h, hv]

theorem nativePresetMultiplier_known_standard :
    nativePresetMultiplier "x1" testPresetParse = 1 ∧
    nativePresetMultiplier "x10" testPresetParse = 10 ∧
    nativePresetMultiplier "x50" testPresetParse = 50 ∧
    nativePresetMultiplier " X10 " testPresetParse = 10 ∧
    nativePresetMultiplier "X50" testPresetParse = 50 ∧
    nativePresetMultiplier "x0" testPresetParse = 1 ∧
    nativePresetMultiplier "x-1" testPresetParse = 1 ∧
    nativePresetMultiplier "x" testPresetParse = 1 ∧
    nativePresetMultiplier "" testPresetParse = 1 ∧
    nativePresetMultiplier "banana" testPresetParse = 1 ∧
    nativePresetMultiplier "xNaN" testPresetParse = 1 ∧
    nativePresetMultiplier "xInfinity" testPresetParse = 1 ∧
    nativePresetMultiplier "x 10" testPresetParse = 1 ∧
    nativePresetMultiplier "x01" testPresetParse = 1 := by
  decide

/-- G-07 documented native QA extension: non-standard `xN` presets are
accepted by the native parser even though the JS reference falls back to `x1`. -/
theorem nativePresetMultiplier_g07_extension :
    jsPresetMultiplier "x2" = 1 ∧ nativePresetMultiplier "x2" testPresetParse = 2 ∧
    jsPresetMultiplier "x5" = 1 ∧ nativePresetMultiplier "x5" testPresetParse = 5 ∧
    jsPresetMultiplier "x1e1" = 1 ∧ nativePresetMultiplier "x1e1" testPresetParse = 10 ∧
    jsPresetMultiplier "x10.0" = 1 ∧ nativePresetMultiplier "x10.0" testPresetParse = 10 := by
  decide

/-- Native and JS multipliers agree on every standard/fallback vector key. -/
theorem nativePresetMultiplier_agrees_standard :
    nativePresetMultiplier "x1" testPresetParse = (jsPresetMultiplier "x1" : Rat) ∧
    nativePresetMultiplier "x10" testPresetParse = (jsPresetMultiplier "x10" : Rat) ∧
    nativePresetMultiplier "x50" testPresetParse = (jsPresetMultiplier "x50" : Rat) ∧
    nativePresetMultiplier " X10 " testPresetParse = (jsPresetMultiplier " X10 " : Rat) ∧
    nativePresetMultiplier "X50" testPresetParse = (jsPresetMultiplier "X50" : Rat) ∧
    nativePresetMultiplier "x0" testPresetParse = (jsPresetMultiplier "x0" : Rat) ∧
    nativePresetMultiplier "x-1" testPresetParse = (jsPresetMultiplier "x-1" : Rat) ∧
    nativePresetMultiplier "x" testPresetParse = (jsPresetMultiplier "x" : Rat) ∧
    nativePresetMultiplier "" testPresetParse = (jsPresetMultiplier "" : Rat) ∧
    nativePresetMultiplier "banana" testPresetParse = (jsPresetMultiplier "banana" : Rat) ∧
    nativePresetMultiplier "xNaN" testPresetParse = (jsPresetMultiplier "xNaN" : Rat) ∧
    nativePresetMultiplier "xInfinity" testPresetParse = (jsPresetMultiplier "xInfinity" : Rat) ∧
    nativePresetMultiplier "x 10" testPresetParse = (jsPresetMultiplier "x 10" : Rat) := by
  decide

-- Config scalar helpers.

theorem numberOr_absent (fallback : Rat) : numberOr .absent fallback = fallback := rfl

theorem numberOr_invalid (fallback : Rat) : numberOr .invalid fallback = fallback := rfl

theorem numberOr_zero (fallback : Rat) : numberOr (.value 0) fallback = 0 := by
  unfold numberOr; simp

theorem numberOr_value_nonneg {v fallback : Rat} (h : 0 ≤ v) :
    numberOr (.value v) fallback = v := by
  unfold numberOr; simp [h]

theorem numberOr_value_neg {v fallback : Rat} (h : ¬ 0 ≤ v) :
    numberOr (.value v) fallback = fallback := by
  unfold numberOr; simp [h]

theorem numberOr_nonneg (v : ConfigValue) {fallback : Rat} (hf : 0 ≤ fallback) :
    0 ≤ numberOr v fallback := by
  cases v with
  | absent => exact hf
  | invalid => exact hf
  | value x =>
      by_cases hx : 0 ≤ x
      · rw [numberOr_value_nonneg hx]; exact hx
      · rw [numberOr_value_neg hx]; exact hf

theorem config_orElse_absent (b : ConfigValue) :
    ConfigValue.orElse .absent b = b := rfl

theorem numberOr_orElse_absent_right (a : ConfigValue) (fallback : Rat) :
    numberOr (ConfigValue.orElse a .absent) fallback = numberOr a fallback := by
  cases a <;> rfl

-- Profile composition.

@[simp] theorem normalizePreset_empty : normalizePreset "" = .x1 := by decide
@[simp] theorem normalizePreset_x1 : normalizePreset "x1" = .x1 := by decide
@[simp] theorem normalizePreset_x10 : normalizePreset "x10" = .x10 := by decide
@[simp] theorem normalizePreset_x50 : normalizePreset "x50" = .x50 := by decide
@[simp] theorem normalizePreset_ws_x10 : normalizePreset " X10 " = .x10 := by decide
@[simp] theorem normalizePreset_ws_x50 : normalizePreset " X50 " = .x50 := by decide
@[simp] theorem preset_multiplier_x1 : Preset.multiplier .x1 = 1 := rfl
@[simp] theorem preset_multiplier_x10 : Preset.multiplier .x10 = 10 := rfl
@[simp] theorem preset_multiplier_x50 : Preset.multiplier .x50 = 50 := rfl
@[simp] theorem preset_key_x1 : Preset.key .x1 = "x1" := rfl
@[simp] theorem preset_key_x10 : Preset.key .x10 = "x10" := rfl
@[simp] theorem preset_key_x50 : Preset.key .x50 = "x50" := rfl

/-- Full functional composition of the profile: preset-scaled fields, the
`sp`/`spoil`/quest `??` fallbacks, the preset-independent epic rate and the
fixed `questDrop = 1`. -/
theorem buildProfile_composition (envPreset : Option String) (g : GeneralRates) :
    let p := normalizePreset (presetInput envPreset g.progressionPreset)
    let m : Rat := (p.multiplier : Rat)
    (buildProfile envPreset g).preset = p.key ∧
    (buildProfile envPreset g).multiplier = p.multiplier ∧
    (buildProfile envPreset g).exp = numberOr g.expRate 1 * m ∧
    (buildProfile envPreset g).sp = numberOr (ConfigValue.orElse g.spRate g.expRate) 1 * m ∧
    (buildProfile envPreset g).adena = numberOr g.adenaRate 1 * m ∧
    (buildProfile envPreset g).drop = numberOr g.dropChanceRate 1 * m ∧
    (buildProfile envPreset g).epicDrop = numberOr g.epicDropChanceRate 1 ∧
    (buildProfile envPreset g).spoil =
      numberOr (ConfigValue.orElse g.spoilRate g.dropChanceRate) 1 * m ∧
    (buildProfile envPreset g).questDrop = 1 ∧
    (buildProfile envPreset g).questReward = numberOr g.questRewardRate 1 * m ∧
    (buildProfile envPreset g).questAdena =
      numberOr (ConfigValue.orElse g.questAdenaRate g.questRewardRate) 1 * m ∧
    (buildProfile envPreset g).questExp =
      numberOr (ConfigValue.orElse g.questExpRate g.questRewardRate) 1 * m ∧
    (buildProfile envPreset g).questSp =
      numberOr (ConfigValue.orElse g.questSpRate g.questRewardRate) 1 * m := by
  simp [buildProfile]

/-- `epicDrop` is independent of the preset and the environment override. -/
theorem buildProfile_epicDrop_eq (envPreset : Option String) (g : GeneralRates) :
    (buildProfile envPreset g).epicDrop = numberOr g.epicDropChanceRate 1 := rfl

theorem buildProfile_questDrop_eq (envPreset : Option String) (g : GeneralRates) :
    (buildProfile envPreset g).questDrop = 1 := rfl

/-- Changing only the preset (configured or environment) leaves `epicDrop`
unchanged; an explicit epic rate is never preset-scaled. -/
theorem buildProfile_epicDrop_independent :
    (buildProfile none cfgX10).epicDrop = 1 ∧
    (buildProfile none ({ cfgX50 with epicDropChanceRate := .value 2 })).epicDrop = 2 ∧
    (buildProfile none cfgX50).epicDrop = 1 := by
  simp +decide [buildProfile, numberOr, cfgX10, cfgX50]
  all_goals grind

theorem buildProfile_default_known :
    (buildProfile none cfgDefault).preset = "x1" ∧
    (buildProfile none cfgDefault).multiplier = 1 ∧
    (buildProfile none cfgDefault).exp = 1 ∧ (buildProfile none cfgDefault).sp = 1 ∧
    (buildProfile none cfgDefault).adena = 1 ∧ (buildProfile none cfgDefault).drop = 1 ∧
    (buildProfile none cfgDefault).epicDrop = 1 ∧ (buildProfile none cfgDefault).spoil = 1 ∧
    (buildProfile none cfgDefault).questDrop = 1 ∧
    (buildProfile none cfgDefault).questReward = 1 ∧
    (buildProfile none cfgDefault).questAdena = 1 ∧
    (buildProfile none cfgDefault).questExp = 1 ∧
    (buildProfile none cfgDefault).questSp = 1 := by
  simp +decide [buildProfile, presetInput, numberOr, ConfigValue.orElse, cfgDefault, cfgX10, cfgX50,
    cfgAllOverrides, cfgZeroRates, cfgInvalidRates]
  all_goals grind

theorem buildProfile_x10_known :
    (buildProfile none cfgX10).preset = "x10" ∧
    (buildProfile none cfgX10).multiplier = 10 ∧
    (buildProfile none cfgX10).exp = 10 ∧
    (buildProfile none cfgX10).sp = 10 ∧
    (buildProfile none cfgX10).adena = 10 ∧
    (buildProfile none cfgX10).drop = 10 ∧
    (buildProfile none cfgX10).epicDrop = 1 ∧
    (buildProfile none cfgX10).spoil = 10 ∧
    (buildProfile none cfgX10).questDrop = 1 ∧
    (buildProfile none cfgX10).questReward = 10 ∧
    (buildProfile none cfgX10).questAdena = 10 ∧
    (buildProfile none cfgX10).questExp = 10 ∧
    (buildProfile none cfgX10).questSp = 10 := by
  simp +decide [buildProfile, presetInput, numberOr, ConfigValue.orElse, cfgDefault, cfgX10, cfgX50, cfgAllOverrides, cfgZeroRates, cfgInvalidRates]
  all_goals grind

theorem buildProfile_all_overrides_x50_known :
    (buildProfile none cfgAllOverrides).preset = "x50" ∧
    (buildProfile none cfgAllOverrides).multiplier = 50 ∧
    (buildProfile none cfgAllOverrides).exp = 100 ∧
    (buildProfile none cfgAllOverrides).sp = 150 ∧
    (buildProfile none cfgAllOverrides).adena = 200 ∧
    (buildProfile none cfgAllOverrides).drop = 250 ∧
    (buildProfile none cfgAllOverrides).epicDrop = 6 ∧
    (buildProfile none cfgAllOverrides).spoil = 350 ∧
    (buildProfile none cfgAllOverrides).questDrop = 1 ∧
    (buildProfile none cfgAllOverrides).questReward = 400 ∧
    (buildProfile none cfgAllOverrides).questAdena = 450 ∧
    (buildProfile none cfgAllOverrides).questExp = 500 ∧
    (buildProfile none cfgAllOverrides).questSp = 550 := by
  simp +decide [buildProfile, presetInput, numberOr, ConfigValue.orElse, cfgDefault, cfgX10, cfgX50,
    cfgAllOverrides, cfgZeroRates, cfgInvalidRates]
  all_goals grind

/-- `spRate` absent/null falls back to `expRate`; an explicit blank/invalid
value falls back to 1 instead (the JS `??` only treats nullish as absent). -/
theorem buildProfile_sp_fallbacks :
    (buildProfile none ({ cfgX10 with expRate := .value 2 })).sp = 20 ∧
    (buildProfile none ({ cfgX10 with expRate := .value 2, spRate := .absent })).sp = 20 ∧
    (buildProfile none ({ cfgX10 with expRate := .value 2, spRate := .invalid })).sp = 10 := by
  simp +decide [buildProfile, presetInput, numberOr, ConfigValue.orElse, cfgDefault, cfgX10, cfgX50, cfgAllOverrides, cfgZeroRates, cfgInvalidRates]
  all_goals grind

/-- `spoilRate` absent falls back to `dropChanceRate`; explicit spelling wins. -/
theorem buildProfile_spoil_fallbacks :
    (buildProfile none ({ cfgX10 with dropChanceRate := .value 3 })).spoil = 30 ∧
    (buildProfile none ({ cfgX10 with dropChanceRate := .value 3, spoilRate := .absent })).spoil = 30 ∧
    (buildProfile none ({ cfgX10 with dropChanceRate := .value 5, spoilRate := .value 7 })).spoil = 70 := by
  simp +decide [buildProfile, presetInput, numberOr, ConfigValue.orElse, cfgDefault, cfgX10, cfgX50, cfgAllOverrides, cfgZeroRates, cfgInvalidRates]
  all_goals grind

/-- Quest rates fall back to `questRewardRate` through `??`; an explicit
override wins, including Adena. -/
theorem buildProfile_quest_fallbacks :
    (buildProfile none ({ cfgX10 with questRewardRate := .value 3 })).questReward = 30 ∧
    (buildProfile none ({ cfgX10 with questRewardRate := .value 3 })).questAdena = 30 ∧
    (buildProfile none ({ cfgX10 with questRewardRate := .value 3 })).questExp = 30 ∧
    (buildProfile none ({ cfgX10 with questRewardRate := .value 3 })).questSp = 30 ∧
    (buildProfile none ({ cfgX10 with questRewardRate := .value 3, questAdenaRate := .value 2 })).questAdena = 20 ∧
    (buildProfile none ({ cfgX10 with questRewardRate := .value 3, questAdenaRate := .invalid })).questAdena = 10 ∧
    (buildProfile none ({ cfgDefault with questRewardRate := .value 3, questAdenaRate := .invalid })).questAdena = 1 ∧
    (buildProfile none ({ cfgDefault with questRewardRate := .value 3, questAdenaRate := .invalid })).questReward = 3 := by
  simp +decide [buildProfile, presetInput, numberOr, ConfigValue.orElse, cfgDefault, cfgX10, cfgX50, cfgAllOverrides, cfgZeroRates, cfgInvalidRates]
  all_goals grind

/-- Explicit zero rates stay zero (zero is a valid non-negative value). -/
theorem buildProfile_zero_rates :
    (buildProfile none cfgZeroRates).exp = 0 ∧
    (buildProfile none cfgZeroRates).sp = 0 ∧
    (buildProfile none cfgZeroRates).adena = 0 ∧
    (buildProfile none cfgZeroRates).drop = 10 ∧
    (buildProfile none cfgZeroRates).epicDrop = 1 ∧
    (buildProfile none cfgZeroRates).spoil = 10 ∧
    (buildProfile none cfgZeroRates).questReward = 0 ∧
    (buildProfile none cfgZeroRates).questAdena = 0 ∧
    (buildProfile none cfgZeroRates).questExp = 0 ∧
    (buildProfile none cfgZeroRates).questSp = 0 := by
  simp +decide [buildProfile, presetInput, numberOr, ConfigValue.orElse, cfgDefault, cfgX10, cfgX50, cfgAllOverrides, cfgZeroRates, cfgInvalidRates]
  all_goals grind

/-- Negative, blank, non-numeric and absent configured values fall back to 1. -/
theorem buildProfile_invalid_values_fallback :
    (buildProfile none cfgInvalidRates).exp = 10 ∧
    (buildProfile none cfgInvalidRates).sp = 10 ∧
    (buildProfile none cfgInvalidRates).adena = 10 ∧
    (buildProfile none cfgInvalidRates).drop = 10 ∧
    (buildProfile none cfgInvalidRates).epicDrop = 1 ∧
    (buildProfile none cfgInvalidRates).spoil = 10 ∧
    (buildProfile none cfgInvalidRates).questReward = 10 ∧
    (buildProfile none cfgInvalidRates).questAdena = 10 ∧
    (buildProfile none cfgInvalidRates).questExp = 10 ∧
    (buildProfile none cfgInvalidRates).questSp = 10 := by
  simp +decide [buildProfile, presetInput, numberOr, ConfigValue.orElse, cfgDefault, cfgX10, cfgX50, cfgAllOverrides, cfgZeroRates, cfgInvalidRates]
  all_goals grind

/-- The JS QA environment override wins over the configured preset when
non-empty; an empty environment value falls through to the configured one. -/
theorem buildProfile_env_override :
    (buildProfile (some " X50 ") cfgX10).preset = "x50" ∧
    (buildProfile (some " X50 ") cfgX10).exp = 50 ∧
    (buildProfile (some "") cfgX10).preset = "x10" ∧
    (buildProfile none ({ cfgDefault with progressionPreset := some " banana " })).preset = "x1" ∧
    (buildProfile none ({ cfgDefault with progressionPreset := some " banana " })).exp = 1 := by
  simp +decide [buildProfile, presetInput, numberOr, ConfigValue.orElse, cfgDefault, cfgX10, cfgX50, cfgAllOverrides, cfgZeroRates, cfgInvalidRates]
  all_goals grind

/-- Every profile field is non-negative and the preset multiplier is one of
the three positive C4 values. -/
theorem buildProfile_nonneg (envPreset : Option String) (g : GeneralRates) :
    0 ≤ (buildProfile envPreset g).exp ∧ 0 ≤ (buildProfile envPreset g).sp ∧
    0 ≤ (buildProfile envPreset g).adena ∧ 0 ≤ (buildProfile envPreset g).drop ∧
    0 ≤ (buildProfile envPreset g).epicDrop ∧ 0 ≤ (buildProfile envPreset g).spoil ∧
    0 ≤ (buildProfile envPreset g).questDrop ∧
    0 ≤ (buildProfile envPreset g).questReward ∧
    0 ≤ (buildProfile envPreset g).questAdena ∧
    0 ≤ (buildProfile envPreset g).questExp ∧
    0 ≤ (buildProfile envPreset g).questSp := by
  have hm : (0 : Rat) ≤ ((normalizePreset (presetInput envPreset g.progressionPreset)).multiplier : Rat) :=
    Rat.natCast_nonneg
  have h1 : (0 : Rat) ≤ numberOr g.expRate 1 := numberOr_nonneg _ (by decide)
  have h2 : (0 : Rat) ≤ numberOr (ConfigValue.orElse g.spRate g.expRate) 1 := numberOr_nonneg _ (by decide)
  have h3 : (0 : Rat) ≤ numberOr g.adenaRate 1 := numberOr_nonneg _ (by decide)
  have h4 : (0 : Rat) ≤ numberOr g.dropChanceRate 1 := numberOr_nonneg _ (by decide)
  have h5 : (0 : Rat) ≤ numberOr (ConfigValue.orElse g.spoilRate g.dropChanceRate) 1 := numberOr_nonneg _ (by decide)
  have h6 : (0 : Rat) ≤ numberOr g.questRewardRate 1 := numberOr_nonneg _ (by decide)
  have h7 : (0 : Rat) ≤ numberOr (ConfigValue.orElse g.questAdenaRate g.questRewardRate) 1 := numberOr_nonneg _ (by decide)
  have h8 : (0 : Rat) ≤ numberOr (ConfigValue.orElse g.questExpRate g.questRewardRate) 1 := numberOr_nonneg _ (by decide)
  have h9 : (0 : Rat) ≤ numberOr (ConfigValue.orElse g.questSpRate g.questRewardRate) 1 := numberOr_nonneg _ (by decide)
  have he : (0 : Rat) ≤ numberOr g.epicDropChanceRate 1 := numberOr_nonneg _ (by decide)
  refine ⟨?_, ?_, ?_, ?_, he, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · exact Rat.mul_nonneg h1 hm
  · exact Rat.mul_nonneg h2 hm
  · exact Rat.mul_nonneg h3 hm
  · exact Rat.mul_nonneg h4 hm
  · exact Rat.mul_nonneg h5 hm
  · rw [buildProfile_questDrop_eq]; decide
  · exact Rat.mul_nonneg h6 hm
  · exact Rat.mul_nonneg h7 hm
  · exact Rat.mul_nonneg h8 hm
  · exact Rat.mul_nonneg h9 hm

theorem buildProfile_multiplier_mem (envPreset : Option String) (g : GeneralRates) :
    (buildProfile envPreset g).multiplier = 1 ∨
    (buildProfile envPreset g).multiplier = 10 ∨
    (buildProfile envPreset g).multiplier = 50 := by
  have hmult : (buildProfile envPreset g).multiplier =
      (normalizePreset (presetInput envPreset g.progressionPreset)).multiplier := rfl
  rw [hmult]
  rcases normalizePreset_mem (presetInput envPreset g.progressionPreset) with h | h | h
  · rw [h]; exact Or.inl rfl
  · rw [h]; exact Or.inr (Or.inl rfl)
  · rw [h]; exact Or.inr (Or.inr rfl)

end C4Spec.Proofs.Rates
