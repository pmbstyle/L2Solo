//! Chronicle 4 soulshot/spiritshot stock, compatibility and loaded-shot rules.
//!
//! Mirrors the pre-cutover L2Solo JS `Inventory/ShotStock.js`, `Network/Request/AutoSoulShot.js`,
//! `Actor/Backpack.js` (`consumeSoulshot` / `consumeSpiritshot` / `shotChargeInfo`),
//! `Actor/Attack.js` (`actionShotKind`, `chargeShotForSkill`, `clearLoadedShot`, swing discharge,
//! `soulshotFlags`), `Formulas.js` and `Skills/C4SkillEffects.js`.
//!
//! Everything here is pure integer/rational state and table logic; item persistence, RNG draws
//! and network packets remain in the server runtime and are pinned by oracle vectors/tests.

use crate::HITFLAG_USESS;

/// Soulshot item id by C4 weapon rank (`none/d/c/b/a/s`).
pub const SOULSHOT_BY_RANK: [(&str, i32); 6] = [
    ("none", 1835),
    ("d", 1463),
    ("c", 1464),
    ("b", 1465),
    ("a", 1466),
    ("s", 1467),
];
/// Spiritshot item id by C4 weapon rank (`none/d/c/b/a/s`).
pub const SPIRITSHOT_BY_RANK: [(&str, i32); 6] = [
    ("none", 2509),
    ("d", 2510),
    ("c", 2511),
    ("b", 2512),
    ("a", 2513),
    ("s", 2514),
];
/// Blessed Spiritshot item id by C4 weapon rank (`none/d/c/b/a/s`).
pub const BLESSED_SPIRITSHOT_BY_RANK: [(&str, i32); 6] = [
    ("none", 3947),
    ("d", 3948),
    ("c", 3949),
    ("b", 3950),
    ("a", 3951),
    ("s", 3952),
];
/// Arrow item id by C4 bow rank (`none/d/c/b/a/s`).
pub const ARROW_BY_RANK: [(&str, u32); 6] = [
    ("none", 17),
    ("d", 1341),
    ("c", 1342),
    ("b", 1343),
    ("a", 1344),
    ("s", 1345),
];

/// Returns the grade-matched C4 arrow item id for a bow weapon rank.
#[inline]
pub fn expected_arrow_item_id(rank: &str) -> u32 {
    let norm = normalize_rank(rank);
    ARROW_BY_RANK
        .iter()
        .find(|&&(name, _)| name == norm)
        .map(|&(_, id)| id)
        .unwrap_or(17)
}
/// Quest beginner soulshot (no-grade weapons only).
pub const BEGINNER_SOULSHOT_ID: i32 = 5789;
/// Quest beginner spiritshot (no-grade weapons only).
pub const BEGINNER_SPIRITSHOT_ID: i32 = 5790;
/// Pet/servitor Beast Soulshot (C4 item 6645, skill 2033).
pub const BEAST_SOULSHOT_ID: i32 = 6645;
/// Pet/servitor Beast Spiritshot (C4 item 6646, skill 2008).
pub const BEAST_SPIRITSHOT_ID: i32 = 6646;
/// Pet/servitor Blessed Beast Spiritshot (C4 item 6647, skill 2009).
pub const BLESSED_BEAST_SPIRITSHOT_ID: i32 = 6647;

/// Shot families carried by the C4 stock and auto-shot sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShotKind {
    Soulshot,
    Spiritshot,
    BlessedSpiritshot,
}

