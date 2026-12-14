//! Pure-safe Rust Chronicle 4 bot role classification, weapon/armor compatibility,
//! armor set optimization, and gear planning kernels.

use std::collections::{HashMap, HashSet};

use crate::{f64_cmp_asc, f64_cmp_desc, f64_key, js_clamp};

pub const ROLE_HEALER_CLASSES: &[i64] = &[15, 16, 29, 30, 42, 43];
pub const ROLE_BUFFER_CLASSES: &[i64] = &[17, 21, 34, 49, 50, 51, 52];
pub const ROLE_TANK_CLASSES: &[i64] = &[4, 5, 6, 19, 20, 32, 33];
pub const ROLE_DAGGER_CLASSES: &[i64] = &[7, 8, 23, 35, 36];
pub const ROLE_ARCHER_CLASSES: &[i64] = &[9, 22, 24, 37];
pub const ROLE_MAGE_CLASSES: &[i64] = &[10, 11, 12, 13, 14, 25, 26, 27, 28, 38, 39, 40, 41];
pub const ROLE_SPOILER_CLASSES: &[i64] = &[53, 54, 55];
pub const ROLE_CRAFTER_CLASSES: &[i64] = &[56, 57];

pub const SUMMONER_CLASSES: &[i64] = &[14, 28, 41];
pub const DWARF_CLASS_IDS: &[i64] = &[53, 54, 55, 56, 57, 117, 118];
pub const SPOILER_CLASS_IDS: &[i64] = &[53, 54, 55, 117];
pub const CRAFTER_CLASS_IDS: &[i64] = &[56, 57, 118];
pub const CASTER_BUFFER_CLASSES: &[i64] = &[17, 49, 50, 51, 52];
pub const PARTY_MUSIC_CLASSES: &[i64] = &[21, 34];
pub const NECROMANCER_CLASSES: &[i64] = &[13];
pub const CHANTER_TABLE_CLASSES: &[i64] = &[49, 50, 51, 52];
pub const SPLIT_KIT_CLASSES: &[i64] = &[7, 11, 22, 26, 35, 39];

pub const ARMOR_POLICY_SLOTS: &[i32] = &[6, 9, 10, 11, 12, 15];

pub const SLOT_EARRING_RIGHT: i32 = 1;
pub const SLOT_EARRING_LEFT: i32 = 2;
pub const SLOT_NECKLACE: i32 = 3;
pub const SLOT_RING_RIGHT: i32 = 4;
pub const SLOT_RING_LEFT: i32 = 5;
pub const SLOT_HEAD: i32 = 6;
pub const SLOT_WEAPON: i32 = 7;
pub const SLOT_SHIELD: i32 = 8;
pub const SLOT_HANDS: i32 = 9;
pub const SLOT_CHEST: i32 = 10;
pub const SLOT_PANTS: i32 = 11;
pub const SLOT_FEET: i32 = 12;
pub const SLOT_DUAL: i32 = 14;
pub const SLOT_FULL_ARMOR: i32 = 15;

pub const RANK_ORDER: &[&str] = &["none", "d", "c", "b", "a", "s"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GradeBand {
    pub rank: &'static str,
    pub min: i32,
    pub max: i32,
}

pub const GRADE_BANDS: &[GradeBand] = &[
    GradeBand { rank: "none", min: 1, max: 19 },
    GradeBand { rank: "d", min: 20, max: 39 },
    GradeBand { rank: "c", min: 40, max: 51 },
    GradeBand { rank: "b", min: 52, max: 60 },
    GradeBand { rank: "a", min: 61, max: 75 },
    GradeBand { rank: "s", min: 76, max: 99 },
];

pub const NO_GRADE_PRICE_CAPS: &[(i32, f64)] = &[
    (5, 1000.0),
    (10, 12500.0),
    (15, 33600.0),
    (19, 66600.0),
];

/// Third-class to second-class parent mapping (Chronicle 4 class IDs 88..=118).
pub fn third_class_parent(class_id: i64) -> Option<i64> {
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

pub fn second_prof_options(class_id: i64) -> &'static [i64] {
    match class_id {
        1 => &[2, 3],
        4 => &[5, 6],
        7 => &[8, 9],
        11 => &[12, 13, 14],
        15 => &[16, 17],
        19 => &[20, 21],
        22 => &[23, 24],
        26 => &[27, 28],
        29 => &[30],
        32 => &[33, 34],
        35 => &[36, 37],
        39 => &[40, 41],
        42 => &[43],
        45 => &[46],
        47 => &[48],
        50 => &[51, 52],
        54 => &[55],
        56 => &[57],
        _ => &[],
    }
}

/// Deterministic FNV-1a + Murmur3 finalizer matching `BotClassProgression.futureClass`.
pub fn future_class(class_id: i64, seed: i64) -> Option<i64> {
    let options = second_prof_options(class_id);
    if options.is_empty() {
        return None;
    }
    let branch_seed = format!("{seed}:second:{class_id}");
    let mut hash: u32 = 2166136261;
    for &b in branch_seed.as_bytes() {
        hash ^= b as u32;
        hash = hash.wrapping_mul(16777619);
    }
    hash = (hash ^ (hash >> 16)).wrapping_mul(2246822507);
    hash = (hash ^ (hash >> 13)).wrapping_mul(3266489909);
    let idx = ((hash ^ (hash >> 16)) as usize) % options.len();
    Some(options[idx])
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ActorRoleInput {
    pub class_id: Option<i64>,
    pub level: Option<f64>,
    pub bot_character_id: Option<i64>,
}

#[inline]
pub fn role_class_id(class_id: Option<i64>) -> Option<i64> {
    let cid = class_id?;
    if cid < 0 {
        return None;
    }
    match third_class_parent(cid) {
        Some(parent) if parent != 0 => Some(parent),
        _ => Some(cid),
    }
}

#[inline]
pub fn base_class_id(class_id: Option<i64>) -> Option<i64> {
    role_class_id(class_id)
}

pub fn kit_class_id(input: &ActorRoleInput) -> Option<i64> {
    let cid = role_class_id(input.class_id)?;
    if !SPLIT_KIT_CLASSES.contains(&cid) {
        return None;
    }
    let bot_id = input.bot_character_id.filter(|&id| id > 0)?;
    future_class(cid, bot_id)
}

pub fn is_spoiler(input: &ActorRoleInput) -> bool {
    let Some(cid) = input.class_id.filter(|&c| c >= 0) else {
        return false;
    };
    let base = role_class_id(Some(cid));
    if SPOILER_CLASS_IDS.contains(&cid) || base.map_or(false, |b| SPOILER_CLASS_IDS.contains(&b)) {
        return true;
    }
    DWARF_CLASS_IDS.contains(&cid)
        && input
            .level
            .map_or(false, |lv| lv.is_finite() && lv > 0.0 && lv < 40.0)
}

#[inline]
pub fn is_crafter_class(class_id: Option<i64>) -> bool {
    class_id.map_or(false, |c| CRAFTER_CLASS_IDS.contains(&c))
}

pub fn infer_role(input: &ActorRoleInput) -> &'static str {
    if let Some(future) = kit_class_id(input) {
        return infer_role(&ActorRoleInput {
            class_id: Some(future),
            level: None,
            bot_character_id: None,
        });
    }
    let Some(cid) = role_class_id(input.class_id) else {
        return "dps";
    };
    if is_spoiler(input) {
        return "spoiler";
    }
    if ROLE_HEALER_CLASSES.contains(&cid) {
        return "healer";
    }
    if ROLE_BUFFER_CLASSES.contains(&cid) {
        return "buffer";
    }
    if ROLE_TANK_CLASSES.contains(&cid) {
        return "tank";
    }
    if ROLE_DAGGER_CLASSES.contains(&cid) {
        return "dagger";
    }
    if ROLE_ARCHER_CLASSES.contains(&cid) {
        return "archer";
    }
    if ROLE_MAGE_CLASSES.contains(&cid) {
        return "mage";
    }
    if ROLE_CRAFTER_CLASSES.contains(&cid) {
        return "crafter";
    }
    "dps"
}

pub fn table_role_for(
    explicit_role: Option<&str>,
    fallback_class_id: Option<i64>,
    raw_class_id: Option<i64>,
    character_id: Option<i64>,
) -> String {
    let role_owned: String;
    let role: &str = match explicit_role.filter(|s| !s.is_empty()) {
        Some(r) => r,
        None => {
            role_owned = infer_role(&ActorRoleInput {
                class_id: Some(fallback_class_id.unwrap_or(0)),
                level: None,
                bot_character_id: character_id,
            })
            .to_string();
            &role_owned
        }
    };
    let table_role = match role {
        "melee" => "dps",
        "nuker" => "mage",
        "crafter" => "spoiler",
        other => other,
    };
    let cid = role_class_id(raw_class_id);
    if table_role == "mage"
        && is_summoner(&ActorRoleInput {
            class_id: cid,
            level: None,
            bot_character_id: character_id,
        })
    {
        return "summoner".to_string();
    }
    if table_role == "buffer" && cid.map_or(false, |c| CHANTER_TABLE_CLASSES.contains(&c)) {
        return "chanter".to_string();
    }
    table_role.to_string()
}

pub fn is_role(input: &ActorRoleInput, role: &str) -> bool {
    if role == "spoiler" {
        return is_spoiler(input);
    }
    if role == "crafter" && is_spoiler(input) {
        return false;
    }
    let Some(cid) = role_class_id(input.class_id) else {
        return false;
    };
    match role {
        "healer" => ROLE_HEALER_CLASSES.contains(&cid),
        "buffer" => ROLE_BUFFER_CLASSES.contains(&cid),
        "tank" => ROLE_TANK_CLASSES.contains(&cid),
        "dagger" => ROLE_DAGGER_CLASSES.contains(&cid),
        "archer" => ROLE_ARCHER_CLASSES.contains(&cid),
        "mage" => ROLE_MAGE_CLASSES.contains(&cid),
        "spoiler" => ROLE_SPOILER_CLASSES.contains(&cid),
        "crafter" => ROLE_CRAFTER_CLASSES.contains(&cid),
        _ => false,
    }
}

pub fn combat_role_for(input: &ActorRoleInput) -> &'static str {
    if is_spoiler(input) {
        return "spoiler";
    }
    let role = infer_role(input);
    if role == "crafter"
        && input
            .class_id
            .map_or(false, |c| DWARF_CLASS_IDS.contains(&c))
    {
        "dps"
    } else {
        role
    }
}

