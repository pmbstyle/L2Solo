import C4Spec.Rewards

/-! # Chronicle 4 soulshot/spiritshot specification

Clean-room integer/rational model of the pre-cutover L2Solo shot rules:

* `ShotStock.SOULSHOT_BY_RANK` / `SPIRITSHOT_BY_RANK` / `BLESSED_SPIRITSHOT_BY_RANK`,
  beginner shots 5789/5790 and `isCompatibleWithActor` (exact grade shot or beginner
  on a no-grade weapon);
* `actionShotKind` (magic -> spiritshot, physical skill with positive `ssBoost` ->
  soulshot, otherwise none);
* `AutoSoulShot.chargeFirstShot` / `Backpack.consumeSoulshot` / `consumeSpiritshot`:
  charge only when the matching loaded flag is clear, the weapon cost is positive and
  the owned stack covers it, consuming the weapon per-action count;
* `Attack.meleeHit` swing discharge (`swungWithSoulshot` captured at swing start,
  `usedSoulshot = hitLanded && swungWithSoulshot`, and a missed swing still clearing
  the loaded soulshot) and `clearLoadedShot` for magic/physical skill use;
* `Response/attack.soulshotFlags` grade bits (`HITFLAG_USESS | grade`) and the
  `Formulas`/`HitRules` shot multipliers (P.Atk x2, M.Atk x2/x4, heal x1.3/x1.5,
  effect-land 150/200, cast-time x0.70).

Runtime f64 evaluation order, JSON item lookup, item mutation and network packets are
tested-only through oracle vectors; this module is the exact reference model. -/

namespace C4Spec.Shots

inductive ShotKind
  | soulshot
  | spiritshot
  | blessedSpiritshot
  deriving DecidableEq, Repr

inductive WeaponRank
  | none
  | d
  | c
  | b
  | a
  | s
  deriving DecidableEq, Repr

/-- `ShotStock.normalizeRank` for the canonical lowercase/uppercase grade tokens
    (trim-aware string handling is tested-only). -/
def parseRank (name : String) : WeaponRank :=
  match name with
  | "d" | "D" => .d
  | "c" | "C" => .c
  | "b" | "B" => .b
  | "a" | "A" => .a
  | "s" | "S" => .s
  | _ => .none

/-- Grade-matched shop shot id for each kind and weapon rank. -/
def shotIdFor : ShotKind → WeaponRank → Nat
  | .soulshot, .none => 1835
  | .soulshot, .d => 1463
  | .soulshot, .c => 1464
  | .soulshot, .b => 1465
  | .soulshot, .a => 1466
  | .soulshot, .s => 1467
  | .spiritshot, .none => 2509
  | .spiritshot, .d => 2510
  | .spiritshot, .c => 2511
  | .spiritshot, .b => 2512
  | .spiritshot, .a => 2513
  | .spiritshot, .s => 2514
  | .blessedSpiritshot, .none => 3947
  | .blessedSpiritshot, .d => 3948
  | .blessedSpiritshot, .c => 3949
  | .blessedSpiritshot, .b => 3950
  | .blessedSpiritshot, .a => 3951
  | .blessedSpiritshot, .s => 3952

/-- Quest beginner shot ids: 5789 soulshot and 5790 spiritshot; blessed has none. -/
def beginnerId : ShotKind → Option Nat
  | .soulshot => some 5789
  | .spiritshot => some 5790
  | .blessedSpiritshot => none

/-- `ShotStock.isCompatibleWithActor`: exact grade match, or a beginner shot on a
    no-grade weapon. -/
def isCompatible (kind : ShotKind) (id : Nat) (rank : WeaponRank) : Bool :=
  if shotIdFor kind rank = id then true
  else if rank = .none then decide (beginnerId kind = some id)
  else false

/-- `ShotStock.actionShotKind`: magic casts load a spiritshot, physical skills only
    with a positive `ssBoost`; normal attacks request soulshot separately. -/
def actionShotKind (magic : Bool) (ssBoost : Int) : Option ShotKind :=
  if magic then some .spiritshot
  else if ssBoost ≤ 0 then none
  else some .soulshot

/-- Weapon `etc.soulshot` or `etc.spiritshot` per-action cost. -/
def weaponShotCost (kind : ShotKind) (soulshots spiritshots : Nat) : Nat :=
  match kind with
  | .soulshot => soulshots
  | .spiritshot => spiritshots
  | .blessedSpiritshot => spiritshots

/-- Loaded-shot fields mirroring the pre-cutover actor state. -/
structure LoadedShots where
  soulshot : Bool
  spiritshot : Bool
  blessed : Bool
  deriving DecidableEq, Repr