impl ShotKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            ShotKind::Soulshot => "soulshot",
            ShotKind::Spiritshot => "spiritshot",
            ShotKind::BlessedSpiritshot => "blessedSpiritshot",
        }
    }

    pub const fn is_soulshot(self) -> bool {
        matches!(self, ShotKind::Soulshot)
    }

    pub const fn is_spirit(self) -> bool {
        !self.is_soulshot()
    }

    pub const fn is_blessed(self) -> bool {
        matches!(self, ShotKind::BlessedSpiritshot)
    }

    /// `ShotStock.kindForSelfId`: shot item id -> kind (beginner ids included).
    pub fn from_item_id(self_id: i32) -> Option<Self> {
        if SOULSHOT_BY_RANK.iter().any(|&(_, id)| id == self_id) || self_id == BEGINNER_SOULSHOT_ID
        {
            return Some(ShotKind::Soulshot);
        }
        if SPIRITSHOT_BY_RANK.iter().any(|&(_, id)| id == self_id)
            || self_id == BEGINNER_SPIRITSHOT_ID
        {
            return Some(ShotKind::Spiritshot);
        }
        if BLESSED_SPIRITSHOT_BY_RANK
            .iter()
            .any(|&(_, id)| id == self_id)
        {
            return Some(ShotKind::BlessedSpiritshot);
        }
        None
    }

    /// Resolves pet/servitor beast shots (`6645`/`6646`/`6647`), kept distinct
    /// from player weapon shots so beasts never charge player grades and vice versa.
    pub fn from_beast_item_id(self_id: i32) -> Option<Self> {
        match self_id {
            BEAST_SOULSHOT_ID => Some(ShotKind::Soulshot),
            BEAST_SPIRITSHOT_ID => Some(ShotKind::Spiritshot),
            BLESSED_BEAST_SPIRITSHOT_ID => Some(ShotKind::BlessedSpiritshot),
            _ => None,
        }
    }

    /// C4 charge animation skill ID for beast shots (`2033`/`2008`/`2009`).
    pub const fn beast_skill_id(self) -> i32 {
        match self {
            ShotKind::Soulshot => 2033,
            ShotKind::Spiritshot => 2008,
            ShotKind::BlessedSpiritshot => 2009,
        }
    }

    /// The grade-matched shop shot for a weapon rank; unknown ranks fall back to `none`.
    pub fn self_id_for(self, rank: &str) -> i32 {
        let rank = normalize_rank(rank);
        let table = match self {
            ShotKind::Soulshot => &SOULSHOT_BY_RANK[..],
            ShotKind::Spiritshot => &SPIRITSHOT_BY_RANK[..],
            ShotKind::BlessedSpiritshot => &BLESSED_SPIRITSHOT_BY_RANK[..],
        };
        table
            .iter()
            .find(|&&(name, _)| name == rank)
            .map(|&(_, id)| id)
            .unwrap_or(table[0].1)
    }

    /// Quest beginner shot id, only for soulshot and spiritshot.
    pub const fn beginner_id(self) -> Option<i32> {
        match self {
            ShotKind::Soulshot => Some(BEGINNER_SOULSHOT_ID),
            ShotKind::Spiritshot => Some(BEGINNER_SPIRITSHOT_ID),
            ShotKind::BlessedSpiritshot => None,
        }
    }

    /// `Backpack.shotChargeInfo` fallback skill ids (the item-skill table overrides these).
    pub const fn fallback_skill_id(self) -> i32 {
        match self {
            ShotKind::Soulshot => 2039,
            _ => 2047,
        }
    }
}

/// C4 weapon grade for shot compatibility; normalized case-insensitively.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WeaponRank {
    None,
    D,
    C,
    B,
    A,
    S,
}

impl WeaponRank {
    pub fn parse(rank: &str) -> Self {
        // Called on each shot and at stock reviews. All graded ranks are
        // a single ASCII byte, including aliases from imported characters.
        match rank.trim().as_bytes() {
            [b'd' | b'D'] => WeaponRank::D,
            [b'c' | b'C'] => WeaponRank::C,
            [b'b' | b'B'] => WeaponRank::B,
            [b'a' | b'A'] => WeaponRank::A,
            [b's' | b'S'] => WeaponRank::S,
            _ => WeaponRank::None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            WeaponRank::None => "none",
            WeaponRank::D => "d",
            WeaponRank::C => "c",
            WeaponRank::B => "b",
            WeaponRank::A => "a",
            WeaponRank::S => "s",
        }
    }

    /// C4 `Attack` soulshot grade bits (`SOULSHOT_GRADES` in `Response/index.js`).
    pub const fn grade_flag(self) -> u8 {
        match self {
            WeaponRank::None => 0,
            WeaponRank::D => 1,
            WeaponRank::C => 2,
            WeaponRank::B => 3,
            WeaponRank::A => 4,
            WeaponRank::S => 5,
        }
    }
}