#[inline]
pub fn is_healer(input: &ActorRoleInput) -> bool {
    is_role(input, "healer")
}

pub fn uses_caster_weapon_combat(input: &ActorRoleInput) -> bool {
    let role = infer_role(input);
    role == "mage" || role == "healer" || role_class_id(input.class_id) == Some(17)
}

#[inline]
pub fn is_tank(input: &ActorRoleInput) -> bool {
    is_role(input, "tank")
}

pub fn is_summoner(input: &ActorRoleInput) -> bool {
    let cid = kit_class_id(input).or_else(|| role_class_id(input.class_id));
    cid.map_or(false, |c| SUMMONER_CLASSES.contains(&c))
}

#[inline]
pub fn is_necromancer(class_id: Option<i64>) -> bool {
    role_class_id(class_id).map_or(false, |c| NECROMANCER_CLASSES.contains(&c))
}

#[inline]
pub fn can_buff(input: &ActorRoleInput) -> bool {
    is_role(input, "buffer")
}

#[inline]
pub fn is_healing_buffer(class_id: Option<i64>) -> bool {
    role_class_id(class_id).map_or(false, |c| CASTER_BUFFER_CLASSES.contains(&c))
}

#[inline]
pub fn is_party_music_fighter(class_id: Option<i64>) -> bool {
    role_class_id(class_id).map_or(false, |c| PARTY_MUSIC_CLASSES.contains(&c))
}

#[inline]
pub fn is_party_caster_support(input: &ActorRoleInput) -> bool {
    is_healer(input) || is_healing_buffer(input.class_id)
}

pub fn should_rest_for_mana(input: &ActorRoleInput) -> bool {
    let role = infer_role(input);
    matches!(role, "mage" | "archer" | "healer")
        || (role == "buffer" && is_healing_buffer(input.class_id))
}

pub fn needs_party_mana_recovery(input: &ActorRoleInput) -> bool {
    should_rest_for_mana(input)
        || is_party_music_fighter(input.class_id)
        || infer_role(input) == "tank"
}

#[inline]
pub fn is_ranged_role(role: &str) -> bool {
    role == "archer" || role == "mage"
}

pub fn party_role_stance(role: &str) -> &'static str {
    match role {
        "healer" => "support",
        "buffer" => "buff_support",
        "tank" => "protector",
        "dagger" => "flank_assist",
        "archer" | "mage" => "ranged_assist",
        _ => "assist",
    }
}

// ---------------------------------------------------------------------------
// Weapon & Equipment Compatibility
// ---------------------------------------------------------------------------

const CASTER_WEAPON_PHRASES: &[&[u8]] = &[
    b"staff",
    b"wand",
    b"rod",
    b"spellbook",
    b"voodoo",
    b"scroll",
    b"arcana mace",
    b"branch of the mother tree",
    b"heavy doom hammer",
    b"heavy doom axe",
    b"pa'agrian hammer",
    b"pa'agrian axe",
];

#[inline]
fn is_js_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Exact equivalent of JS `/\b(staff|wand|...|pa'agrian (?:hammer|axe))\b/i`.
pub fn matches_caster_weapon_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let len = bytes.len();
    for &phrase in CASTER_WEAPON_PHRASES {
        let plen = phrase.len();
        if plen > len {
            continue;
        }
        let mut i = 0;
        while i + plen <= len {
            let left_ok = i == 0 || !is_js_word_byte(bytes[i - 1]);
            if left_ok && bytes[i..i + plen].eq_ignore_ascii_case(phrase) {
                let right_ok = i + plen == len || !is_js_word_byte(bytes[i + plen]);
                if right_ok {
                    return true;
                }
            }
            i += 1;
        }
    }
    false
}

pub fn is_caster_role(role: &str, class_id: Option<i64>) -> bool {
    if role == "mage" || role == "healer" {
        return true;
    }
    if role == "buffer" {
        return matches!(base_class_id(class_id), None | Some(17) | Some(49));
    }
    false
}

#[inline]
pub fn is_fist_class(class_id: Option<i64>) -> bool {
    matches!(base_class_id(class_id), Some(47) | Some(48))
}

pub fn is_caster_weapon(kind: &str, name: &str, p_atk: f64, m_atk: f64) -> bool {
    if kind == "Weapon.Etc" {
        return true;
    }
    if kind != "Weapon.Sword" && kind != "Weapon.Blunt" {
        return false;
    }
    if matches_caster_weapon_name(name) {
        return true;
    }
    let physical = if p_atk > 0.0 { p_atk } else { 0.0 };
    let magical = if m_atk > 0.0 { m_atk } else { 0.0 };
    magical > 0.0
        && (magical >= physical || (physical >= 40.0 && magical >= physical * 0.8))
}

#[inline]
pub fn has_melee_weapon(kind: &str, name: &str, p_atk: f64, m_atk: f64) -> bool {
    kind.starts_with("Weapon.")
        && kind != "Weapon.Bow"
        && !is_caster_weapon(kind, name, p_atk, m_atk)
}

#[inline]
pub fn score_weapon(p_atk: f64, m_atk: f64, role: &str, class_id: Option<i64>) -> f64 {
    let physical = if p_atk.is_finite() { p_atk } else { 0.0 };
    let magical = if m_atk.is_finite() { m_atk } else { 0.0 };
    if is_caster_role(role, class_id) {
        magical * 3.0 + physical
    } else {
        physical * 2.0 + magical
    }
}

#[derive(Debug, Clone)]
pub struct EquipmentProfile {
    pub weapon_kinds: Vec<&'static str>,
    pub preferred_weapon_kinds: Vec<&'static str>,
    pub armor_style: &'static str,
    pub two_handed_weapon_kinds: Vec<&'static str>,
    pub shield: bool,
    pub weapon_hint: &'static str,
}

impl EquipmentProfile {
    pub fn armor_kind(&self) -> &'static str {
        match self.armor_style {
            "robe" => "Armor.Fabric",
            "light" => "Armor.Leather",
            _ => "Armor.Chain",
        }
    }
}

struct StaticClassProfile {
    weapon_kinds: &'static [&'static str],
    preferred_weapon_kinds: Option<&'static [&'static str]>,
    armor_style: &'static str,
    two_handed_weapon_kinds: &'static [&'static str],
    shield: bool,
    weapon_hint: &'static str,
}

const ORC_SHAMAN_STATIC: StaticClassProfile = StaticClassProfile {
    weapon_kinds: &["Weapon.Blunt"],
    preferred_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &[],
    shield: true,
    weapon_hint: "one_handed_blunt",
};

