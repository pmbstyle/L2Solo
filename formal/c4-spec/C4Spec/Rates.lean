import Init

/-! # Chronicle 4 progression rate profile and preset normalization

Clean-room exact-rational model of the D1-7 rules from the pinned pre-cutover
`ProgressionRates.js` reference:

* preset normalization: trim ASCII whitespace, lowercase, and accept only the
  C4/JS keys `x1`, `x10`, `x50` (anything else falls back to `x1`); the native
  `progression_preset_multiplier` accepts any positive finite `x<number>` as a
  documented G-07 QA extension, modeled over an abstract suffix parser;
* rate profile composition: `exp`, `sp`, `adena`, `drop`, `spoil`, `questReward`,
  `questAdena`, `questExp` and `questSp` scale with the preset multiplier,
  `epicDrop` is independent of the preset (C4 one-item epic rate), `questDrop`
  is fixed at 1, and `numberOr` treats absent/unusable/non-finite/negative
  values as the fallback while `??` falls back only for absent (null/undefined)
  values;
* `sp` falls back to `expRate`, `spoil` to `dropChanceRate`, and the quest
  rates to `questRewardRate` through `??`.

Runtime `f64` arithmetic and the JavaScript `L2NODE_PROGRESSION_RATE` QA
environment override are pinned by oracle vectors (`rates-profile.json`); the
exact rational composition and the JS normalization table are proved here.
Native `ServerConfig` reads only `[General] progressionPreset` and the
launcher strips the env override, so the env input is modeled explicitly. -/

namespace C4Spec.Rates

/-- C4/JS preset keys accepted by `ProgressionRates.normalizePreset`. -/
inductive Preset where
  | x1
  | x10
  | x50
  deriving Repr, DecidableEq

/-- Canonical preset label. -/
def Preset.key : Preset → String
  | .x1 => "x1"
  | .x10 => "x10"
  | .x50 => "x50"

/-- Preset multiplier (`x1` = 1, `x10` = 10, `x50` = 50). -/
def Preset.multiplier : Preset → Nat
  | .x1 => 1
  | .x10 => 10
  | .x50 => 50

/-- Drop leading ASCII whitespace characters. -/
def dropWhitespace : List Char → List Char
  | [] => []
  | c :: rest => if c.isWhitespace then dropWhitespace rest else c :: rest

/-- Trim leading and trailing ASCII whitespace. -/
def trimChars (cs : List Char) : List Char :=
  (dropWhitespace (dropWhitespace cs).reverse).reverse

/-- Lowercase every character (ASCII `toLowerCase`). -/
def lowerChars (cs : List Char) : List Char := cs.map Char.toLower

/-- `String(value || "").trim().toLowerCase()` over ASCII whitespace. -/
def normalizePresetKey (raw : String) : String :=
  String.ofList (trimChars (lowerChars raw.toList))

/-- Lookup a normalized key in the `x1`/`x10`/`x50` preset table. -/
def parsePresetKey (key : String) : Option Preset :=
  if key = "x1" then some .x1
  else if key = "x10" then some .x10
  else if key = "x50" then some .x50
  else none

/-- `ProgressionRates.normalizePreset`: trim/lowercase then accept only
`x1`/`x10`/`x50`, falling back to `x1`. -/
def normalizePreset (raw : String) : Preset :=
  (parsePresetKey (normalizePresetKey raw)).getD .x1

/-- JavaScript reference preset multiplier after normalization. -/
def jsPresetMultiplier (raw : String) : Nat :=
  (normalizePreset raw).multiplier

/-- Native `progression_preset_multiplier` on an already-normalized preset key:
require an `x` prefix and a positive finite parsed suffix; anything else yields
1. `parse` models the Rust `f64::parse` suffix parse of the G-07 QA extension
(non-finite values are represented as `none`). -/
def nativePresetMultiplierFromKey (key : String) (parse : String → Option Rat) : Rat :=
  match key.toList with
  | 'x' :: rest =>
      match parse (String.ofList rest) with
      | some value => if 0 < value then value else 1
      | none => 1
  | _ => 1

