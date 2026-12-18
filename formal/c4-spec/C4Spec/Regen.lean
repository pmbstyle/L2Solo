import C4Spec.Rewards
import C4Spec.Rounding

/-! # Chronicle 4 regeneration and posture specification

Clean-room exact-rational model of the C4 per-tick regeneration rules from
pre-cutover Automation.js, Formulas.js and Posture.js:

* revHp / revMp are the 81-level revitalize tables (data/Templates/Revitalize),
  conBonusPct / menBonusPct are the CON/MEN base-stat bonus tables (1..99);
* hpRate / mpRate / cpRate: max 0 (rev * levelMod * conMod * mul + add)
  with levelMod = (level + 89) / 100, CP reusing the HP base and CON with no
  add term, and level 0 normalized to 1 as in the runtime || 1 fallback;
* per-second conversion tick / 3;
* posture multipliers seated 3/2, moving 7/10, idle 11/10 (NPCs/summons 1),
  the clan-hall/castle residence percentage add-on and per-tick HP clamping.

The runtime evaluates these formulas in f64; the rational values here are the
exact mathematical model and the oracle vectors pin the f64 last bits. -/

namespace C4Spec.Regen

/-- data/Templates/Revitalize/revitalize.json HP table (index = level). -/
def revHp : Nat -> Rat
  | 0 => 0.0
  | 1 => 2.0
  | 2 => 2.05
  | 3 => 2.1
  | 4 => 2.15
  | 5 => 2.2
  | 6 => 2.25
  | 7 => 2.3
  | 8 => 2.35
  | 9 => 2.4
  | 10 => 2.45
  | 11 => 2.5
  | 12 => 2.6
  | 13 => 2.7
  | 14 => 2.8
  | 15 => 2.9
  | 16 => 3.0
  | 17 => 3.1
  | 18 => 3.2
  | 19 => 3.3
  | 20 => 3.4
  | 21 => 3.5
  | 22 => 3.6
  | 23 => 3.7
  | 24 => 3.8
  | 25 => 3.9
  | 26 => 4.0
  | 27 => 4.1
  | 28 => 4.2
  | 29 => 4.3
  | 30 => 4.4
  | 31 => 4.5
  | 32 => 4.6
  | 33 => 4.7
  | 34 => 4.8
  | 35 => 4.9
  | 36 => 5.0
  | 37 => 5.1
  | 38 => 5.2
  | 39 => 5.3
  | 40 => 5.4
  | 41 => 5.5
  | 42 => 5.6
  | 43 => 5.7
  | 44 => 5.8
  | 45 => 5.9
  | 46 => 6.0
  | 47 => 6.1
  | 48 => 6.2
  | 49 => 6.3
  | 50 => 6.4
  | 51 => 6.5
  | 52 => 6.6
  | 53 => 6.7
  | 54 => 6.8
  | 55 => 6.9
  | 56 => 7.0
  | 57 => 7.1
  | 58 => 7.2
  | 59 => 7.3
  | 60 => 7.4
  | 61 => 7.5
  | 62 => 7.6
  | 63 => 7.7
  | 64 => 7.8
  | 65 => 7.9
  | 66 => 8.0
  | 67 => 8.1
  | 68 => 8.2
  | 69 => 8.3
  | 70 => 8.4
  | 71 => 8.5
  | 72 => 8.6
  | 73 => 8.7
  | 74 => 8.8
  | 75 => 8.9
  | 76 => 9.0
  | 77 => 9.1
  | 78 => 9.2
  | 79 => 9.3
  | 80 => 9.4
  | _ => 0