fn class_profile(base_cid: i64) -> Option<&'static StaticClassProfile> {
    match base_cid {
        50 | 51 | 52 => Some(&ORC_SHAMAN_STATIC),
        1 => Some(&StaticClassProfile {
            weapon_kinds: &["Weapon.GreatSword", "Weapon.Pole"],
            preferred_weapon_kinds: Some(&["Weapon.GreatSword"]),
            armor_style: "heavy",
            two_handed_weapon_kinds: &["Weapon.GreatSword", "Weapon.Pole"],
            shield: false,
            weapon_hint: "two_handed_sword_or_polearm",
        }),
        2 => Some(&StaticClassProfile {
            weapon_kinds: &["Weapon.Dual"],
            preferred_weapon_kinds: Some(&["Weapon.Dual"]),
            armor_style: "heavy",
            two_handed_weapon_kinds: &["Weapon.Dual"],
            shield: false,
            weapon_hint: "dual_swords",
        }),
        3 => Some(&StaticClassProfile {
            weapon_kinds: &["Weapon.Pole"],
            preferred_weapon_kinds: None,
            armor_style: "heavy",
            two_handed_weapon_kinds: &["Weapon.Pole"],
            shield: false,
            weapon_hint: "polearm",
        }),
        21 => Some(&StaticClassProfile {
            weapon_kinds: &["Weapon.Sword", "Weapon.Blunt"],
            preferred_weapon_kinds: None,
            armor_style: "heavy",
            two_handed_weapon_kinds: &[],
            shield: true,
            weapon_hint: "melee_sword_or_blunt",
        }),
        34 => Some(&StaticClassProfile {
            weapon_kinds: &["Weapon.Dual"],
            preferred_weapon_kinds: None,
            armor_style: "heavy",
            two_handed_weapon_kinds: &["Weapon.Dual"],
            shield: false,
            weapon_hint: "dual_swords",
        }),
        44 | 53 => Some(&StaticClassProfile {
            weapon_kinds: &["Weapon.Blunt"],
            preferred_weapon_kinds: None,
            armor_style: "heavy",
            two_handed_weapon_kinds: &[],
            shield: true,
            weapon_hint: "one_handed_blunt",
        }),
        45 | 46 => Some(&StaticClassProfile {
            weapon_kinds: &["Weapon.GreatSword", "Weapon.Blunt", "Weapon.Pole"],
            preferred_weapon_kinds: Some(&["Weapon.GreatSword"]),
            armor_style: "heavy",
            two_handed_weapon_kinds: &["Weapon.GreatSword", "Weapon.Blunt", "Weapon.Pole"],
            shield: false,
            weapon_hint: "two_handed_sword_or_blunt",
        }),
        47 | 48 => Some(&StaticClassProfile {
            weapon_kinds: &["Weapon.Fist", "Weapon.DualFist"],
            preferred_weapon_kinds: Some(&["Weapon.DualFist"]),
            armor_style: "light",
            two_handed_weapon_kinds: &["Weapon.DualFist"],
            shield: false,
            weapon_hint: "dual_fist",
        }),
        54 | 55 | 56 | 57 => Some(&StaticClassProfile {
            weapon_kinds: &["Weapon.Blunt", "Weapon.Pole"],
            preferred_weapon_kinds: Some(&["Weapon.Blunt"]),
            armor_style: "heavy",
            two_handed_weapon_kinds: &["Weapon.Pole"],
            shield: true,
            weapon_hint: "one_handed_blunt",
        }),
        _ => None,
    }
}

fn starter_weapon_kinds(base_cid: Option<i64>) -> &'static [&'static str] {
    match base_cid {
        Some(49) => &["Weapon.Fist", "Weapon.DualFist"],
        _ => &[],
    }
}

#[inline]
pub fn is_starter_weapon_kind(kind: &str, class_id: Option<i64>) -> bool {
    starter_weapon_kinds(base_class_id(class_id)).contains(&kind)
}

pub fn profile_for(role: &str, class_id: Option<i64>) -> EquipmentProfile {
    let base = base_class_id(class_id);
    let starter = starter_weapon_kinds(base);
    if let Some(explicit) = base.and_then(class_profile) {
        let mut weapon_kinds = explicit.weapon_kinds.to_vec();
        weapon_kinds.extend_from_slice(starter);
        let preferred = explicit
            .preferred_weapon_kinds
            .unwrap_or(explicit.weapon_kinds)
            .to_vec();
        let mut two_handed = explicit.two_handed_weapon_kinds.to_vec();
        for &k in starter {
            if k == "Weapon.DualFist" {
                two_handed.push(k);
            }
        }
        return EquipmentProfile {
            weapon_kinds,
            preferred_weapon_kinds: preferred,
            armor_style: explicit.armor_style,
            two_handed_weapon_kinds: two_handed,
            shield: explicit.shield,
            weapon_hint: explicit.weapon_hint,
        };
    }

    let (wk, style, two_h, shield, hint): (
        &[&str],
        &str,
        &[&str],
        bool,
        &str,
    ) = if role == "archer" {
        (&["Weapon.Bow"], "light", &["Weapon.Bow"], false, "bow")
    } else if role == "dagger" {
        (&["Weapon.Knife"], "light", &[], false, "dagger")
    } else if is_caster_role(role, class_id) {
        (
            &["Weapon.Etc", "Weapon.Sword", "Weapon.Blunt"],
            "robe",
            &["Weapon.Etc", "Weapon.Sword", "Weapon.Blunt"],
            false,
            "caster_weapon",
        )
    } else if role == "buffer" {
        (
            &["Weapon.Sword", "Weapon.Blunt"],
            "heavy",
            &[],
            true,
            "one_handed_sword_or_blunt",
        )
    } else {
        (
            &["Weapon.Sword", "Weapon.Blunt"],
            "heavy",
            &[],
            !matches!(role, "mage" | "healer" | "archer" | "dagger"),
            if role == "spoiler" || role == "crafter" {
                "one_handed_blunt"
            } else {
                "one_handed_sword_or_blunt"
            },
        )
    };

    let mut weapon_kinds = wk.to_vec();
    weapon_kinds.extend_from_slice(starter);
    let mut two_handed = two_h.to_vec();
    for &k in starter {
        if k == "Weapon.DualFist" {
            two_handed.push(k);
        }
    }
    EquipmentProfile {
        weapon_kinds,
        preferred_weapon_kinds: wk.to_vec(),
        armor_style: style,
        two_handed_weapon_kinds: two_handed,
        shield,
        weapon_hint: hint,
    }
}

#[inline]
pub fn weapon_kinds_for(role: &str, class_id: Option<i64>) -> Vec<&'static str> {
    profile_for(role, class_id).weapon_kinds
}

#[inline]
pub fn is_compatible_weapon(kind: &str, role: &str, class_id: Option<i64>) -> bool {
    weapon_kinds_for(role, class_id).contains(&kind)
}

pub fn is_suitable_weapon(
    kind: &str,
    name: &str,
    p_atk: f64,
    m_atk: f64,
    role: &str,
    class_id: Option<i64>,
) -> bool {
    if !is_compatible_weapon(kind, role, class_id) {
        return false;
    }
    if is_starter_weapon_kind(kind, class_id) {
        return true;
    }
    if is_caster_role(role, class_id) {
        is_caster_weapon(kind, name, p_atk, m_atk)
    } else {
        !is_caster_weapon(kind, name, p_atk, m_atk)
    }
}

#[derive(Debug, Clone)]
pub struct StopgapWeaponRow {
    pub kind: String,
    pub p_atk: f64,
    pub m_atk: f64,
    pub price: f64,
    pub id: f64,
}

pub fn stopgap_weapon_index(
    rows: &[StopgapWeaponRow],
    role: &str,
    class_id: Option<i64>,
) -> Option<usize> {
    let mut best_idx: Option<usize> = None;
    let mut best_score = 0.0_f64;
    let mut best_price = 0.0_f64;
    let mut best_id = 0.0_f64;

    for (idx, row) in rows.iter().enumerate() {
        if !row.kind.starts_with("Weapon.") || row.kind == "Weapon.Pet" || !(row.price > 0.0) {
            continue;
        }
        let score = score_weapon(row.p_atk, row.m_atk, role, class_id);
        let better = match best_idx {
            None => true,
            Some(_) => {
                score > best_score
                    || (score == best_score
                        && (row.price < best_price
                            || (row.price == best_price && row.id < best_id)))
            }
        };
        if better {
            best_idx = Some(idx);
            best_score = score;
            best_price = row.price;
            best_id = row.id;
        }
    }
    best_idx
}

// ---------------------------------------------------------------------------
// C4 Armor Sets & Armor Policy
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct ArmorSetDef {
    pub chest: i64,
    pub legs: i64,
    pub head: i64,
    pub gloves: i64,
    pub feet: i64,
    pub skill_id: i32,
}

