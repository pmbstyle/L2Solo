//! Thin, stateless Node-API adapters for `l2_bot_policy_core::equip_compat`
//! and `l2_bot_policy_core::gear_hints`.

use l2_bot_policy_core::{
    equip_compat,
    gear_hints::{self, RoleHint},
};
use napi_derive::napi;

#[napi(object)]
pub struct JsEquipmentProfile {
    pub base_class_id: Option<f64>,
    pub weapon_kinds: Vec<String>,
    pub preferred_weapon_kinds: Vec<String>,
    pub armor_style: String,
    pub two_handed_weapon_kinds: Vec<String>,
    pub shield: bool,
    pub weapon_hint: String,
}

#[napi(object)]
pub struct JsGradeBand {
    pub rank: String,
    pub min: u32,
    pub max: u32,
}

#[napi(object)]
pub struct JsSpecialAbilities {
    pub c: Vec<String>,
    pub b: Vec<String>,
    pub a: Vec<String>,
    pub s: Vec<String>,
}

#[napi(object)]
pub struct JsRoleSkillSpec {
    pub min_level: u32,
    pub name: String,
    pub intent: String,
}

#[napi(object)]
pub struct JsRoleHint {
    pub armor: String,
    pub weapon: String,
    pub stat_priority: Vec<String>,
    pub special_abilities: JsSpecialAbilities,
    pub skills: Vec<JsRoleSkillSpec>,
    pub consumables: Vec<String>,
    pub party_need: String,
}

#[napi(object)]
pub struct JsGearHintsTable {
    pub archer: JsRoleHint,
    pub dagger: JsRoleHint,
    pub mage: JsRoleHint,
    pub healer: JsRoleHint,
    pub buffer: JsRoleHint,
    pub tank: JsRoleHint,
    pub spoiler: JsRoleHint,
    pub crafter: JsRoleHint,
    pub dps: JsRoleHint,
}

#[napi(object)]
pub struct JsSkillHintEntry {
    pub name: String,
    pub intent: String,
    pub min_level: u32,
}

#[napi(object)]
pub struct JsCharacterHint {
    pub role: String,
    pub class_id: Option<f64>,
    pub level: f64,
    pub grade: String,
    pub tier: String,
    pub class_family: Option<String>,
    pub armor: String,
    pub weapon: String,
    pub stat_priority: Vec<String>,
    pub special_abilities: Vec<String>,
    pub skills: Vec<JsSkillHintEntry>,
    pub example_gear: Vec<String>,
    pub consumables: Vec<String>,
    pub party_need: String,
    pub playstyle: Option<String>,
    pub warnings: Vec<String>,
    pub source: String,
}

fn to_string_vec(slice: &[&str]) -> Vec<String> {
    slice.iter().map(|s| (*s).to_string()).collect()
}

fn role_hint_to_js(hint: &RoleHint) -> JsRoleHint {
    JsRoleHint {
        armor: hint.armor.to_string(),
        weapon: hint.weapon.to_string(),
        stat_priority: to_string_vec(hint.stat_priority),
        special_abilities: JsSpecialAbilities {
            c: to_string_vec(hint.sa_c),
            b: to_string_vec(hint.sa_b),
            a: to_string_vec(hint.sa_a),
            s: to_string_vec(hint.sa_s),
        },
        skills: hint
            .skills
            .iter()
            .map(|s| JsRoleSkillSpec {
                min_level: s.min_level,
                name: s.name.to_string(),
                intent: s.intent.to_string(),
            })
            .collect(),
        consumables: to_string_vec(hint.consumables),
        party_need: hint.party_need.to_string(),
    }
}

#[napi]
pub fn bot_equip_compat_base_class_id(class_id: Option<f64>) -> Option<f64> {
    equip_compat::base_class_id(class_id)
}

#[napi]
pub fn bot_equip_compat_is_caster_role(role: Option<String>, class_id: Option<f64>) -> bool {
    equip_compat::is_caster_role(role.as_deref().unwrap_or(""), class_id)
}

#[napi]
pub fn bot_equip_compat_profile_for(
    role: Option<String>,
    class_id: Option<f64>,
) -> JsEquipmentProfile {
    let p = equip_compat::profile_for(role.as_deref().unwrap_or(""), class_id);
    JsEquipmentProfile {
        base_class_id: p.base_class_id,
        weapon_kinds: to_string_vec(&p.weapon_kinds),
        preferred_weapon_kinds: to_string_vec(&p.preferred_weapon_kinds),
        armor_style: p.armor_style.to_string(),
        two_handed_weapon_kinds: to_string_vec(&p.two_handed_weapon_kinds),
        shield: p.shield,
        weapon_hint: p.weapon_hint.to_string(),
    }
}

#[napi]
pub fn bot_equip_compat_weapon_kinds_for(
    role: Option<String>,
    class_id: Option<f64>,
) -> Vec<String> {
    to_string_vec(&equip_compat::weapon_kinds_for(
        role.as_deref().unwrap_or(""),
        class_id,
    ))
}

