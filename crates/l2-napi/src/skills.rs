//! Thin, typed, worker-safe Node-API bridge exposing `crates/l2-skills-core` to Node.js.
//! Zero global mutable state, `#![forbid(unsafe_code)]`, zero JSON serialization.

use l2_skills_core::skill_rules::{
    hits_area, materialize_sourced_level, normalize_key, provokes_npc, resolve_rule,
    shot_boosts_heal, sourced_max_level, ConditionDef, LethalDef, RequiresDef, SelfEffectDef,
    StatValue,
};
use l2_skills_core::weapon_mask::{compute_weapon_mask, weapon_type};
use napi_derive::napi;

#[napi(object)]
pub struct SkillStatEntryJs {
    pub key: String,
    pub kind: String,
    pub num_val: Option<f64>,
    pub bool_val: Option<bool>,
    pub str_val: Option<String>,
}

fn map_stats(stats: &[(String, StatValue)]) -> Vec<SkillStatEntryJs> {
    stats
        .iter()
        .map(|(k, v)| match v {
            StatValue::Num(n) => SkillStatEntryJs {
                key: k.clone(),
                kind: "num".to_string(),
                num_val: Some(*n),
                bool_val: None,
                str_val: None,
            },
            StatValue::Bool(b) => SkillStatEntryJs {
                key: k.clone(),
                kind: "bool".to_string(),
                num_val: None,
                bool_val: Some(*b),
                str_val: None,
            },
            StatValue::Str(s) => SkillStatEntryJs {
                key: k.clone(),
                kind: "str".to_string(),
                num_val: None,
                bool_val: None,
                str_val: Some((*s).to_string()),
            },
        })
        .collect()
}