pub const C4_ARMOR_SETS: &[ArmorSetDef] = &[
    ArmorSetDef { chest: 23, legs: 2386, head: 43, gloves: 0, feet: 0, skill_id: 3500 },
    ArmorSetDef { chest: 1101, legs: 1104, head: 44, gloves: 0, feet: 0, skill_id: 3501 },
    ArmorSetDef { chest: 58, legs: 59, head: 47, gloves: 0, feet: 0, skill_id: 3502 },
    ArmorSetDef { chest: 352, legs: 2378, head: 2411, gloves: 0, feet: 0, skill_id: 3506 },
    ArmorSetDef { chest: 394, legs: 416, head: 0, gloves: 0, feet: 2422, skill_id: 3503 },
    ArmorSetDef { chest: 395, legs: 417, head: 0, gloves: 0, feet: 2424, skill_id: 3505 },
    ArmorSetDef { chest: 436, legs: 469, head: 0, gloves: 2447, feet: 0, skill_id: 3504 },
    ArmorSetDef { chest: 437, legs: 470, head: 0, gloves: 2450, feet: 0, skill_id: 3507 },
    ArmorSetDef { chest: 354, legs: 381, head: 2413, gloves: 0, feet: 0, skill_id: 3509 },
    ArmorSetDef { chest: 60, legs: 0, head: 517, gloves: 0, feet: 0, skill_id: 3512 },
    ArmorSetDef { chest: 356, legs: 0, head: 2414, gloves: 0, feet: 0, skill_id: 3516 },
    ArmorSetDef { chest: 397, legs: 2387, head: 0, gloves: 0, feet: 62, skill_id: 3508 },
    ArmorSetDef { chest: 398, legs: 418, head: 0, gloves: 0, feet: 2431, skill_id: 3511 },
    ArmorSetDef { chest: 400, legs: 420, head: 0, gloves: 0, feet: 2436, skill_id: 3514 },
    ArmorSetDef { chest: 401, legs: 0, head: 0, gloves: 0, feet: 2437, skill_id: 3515 },
    ArmorSetDef { chest: 439, legs: 471, head: 0, gloves: 2454, feet: 0, skill_id: 3510 },
    ArmorSetDef { chest: 441, legs: 472, head: 0, gloves: 2459, feet: 0, skill_id: 3513 },
    ArmorSetDef { chest: 442, legs: 473, head: 0, gloves: 2463, feet: 0, skill_id: 3517 },
    ArmorSetDef { chest: 357, legs: 383, head: 503, gloves: 5710, feet: 5726, skill_id: 3518 },
    ArmorSetDef { chest: 2384, legs: 2388, head: 503, gloves: 5711, feet: 5727, skill_id: 3520 },
    ArmorSetDef { chest: 2397, legs: 2402, head: 503, gloves: 5712, feet: 5728, skill_id: 3522 },
    ArmorSetDef { chest: 2376, legs: 2379, head: 2415, gloves: 5714, feet: 5730, skill_id: 3519 },
    ArmorSetDef { chest: 2390, legs: 0, head: 2415, gloves: 5715, feet: 5731, skill_id: 3521 },
    ArmorSetDef { chest: 2406, legs: 0, head: 2415, gloves: 5716, feet: 5732, skill_id: 3523 },
    ArmorSetDef { chest: 358, legs: 2380, head: 2416, gloves: 5718, feet: 5734, skill_id: 3524 },
    ArmorSetDef { chest: 2391, legs: 0, head: 2416, gloves: 5719, feet: 5735, skill_id: 3526 },
    ArmorSetDef { chest: 2398, legs: 2403, head: 2416, gloves: 5720, feet: 5736, skill_id: 3528 },
    ArmorSetDef { chest: 2381, legs: 0, head: 2417, gloves: 5722, feet: 5738, skill_id: 3525 },
    ArmorSetDef { chest: 2392, legs: 0, head: 2417, gloves: 5723, feet: 5739, skill_id: 3527 },
    ArmorSetDef { chest: 2399, legs: 2404, head: 2417, gloves: 5724, feet: 5740, skill_id: 3529 },
    ArmorSetDef { chest: 365, legs: 388, head: 512, gloves: 5765, feet: 5777, skill_id: 3530 },
    ArmorSetDef { chest: 2385, legs: 2389, head: 512, gloves: 5766, feet: 5778, skill_id: 3532 },
    ArmorSetDef { chest: 2407, legs: 0, head: 512, gloves: 5767, feet: 5779, skill_id: 3535 },
    ArmorSetDef { chest: 2382, legs: 0, head: 547, gloves: 5768, feet: 5780, skill_id: 3531 },
    ArmorSetDef { chest: 2393, legs: 0, head: 547, gloves: 5769, feet: 5781, skill_id: 3533 },
    ArmorSetDef { chest: 2400, legs: 2405, head: 547, gloves: 5770, feet: 5782, skill_id: 3534 },
    ArmorSetDef { chest: 374, legs: 0, head: 2418, gloves: 5771, feet: 5783, skill_id: 3536 },
    ArmorSetDef { chest: 2394, legs: 0, head: 2418, gloves: 5772, feet: 5784, skill_id: 3538 },
    ArmorSetDef { chest: 2408, legs: 0, head: 2418, gloves: 5773, feet: 5785, skill_id: 3540 },
    ArmorSetDef { chest: 2383, legs: 0, head: 2419, gloves: 5774, feet: 5786, skill_id: 3537 },
    ArmorSetDef { chest: 2395, legs: 0, head: 2419, gloves: 5775, feet: 5787, skill_id: 3539 },
    ArmorSetDef { chest: 2409, legs: 0, head: 2419, gloves: 5776, feet: 5788, skill_id: 3541 },
    ArmorSetDef { chest: 6373, legs: 6374, head: 6378, gloves: 6375, feet: 6376, skill_id: 3553 },
    ArmorSetDef { chest: 6379, legs: 0, head: 6382, gloves: 6380, feet: 6381, skill_id: 3555 },
    ArmorSetDef { chest: 6383, legs: 0, head: 6386, gloves: 6384, feet: 6385, skill_id: 3556 },
];

#[derive(Debug, Clone, Copy)]
struct SetBonusStats {
    p_def_mul: f64,
    max_hp_add: f64,
    max_mp_add: f64,
    cast_spd_mul: f64,
    m_atk_mul: f64,
    p_atk_spd_mul: f64,
    p_atk_mul: f64,
    m_def_mul: f64,
    run_spd_add: f64,
    reg_hp: f64,
    reg_mp: f64,
    p_evasion_rate_add: f64,
    p_accuracy_combat_add: f64,
    absorb_dam: f64,
    max_load: f64,
    str_val: f64,
    dex_val: f64,
    con_val: f64,
    wit_val: f64,
    int_val: f64,
    men_val: f64,
}

impl SetBonusStats {
    const fn base() -> Self {
        Self {
            p_def_mul: 1.0,
            max_hp_add: 0.0,
            max_mp_add: 0.0,
            cast_spd_mul: 1.0,
            m_atk_mul: 1.0,
            p_atk_spd_mul: 1.0,
            p_atk_mul: 1.0,
            m_def_mul: 1.0,
            run_spd_add: 0.0,
            reg_hp: 1.0,
            reg_mp: 1.0,
            p_evasion_rate_add: 0.0,
            p_accuracy_combat_add: 0.0,
            absorb_dam: 0.0,
            max_load: 0.0,
            str_val: 0.0,
            dex_val: 0.0,
            con_val: 0.0,
            wit_val: 0.0,
            int_val: 0.0,
            men_val: 0.0,
        }
    }
}

fn set_skill_stats(skill_id: i32) -> SetBonusStats {
    let mut s = SetBonusStats::base();
    match skill_id {
        3500 => { s.p_def_mul = 1.02; s.max_hp_add = 41.0; }
        3501 => { s.cast_spd_mul = 1.15; }
        3502 => {}
        3503 => { s.max_mp_add = 80.0; }
        3504 => { s.m_atk_mul = 1.1; s.reg_mp = 0.95; }
        3505 => { s.max_mp_add = 92.0; }
        3506 => { s.p_def_mul = 1.05; s.max_hp_add = 153.0; }
        3507 => { s.run_spd_add = 7.0; s.wit_val = 1.0; s.int_val = -1.0; }
        3508 => { s.p_evasion_rate_add = 4.0; }
        3509 => {}
        3510 => { s.p_def_mul = 1.0524; s.cast_spd_mul = 1.15; }
        3511 => { s.str_val = 4.0; s.con_val = -1.0; }
        3512 => { s.max_load = 5795.0; }
        3513 => { s.max_hp_add = -270.0; s.int_val = 4.0; s.wit_val = -1.0; }
        3514 => { s.p_def_mul = 1.0524; }
        3515 => { s.m_def_mul = 1.0524; }
        3516 => { s.max_hp_add = 270.0; }
        3517 => { s.p_def_mul = 1.0524; s.max_mp_add = 171.0; s.int_val = -1.0; s.wit_val = 1.0; }
        3518 => { s.p_def_mul = 1.0524; s.max_hp_add = 294.0; }
        3519 => { s.max_hp_add = 294.0; }
        3520 => { s.p_evasion_rate_add = 4.0; }
        3521 => { s.m_def_mul = 1.0525; s.max_load = 5795.0; }
        3522 => { s.m_atk_mul = 1.1; s.reg_mp = 0.95; }
        3523 => { s.p_def_mul = 1.0547; s.cast_spd_mul = 1.15; }
        3524 => { s.run_spd_add = 7.0; s.reg_hp = 1.0524; s.str_val = 3.0; s.con_val = -1.0; s.dex_val = -2.0; }
        3525 => { s.max_hp_add = 320.0; s.str_val = -3.0; s.con_val = 3.0; }
        3526 => { s.p_def_mul = 1.0524; s.cast_spd_mul = 1.15; s.int_val = -2.0; s.men_val = 3.0; s.wit_val = -1.0; }
        3527 => { s.p_atk_mul = 1.027; s.reg_mp = 1.025; s.str_val = -1.0; s.con_val = -2.0; s.dex_val = 3.0; }
        3528 => { s.max_mp_add = 206.0; s.reg_mp = 1.0524; s.int_val = -2.0; s.men_val = -1.0; s.wit_val = 3.0; }
        3529 => { s.run_spd_add = 7.0; s.reg_mp = 1.0524; s.int_val = 2.0; s.men_val = 1.0; s.wit_val = -3.0; }
        3530 => { s.str_val = -2.0; s.con_val = 2.0; }
        3531 => { s.p_atk_spd_mul = 1.08; s.max_load = 5759.0; s.str_val = 2.0; s.con_val = -2.0; }
        3532 => { s.p_atk_spd_mul = 1.04; s.p_atk_mul = 1.04; s.str_val = 1.0; s.con_val = -1.0; }
        3533 => { s.reg_mp = 1.08; s.max_mp_add = 222.0; s.men_val = 2.0; s.wit_val = -2.0; }
        3534 => { s.cast_spd_mul = 1.15; s.m_def_mul = 1.08; s.int_val = -2.0; s.wit_val = 2.0; }
        3535 => { s.p_def_mul = 1.08; s.cast_spd_mul = 1.15; s.run_spd_add = 7.0; s.wit_val = 2.0; s.men_val = -2.0; }
        3536 => { s.p_atk_mul = 1.04; s.con_val = 2.0; s.dex_val = -2.0; }
        3537 => { s.p_atk_mul = 1.04; s.p_accuracy_combat_add = 3.0; s.str_val = 2.0; s.con_val = -2.0; }
        3538 => { s.m_def_mul = 1.04; s.absorb_dam = 3.0; s.dex_val = 1.0; s.con_val = -1.0; }
        3539 => { s.max_mp_add = 240.0; s.max_load = 5759.0; s.dex_val = 1.0; s.con_val = -1.0; }
        3540 => { s.reg_mp = 1.04; s.m_atk_mul = 1.08; s.int_val = 2.0; s.wit_val = -2.0; }
        3541 => { s.max_mp_add = 240.0; s.cast_spd_mul = 1.15; s.reg_mp = 1.08; s.men_val = 1.0; s.int_val = -1.0; }
        3553 => { s.p_def_mul = 1.08; s.max_hp_add = 445.0; s.dex_val = -2.0; s.str_val = 2.0; }
        3555 => { s.p_atk_spd_mul = 1.04; s.p_atk_mul = 1.04; s.max_mp_add = 289.0; s.max_load = 5759.0; s.dex_val = 1.0; s.str_val = 1.0; s.con_val = -2.0; }
        3556 => { s.m_atk_mul = 1.17; s.run_spd_add = 7.0; s.max_load = 5759.0; s.wit_val = 1.0; s.int_val = 1.0; s.men_val = -2.0; }
        _ => {}
    }
    s
}

