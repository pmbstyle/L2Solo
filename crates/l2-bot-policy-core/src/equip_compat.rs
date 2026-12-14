//! Pure C4 class equipment compatibility profiles, interim/starter weapon rules,
//! and paperdoll slot conflict helpers.

#[derive(Debug, Clone, Copy)]
struct ClassProfileSpec {
    weapon_kinds: &'static [&'static str],
    preferred_weapon_kinds: Option<&'static [&'static str]>,
    interim_class_id: u32,
    interim_weapon_kinds: Option<&'static [&'static str]>,
    armor_style: &'static str,
    two_handed_weapon_kinds: &'static [&'static str],
    shield: bool,
    weapon_hint: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EquipmentProfile {
    pub base_class_id: Option<f64>,
    pub weapon_kinds: Vec<&'static str>,
    pub preferred_weapon_kinds: Vec<&'static str>,
    pub armor_style: &'static str,
    pub two_handed_weapon_kinds: Vec<&'static str>,
    pub shield: bool,
    pub weapon_hint: &'static str,
}

const ORC_SHAMAN_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Blunt"],
    preferred_weapon_kinds: None,
    interim_class_id: 49,
    interim_weapon_kinds: Some(&["Weapon.Blunt"]),
    armor_style: "heavy",
    two_handed_weapon_kinds: &[],
    shield: true,
    weapon_hint: "one_handed_blunt",
};

const HUMAN_WARRIOR_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.GreatSword", "Weapon.Pole"],
    preferred_weapon_kinds: Some(&["Weapon.GreatSword"]),
    interim_class_id: 0,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &["Weapon.GreatSword", "Weapon.Pole"],
    shield: false,
    weapon_hint: "two_handed_sword_or_polearm",
};

const GLADIATOR_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Dual"],
    preferred_weapon_kinds: Some(&["Weapon.Dual"]),
    interim_class_id: 1,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &["Weapon.Dual"],
    shield: false,
    weapon_hint: "dual_swords",
};

const WARLORD_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Pole"],
    preferred_weapon_kinds: None,
    interim_class_id: 0,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &["Weapon.Pole"],
    shield: false,
    weapon_hint: "polearm",
};

const SWORDSINGER_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Sword", "Weapon.Blunt"],
    preferred_weapon_kinds: None,
    interim_class_id: 0,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &[],
    shield: true,
    weapon_hint: "melee_sword_or_blunt",
};

const BLADEDANCER_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Dual"],
    preferred_weapon_kinds: None,
    interim_class_id: 32,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &["Weapon.Dual"],
    shield: false,
    weapon_hint: "dual_swords",
};

const ONE_HANDED_BLUNT_HEAVY_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Blunt"],
    preferred_weapon_kinds: None,
    interim_class_id: 0,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &[],
    shield: true,
    weapon_hint: "one_handed_blunt",
};

const DESTROYER_LINE_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.GreatSword", "Weapon.Blunt", "Weapon.Pole"],
    preferred_weapon_kinds: Some(&["Weapon.GreatSword"]),
    interim_class_id: 0,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &["Weapon.GreatSword", "Weapon.Blunt", "Weapon.Pole"],
    shield: false,
    weapon_hint: "two_handed_sword_or_blunt",
};

const TYRANT_LINE_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Fist", "Weapon.DualFist"],
    preferred_weapon_kinds: Some(&["Weapon.DualFist"]),
    interim_class_id: 0,
    interim_weapon_kinds: None,
    armor_style: "light",
    two_handed_weapon_kinds: &["Weapon.DualFist"],
    shield: false,
    weapon_hint: "dual_fist",
};

const DWARF_SECOND_LINE_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Blunt", "Weapon.Pole"],
    preferred_weapon_kinds: Some(&["Weapon.Blunt"]),
    interim_class_id: 0,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &["Weapon.Pole"],
    shield: true,
    weapon_hint: "one_handed_blunt",
};

fn third_class_parent(class_id: u32) -> Option<u32> {
    match class_id {
        88 => Some(2),
        89 => Some(3),
        90 => Some(5),
        91 => Some(6),
        92 => Some(9),
        93 => Some(8),
        94 => Some(12),
        95 => Some(13),
        96 => Some(14),
        97 => Some(16),
        98 => Some(17),
        99 => Some(20),
        100 => Some(21),
        101 => Some(23),
        102 => Some(24),
        103 => Some(27),
        104 => Some(28),
        105 => Some(30),
        106 => Some(33),
        107 => Some(34),
        108 => Some(36),
        109 => Some(37),
        110 => Some(40),
        111 => Some(41),
        112 => Some(43),
        113 => Some(46),
        114 => Some(48),
        115 => Some(51),
        116 => Some(52),
        117 => Some(55),
        118 => Some(57),
        _ => None,
    }
}

