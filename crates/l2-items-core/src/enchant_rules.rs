//! Pure-safe C4 enchant rules: scroll catalog, crystal yields, target eligibility,
//! safe thresholds, and chance/limit resolution.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnchantTarget {
    Weapon,
    Armor,
}

impl EnchantTarget {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Weapon => "weapon",
            Self::Armor => "armor",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnchantScrollType {
    Normal,
    Blessed,
    Crystal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnchantCategory {
    Weapon,
    Armor,
    Accessory,
}

impl EnchantCategory {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Weapon => "weapon",
            Self::Armor => "armor",
            Self::Accessory => "accessory",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnchantScrollSpec {
    pub grade: &'static str,
    pub target: EnchantTarget,
    pub scroll_type: EnchantScrollType,
}

/// Canonical Chronicle 4 enchant scroll catalog, sorted by `self_id`.
pub const ENCHANT_SCROLLS: &[(u32, EnchantScrollSpec)] = &[
    (729, EnchantScrollSpec { grade: "A", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Normal }),
    (730, EnchantScrollSpec { grade: "A", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Normal }),
    (731, EnchantScrollSpec { grade: "A", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Crystal }),
    (732, EnchantScrollSpec { grade: "A", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Crystal }),
    (947, EnchantScrollSpec { grade: "B", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Normal }),
    (948, EnchantScrollSpec { grade: "B", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Normal }),
    (949, EnchantScrollSpec { grade: "B", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Crystal }),
    (950, EnchantScrollSpec { grade: "B", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Crystal }),
    (951, EnchantScrollSpec { grade: "C", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Normal }),
    (952, EnchantScrollSpec { grade: "C", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Normal }),
    (953, EnchantScrollSpec { grade: "C", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Crystal }),
    (954, EnchantScrollSpec { grade: "C", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Crystal }),
    (955, EnchantScrollSpec { grade: "D", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Normal }),
    (956, EnchantScrollSpec { grade: "D", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Normal }),
    (957, EnchantScrollSpec { grade: "D", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Crystal }),
    (958, EnchantScrollSpec { grade: "D", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Crystal }),
    (959, EnchantScrollSpec { grade: "S", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Normal }),
    (960, EnchantScrollSpec { grade: "S", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Normal }),
    (961, EnchantScrollSpec { grade: "S", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Crystal }),
    (962, EnchantScrollSpec { grade: "S", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Crystal }),
    (6569, EnchantScrollSpec { grade: "A", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Blessed }),
    (6570, EnchantScrollSpec { grade: "A", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Blessed }),
    (6571, EnchantScrollSpec { grade: "B", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Blessed }),
    (6572, EnchantScrollSpec { grade: "B", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Blessed }),
    (6573, EnchantScrollSpec { grade: "C", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Blessed }),
    (6574, EnchantScrollSpec { grade: "C", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Blessed }),
    (6575, EnchantScrollSpec { grade: "D", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Blessed }),
    (6576, EnchantScrollSpec { grade: "D", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Blessed }),
    (6577, EnchantScrollSpec { grade: "S", target: EnchantTarget::Weapon, scroll_type: EnchantScrollType::Blessed }),
    (6578, EnchantScrollSpec { grade: "S", target: EnchantTarget::Armor, scroll_type: EnchantScrollType::Blessed }),
];

#[inline]
pub fn resolve_enchant_scroll(self_id: u32) -> Option<EnchantScrollSpec> {
    ENCHANT_SCROLLS
        .binary_search_by_key(&self_id, |&(id, _)| id)
        .ok()
        .map(|idx| ENCHANT_SCROLLS[idx].1)
}

#[inline]
pub fn crystal_id_for_grade(grade: &str) -> Option<u32> {
    if grade.eq_ignore_ascii_case("D") {
        Some(1458)
    } else if grade.eq_ignore_ascii_case("C") {
        Some(1459)
    } else if grade.eq_ignore_ascii_case("B") {
        Some(1460)
    } else if grade.eq_ignore_ascii_case("A") {
        Some(1461)
    } else if grade.eq_ignore_ascii_case("S") {
        Some(1462)
    } else {
        None
    }
}

#[inline]
pub fn enchant_category(kind: &str) -> Option<EnchantCategory> {
    if kind.contains("Weapon") {
        Some(EnchantCategory::Weapon)
    } else if kind.contains("Armor") {
        if kind.to_ascii_lowercase().contains("jewel") {
            Some(EnchantCategory::Accessory)
        } else {
            Some(EnchantCategory::Armor)
        }
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnchantConfig {
    pub weapon_chance: f64,
    pub mage_weapon_chance: f64,
    pub armor_chance: f64,
    pub accessory_chance: f64,
    pub blessed_weapon_chance: f64,
    pub blessed_mage_weapon_chance: f64,
    pub blessed_armor_chance: f64,
    pub blessed_accessory_chance: f64,
    pub crystal_weapon_chance: f64,
    pub crystal_mage_weapon_chance: f64,
    pub crystal_armor_chance: f64,
    pub crystal_accessory_chance: f64,
    pub max_weapon: i32,
    pub max_armor: i32,
    pub max_accessory: i32,
    pub safe_max: i32,
    pub safe_max_full: i32,
}

/// Canonical Chronicle 4 normal armor/accessory failure probabilities indexed by current
/// enchant level (`0..=19`). Success probability is `100.0 - table[lv] * 100.0`, halved at
/// `lv >= 15`, and `0.0` at `lv >= 20`.
pub const ARMOR_NORMAL_FAIL_PROB: [f64; 20] = [
    0.0,
    0.0,
    0.0,
    1.0 / 3.0,
    2.0 / 3.0,
    3.0 / 4.0,
    4.0 / 5.0,
    5.0 / 6.0,
    6.0 / 7.0,
    7.0 / 8.0,
    8.0 / 9.0,
    9.0 / 10.0,
    10.0 / 11.0,
    11.0 / 12.0,
    12.0 / 13.0,
    13.0 / 14.0,
    14.0 / 15.0,
    15.0 / 16.0,
    16.0 / 17.0,
    17.0 / 18.0,
];

/// Canonical Chronicle 4 full-body armor failure probabilities indexed by current enchant level
/// (`0..=19`). Success probability is `100.0 - table[lv] * 100.0`, halved at `lv >= 15`, and
/// `0.0` at `lv >= 20`.
pub const ARMOR_FULL_BODY_FAIL_PROB: [f64; 20] = [
    0.0,
    0.0,
    0.0,
    0.0,
    1.0 / 3.0,
    2.0 / 3.0,
    3.0 / 4.0,
    4.0 / 5.0,
    5.0 / 6.0,
    6.0 / 7.0,
    7.0 / 8.0,
    8.0 / 9.0,
    9.0 / 10.0,
    10.0 / 11.0,
    11.0 / 12.0,
    12.0 / 13.0,
    13.0 / 14.0,
    14.0 / 15.0,
    15.0 / 16.0,
    16.0 / 17.0,
];

/// Default armor/accessory base enchant chance (first unsafe step: `100 - (1/3)*100`).
/// When `EnchantConfig` retains this value, `enchant_chance` applies the full per-level curve.
pub const DEFAULT_ARMOR_ENCHANT_BASE_PCT: f64 = 100.0 - (1.0 / 3.0) * 100.0;

impl Default for EnchantConfig {
    fn default() -> Self {
        Self {
            weapon_chance: 70.0,
            mage_weapon_chance: 40.0,
            armor_chance: DEFAULT_ARMOR_ENCHANT_BASE_PCT,
            accessory_chance: DEFAULT_ARMOR_ENCHANT_BASE_PCT,
            blessed_weapon_chance: 70.0,
            blessed_mage_weapon_chance: 40.0,
            blessed_armor_chance: DEFAULT_ARMOR_ENCHANT_BASE_PCT,
            blessed_accessory_chance: DEFAULT_ARMOR_ENCHANT_BASE_PCT,
            crystal_weapon_chance: 70.0,
            crystal_mage_weapon_chance: 40.0,
            crystal_armor_chance: DEFAULT_ARMOR_ENCHANT_BASE_PCT,
            crystal_accessory_chance: DEFAULT_ARMOR_ENCHANT_BASE_PCT,
            max_weapon: 0,
            max_armor: 0,
            max_accessory: 0,
            safe_max: 3,
            safe_max_full: 4,
        }
    }
}

#[inline]
pub fn max_enchant_for(category: EnchantCategory, config: &EnchantConfig) -> i32 {
    let raw = match category {
        EnchantCategory::Weapon => config.max_weapon,
        EnchantCategory::Armor => config.max_armor,
        EnchantCategory::Accessory => config.max_accessory,
    };
    if raw < 1 {
        i32::from(i16::MAX)
    } else {
        raw.min(i32::from(i16::MAX))
    }
}

/// Canonical Chronicle 4 armor/accessory success chance (%) for a given current enchant level.
#[inline]
pub fn armor_enchant_chance_pct(
    enchant_level: i32,
    is_full_body_armor: bool,
    safe_max: i32,
    safe_max_full: i32,
) -> f64 {
    let safe = if is_full_body_armor {
        safe_max_full
    } else {
        safe_max
    };
    if enchant_level < 0 || enchant_level < safe {
        return 100.0;
    }
    if enchant_level >= 20 {
        return 0.0;
    }
    let idx = enchant_level as usize;
    let table = if is_full_body_armor {
        &ARMOR_FULL_BODY_FAIL_PROB
    } else {
        &ARMOR_NORMAL_FAIL_PROB
    };
    let mut prob = 100.0 - table[idx] * 100.0;
    if enchant_level >= 15 {
        prob *= 0.5;
    }
    prob
}

/// Canonical Chronicle 4 enchant success chance (%).
///
/// Weapons:
/// - `< safe_max`: `100%`
/// - `>= safe_max`: C+ magic weapons (`is_magic_weapon && grade_id >= 2`) use mage chance
///   (default `40%`, halved at `>= 15`); fighter and D-grade/NG magic weapons use fighter
///   chance (default `70%`, halved at `>= 15`).
///
/// Armor/accessories:
/// - `< safe`: `100%` (`safe_max_full` for full-body armor, `safe_max` otherwise)
/// - `safe..=19`: per-level C4 fail table (`100 - table[lv] * 100`, halved at `>= 15`)
///   when config retains `DEFAULT_ARMOR_ENCHANT_BASE_PCT`, or flat configured override
/// - `>= 20`: `0%` (when using canonical curve)
#[inline]
pub fn enchant_chance(
    category: EnchantCategory,
    scroll_type: EnchantScrollType,
    is_magic_weapon: bool,
    grade_id: u8,
    is_full_body_armor: bool,
    enchant_level: i32,
    config: &EnchantConfig,
) -> f64 {
    match category {
        EnchantCategory::Weapon => {
            if enchant_level < config.safe_max {
                return 100.0;
            }
            // D-grade (grade_id < 2) and ungraded magic weapons use the fighter weapon rate in C4.
            let use_magic = is_magic_weapon && grade_id >= 2;
            let base = match (scroll_type, use_magic) {
                (EnchantScrollType::Normal, true) => config.mage_weapon_chance,
                (EnchantScrollType::Blessed, true) => config.blessed_mage_weapon_chance,
                (EnchantScrollType::Crystal, true) => config.crystal_mage_weapon_chance,
                (EnchantScrollType::Normal, false) => config.weapon_chance,
                (EnchantScrollType::Blessed, false) => config.blessed_weapon_chance,
                (EnchantScrollType::Crystal, false) => config.crystal_weapon_chance,
            };
            if enchant_level >= 15 {
                base * 0.5
            } else {
                base
            }
        }
        EnchantCategory::Armor | EnchantCategory::Accessory => {
            let full_body = is_full_body_armor && category == EnchantCategory::Armor;
            let safe = if full_body {
                config.safe_max_full
            } else {
                config.safe_max
            };
            if enchant_level < safe {
                return 100.0;
            }
            let configured = match (category, scroll_type) {
                (EnchantCategory::Armor, EnchantScrollType::Normal) => config.armor_chance,
                (EnchantCategory::Armor, EnchantScrollType::Blessed) => config.blessed_armor_chance,
                (EnchantCategory::Armor, EnchantScrollType::Crystal) => config.crystal_armor_chance,
                (EnchantCategory::Accessory, EnchantScrollType::Normal) => config.accessory_chance,
                (EnchantCategory::Accessory, EnchantScrollType::Blessed) => {
                    config.blessed_accessory_chance
                }
                (EnchantCategory::Accessory, EnchantScrollType::Crystal) => {
                    config.crystal_accessory_chance
                }
                _ => unreachable!(),
            };
            if (configured - DEFAULT_ARMOR_ENCHANT_BASE_PCT).abs() <= 1e-9 {
                armor_enchant_chance_pct(enchant_level, full_body, config.safe_max, config.safe_max_full)
            } else {
                configured
            }
        }
    }
}

/// Canonical Chronicle 4 crystal yield when an item breaks on a failed enchant:
/// `floor(base / 2) + sum_step`, where weapon steps double above `+3` (`i >= 3`)
/// and armor steps triple above the safe threshold (`i >= 4` full-body, `i >= 3` normal).
/// Returns `0` for `base_crystals == 0` or ungraded items.
#[inline]
pub fn break_crystal_yield(
    base_crystals: u32,
    grade: &str,
    is_weapon: bool,
    is_full_body_armor: bool,
    enchant_level: i32,
) -> i32 {
    if base_crystals == 0 {
        return 0;
    }
    let Some((armor_bonus, weapon_bonus)) = crystal_bonus(grade) else {
        return 0;
    };
    let mut total = i64::from(base_crystals / 2);
    let lv = enchant_level.max(0);
    if is_weapon {
        let steps = if lv > 3 { 2 * i64::from(lv) - 3 } else { i64::from(lv) };
        total = total.saturating_add(i64::from(weapon_bonus).saturating_mul(steps));
    } else {
        let safe = if is_full_body_armor { 4 } else { 3 };
        let steps = if lv > safe {
            3 * i64::from(lv) - 2 * i64::from(safe)
        } else {
            i64::from(lv)
        };
        total = total.saturating_add(i64::from(armor_bonus).saturating_mul(steps));
    }
    total.clamp(0, i64::from(i32::MAX)) as i32
}

pub fn crystal_bonus(grade: &str) -> Option<(i32, i32)> {
    match grade {
        "D" => Some((11, 90)),
        "C" => Some((6, 45)),
        "B" => Some((11, 67)),
        "A" => Some((20, 145)),
        "S" => Some((25, 250)),
        _ => None,
    }
}

pub fn crystal_count(base: i32, grade: &str, is_weapon: bool, enchant_level: i32) -> i32 {
    if base <= 0 {
        return 0;
    }
    let Some((armor_bonus, weapon_bonus)) = crystal_bonus(grade) else {
        return base;
    };
    let level = enchant_level.max(0);
    if level <= 0 {
        return base;
    }
    if is_weapon {
        base + weapon_bonus * if level > 3 { 2 * level - 3 } else { level }
    } else {
        base + armor_bonus * if level > 3 { 3 * level - 6 } else { level }
    }
}

pub fn is_fishing_rod(self_id: i32) -> bool {
    matches!(self_id, 6529..=6534 | 7560)
}

/// Evaluates `target_item_crystal_type` for enchant scrolls/skills: item
/// grade and equipment category (`weapon` vs `armor`/accessory) must match.
#[inline]
pub fn valid_target_item_crystal_type(
    item_category: Option<&str>,
    required_target: Option<&str>,
    item_grade: &str,
    required_grade: &str,
) -> bool {
    let Some(cat) = item_category else {
        return false;
    };
    let expected_target = if cat == "weapon" { "weapon" } else { "armor" };
    if required_target != Some(expected_target) {
        return false;
    }
    item_grade.eq_ignore_ascii_case(required_grade)
}

/// Returns `(grade, target_category)` for verified enchant scroll skills
/// (`2006`/`2007`, `2015..=2022`, `2026..=2030`).
#[inline]
pub const fn enchant_skill_crystal_spec(skill_id: i32) -> Option<(&'static str, &'static str)> {
    match skill_id {
        2006 | 2027 => Some(("A", "weapon")),
        2007 => Some(("A", "armor")),
        2015 | 2028 => Some(("B", "weapon")),
        2016 => Some(("B", "armor")),
        2017 | 2029 => Some(("C", "weapon")),
        2018 => Some(("C", "armor")),
        2019 | 2030 => Some(("D", "weapon")),
        2020 => Some(("D", "armor")),
        2021 | 2026 => Some(("S", "weapon")),
        2022 => Some(("S", "armor")),
        _ => None,
    }
}

pub fn valid_enchant_target(
    category: Option<&str>,
    scroll_target: Option<&str>,
    item_grade: &str,
    scroll_grade: &str,
    self_id: i32,
    amount: i32,
) -> bool {
    if !valid_target_item_crystal_type(category, scroll_target, item_grade, scroll_grade) {
        return false;
    }
    if is_fishing_rod(self_id) || (7816..=7831).contains(&self_id) {
        return false;
    }
    amount == 1
}

pub fn is_safe_enchant(category: Option<&str>, slot: i32, level: i32, safe_max: i32, safe_max_full: i32) -> bool {
    if level < safe_max {
        return true;
    }
    category == Some("armor") && slot == 15 && level < safe_max_full
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_c4_crystal_counts_and_safe_thresholds() {
        assert_eq!(crystal_count(100, "B", true, 4), 100 + 67 * 5);
        assert_eq!(crystal_count(50, "A", false, 4), 50 + 20 * 6);
        assert_eq!(crystal_count(100, "A", true, 3), 100 + 145 * 3);
        assert!(is_safe_enchant(Some("armor"), 15, 3, 3, 4));
        assert!(!is_safe_enchant(Some("armor"), 10, 3, 3, 4));
    }

    #[test]
    fn resolves_scrolls_categories_chances_limits_and_break_yields() {
        let scroll_d = resolve_enchant_scroll(955).expect("D weapon scroll");
        assert_eq!(scroll_d.grade, "D");
        assert_eq!(scroll_d.target, EnchantTarget::Weapon);
        assert_eq!(scroll_d.scroll_type, EnchantScrollType::Normal);

        let blessed_s = resolve_enchant_scroll(6578).expect("S armor blessed scroll");
        assert_eq!(blessed_s.grade, "S");
        assert_eq!(blessed_s.target, EnchantTarget::Armor);
        assert_eq!(blessed_s.scroll_type, EnchantScrollType::Blessed);
        assert_eq!(resolve_enchant_scroll(57), None);

        assert_eq!(crystal_id_for_grade("d"), Some(1458));
        assert_eq!(crystal_id_for_grade("S"), Some(1462));
        assert_eq!(crystal_id_for_grade("none"), None);

        assert_eq!(enchant_category("Weapon.Sword"), Some(EnchantCategory::Weapon));
        assert_eq!(enchant_category("Armor.Heavy"), Some(EnchantCategory::Armor));
        assert_eq!(enchant_category("Armor.Jewel"), Some(EnchantCategory::Accessory));
        assert_eq!(enchant_category("Other.Potion"), None);

        let cfg = EnchantConfig::default();
        assert_eq!(
            enchant_chance(EnchantCategory::Weapon, EnchantScrollType::Normal, false, 1, false, 2, &cfg),
            100.0
        );
        assert_eq!(
            enchant_chance(EnchantCategory::Weapon, EnchantScrollType::Normal, false, 1, false, 3, &cfg),
            70.0
        );
        assert_eq!(
            enchant_chance(EnchantCategory::Weapon, EnchantScrollType::Normal, false, 1, false, 15, &cfg),
            35.0
        );
        // D-grade magic weapon uses fighter rate (70% / 35%); C+ uses mage rate (40% / 20%).
        assert_eq!(
            enchant_chance(EnchantCategory::Weapon, EnchantScrollType::Normal, true, 1, false, 3, &cfg),
            70.0
        );
        assert_eq!(
            enchant_chance(EnchantCategory::Weapon, EnchantScrollType::Normal, true, 2, false, 3, &cfg),
            40.0
        );
        assert_eq!(
            enchant_chance(EnchantCategory::Weapon, EnchantScrollType::Normal, true, 2, false, 15, &cfg),
            20.0
        );
        assert_eq!(
            enchant_chance(EnchantCategory::Armor, EnchantScrollType::Blessed, false, 2, false, 2, &cfg),
            100.0
        );
        assert!(
            (enchant_chance(EnchantCategory::Armor, EnchantScrollType::Blessed, false, 2, false, 3, &cfg)
                - (200.0 / 3.0))
                .abs()
                < 1e-9
        );
        assert!(
            (enchant_chance(EnchantCategory::Armor, EnchantScrollType::Blessed, false, 2, true, 3, &cfg)
                - 100.0)
                .abs()
                < 1e-9
        );
        assert!(
            (enchant_chance(EnchantCategory::Armor, EnchantScrollType::Blessed, false, 2, true, 4, &cfg)
                - (200.0 / 3.0))
                .abs()
                < 1e-9
        );
        assert!(
            (enchant_chance(EnchantCategory::Armor, EnchantScrollType::Normal, false, 2, false, 15, &cfg)
                - (100.0 / 14.0) * 0.5)
                .abs()
                < 1e-9
        );
        assert_eq!(
            enchant_chance(EnchantCategory::Armor, EnchantScrollType::Normal, false, 2, false, 20, &cfg),
            0.0
        );
        assert_eq!(armor_enchant_chance_pct(-1, false, -5, -5), 100.0);
        assert!(
            (enchant_chance(EnchantCategory::Accessory, EnchantScrollType::Crystal, false, 2, false, 4, &cfg)
                - (100.0 / 3.0))
                .abs()
                < 1e-9
        );
        assert_eq!(max_enchant_for(EnchantCategory::Weapon, &cfg), 32767);

        let capped = EnchantConfig { max_weapon: 16, ..cfg };
        assert_eq!(max_enchant_for(EnchantCategory::Weapon, &capped), 16);

        assert_eq!(break_crystal_yield(100, "D", true, false, 3), 50 + 90 * 3);
        assert_eq!(break_crystal_yield(1000, "A", true, false, 3), 500 + 145 * 3);
        assert_eq!(break_crystal_yield(101, "D", true, false, 0), 50); // floor(101/2)
        assert_eq!(break_crystal_yield(400, "A", false, false, 4), 200 + 20 * 6);
        assert_eq!(break_crystal_yield(400, "A", false, true, 4), 200 + 20 * 4);
        assert_eq!(break_crystal_yield(400, "A", false, true, 5), 200 + 20 * 7);
        assert_eq!(break_crystal_yield(0, "D", false, false, 3), 0);
        assert_eq!(break_crystal_yield(100, "NONE", true, false, 3), 0);

        // target_item_crystal_type controls.
        assert_eq!(enchant_skill_crystal_spec(2006), Some(("A", "weapon")));
        assert_eq!(enchant_skill_crystal_spec(2007), Some(("A", "armor")));
        assert_eq!(enchant_skill_crystal_spec(2026), Some(("S", "weapon")));
        assert_eq!(enchant_skill_crystal_spec(9999), None);
        assert!(valid_target_item_crystal_type(Some("weapon"), Some("weapon"), "A", "A"));
        assert!(valid_target_item_crystal_type(Some("accessory"), Some("armor"), "b", "B"));
        assert!(!valid_target_item_crystal_type(Some("weapon"), Some("weapon"), "B", "A"));
        assert!(!valid_target_item_crystal_type(Some("armor"), Some("weapon"), "A", "A"));
        assert!(!valid_target_item_crystal_type(None, Some("weapon"), "A", "A"));
    }
}