#[derive(Debug, Clone)]
pub struct ArmorViewRow {
    pub id: f64,
    pub slot: i32,
    pub p_def: f64,
    pub mp: f64,
    pub price: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OptimizePick {
    pub from_available: bool,
    pub index: usize,
}

pub fn complete_set_indices(item_ids: &[f64]) -> Vec<usize> {
    let id_set: HashSet<u64> = item_ids.iter().map(|&id| f64_key(id)).collect();
    let mut out = Vec::new();
    for (idx, set) in C4_ARMOR_SETS.iter().enumerate() {
        let parts = [set.chest, set.legs, set.head, set.gloves, set.feet];
        if parts
            .iter()
            .all(|&req| req == 0 || id_set.contains(&f64_key(req as f64)))
        {
            out.push(idx);
        }
    }
    out
}

pub fn score_armor(items: &[ArmorViewRow], role: &str, class_id: Option<i64>) -> f64 {
    let mut defense = 0.0_f64;
    let mut mana = 0.0_f64;
    let mut ids = Vec::with_capacity(items.len());
    for item in items {
        ids.push(item.id);
        if ARMOR_POLICY_SLOTS.contains(&item.slot) {
            defense += item.p_def;
            mana += item.mp;
        }
    }
    let caster = is_caster_role(role, class_id);
    let tank = role == "tank";
    let support_caster = caster && (role == "healer" || role == "buffer");
    let mut value = defense + mana * if caster { 0.15 } else { 0.02 };

    for set_idx in complete_set_indices(&ids) {
        let stats = set_skill_stats(C4_ARMOR_SETS[set_idx].skill_id);
        value += defense * (stats.p_def_mul - 1.0);
        value += stats.max_hp_add * 0.05 + stats.max_mp_add * if caster { 0.15 } else { 0.02 };
        value += (stats.cast_spd_mul - 1.0) * if caster { 250.0 } else { 0.0 };
        value += (stats.m_atk_mul - 1.0) * if caster { 200.0 } else { 0.0 };
        value += (stats.p_atk_spd_mul - 1.0) * if caster { 20.0 } else { 200.0 };
        value += (stats.p_atk_mul - 1.0) * if caster { 20.0 } else { 200.0 };
        value += (stats.m_def_mul - 1.0) * 150.0;
        value += stats.run_spd_add * 2.0;
        value += (stats.reg_hp - 1.0) * if caster { 40.0 } else { 120.0 };
        value += (stats.reg_mp - 1.0) * if caster { 150.0 } else { 20.0 };
        value += stats.p_evasion_rate_add * if caster { 1.5 } else { 4.0 };
        value += stats.p_accuracy_combat_add * if caster { 0.0 } else { 3.0 };
        value += stats.absorb_dam * if caster { 0.0 } else { 4.0 };
        value += stats.max_load * 0.0005;
        value += stats.str_val * if caster { 0.0 } else if tank { 3.0 } else { 8.0 };
        value += stats.dex_val * if caster { 0.0 } else if tank { 4.0 } else { 6.0 };
        value += stats.con_val * if tank { 8.0 } else if caster { 3.0 } else { 4.0 };
        value += stats.wit_val * if caster { 10.0 } else { 0.0 };
        value += stats.int_val * if caster { if support_caster { 4.0 } else { 8.0 } } else { 0.0 };
        value += stats.men_val * if support_caster { 5.0 } else if caster { 2.0 } else { 1.0 };
    }
    value
}

pub fn optimize_armor(
    baseline: &[ArmorViewRow],
    available: &[ArmorViewRow],
    role: &str,
    class_id: Option<i64>,
    budget: f64,
) -> Vec<OptimizePick> {
    let mut initial_picks = Vec::new();
    let mut initial_rows = Vec::new();
    for (idx, item) in baseline.iter().enumerate() {
        if ARMOR_POLICY_SLOTS.contains(&item.slot) {
            initial_picks.push(OptimizePick {
                from_available: false,
                index: idx,
            });
            initial_rows.push(item.clone());
        }
    }

    let mut by_id: HashMap<u64, usize> = HashMap::new();
    for (idx, item) in available.iter().enumerate() {
        if ARMOR_POLICY_SLOTS.contains(&item.slot) {
            by_id.insert(f64_key(item.id), idx);
        }
    }

    let mut best_picks = initial_picks.clone();
    let mut best_score = score_armor(&initial_rows, role, class_id);

    for set in C4_ARMOR_SETS {
        let raw_required = [set.chest, set.legs, set.head, set.gloves, set.feet];
        let mut part_indices = Vec::with_capacity(5);
        let mut all_present = true;
        for &req in &raw_required {
            if req == 0 {
                continue;
            }
            if let Some(&avail_idx) = by_id.get(&f64_key(req as f64)) {
                part_indices.push(avail_idx);
            } else {
                all_present = false;
                break;
            }
        }
        if !all_present {
            continue;
        }

        let mut slots: HashSet<i32> = HashSet::new();
        for &avail_idx in &part_indices {
            slots.insert(available[avail_idx].slot);
        }
        if slots.contains(&SLOT_FULL_ARMOR) {
            slots.insert(SLOT_CHEST);
            slots.insert(SLOT_PANTS);
        } else if slots.contains(&SLOT_CHEST) || slots.contains(&SLOT_PANTS) {
            slots.insert(SLOT_FULL_ARMOR);
        }

        let mut cand_picks = Vec::with_capacity(initial_picks.len() + part_indices.len());
        let mut cand_rows = Vec::with_capacity(initial_rows.len() + part_indices.len());
        let mut total_price = 0.0_f64;

        for (p_idx, pick) in initial_picks.iter().enumerate() {
            let row = &initial_rows[p_idx];
            if !slots.contains(&row.slot) {
                total_price += row.price;
                cand_picks.push(*pick);
                cand_rows.push(row.clone());
            }
        }
        for &avail_idx in &part_indices {
            let row = &available[avail_idx];
            total_price += row.price;
            cand_picks.push(OptimizePick {
                from_available: true,
                index: avail_idx,
            });
            cand_rows.push(row.clone());
        }

        if total_price > budget {
            continue;
        }
        let cand_score = score_armor(&cand_rows, role, class_id);
        if cand_score > best_score + 0.01 {
            best_picks = cand_picks;
            best_score = cand_score;
        }
    }

    best_picks
}

// ---------------------------------------------------------------------------
// Gear Catalog, Filtering, WishKit Ranking, and Plan Builder
// ---------------------------------------------------------------------------

pub fn is_named_item(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty() && trimmed != "0" && !trimmed.bytes().all(|b| b == b'_')
}

pub fn grade_for_level(level: f64) -> &'static GradeBand {
    let value = if level != 0.0 && level.is_finite() {
        level
    } else if level == 0.0 || level.is_nan() {
        1.0
    } else {
        level
    };
    for band in GRADE_BANDS {
        if value >= band.min as f64 && value <= band.max as f64 {
            return band;
        }
    }
    &GRADE_BANDS[0]
}

pub fn progression(level: f64, band: &GradeBand) -> f64 {
    let value = if level != 0.0 && !level.is_nan() {
        level
    } else {
        1.0
    };
    let span = ((band.max - band.min).max(1)) as f64;
    let in_band = js_clamp((value - band.min as f64) / span, 0.0, 1.0);
    js_clamp(0.30 + in_band * 0.42, 0.20, 0.78)
}