/// `ShotStock.normalizeRank`: unknown ranks fall back to `none`.
pub fn normalize_rank(rank: &str) -> &'static str {
    WeaponRank::parse(rank).as_str()
}

/// The grade-matched shot item id for `kind` and `weapon_rank`.
pub fn shot_id_for(kind: ShotKind, rank: &str) -> i32 {
    kind.self_id_for(rank)
}

/// Weapon rank -> attack packet grade bits (0..=5).
pub fn shot_grade_flag(rank: &str) -> u8 {
    WeaponRank::parse(rank).grade_flag()
}

/// `ShotStock.isCompatibleWithActor` against an equipped weapon rank: the exact
/// grade-matched shot, or a quest beginner shot on a no-grade weapon.
pub fn is_compatible(kind: ShotKind, item_id: i32, weapon_rank: &str) -> bool {
    if kind.self_id_for(weapon_rank) == item_id {
        return true;
    }
    WeaponRank::parse(weapon_rank) == WeaponRank::None && kind.beginner_id() == Some(item_id)
}

/// `ShotStock.actionShotKind`: magic casts load a spiritshot, physical skills only
/// when their `ssBoost` is positive, and normal attacks (no skill) load a soulshot.
pub fn action_shot_kind(magic: bool, ss_boost: f64) -> Option<ShotKind> {
    if magic {
        return Some(ShotKind::Spiritshot);
    }
    if ss_boost.is_finite() && ss_boost > 0.0 {
        Some(ShotKind::Soulshot)
    } else {
        None
    }
}

/// Weapon `etc.soulshot` (soulshot) or `etc.spiritshot` (spiritshot/blessed) count.
pub fn weapon_shot_cost(kind: ShotKind, soulshots: u8, spiritshots: u8) -> u32 {
    if kind.is_soulshot() {
        u32::from(soulshots)
    } else {
        u32::from(spiritshots)
    }
}

/// Loaded-shot booleans mirroring the pre-cutover actor fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LoadedShots {
    pub soulshot: bool,
    pub spiritshot: bool,
    pub blessed_spiritshot: bool,
}

impl LoadedShots {
    pub const fn is_loaded(self, kind: ShotKind) -> bool {
        match kind {
            ShotKind::Soulshot => self.soulshot,
            ShotKind::Spiritshot | ShotKind::BlessedSpiritshot => self.spiritshot,
        }
    }

    pub fn set_loaded(&mut self, kind: ShotKind) {
        match kind {
            ShotKind::Soulshot => self.soulshot = true,
            ShotKind::Spiritshot => {
                self.spiritshot = true;
                self.blessed_spiritshot = false;
            }
            ShotKind::BlessedSpiritshot => {
                self.spiritshot = true;
                self.blessed_spiritshot = true;
            }
        }
    }

    /// `Attack.clearLoadedShot`: magic clears spiritshot + blessed, physical clears soulshot.
    pub fn clear_for_cast(&mut self, magic: bool) {
        if magic {
            self.spiritshot = false;
            self.blessed_spiritshot = false;
        } else {
            self.soulshot = false;
        }
    }

    /// Effective blessed flag: blessed only applies while a spiritshot is loaded.
    pub const fn blessed_active(self) -> bool {
        self.spiritshot && self.blessed_spiritshot
    }
}

/// Applies the C4 blow-skill soulshot state transition (`0` = none, `1` = charged,
/// `2` = single-use carry-over after Fatal/Mortal Blow) and returns whether the blow
/// receives the soulshot bonus.
///
/// - Fatal/Mortal Blow (`is_backstab == false`): `(1, true)` boosts and transitions
///   `1 -> 2`; `(2, _)` boosts and discharges `2 -> 0`; all else returns `false` (`-> 0`).
/// - Backstab (`is_backstab == true`): boosts only when `charged` and always discharges
///   to `0` so neither Backstab nor carry-over state `2` can grant infinite free shots.
#[inline]
pub fn apply_blow_soulshot_transition(
    soulshot_state: &mut u8,
    charged: bool,
    is_backstab: bool,
) -> bool {
    if is_backstab {
        let boosted = charged && (*soulshot_state == 1 || *soulshot_state == 2);
        *soulshot_state = 0;
        boosted
    } else if *soulshot_state == 1 && charged {
        *soulshot_state = 2;
        true
    } else if *soulshot_state == 2 {
        *soulshot_state = 0;
        true
    } else {
        *soulshot_state = 0;
        false
    }
}