#[napi]
pub fn bot_equip_compat_preferred_weapon_kinds_for(
    role: Option<String>,
    class_id: Option<f64>,
) -> Vec<String> {
    to_string_vec(&equip_compat::preferred_weapon_kinds_for(
        role.as_deref().unwrap_or(""),
        class_id,
    ))
}

#[napi]
pub fn bot_equip_compat_is_starter_weapon_kind(
    kind: Option<String>,
    class_id: Option<f64>,
) -> bool {
    equip_compat::is_starter_weapon_kind(kind.as_deref(), class_id)
}

#[napi]
pub fn bot_equip_compat_interim_class_id_for(class_id: Option<f64>) -> u32 {
    equip_compat::interim_class_id_for(class_id)
}

#[napi]
pub fn bot_equip_compat_is_interim_weapon_kind(
    kind: Option<String>,
    class_id: Option<f64>,
) -> bool {
    equip_compat::is_interim_weapon_kind(kind.as_deref(), class_id)
}

#[napi]
pub fn bot_equip_compat_armor_style_for(role: Option<String>, class_id: Option<f64>) -> String {
    equip_compat::armor_style_for(role.as_deref().unwrap_or(""), class_id).to_string()
}

#[napi]
pub fn bot_equip_compat_armor_kind_for(role: Option<String>, class_id: Option<f64>) -> String {
    equip_compat::armor_kind_for(role.as_deref().unwrap_or(""), class_id).to_string()
}

#[napi]
pub fn bot_equip_compat_allows_two_handed_weapon(
    kind: Option<String>,
    role: Option<String>,
    class_id: Option<f64>,
) -> bool {
    equip_compat::allows_two_handed_weapon(kind.as_deref(), role.as_deref().unwrap_or(""), class_id)
}

#[napi]
pub fn bot_equip_compat_uses_shield(role: Option<String>, class_id: Option<f64>) -> bool {
    equip_compat::uses_shield(role.as_deref().unwrap_or(""), class_id)
}

#[napi]
pub fn bot_equip_compat_weapon_hint_for(role: Option<String>, class_id: Option<f64>) -> String {
    equip_compat::weapon_hint_for(role.as_deref().unwrap_or(""), class_id).to_string()
}

#[napi]
pub fn bot_equip_compat_is_weapon_slot(slot: f64) -> bool {
    equip_compat::is_weapon_slot(slot)
}

#[napi]
pub fn bot_equip_compat_equipment_slot_key(slot: f64) -> String {
    equip_compat::equipment_slot_key(slot)
}

#[napi]
pub fn bot_equip_compat_equipment_replacement_conflict(slot: f64, worn_slot: f64) -> bool {
    equip_compat::equipment_replacement_conflict(slot, worn_slot)
}

#[napi]
pub fn bot_gear_hints_table() -> JsGearHintsTable {
    JsGearHintsTable {
        archer: role_hint_to_js(&gear_hints::ARCHER_HINT),
        dagger: role_hint_to_js(&gear_hints::DAGGER_HINT),
        mage: role_hint_to_js(&gear_hints::MAGE_HINT),
        healer: role_hint_to_js(&gear_hints::HEALER_HINT),
        buffer: role_hint_to_js(&gear_hints::BUFFER_HINT),
        tank: role_hint_to_js(&gear_hints::TANK_HINT),
        spoiler: role_hint_to_js(&gear_hints::SPOILER_HINT),
        crafter: role_hint_to_js(&gear_hints::CRAFTER_HINT),
        dps: role_hint_to_js(&gear_hints::DPS_HINT),
    }
}

#[napi]
pub fn bot_gear_hints_grade_for_level(level: f64) -> JsGradeBand {
    let band = gear_hints::grade_for_level(level);
    JsGradeBand {
        rank: band.rank.to_string(),
        min: band.min,
        max: band.max,
    }
}

#[napi]
pub fn bot_gear_hints_for_character(
    class_id: Option<f64>,
    level: f64,
    role: String,
) -> JsCharacterHint {
    let hint = gear_hints::for_character(class_id, level, &role);
    JsCharacterHint {
        role: hint.role,
        class_id: hint.class_id,
        level: hint.level,
        grade: hint.grade.to_string(),
        tier: hint.tier.to_string(),
        class_family: hint.class_family.map(str::to_string),
        armor: hint.armor.to_string(),
        weapon: hint.weapon.to_string(),
        stat_priority: to_string_vec(&hint.stat_priority),
        special_abilities: to_string_vec(&hint.special_abilities),
        skills: hint
            .skills
            .into_iter()
            .map(|s| JsSkillHintEntry {
                name: s.name.to_string(),
                intent: s.intent.to_string(),
                min_level: s.min_level,
            })
            .collect(),
        example_gear: to_string_vec(&hint.example_gear),
        consumables: to_string_vec(&hint.consumables),
        party_need: hint.party_need.to_string(),
        playstyle: hint.playstyle.map(str::to_string),
        warnings: to_string_vec(&hint.warnings),
        source: hint.source.to_string(),
    }
}