pub fn price_cap_for(rank: &str, level: f64) -> f64 {
    if rank != "none" {
        return f64::INFINITY;
    }
    let value = if level != 0.0 && !level.is_nan() {
        level
    } else {
        1.0
    };
    for &(max_level, price) in NO_GRADE_PRICE_CAPS {
        if value <= max_level as f64 {
            return price;
        }
    }
    NO_GRADE_PRICE_CAPS[NO_GRADE_PRICE_CAPS.len() - 1].1
}

#[inline]
pub fn rank_index(rank: &str) -> i32 {
    match rank {
        "none" => 0,
        "d" => 1,
        "c" => 2,
        "b" => 3,
        "a" => 4,
        "s" => 5,
        _ => -1,
    }
}

#[inline]
pub fn not_quest_oddity(price: f64, p_atk: f64, m_atk: f64) -> bool {
    price > 0.0 && p_atk < 1000.0 && m_atk < 1000.0
}

#[derive(Debug, Clone)]
pub struct WishSlotCandidate {
    pub index: u32,
    pub score: f64,
    pub price: f64,
    pub self_id: f64,
    pub rank: String,
}

#[derive(Debug, Clone)]
pub struct WishSlotSorted {
    pub indices: Vec<u32>,
    pub scores: Vec<f64>,
    pub ranks: Vec<i32>,
}

pub fn sort_wish_slot(mut entries: Vec<WishSlotCandidate>) -> WishSlotSorted {
    entries.sort_by(|a, b| {
        f64_cmp_desc(a.score, b.score)
            .then_with(|| f64_cmp_asc(a.price, b.price))
            .then_with(|| f64_cmp_asc(a.self_id, b.self_id))
    });
    let mut indices = Vec::with_capacity(entries.len());
    let mut scores = Vec::with_capacity(entries.len());
    let mut ranks = Vec::with_capacity(entries.len());
    for entry in entries {
        indices.push(entry.index);
        scores.push(entry.score);
        ranks.push(rank_index(&entry.rank));
    }
    WishSlotSorted {
        indices,
        scores,
        ranks,
    }
}

#[derive(Debug, Clone)]
pub struct GearCatalogItem {
    pub self_id: f64,
    pub name: String,
    pub kind: String,
    pub price: f64,
    pub slot: i32,
    pub rank: String,
    pub p_atk: f64,
    pub m_atk: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub max_mp: f64,
}

#[derive(Debug, Clone)]
pub struct GearPlanEntry {
    pub self_id: f64,
    pub name: String,
    pub amount: i32,
    pub equipped: bool,
    pub slot: i32,
}

#[derive(Debug, Clone)]
pub struct GearPlan {
    pub rank: String,
    pub role: String,
    pub style: String,
    pub items: Vec<GearPlanEntry>,
}

pub struct GearCatalog {
    items: Vec<GearCatalogItem>,
    by_id: HashMap<u64, usize>,
    by_rank: [Vec<usize>; 6],
    all_by_rank: [Vec<usize>; 6],
}

impl GearCatalog {
    pub fn new(raw_items: Vec<GearCatalogItem>) -> Self {
        let mut items = Vec::new();
        let mut by_id = HashMap::new();
        let mut by_rank: [Vec<usize>; 6] = Default::default();
        let mut all_by_rank: [Vec<usize>; 6] = Default::default();

        for item in raw_items {
            if !(item.kind.starts_with("Weapon.") || item.kind.starts_with("Armor.")) {
                continue;
            }
            if !is_named_item(&item.name) {
                continue;
            }
            let idx = items.len();
            let id_key = f64_key(item.self_id);
            by_id.insert(id_key, idx);

            let r_idx = rank_index(&item.rank);
            if (0..6).contains(&r_idx) {
                let ru = r_idx as usize;
                all_by_rank[ru].push(idx);
                if not_quest_oddity(item.price, item.p_atk, item.m_atk) {
                    by_rank[ru].push(idx);
                }
            }
            items.push(item);
        }

        for bucket in &mut by_rank {
            bucket.sort_by(|&a, &b| {
                f64_cmp_asc(items[a].price, items[b].price)
                    .then_with(|| f64_cmp_asc(items[a].self_id, items[b].self_id))
            });
        }

        Self {
            items,
            by_id,
            by_rank,
            all_by_rank,
        }
    }

    fn choose<P, S>(&self, rank: &str, level: f64, predicate: P, score_fn: S) -> Option<usize>
    where
        P: Fn(&GearCatalogItem) -> bool,
        S: Fn(&GearCatalogItem) -> f64,
    {
        let r_idx = rank_index(rank);
        if !(0..6).contains(&r_idx) {
            return None;
        }
        let bucket = &self.by_rank[r_idx as usize];
        let candidates: Vec<usize> = bucket
            .iter()
            .copied()
            .filter(|&idx| predicate(&self.items[idx]))
            .collect();
        if candidates.is_empty() {
            return None;
        }

        let band = grade_for_level(level);
        let pct = if rank == band.rank {
            progression(level, band)
        } else {
            0.55
        };
        let level_price_cap = price_cap_for(rank, level);
        let priced: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&idx| self.items[idx].price > 0.0)
            .collect();
        let sorted = if priced.is_empty() {
            &candidates
        } else {
            &priced
        };
        let cap_index = ((sorted.len() - 1) as f64 * pct).floor() as isize;
        let cap_index = cap_index.clamp(0, (sorted.len() - 1) as isize) as usize;
        let progressive_price_cap = self.items[sorted[cap_index]].price;
        let price_cap = if level_price_cap.is_finite() {
            let lhs = if progressive_price_cap != 0.0 {
                progressive_price_cap
            } else {
                level_price_cap
            };
            lhs.min(level_price_cap)
        } else {
            progressive_price_cap
        };