/// Result of charging one shot action (auto first charge, manual use, attack/skill reload).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShotCharge {
    /// True when a charge was consumed and the loaded flag was set.
    pub charged: bool,
    /// Number of shot items consumed (0 on a failed/already-loaded charge).
    pub consumed: i64,
}

/// `Backpack.consumeSoulshot` / `consumeSpiritshot` + `AutoSoulShot.chargeFirstShot`:
/// a charge succeeds only when the matching loaded flag is clear, the weapon cost is
/// positive and the owned stack covers the cost. Already-loaded shots are not reloaded.
pub fn try_charge_shot(
    kind: ShotKind,
    owned: i64,
    cost: u32,
    loaded: &mut LoadedShots,
) -> ShotCharge {
    let cost = i64::from(cost);
    if loaded.is_loaded(kind) || cost <= 0 || owned < cost {
        return ShotCharge {
            charged: false,
            consumed: 0,
        };
    }
    loaded.set_loaded(kind);
    ShotCharge {
        charged: true,
        consumed: cost,
    }
}

/// `swungWithSoulshot` captured at swing start (`Attack.meleeHit`).
pub const fn melee_swung_with_soulshot(loaded: &LoadedShots) -> bool {
    loaded.soulshot
}

/// `usedSoulshot = hitLanded && swungWithSoulshot`: a miss never applies the bonus.
pub const fn melee_used_soulshot(loaded: &LoadedShots, landed: bool) -> bool {
    landed && loaded.soulshot
}

/// Swing completion: a loaded shot is discharged even when every swing missed or was
/// blocked (`dischargeSoulshot = swungWithSoulshot || hits.some(usedSoulshot)`); no
/// soulshot loaded at swing start leaves the state untouched.
pub fn finish_melee_swing(loaded: &mut LoadedShots, swung_with_soulshot: bool) {
    if swung_with_soulshot {
        loaded.soulshot = false;
    }
}

/// `Response.attack.soulshotFlags`: `HITFLAG_USESS | grade(weapon)` when a soulshot
/// was used, otherwise 0.
pub fn soulshot_attack_flags(used_soulshot: bool, weapon_rank: &str) -> u8 {
    if used_soulshot {
        HITFLAG_USESS | shot_grade_flag(weapon_rank)
    } else {
        0
    }
}

/// `Formulas.calcMeleeDamage` / `calcBlowDamage`: soulshot doubles P.Atk only.
pub fn melee_p_atk_multiplier(soulshot: bool) -> f64 {
    if soulshot {
        2.0
    } else {
        1.0
    }
}

/// `Formulas.calcMagicDamage`: spiritshot doubles M.Atk, blessed quadruples it.
pub fn magic_m_atk_multiplier(spiritshot: bool, blessed_spiritshot: bool) -> f64 {
    if blessed_spiritshot {
        4.0
    } else if spiritshot {
        2.0
    } else {
        1.0
    }
}

/// `Formulas.calcHealAmount`: spiritshot x1.3, blessed x1.5 (hot heal helper is S2).
pub fn heal_power_multiplier(spiritshot: bool, blessed_spiritshot: bool) -> f64 {
    if blessed_spiritshot {
        1.5
    } else if spiritshot {
        1.3
    } else {
        1.0
    }
}

/// `HitRules.effectLandChance` shot modifier: 200 blessed, 150 any other shot, 100 none.
pub fn effect_land_shot_modifier(
    soulshot: bool,
    spiritshot: bool,
    blessed_spiritshot: bool,
) -> f64 {
    if blessed_spiritshot {
        200.0
    } else if spiritshot || soulshot {
        150.0
    } else {
        100.0
    }
}

