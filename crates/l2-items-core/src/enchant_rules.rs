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

impl Default for EnchantConfig {
    fn default() -> Self {
        Self {
            weapon_chance: 66.0,
            mage_weapon_chance: 40.0,
            armor_chance: 52.0,
            accessory_chance: 54.0,
            blessed_weapon_chance: 66.0,
            blessed_mage_weapon_chance: 40.0,
            blessed_armor_chance: 52.0,
            blessed_accessory_chance: 54.0,
            crystal_weapon_chance: 66.0,
            crystal_mage_weapon_chance: 40.0,
            crystal_armor_chance: 52.0,
            crystal_accessory_chance: 54.0,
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

#[inline]
pub fn enchant_chance(
    category: EnchantCategory,
    scroll_type: EnchantScrollType,
    is_magic_weapon: bool,
    config: &EnchantConfig,
) -> f64 {
    match (category, scroll_type, is_magic_weapon) {
        (EnchantCategory::Weapon, EnchantScrollType::Normal, true) => config.mage_weapon_chance,
        (EnchantCategory::Weapon, EnchantScrollType::Blessed, true) => {
            config.blessed_mage_weapon_chance
        }
        (EnchantCategory::Weapon, EnchantScrollType::Crystal, true) => {
            config.crystal_mage_weapon_chance
        }
        (EnchantCategory::Weapon, EnchantScrollType::Normal, false) => config.weapon_chance,
        (EnchantCategory::Weapon, EnchantScrollType::Blessed, false) => config.blessed_weapon_chance,
        (EnchantCategory::Weapon, EnchantScrollType::Crystal, false) => config.crystal_weapon_chance,
        (EnchantCategory::Armor, EnchantScrollType::Normal, _) => config.armor_chance,
        (EnchantCategory::Armor, EnchantScrollType::Blessed, _) => config.blessed_armor_chance,
        (EnchantCategory::Armor, EnchantScrollType::Crystal, _) => config.crystal_armor_chance,
        (EnchantCategory::Accessory, EnchantScrollType::Normal, _) => config.accessory_chance,
        (EnchantCategory::Accessory, EnchantScrollType::Blessed, _) => {
            config.blessed_accessory_chance
        }
        (EnchantCategory::Accessory, EnchantScrollType::Crystal, _) => {
            config.crystal_accessory_chance
        }
    }
}

#[inline]
pub fn break_crystal_yield(
    base_crystals: u32,
    grade: &str,
    is_weapon: bool,
    enchant_level: i32,
) -> i32 {
    let total = crystal_count(base_crystals as i32, grade, is_weapon, enchant_level);
    let penalty = (base_crystals as i32 + 1) / 2;
    (total - penalty).max(1)
}

pub fn crystal_bonus(grade: &str) -> Option<(i32, i32)> {
    match grade {
        "D" => Some((11, 90)),
        "C" => Some((6, 45)),
        "B" => Some((11, 67)),
        "A" => Some((19, 144)),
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

pub fn valid_enchant_target(
    category: Option<&str>,
    scroll_target: Option<&str>,
    item_grade: &str,
    scroll_grade: &str,
    self_id: i32,
    amount: i32,
) -> bool {
    let Some(cat) = category else {
        return false;
    };
    let expected_target = if cat == "weapon" { "weapon" } else { "armor" };
    if scroll_target != Some(expected_target) {
        return false;
    }
    if !item_grade.eq_ignore_ascii_case(scroll_grade) {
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
        assert_eq!(crystal_count(50, "A", false, 4), 50 + 19 * 6);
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
        assert_eq!(enchant_chance(EnchantCategory::Weapon, EnchantScrollType::Normal, false, &cfg), 66.0);
        assert_eq!(enchant_chance(EnchantCategory::Weapon, EnchantScrollType::Normal, true, &cfg), 40.0);
        assert_eq!(enchant_chance(EnchantCategory::Armor, EnchantScrollType::Blessed, false, &cfg), 52.0);
        assert_eq!(enchant_chance(EnchantCategory::Accessory, EnchantScrollType::Crystal, false, &cfg), 54.0);
        assert_eq!(max_enchant_for(EnchantCategory::Weapon, &cfg), 32767);

        let capped = EnchantConfig { max_weapon: 16, ..cfg };
        assert_eq!(max_enchant_for(EnchantCategory::Weapon, &capped), 16);

        assert_eq!(break_crystal_yield(100, "D", true, 3), 100 + 90 * 3 - 50);
        assert_eq!(break_crystal_yield(0, "D", false, 3), 1);
    }
}