fn class_profile(base_id: u32) -> Option<&'static ClassProfileSpec> {
    match base_id {
        1 => Some(&HUMAN_WARRIOR_PROFILE),
        2 => Some(&GLADIATOR_PROFILE),
        3 => Some(&WARLORD_PROFILE),
        21 => Some(&SWORDSINGER_PROFILE),
        34 => Some(&BLADEDANCER_PROFILE),
        44 | 53 => Some(&ONE_HANDED_BLUNT_HEAVY_PROFILE),
        45 | 46 => Some(&DESTROYER_LINE_PROFILE),
        47 | 48 => Some(&TYRANT_LINE_PROFILE),
        50 | 51 | 52 => Some(&ORC_SHAMAN_PROFILE),
        54 | 55 | 56 | 57 => Some(&DWARF_SECOND_LINE_PROFILE),
        _ => None,
    }
}

fn starter_weapon_kinds(base_id: u32) -> &'static [&'static str] {
    match base_id {
        49 => &["Weapon.Fist", "Weapon.DualFist"],
        _ => &[],
    }
}

/// Normalizes a class ID (resolving third-class IDs 88..=118 to their parent second class).
pub fn base_class_id(class_id: Option<f64>) -> Option<f64> {
    let value = class_id?;
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 {
        return None;
    }
    if value <= f64::from(u32::MAX) {
        let id = value as u32;
        if let Some(parent) = third_class_parent(id) {
            return Some(f64::from(parent));
        }
    }
    Some(value)
}

fn base_class_id_u32(class_id: Option<f64>) -> Option<u32> {
    let base = base_class_id(class_id)?;
    if base <= f64::from(u32::MAX) {
        Some(base as u32)
    } else {
        None
    }
}

pub fn is_caster_role(role: &str, class_id: Option<f64>) -> bool {
    if role == "mage" || role == "healer" {
        return true;
    }
    if role == "buffer" {
        return match base_class_id(class_id) {
            None => true,
            Some(base) => base == 17.0 || base == 49.0,
        };
    }
    false
}

fn role_profile(role: &str, class_id: Option<f64>) -> ClassProfileSpec {
    if role == "archer" {
        return ClassProfileSpec {
            weapon_kinds: &["Weapon.Bow"],
            preferred_weapon_kinds: None,
            interim_class_id: 0,
            interim_weapon_kinds: None,
            armor_style: "light",
            two_handed_weapon_kinds: &["Weapon.Bow"],
            shield: false,
            weapon_hint: "bow",
        };
    }
    if role == "dagger" {
        return ClassProfileSpec {
            weapon_kinds: &["Weapon.Knife"],
            preferred_weapon_kinds: None,
            interim_class_id: 0,
            interim_weapon_kinds: None,
            armor_style: "light",
            two_handed_weapon_kinds: &[],
            shield: false,
            weapon_hint: "dagger",
        };
    }
    if is_caster_role(role, class_id) {
        return ClassProfileSpec {
            weapon_kinds: &["Weapon.Etc", "Weapon.Sword", "Weapon.Blunt"],
            preferred_weapon_kinds: None,
            interim_class_id: 0,
            interim_weapon_kinds: None,
            armor_style: "robe",
            two_handed_weapon_kinds: &["Weapon.Etc", "Weapon.Sword", "Weapon.Blunt"],
            shield: false,
            weapon_hint: "caster_weapon",
        };
    }
    if role == "buffer" {
        return ClassProfileSpec {
            weapon_kinds: &["Weapon.Sword", "Weapon.Blunt"],
            preferred_weapon_kinds: None,
            interim_class_id: 0,
            interim_weapon_kinds: None,
            armor_style: "heavy",
            two_handed_weapon_kinds: &[],
            shield: true,
            weapon_hint: "one_handed_sword_or_blunt",
        };
    }

    let weapon_hint = if role == "spoiler" || role == "crafter" {
        "one_handed_blunt"
    } else {
        "one_handed_sword_or_blunt"
    };
    ClassProfileSpec {
        weapon_kinds: &["Weapon.Sword", "Weapon.Blunt"],
        preferred_weapon_kinds: None,
        interim_class_id: 0,
        interim_weapon_kinds: None,
        armor_style: "heavy",
        two_handed_weapon_kinds: &[],
        shield: !matches!(role, "mage" | "healer" | "archer" | "dagger"),
        weapon_hint,
    }
}