fn map_static_stats(stats: &[(&'static str, StatValue)]) -> Vec<SkillStatEntryJs> {
    let owned: Vec<(String, StatValue)> =
        stats.iter().map(|(k, v)| ((*k).to_string(), *v)).collect();
    map_stats(&owned)
}

#[napi(object)]
pub struct SeedCountJs {
    pub key: String,
    pub count: i32,
}

#[napi(object)]
pub struct SkillConditionJs {
    pub actor_hp_percent_at_most: Option<f64>,
    pub actor_standing: Option<bool>,
    pub clan_leader: Option<bool>,
    pub elemental_seeds: Vec<SeedCountJs>,
    pub night: Option<bool>,
    pub siege_attacker: Option<bool>,
}

fn map_condition(c: ConditionDef) -> SkillConditionJs {
    SkillConditionJs {
        actor_hp_percent_at_most: c.actor_hp_percent_at_most,
        actor_standing: c.actor_standing,
        clan_leader: c.clan_leader,
        elemental_seeds: c
            .elemental_seeds
            .iter()
            .map(|(k, v)| SeedCountJs {
                key: (*k).to_string(),
                count: *v,
            })
            .collect(),
        night: c.night,
        siege_attacker: c.siege_attacker,
    }
}

#[napi(object)]
pub struct SkillRequiresJs {
    pub weapons_allowed: Option<i32>,
    pub weapon_kinds: Vec<String>,
    pub item_kind: Option<String>,
    pub armor_kind: Option<String>,
    pub armor_set_kind: Option<String>,
    pub excluded_armor_set_kinds: Vec<String>,
    pub shield: Option<bool>,
    pub charges: Option<i32>,
    pub condition: Option<i32>,
    pub condition_value: Option<i32>,
}

fn map_requires(r: RequiresDef) -> SkillRequiresJs {
    SkillRequiresJs {
        weapons_allowed: r.weapons_allowed,
        weapon_kinds: r.weapon_kinds.iter().map(|s| (*s).to_string()).collect(),
        item_kind: r.item_kind.map(str::to_string),
        armor_kind: r.armor_kind.map(str::to_string),
        armor_set_kind: r.armor_set_kind.map(str::to_string),
        excluded_armor_set_kinds: r
            .excluded_armor_set_kinds
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        shield: r.shield,
        charges: r.charges,
        condition: r.condition,
        condition_value: r.condition_value,
    }
}

#[napi(object)]
pub struct SkillTickJs {
    pub count: i32,
    pub interval_ms: i32,
    pub amount: Option<f64>,
    pub amount_by_level: Vec<f64>,
}

#[napi(object)]
pub struct SkillSelfEffectJs {
    pub effect: Option<String>,
    pub effect_type: Option<String>,
    pub trait_name: Option<String>,
    pub stack_family: Option<String>,
    pub stack_order: Option<f64>,
    pub duration_ms: Option<i32>,
    pub stats: Vec<SkillStatEntryJs>,
}

fn map_self_effect(s: SelfEffectDef) -> SkillSelfEffectJs {
    SkillSelfEffectJs {
        effect: s.effect.map(str::to_string),
        effect_type: s.effect_type.map(str::to_string),
        trait_name: s.trait_name.map(str::to_string),
        stack_family: s.stack_family.map(str::to_string),
        stack_order: s.stack_order,
        duration_ms: s.duration_ms,
        stats: map_static_stats(s.stats),
    }
}

#[napi(object)]
pub struct SkillCleanseJs {
    pub category: Option<String>,
    pub skill_id: Option<i32>,
    pub max_level: Option<i32>,
    pub max_level_by_level: Option<Vec<i32>>,
}

#[napi(object)]
pub struct SkillLethalJs {
    pub kind: String,
    pub half_kill_chance: Option<f64>,
}

#[napi(object)]
pub struct SkillCondStatCondJs {
    pub actor_hp_percent_at_most: Option<f64>,
    pub moving: Option<bool>,
    pub seated: Option<bool>,
    pub walking: Option<bool>,
}

#[napi(object)]
pub struct SkillCondStatReqJs {
    pub armor_kind: Option<String>,
    pub armor_kinds: Vec<String>,
    pub excluded_armor_kinds: Vec<String>,
}

#[napi(object)]
pub struct SkillConditionalStatJs {
    pub condition: SkillCondStatCondJs,
    pub requires: Option<SkillCondStatReqJs>,
    pub stats: Vec<SkillStatEntryJs>,
}

#[napi(object)]
pub struct SkillSituationalStatJs {
    pub position: String,
    pub weapon_kinds: Vec<String>,
    pub stats: Vec<SkillStatEntryJs>,
}

#[napi(object)]
pub struct SkillSemanticJs {
    pub skill_type: String,
    pub target: String,
    pub source_target: Option<String>,
    pub radius: f64,
    pub effect: Option<String>,
    pub effect_type: Option<String>,
    pub has_effect_null: bool,
    pub has_effect_type_null: bool,
    pub effect_target_kind: Option<String>,
    pub self_effect: Option<SkillSelfEffectJs>,
    pub trait_name: String,
    pub is_magic: Option<bool>,
    pub effect_trait: Option<String>,
    pub ss_boost: Option<f64>,
    pub base_land_rate: Option<f64>,
    pub base_crit_rate: Option<f64>,
    pub level_depend: f64,
    pub magic_level: Option<f64>,
    pub blow_chance: Option<f64>,
    pub heal_power: Option<f64>,
    pub mana_power: Option<f64>,
    pub mana_heal_percent: Option<f64>,
    pub cp_damage_percent: Option<f64>,
    pub absorb_part: f64,
    pub absorb_abs: f64,
    pub dot: Option<SkillTickJs>,
    pub mana_dot: Option<SkillTickJs>,
    pub mana_hot: Option<SkillTickJs>,
    pub hot: Option<SkillTickJs>,
    pub cleanse: Vec<SkillCleanseJs>,
    pub lethal: Option<SkillLethalJs>,
    pub has_lethal_false: bool,
    pub condition: Option<SkillConditionJs>,
    pub requires: Option<SkillRequiresJs>,
    pub max_charges: Option<f64>,
    pub charge_on_use: Option<f64>,
    pub aggro_points: f64,
    pub over_hit: bool,
    pub unlock_door_chance: Option<f64>,
    pub cast_range: Option<f64>,
    pub effect_range: Option<f64>,
    pub static_reuse: bool,
    pub static_hit_time: bool,
    pub hit_time: Option<f64>,
    pub cool_time: Option<f64>,
    pub reuse_time: Option<f64>,
    pub duration_ms: Option<f64>,
    pub power: Option<f64>,
    pub mp_consume: Option<f64>,
    pub hp_consume: Option<f64>,
    pub mp_initial_consume: Option<f64>,
    pub toggle_mp_consume: Option<f64>,
    pub toggle_hp_consume: Option<f64>,
    pub toggle_interval_ms: Option<f64>,
    pub toggle_mp_per_level: bool,
    pub stop_at_full_hp: bool,
    pub item_consume_id: Option<f64>,
    pub item_consume_count: Option<f64>,
    pub create_item_id: Option<f64>,
    pub create_item_count: Option<f64>,
    pub seed_duration_ms: Option<f64>,
    pub npc_id: Option<f64>,
    pub teleport_where_type: Option<String>,
    pub blessed_spiritshot: bool,
    pub element: Option<f64>,
    pub multiplier: Option<f64>,
    pub is_potion: bool,
    pub feed: Option<f64>,
    pub cosmetic_value: Option<f64>,
    pub operate_type: Option<String>,
    pub negate_stats: Option<Vec<String>>,
    pub negate_id: Option<Vec<f64>>,
    pub negate_power: Option<f64>,
    pub not_used_in_c4: bool,
    pub dispellable: Option<bool>,
    pub next_action_attack: bool,
    pub is_dance: bool,
    pub next_dance_cost: f64,
    pub turn_back: bool,
    pub remove_target: bool,
    pub spoil_on_hit: bool,
    pub max_level: Option<f64>,
    pub mob_only: bool,
    pub confusion_mob_only: bool,
    pub undead_only: bool,
    pub max_cancelled: Option<f64>,
    pub stack_family: Option<String>,
    pub stack_order: Option<f64>,
    pub bane_stack_families: Option<Vec<String>>,
    pub stats: Vec<SkillStatEntryJs>,
    pub conditional_stats: Vec<SkillConditionalStatJs>,
    pub situational_stats: Vec<SkillSituationalStatJs>,
}

#[napi]
pub fn skills_resolve_rule(
    skill_id: i32,
    level: i32,
    name: String,
    power: f64,
    buff: f64,
    spell: bool,
    distance: f64,
) -> SkillSemanticJs {
    let s = resolve_rule(skill_id, level, &name, power, buff, spell, distance);
    let map_tick = |t: l2_skills_core::skill_rules::ResolvedTick| SkillTickJs {
        count: t.count,
        interval_ms: t.interval_ms,
        amount: t.amount,
        amount_by_level: t.amount_by_level.to_vec(),
    };
    let (lethal, has_lethal_false) = match s.lethal {
        Some(LethalDef::Disabled) => (None, true),
        Some(LethalDef::SourceFormula) => (
            Some(SkillLethalJs {
                kind: "sourceFormula".to_string(),
                half_kill_chance: None,
            }),
            false,
        ),
        Some(LethalDef::HalfKillChance(c)) => (
            Some(SkillLethalJs {
                kind: "halfKillChance".to_string(),
                half_kill_chance: Some(c),
            }),
            false,
        ),
        None => (None, false),
    };
    SkillSemanticJs {
        skill_type: s.skill_type,
        target: s.target,
        source_target: s.source_target,
        radius: s.radius,
        has_effect_null: s.has_effect_null,
        has_effect_type_null: s.has_effect_type_null,
        effect: s.effect,
        effect_type: s.effect_type,
        effect_target_kind: s.effect_target_kind,
        self_effect: s.self_effect.map(map_self_effect),
        trait_name: s.trait_name,
        is_magic: s.is_magic,
        effect_trait: s.effect_trait,
        ss_boost: s.ss_boost,
        base_land_rate: s.base_land_rate,
        base_crit_rate: s.base_crit_rate,
        level_depend: s.level_depend,
        magic_level: s.magic_level,
        blow_chance: s.blow_chance,
        heal_power: s.heal_power,
        mana_power: s.mana_power,
        mana_heal_percent: s.mana_heal_percent,
        cp_damage_percent: s.cp_damage_percent,
        absorb_part: s.absorb_part,
        absorb_abs: s.absorb_abs,
        dot: s.dot.map(map_tick),
        mana_dot: s.mana_dot.map(map_tick),
        mana_hot: s.mana_hot.map(map_tick),
        hot: s.hot.map(map_tick),
        cleanse: s
            .cleanse
            .into_iter()
            .map(|c| SkillCleanseJs {
                category: c.category.map(str::to_string),
                skill_id: c.skill_id,
                max_level: c.max_level,
                max_level_by_level: (!c.max_level_by_level.is_empty())
                    .then(|| c.max_level_by_level.to_vec()),
            })
            .collect(),
        lethal,
        has_lethal_false,
        condition: s.condition.map(map_condition),
        requires: s.requires.map(map_requires),
        max_charges: s.max_charges,
        charge_on_use: s.charge_on_use,
        aggro_points: s.aggro_points,
        over_hit: s.over_hit,
        unlock_door_chance: s.unlock_door_chance,
        cast_range: s.cast_range,
        effect_range: s.effect_range,
        static_reuse: s.static_reuse,
        static_hit_time: s.static_hit_time,
        hit_time: s.hit_time,
        cool_time: s.cool_time,
        reuse_time: s.reuse_time,
        duration_ms: s.duration_ms,
        power: s.power,
        mp_consume: s.mp_consume,
        hp_consume: s.hp_consume,
        mp_initial_consume: s.mp_initial_consume,
        toggle_mp_consume: s.toggle_mp_consume,
        toggle_hp_consume: s.toggle_hp_consume,
        toggle_interval_ms: s.toggle_interval_ms,
        toggle_mp_per_level: s.toggle_mp_per_level,
        stop_at_full_hp: s.stop_at_full_hp,
        item_consume_id: s.item_consume_id,
        item_consume_count: s.item_consume_count,
        create_item_id: s.create_item_id,
        create_item_count: s.create_item_count,
        seed_duration_ms: s.seed_duration_ms,
        npc_id: s.npc_id,
        teleport_where_type: s.teleport_where_type,
        blessed_spiritshot: s.blessed_spiritshot,
        element: s.element,
        multiplier: s.multiplier,
        is_potion: s.is_potion,
        feed: s.feed,
        cosmetic_value: s.cosmetic_value,
        operate_type: s.operate_type,
        negate_stats: s
            .negate_stats
            .map(|arr| arr.iter().map(|x| (*x).to_string()).collect()),
        negate_id: s.negate_id.map(|arr| arr.to_vec()),
        negate_power: s.negate_power,
        not_used_in_c4: s.not_used_in_c4,
        dispellable: s.dispellable,
        next_action_attack: s.next_action_attack,
        is_dance: s.is_dance,
        next_dance_cost: s.next_dance_cost,
        turn_back: s.turn_back,
        remove_target: s.remove_target,
        spoil_on_hit: s.spoil_on_hit,
        max_level: s.max_level,
        mob_only: s.mob_only,
        confusion_mob_only: s.confusion_mob_only,
        undead_only: s.undead_only,
        max_cancelled: s.max_cancelled,
        stack_family: s.stack_family,
        stack_order: s.stack_order,
        bane_stack_families: s
            .bane_stack_families
            .map(|arr| arr.iter().map(|x| (*x).to_string()).collect()),
        stats: map_stats(&s.stats),
        conditional_stats: s
            .conditional_stats
            .into_iter()
            .map(|c| SkillConditionalStatJs {
                condition: SkillCondStatCondJs {
                    actor_hp_percent_at_most: c.condition.actor_hp_percent_at_most,
                    moving: c.condition.moving,
                    seated: c.condition.seated,
                    walking: c.condition.walking,
                },
                requires: c.requires.map(|req| SkillCondStatReqJs {
                    armor_kind: req.armor_kind.map(str::to_string),
                    armor_kinds: req.armor_kinds.iter().map(|x| (*x).to_string()).collect(),
                    excluded_armor_kinds: req
                        .excluded_armor_kinds
                        .iter()
                        .map(|x| (*x).to_string())
                        .collect(),
                }),
                stats: map_stats(&c.stats),
            })
            .collect(),
        situational_stats: s
            .situational_stats
            .into_iter()
            .map(|st| SkillSituationalStatJs {
                position: st.position.to_string(),
                weapon_kinds: st.weapon_kinds.iter().map(|x| (*x).to_string()).collect(),
                stats: map_stats(&st.stats),
            })
            .collect(),
    }
}

#[napi]
pub fn skills_shot_boosts_heal(skill_type: String) -> bool {
    shot_boosts_heal(&skill_type)
}

#[napi]
pub fn skills_hits_area(source_target: Option<String>) -> bool {
    hits_area(source_target.as_deref())
}

#[napi]
pub fn skills_provokes_npc(
    target: String,
    source_target: Option<String>,
    skill_type: String,
) -> bool {
    provokes_npc(&target, source_target.as_deref(), &skill_type)
}

#[napi]
pub fn skills_sourced_max_level(skill_id: i32) -> i32 {
    sourced_max_level(skill_id)
}

#[napi(object)]
pub struct SourcedLevelPatchJs {
    pub power: Option<f64>,
    pub mp: Option<f64>,
    pub hp: Option<f64>,
}

#[napi]
pub fn skills_materialize_sourced_level(skill_id: i32, level: i32) -> SourcedLevelPatchJs {
    let p = materialize_sourced_level(skill_id, level);
    SourcedLevelPatchJs {
        power: p.power,
        mp: p.mp,
        hp: p.hp,
    }
}

#[napi]
pub fn skills_normalize_key(name: String) -> String {
    normalize_key(&name)
}

#[napi]
pub fn skills_weapon_type(kind: String, slot: Option<i32>) -> String {
    weapon_type(&kind, slot)
}

#[napi]
pub fn skills_weapon_mask(kind: String, slot: Option<i32>, has_shield: bool) -> i32 {
    compute_weapon_mask(&kind, slot, has_shield)
}