/// `Formulas.calcSkillHitTime` / `Attack.calculatedSkillCoolTime` spiritshot factor.
pub fn cast_time_spiritshot_multiplier(spiritshot: bool) -> f64 {
    if spiritshot {
        0.70
    } else {
        1.0
    }
}

/// Computes effective skill cool-time in ms (`Attack.calculatedSkillCoolTime`).
#[inline]
pub fn compute_skill_cool_time_ms(
    base_cool_ms: f64,
    speed: f64,
    magic: bool,
    spiritshot: bool,
    static_hit_time: bool,
) -> f64 {
    let base = if base_cool_ms.is_finite() {
        base_cool_ms.max(0.0)
    } else {
        0.0
    };
    if base <= 0.0 || static_hit_time {
        return base.round().max(0.0);
    }
    let eff_speed = if speed.is_finite() && speed > 1.0 {
        speed
    } else {
        1.0
    };
    let scaled = ((base * 333.0) / eff_speed).floor().max(0.0);
    if magic && spiritshot {
        (scaled * cast_time_spiritshot_multiplier(true)).floor()
    } else {
        scaled
    }
}

/// Rolls Cheap Shot bow MP cost (`shot.cost_modifiers`).
#[inline]
pub fn roll_cheap_shot_mp(normal_mp: i64, cheap_mp: i64, chance_pct: f64, roll: f64) -> i64 {
    if !chance_pct.is_finite() || !roll.is_finite() {
        return normal_mp;
    }
    if roll * 100.0 < chance_pct {
        normal_mp.min(cheap_mp)
    } else {
        normal_mp
    }
}

/// Rolls Miser soulshot consumption count (`shot.cost_modifiers`).
#[inline]
pub fn roll_miser_shots(normal_shots: i64, miser_count: i64, chance_pct: f64, roll: f64) -> i64 {
    if !chance_pct.is_finite() || !roll.is_finite() {
        return normal_shots;
    }
    if roll * 100.0 < chance_pct {
        normal_shots.min(miser_count)
    } else {
        normal_shots
    }
}

