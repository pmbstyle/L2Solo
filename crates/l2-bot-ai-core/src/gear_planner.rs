//! Pure-safe Rust gear acquisition planning, equip-upgrade, readiness,
//! bridge, budget, shortlist, recovery, and plan-validation kernels.

use std::collections::{HashMap, HashSet};

pub const RATE_MODEL_VERSION: i32 = 17;
pub const RAID_MIN_ROSTER_LABOR: i32 = 7;
pub const DIRECT_FAILURE_RESOLVE_LIMIT: i32 = 8;
pub const DIRECT_DROP_EXHAUSTION_MULTIPLIER: f64 = 3.0;
pub const PARTY_ROUTE_FAILURE_ATTEMPT_LIMIT: i32 = 2;
pub const GEAR_FOCUS_LEVEL: f64 = 5.0;
pub const D_GRADE_LEVEL: f64 = 20.0;
pub const NPC_GEAR_MAX_RANK: &str = "d";
pub const GRADES: &[&str] = &["none", "d", "c", "b", "a", "s"];

const ARMOR_SLOTS: &[i32] = &[6, 9, 10, 11, 12, 15];

#[inline]
fn clean_num(v: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

#[inline]
fn f64_cmp_asc(a: f64, b: f64) -> std::cmp::Ordering {
    if a == b {
        std::cmp::Ordering::Equal
    } else {
        a.total_cmp(&b)
    }
}

#[inline]
fn f64_cmp_desc(a: f64, b: f64) -> std::cmp::Ordering {
    if a == b {
        std::cmp::Ordering::Equal
    } else {
        b.total_cmp(&a)
    }
}

// ---------------------------------------------------------------------------
// Grade, Lifecycle, Slots & Naming
// ---------------------------------------------------------------------------

pub fn grade_for_level(level: f64) -> &'static str {
    let value = if level.is_finite() && level != 0.0 {
        level
    } else {
        1.0
    };
    if value >= 76.0 {
        "s"
    } else if value >= 61.0 {
        "a"
    } else if value >= 52.0 {
        "b"
    } else if value >= 40.0 {
        "c"
    } else if value >= 20.0 {
        "d"
    } else {
        "none"
    }
}

pub fn rank_of(grade: Option<&str>) -> usize {
    let raw = grade.unwrap_or("none");
    let norm = if raw.is_empty() {
        "none".to_string()
    } else {
        raw.trim().to_ascii_lowercase()
    };
    GRADES.iter().position(|&g| g == norm).unwrap_or(0)
}

pub fn phase_for_level(level: f64) -> &'static str {
    let lv = if level.is_finite() && level != 0.0 {
        level.max(1.0)
    } else {
        1.0
    };
    if lv < GEAR_FOCUS_LEVEL {
        "starter"
    } else if lv < D_GRADE_LEVEL {
        "no_grade_focus"
    } else {
        "grade_progression"
    }
}

pub fn is_named_item(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty() && trimmed != "0" && !trimmed.bytes().all(|b| b == b'_')
}

#[inline]
pub fn is_weapon_slot(slot: i32) -> bool {
    slot == 7 || slot == 14
}

#[inline]
pub fn is_armor_slot(slot: i32) -> bool {
    matches!(slot, 6 | 9 | 10 | 11 | 12 | 15)
}

#[inline]
pub fn is_jewel_slot(slot: i32) -> bool {
    matches!(slot, 1 | 2 | 3 | 4 | 5)
}

#[inline]
pub fn slot_priority(slot: i32) -> i32 {
    if is_weapon_slot(slot) {
        8
    } else if is_armor_slot(slot) {
        4
    } else if is_jewel_slot(slot) {
        1
    } else {
        0
    }
}

pub fn paired_slots(slot: i32) -> Vec<i32> {
    match slot {
        1 | 2 => vec![1, 2],
        4 | 5 => vec![4, 5],
        _ => vec![slot],
    }
}

pub fn equipped_slots_for(
    amount: Option<f64>,
    slot: i32,
    fallback_slot: i32,
    equipped: bool,
    explicit_slots: Option<&[f64]>,
) -> Vec<i32> {
    let amt = match amount {
        Some(v) if v.is_finite() => v.max(0.0),
        Some(_) => 0.0,
        None => {
            if equipped {
                1.0
            } else {
                0.0
            }
        }
    };
    let resolved_slot = if slot != 0 { slot } else { fallback_slot };
    if let Some(raw_exp) = explicit_slots {
        let mut unique = Vec::new();
        let mut seen = HashSet::new();
        for &v in raw_exp {
            if v.is_finite() && v > 0.0 {
                let s = v as i32;
                if seen.insert(s) {
                    unique.push(s);
                }
            }
        }
        if !unique.is_empty() {
            let take = if amt > 0.0 {
                (amt.floor() as usize).min(unique.len())
            } else {
                unique.len()
            };
            unique.truncate(take);
            unique.sort_unstable();
            return unique;
        }
    }
    if !equipped || amt < 1.0 || resolved_slot <= 0 {
        return Vec::new();
    }
    if amt == 1.0 {
        return vec![resolved_slot];
    }
    let mut slots = paired_slots(resolved_slot);
    let take = (amt.floor() as usize).min(slots.len());
    slots.truncate(take);
    slots
}

pub fn progression_price_cap(rank: &str, level: f64) -> f64 {
    let value = if level.is_finite() && level != 0.0 {
        level
    } else {
        1.0
    };
    match rank.to_ascii_lowercase().as_str() {
        "d" => {
            if value < 24.0 {
                180_000.0
            } else if value < 30.0 {
                420_000.0
            } else {
                800_000.0
            }
        }
        "c" => {
            if value < 44.0 {
                2_290_000.0
            } else if value < 48.0 {
                2_870_000.0
            } else {
                4_300_000.0
            }
        }
        "b" => {
            if value < 55.0 {
                9_000_000.0
            } else {
                15_000_000.0
            }
        }
        "a" => {
            if value < 66.0 {
                30_000_000.0
            } else {
                60_000_000.0
            }
        }
        _ => f64::INFINITY,
    }
}

pub fn equipment_slot_key(slot: i32) -> String {
    if is_weapon_slot(slot) {
        "weapon".to_string()
    } else {
        slot.to_string()
    }
}

#[inline]
pub fn equipment_replacement_conflict(slot: i32, worn_slot: i32) -> bool {
    slot == worn_slot
        || (is_weapon_slot(slot) && is_weapon_slot(worn_slot))
        || (slot == 14 && worn_slot == 8)
}

// ---------------------------------------------------------------------------
// C4 Equipment & Weapon Compatibility (matches BotEquipment/WeaponCompat)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct ClassProfileSpec {
    weapon_kinds: &'static [&'static str],
    interim_class_id: u32,
    interim_weapon_kinds: Option<&'static [&'static str]>,
    armor_style: &'static str,
    two_handed_weapon_kinds: &'static [&'static str],
    shield: bool,
}

const ORC_SHAMAN_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Blunt"],
    interim_class_id: 49,
    interim_weapon_kinds: Some(&["Weapon.Blunt"]),
    armor_style: "heavy",
    two_handed_weapon_kinds: &[],
    shield: true,
};

const HUMAN_WARRIOR_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.GreatSword", "Weapon.Pole"],
    interim_class_id: 0,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &["Weapon.GreatSword", "Weapon.Pole"],
    shield: false,
};

const GLADIATOR_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Dual"],
    interim_class_id: 1,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &["Weapon.Dual"],
    shield: false,
};

const WARLORD_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Pole"],
    interim_class_id: 0,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &["Weapon.Pole"],
    shield: false,
};

const SWORDSINGER_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Sword", "Weapon.Blunt"],
    interim_class_id: 0,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &[],
    shield: true,
};

const BLADEDANCER_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Dual"],
    interim_class_id: 32,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &["Weapon.Dual"],
    shield: false,
};

const ONE_HANDED_BLUNT_HEAVY_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Blunt"],
    interim_class_id: 0,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &[],
    shield: true,
};

const DESTROYER_LINE_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.GreatSword", "Weapon.Blunt", "Weapon.Pole"],
    interim_class_id: 0,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &["Weapon.GreatSword", "Weapon.Blunt", "Weapon.Pole"],
    shield: false,
};

const TYRANT_LINE_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Fist", "Weapon.DualFist"],
    interim_class_id: 0,
    interim_weapon_kinds: None,
    armor_style: "light",
    two_handed_weapon_kinds: &["Weapon.DualFist"],
    shield: false,
};