pub fn profile_for(role: &str, class_id: Option<f64>) -> EquipmentProfile {
    let base_f = base_class_id(class_id);
    let base_u = base_class_id_u32(class_id);
    let fallback;
    let profile = match base_u.and_then(class_profile) {
        Some(explicit) => explicit,
        None => {
            fallback = role_profile(role, class_id);
            &fallback
        }
    };
    let starter = base_u.map_or(&[][..], starter_weapon_kinds);
    let mut weapon_kinds = profile.weapon_kinds.to_vec();
    weapon_kinds.extend_from_slice(starter);

    let preferred_weapon_kinds = profile
        .preferred_weapon_kinds
        .unwrap_or(profile.weapon_kinds)
        .to_vec();

    let mut two_handed_weapon_kinds = profile.two_handed_weapon_kinds.to_vec();
    for &kind in starter {
        if kind == "Weapon.DualFist" {
            two_handed_weapon_kinds.push(kind);
        }
    }

    EquipmentProfile {
        base_class_id: base_f,
        weapon_kinds,
        preferred_weapon_kinds,
        armor_style: profile.armor_style,
        two_handed_weapon_kinds,
        shield: profile.shield,
        weapon_hint: profile.weapon_hint,
    }
}

pub fn weapon_kinds_for(role: &str, class_id: Option<f64>) -> Vec<&'static str> {
    profile_for(role, class_id).weapon_kinds
}

pub fn preferred_weapon_kinds_for(role: &str, class_id: Option<f64>) -> Vec<&'static str> {
    profile_for(role, class_id).preferred_weapon_kinds
}

pub fn is_starter_weapon_kind(kind: Option<&str>, class_id: Option<f64>) -> bool {
    let Some(kind_str) = kind else {
        return false;
    };
    let Some(base_u) = base_class_id_u32(class_id) else {
        return false;
    };
    starter_weapon_kinds(base_u).contains(&kind_str)
}

pub fn interim_class_id_for(class_id: Option<f64>) -> u32 {
    base_class_id_u32(class_id)
        .and_then(class_profile)
        .map_or(0, |p| p.interim_class_id)
}

pub fn is_interim_weapon_kind(kind: Option<&str>, class_id: Option<f64>) -> bool {
    let Some(profile) = base_class_id_u32(class_id).and_then(class_profile) else {
        return false;
    };
    let interim = profile.interim_class_id;
    if interim == 0 || is_starter_weapon_kind(kind, Some(f64::from(interim))) {
        return false;
    }
    match profile.interim_weapon_kinds {
        None => true,
        Some(allowed) => kind.is_some_and(|k| allowed.contains(&k)),
    }
}

pub fn armor_style_for(role: &str, class_id: Option<f64>) -> &'static str {
    profile_for(role, class_id).armor_style
}

pub fn armor_kind_for(role: &str, class_id: Option<f64>) -> &'static str {
    match armor_style_for(role, class_id) {
        "robe" => "Armor.Fabric",
        "light" => "Armor.Leather",
        _ => "Armor.Chain",
    }
}

pub fn allows_two_handed_weapon(kind: Option<&str>, role: &str, class_id: Option<f64>) -> bool {
    let Some(kind_str) = kind else {
        return false;
    };
    profile_for(role, class_id)
        .two_handed_weapon_kinds
        .contains(&kind_str)
}

pub fn uses_shield(role: &str, class_id: Option<f64>) -> bool {
    profile_for(role, class_id).shield
}

pub fn weapon_hint_for(role: &str, class_id: Option<f64>) -> &'static str {
    profile_for(role, class_id).weapon_hint
}

pub fn is_weapon_slot(slot: f64) -> bool {
    slot == 7.0 || slot == 14.0
}