/// Expected bow MP cost under a Cheap Shot modifier (`shot.cost_modifiers`).
#[inline]
pub fn expected_cheap_shot_mp(normal_mp: i64, cheap_mp: i64, chance_pct: f64) -> f64 {
    if !chance_pct.is_finite() {
        return normal_mp as f64;
    }
    let p = (chance_pct / 100.0).clamp(0.0, 1.0);
    p * (normal_mp.min(cheap_mp) as f64) + (1.0 - p) * (normal_mp as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rank_accepts_only_a_single_trimmed_grade_letter() {
        for (i, rank) in ["D", "c", "B", "a", "S"].iter().enumerate() {
            assert_eq!(shot_grade_flag(&format!("\t{rank}\u{2003}")), i as u8 + 1);
        }
        for invalid in ["", "NG", "D1", " S B ", "А", "Ｓ", "d-grade"] {
            assert_eq!(shot_grade_flag(invalid), 0);
        }
    }

    #[test]
    fn shot_tables_match_c4_grades_and_beginner_ids() {
        let ranks = ["none", "d", "c", "b", "a", "s"];
        let soul = [1835, 1463, 1464, 1465, 1466, 1467];
        let spirit = [2509, 2510, 2511, 2512, 2513, 2514];
        let blessed = [3947, 3948, 3949, 3950, 3951, 3952];
        for (idx, rank) in ranks.iter().enumerate() {
            assert_eq!(shot_id_for(ShotKind::Soulshot, rank), soul[idx]);
            assert_eq!(shot_id_for(ShotKind::Spiritshot, rank), spirit[idx]);
            assert_eq!(shot_id_for(ShotKind::BlessedSpiritshot, rank), blessed[idx]);
        }
        assert_eq!(shot_id_for(ShotKind::Soulshot, "bogus"), 1835);
        assert_eq!(shot_id_for(ShotKind::Spiritshot, " "), 2509);
        assert_eq!(shot_id_for(ShotKind::Soulshot, "D"), 1463);
        assert!(ShotKind::from_item_id(BEGINNER_SOULSHOT_ID).is_some_and(|k| k.is_soulshot()));
        assert_eq!(
            ShotKind::from_item_id(BEGINNER_SPIRITSHOT_ID),
            Some(ShotKind::Spiritshot)
        );
        assert_eq!(
            ShotKind::from_item_id(3952),
            Some(ShotKind::BlessedSpiritshot)
        );
        assert_eq!(ShotKind::from_item_id(1060), None);
    }

    #[test]
    fn compatibility_is_exact_grade_or_beginner_on_no_grade() {
        assert!(is_compatible(ShotKind::Soulshot, 1835, "none"));
        assert!(!is_compatible(ShotKind::Soulshot, 1835, "d"));
        assert!(is_compatible(ShotKind::Soulshot, 1463, "d"));
        assert!(!is_compatible(ShotKind::Soulshot, 1463, "c"));
        assert!(is_compatible(ShotKind::Spiritshot, 2510, "D"));
        assert!(is_compatible(ShotKind::BlessedSpiritshot, 3950, "b"));
        assert!(!is_compatible(ShotKind::BlessedSpiritshot, 1463, "d"));
        assert!(is_compatible(ShotKind::Soulshot, 5789, "none"));
        assert!(!is_compatible(ShotKind::Soulshot, 5789, "d"));
        assert!(is_compatible(ShotKind::Spiritshot, 5790, "none"));
        assert!(!is_compatible(ShotKind::Spiritshot, 5790, "c"));
        assert!(!is_compatible(ShotKind::BlessedSpiritshot, 5790, "none"));
    }

    #[test]
    fn action_shot_kind_matches_js_branches() {
        assert_eq!(action_shot_kind(true, 0.0), Some(ShotKind::Spiritshot));
        assert_eq!(action_shot_kind(true, 1.0), Some(ShotKind::Spiritshot));
        assert_eq!(action_shot_kind(false, 1.0), Some(ShotKind::Soulshot));
        assert_eq!(action_shot_kind(false, 0.0), None);
        assert_eq!(action_shot_kind(false, -1.0), None);
        assert_eq!(action_shot_kind(false, f64::NAN), None);
    }

    #[test]
    fn first_charge_consumes_weapon_cost_and_sets_loaded() {
        let mut loaded = LoadedShots::default();
        let out = try_charge_shot(ShotKind::Soulshot, 10, 2, &mut loaded);
        assert_eq!(
            out,
            ShotCharge {
                charged: true,
                consumed: 2
            }
        );
        assert!(loaded.soulshot);
        assert!(!loaded.spiritshot);
        // Already loaded: no second charge, no consumption.
        let again = try_charge_shot(ShotKind::Soulshot, 8, 2, &mut loaded);
        assert_eq!(
            again,
            ShotCharge {
                charged: false,
                consumed: 0
            }
        );
        // Insufficient stack and zero cost never charge.
        let mut low = LoadedShots::default();
        assert_eq!(
            try_charge_shot(ShotKind::Soulshot, 1, 2, &mut low),
            ShotCharge {
                charged: false,
                consumed: 0
            }
        );
        assert!(!low.soulshot);
        assert_eq!(
            try_charge_shot(ShotKind::Soulshot, 5, 0, &mut low),
            ShotCharge {
                charged: false,
                consumed: 0
            }
        );
        assert!(!low.soulshot);
    }

    #[test]
    fn blessed_charge_sets_spiritshot_and_blessed_flags() {
        let mut loaded = LoadedShots::default();
        let out = try_charge_shot(ShotKind::BlessedSpiritshot, 3, 1, &mut loaded);
        assert_eq!(
            out,
            ShotCharge {
                charged: true,
                consumed: 1
            }
        );
        assert!(loaded.spiritshot);
        assert!(loaded.blessed_spiritshot);
        assert!(loaded.blessed_active());
        loaded.clear_for_cast(true);
        assert!(!loaded.spiritshot && !loaded.blessed_spiritshot);
        assert!(!loaded.blessed_active());
        // Ordinary spiritshot clears a previous blessed flag.
        loaded.set_loaded(ShotKind::BlessedSpiritshot);
        loaded.clear_for_cast(true);
        loaded.set_loaded(ShotKind::Spiritshot);
        assert!(loaded.spiritshot && !loaded.blessed_spiritshot);
    }

    #[test]
    fn melee_miss_still_discharges_and_hit_applies_bonus() {
        let mut loaded = LoadedShots {
            soulshot: true,
            ..LoadedShots::default()
        };
        assert!(melee_swung_with_soulshot(&loaded));
        assert!(!melee_used_soulshot(&loaded, false));
        assert!(melee_used_soulshot(&loaded, true));
        finish_melee_swing(&mut loaded, true);
        assert!(
            !loaded.soulshot,
            "a missed swing still discharges the loaded soulshot"
        );
        let mut none = LoadedShots::default();
        finish_melee_swing(&mut none, false);
        assert!(!none.soulshot);
    }

    #[test]
    fn cast_clear_matches_magic_and_physical_rules() {
        let both = LoadedShots {
            soulshot: true,
            spiritshot: true,
            blessed_spiritshot: true,
        };
        let mut magic = both;
        magic.clear_for_cast(true);
        assert_eq!(
            magic,
            LoadedShots {
                soulshot: true,
                spiritshot: false,
                blessed_spiritshot: false,
            }
        );
        let mut physical = both;
        physical.clear_for_cast(false);
        assert_eq!(
            physical,
            LoadedShots {
                soulshot: false,
                spiritshot: true,
                blessed_spiritshot: true,
            }
        );
    }

    #[test]
    fn grade_flags_and_multipliers_match_js_tables() {
        let ranks = ["none", "d", "c", "b", "a", "s"];
        for (grade, rank) in ranks.iter().enumerate() {
            assert_eq!(u8::try_from(grade).unwrap(), shot_grade_flag(rank));
            assert_eq!(
                HITFLAG_USESS | u8::try_from(grade).unwrap(),
                soulshot_attack_flags(true, rank)
            );
            assert_eq!(0, soulshot_attack_flags(false, rank));
        }
        assert_eq!(0, shot_grade_flag("bogus"));
        assert_eq!(2.0, melee_p_atk_multiplier(true));
        assert_eq!(1.0, melee_p_atk_multiplier(false));
        assert_eq!(1.0, magic_m_atk_multiplier(false, false));
        assert_eq!(2.0, magic_m_atk_multiplier(true, false));
        assert_eq!(4.0, magic_m_atk_multiplier(true, true));
        assert_eq!(1.0, heal_power_multiplier(false, false));
        assert_eq!(1.3, heal_power_multiplier(true, false));
        assert_eq!(1.5, heal_power_multiplier(true, true));
        assert_eq!(100.0, effect_land_shot_modifier(false, false, false));
        assert_eq!(150.0, effect_land_shot_modifier(true, false, false));
        assert_eq!(150.0, effect_land_shot_modifier(false, true, false));
        assert_eq!(200.0, effect_land_shot_modifier(true, true, true));
        assert_eq!(0.70, cast_time_spiritshot_multiplier(true));
        assert_eq!(1.0, cast_time_spiritshot_multiplier(false));
        assert_eq!(3000.0, compute_skill_cool_time_ms(3000.0, 333.0, true, false, false));
        assert_eq!(2100.0, compute_skill_cool_time_ms(3000.0, 333.0, true, true, false));
        assert_eq!(3000.0, compute_skill_cool_time_ms(3000.0, 333.0, false, true, false));
        assert_eq!(1500.0, compute_skill_cool_time_ms(1500.0, 666.0, true, true, true));
        assert_eq!(0.0, compute_skill_cool_time_ms(f64::NAN, 333.0, true, true, false));
        assert_eq!(10, roll_cheap_shot_mp(10, 1, 34.0, 0.5));
        assert_eq!(1, roll_cheap_shot_mp(10, 1, 34.0, 0.3399));
        assert_eq!(2, roll_cheap_shot_mp(2, 5, 34.0, 0.1));
        assert_eq!(10, roll_cheap_shot_mp(10, 1, 0.0, 0.0));
        assert_eq!(1, roll_cheap_shot_mp(10, 1, 100.0, 0.9999));
        assert_eq!(10, roll_cheap_shot_mp(10, 1, 34.0, 0.34));
        assert_eq!(10, roll_cheap_shot_mp(10, 1, 34.0, f64::NAN));
        assert_eq!(3, roll_miser_shots(3, 1, 20.0, 0.5));
        assert_eq!(1, roll_miser_shots(3, 1, 20.0, 0.1999));
        assert_eq!(3, roll_miser_shots(3, 1, 20.0, 0.2));
        assert_eq!(3, roll_miser_shots(3, 1, 20.0, f64::NAN));
        assert_eq!(2, roll_miser_shots(2, 5, 20.0, 0.1));
        assert!((expected_cheap_shot_mp(10, 1, 34.0) - 6.94).abs() < 1e-12);
        assert!((expected_cheap_shot_mp(10, 20, 50.0) - 10.0).abs() < 1e-12);
    }

    #[test]
    fn arrow_grade_helpers_match_c4_bow_ranks() {
        let expected = [
            ("none", 17u32),
            ("d", 1341),
            ("c", 1342),
            ("b", 1343),
            ("a", 1344),
            ("s", 1345),
        ];
        for (rank, arrow_id) in expected {
            assert_eq!(expected_arrow_item_id(rank), arrow_id);
            let upper = rank.to_ascii_uppercase();
            assert_eq!(expected_arrow_item_id(&upper), arrow_id);
        }
        assert_eq!(expected_arrow_item_id("unknown"), 17);
    }

    #[test]
    fn beast_shot_ids_are_isolated_from_player_shots() {
        assert_eq!(ShotKind::from_beast_item_id(BEAST_SOULSHOT_ID), Some(ShotKind::Soulshot));
        assert_eq!(ShotKind::from_beast_item_id(BEAST_SPIRITSHOT_ID), Some(ShotKind::Spiritshot));
        assert_eq!(
            ShotKind::from_beast_item_id(BLESSED_BEAST_SPIRITSHOT_ID),
            Some(ShotKind::BlessedSpiritshot)
        );
        assert_eq!(ShotKind::from_beast_item_id(1835), None);
        assert_eq!(ShotKind::from_item_id(BEAST_SOULSHOT_ID), None);
        assert_eq!(ShotKind::from_item_id(BEAST_SPIRITSHOT_ID), None);
        assert_eq!(ShotKind::from_item_id(BLESSED_BEAST_SPIRITSHOT_ID), None);
        assert_eq!(ShotKind::Soulshot.beast_skill_id(), 2033);
        assert_eq!(ShotKind::Spiritshot.beast_skill_id(), 2008);
        assert_eq!(ShotKind::BlessedSpiritshot.beast_skill_id(), 2009);
    }

    #[test]
    fn blow_soulshot_transition_splits_fatal_blow_and_backstab() {
        // Fatal Blow: state 1 -> 2 (boosted); state 2 boosts once and discharges to 0.
        let mut s = 1u8;
        assert!(apply_blow_soulshot_transition(&mut s, true, false));
        assert_eq!(s, 2);
        assert!(apply_blow_soulshot_transition(&mut s, false, false));
        assert_eq!(s, 0);
        assert!(!apply_blow_soulshot_transition(&mut s, false, false));
        assert_eq!(s, 0);

        // Backstab: boosts only when charged and always discharges to 0 (no infinite free shots).
        let mut b2_un = 2u8;
        assert!(!apply_blow_soulshot_transition(&mut b2_un, false, true));
        assert_eq!(b2_un, 0);
        let mut b2_ch = 2u8;
        assert!(apply_blow_soulshot_transition(&mut b2_ch, true, true));
        assert_eq!(b2_ch, 0);
        let mut b1 = 1u8;
        assert!(apply_blow_soulshot_transition(&mut b1, true, true));
        assert_eq!(b1, 0);
        let mut b0 = 0u8;
        assert!(!apply_blow_soulshot_transition(&mut b0, true, true));
        assert_eq!(b0, 0);
    }
}