const DWARF_SECOND_LINE_PROFILE: ClassProfileSpec = ClassProfileSpec {
    weapon_kinds: &["Weapon.Blunt", "Weapon.Pole"],
    interim_class_id: 0,
    interim_weapon_kinds: None,
    armor_style: "heavy",
    two_handed_weapon_kinds: &["Weapon.Pole"],
    shield: true,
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

pub fn base_class_id(class_id: Option<f64>) -> Option<u32> {
    let value = class_id?;
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value > f64::from(u32::MAX) {
        return None;
    }
    let id = value as u32;
    Some(third_class_parent(id).unwrap_or(id))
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

pub fn is_caster_role(role: &str, class_id: Option<f64>) -> bool {
    if role == "mage" || role == "healer" {
        return true;
    }
    if role == "buffer" {
        return match base_class_id(class_id) {
            None => true,
            Some(base) => base == 17 || base == 49,
        };
    }
    false
}

fn role_profile(role: &str, class_id: Option<f64>) -> ClassProfileSpec {
    if role == "archer" {
        return ClassProfileSpec {
            weapon_kinds: &["Weapon.Bow"],
            interim_class_id: 0,
            interim_weapon_kinds: None,
            armor_style: "light",
            two_handed_weapon_kinds: &["Weapon.Bow"],
            shield: false,
        };
    }
    if role == "dagger" {
        return ClassProfileSpec {
            weapon_kinds: &["Weapon.Knife"],
            interim_class_id: 0,
            interim_weapon_kinds: None,
            armor_style: "light",
            two_handed_weapon_kinds: &[],
            shield: false,
        };
    }
    if is_caster_role(role, class_id) {
        return ClassProfileSpec {
            weapon_kinds: &["Weapon.Etc", "Weapon.Sword", "Weapon.Blunt"],
            interim_class_id: 0,
            interim_weapon_kinds: None,
            armor_style: "robe",
            two_handed_weapon_kinds: &["Weapon.Etc", "Weapon.Sword", "Weapon.Blunt"],
            shield: false,
        };
    }
    if role == "buffer" {
        return ClassProfileSpec {
            weapon_kinds: &["Weapon.Sword", "Weapon.Blunt"],
            interim_class_id: 0,
            interim_weapon_kinds: None,
            armor_style: "heavy",
            two_handed_weapon_kinds: &[],
            shield: true,
        };
    }
    ClassProfileSpec {
        weapon_kinds: &["Weapon.Sword", "Weapon.Blunt"],
        interim_class_id: 0,
        interim_weapon_kinds: None,
        armor_style: "heavy",
        two_handed_weapon_kinds: &[],
        shield: !matches!(role, "mage" | "healer" | "archer" | "dagger"),
    }
}

struct CompatProfile {
    weapon_kinds: Vec<&'static str>,
    armor_style: &'static str,
    two_handed_weapon_kinds: Vec<&'static str>,
    shield: bool,
}

fn compat_profile_for(role: &str, class_id: Option<f64>) -> CompatProfile {
    let base_u = base_class_id(class_id);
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
    let mut two_handed = profile.two_handed_weapon_kinds.to_vec();
    for &kind in starter {
        if kind == "Weapon.DualFist" {
            two_handed.push(kind);
        }
    }
    CompatProfile {
        weapon_kinds,
        armor_style: profile.armor_style,
        two_handed_weapon_kinds: two_handed,
        shield: profile.shield,
    }
}

pub fn is_starter_weapon_kind(kind: &str, class_id: Option<f64>) -> bool {
    base_class_id(class_id).is_some_and(|b| starter_weapon_kinds(b).contains(&kind))
}

pub fn interim_class_id_for(class_id: Option<f64>) -> u32 {
    base_class_id(class_id)
        .and_then(class_profile)
        .map_or(0, |p| p.interim_class_id)
}

pub fn is_interim_weapon_kind(kind: &str, class_id: Option<f64>) -> bool {
    let Some(profile) = base_class_id(class_id).and_then(class_profile) else {
        return false;
    };
    let interim = profile.interim_class_id;
    if interim == 0 || is_starter_weapon_kind(kind, Some(f64::from(interim))) {
        return false;
    }
    match profile.interim_weapon_kinds {
        None => true,
        Some(allowed) => allowed.contains(&kind),
    }
}

pub fn armor_kind_for(role: &str, class_id: Option<f64>) -> &'static str {
    match compat_profile_for(role, class_id).armor_style {
        "robe" => "Armor.Fabric",
        "light" => "Armor.Leather",
        _ => "Armor.Chain",
    }
}

pub fn uses_shield(role: &str, class_id: Option<f64>) -> bool {
    compat_profile_for(role, class_id).shield
}

pub fn allows_two_handed_weapon(kind: &str, role: &str, class_id: Option<f64>) -> bool {
    compat_profile_for(role, class_id)
        .two_handed_weapon_kinds
        .contains(&kind)
}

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

fn matches_caster_weapon_name(name: &str) -> bool {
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
    magical > 0.0 && (magical >= physical || (physical >= 40.0 && magical >= physical * 0.8))
}

pub fn is_suitable_weapon(
    kind: &str,
    name: &str,
    p_atk: f64,
    m_atk: f64,
    role: &str,
    class_id: Option<f64>,
) -> bool {
    let compat = compat_profile_for(role, class_id);
    if !compat.weapon_kinds.contains(&kind) {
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

pub fn score_weapon(p_atk: f64, m_atk: f64, role: &str, class_id: Option<f64>) -> f64 {
    let physical = clean_num(p_atk);
    let magical = clean_num(m_atk);
    if is_caster_role(role, class_id) {
        magical * 3.0 + physical
    } else {
        physical * 2.0 + magical
    }
}

// ---------------------------------------------------------------------------
// Item Scoring, Suitability, Slot Upgrades & Combat Readiness
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct GearItem {
    pub self_id: f64,
    pub slot: i32,
    pub rank: String,
    pub kind: String,
    pub name: String,
    pub p_atk: f64,
    pub m_atk: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub price: f64,
    pub is_real: bool,
}

pub fn item_score(item: &GearItem, role: &str, class_id: Option<f64>) -> f64 {
    if is_weapon_slot(item.slot) {
        score_weapon(item.p_atk, item.m_atk, role, class_id)
    } else if is_jewel_slot(item.slot) {
        clean_num(item.m_def)
    } else {
        clean_num(item.p_def) + clean_num(item.mp)
    }
}

pub fn suitable_item(
    item: &GearItem,
    role: &str,
    class_id: Option<f64>,
    required_rank: &str,
    has_two_handed_weapon: bool,
) -> bool {
    if !item.is_real {
        return false;
    }
    let rank = if item.rank.is_empty() {
        "none".to_string()
    } else {
        item.rank.to_ascii_lowercase()
    };
    if rank != required_rank.to_ascii_lowercase() {
        return false;
    }
    let slot = item.slot;
    if is_weapon_slot(slot) {
        return is_suitable_weapon(
            &item.kind,
            &item.name,
            item.p_atk,
            item.m_atk,
            role,
            class_id,
        ) && (slot == 7 || allows_two_handed_weapon(&item.kind, role, class_id));
    }
    if slot == 8 {
        return uses_shield(role, class_id)
            && item.kind == "Armor.Shield"
            && !has_two_handed_weapon;
    }
    if matches!(slot, 10 | 11 | 15) {
        let preferred = armor_kind_for(role, class_id);
        return item.kind == preferred
            || (rank == "none"
                && (preferred == "Armor.Chain" || preferred == "Armor.Leather")
                && (item.kind == "Armor.Chain" || item.kind == "Armor.Leather"));
    }
    if matches!(slot, 6 | 9 | 12) {
        return item.kind == "Armor.Wear";
    }
    is_jewel_slot(slot) && item.kind == "Armor.Jewel"
}

pub fn owned_item_fits_build(item: &GearItem, role: &str, class_id: Option<f64>) -> bool {
    if !item.is_real {
        return false;
    }
    let rank = if item.rank.is_empty() {
        "none".to_string()
    } else {
        item.rank.to_ascii_lowercase()
    };
    if matches!(item.slot, 10 | 11 | 15)
        && rank == "none"
        && class_id.map_or(true, |c| c != 50.0)
    {
        return true;
    }
    if is_weapon_slot(item.slot) && is_starter_weapon_kind(&item.kind, class_id) {
        return false;
    }
    suitable_item(item, role, class_id, &rank, false)
}

pub fn is_slot_upgrade(
    item: &GearItem,
    owned_items: &[GearItem],
    role: &str,
    class_id: Option<f64>,
) -> bool {
    if !item.is_real {
        return false;
    }
    let slot_key = equipment_slot_key(item.slot);
    let rank = if item.rank.is_empty() {
        "none".to_string()
    } else {
        item.rank.to_ascii_lowercase()
    };
    let score = item_score(item, role, class_id);
    let price = clean_num(item.price);
    !owned_items.iter().any(|owned| {
        owned_item_fits_build(owned, role, class_id)
            && equipment_slot_key(owned.slot) == slot_key
            && (if owned.rank.is_empty() {
                "none".to_string()
            } else {
                owned.rank.to_ascii_lowercase()
            }) == rank
            && (item_score(owned, role, class_id) > score
                || (item_score(owned, role, class_id) == score && clean_num(owned.price) >= price))
    })
}

pub fn current_slot_score(
    item: &GearItem,
    owned_items: &[GearItem],
    role: &str,
    class_id: Option<f64>,
) -> f64 {
    let slot_key = equipment_slot_key(item.slot);
    owned_items
        .iter()
        .filter(|owned| {
            owned_item_fits_build(owned, role, class_id)
                && equipment_slot_key(owned.slot) == slot_key
        })
        .fold(0.0_f64, |best, owned| {
            best.max(item_score(owned, role, class_id))
        })
}

pub fn equipment_candidate(
    item: &GearItem,
    level: f64,
    role: &str,
    class_id: Option<f64>,
    has_two_handed_weapon: bool,
) -> bool {
    let rank = if item.rank.is_empty() {
        "none"
    } else {
        item.rank.as_str()
    };
    rank_of(Some(rank)) <= rank_of(Some(grade_for_level(level)))
        && suitable_item(item, role, class_id, rank, has_two_handed_weapon)
}

pub fn equipment_item_better(
    item: &GearItem,
    current: Option<&GearItem>,
    role: &str,
    class_id: Option<f64>,
) -> bool {
    let Some(cur) = current else {
        return true;
    };
    let s_new = item_score(item, role, class_id);
    let s_cur = item_score(cur, role, class_id);
    s_new > s_cur || (s_new == s_cur && clean_num(item.price) < clean_num(cur.price))
}

#[derive(Debug, Clone)]
pub struct CombatReadiness {
    pub role: String,
    pub has_weapon: bool,
    pub armor_count: u32,
    pub weapon_rank: u32,
    pub armor_rank: f64,
    pub effective_level: f64,
    pub solo_level_bound: f64,
}

pub fn compute_combat_readiness(
    level: f64,
    role: &str,
    class_id: Option<f64>,
    interim_role: &str,
    equipped: &[GearItem],
) -> CombatReadiness {
    let has_two_handed = equipped
        .iter()
        .any(|i| i.slot == 14 && i.kind.starts_with("Weapon."));
    let interim_cid = interim_class_id_for(class_id);
    let interim_cid_f = Some(f64::from(interim_cid));

    let weapon = equipped.iter().find(|item| {
        if !is_weapon_slot(item.slot) {
            return false;
        }
        let rank = if item.rank.is_empty() {
            "none"
        } else {
            item.rank.as_str()
        };
        if suitable_item(item, role, class_id, rank, has_two_handed) {
            return true;
        }
        if !is_interim_weapon_kind(&item.kind, class_id) {
            return false;
        }
        suitable_item(item, interim_role, interim_cid_f, rank, has_two_handed)
    });

    let mut armor_count: u32 = 0;
    let mut armor_rank_sum: usize = 0;
    for item in equipped {
        if ARMOR_SLOTS.contains(&item.slot) {
            let rank = if item.rank.is_empty() {
                "none"
            } else {
                item.rank.as_str()
            };
            if suitable_item(item, role, class_id, rank, has_two_handed) {
                armor_count += 1;
                armor_rank_sum += rank_of(Some(rank));
            }
        }
    }

    let weapon_rank = weapon.map_or(0, |w| rank_of(Some(w.rank.as_str())) as u32);
    let armor_rank = if armor_count > 0 {
        armor_rank_sum as f64 / f64::from(armor_count)
    } else {
        0.0
    };
    let base_kit = (if weapon.is_some() { 0.25 } else { 0.0 })
        + (f64::from(armor_count) * 0.1).min(0.45);
    let role_adj = match role {
        "tank" => 0.45,
        "healer" | "buffer" => -0.7,
        "mage" => -0.25,
        _ => 0.0,
    };
    let base_level = if level.is_finite() && level != 0.0 {
        level.max(1.0)
    } else {
        1.0
    };
    let effective_level =
        base_level + f64::from(weapon_rank) * 1.25 + armor_rank * 0.65 + base_kit + role_adj;

    let mut out = CombatReadiness {
        role: role.to_string(),
        has_weapon: weapon.is_some(),
        armor_count,
        weapon_rank,
        armor_rank,
        effective_level,
        solo_level_bound: 0.0,
    };
    out.solo_level_bound = solo_level_bound(&out);
    out
}

// ---------------------------------------------------------------------------
// Party Need Assessment, Source Effort & Voluntary Hunt Band
// ---------------------------------------------------------------------------

pub fn hard_party_reason(readiness: &CombatReadiness) -> Option<&'static str> {
    if !readiness.has_weapon {
        return Some("missing_weapon");
    }
    if (readiness.role == "healer" || readiness.role == "buffer") && readiness.armor_count < 2 {
        return Some("unprepared_support");
    }
    None
}

pub fn solo_level_bound(readiness: &CombatReadiness) -> f64 {
    if hard_party_reason(readiness).is_some() {
        f64::NEG_INFINITY
    } else if readiness.effective_level.is_nan() {
        f64::INFINITY
    } else {
        readiness.effective_level
    }
}

pub fn solo_safe_at_level(readiness: &CombatReadiness, target_level: f64) -> bool {
    let bound = solo_level_bound(readiness);
    bound != f64::NEG_INFINITY && !(target_level > bound)
}

pub fn source_assessment_reason(readiness: &CombatReadiness, target_level: f64) -> &'static str {
    if let Some(hard) = hard_party_reason(readiness) {
        return hard;
    }
    if solo_safe_at_level(readiness, target_level) {
        return "solo_ready";
    }
    if readiness.effective_level - target_level < -2.0 {
        "underleveled"
    } else {
        "tight_level_margin"
    }
}

pub fn party_need_assessment(
    is_raid: bool,
    readiness: &CombatReadiness,
    target_level: f64,
) -> (&'static str, &'static str) {
    if is_raid {
        return ("required", "raid_roster_required");
    }
    let reason = source_assessment_reason(readiness, target_level);
    let need = match reason {
        "solo_ready" => "solo_ok",
        "tight_level_margin" => "preferred",
        _ => "required",
    };
    (need, reason)
}

#[derive(Debug, Clone, Copy)]
pub struct RaidEstimateInput {
    pub success_chance: f64,
    pub preparation_seconds: f64,
    pub fight_seconds: f64,
    pub recovery_seconds: f64,
}

pub fn source_effort(
    expected_yield: f64,
    is_raid: bool,
    raid_roster_size: f64,
    estimate: Option<RaidEstimateInput>,
    solo_safe: bool,
) -> f64 {
    let y = clean_num(expected_yield).max(0.000_001);
    let attempts = 1.0 / y;
    if is_raid {
        let roster_labor = (clean_num(raid_roster_size).floor() as i32)
            .max(RAID_MIN_ROSTER_LABOR) as f64;
        if let Some(est) = estimate {
            let raw_chance = if est.success_chance.is_finite() && est.success_chance != 0.0 {
                est.success_chance
            } else {
                0.1
            };
            let chance = raw_chance.clamp(0.1, 1.0);
            let prep = clean_num(est.preparation_seconds).max(0.0);
            let fight = clean_num(est.fight_seconds).max(1.0);
            let rec = clean_num(est.recovery_seconds).max(0.0);
            let seconds = prep + fight + (1.0 - chance) * rec;
            return attempts * roster_labor * seconds / 20.0 / chance;
        }
        return attempts * roster_labor;
    }
    attempts * if solo_safe { 1.0 } else { 1.35 }
}

pub fn source_floors_below(gap: Option<f64>, min_level_gap: f64) -> u32 {
    let Some(g) = gap else {
        return 0;
    };
    if !g.is_finite() {
        return 0;
    }
    u32::from(g < min_level_gap) + u32::from(g < -15.0)
}

// ---------------------------------------------------------------------------
// C4 Armor Sets & Equip-Upgrades Engine
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct ArmorSetDef {
    chest: i32,
    legs: i32,
    head: i32,
    gloves: i32,
    feet: i32,
    skill_id: i32,
}

const C4_ARMOR_SETS: &[ArmorSetDef] = &[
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
        3503 => { s.max_mp_add = 80.0; }
        3504 => { s.m_atk_mul = 1.1; s.reg_mp = 0.95; }
        3505 => { s.max_mp_add = 92.0; }
        3506 => { s.p_def_mul = 1.05; s.max_hp_add = 153.0; }
        3507 => { s.run_spd_add = 7.0; s.wit_val = 1.0; s.int_val = -1.0; }
        3508 => { s.p_evasion_rate_add = 4.0; }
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

fn complete_set_indices(item_ids: &[i32]) -> Vec<usize> {
    let id_set: HashSet<i32> = item_ids.iter().copied().collect();
    let mut out = Vec::new();
    for (idx, set) in C4_ARMOR_SETS.iter().enumerate() {
        let parts = [set.chest, set.legs, set.head, set.gloves, set.feet];
        if parts.iter().all(|&req| req == 0 || id_set.contains(&req)) {
            out.push(idx);
        }
    }
    out
}

fn score_armor_items(items: &[&GearItem], role: &str, class_id: Option<f64>) -> f64 {
    let mut defense = 0.0_f64;
    let mut mana = 0.0_f64;
    let mut ids = Vec::with_capacity(items.len());
    for item in items {
        ids.push(item.self_id as i32);
        if is_armor_slot(item.slot) {
            defense += clean_num(item.p_def);
            mana += clean_num(item.max_mp);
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

#[derive(Debug, Clone)]
pub struct EquipEntryInput {
    pub item: GearItem,
    pub amount: f64,
    pub entry_slot: i32,
    pub equipped: bool,
    pub explicit_slots: Option<Vec<f64>>,
    pub is_starter: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EquipEntryResult {
    pub entry_index: usize,
    pub self_id: f64,
    pub equipped: bool,
    pub equipped_count: u32,
    pub equipped_slots: Vec<i32>,
    pub slot: i32,
    pub touched: bool,
}

fn pair_group(slot: i32) -> Option<&'static str> {
    match slot {
        1 | 2 => Some("ears"),
        4 | 5 => Some("rings"),
        _ => None,
    }
}

pub fn equip_upgrades_plan(
    entries: &[EquipEntryInput],
    level: f64,
    role: &str,
    class_id: Option<f64>,
    state_has_two_handed_weapon: bool,
) -> Vec<EquipEntryResult> {
    let mut candidates: Vec<usize> = Vec::new();
    for (idx, row) in entries.iter().enumerate() {
        if row.amount >= 1.0
            && equipment_candidate(&row.item, level, role, class_id, state_has_two_handed_weapon)
        {
            candidates.push(idx);
        }
    }

    let ordinary: Vec<usize> = candidates
        .iter()
        .copied()
        .filter(|&idx| pair_group(entries[idx].item.slot).is_none())
        .collect();

    // Preserve insertion order of keys like JS Map.
    let mut best: Vec<(String, usize)> = Vec::new();
    let find_best_pos = |best: &[(String, usize)], k: &str| best.iter().position(|(key, _)| key == k);

    for &idx in &ordinary {
        let key = equipment_slot_key(entries[idx].item.slot);
        if let Some(pos) = find_best_pos(&best, &key) {
            let cur_idx = best[pos].1;
            if equipment_item_better(&entries[idx].item, Some(&entries[cur_idx].item), role, class_id)
            {
                best[pos].1 = idx;
            }
        } else {
            best.push((key, idx));
        }
    }

    if find_best_pos(&best, "weapon").is_none() {
        let mut worn: Vec<usize> = Vec::new();
        for (idx, row) in entries.iter().enumerate() {
            if row.item.kind.starts_with("Weapon.") {
                let es = equipped_slots_for(
                    Some(row.amount),
                    row.entry_slot,
                    row.item.slot,
                    row.equipped,
                    row.explicit_slots.as_deref(),
                );
                if es.iter().any(|&s| s == 7 || s == 14) {
                    worn.push(idx);
                }
            }
        }
        if worn.is_empty() {
            let grade = rank_of(Some(grade_for_level(level)));
            let mut best_pick: Option<(usize, f64, f64, f64)> = None;
            for (idx, row) in entries.iter().enumerate() {
                if row.amount < 1.0
                    || !is_weapon_slot(row.item.slot)
                    || !row.item.is_real
                    || rank_of(Some(row.item.rank.as_str())) > grade
                    || !row.item.kind.starts_with("Weapon.")
                    || row.item.kind == "Weapon.Pet"
                    || !(row.item.price > 0.0)
                {
                    continue;
                }
                let sc = score_weapon(row.item.p_atk, row.item.m_atk, role, class_id);
                let pr = row.item.price;
                let id = row.item.self_id;
                let better = match best_pick {
                    None => true,
                    Some((_, bs, bp, bid)) => {
                        sc > bs || (sc == bs && (pr < bp || (pr == bp && id < bid)))
                    }
                };
                if better {
                    best_pick = Some((idx, sc, pr, id));
                }
            }
            if let Some((pick_idx, _, _, _)) = best_pick {
                best.push(("weapon".to_string(), pick_idx));
            }
        } else if worn.len() > 1 {
            worn.sort_by(|&a, &b| {
                let ra = &entries[a];
                let rb = &entries[b];
                u8::from(rb.is_starter)
                    .cmp(&u8::from(ra.is_starter))
                    .then_with(|| {
                        f64_cmp_desc(
                            item_score(&ra.item, role, class_id),
                            item_score(&rb.item, role, class_id),
                        )
                    })
                    .then_with(|| f64_cmp_asc(ra.item.self_id, rb.item.self_id))
            });
            best.push(("weapon".to_string(), worn[0]));
        }
    }

    // Full body (15) vs separates (10, 11).
    if let Some(full_pos) = find_best_pos(&best, "15") {
        let chest_pos = find_best_pos(&best, "10");
        let legs_pos = find_best_pos(&best, "11");
        if chest_pos.is_some() || legs_pos.is_some() {
            let mut sep_score = 0.0;
            if let Some(p) = chest_pos {
                sep_score += item_score(&entries[best[p].1].item, role, class_id);
            }
            if let Some(p) = legs_pos {
                sep_score += item_score(&entries[best[p].1].item, role, class_id);
            }
            let full_score = item_score(&entries[best[full_pos].1].item, role, class_id);
            if sep_score >= full_score {
                best.retain(|(k, _)| k != "15");
            } else {
                best.retain(|(k, _)| k != "10" && k != "11");
            }
        }
    }

    // Armor set optimization over ordinary armor candidates.
    let available_armor: Vec<usize> = ordinary
        .iter()
        .copied()
        .filter(|&idx| is_armor_slot(entries[idx].item.slot))
        .collect();
    let avail_ids: Vec<i32> = available_armor
        .iter()
        .map(|&idx| entries[idx].item.self_id as i32)
        .collect();
    if !complete_set_indices(&avail_ids).is_empty() {
        let mut current_armor: Vec<usize> = Vec::new();
        for &idx in &available_armor {
            let row = &entries[idx];
            if !equipped_slots_for(
                Some(row.amount),
                row.entry_slot,
                row.item.slot,
                row.equipped,
                row.explicit_slots.as_deref(),
            )
            .is_empty()
            {
                current_armor.push(idx);
            }
        }

        // Optimize armor (baseline = best's armor slots, available = available_armor)
        let init_indices: Vec<usize> = best
            .iter()
            .filter(|(_, idx)| is_armor_slot(entries[*idx].item.slot))
            .map(|(_, idx)| *idx)
            .collect();
        let init_refs: Vec<&GearItem> = init_indices.iter().map(|&i| &entries[i].item).collect();
        let mut best_armor_indices = init_indices.clone();
        let mut best_armor_score = score_armor_items(&init_refs, role, class_id);

        let mut avail_by_id: HashMap<i32, usize> = HashMap::new();
        for &idx in &available_armor {
            avail_by_id
                .entry(entries[idx].item.self_id as i32)
                .or_insert(idx);
        }

        for set in C4_ARMOR_SETS {
            let reqs = [set.chest, set.legs, set.head, set.gloves, set.feet];
            let mut part_indices = Vec::with_capacity(5);
            let mut all_present = true;
            for req in reqs {
                if req == 0 {
                    continue;
                }
                if let Some(&idx) = avail_by_id.get(&req) {
                    part_indices.push(idx);
                } else {
                    all_present = false;
                    break;
                }
            }
            if !all_present {
                continue;
            }
            let mut slots: HashSet<i32> =
                part_indices.iter().map(|&i| entries[i].item.slot).collect();
            if slots.contains(&15) {
                slots.insert(10);
                slots.insert(11);
            } else if slots.contains(&10) || slots.contains(&11) {
                slots.insert(15);
            }
            let mut cand_indices: Vec<usize> = init_indices
                .iter()
                .copied()
                .filter(|&i| !slots.contains(&entries[i].item.slot))
                .collect();
            cand_indices.extend_from_slice(&part_indices);
            let cand_refs: Vec<&GearItem> = cand_indices.iter().map(|&i| &entries[i].item).collect();
            let cand_score = score_armor_items(&cand_refs, role, class_id);
            if cand_score > best_armor_score + 0.01 {
                best_armor_score = cand_score;
                best_armor_indices = cand_indices;
            }
        }

        let current_refs: Vec<&GearItem> = current_armor.iter().map(|&i| &entries[i].item).collect();
        let current_score = score_armor_items(&current_refs, role, class_id);
        let chosen = if current_score >= best_armor_score {
            current_armor
        } else {
            best_armor_indices
        };
        best.retain(|(k, _)| !matches!(k.as_str(), "6" | "9" | "10" | "11" | "12" | "15"));
        for idx in chosen {
            let slot_k = entries[idx].item.slot.to_string();
            if let Some(pos) = find_best_pos(&best, &slot_k) {
                best[pos].1 = idx;
            } else {
                best.push((slot_k, idx));
            }
        }
    }

    // Initialize mutable output state from current entries.
    let mut state: Vec<EquipEntryResult> = entries
        .iter()
        .enumerate()
        .map(|(idx, row)| {
            let es = equipped_slots_for(
                Some(row.amount),
                row.entry_slot,
                row.item.slot,
                row.equipped,
                row.explicit_slots.as_deref(),
            );
            EquipEntryResult {
                entry_index: idx,
                self_id: row.item.self_id,
                equipped: row.equipped,
                equipped_count: es.len() as u32,
                equipped_slots: es,
                slot: row.entry_slot,
                touched: false,
            }
        })
        .collect();

    let set_unequipped = |out: &mut EquipEntryResult| {
        out.equipped = false;
        out.equipped_count = 0;
        out.equipped_slots.clear();
        out.touched = true;
    };

    if !uses_shield(role, class_id) {
        for (idx, row) in entries.iter().enumerate() {
            if row.item.slot == 8 && state[idx].equipped_slots.contains(&8) {
                set_unequipped(&mut state[idx]);
            }
        }
    }

    for (_, cand_idx) in best {
        let slot = entries[cand_idx].item.slot;
        let cand_self_id = entries[cand_idx].item.self_id;
        for (idx, row) in entries.iter().enumerate() {
            let owned_slot = if row.item.slot != 0 {
                row.item.slot
            } else {
                state[idx].slot
            };
            if equipment_replacement_conflict(slot, owned_slot) && row.item.self_id != cand_self_id
            {
                set_unequipped(&mut state[idx]);
            }
        }
        if slot == 15 {
            for out in &mut state {
                if out.equipped_slots.contains(&10) || out.equipped_slots.contains(&11) {
                    set_unequipped(out);
                }
            }
        } else if slot == 10 || slot == 11 {
            for out in &mut state {
                if out.equipped_slots.contains(&15) {
                    set_unequipped(out);
                }
            }
        }
        state[cand_idx].equipped = true;
        state[cand_idx].equipped_count = 1;
        state[cand_idx].equipped_slots = vec![slot];
        state[cand_idx].slot = slot;
        state[cand_idx].touched = true;
    }

    for group in ["ears", "rings"] {
        let group_cands: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&idx| pair_group(entries[idx].item.slot) == Some(group))
            .collect();
        let slots: [i32; 2] = if group == "ears" { [1, 2] } else { [4, 5] };
        let mut expanded: Vec<usize> = Vec::new();
        for &idx in &group_cands {
            let copies = (entries[idx].amount.floor() as usize).min(2);
            for _ in 0..copies {
                expanded.push(idx);
            }
        }
        expanded.sort_by(|&a, &b| {
            f64_cmp_desc(
                item_score(&entries[a].item, role, class_id),
                item_score(&entries[b].item, role, class_id),
            )
            .then_with(|| f64_cmp_asc(clean_num(entries[a].item.price), clean_num(entries[b].item.price)))
            .then_with(|| f64_cmp_asc(entries[a].item.self_id, entries[b].item.self_id))
        });
        expanded.truncate(2);

        for &idx in &group_cands {
            set_unequipped(&mut state[idx]);
        }
        for (slot_pos, &idx) in expanded.iter().enumerate() {
            state[idx].equipped_slots.push(slots[slot_pos]);
            state[idx].equipped_slots.sort_unstable();
            state[idx].equipped_count = state[idx].equipped_slots.len() as u32;
            state[idx].equipped = true;
            state[idx].touched = true;
            state[idx].slot = if entries[idx].entry_slot != 0 {
                entries[idx].entry_slot
            } else {
                slots[0]
            };
        }
    }

    let has_two_handed_after = state.iter().enumerate().any(|(idx, out)| {
        out.equipped_slots.contains(&14) && entries[idx].item.kind.starts_with("Weapon.")
    });
    if has_two_handed_after {
        for (idx, row) in entries.iter().enumerate() {
            if row.item.slot == 8 {
                set_unequipped(&mut state[idx]);
            }
        }
    }

    state
}

// ---------------------------------------------------------------------------
// Shortlist, Opportunity Score & Candidate Selection
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ShortlistCandidateInput {
    pub index: usize,
    pub self_id: f64,
    pub slot: i32,
    pub price: f64,
}

pub fn shortlist_candidate_indices(
    candidates: &[ShortlistCandidateInput],
    by_recipe_id: bool,
    shortlist_offset: f64,
) -> Vec<usize> {
    if by_recipe_id {
        return candidates.iter().map(|c| c.index).collect();
    }
    let offset = clean_num(shortlist_offset).floor().max(0.0) as usize;
    let mut group_keys: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<&ShortlistCandidateInput>> = HashMap::new();
    for cand in candidates {
        let key = equipment_slot_key(cand.slot);
        if !groups.contains_key(&key) {
            group_keys.push(key.clone());
        }
        groups.entry(key).or_default().push(cand);
    }
    let mut out = Vec::new();
    for key in group_keys {
        if let Some(mut list) = groups.remove(&key) {
            list.sort_by(|a, b| {
                f64_cmp_asc(clean_num(a.price), clean_num(b.price))
                    .then_with(|| f64_cmp_asc(a.self_id, b.self_id))
            });
            let end = offset.saturating_add(3).min(list.len());
            if offset < end {
                for cand in &list[offset..end] {
                    out.push(cand.index);
                }
            }
        }
    }
    out
}

pub fn opportunity_score(
    item_score_val: f64,
    current_slot_score_val: f64,
    slot_priority_val: f64,
    price: f64,
    effort: f64,
    has_recipe: bool,
) -> f64 {
    if !effort.is_finite() && !has_recipe {
        return 0.0;
    }
    let improvement = (item_score_val - current_slot_score_val + 2.0).max(1.0);
    let normalized_effort = if effort.is_finite() {
        effort.max(1.0)
    } else {
        (clean_num(price) / 1000.0).max(1.0)
    };
    (slot_priority_val * improvement) / normalized_effort
}

#[derive(Debug, Clone)]
pub struct EvaluatedCandidateInput {
    pub index: usize,
    pub self_id: f64,
    pub slot: i32,
    pub price: f64,
    pub effort: f64,
    pub score: f64,
}

pub fn pick_preferred_candidate(
    mut entries: Vec<EvaluatedCandidateInput>,
    live_availability: bool,
    character_id: f64,
) -> Option<usize> {
    entries.sort_by(|a, b| {
        let delta = b.score - a.score;
        if delta.abs() > 0.000_001 {
            return f64_cmp_desc(a.score, b.score);
        }
        slot_priority(b.slot)
            .cmp(&slot_priority(a.slot))
            .then_with(|| f64_cmp_asc(clean_num(a.price), clean_num(b.price)))
            .then_with(|| f64_cmp_asc(a.self_id, b.self_id))
    });
    let available: Vec<EvaluatedCandidateInput> = if live_availability {
        entries
            .into_iter()
            .filter(|e| e.effort.is_finite())
            .collect()
    } else {
        entries
    };
    let top_score = available.first().map_or(0.0, |e| e.score);
    let threshold = top_score * 0.85;
    let peers: Vec<&EvaluatedCandidateInput> = available
        .iter()
        .filter(|e| e.score >= threshold)
        .collect();
    if peers.is_empty() {
        return None;
    }
    let cid = clean_num(character_id) as i64 as i32;
    let hash = cid.wrapping_mul(2_654_435_761_u32 as i32) as u32;
    let idx = (hash as usize) % peers.len();
    Some(peers[idx].index)
}

// ---------------------------------------------------------------------------
// Static NPC Upgrade & Bridge Selection
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct BridgeCandidateInput {
    pub index: usize,
    pub self_id: f64,
    pub rank: String,
    pub cost: f64,
    pub score: f64,
}

pub fn choose_bridge_index(
    candidates: &[BridgeCandidateInput],
    spendable: f64,
    bridge_rank: usize,
    keep_id: f64,
) -> Option<usize> {
    if keep_id != 0.0 && keep_id.is_finite() {
        if let Some(c) = candidates.iter().find(|c| c.self_id == keep_id) {
            return Some(c.index);
        }
    }
    if let Some(c) = candidates
        .iter()
        .find(|c| rank_of(Some(c.rank.as_str())) >= bridge_rank && c.cost <= spendable)
    {
        return Some(c.index);
    }
    if let Some(c) = candidates.iter().find(|c| c.cost <= spendable) {
        return Some(c.index);
    }
    candidates.first().map(|c| c.index)
}

#[derive(Debug, Clone)]
pub struct NpcSlotCandidateInput {
    pub candidate_index: usize,
    pub slot: i32,
    pub price: f64,
    pub item_score: f64,
}

#[derive(Debug, Clone)]
pub struct NpcSlotStateInput {
    pub slot: i32,
    pub has_current: bool,
    pub current_rank: String,
    pub current_score: f64,
    pub baseline_armor_score: Option<f64>,
    pub candidates: Vec<NpcSlotCandidateInput>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StaticNpcDecision {
    Candidate {
        slot: i32,
        candidate_index: usize,
        reason: &'static str,
    },
    DualBridge,
    None,
}

pub fn static_npc_upgrade_decision(
    slots: &[NpcSlotStateInput],
    level: f64,
    target_rank: &str,
    spendable: f64,
    required_dual: bool,
    has_dual_bridge: bool,
    dual_bridge_funded: bool,
    has_upgraded_weapon: bool,
) -> StaticNpcDecision {
    let target_rank_idx = rank_of(Some(target_rank));
    let mut saving: Option<StaticNpcDecision> = None;

    for s in slots {
        if s.has_current
            && rank_of(Some(s.current_rank.as_str())) >= target_rank_idx
            && !(required_dual && s.slot == 14)
        {
            continue;
        }
        let Some(first) = s.candidates.first() else {
            if required_dual && s.slot == 14 && has_dual_bridge {
                if dual_bridge_funded {
                    return StaticNpcDecision::DualBridge;
                }
                if saving.is_none() {
                    saving = Some(StaticNpcDecision::DualBridge);
                }
            }
            continue;
        };
        let reason = if required_dual && s.slot == 14 {
            "required_dual_sword"
        } else {
            "npc_progression"
        };
        let decision = StaticNpcDecision::Candidate {
            slot: s.slot,
            candidate_index: first.candidate_index,
            reason,
        };
        if first.price <= spendable {
            return decision;
        }
        if saving.is_none() {
            saving = Some(decision);
        }
    }

    if let Some(sav) = saving {
        return sav;
    }

    if rank_of(Some(grade_for_level(level))) > rank_of(Some("d")) {
        return StaticNpcDecision::None;
    }

    struct Improvement {
        slot: i32,
        candidate_index: usize,
        basic_armor: bool,
        slot_prio: i32,
        gain_per_price: f64,
        price: f64,
    }
    let mut improvements = Vec::new();
    for s in slots {
        let current_score = if s.has_current { s.current_score } else { 0.0 };
        let basic_armor = has_upgraded_weapon
            && s.baseline_armor_score
                .is_some_and(|base| current_score < base);
        for c in &s.candidates {
            if c.price > spendable {
                continue;
            }
            let gain = c.item_score - current_score;
            improvements.push(Improvement {
                slot: s.slot,
                candidate_index: c.candidate_index,
                basic_armor,
                slot_prio: slot_priority(c.slot),
                gain_per_price: gain / c.price.max(1.0),
                price: c.price,
            });
        }
    }
    improvements.sort_by(|a, b| {
        u8::from(b.basic_armor)
            .cmp(&u8::from(a.basic_armor))
            .then_with(|| b.slot_prio.cmp(&a.slot_prio))
            .then_with(|| f64_cmp_desc(a.gain_per_price, b.gain_per_price))
            .then_with(|| f64_cmp_asc(a.price, b.price))
    });
    match improvements.first() {
        Some(best) => StaticNpcDecision::Candidate {
            slot: best.slot,
            candidate_index: best.candidate_index,
            reason: "npc_progression",
        },
        None => StaticNpcDecision::None,
    }
}

// ---------------------------------------------------------------------------
// Recovery, Failure Detection, Clan Lock, Replan Context & Finalization
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryEntry {
    pub target_id: f64,
    pub npc_id: Option<f64>,
    pub item_id: Option<f64>,
    pub reason: String,
    pub failed_at: f64,
    pub until: Option<f64>,
    pub wake: Option<[i32; 3]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TargetProgress {
    pub npc_id: f64,
    pub resolves: f64,
    pub target_kills: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LevelingRecovery {
    pub reason: String,
    pub started_at: f64,
    pub resume_level: f64,
    pub resume_exp: f64,
    pub target_id: f64,
    pub npc_id: f64,
    pub spot_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PlanSummary {
    pub status: String,
    pub strategy: String,
    pub reason: Option<String>,
    pub grade: Option<String>,
    pub planned_for_level: f64,
    pub rate_model_version: f64,
    pub rate_profile_signature: String,
    pub expected_kills: f64,
    pub expected_effort: f64,
    pub expected_kills_limit: Option<f64>,
    pub started_at: Option<f64>,
    pub party_need: Option<String>,
    pub party_need_reason: Option<String>,
    pub requires_party: bool,
    pub target_self_id: f64,
    pub target_slot: i32,
    pub combine_result_id: Option<f64>,
    pub next_spot_id: Option<String>,
    pub next_npc_id: f64,
    pub next_item_id: f64,
    pub next_source_kind: Option<String>,
    pub next_raid_boss: bool,
    pub next_raid_boss_template_id: f64,
    pub clan_id: f64,
    pub clan_goal_key: String,
    pub weapon_bridge: bool,
    pub target_progress: Option<TargetProgress>,
    pub recovery_targets: Vec<RecoveryEntry>,
    pub leveling_recovery: Option<LevelingRecovery>,
    pub prog_baseline_level: Option<f64>,
    pub prog_baseline_exp: Option<f64>,
    pub stall_kills: Option<f64>,
    pub has_acquisition_progress: bool,
    pub acquisition_progress_amounts: HashMap<String, f64>,
}

pub fn within_expected_kill_limit(
    strategy: &str,
    expected_effort: Option<f64>,
    expected_kills: Option<f64>,
    persisted_limit: Option<f64>,
    max_expected_kills: Option<f64>,
) -> bool {
    let limit = match max_expected_kills {
        Some(v) if v.is_finite() && v > 0.0 => v,
        _ => match persisted_limit {
            Some(v) if v.is_finite() && v > 0.0 => v,
            _ => return true,
        },
    };
    if strategy != "direct_drop" && strategy != "craft" {
        return true;
    }
    let eff = expected_effort
        .filter(|v| v.is_finite())
        .or_else(|| expected_kills.filter(|v| v.is_finite()))
        .unwrap_or(0.0)
        .max(0.0);
    eff <= limit
}

pub fn recovery_wake(level: f64, equipped: &[GearItem], in_party: bool) -> [i32; 3] {
    let lv = if level.is_finite() && level != 0.0 {
        level as i32
    } else {
        1
    };
    let weapon_rank = equipped
        .iter()
        .find(|item| is_weapon_slot(item.slot))
        .map_or(-1, |w| {
            let r = if w.rank.is_empty() {
                "none"
            } else {
                w.rank.as_str()
            };
            rank_of(Some(r)) as i32
        });
    [lv, weapon_rank, i32::from(in_party)]
}

pub fn recovery_entry_live(entry: &RecoveryEntry, timestamp: f64, current_wake: [i32; 3]) -> bool {
    let Some(wake) = entry.wake else {
        return entry.until.unwrap_or(0.0) > timestamp;
    };
    wake == current_wake && entry.until.map_or(true, |u| u > timestamp)
}

pub fn is_clan_owned_plan(clan_id: f64, goal_key: &str) -> bool {
    clean_num(clan_id) > 0.0 && !goal_key.trim().is_empty()
}

pub fn equipment_target_fulfilled(
    target_self_id: f64,
    combine_result_id: Option<f64>,
    target_slot: i32,
    equipped: bool,
    equipped_slots: &[i32],
) -> bool {
    let tid = clean_num(target_self_id);
    if tid <= 0.0 || target_slot <= 0 {
        return false;
    }
    if let Some(cid) = combine_result_id {
        if cid != 0.0 && cid != tid {
            return false;
        }
    }
    if !equipped {
        return false;
    }
    equipped_slots.iter().any(|&slot| {
        slot == target_slot || (is_weapon_slot(slot) && is_weapon_slot(target_slot))
    })
}

#[inline]
pub fn counter_restarted(current: &TargetProgress, baseline: &TargetProgress) -> bool {
    current.resolves < baseline.resolves || current.target_kills < baseline.target_kills
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanFailure {
    pub reason: String,
    pub target_id: f64,
    pub npc_id: Option<f64>,
    pub item_id: Option<f64>,
    pub resolves: f64,
    pub target_kills: f64,
    pub attempts: Option<f64>,
    pub age_ms: Option<f64>,
}

pub fn direct_plan_failure(
    plan: &PlanSummary,
    is_raid_eligible_npc: bool,
    current_counter: &TargetProgress,
    timestamp: f64,
) -> Option<PlanFailure> {
    if plan.status != "active" || plan.strategy != "direct_drop" {
        return None;
    }
    if is_clan_owned_plan(plan.clan_id, &plan.clan_goal_key)
        && plan.next_source_kind.as_deref() == Some("raid")
        && is_raid_eligible_npc
    {
        return None;
    }
    let target_id = if plan.target_self_id != 0.0 {
        plan.target_self_id
    } else {
        plan.next_item_id
    };
    let npc_id = plan.next_npc_id;
    if !(target_id > 0.0) || !(npc_id > 0.0) {
        return None;
    }
    let baseline = plan.target_progress.as_ref()?;
    if baseline.npc_id != npc_id || counter_restarted(current_counter, baseline) {
        return None;
    }
    let resolves = (current_counter.resolves - baseline.resolves).max(0.0);
    let target_kills = (current_counter.target_kills - baseline.target_kills).max(0.0);
    let started = plan.started_at.unwrap_or(timestamp);
    let age_ms = (timestamp - started).max(0.0);
    let reason = direct_progress_failure(resolves, target_kills, plan.expected_kills)?;
    Some(PlanFailure {
        reason: reason.into(),
        target_id,
        npc_id: Some(npc_id),
        item_id: None,
        resolves,
        target_kills,
        attempts: None,
        age_ms: Some(age_ms),
    })
}

/// Streaming combat already has the increments since the route started.
/// It need not rebuild a complete plan to check one more resolve.
pub fn direct_progress_failure(
    resolves: f64,
    target_kills: f64,
    expected_kills: f64,
) -> Option<&'static str> {
    if resolves < f64::from(DIRECT_FAILURE_RESOLVE_LIMIT) {
        return None;
    }
    if target_kills == 0.0 {
        return Some("combat_unviable");
    }
    let exhaustion = (expected_kills.max(1.0) * DIRECT_DROP_EXHAUSTION_MULTIPLIER)
        .ceil()
        .max(12.0);
    (target_kills >= exhaustion).then_some("drop_exhausted")
}

pub fn party_route_failure(
    plan: &PlanSummary,
    request_status: Option<&str>,
    request_attempts: f64,
    request_target_id: f64,
    request_npc_id: f64,
    timestamp: f64,
) -> Option<PlanFailure> {
    if plan.status != "active" || (plan.strategy != "direct_drop" && plan.strategy != "craft") {
        return None;
    }
    if plan.party_need.as_deref() != Some("required") && !plan.requires_party {
        return None;
    }
    if request_status != Some("closed")
        || request_attempts < f64::from(PARTY_ROUTE_FAILURE_ATTEMPT_LIMIT)
    {
        return None;
    }
    let target_id = if plan.target_self_id != 0.0 {
        plan.target_self_id
    } else if plan.strategy == "direct_drop" {
        plan.next_item_id
    } else {
        0.0
    };
    let npc_id = plan.next_npc_id;
    if !(target_id > 0.0) || !(npc_id > 0.0) {
        return None;
    }
    if request_target_id > 0.0 && request_target_id != target_id {
        return None;
    }
    if request_npc_id > 0.0 && request_npc_id != npc_id {
        return None;
    }
    let started = plan.started_at.unwrap_or(timestamp);
    Some(PlanFailure {
        reason: "party_route_unavailable".to_string(),
        target_id,
        npc_id: Some(npc_id),
        item_id: None,
        resolves: 0.0,
        target_kills: 0.0,
        attempts: Some(request_attempts),
        age_ms: Some((timestamp - started).max(0.0)),
    })
}

pub fn craft_plan_failure(
    plan: &PlanSummary,
    kills: f64,
    current_amounts: &HashMap<String, f64>,
) -> Option<PlanFailure> {
    if plan.status != "active"
        || plan.strategy != "craft"
        || is_clan_owned_plan(plan.clan_id, &plan.clan_goal_key)
    {
        return None;
    }
    if !plan.has_acquisition_progress {
        return None;
    }
    let stall_kills = plan.stall_kills.unwrap_or(f64::INFINITY);
    if !(kills >= stall_kills) {
        return None;
    }
    for (id, &amt) in current_amounts {
        let prev = plan
            .acquisition_progress_amounts
            .get(id)
            .copied()
            .unwrap_or(0.0);
        if amt > prev {
            return None;
        }
    }
    Some(PlanFailure {
        reason: "craft_stalled".to_string(),
        target_id: plan.target_self_id,
        npc_id: Some(plan.next_npc_id),
        item_id: Some(plan.next_item_id),
        resolves: 0.0,
        target_kills: 0.0,
        attempts: None,
        age_ms: None,
    })
}

pub fn leveling_recovery_for(
    plan: Option<&PlanSummary>,
    level: f64,
    exp: f64,
    acquisition_level: f64,
    exp_lost: f64,
    penalty_applied_at: f64,
    exp_before_death: f64,
    has_active_backoff: bool,
    death_pressure_reason: Option<&str>,
    timestamp: f64,
) -> Option<LevelingRecovery> {
    let p = plan?;
    if let Some(stored) = &p.leveling_recovery {
        let active = clean_num(exp) < stored.resume_exp
            || (if level.is_finite() && level != 0.0 {
                level
            } else {
                1.0
            }) < stored.resume_level
            || (stored.spot_id.is_some() && (has_active_backoff || death_pressure_reason.is_some()));
        return if active { Some(stored.clone()) } else { None };
    }
    if p.status != "active" || (p.strategy != "direct_drop" && p.strategy != "craft") {
        return None;
    }
    let lv = if level.is_finite() && level != 0.0 {
        level
    } else {
        1.0
    };
    let baseline_lv = p
        .prog_baseline_level
        .unwrap_or(lv)
        .max(if p.planned_for_level != 0.0 {
            p.planned_for_level
        } else {
            lv
        });
    let grade_regression = rank_of(p.grade.as_deref())
        > rank_of(Some(grade_for_level(acquisition_level)))
        && clean_num(exp_lost) > 0.0
        && clean_num(penalty_applied_at) >= p.started_at.unwrap_or(0.0);
    let deleveled = lv < baseline_lv || grade_regression;
    if !deleveled && death_pressure_reason.is_none() {
        return None;
    }
    let reason = if deleveled {
        "level_regression".to_string()
    } else {
        death_pressure_reason
            .filter(|s| !s.is_empty())
            .unwrap_or("death_pressure")
            .to_string()
    };
    let resume_exp = clean_num(exp)
        .max(p.prog_baseline_exp.unwrap_or(0.0))
        .max(clean_num(exp_before_death));
    Some(LevelingRecovery {
        reason,
        started_at: timestamp,
        resume_level: if deleveled { lv.max(baseline_lv) } else { lv },
        resume_exp,
        target_id: p.target_self_id,
        npc_id: p.next_npc_id,
        spot_id: p.next_spot_id.clone(),
    })
}

pub fn is_plan_source_eligible(
    plan: &PlanSummary,
    npc_eligible: bool,
    is_raid_boss: bool,
) -> bool {
    if !(plan.next_npc_id > 0.0) {
        return true;
    }
    if npc_eligible {
        return true;
    }
    is_clan_owned_plan(plan.clan_id, &plan.clan_goal_key)
        && plan.next_source_kind.as_deref() == Some("raid")
        && is_raid_boss
        && (if plan.next_raid_boss_template_id != 0.0 {
            plan.next_raid_boss_template_id
        } else {
            plan.next_npc_id
        }) == plan.next_npc_id
}

#[derive(Debug, Clone)]
pub struct ReplanContextResult {
    pub leveling_recovery: Option<LevelingRecovery>,
    pub plan_current: bool,
    pub route_current: bool,
    pub invalid_source_reason: Option<String>,
    pub invalid_source_npc_id: Option<f64>,
    pub failure: Option<PlanFailure>,
    pub recovery_targets: Vec<RecoveryEntry>,
    pub excluded_target_ids: Vec<f64>,
    pub excluded_material_ids: Vec<f64>,
    pub force_market_target_id: Option<f64>,
}

pub struct ReplanInputs<'a> {
    pub previous_plan: Option<&'a PlanSummary>,
    pub current_grade: &'a str,
    pub current_level: f64,
    pub current_rate_signature: &'a str,
    pub wake: [i32; 3],
    pub target_supported: bool,
    pub acquisition_allowed: bool,
    pub source_allowed: bool,
    pub source_viable: bool,
    pub leveling_recovery: Option<LevelingRecovery>,
    pub direct_failure: Option<PlanFailure>,
    pub party_failure: Option<PlanFailure>,
    pub craft_failure: Option<PlanFailure>,
    pub gear_mark_keys: &'a [f64],
    pub timestamp: f64,
}

pub fn build_replan_context(inp: ReplanInputs<'_>) -> ReplanContextResult {
    let mut recovery_targets: Vec<RecoveryEntry> = inp
        .previous_plan
        .map_or(&[][..], |p| p.recovery_targets.as_slice())
        .iter()
        .filter(|e| recovery_entry_live(e, inp.timestamp, inp.wake) && e.target_id > 0.0)
        .cloned()
        .collect();

    let recorded_failure = inp.previous_plan.is_some_and(|p| {
        p.recovery_targets.iter().any(|e| {
            e.wake.is_some()
                && e.reason == "combat_unviable"
                && e.target_id == p.target_self_id
        })
    });

    let failure = (if !recorded_failure {
        inp.direct_failure
    } else {
        None
    })
    .or(inp.party_failure)
    .or(inp.craft_failure);

    if let Some(ref f) = failure {
        let entry = RecoveryEntry {
            target_id: f.target_id,
            npc_id: f.npc_id,
            item_id: f.item_id,
            reason: f.reason.clone(),
            failed_at: inp.timestamp,
            until: None,
            wake: Some(inp.wake),
        };
        if let Some(pos) = recovery_targets
            .iter()
            .position(|e| e.target_id == f.target_id)
        {
            recovery_targets[pos] = entry;
        } else {
            recovery_targets.push(entry);
        }
    }

    // Evict dormant (wake-based) entries beyond 4 newest by failed_at desc.
    let mut dormant_indices: Vec<(usize, f64)> = recovery_targets
        .iter()
        .enumerate()
        .filter(|(_, e)| e.wake.is_some())
        .map(|(i, e)| (i, e.failed_at))
        .collect();
    dormant_indices.sort_by(|a, b| f64_cmp_desc(a.1, b.1));
    if dormant_indices.len() > 4 {
        let drop_set: HashSet<usize> = dormant_indices[4..].iter().map(|(i, _)| *i).collect();
        let mut idx = 0usize;
        recovery_targets.retain(|_| {
            let keep = !drop_set.contains(&idx);
            idx += 1;
            keep
        });
    }

    let current_market_recovery_target = inp
        .previous_plan
        .filter(|p| p.strategy == "market")
        .and_then(|p| {
            recovery_targets
                .iter()
                .find(|e| e.target_id == p.target_self_id)
                .map(|e| e.target_id)
        });

    let target_allowed = inp.target_supported && inp.acquisition_allowed;
    let prev_same_grade = inp
        .previous_plan
        .is_some_and(|p| p.grade.as_deref() == Some(inp.current_grade));
    let prev_same_level = inp
        .previous_plan
        .is_some_and(|p| p.planned_for_level == inp.current_level);
    let model_current = inp.previous_plan.is_some_and(|p| {
        p.rate_model_version >= f64::from(RATE_MODEL_VERSION)
            && p.rate_profile_signature == inp.current_rate_signature
    });

    let plan_current = target_allowed
        && inp.leveling_recovery.is_none()
        && inp.previous_plan.is_some()
        && prev_same_grade
        && prev_same_level;
    let route_current = plan_current && inp.source_allowed && inp.source_viable && model_current;

    let source_npc_id = inp.previous_plan.map_or(0.0, |p| p.next_npc_id);
    let (invalid_source_reason, invalid_source_npc_id) = if !inp.target_supported {
        (Some("unsupported_item_source".to_string()), None)
    } else if !inp.source_allowed {
        (Some("protected_raid_source".to_string()), Some(source_npc_id))
    } else if !inp.acquisition_allowed {
        (Some("c_kit_incomplete".to_string()), None)
    } else if !inp.source_viable {
        (Some("level_too_low".to_string()), Some(source_npc_id))
    } else {
        (None, None)
    };

    let mut excluded_target_ids: Vec<f64> = recovery_targets.iter().map(|e| e.target_id).collect();
    excluded_target_ids.extend_from_slice(inp.gear_mark_keys);

    let mut excluded_material_ids: Vec<f64> = recovery_targets
        .iter()
        .filter_map(|e| e.item_id.filter(|&v| v != 0.0))
        .collect();
    excluded_material_ids.extend_from_slice(inp.gear_mark_keys);

    let force_market_target_id = failure
        .as_ref()
        .map(|f| f.target_id)
        .or(current_market_recovery_target)
        .filter(|&v| v != 0.0);

    ReplanContextResult {
        leveling_recovery: inp.leveling_recovery,
        plan_current,
        route_current,
        invalid_source_reason,
        invalid_source_npc_id,
        failure,
        recovery_targets,
        excluded_target_ids,
        excluded_material_ids,
        force_market_target_id,
    }
}

#[derive(Debug, Clone)]
pub struct FinalizeMetadata {
    pub use_leveling_recovery: bool,
    pub keep_previous_clan_lock: bool,
    pub grade: String,
    pub update_craft_progress: bool,
    pub update_stall: bool,
    pub stall_kills: f64,
    pub keep_clan_goal: bool,
    pub started_at: f64,
    pub planned_for_level: f64,
    pub baseline_level: f64,
    pub baseline_exp: f64,
    pub recovery_targets: Vec<RecoveryEntry>,
    pub target_progress: Option<TargetProgress>,
}

pub fn compute_finalize_metadata(
    previous_plan: Option<&PlanSummary>,
    raw_plan: &PlanSummary,
    context_recovery_targets: &[RecoveryEntry],
    has_leveling_recovery: bool,
    clan_locked: bool,
    allow_clan_replan: bool,
    level: f64,
    exp: f64,
    wake: [i32; 3],
    current_counter: Option<&TargetProgress>,
    craft_amounts: Option<&HashMap<String, f64>>,
    kills: f64,
    stall_budget: f64,
    timestamp: f64,
) -> FinalizeMetadata {
    let lv = if level.is_finite() && level != 0.0 {
        level
    } else {
        1.0
    };
    if has_leveling_recovery {
        return FinalizeMetadata {
            use_leveling_recovery: true,
            keep_previous_clan_lock: false,
            grade: grade_for_level(lv).to_string(),
            update_craft_progress: false,
            update_stall: false,
            stall_kills: 0.0,
            keep_clan_goal: false,
            started_at: timestamp,
            planned_for_level: lv,
            baseline_level: lv,
            baseline_exp: clean_num(exp),
            recovery_targets: Vec::new(),
            target_progress: None,
        };
    }
    if clan_locked && !allow_clan_replan {
        return FinalizeMetadata {
            use_leveling_recovery: false,
            keep_previous_clan_lock: true,
            grade: grade_for_level(lv).to_string(),
            update_craft_progress: false,
            update_stall: false,
            stall_kills: 0.0,
            keep_clan_goal: false,
            started_at: timestamp,
            planned_for_level: lv,
            baseline_level: lv,
            baseline_exp: clean_num(exp),
            recovery_targets: Vec::new(),
            target_progress: None,
        };
    }

    let same_direct = previous_plan.is_some_and(|p| {
        p.status == "active"
            && p.strategy == "direct_drop"
            && raw_plan.status == "active"
            && raw_plan.strategy == "direct_drop"
            && p.target_self_id == raw_plan.target_self_id
            && p.next_npc_id == raw_plan.next_npc_id
    });
    let same_plan = previous_plan.is_some_and(|p| {
        p.strategy == raw_plan.strategy
            && p.target_self_id == raw_plan.target_self_id
            && p.next_item_id == raw_plan.next_item_id
    });
    let same_clan_target = previous_plan.is_some_and(|p| {
        (clean_num(p.clan_id) > 0.0 || !p.clan_goal_key.is_empty())
            && p.target_self_id == raw_plan.target_self_id
            && p.target_slot == raw_plan.target_slot
    });

    let woke_direct_target = current_counter.is_some()
        && previous_plan.is_some_and(|p| {
            p.recovery_targets.iter().any(|e| {
                e.reason == "combat_unviable"
                    && e.wake.is_some()
                    && e.target_id == raw_plan.target_self_id
                    && !recovery_entry_live(e, timestamp, wake)
            })
        });

    let target_progress = current_counter.map(|cur| {
        if same_direct && !woke_direct_target {
            if let Some(prev_tp) = previous_plan.and_then(|p| p.target_progress.as_ref()) {
                if !counter_restarted(cur, prev_tp) {
                    return prev_tp.clone();
                }
            }
        }
        cur.clone()
    });

    let mut recovery_targets = context_recovery_targets.to_vec();
    if raw_plan.strategy == "market"
        && raw_plan.party_need_reason.as_deref() == Some("market_fallback")
        && !recovery_targets
            .iter()
            .any(|e| e.target_id == raw_plan.target_self_id)
    {
        recovery_targets.push(RecoveryEntry {
            target_id: raw_plan.target_self_id,
            npc_id: None,
            item_id: None,
            reason: "market_alternative".to_string(),
            failed_at: timestamp,
            until: None,
            wake: Some(wake),
        });
    }

    let same_craft_target = previous_plan.is_some_and(|p| {
        p.strategy == "craft" && p.target_self_id == raw_plan.target_self_id
    });
    let progressed = if let Some(amounts) = craft_amounts {
        if !same_craft_target || previous_plan.map_or(true, |p| !p.has_acquisition_progress) {
            true
        } else if let Some(prev) = previous_plan {
            amounts.iter().any(|(id, &amt)| {
                amt > prev
                    .acquisition_progress_amounts
                    .get(id)
                    .copied()
                    .unwrap_or(0.0)
            })
        } else {
            true
        }
    } else {
        false
    };

    let update_craft_progress = craft_amounts.is_some() && progressed;
    let prev_has_stall = previous_plan.is_some_and(|p| p.stall_kills.is_some());
    let update_stall = craft_amounts.is_some() && (progressed || !prev_has_stall);
    let stall_kills = clean_num(kills).max(0.0) + clean_num(stall_budget);

    let started_at = if same_plan {
        previous_plan
            .and_then(|p| p.started_at.filter(|&v| v != 0.0))
            .unwrap_or(timestamp)
    } else {
        timestamp
    };
    let (baseline_level, baseline_exp) = if same_plan {
        if let Some(p) = previous_plan {
            if let (Some(bl), Some(be)) = (p.prog_baseline_level, p.prog_baseline_exp) {
                (bl, be)
            } else {
                (lv, clean_num(exp))
            }
        } else {
            (lv, clean_num(exp))
        }
    } else {
        (lv, clean_num(exp))
    };

    FinalizeMetadata {
        use_leveling_recovery: false,
        keep_previous_clan_lock: false,
        grade: raw_plan
            .grade
            .clone()
            .filter(|g| !g.is_empty())
            .unwrap_or_else(|| grade_for_level(lv).to_string()),
        update_craft_progress,
        update_stall,
        stall_kills,
        keep_clan_goal: same_clan_target,
        started_at,
        planned_for_level: lv,
        baseline_level,
        baseline_exp,
        recovery_targets,
        target_progress,
    }
}

pub fn should_finish_previous_plan(
    prev_grade: Option<&str>,
    prev_strategy: Option<&str>,
    refreshed_grade: Option<&str>,
    refreshed_status: Option<&str>,
    missing_counts: &[f64],
    total_amounts: &[f64],
) -> bool {
    if prev_grade == refreshed_grade || prev_strategy != Some("craft") {
        return false;
    }
    if !matches!(
        refreshed_status,
        Some("active" | "component_ready" | "ready_to_craft")
    ) {
        return false;
    }
    let missing_items = missing_counts.iter().filter(|&&m| m > 0.0).count();
    let total: f64 = total_amounts.iter().map(|&v| clean_num(v)).sum();
    let remaining: f64 = missing_counts
        .iter()
        .filter(|&&m| m > 0.0)
        .map(|&m| clean_num(m))
        .sum();
    missing_items <= 1 || remaining <= total * 0.2
}

pub fn same_objective(
    left_target_id: f64,
    left_spot_id: &str,
    right_target_id: f64,
    right_spot_id: &str,
) -> bool {
    (left_target_id > 0.0 && left_target_id == right_target_id)
        || (!left_spot_id.is_empty() && left_spot_id == right_spot_id)
}

pub fn score_spot(spot_id: &str, plan_status: &str, plan_spot_id: &str) -> i32 {
    if spot_id.is_empty() || plan_status != "active" || plan_spot_id.is_empty() {
        return 0;
    }
    if spot_id == plan_spot_id {
        100_000
    } else {
        0
    }
}

// ---------------------------------------------------------------------------
// Raw Plan Strategy Decision & Retarget Effort/Progress Calculation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct RawStrategyDecision {
    pub strategy: &'static str,
    pub status: &'static str,
    pub buy: bool,
    pub ready_to_craft: bool,
    pub component_ready: bool,
    pub expected_kills: f64,
    pub expected_effort: f64,
    pub next_material_index: Option<usize>,
}

pub fn decide_raw_plan_strategy(
    target_rank: &str,
    has_recipe: bool,
    has_direct: bool,
    direct_yield: f64,
    direct_effort: f64,
    direct_solo_safe: bool,
    direct_is_raid: bool,
    clan_crafting: bool,
    has_offer: bool,
    offer_price: f64,
    offer_effort: f64,
    spendable_upper_bound: f64,
    material_missing_efforts: &[(usize, f64)],
    has_key_missing: bool,
    has_ready_craft_component: bool,
) -> RawStrategyDecision {
    let direct_kills = if has_direct {
        1.0 / clean_num(direct_yield).max(0.000_001)
    } else {
        f64::INFINITY
    };
    let d_eff = if has_direct {
        direct_effort
    } else {
        f64::INFINITY
    };
    let craft_kills = if has_recipe {
        material_missing_efforts
            .iter()
            .fold(0.0_f64, |sum, (_, eff)| sum + *eff)
    } else {
        f64::INFINITY
    };
    let clan_raid = clan_crafting && direct_is_raid;
    let rank_idx = rank_of(Some(target_rank));
    let craft_first = !clan_raid && rank_idx >= 3 && has_recipe && craft_kills.is_finite();
    let buy = has_offer
        && ((rank_idx >= 2 && offer_price <= spendable_upper_bound)
            || (!craft_first && offer_effort <= d_eff.min(craft_kills)));

    let strategy = if buy {
        "market"
    } else if has_direct
        && (!has_recipe
            || !craft_kills.is_finite()
            || (!craft_first && (direct_solo_safe || clan_raid) && d_eff <= craft_kills * 0.8))
    {
        "direct_drop"
    } else if has_recipe {
        "craft"
    } else {
        "blocked"
    };

    let next_material_index = if strategy == "craft" {
        material_missing_efforts
            .iter()
            .copied()
            .max_by(|a, b| f64_cmp_asc(a.1, b.1))
            .map(|(idx, _)| idx)
    } else {
        None
    };

    let ready_to_craft = strategy == "craft" && material_missing_efforts.is_empty();
    let component_ready =
        strategy == "craft" && !ready_to_craft && !has_key_missing && has_ready_craft_component;

    let has_next = (strategy == "direct_drop" && has_direct)
        || (strategy == "craft" && next_material_index.is_some());

    let status = if ready_to_craft {
        "ready_to_craft"
    } else if component_ready {
        "component_ready"
    } else if strategy == "market" || has_next {
        "active"
    } else {
        "blocked"
    };

    let (expected_kills, expected_effort) = if has_next {
        if strategy == "direct_drop" {
            (direct_kills.ceil(), d_eff.ceil())
        } else {
            (craft_kills.ceil(), craft_kills.ceil())
        }
    } else {
        (0.0, 0.0)
    };

    RawStrategyDecision {
        strategy,
        status,
        buy,
        ready_to_craft,
        component_ready,
        expected_kills,
        expected_effort,
        next_material_index,
    }
}

#[derive(Debug, Clone)]
pub struct PreferredRecipeIn {
    pub index: usize,
    pub recipe_id: f64,
    pub product_id: f64,
    pub provider_rank: i32,
    pub success_rate: f64,
    pub needs_excluded_material: bool,
}

#[derive(Debug, Clone)]
pub struct PreferredItemIn {
    pub index: usize,
    pub item: GearItem,
    pub slot: i32,
    pub priority: i32,
    pub market_only: bool,
    pub has_source: bool,
    pub has_market_offer: bool,
    pub missing_paired_slot: i32,
    pub has_equipped_wish_slot: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreferredCandidateOut {
    pub item_index: usize,
    pub slot: i32,
    pub recipe_index: Option<usize>,
}

pub fn filter_preferred_candidates(
    recipes: &[PreferredRecipeIn],
    items: &[PreferredItemIn],
    owned_items: &[GearItem],
    owned_amounts: &[(f64, f64)],
    level: f64,
    role: &str,
    class_id: Option<f64>,
    acquisition_rank: &str,
    required_rank: &str,
    wish_target_id: Option<f64>,
    wish_slot: Option<i32>,
    recipe_id: Option<f64>,
    clan_crafting: bool,
    closes_c: bool,
    missing_dual_sword: bool,
    has_two_handed: bool,
    excluded_target_ids: &[f64],
) -> Vec<PreferredCandidateOut> {
    let mut recipes_by_product: HashMap<i64, &PreferredRecipeIn> = HashMap::new();
    for r in recipes {
        let product = clean_num(r.product_id) as i64;
        if let Some(&prev) = recipes_by_product.get(&product) {
            if let Some(target_rid) = recipe_id {
                if r.recipe_id == target_rid {
                    recipes_by_product.insert(product, r);
                }
                continue;
            }
            if !clan_crafting {
                recipes_by_product.insert(product, r);
                continue;
            }
            if r.provider_rank > prev.provider_rank
                || (r.provider_rank == prev.provider_rank && r.success_rate > prev.success_rate)
            {
                recipes_by_product.insert(product, r);
            }
        } else {
            recipes_by_product.insert(product, r);
        }
    }

    let acq_rank_idx = rank_of(Some(acquisition_rank));
    let req_rank_idx = rank_of(Some(required_rank));
    let excluded: HashSet<i64> = excluded_target_ids
        .iter()
        .map(|&v| clean_num(v) as i64)
        .filter(|&v| v > 0)
        .collect();
    let owned_map: HashMap<i64, f64> = owned_amounts
        .iter()
        .map(|&(id, amt)| (clean_num(id) as i64, amt))
        .collect();
    let paired_wish = wish_slot.is_some_and(|s| matches!(s, 1 | 2 | 4 | 5));

    struct CandidateRef {
        slice_idx: usize,
        out: PreferredCandidateOut,
    }
    let mut all_candidates: Vec<CandidateRef> = Vec::new();
    for (slice_idx, row) in items.iter().enumerate() {
        if !row.has_source {
            continue;
        }
        let item_rank_str = if row.item.rank.is_empty() {
            "none".to_string()
        } else {
            row.item.rank.to_ascii_lowercase()
        };
        let item_rank_idx = rank_of(Some(&item_rank_str));
        if item_rank_idx > acq_rank_idx {
            continue;
        }
        if let Some(wtid) = wish_target_id {
            if !GRADES.contains(&item_rank_str.as_str())
                || !suitable_item(&row.item, role, class_id, &item_rank_str, has_two_handed)
                || row.item.self_id != wtid
            {
                continue;
            }
        } else if !suitable_item(&row.item, role, class_id, required_rank, has_two_handed) {
            continue;
        }
        if closes_c && row.priority <= 0 {
            continue;
        }
        let sid_i = clean_num(row.item.self_id) as i64;
        if excluded.contains(&sid_i) {
            continue;
        }
        let recipe = if row.market_only {
            None
        } else {
            recipes_by_product.get(&sid_i).copied()
        };
        if let Some(rec) = recipe {
            if rec.needs_excluded_material && !row.has_market_offer {
                continue;
            }
        }
        if let Some(target_rid) = recipe_id {
            if recipe.map_or(true, |r| r.recipe_id != target_rid) {
                continue;
            }
        }
        let amt = owned_map.get(&sid_i).copied().unwrap_or(0.0);
        if !(amt < 1.0
            || row.missing_paired_slot > 0
            || (wish_target_id.is_some() && paired_wish && !row.has_equipped_wish_slot))
        {
            continue;
        }
        if !((wish_target_id.is_some() && paired_wish)
            || row.missing_paired_slot > 0
            || (missing_dual_sword && row.item.kind == "Weapon.Dual")
            || is_slot_upgrade(&row.item, owned_items, role, class_id))
        {
            continue;
        }
        all_candidates.push(CandidateRef {
            slice_idx,
            out: PreferredCandidateOut {
                item_index: row.index,
                slot: row.slot,
                recipe_index: recipe.map(|r| r.index),
            },
        });
    }

    let has_current_grade_weapon = owned_items.iter().any(|item| {
        is_weapon_slot(item.slot)
            && owned_item_fits_build(item, role, class_id)
            && rank_of(Some(item.rank.as_str())) >= req_rank_idx
    });
    let weapon_first: Vec<CandidateRef> = if !has_current_grade_weapon || missing_dual_sword {
        all_candidates
            .iter()
            .filter(|c| is_weapon_slot(items[c.slice_idx].item.slot))
            .map(|c| CandidateRef { slice_idx: c.slice_idx, out: c.out.clone() })
            .collect()
    } else {
        all_candidates
            .iter()
            .filter(|c| !is_weapon_slot(items[c.slice_idx].item.slot))
            .map(|c| CandidateRef { slice_idx: c.slice_idx, out: c.out.clone() })
            .collect()
    };
    let progression_candidates = if wish_target_id.is_some() || clan_crafting || weapon_first.is_empty()
    {
        all_candidates
    } else {
        weapon_first
            .iter()
            .map(|c| CandidateRef { slice_idx: c.slice_idx, out: c.out.clone() })
            .collect()
    };

    let cap = progression_price_cap(required_rank, level);
    let affordable: Vec<PreferredCandidateOut> = progression_candidates
        .iter()
        .filter(|c| wish_target_id.is_some() || clean_num(items[c.slice_idx].item.price) <= cap)
        .map(|c| c.out.clone())
        .collect();
    let entry_weapon_fallback =
        (!has_current_grade_weapon || missing_dual_sword) && !weapon_first.is_empty();
    if recipe_id.is_none()
        && cap.is_finite()
        && affordable.is_empty()
        && !entry_weapon_fallback
    {
        return Vec::new();
    }
    if affordable.is_empty() {
        progression_candidates.into_iter().map(|c| c.out).collect()
    } else {
        affordable
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RetargetPlanResult {
    pub blocked: bool,
    pub expected_kills: f64,
    pub expected_effort: f64,
    pub target_progress: Option<TargetProgress>,
}

pub fn retarget_plan_decision(
    strategy: &str,
    expected_kills_limit: Option<f64>,
    prev_target_progress: Option<&TargetProgress>,
    source_npc_id: f64,
    source_expected_yield: f64,
    source_effort_val: f64,
    current_counter: &TargetProgress,
) -> RetargetPlanResult {
    let is_direct = strategy == "direct_drop";
    let expected_kills = if is_direct {
        (1.0 / clean_num(source_expected_yield).max(0.000_001)).ceil()
    } else {
        0.0
    };
    let expected_effort = if is_direct {
        source_effort_val.ceil()
    } else {
        0.0
    };
    let within = if is_direct {
        within_expected_kill_limit(
            strategy,
            Some(expected_effort),
            Some(expected_kills),
            expected_kills_limit,
            None,
        )
    } else {
        true
    };
    if !within {
        return RetargetPlanResult {
            blocked: true,
            expected_kills: 0.0,
            expected_effort: 0.0,
            target_progress: None,
        };
    }
    let target_progress = if is_direct {
        let keep = prev_target_progress.is_some_and(|tp| tp.npc_id == source_npc_id);
        Some(if keep {
            prev_target_progress.cloned().unwrap_or_else(|| current_counter.clone())
        } else {
            TargetProgress {
                npc_id: source_npc_id,
                resolves: current_counter.resolves,
                target_kills: current_counter.target_kills,
            }
        })
    } else {
        None
    };
    RetargetPlanResult {
        blocked: false,
        expected_kills,
        expected_effort,
        target_progress,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AbandonResult {
    pub changed: bool,
    pub grade: String,
    pub recovery_targets: Vec<RecoveryEntry>,
}

pub fn abandon_acquisition_plan(
    plan: Option<&PlanSummary>,
    material_ids: &[f64],
    item_id: f64,
    level: f64,
    wake: [i32; 3],
    reason: &str,
    timestamp: f64,
) -> AbandonResult {
    let grade = grade_for_level(level).to_string();
    let Some(p) = plan else {
        return AbandonResult { changed: false, grade, recovery_targets: Vec::new() };
    };
    if !(p.target_self_id > 0.0) || is_clan_owned_plan(p.clan_id, &p.clan_goal_key) {
        return AbandonResult { changed: false, grade, recovery_targets: Vec::new() };
    }
    let matches_item = p.target_self_id == item_id
        || p.next_item_id == item_id
        || material_ids.contains(&item_id);
    if !matches_item {
        return AbandonResult { changed: false, grade, recovery_targets: Vec::new() };
    }
    let mut recovery_targets: Vec<RecoveryEntry> = p
        .recovery_targets
        .iter()
        .filter(|e| {
            recovery_entry_live(e, timestamp, wake)
                && (e.reason == "combat_unviable" || e.target_id != p.target_self_id)
        })
        .cloned()
        .collect();
    recovery_targets.push(RecoveryEntry {
        target_id: p.target_self_id,
        npc_id: None,
        item_id: Some(item_id),
        reason: reason.to_string(),
        failed_at: timestamp,
        until: None,
        wake: Some(wake),
    });
    AbandonResult { changed: true, grade, recovery_targets }
}

pub fn clan_goal_plan_locked(
    plan: Option<&PlanSummary>,
    acquisition_allowed: bool,
    has_leveling_recovery: bool,
    target_fulfilled: bool,
    component_acquired: bool,
    source_viable: bool,
) -> bool {
    let Some(p) = plan else {
        return false;
    };
    is_clan_owned_plan(p.clan_id, &p.clan_goal_key)
        && acquisition_allowed
        && !has_leveling_recovery
        && !target_fulfilled
        && !component_acquired
        && ((p.status == "blocked" && p.reason.as_deref() == Some("equipment_effort_limit"))
            || (p.status != "blocked" && (!(p.next_npc_id > 0.0) || source_viable)))
}

pub fn clan_plan_kept_against(
    held_plan: Option<&PlanSummary>,
    incoming_goal_key: Option<&str>,
    incoming_weapon_bridge: bool,
    bag_has_weapon: bool,
    bag_target_fulfilled: bool,
    held_locked: bool,
) -> bool {
    let Some(cur) = held_plan else {
        return false;
    };
    if !is_clan_owned_plan(cur.clan_id, &cur.clan_goal_key) {
        return false;
    }
    if incoming_goal_key.unwrap_or("") == cur.clan_goal_key {
        return false;
    }
    if incoming_weapon_bridge && !bag_has_weapon {
        return false;
    }
    if bag_target_fulfilled {
        return false;
    }
    held_locked
}

pub fn decide_no_grade_strategy(
    has_target: bool,
    has_source: bool,
    has_offer: bool,
    market_effort_val: f64,
    direct_effort_val: f64,
) -> &'static str {
    if has_target && has_offer && market_effort_val <= direct_effort_val {
        "market"
    } else if has_source {
        "direct_drop"
    } else {
        "no_grade_drop_only"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_item(id: f64, slot: i32, rank: &str, kind: &str, name: &str, price: f64) -> GearItem {
        GearItem {
            self_id: id,
            slot,
            rank: rank.to_string(),
            kind: kind.to_string(),
            name: name.to_string(),
            p_atk: 0.0,
            m_atk: 0.0,
            p_def: 0.0,
            m_def: 0.0,
            mp: 0.0,
            max_mp: 0.0,
            price,
            is_real: is_named_item(name) && kind != "Other.Quest",
        }
    }

    #[test]
    fn grades_lifecycle_and_price_caps() {
        assert_eq!(grade_for_level(1.0), "none");
        assert_eq!(grade_for_level(f64::NAN), "none");
        assert_eq!(grade_for_level(20.0), "d");
        assert_eq!(grade_for_level(40.0), "c");
        assert_eq!(grade_for_level(52.0), "b");
        assert_eq!(grade_for_level(61.0), "a");
        assert_eq!(grade_for_level(76.0), "s");

        assert_eq!(rank_of(Some("D")), 1);
        assert_eq!(rank_of(Some("bogus")), 0);
        assert_eq!(rank_of(None), 0);

        assert_eq!(phase_for_level(4.0), "starter");
        assert_eq!(phase_for_level(5.0), "no_grade_focus");
        assert_eq!(phase_for_level(20.0), "grade_progression");

        assert_eq!(progression_price_cap("d", 22.0), 180_000.0);
        assert_eq!(progression_price_cap("d", 25.0), 420_000.0);
        assert_eq!(progression_price_cap("d", 35.0), 800_000.0);
        assert_eq!(progression_price_cap("s", 80.0), f64::INFINITY);
    }

    #[test]
    fn equipped_slots_paired_and_explicit() {
        assert_eq!(equipped_slots_for(Some(2.0), 1, 1, true, None), vec![1, 2]);
        assert_eq!(equipped_slots_for(Some(1.0), 4, 4, true, None), vec![4]);
        assert_eq!(
            equipped_slots_for(Some(1.0), 4, 4, true, Some(&[5.0, 4.0])),
            vec![5]
        );
        assert_eq!(
            equipped_slots_for(Some(2.0), 4, 4, true, Some(&[5.0, 4.0])),
            vec![4, 5]
        );
        assert!(equipped_slots_for(Some(0.0), 7, 7, true, None).is_empty());
    }

    #[test]
    fn weapon_compatibility_and_readiness() {
        let mut staff = make_item(192.0, 14, "d", "Weapon.Blunt", "Bone Staff", 100_000.0);
        staff.p_atk = 40.0;
        staff.m_atk = 55.0;
        let mut fist = make_item(262.0, 14, "d", "Weapon.DualFist", "Scallop Jamadhr", 100_000.0);
        fist.p_atk = 70.0;
        fist.m_atk = 30.0;

        // Orc Monk (47) rejects Bone Staff, accepts Scallop Jamadhr.
        assert!(!suitable_item(&staff, "dps", Some(47.0), "d", false));
        assert!(suitable_item(&fist, "dps", Some(47.0), "d", false));

        // Archer (37) with dagger (slot 7, Weapon.Knife) has no usable weapon.
        let mut dagger = make_item(223.0, 7, "none", "Weapon.Knife", "Dirk", 1000.0);
        dagger.p_atk = 15.0;
        let r = compute_combat_readiness(30.0, "archer", Some(37.0), "archer", &[dagger]);
        assert!(!r.has_weapon);
        assert_eq!(hard_party_reason(&r), Some("missing_weapon"));
        assert_eq!(solo_level_bound(&r), f64::NEG_INFINITY);
        assert!(!solo_safe_at_level(&r, 1.0));
        assert_eq!(
            party_need_assessment(false, &r, 20.0),
            ("required", "missing_weapon")
        );
        assert_eq!(
            party_need_assessment(true, &r, 20.0),
            ("required", "raid_roster_required")
        );
    }

    #[test]
    fn equip_upgrades_replaces_wrong_weapon_and_pairs_jewelry() {
        let mut staff = make_item(192.0, 14, "d", "Weapon.Blunt", "Bone Staff", 100_000.0);
        staff.p_atk = 40.0;
        staff.m_atk = 55.0;
        let mut fist = make_item(262.0, 14, "d", "Weapon.DualFist", "Scallop Jamadhr", 100_000.0);
        fist.p_atk = 70.0;
        fist.m_atk = 30.0;
        let mut ring = make_item(116.0, 4, "none", "Armor.Jewel", "Magic Ring", 500.0);
        ring.m_def = 15.0;

        let entries = vec![
            EquipEntryInput {
                item: staff,
                amount: 1.0,
                entry_slot: 14,
                equipped: true,
                explicit_slots: None,
                is_starter: false,
            },
            EquipEntryInput {
                item: fist,
                amount: 1.0,
                entry_slot: 14,
                equipped: false,
                explicit_slots: None,
                is_starter: false,
            },
            EquipEntryInput {
                item: ring,
                amount: 2.0,
                entry_slot: 4,
                equipped: false,
                explicit_slots: None,
                is_starter: false,
            },
        ];
        let out = equip_upgrades_plan(&entries, 24.0, "dps", Some(47.0), false);
        assert!(!out[0].equipped);
        assert!(out[1].equipped);
        assert_eq!(out[1].equipped_slots, vec![14]);
        assert!(out[2].equipped);
        assert_eq!(out[2].equipped_slots, vec![4, 5]);
    }

    #[test]
    fn recovery_dormancy_and_four_target_cap() {
        let state_wake = recovery_wake(10.0, &[], false);
        assert_eq!(state_wake, [10, -1, 0]);
        let mut recovery_targets: Vec<RecoveryEntry> = (0..4)
            .map(|n| RecoveryEntry {
                target_id: f64::from(9900 + n),
                npc_id: Some(f64::from(200 + n)),
                item_id: None,
                reason: "combat_unviable".to_string(),
                failed_at: 1000.0 + f64::from(n),
                until: None,
                wake: Some(state_wake),
            })
            .collect();

        let prev = PlanSummary {
            status: "active".into(),
            strategy: "direct_drop".into(),
            reason: None,
            grade: Some("none".into()),
            planned_for_level: 10.0,
            rate_model_version: f64::from(RATE_MODEL_VERSION),
            rate_profile_signature: "x1:1:1:1".into(),
            expected_kills: 19.0,
            expected_effort: 19.0,
            expected_kills_limit: None,
            started_at: Some(1000.0),
            party_need: None,
            party_need_reason: None,
            requires_party: false,
            target_self_id: 1.0,
            target_slot: 7,
            combine_result_id: None,
            next_spot_id: Some("drop".into()),
            next_npc_id: 450.0,
            next_item_id: 1.0,
            next_source_kind: None,
            next_raid_boss: false,
            next_raid_boss_template_id: 0.0,
            clan_id: 0.0,
            clan_goal_key: String::new(),
            weapon_bridge: false,
            target_progress: Some(TargetProgress {
                npc_id: 450.0,
                resolves: 0.0,
                target_kills: 0.0,
            }),
            recovery_targets: recovery_targets.clone(),
            leveling_recovery: None,
            prog_baseline_level: Some(10.0),
            prog_baseline_exp: Some(0.0),
            stall_kills: None,
            has_acquisition_progress: false,
            acquisition_progress_amounts: HashMap::new(),
        };

        let cur = TargetProgress {
            npc_id: 450.0,
            resolves: 8.0,
            target_kills: 0.0,
        };
        let fail = direct_plan_failure(&prev, false, &cur, 1100.0);
        assert_eq!(fail.as_ref().map(|f| f.reason.as_str()), Some("combat_unviable"));

        let ctx = build_replan_context(ReplanInputs {
            previous_plan: Some(&prev),
            current_grade: "none",
            current_level: 10.0,
            current_rate_signature: "x1:1:1:1",
            wake: state_wake,
            target_supported: true,
            acquisition_allowed: true,
            source_allowed: true,
            source_viable: true,
            leveling_recovery: None,
            direct_failure: fail,
            party_failure: None,
            craft_failure: None,
            gear_mark_keys: &[],
            timestamp: 1100.0,
        });
        assert_eq!(ctx.recovery_targets.len(), 4);
        assert!(!ctx.recovery_targets.iter().any(|e| e.target_id == 9900.0));
        recovery_targets.clear();
        let _ = recovery_targets;
    }

    #[test]
    fn bridge_and_raw_strategy_decisions() {
        let cands = vec![
            BridgeCandidateInput { index: 0, self_id: 10.0, rank: "none".into(), cost: 1500.0, score: 10.0 },
            BridgeCandidateInput { index: 1, self_id: 20.0, rank: "d".into(), cost: 50000.0, score: 40.0 },
        ];
        assert_eq!(choose_bridge_index(&cands, 2000.0, 1, 0.0), Some(0));
        assert_eq!(choose_bridge_index(&cands, 60000.0, 1, 0.0), Some(1));
        assert_eq!(choose_bridge_index(&cands, 500.0, 1, 0.0), Some(0));

        let strat = decide_raw_plan_strategy(
            "c",
            true,
            true,
            0.01,
            50.0,
            true,
            false,
            false,
            true,
            100_000.0,
            10.0,
            200_000.0,
            &[(0, 80.0)],
            false,
            false,
        );
        assert_eq!(strat.strategy, "market");
        assert_eq!(strat.status, "active");
        assert!(strat.buy);
    }

    #[test]
    fn shortlist_and_peer_selection() {
        let items = vec![
            ShortlistCandidateInput { index: 0, self_id: 101.0, slot: 7, price: 300.0 },
            ShortlistCandidateInput { index: 1, self_id: 102.0, slot: 7, price: 100.0 },
            ShortlistCandidateInput { index: 2, self_id: 103.0, slot: 7, price: 200.0 },
            ShortlistCandidateInput { index: 3, self_id: 104.0, slot: 7, price: 400.0 },
        ];
        assert_eq!(shortlist_candidate_indices(&items, false, 0.0), vec![1, 2, 0]);
        assert_eq!(shortlist_candidate_indices(&items, false, 3.0), vec![3]);
        assert_eq!(shortlist_candidate_indices(&items, true, 0.0), vec![0, 1, 2, 3]);

        let picked = pick_preferred_candidate(
            vec![
                EvaluatedCandidateInput { index: 0, self_id: 101.0, slot: 7, price: 300.0, effort: f64::INFINITY, score: 10.0 },
                EvaluatedCandidateInput { index: 1, self_id: 102.0, slot: 7, price: 100.0, effort: 5.0, score: 8.0 },
            ],
            true,
            9400001.0,
        );
        assert_eq!(picked, Some(1));
    }

    #[test]
    fn preferred_filter_and_retarget() {
        let mut sword = make_item(123.0, 7, "d", "Weapon.Sword", "Saber", 100_000.0);
        sword.p_atk = 50.0;
        let mut armor = make_item(352.0, 10, "d", "Armor.Chain", "Brigandine Tunic", 90_000.0);
        armor.p_def = 60.0;
        let cands = filter_preferred_candidates(
            &[],
            &[
                PreferredItemIn {
                    index: 0,
                    item: sword,
                    slot: 7,
                    priority: 3,
                    market_only: false,
                    has_source: true,
                    has_market_offer: false,
                    missing_paired_slot: 0,
                    has_equipped_wish_slot: false,
                },
                PreferredItemIn {
                    index: 1,
                    item: armor,
                    slot: 10,
                    priority: 2,
                    market_only: false,
                    has_source: true,
                    has_market_offer: false,
                    missing_paired_slot: 0,
                    has_equipped_wish_slot: false,
                },
            ],
            &[],
            &[],
            20.0,
            "dps",
            Some(0.0),
            "d",
            "d",
            None,
            None,
            None,
            false,
            false,
            false,
            false,
            &[],
        );
        // Weapon-first selects Saber (index 0) before Brigandine Tunic (index 1).
        assert_eq!(cands.len(), 1);
        assert_eq!(cands[0].item_index, 0);

        let cur = TargetProgress { npc_id: 636.0, resolves: 10.0, target_kills: 2.0 };
        let prev = TargetProgress { npc_id: 636.0, resolves: 8.0, target_kills: 1.0 };
        let ret = retarget_plan_decision("direct_drop", None, Some(&prev), 636.0, 0.05, 20.0, &cur);
        assert!(!ret.blocked);
        assert_eq!(ret.target_progress, Some(prev));
    }

    #[test]
    fn abandon_clan_lock_and_no_grade_strategy() {
        let wake = [20, 1, 0];
        let mut plan = PlanSummary {
            status: "active".into(),
            strategy: "direct_drop".into(),
            reason: None,
            grade: Some("d".into()),
            planned_for_level: 20.0,
            rate_model_version: f64::from(RATE_MODEL_VERSION),
            rate_profile_signature: "x1:1:1:1".into(),
            expected_kills: 10.0,
            expected_effort: 10.0,
            expected_kills_limit: None,
            started_at: Some(100.0),
            party_need: None,
            party_need_reason: None,
            requires_party: false,
            target_self_id: 123.0,
            target_slot: 7,
            combine_result_id: None,
            next_spot_id: Some("spot".into()),
            next_npc_id: 500.0,
            next_item_id: 123.0,
            next_source_kind: None,
            next_raid_boss: false,
            next_raid_boss_template_id: 0.0,
            clan_id: 0.0,
            clan_goal_key: String::new(),
            weapon_bridge: false,
            target_progress: None,
            recovery_targets: Vec::new(),
            leveling_recovery: None,
            prog_baseline_level: None,
            prog_baseline_exp: None,
            stall_kills: None,
            has_acquisition_progress: false,
            acquisition_progress_amounts: HashMap::new(),
        };
        let ab = abandon_acquisition_plan(Some(&plan), &[], 123.0, 20.0, wake, "market_unfilled", 500.0);
        assert!(ab.changed);
        assert_eq!(ab.recovery_targets.len(), 1);
        assert_eq!(ab.recovery_targets[0].reason, "market_unfilled");

        plan.clan_id = 77.0;
        plan.clan_goal_key = "g1".into();
        assert!(clan_goal_plan_locked(Some(&plan), true, false, false, false, true));
        assert!(!clan_goal_plan_locked(Some(&plan), true, true, false, false, true));
        assert!(!clan_plan_kept_against(Some(&plan), Some("g1"), false, true, false, true));
        assert!(clan_plan_kept_against(Some(&plan), Some("g2"), false, true, false, true));
        assert!(!clan_plan_kept_against(Some(&plan), Some("g2"), true, false, false, true));

        assert_eq!(decide_no_grade_strategy(true, true, true, 5.0, 10.0), "market");
        assert_eq!(decide_no_grade_strategy(true, true, true, 15.0, 10.0), "direct_drop");
        assert_eq!(decide_no_grade_strategy(false, false, false, f64::INFINITY, f64::INFINITY), "no_grade_drop_only");
    }
}