def emptyLoaded : LoadedShots :=
  { soulshot := false, spiritshot := false, blessed := false }

def LoadedShots.isLoaded (l : LoadedShots) (kind : ShotKind) : Bool :=
  match kind with
  | .soulshot => l.soulshot
  | .spiritshot => l.spiritshot
  | .blessedSpiritshot => l.spiritshot

def LoadedShots.setLoaded (l : LoadedShots) (kind : ShotKind) : LoadedShots :=
  match kind with
  | .soulshot => { l with soulshot := true }
  | .spiritshot => { l with spiritshot := true, blessed := false }
  | .blessedSpiritshot => { l with spiritshot := true, blessed := true }

/-- `Attack.clearLoadedShot`: magic clears spiritshot and blessed, physical clears
    soulshot only. -/
def LoadedShots.clearForCast (l : LoadedShots) (magic : Bool) : LoadedShots :=
  if magic then { l with spiritshot := false, blessed := false }
  else { l with soulshot := false }

/-- Effective blessed flag: blessed only applies while a spiritshot is loaded. -/
def LoadedShots.blessedActive (l : LoadedShots) : Bool := l.spiritshot && l.blessed

/-- Outcome of a first-charge / manual-use / reload attempt. -/
structure ChargeResult where
  charged : Bool
  consumed : Nat
  state : LoadedShots
  deriving DecidableEq, Repr

/-- `AutoSoulShot.chargeFirstShot` + `Backpack.consumeSoulshot` / `consumeSpiritshot`:
    a charge succeeds only when the matching loaded flag is clear, the weapon cost is
    positive and the owned stack covers it. -/
def tryCharge (kind : ShotKind) (owned cost : Nat) (loaded : LoadedShots) : ChargeResult :=
  if loaded.isLoaded kind then
    { charged := false, consumed := 0, state := loaded }
  else if cost = 0 then
    { charged := false, consumed := 0, state := loaded }
  else if owned < cost then
    { charged := false, consumed := 0, state := loaded }
  else
    { charged := true, consumed := cost, state := loaded.setLoaded kind }

/-- `Attack.meleeHit` swing shot accounting: `swung` is captured at swing start,
    `used = hitLanded && swung`, and the loaded soulshot is discharged at swing end
    whenever `swung` even if the hit missed. -/
structure MeleeShotOutcome where
  swung : Bool
  used : Bool
  discharged : Bool
  state : LoadedShots
  deriving DecidableEq, Repr

def meleeSwing (loaded : LoadedShots) (landed : Bool) : MeleeShotOutcome :=
  let swung := loaded.soulshot
  let used := landed && swung
  { swung := swung, used := used, discharged := swung,
    state := if swung then { loaded with soulshot := false } else loaded }

/-- `Response/index.js` `SOULSHOT_GRADES`: none=0, d=1, c=2, b=3, a=4, s=5. -/
def gradeFlag : WeaponRank → Nat
  | .none => 0
  | .d => 1
  | .c => 2
  | .b => 3
  | .a => 4
  | .s => 5

/-- `Attack` soulshot flags: `HITFLAG_USESS (0x10) | grade` when a soulshot was used. -/
def soulshotAttackFlags (used : Bool) (rank : WeaponRank) : Nat :=
  if used then 16 + gradeFlag rank else 0

/-- `Formulas.calcMeleeDamage` / `calcBlowDamage`: soulshot doubles P.Atk only. -/
def meleePAtkMul (soulshot : Bool) : Rat :=
  if soulshot then 2 else 1

/-- `Formulas.calcMagicDamage`: spiritshot doubles M.Atk, blessed quadruples it. -/
def magicMAtkMul (spiritshot blessed : Bool) : Rat :=
  if blessed then 4
  else if spiritshot then 2
  else 1

/-- `Formulas.calcHealAmount`: spiritshot x1.3, blessed x1.5. -/
def healPowerMul (spiritshot blessed : Bool) : Rat :=
  if blessed then (3 : Rat) / 2
  else if spiritshot then (13 : Rat) / 10
  else 1

/-- `HitRules.effectLandChance` shot modifier: 200 blessed, 150 any other shot, 100 none. -/
def effectLandModifier (soulshot spiritshot blessed : Bool) : Nat :=
  if blessed then 200
  else if spiritshot || soulshot then 150
  else 100

/-- `Formulas.calcSkillHitTime` / `Attack.calculatedSkillCoolTime` spiritshot factor. -/
def castTimeMul (spiritshot : Bool) : Rat :=
  if spiritshot then (7 : Rat) / 10 else 1

end C4Spec.Shots