/-- Native `progression_preset_multiplier` over an abstract suffix parser:
trim/lowercase the configured preset, then accept `x<positive finite>`;
anything else yields 1. -/
def nativePresetMultiplier (raw : String) (parse : String → Option Rat) : Rat :=
  nativePresetMultiplierFromKey (normalizePresetKey raw) parse

/-- Parsed config scalar: absent (`undefined`/`null`), present-but-unusable
(blank string, NaN/Infinity, non-numeric), or a finite number. -/
inductive ConfigValue where
  | absent
  | invalid
  | value (v : Rat)
  deriving Repr, DecidableEq

/-- JavaScript nullish coalescing `a ?? b`. -/
def ConfigValue.orElse : ConfigValue → ConfigValue → ConfigValue
  | .absent, b => b
  | a, _ => a

/-- JavaScript `numberOr(value, fallback)`: absent, blank/non-finite/unusable
and negative values fall back; a finite non-negative value (including zero)
wins. -/
def numberOr : ConfigValue → Rat → Rat
  | .absent, fallback => fallback
  | .invalid, fallback => fallback
  | .value v, fallback => if 0 ≤ v then v else fallback

/-- Raw `[General]` rate fields plus the configured progression preset. -/
structure GeneralRates where
  progressionPreset : Option String := none
  expRate : ConfigValue := .absent
  spRate : ConfigValue := .absent
  adenaRate : ConfigValue := .absent
  dropChanceRate : ConfigValue := .absent
  epicDropChanceRate : ConfigValue := .absent
  spoilRate : ConfigValue := .absent
  questRewardRate : ConfigValue := .absent
  questAdenaRate : ConfigValue := .absent
  questExpRate : ConfigValue := .absent
  questSpRate : ConfigValue := .absent
  deriving Repr, DecidableEq

/-- One evaluated `ProgressionRates.profile()` result. -/
structure RateProfile where
  preset : String := "x1"
  multiplier : Nat := 1
  exp : Rat := 1
  sp : Rat := 1
  adena : Rat := 1
  drop : Rat := 1
  epicDrop : Rat := 1
  spoil : Rat := 1
  questDrop : Rat := 1
  questReward : Rat := 1
  questAdena : Rat := 1
  questExp : Rat := 1
  questSp : Rat := 1
  deriving Repr, DecidableEq

/-- Default C4 profile: preset `x1` with every rate 1. -/
def RateProfile.c4Default : RateProfile := {}

/-- Preset input: the JS QA environment override (`L2NODE_PROGRESSION_RATE`)
wins when non-empty, otherwise the configured `progressionPreset`. -/
def presetInput (envPreset : Option String) (configured : Option String) : String :=
  match envPreset with
  | some e => if e = "" then configured.getD "" else e
  | none => configured.getD ""

/-- `ProgressionRates.profile()` composition as an exact-rational profile. -/
def buildProfile (envPreset : Option String) (g : GeneralRates) : RateProfile :=
  let preset := normalizePreset (presetInput envPreset g.progressionPreset)
  let multiplier := preset.multiplier
  let m : Rat := (multiplier : Rat)
  { preset := preset.key
    multiplier := multiplier
    exp := numberOr g.expRate 1 * m
    sp := numberOr (ConfigValue.orElse g.spRate g.expRate) 1 * m
    adena := numberOr g.adenaRate 1 * m
    drop := numberOr g.dropChanceRate 1 * m
    epicDrop := numberOr g.epicDropChanceRate 1
    spoil := numberOr (ConfigValue.orElse g.spoilRate g.dropChanceRate) 1 * m
    questDrop := 1
    questReward := numberOr g.questRewardRate 1 * m
    questAdena := numberOr (ConfigValue.orElse g.questAdenaRate g.questRewardRate) 1 * m
    questExp := numberOr (ConfigValue.orElse g.questExpRate g.questRewardRate) 1 * m
    questSp := numberOr (ConfigValue.orElse g.questSpRate g.questRewardRate) 1 * m }

end C4Spec.Rates