/-- data/Templates/Revitalize/revitalize.json MP table (index = level). -/
def revMp : Nat -> Rat
  | 0 => 0.0
  | 1 => 0.9
  | 2 => 0.9
  | 3 => 0.9
  | 4 => 0.9
  | 5 => 0.9
  | 6 => 0.9
  | 7 => 0.9
  | 8 => 0.9
  | 9 => 0.9
  | 10 => 0.9
  | 11 => 1.2
  | 12 => 1.2
  | 13 => 1.2
  | 14 => 1.2
  | 15 => 1.2
  | 16 => 1.2
  | 17 => 1.2
  | 18 => 1.2
  | 19 => 1.2
  | 20 => 1.2
  | 21 => 1.5
  | 22 => 1.5
  | 23 => 1.5
  | 24 => 1.5
  | 25 => 1.5
  | 26 => 1.5
  | 27 => 1.5
  | 28 => 1.5
  | 29 => 1.5
  | 30 => 1.5
  | 31 => 1.8
  | 32 => 1.8
  | 33 => 1.8
  | 34 => 1.8
  | 35 => 1.8
  | 36 => 1.8
  | 37 => 1.8
  | 38 => 1.8
  | 39 => 1.8
  | 40 => 1.8
  | 41 => 2.1
  | 42 => 2.1
  | 43 => 2.1
  | 44 => 2.1
  | 45 => 2.1
  | 46 => 2.1
  | 47 => 2.1
  | 48 => 2.1
  | 49 => 2.1
  | 50 => 2.1
  | 51 => 2.4
  | 52 => 2.4
  | 53 => 2.4
  | 54 => 2.4
  | 55 => 2.4
  | 56 => 2.4
  | 57 => 2.4
  | 58 => 2.4
  | 59 => 2.4
  | 60 => 2.4
  | 61 => 2.7
  | 62 => 2.7
  | 63 => 2.7
  | 64 => 2.7
  | 65 => 2.7
  | 66 => 2.7
  | 67 => 2.7
  | 68 => 2.7
  | 69 => 2.7
  | 70 => 2.7
  | 71 => 3.0
  | 72 => 3.0
  | 73 => 3.0
  | 74 => 3.0
  | 75 => 3.0
  | 76 => 3.0
  | 77 => 3.0
  | 78 => 3.0
  | 79 => 3.0
  | 80 => 3.0
  | _ => 0

/-- CON base-stat bonus percentage for effective CON 0..99. -/
def conBonusPct : Nat -> Int
  | 0 => -54
  | 1 => -54
  | 2 => -53
  | 3 => -52
  | 4 => -50
  | 5 => -49
  | 6 => -47
  | 7 => -46
  | 8 => -44
  | 9 => -42
  | 10 => -41
  | 11 => -39
  | 12 => -37
  | 13 => -35
  | 14 => -33
  | 15 => -31
  | 16 => -29
  | 17 => -27
  | 18 => -25
  | 19 => -23
  | 20 => -20
  | 21 => -18
  | 22 => -15
  | 23 => -13
  | 24 => -10
  | 25 => -7
  | 26 => -5
  | 27 => -2
  | 28 => 1
  | 29 => 4
  | 30 => 7
  | 31 => 10
  | 32 => 14
  | 33 => 17
  | 34 => 21
  | 35 => 24
  | 36 => 28
  | 37 => 32
  | 38 => 36
  | 39 => 40
  | 40 => 44
  | 41 => 48
  | 42 => 53
  | 43 => 58
  | 44 => 62
  | 45 => 67
  | 46 => 72
  | 47 => 77
  | 48 => 83
  | 49 => 88
  | 50 => 94
  | 51 => 100
  | 52 => 106
  | 53 => 112
  | 54 => 118
  | 55 => 125
  | 56 => 131
  | 57 => 138
  | 58 => 145
  | 59 => 153
  | 60 => 160
  | 61 => 168
  | 62 => 176
  | 63 => 184
  | 64 => 193
  | 65 => 202
  | 66 => 211
  | 67 => 220
  | 68 => 230
  | 69 => 240
  | 70 => 250
  | 71 => 260
  | 72 => 271
  | 73 => 282
  | 74 => 294
  | 75 => 306
  | 76 => 318
  | 77 => 330
  | 78 => 343
  | 79 => 356
  | 80 => 370
  | 81 => 384
  | 82 => 399
  | 83 => 414
  | 84 => 429
  | 85 => 445
  | 86 => 461
  | 87 => 478
  | 88 => 496
  | 89 => 513
  | 90 => 532
  | 91 => 551
  | 92 => 570
  | 93 => 590
  | 94 => 611
  | 95 => 633
  | 96 => 654
  | 97 => 677
  | 98 => 700
  | _ => 724