pub fn equipment_slot_key(slot: f64) -> String {
    if is_weapon_slot(slot) {
        return "weapon".to_string();
    }
    if slot.is_nan() {
        return "NaN".to_string();
    }
    if slot.is_infinite() {
        return if slot.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if slot == 0.0 {
        return "0".to_string();
    }
    slot.to_string()
}

pub fn equipment_replacement_conflict(slot: f64, worn_slot: f64) -> bool {
    slot == worn_slot
        || (is_weapon_slot(slot) && is_weapon_slot(worn_slot))
        || (slot == 14.0 && worn_slot == 8.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_third_classes_and_rejects_invalid_ids() {
        assert_eq!(base_class_id(None), None);
        assert_eq!(base_class_id(Some(-1.0)), None);
        assert_eq!(base_class_id(Some(1.5)), None);
        assert_eq!(base_class_id(Some(f64::NAN)), None);
        assert_eq!(base_class_id(Some(f64::INFINITY)), None);
        assert_eq!(base_class_id(Some(0.0)), Some(0.0));
        assert_eq!(base_class_id(Some(88.0)), Some(2.0));
        assert_eq!(base_class_id(Some(115.0)), Some(51.0));
        assert_eq!(base_class_id(Some(118.0)), Some(57.0));
        assert_eq!(base_class_id(Some(50.0)), Some(50.0));
    }

    #[test]
    fn third_classes_inherit_parent_profile() {
        for (third, parent) in [
            (88, 2),
            (89, 3),
            (100, 21),
            (107, 34),
            (113, 46),
            (114, 48),
            (115, 51),
            (116, 52),
            (117, 55),
            (118, 57),
        ] {
            assert_eq!(
                profile_for("dps", Some(f64::from(third))),
                profile_for("dps", Some(f64::from(parent))),
                "third class {third} must match parent {parent}"
            );
        }
    }

    #[test]
    fn orc_mystic_and_shaman_starter_and_interim_rules() {
        assert!(is_caster_role("buffer", Some(49.0)));
        assert!(is_caster_role("buffer", Some(17.0)));
        assert!(is_caster_role("buffer", None));
        assert!(!is_caster_role("buffer", Some(50.0)));
        assert!(!is_caster_role("buffer", Some(21.0)));

        let mystic = profile_for("buffer", Some(49.0));
        assert_eq!(
            mystic.weapon_kinds,
            vec![
                "Weapon.Etc",
                "Weapon.Sword",
                "Weapon.Blunt",
                "Weapon.Fist",
                "Weapon.DualFist"
            ]
        );
        assert_eq!(
            mystic.preferred_weapon_kinds,
            vec!["Weapon.Etc", "Weapon.Sword", "Weapon.Blunt"]
        );
        assert!(mystic.two_handed_weapon_kinds.contains(&"Weapon.DualFist"));
        assert!(is_starter_weapon_kind(Some("Weapon.DualFist"), Some(49.0)));
        assert!(!is_starter_weapon_kind(Some("Weapon.Blunt"), Some(49.0)));

        assert_eq!(interim_class_id_for(Some(50.0)), 49);
        assert!(is_interim_weapon_kind(Some("Weapon.Blunt"), Some(50.0)));
        assert!(!is_interim_weapon_kind(Some("Weapon.Sword"), Some(50.0)));
        assert!(!is_interim_weapon_kind(Some("Weapon.DualFist"), Some(50.0)));
        assert!(!is_interim_weapon_kind(Some("Weapon.Fist"), Some(50.0)));

        // Gladiator keeps any non-starter interim weapon kind (interimWeaponKinds is None).
        assert_eq!(interim_class_id_for(Some(2.0)), 1);
        assert!(is_interim_weapon_kind(Some("Weapon.GreatSword"), Some(2.0)));
        assert!(is_interim_weapon_kind(None, Some(2.0)));
    }

    #[test]
    fn armor_and_weapon_slot_rules() {
        assert_eq!(armor_kind_for("mage", Some(12.0)), "Armor.Fabric");
        assert_eq!(armor_kind_for("archer", Some(9.0)), "Armor.Leather");
        assert_eq!(armor_kind_for("dps", Some(47.0)), "Armor.Leather");
        assert_eq!(armor_kind_for("buffer", Some(50.0)), "Armor.Chain");
        assert_eq!(armor_kind_for("buffer", Some(21.0)), "Armor.Chain");
        assert!(!uses_shield("dps", Some(2.0)));
        assert!(uses_shield("buffer", Some(50.0)));
        assert!(allows_two_handed_weapon(
            Some("Weapon.Pole"),
            "spoiler",
            Some(55.0)
        ));
        assert!(!allows_two_handed_weapon(
            Some("Weapon.Blunt"),
            "spoiler",
            Some(55.0)
        ));

        assert!(is_weapon_slot(7.0));
        assert!(is_weapon_slot(14.0));
        assert!(!is_weapon_slot(8.0));
        assert_eq!(equipment_slot_key(7.0), "weapon");
        assert_eq!(equipment_slot_key(14.0), "weapon");
        assert_eq!(equipment_slot_key(10.0), "10");
        assert_eq!(equipment_slot_key(-0.0), "0");
        assert_eq!(equipment_slot_key(f64::NAN), "NaN");
        assert_eq!(equipment_slot_key(f64::INFINITY), "Infinity");

        assert!(equipment_replacement_conflict(7.0, 14.0));
        assert!(equipment_replacement_conflict(14.0, 8.0));
        assert!(!equipment_replacement_conflict(7.0, 8.0));
        assert!(!equipment_replacement_conflict(f64::NAN, f64::NAN));
    }
}