        let affordable: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&idx| price_cap == 0.0 || self.items[idx].price <= price_cap)
            .collect();
        if affordable.is_empty() && level_price_cap.is_finite() {
            return None;
        }
        let pool = if affordable.is_empty() {
            &candidates
        } else {
            &affordable
        };

        let mut best_idx: Option<usize> = None;
        let mut best_score = 0.0_f64;
        for &idx in pool {
            let item = &self.items[idx];
            match best_idx {
                None => {
                    best_idx = Some(idx);
                    best_score = score_fn(item);
                }
                Some(b_idx) => {
                    let item_score = score_fn(item);
                    let best_item = &self.items[b_idx];
                    let take = if item_score != best_score {
                        item_score > best_score
                    } else if item.price != best_item.price {
                        item.price < best_item.price
                    } else {
                        item.self_id < best_item.self_id
                    };
                    if take {
                        best_idx = Some(idx);
                        best_score = item_score;
                    }
                }
            }
        }
        best_idx
    }

    fn choose_weapon(
        &self,
        rank: &str,
        level: f64,
        role: &str,
        class_id: Option<i64>,
        profile: &EquipmentProfile,
    ) -> Option<usize> {
        let choose_kinds = |kinds: &[&str], candidate_rank: &str| {
            self.choose(
                candidate_rank,
                level,
                |item| {
                    kinds.contains(&item.kind.as_str())
                        && is_suitable_weapon(
                            &item.kind,
                            &item.name,
                            item.p_atk,
                            item.m_atk,
                            role,
                            class_id,
                        )
                        && (item.slot == SLOT_WEAPON
                            || (item.slot == SLOT_DUAL
                                && profile.two_handed_weapon_kinds.contains(&item.kind.as_str())))
                },
                |item| score_weapon(item.p_atk, item.m_atk, role, class_id),
            )
        };

        if let Some(exact) = choose_kinds(&profile.preferred_weapon_kinds, rank)
            .or_else(|| choose_kinds(&profile.weapon_kinds, rank))
        {
            return Some(exact);
        }
        if !profile.weapon_kinds.contains(&"Weapon.Dual") {
            return None;
        }
        let r_idx = rank_index(rank);
        for idx in (0..r_idx).rev() {
            let fallback_rank = RANK_ORDER[idx as usize];
            if let Some(fallback) = choose_kinds(&profile.preferred_weapon_kinds, fallback_rank)
                .or_else(|| choose_kinds(&profile.weapon_kinds, fallback_rank))
            {
                return Some(fallback);
            }
        }
        None
    }

    fn choose_armor_piece(
        &self,
        rank: &str,
        level: f64,
        style: &str,
        slot: i32,
    ) -> Option<usize> {
        let kind = match style {
            "robe" => "Armor.Fabric",
            "light" => "Armor.Leather",
            _ => "Armor.Chain",
        };
        self.choose(
            rank,
            level,
            |item| item.kind == kind && item.slot == slot,
            |item| item.p_def + item.max_mp,
        )
    }

    fn choose_wear(&self, rank: &str, level: f64, slot: i32) -> Option<usize> {
        self.choose(
            rank,
            level,
            |item| item.kind == "Armor.Wear" && item.slot == slot,
            |item| item.p_def,
        )
    }

    fn choose_jewel(&self, rank: &str, level: f64, slot: i32) -> Option<usize> {
        self.choose(
            rank,
            level,
            |item| item.kind == "Armor.Jewel" && item.slot == slot,
            |item| item.m_def,
        )
    }

    fn choose_shield(&self, rank: &str, level: f64) -> Option<usize> {
        self.choose(
            rank,
            level,
            |item| item.kind == "Armor.Shield" && item.slot == SLOT_SHIELD,
            |item| item.p_def,
        )
    }

    fn build_armor(&self, rank: &str, level: f64, style: &str) -> Vec<(usize, i32)> {
        let mut pieces = Vec::new();
        let mut full_fallback: Option<usize> = None;
        let styles: &[&str] = if rank == "none" {
            match style {
                "heavy" => &["heavy", "light"],
                "light" => &["light", "heavy"],
                _ => &[style],
            }
        } else {
            &[style]
        };

        for &cand_style in styles {
            let chest = self.choose_armor_piece(rank, level, cand_style, SLOT_CHEST);
            let pants = self.choose_armor_piece(rank, level, cand_style, SLOT_PANTS);
            let full = self.choose_armor_piece(rank, level, cand_style, SLOT_FULL_ARMOR);

            if cand_style == "robe" && full.is_some() && full_fallback.is_none() {
                full_fallback = full;
            }
            if let (Some(c), Some(p)) = (chest, pants) {
                pieces.push((c, SLOT_CHEST));
                pieces.push((p, SLOT_PANTS));
                break;
            }
            if cand_style != "robe" {
                if let Some(f) = full {
                    pieces.push((f, SLOT_FULL_ARMOR));
                    break;
                }
            }
        }

        if pieces.is_empty() {
            if let Some(f) = full_fallback {
                pieces.push((f, SLOT_FULL_ARMOR));
            }
        }

        if let Some(head) = self.choose_wear(rank, level, SLOT_HEAD) {
            pieces.push((head, SLOT_HEAD));
        }
        if let Some(hands) = self.choose_wear(rank, level, SLOT_HANDS) {
            pieces.push((hands, SLOT_HANDS));
        }
        if let Some(feet) = self.choose_wear(rank, level, SLOT_FEET) {
            pieces.push((feet, SLOT_FEET));
        }
        pieces
    }

    fn make_entry(&self, idx: usize, slot: i32) -> GearPlanEntry {
        let item = &self.items[idx];
        GearPlanEntry {
            self_id: item.self_id,
            name: item.name.clone(),
            amount: 1,
            equipped: true,
            slot: if slot != 0 { slot } else { item.slot },
        }
    }

    fn to_armor_view(&self, idx: usize) -> ArmorViewRow {
        let item = &self.items[idx];
        ArmorViewRow {
            id: item.self_id,
            slot: item.slot,
            p_def: item.p_def,
            mp: item.max_mp,
            price: item.price,
        }
    }

    pub fn build_plan(&self, class_id: i64, level: f64, role: &str) -> GearPlan {
        let band = grade_for_level(level);
        let rank = band.rank;
        let cid_opt = if class_id >= 0 { Some(class_id) } else { None };
        let profile = profile_for(role, cid_opt);
        let style = profile.armor_style;

        let mut plan_entries = Vec::new();
        if let Some(w_idx) = self.choose_weapon(rank, level, role, cid_opt, &profile) {
            let w_slot = self.items[w_idx].slot;
            plan_entries.push(self.make_entry(w_idx, w_slot));
            if w_slot == SLOT_WEAPON && profile.shield {
                if let Some(s_idx) = self.choose_shield(rank, level) {
                    plan_entries.push(self.make_entry(s_idx, SLOT_SHIELD));
                }
            }
        }

        let armor = self.build_armor(rank, level, style);
        let mut baseline_indices = Vec::with_capacity(armor.len());
        let mut baseline_views = Vec::with_capacity(armor.len());
        let mut budget = 0.0_f64;
        for (a_idx, _) in armor {
            let id_key = f64_key(self.items[a_idx].self_id);
            if let Some(&resolved_idx) = self.by_id.get(&id_key) {
                baseline_indices.push(resolved_idx);
                let view = self.to_armor_view(resolved_idx);
                budget += view.price;
                baseline_views.push(view);
            }
        }

        let kind = profile.armor_kind();
        let cap = price_cap_for(rank, level);
        let r_idx = rank_index(rank) as usize;
        let mut available_indices = Vec::new();
        let mut available_views = Vec::new();
        for &idx in &self.all_by_rank[r_idx] {
            let item = &self.items[idx];
            if item.price > 0.0
                && (item.kind == kind || item.kind == "Armor.Wear")
                && item.price <= cap
            {
                available_indices.push(idx);
                available_views.push(self.to_armor_view(idx));
            }
        }

        let chosen = optimize_armor(&baseline_views, &available_views, role, cid_opt, budget);
        for pick in chosen {
            let catalog_idx = if pick.from_available {
                available_indices[pick.index]
            } else {
                baseline_indices[pick.index]
            };
            plan_entries.push(self.make_entry(catalog_idx, self.items[catalog_idx].slot));
        }

        let earring = self.choose_jewel(rank, level, SLOT_EARRING_RIGHT);
        let necklace = self.choose_jewel(rank, level, SLOT_NECKLACE);
        let ring = self.choose_jewel(rank, level, SLOT_RING_RIGHT);
        if let Some(e) = earring {
            plan_entries.push(self.make_entry(e, SLOT_EARRING_RIGHT));
            plan_entries.push(self.make_entry(e, SLOT_EARRING_LEFT));
        }
        if let Some(n) = necklace {
            plan_entries.push(self.make_entry(n, SLOT_NECKLACE));
        }
        if let Some(r) = ring {
            plan_entries.push(self.make_entry(r, SLOT_RING_RIGHT));
            plan_entries.push(self.make_entry(r, SLOT_RING_LEFT));
        }

        GearPlan {
            rank: rank.to_string(),
            role: role.to_string(),
            style: style.to_string(),
            items: plan_entries,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(class_id: i64, level: Option<f64>, bot_id: Option<i64>) -> ActorRoleInput {
        ActorRoleInput {
            class_id: Some(class_id),
            level,
            bot_character_id: bot_id,
        }
    }

    #[test]
    fn split_kit_classes_match_second_prof_definition() {
        let mut derived = Vec::new();
        for cid in 0..=118 {
            let next = second_prof_options(cid);
            if next.is_empty() {
                continue;
            }
            let archer_dagger = next.iter().any(|id| ROLE_ARCHER_CLASSES.contains(id))
                && next.iter().any(|id| ROLE_DAGGER_CLASSES.contains(id));
            let summoner_split = next.iter().any(|id| SUMMONER_CLASSES.contains(id))
                && next.iter().any(|id| !SUMMONER_CLASSES.contains(id));
            if archer_dagger || summoner_split {
                derived.push(cid);
            }
        }
        assert_eq!(derived, SPLIT_KIT_CLASSES);
    }

    #[test]
    fn role_classification_and_dwarf_rules() {
        assert_eq!(infer_role(&ActorRoleInput::default()), "dps");
        assert_eq!(infer_role(&ctx(97, None, None)), "healer");
        assert_eq!(infer_role(&ctx(98, None, None)), "buffer");
        assert_eq!(infer_role(&ctx(21, None, None)), "buffer");
        assert_eq!(infer_role(&ctx(34, None, None)), "buffer");
        assert_eq!(infer_role(&ctx(52, None, None)), "buffer");
        assert_eq!(infer_role(&ctx(100, None, None)), "buffer");
        assert_eq!(infer_role(&ctx(107, None, None)), "buffer");
        assert_eq!(infer_role(&ctx(116, None, None)), "buffer");

        // Sub-40 dwarf follows spoiler track; 40+ artisan/warsmith/maestro is crafter in infer_role, dps in combat_role_for
        assert_eq!(infer_role(&ctx(53, Some(1.0), None)), "spoiler");
        assert_eq!(infer_role(&ctx(56, Some(39.0), None)), "spoiler");
        assert_eq!(infer_role(&ctx(56, Some(40.0), None)), "crafter");
        assert_eq!(infer_role(&ctx(57, Some(40.0), None)), "crafter");
        assert_eq!(combat_role_for(&ctx(57, Some(40.0), None)), "dps");
        assert_eq!(infer_role(&ctx(117, None, None)), "spoiler");
        assert_eq!(infer_role(&ctx(118, None, None)), "crafter");
        assert!(!is_role(&ctx(56, Some(39.0), None), "crafter"));
        assert!(is_role(&ctx(56, Some(39.0), None), "spoiler"));

        // Support / mana rules
        assert!(is_party_music_fighter(Some(100)));
        assert!(is_party_music_fighter(Some(107)));
        assert!(is_healing_buffer(Some(116)));
        assert!(!is_healing_buffer(Some(100)));
        assert!(should_rest_for_mana(&ctx(17, None, None)));
        assert!(!should_rest_for_mana(&ctx(21, None, None)));
        assert!(needs_party_mana_recovery(&ctx(21, None, None)));
        assert!(needs_party_mana_recovery(&ctx(5, None, None)));
        assert!(uses_caster_weapon_combat(&ctx(17, None, None)));
        assert!(!uses_caster_weapon_combat(&ctx(50, None, None)));
        assert!(!uses_caster_weapon_combat(&ctx(21, None, None)));
        assert!(is_necromancer(Some(13)));
        assert!(is_necromancer(Some(95)));
        assert!(!is_necromancer(Some(12)));
    }

    #[test]
    fn split_kit_future_class_and_summoner() {
        // Rogue (7) -> Treasure Hunter (8) or Hawkeye (9)
        let mut saw_hawkeye = false;
        let mut saw_th = false;
        for id in 1..=200 {
            let f = future_class(7, id).unwrap();
            let role = infer_role(&ctx(7, Some(30.0), Some(id)));
            if f == 9 {
                saw_hawkeye = true;
                assert_eq!(role, "archer");
            } else if f == 8 {
                saw_th = true;
                assert_eq!(role, "dagger");
            } else {
                panic!("unexpected rogue branch {f}");
            }
        }
        assert!(saw_hawkeye && saw_th);
        // Without bot_character_id (player/class-only), keeps base role
        assert_eq!(infer_role(&ctx(7, Some(30.0), None)), "dagger");

        // Wizard (11) heading for Warlock (14) is summoner
        let mut warlock_id = None;
        for id in 1..=200 {
            if future_class(11, id) == Some(14) {
                warlock_id = Some(id);
                break;
            }
        }
        let wid = warlock_id.unwrap();
        assert!(is_summoner(&ctx(11, Some(30.0), Some(wid))));
        assert_eq!(
            table_role_for(None, Some(11), Some(11), Some(wid)),
            "summoner"
        );
        assert_eq!(table_role_for(None, Some(52), Some(52), None), "chanter");
        assert_eq!(table_role_for(Some("crafter"), Some(57), Some(57), None), "spoiler");
    }

    #[test]
    fn caster_weapon_and_stopgap_rules() {
        assert!(is_caster_weapon("Weapon.Etc", "Spellbook", 1.0, 1.0));
        assert!(is_caster_weapon("Weapon.Blunt", "Arcana Mace", 225.0, 175.0));
        assert!(is_caster_weapon("Weapon.Blunt", "Branch of The Mother Tree", 200.0, 160.0));
        assert!(is_caster_weapon("Weapon.Blunt", "Pa'agrian Hammer", 150.0, 100.0));
        assert!(!is_caster_weapon("Weapon.Sword", "Broadsword", 11.0, 9.0));
        // +3/+6/+12 Bastard Sword (physical) stays physical (< 0.8 * physical)
        assert!(!is_caster_weapon("Weapon.Sword", "Bastard Sword", 57.0, 38.0));
        assert!(!is_caster_weapon("Weapon.Sword", "Bastard Sword", 69.0, 50.0));
        assert!(!is_caster_weapon("Weapon.Sword", "Bastard Sword", 93.0, 74.0));
        // Word boundary check: "rod" should not match "Broadsword"
        assert!(!matches_caster_weapon_name("Broadsword"));
        assert!(matches_caster_weapon_name("Elven Rod"));
        // NaN safety
        assert!(!is_caster_weapon("Weapon.Sword", "Sword", f64::NAN, f64::NAN));
        assert_eq!(score_weapon(f64::NAN, 10.0, "mage", Some(12)), 30.0);

        // Suitable weapon checks
        assert!(is_suitable_weapon("Weapon.DualFist", "Training Gloves", 6.0, 4.0, "buffer", Some(49)));
        assert!(!is_suitable_weapon("Weapon.Blunt", "Hand Axe", 50.0, 20.0, "mage", Some(94)));
        assert!(is_suitable_weapon("Weapon.Blunt", "Hand Axe", 50.0, 20.0, "buffer", Some(50)));

        // Stopgap weapon: skips Weapon.Pet & price <= 0, ranks by score then price asc then id asc
        let rows = vec![
            StopgapWeaponRow { kind: "Weapon.Pet".into(), p_atk: 999.0, m_atk: 0.0, price: 100.0, id: 1.0 },
            StopgapWeaponRow { kind: "Weapon.Knife".into(), p_atk: 50.0, m_atk: 0.0, price: 0.0, id: 2.0 },
            StopgapWeaponRow { kind: "Weapon.Sword".into(), p_atk: 12.0, m_atk: 5.0, price: 500.0, id: 10.0 },
            StopgapWeaponRow { kind: "Weapon.Blunt".into(), p_atk: 12.0, m_atk: 5.0, price: 400.0, id: 11.0 },
        ];
        assert_eq!(stopgap_weapon_index(&rows, "archer", Some(9)), Some(3));
    }

    #[test]
    fn armor_policy_sets_and_optimization() {
        let devotion = vec![
            ArmorViewRow { id: 1101.0, slot: 10, p_def: 35.0, mp: 100.0, price: 1000.0 },
            ArmorViewRow { id: 1104.0, slot: 11, p_def: 22.0, mp: 60.0, price: 800.0 },
            ArmorViewRow { id: 44.0, slot: 6, p_def: 15.0, mp: 0.0, price: 500.0 },
        ];
        assert_eq!(complete_set_indices(&[1101.0, 1104.0, 44.0]), vec![1]);
        let better_helm = ArmorViewRow { id: 9999.0, slot: 6, p_def: 22.0, mp: 0.0, price: 700.0 };
        let mixed = vec![devotion[0].clone(), devotion[1].clone(), better_helm.clone()];
        assert!(score_armor(&devotion, "healer", Some(15)) > score_armor(&mixed, "healer", Some(15)));
        assert!(score_armor(&devotion, "buffer", Some(17)) > score_armor(&devotion, "buffer", Some(21)));

        let mut avail = devotion.clone();
        avail.push(better_helm);
        let opt = optimize_armor(&mixed, &avail, "healer", Some(15), f64::INFINITY);
        let opt_ids: Vec<f64> = opt
            .iter()
            .map(|p| if p.from_available { avail[p.index].id } else { mixed[p.index].id })
            .collect();
        assert!(opt_ids.contains(&44.0));

        // Respects budget
        let opt_zero = optimize_armor(&mixed, &avail, "healer", Some(15), 0.0);
        assert!(complete_set_indices(
            &opt_zero
                .iter()
                .map(|p| if p.from_available { avail[p.index].id } else { mixed[p.index].id })
                .collect::<Vec<_>>()
        )
        .is_empty());
    }

    #[test]
    fn gear_catalog_plan_and_wish_sort_safety() {
        assert!(is_named_item("Short Sword"));
        assert!(!is_named_item(""));
        assert!(!is_named_item("0"));
        assert!(!is_named_item("___"));

        let raw = vec![
            GearCatalogItem { self_id: 1.0, name: "Short Sword".into(), kind: "Weapon.Sword".into(), price: 500.0, slot: 7, rank: "none".into(), p_atk: 8.0, m_atk: 5.0, p_def: 0.0, m_def: 0.0, max_mp: 0.0 },
            GearCatalogItem { self_id: 2.0, name: "Flail".into(), kind: "Weapon.Blunt".into(), price: 50000.0, slot: 7, rank: "a".into(), p_atk: 150.0, m_atk: 80.0, p_def: 0.0, m_def: 0.0, max_mp: 0.0 },
            GearCatalogItem { self_id: 3.0, name: "_".into(), kind: "Weapon.Blunt".into(), price: 50000.0, slot: 7, rank: "a".into(), p_atk: 999.0, m_atk: 80.0, p_def: 0.0, m_def: 0.0, max_mp: 0.0 },
            GearCatalogItem { self_id: 10.0, name: "Leather Tunic".into(), kind: "Armor.Leather".into(), price: 400.0, slot: 10, rank: "none".into(), p_atk: 0.0, m_atk: 0.0, p_def: 20.0, m_def: 0.0, max_mp: 0.0 },
            GearCatalogItem { self_id: 11.0, name: "Leather Hose".into(), kind: "Armor.Leather".into(), price: 300.0, slot: 11, rank: "none".into(), p_atk: 0.0, m_atk: 0.0, p_def: 15.0, m_def: 0.0, max_mp: 0.0 },
            GearCatalogItem { self_id: 12.0, name: "Shield".into(), kind: "Armor.Shield".into(), price: 300.0, slot: 8, rank: "none".into(), p_atk: 0.0, m_atk: 0.0, p_def: 20.0, m_def: 0.0, max_mp: 0.0 },
        ];
        let catalog = GearCatalog::new(raw);
        let plan = catalog.build_plan(0, 5.0, "dps");
        assert_eq!(plan.rank, "none");
        assert_eq!(plan.style, "heavy");
        assert!(plan.items.iter().any(|i| i.self_id == 1.0 && i.slot == 7));
        assert!(plan.items.iter().any(|i| i.self_id == 12.0 && i.slot == 8));
        assert!(plan.items.iter().any(|i| i.self_id == 10.0 && i.slot == 10));
        assert!(plan.items.iter().any(|i| i.self_id == 11.0 && i.slot == 11));

        // Wish sort handles NaN without panicking
        let sorted = sort_wish_slot(vec![
            WishSlotCandidate { index: 0, score: f64::NAN, price: 100.0, self_id: 1.0, rank: "d".into() },
            WishSlotCandidate { index: 1, score: 50.0, price: 200.0, self_id: 2.0, rank: "c".into() },
            WishSlotCandidate { index: 2, score: 50.0, price: 100.0, self_id: 3.0, rank: "b".into() },
        ]);
        assert_eq!(sorted.indices, vec![2, 1, 0]);
        assert_eq!(sorted.ranks, vec![3, 2, 1]);
    }
}