/-- MEN base-stat bonus percentage for effective MEN 0..99. -/
def menBonusPct : Nat -> Int
  | 0 => 1
  | 1 => 1
  | 2 => 2
  | 3 => 3
  | 4 => 4
  | 5 => 5
  | 6 => 6
  | 7 => 7
  | 8 => 8
  | 9 => 9
  | 10 => 11
  | 11 => 12
  | 12 => 13
  | 13 => 14
  | 14 => 15
  | 15 => 16
  | 16 => 17
  | 17 => 19
  | 18 => 20
  | 19 => 21
  | 20 => 22
  | 21 => 23
  | 22 => 25
  | 23 => 26
  | 24 => 27
  | 25 => 28
  | 26 => 30
  | 27 => 31
  | 28 => 32
  | 29 => 34
  | 30 => 35
  | 31 => 36
  | 32 => 38
  | 33 => 39
  | 34 => 40
  | 35 => 42
  | 36 => 43
  | 37 => 45
  | 38 => 46
  | 39 => 48
  | 40 => 49
  | 41 => 50
  | 42 => 52
  | 43 => 53
  | 44 => 55
  | 45 => 57
  | 46 => 58
  | 47 => 60
  | 48 => 61
  | 49 => 63
  | 50 => 65
  | 51 => 66
  | 52 => 68
  | 53 => 70
  | 54 => 71
  | 55 => 73
  | 56 => 75
  | 57 => 76
  | 58 => 78
  | 59 => 80
  | 60 => 82
  | 61 => 84
  | 62 => 85
  | 63 => 87
  | 64 => 89
  | 65 => 91
  | 66 => 93
  | 67 => 95
  | 68 => 97
  | 69 => 99
  | 70 => 101
  | 71 => 103
  | 72 => 105
  | 73 => 107
  | 74 => 109
  | 75 => 111
  | 76 => 113
  | 77 => 115
  | 78 => 117
  | 79 => 120
  | 80 => 122
  | 81 => 124
  | 82 => 126
  | 83 => 129
  | 84 => 131
  | 85 => 133
  | 86 => 135
  | 87 => 138
  | 88 => 140
  | 89 => 143
  | 90 => 145
  | 91 => 147
  | 92 => 150
  | 93 => 152
  | 94 => 155
  | 95 => 158
  | 96 => 160
  | 97 => 163
  | 98 => 165
  | _ => 168

def conMod (effCon : Nat) : Rat := ((100 + conBonusPct effCon : Int) : Rat) / 100

def menMod (effMen : Nat) : Rat := ((100 + menBonusPct effMen : Int) : Rat) / 100

/-- Runtime level coercion: level 0 falls back to 1. -/
def normalizeLevel (level : Nat) : Nat :=
  if level = 0 then 1 else level

/-- levelMod = (level + 89) / 100. -/
def levelMod (level : Nat) : Rat := ((level : Rat) + 89) / 100

/-- Per-tick (3 s) HP regeneration before posture. -/
def hpRate (level effCon : Nat) (regHpMul regHpAdd : Rat) : Rat :=
  let lv := normalizeLevel level
  max 0 (revHp lv * levelMod lv * conMod effCon * regHpMul + regHpAdd)

/-- Per-tick (3 s) MP regeneration before posture. -/
def mpRate (level effMen : Nat) (regMpMul regMpAdd : Rat) : Rat :=
  let lv := normalizeLevel level
  max 0 (revMp lv * levelMod lv * menMod effMen * regMpMul + regMpAdd)

/-- Per-tick (3 s) CP regeneration: HP base and CON, no add term. -/
def cpRate (level effCon : Nat) (regCpMul : Rat) : Rat :=
  let lv := normalizeLevel level
  max 0 (revHp lv * levelMod lv * conMod effCon * regCpMul)

/-- Runtime converts the 3 s tick to a per-second rate. -/
def perSecond (tick : Rat) : Rat := tick / 3

/-! ## Posture and residence -/

inductive Posture where
  | seated
  | moving
  | idle
  deriving DecidableEq, Repr

/-- Character posture state multiplier (seated 1.5, moving 0.7, idle 1.1). -/
def postureMul : Posture -> Rat
  | .seated => (3 : Rat) / 2
  | .moving => (7 : Rat) / 10
  | .idle => (11 : Rat) / 10

/-- NPCs and summons use an unscaled 1.0 state multiplier. -/
def npcStateMul : Rat := 1

/-- Effective rate multiplier including hall regen and castle recovery percentages. -/
def residenceFactor (hallPct castlePct : Rat) : Rat :=
  1 + hallPct / 100 + castlePct / 100

/-- Effective per-tick rate: base * posture * residence (NPCs at 1.0 posture). -/
def effectiveRate (baseRate : Rat) (posture : Posture) (hallPct castlePct : Rat)
    (isNpc : Bool := false) : Rat :=
  let m := if isNpc then npcStateMul else postureMul posture
  baseRate * m * residenceFactor hallPct castlePct

/-- Apply one continuous interval: min(maxHp, hp + rate * dt). -/
def applyTick (hp maxHp rate dt : Rat) : Rat :=
  min maxHp (hp + rate * dt)

end C4Spec.Regen
