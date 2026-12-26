//! Non-effect player stat sources: passive skills, C4 armor sets, equipment item
//! skills, weapon special abilities, and the C4 Expertise grade penalty.
//!
//! Mirrors `CalculateStats.js`, `EffectStats.js`, `SkillRequirements.js`,
//! `C4ArmorSets.js`, `C4EquipmentItemSkills.js`, `C4WeaponSA.js` and
//! `C4GradePenalty.js` for every source that feeds `UserInfo` (0x04) and
//! `StatusUpdate` (0x0e). The catalogs stay in `l2-items-core` /
//! `l2-skills-core` / `data/Items/weapon_sa.json`; this module only evaluates
//! them against the actor's worn gear and current situation.

use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use l2_hot_combat_core::{apply_base_stat_mod, EffectStatModifiers};
use l2_items_core::armor_sets;
use l2_items_core::equipment_skills::{self, EvalContext};
use l2_items_core::equipment_skills_data::StatKv;
use l2_skills_core::skill_rules::{
    resolve_rule, CondStatConditionDef, CondStatRequiresDef, ConditionDef, RequiresDef, StatValue,
};
use l2_stat_core::{
    requirements_bitmask_holds, REQ_FLAG_ARMOR_ALL, REQ_FLAG_ARMOR_ANY, REQ_FLAG_EXCL_ARMOR,
    REQ_FLAG_EXCL_SET, REQ_FLAG_SET, REQ_FLAG_SHIELD, REQ_FLAG_WEAPON,
};

use crate::data_loader::{LoadedWorldData, WeaponSaDef};
use crate::persistence::{CharacterRecord, ItemRecord};

use super::effects::{ActiveEffect, EffectConditionalRequires};
use super::f64_to_i32;

const EXPERTISE_SKILL_ID: u32 = 239;
const GRADE_PENALTY_RATE: f64 = 0.22;
const GAME_MINUTE_MS: i64 = 10_000;
const GAME_CYCLE_MS: i64 = 4 * 60 * 60 * 1000;
const GAME_DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// What a passive/armor-set/item-skill rule may inspect about the actor
/// (`SkillRequirements.js` gear + situation).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct StatSituation {
    pub hp: f64,
    pub max_hp: f64,
    pub moving: bool,
    pub walking: bool,
    pub seated: bool,
    pub night: bool,
}

impl StatSituation {
    /// Situation for a player: posture comes from the session/hot-world state
    /// (seated flag, walk/run gait, and the hot-world FLAG_MOVING state) and the
    /// night flag follows the JS GameTime rule.
    pub(super) fn for_character(
        ch: &CharacterRecord,
        seated: bool,
        walking: bool,
        moving: bool,
    ) -> Self {
        Self {
            hp: ch.hp,
            max_hp: ch.max_hp,
            moving,
            walking,
            seated,
            night: is_game_night_now(),
        }
    }
}

/// Merged non-effect stats plus the armor Max MP bonus that is added before
/// `maxMpMul` (`Backpack.fetchTotalArmorBonusMp`).
#[derive(Clone, Copy, Debug)]
pub(super) struct StatSourceAdditions {
    pub mods: EffectStatModifiers,
    pub armor_bonus_mp: f64,
    /// C4 Weight Penalty (skill 4270) grade 0..4 derived from carried load vs
    /// effective max load; reported through `EtcStatusUpdate`.
    pub weight_penalty: i32,
    /// Gear/passive-only skill reflection values isolated from active timed effects.
    pub gear_reflect_skill_magic: f64,
    pub gear_reflect_skill_physic: f64,
}

/// Gear view derived from worn items (`EffectStats.GearContext`).
struct GearContext {
    weapon_kind: String,
    armor_kinds: Vec<String>,
    set_kind: String,
    shield: bool,
    equipped_self_ids: Vec<i32>,
}

/// Computes combined modifiers for UserInfo/StatusUpdate from active effects
/// (`base_mods`) plus passive skills, armor sets, equipment item skills,
/// weapon special abilities and the Expertise grade penalty.
pub(super) fn compute_stat_additions(
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
    base_mods: &EffectStatModifiers,
    effects: &[ActiveEffect],
    now_ms: u64,
    situation: &StatSituation,
) -> StatSourceAdditions {
    let gear = build_gear_context(world_data, ch);
    let armor_bonus_mp = armor_bonus_mp(world_data, ch);
    let mut mods = *base_mods;
    let effect_reflect_magic = base_mods.reflect_skill_magic.max(0.0);
    let effect_reflect_physic = base_mods.reflect_skill_physic.max(0.0);
    mods.reflect_skill_magic = 0.0;
    mods.reflect_skill_physic = 0.0;

    apply_equipment_item_skills(&mut mods, world_data, ch, situation);
    apply_armor_sets(&mut mods, &gear);
    apply_passive_skills(&mut mods, world_data, ch, &gear, situation);
    let gear_reflect_skill_magic = mods.reflect_skill_magic.max(0.0);
    let gear_reflect_skill_physic = mods.reflect_skill_physic.max(0.0);
    // Keep active-effect skill reflection buffs (e.g. Riposte 340, Mirror 350/351)
    // from being overwritten downward by Infinity weapons (10%).
    mods.reflect_skill_magic = effect_reflect_magic.max(gear_reflect_skill_magic);
    mods.reflect_skill_physic = effect_reflect_physic.max(gear_reflect_skill_physic);
    apply_effect_conditional_stats(&mut mods, effects, now_ms, &gear, situation);
    apply_grade_penalty(&mut mods, world_data, ch);
    let weight_penalty = apply_weight_penalty(&mut mods, world_data, ch);

    StatSourceAdditions {
        mods,
        armor_bonus_mp,
        weight_penalty,
        gear_reflect_skill_magic,
        gear_reflect_skill_physic,
    }
}

/// Resolved source additions plus the effective max HP and situation used to
/// evaluate HP-percent conditions.
#[derive(Clone, Copy, Debug)]
pub(super) struct ResolvedStatSources {
    pub additions: StatSourceAdditions,
    pub situation: StatSituation,
}

/// Effective collective max HP for the actor's current modifiers:
/// `(calcHp(level, class, CON) * maxHpMul) + maxHpAdd` (CalculateStats.js
/// `setCollectiveTotalHp`). HP-percent conditions read this value, not a
/// persisted or previous hot-world cap.
fn effective_con_men(
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
    mods: &EffectStatModifiers,
) -> (i32, i32) {
    let class_u32 = ch.class_id as u32;
    let tmpl = world_data
        .static_world
        .get_class_template(class_u32)
        .or_else(|| world_data.static_world.get_class_template(0));
    let (base_con, base_men) = tmpl
        .map(|t| (f64_to_i32(t.base_con), f64_to_i32(t.base_men)))
        .unwrap_or((43, 25));
    (
        apply_base_stat_mod(base_con, mods.con_add, mods.con_mul),
        apply_base_stat_mod(base_men, mods.men_add, mods.men_mul),
    )
}

fn effective_max_hp(
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
    mods: &EffectStatModifiers,
) -> f64 {
    let class_u32 = ch.class_id as u32;
    let (eff_con, eff_men) = effective_con_men(world_data, ch, mods);
    let (base_hp, _, _) =
        world_data.vitals_for_stats(class_u32, ch.level.max(1) as u32, eff_con, eff_men);
    (base_hp * mods.max_hp_mul + mods.max_hp_add).max(1.0)
}

/// Total carried item load: sum of `amount * wire mass` for all owned items
/// (JS `Backpack.fetchTotalLoad`). Shared by UserInfo load fields, Weight
/// Penalty and the carry-limit checks so every path reads the same value.
pub(super) fn total_item_load(world_data: &LoadedWorldData, ch: &CharacterRecord) -> f64 {
    let mut total = 0.0f64;
    for item in &ch.items {
        if item.amount > 0 {
            if let Some(wire) = world_data.item_wire.get(&item.self_id) {
                if wire.mass.is_finite() && wire.mass > 0.0 {
                    total += (item.amount as f64) * wire.mass;
                }
            }
        }
    }
    total
}

/// C4 v2.1 Weight Penalty (skill 4270) grade 0..4 for `load / max_load` at the
/// 50% / 66.6% / 80% / 100% thresholds.
#[cfg(test)]
pub(super) fn weight_penalty_grade_for(load: f64, max_load: f64) -> i32 {
    i32::from(l2_c4_rules_core::canonical_weight_penalty_grade_f64(load, max_load))
}

/// C4 v2.1 Weight Penalty does not block combat (attacks/skills remain usable).
pub(super) fn weight_penalty_blocks_combat(_grade: i32) -> bool {
    false
}

/// C4 Weight Penalty Lv4 immobilizes the character.
pub(super) fn weight_penalty_blocks_move(grade: i32) -> bool {
    u8::try_from(grade).is_ok_and(l2_c4_rules_core::weight_penalty_blocks_move)
}

/// Weight Penalty combat block for the player on `conn_id` (guard helper).
pub(super) fn weight_penalty_blocks_combat_for(state: &super::WorldState, conn_id: u64) -> bool {
    state
        .sessions
        .get(&conn_id)
        .and_then(|session| session.actor.as_ref())
        .is_some_and(|actor| weight_penalty_blocks_combat(actor.weight_penalty))
}

/// Weight Penalty movement block for the player on `conn_id` (guard helper).
pub(super) fn weight_penalty_blocks_move_for(state: &super::WorldState, conn_id: u64) -> bool {
    state
        .sessions
        .get(&conn_id)
        .and_then(|session| session.actor.as_ref())
        .is_some_and(|actor| weight_penalty_blocks_move(actor.weight_penalty))
}

/// Applies canonical C4 v2.1 Weight Penalty (skill 4270) Lv1-4 stat penalties
/// to `mods` and returns the grade: regen `(0.5, 0.5, 0.5, 0.1)`, run speed
/// `(1.0, 0.5, 0.5, 0.0)`. Combat is never blocked; Lv4 blocks movement.
fn apply_weight_penalty(
    mods: &mut EffectStatModifiers,
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
) -> i32 {
    let (eff_con, _) = effective_con_men(world_data, ch, mods);
    let max_load = (world_data.max_load_for_con(eff_con) * mods.max_load_mul) + mods.max_load_add;
    let load = total_item_load(world_data, ch);
    // Canonical C4 v2.1 (skill 4270) thresholds and multipliers shared with
    // l2-c4-conformance (`C4Spec.Stats.weightGrade`, 333/500 = 66.6%):
    // grades 1-3 use 50% regen, grade 4 uses 10%; grades 2-3 use 50% speed, grade 4 uses 0%.
    let (grade, run_spd_pct, regen_pct, _, _) =
        l2_c4_rules_core::canonical_weight_penalty_effects(load, max_load);
    if grade == 0 {
        return 0;
    }
    let regen = f64::from(regen_pct) / 100.0;
    mods.apply_stat("regHp", regen);
    mods.apply_stat("regMp", regen);
    mods.apply_stat("regCp", regen);
    if run_spd_pct < 100 {
        mods.apply_stat("runSpdMul", f64::from(run_spd_pct) / 100.0);
    }
    i32::from(grade)
}

/// Resolves stat sources without active effects (tests only; runtime callers use
/// `resolve_stat_additions_with_effects`).
#[cfg(test)]
pub(super) fn resolve_stat_additions(
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
    base_mods: &EffectStatModifiers,
    seated: bool,
) -> ResolvedStatSources {
    resolve_stat_additions_with_effects(
        world_data,
        ch,
        base_mods,
        &[],
        0,
        seated,
        false,
        false,
    )
}

/// Resolves stat sources, evaluating HP-percent conditions (passives, equipment
/// and active-effect conditional blocks) against the effective max HP from the
/// active effects + gear/passive max-HP modifiers.
///
/// Mirrors CalculateStats.js ordering: a max-HP buff or gear change moves the
/// HP-percent base for Rsk. Evasion/Final Frenzy and the other thresholded
/// passives. A max-HP stat gated by an HP-percent condition would be
/// circular; no current rule does that, and the loop is bounded regardless.
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_stat_additions_with_effects(
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
    base_mods: &EffectStatModifiers,
    effects: &[ActiveEffect],
    now_ms: u64,
    seated: bool,
    walking: bool,
    moving: bool,
) -> ResolvedStatSources {
    resolve_stat_additions_with_effects_and_night(
        world_data,
        ch,
        base_mods,
        effects,
        now_ms,
        seated,
        walking,
        moving,
        None,
    )
}

/// Resolves stat sources with an optional explicit game-night flag (`None`
/// falls back to `is_game_night_now()` for callers without `WorldState`).
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_stat_additions_with_effects_and_night(
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
    base_mods: &EffectStatModifiers,
    effects: &[ActiveEffect],
    now_ms: u64,
    seated: bool,
    walking: bool,
    moving: bool,
    night: Option<bool>,
) -> ResolvedStatSources {
    let mut situation = StatSituation::for_character(ch, seated, walking, moving);
    if let Some(is_night) = night {
        situation.night = is_night;
    }
    let mut additions =
        compute_stat_additions(world_data, ch, base_mods, effects, now_ms, &situation);
    let mut effective = effective_max_hp(world_data, ch, &additions.mods);
    for _ in 0..3 {
        if (effective - situation.max_hp).abs() < 1e-6 {
            break;
        }
        situation.max_hp = effective;
        additions = compute_stat_additions(world_data, ch, base_mods, effects, now_ms, &situation);
        effective = effective_max_hp(world_data, ch, &additions.mods);
    }
    ResolvedStatSources {
        additions,
        situation,
    }
}

/// HP-percent condition evaluation shared with the combat/regen refresh path.
#[inline]
pub(super) fn hp_condition_holds(hp: f64, max_hp: f64, threshold: f64) -> bool {
    l2_c4_rules_core::hp_percent_condition_holds(hp, max_hp, threshold)
}

fn non_hp_passive_condition_met(condition: Option<&ConditionDef>, situation: &StatSituation) -> bool {
    let Some(condition) = condition else {
        return true;
    };
    if let Some(night) = condition.night {
        if situation.night != night {
            return false;
        }
    }
    true
}

fn non_hp_cond_stat_condition_met(
    condition: &CondStatConditionDef,
    situation: &StatSituation,
) -> bool {
    if let Some(moving) = condition.moving {
        if situation.moving != moving {
            return false;
        }
    }
    if let Some(walking) = condition.walking {
        if situation.walking != walking {
            return false;
        }
    }
    if let Some(seated) = condition.seated {
        if situation.seated != seated {
            return false;
        }
    }
    true
}

fn push_threshold(out: &mut Vec<f64>, threshold: f64) {
    if threshold.is_finite() && !out.contains(&threshold) {
        out.push(threshold);
    }
}

fn entries_for_level(
    levels: &'static [l2_items_core::equipment_skills_data::CondLevelData],
    level: i32,
) -> &'static [l2_items_core::equipment_skills_data::CondEntryData] {
    if levels.is_empty() {
        return &[];
    }
    let wanted = if level > 0 { level } else { 1 };
    let fallback = levels.len() as i32;
    levels
        .iter()
        .find(|entry| entry.level == wanted)
        .or_else(|| levels.iter().find(|entry| entry.level == fallback))
        .map(|entry| entry.entries)
        .unwrap_or(&[])
}

fn collect_skill_hp_thresholds(skill_id: i32, level: i32, out: &mut Vec<f64>) {
    let Some(result) = equipment_skills::stats_for(skill_id, level, EvalContext::default()) else {
        return;
    };
    for entry in entries_for_level(result.conditional_stats_levels, level) {
        // A behind-target block does not depend on HP in the static UserInfo
        // situation (behind_target is unset), so crossing it cannot change stats.
        if entry.behind_target.is_none() {
            if let Some(threshold) = entry.hp_at_most {
                push_threshold(out, threshold);
            }
        }
    }
}

/// HP-percent thresholds of every passive/equipment stat block that currently
/// holds for this actor (tests only; runtime callers use
/// `hp_condition_thresholds_with_effects`).
#[cfg(test)]
pub(super) fn hp_condition_thresholds(
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
    situation: &StatSituation,
) -> Vec<f64> {
    hp_condition_thresholds_with_effects(world_data, ch, situation, &[], 0)
}

/// HP-percent thresholds of every stat block that currently holds for this
/// actor (passives, equipment and active-effect conditional blocks; all
/// non-HP conditions and gear requirements met). A combat/regen HP change that
/// flips any of these booleans must rebuild PlayerActorView, as JS
/// `CalculateStats.refresh` does through `EffectStats.inputKey`.
pub(super) fn hp_condition_thresholds_with_effects(
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
    situation: &StatSituation,
    effects: &[ActiveEffect],
    now_ms: u64,
) -> Vec<f64> {
    let gear = build_gear_context(world_data, ch);
    let mut thresholds: Vec<f64> = Vec::new();

    for &(self_id, level) in &ch.passive_skills {
        let name = world_data
            .skill_def(self_id)
            .map(|def| def.name.as_str())
            .unwrap_or("");
        let semantic = resolve_rule(self_id as i32, level, name, 0.0, 0.0, false, 0.0);
        if !passive_requires_met(semantic.requires.as_ref(), &gear)
            || !non_hp_passive_condition_met(semantic.condition.as_ref(), situation)
        {
            continue;
        }
        if let Some(threshold) = semantic
            .condition
            .as_ref()
            .and_then(|condition| condition.actor_hp_percent_at_most)
        {
            push_threshold(&mut thresholds, threshold);
        }
        for entry in &semantic.conditional_stats {
            if !non_hp_cond_stat_condition_met(&entry.condition, situation)
                || !cond_stat_requires_met(entry.requires.as_ref(), &gear)
            {
                continue;
            }
            if let Some(threshold) = entry.condition.actor_hp_percent_at_most {
                push_threshold(&mut thresholds, threshold);
            }
        }
    }

    for item in &ch.items {
        if !item.equipped {
            continue;
        }
        let self_id = item.self_id as i32;
        if let Some(sa) = world_data.weapon_sa.get(&item.self_id) {
            if let (Some(skill_id), Some(level)) = (sa.passive_skill_id, sa.passive_level) {
                collect_skill_hp_thresholds(skill_id, level, &mut thresholds);
            }
            let enchant = i32::from(item.enchant.max(0));
            for conditional in &sa.conditional_stats {
                if enchant >= conditional.min_enchant_level {
                    if let Some(threshold) = conditional.hp_at_most {
                        push_threshold(&mut thresholds, threshold);
                    }
                }
            }
        } else if let Some(item_skill) = equipment_skills::resolve_item(self_id) {
            collect_skill_hp_thresholds(item_skill.skill_id, item_skill.level, &mut thresholds);
        }
    }

    // Active-effect conditional stat blocks (e.g. 292 Totem Spirit: Bison at
    // <= 60% HP): crossing their threshold must rebuild the actor view too.
    for eff in effects {
        if eff.expires_at_ms.is_some_and(|exp| exp <= now_ms) {
            continue;
        }
        for entry in &eff.conditional_stats {
            if !non_hp_cond_stat_condition_met(&entry.condition, situation)
                || !effect_cond_stat_requires_met(entry.requires.as_ref(), &gear)
            {
                continue;
            }
            if let Some(threshold) = entry.condition.actor_hp_percent_at_most {
                push_threshold(&mut thresholds, threshold);
            }
        }
    }

    thresholds.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    thresholds
}

fn item_kind(world_data: &LoadedWorldData, self_id: u32) -> &str {
    world_data
        .static_world
        .get_item_meta(self_id)
        .map(|meta| meta.kind.as_str())
        .unwrap_or("")
}

fn build_gear_context(world_data: &LoadedWorldData, ch: &CharacterRecord) -> GearContext {
    let mut weapon_kind = String::new();
    let mut armor_kinds: Vec<String> = Vec::new();
    let mut kind_at_slot: Vec<(i32, &str)> = Vec::new();
    let mut equipped_self_ids: Vec<i32> = Vec::new();
    let mut seen_self_ids: HashSet<i32> = HashSet::new();
    let mut shield_item_p_def: Option<f64> = None;

    for item in &ch.items {
        if !item.equipped {
            continue;
        }
        let kind = item_kind(world_data, item.self_id);
        if item.self_id > 0 && seen_self_ids.insert(item.self_id as i32) {
            equipped_self_ids.push(item.self_id as i32);
        }
        if kind.contains("Weapon") {
            if weapon_kind.is_empty() {
                // C4 types a two-handed blunt in slot 14 as BIGBLUNT
                // (WeaponMask.weaponType); every other kind is already the C4 type.
                weapon_kind = if kind == "Weapon.Blunt" && item.slot == 14 {
                    "Weapon.BigBlunt".to_string()
                } else {
                    kind.to_string()
                };
            }
        } else if kind.contains("Armor") {
            armor_kinds.push(kind.to_string());
            if !kind_at_slot.iter().any(|&(slot, _)| slot == item.slot) {
                kind_at_slot.push((item.slot, kind));
            }
            if item.slot == 8 && shield_item_p_def.is_none() {
                let template_p_def = world_data
                    .static_world
                    .get_item(item.self_id)
                    .map(|template| template.p_def)
                    .unwrap_or(0.0);
                let bonus = f64::from(l2_c4_rules_core::armor_enchant_def_bonus(i32::from(
                    item.enchant.max(0),
                )));
                shield_item_p_def = Some(template_p_def + bonus);
            }
        }
    }

    let kind_at = |slot: i32| -> Option<&str> {
        kind_at_slot
            .iter()
            .find(|&&(item_slot, _)| item_slot == slot)
            .map(|&(_, kind)| kind)
    };
    let set_kind = worn_set_kind(kind_at(15), kind_at(10), kind_at(11));
    GearContext {
        weapon_kind,
        armor_kinds,
        set_kind,
        shield: shield_item_p_def.is_some_and(|p_def| p_def > 0.0),
        equipped_self_ids,
    }
}

/// C4 "using kind" worn mask: a full-body armour alone, or chest and legs of
/// the same kind (`SkillRequirements.wornSetKind`).
fn worn_set_kind(full_body: Option<&str>, chest: Option<&str>, legs: Option<&str>) -> String {
    if let Some(kind) = full_body {
        if !kind.is_empty() {
            return kind.to_string();
        }
    }
    match (chest, legs) {
        (Some(chest), Some(legs)) if !chest.is_empty() && chest == legs => chest.to_string(),
        _ => String::new(),
    }
}

/// Sum of equipped armor `maxMp` (`Backpack.fetchTotalArmorBonusMp`).
fn armor_bonus_mp(world_data: &LoadedWorldData, ch: &CharacterRecord) -> f64 {
    let mut total = 0.0;
    for item in &ch.items {
        if !item.equipped || !item_kind(world_data, item.self_id).contains("Armor") {
            continue;
        }
        if let Some(template) = world_data.static_world.get_item(item.self_id) {
            if template.max_mp.is_finite() {
                total += template.max_mp;
            }
        }
    }
    total
}

/// `C4EquipmentItemSkills.sync` + `C4WeaponSA.effect`: each equipped item's
/// passive skill or weapon SA contributes its stats.
fn apply_equipment_item_skills(
    mods: &mut EffectStatModifiers,
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
    situation: &StatSituation,
) {
    let eval_ctx = EvalContext {
        hp: Some(situation.hp),
        max_hp: Some(situation.max_hp),
        behind_target: None,
    };
    let mut seen_epic = HashSet::new();
    for item in &ch.items {
        if !item.equipped {
            continue;
        }
        let self_id = item.self_id as i32;
        if let Some(sa) = world_data.weapon_sa.get(&item.self_id) {
            apply_weapon_sa(mods, sa, item, situation);
            continue;
        }
        let Some(item_skill) = equipment_skills::resolve_item(self_id) else {
            continue;
        };
        // C4 grants an epic's skill once, even with two identical rings/earrings
        // (C4EquipmentItemSkills.effectForItem shares one key for 6660-6662).
        if (6660..=6662).contains(&self_id)
            && !seen_epic.insert((item_skill.skill_id, item_skill.level))
        {
            continue;
        }
        let Some(result) =
            equipment_skills::stats_for(item_skill.skill_id, item_skill.level, eval_ctx)
        else {
            continue;
        };
        for (key, value) in result.stats {
            mods.apply_stat(key, value);
        }
    }
}

/// Evaluates one equipped weapon's SA passive (`C4WeaponSA.effect`): base
/// passive skill stats, inline modifiers that override duplicates, and the
/// HP / enchant-gated condition blocks.
fn apply_weapon_sa(
    mods: &mut EffectStatModifiers,
    sa: &WeaponSaDef,
    item: &ItemRecord,
    situation: &StatSituation,
) {
    let mut base: BTreeMap<&str, f64> = BTreeMap::new();
    let mut passive_hp_stats: Vec<(&'static str, f64)> = Vec::new();
    let eval_ctx = EvalContext {
        hp: Some(situation.hp),
        max_hp: Some(situation.max_hp),
        behind_target: None,
    };
    if let (Some(skill_id), Some(level)) = (sa.passive_skill_id, sa.passive_level) {
        // Base stats are resolved without the actor (HP/behind conditions stay
        // conditional); the HP-gated blocks are evaluated separately below.
        if let Some(result) = equipment_skills::stats_for(skill_id, level, EvalContext::default())
        {
            for (key, value) in result.stats {
                base.insert(key, value);
            }
        }
        for (key, value) in equipment_skills::conditional_stats_for(skill_id, level, eval_ctx) {
            passive_hp_stats.push((key, value));
        }
    }
    for (key, value) in &sa.stats {
        base.insert(key.as_str(), *value);
    }
    for (key, value) in &base {
        mods.apply_stat(key, *value);
    }
    for (key, value) in passive_hp_stats {
        mods.apply_stat(key, value);
    }
    let enchant = i32::from(item.enchant.max(0));
    for conditional in &sa.conditional_stats {
        if enchant < conditional.min_enchant_level {
            continue;
        }
        if let Some(at_most) = conditional.hp_at_most {
            if !hp_percent_at_most(situation, at_most) {
                continue;
            }
        }
        for (key, value) in &conditional.stats {
            mods.apply_stat(key, *value);
        }
    }
}

/// `C4ArmorSets.effectsForEquippedIds`: active set bonus plus the shield bonus
/// when the set's shield piece is worn.
fn apply_armor_sets(mods: &mut EffectStatModifiers, gear: &GearContext) {
    let active = armor_sets::active_set_indices(&gear.equipped_self_ids);
    for index in active {
        let Some(set) = armor_sets::ARMOR_SETS.get(index as usize) else {
            continue;
        };
        if let Some(skill) = armor_sets::resolve_skill(set.skill_id) {
            apply_armor_skill(mods, skill, gear);
        }
        if set.shield != 0
            && set.shield_skill_id != 0
            && gear.equipped_self_ids.contains(&set.shield)
        {
            if let Some(skill) = armor_sets::resolve_skill(set.shield_skill_id) {
                apply_armor_skill(mods, skill, gear);
            }
        }
    }
}

fn apply_armor_skill(
    mods: &mut EffectStatModifiers,
    skill: &armor_sets::ArmorSetSkillDef,
    gear: &GearContext,
) {
    apply_stat_kv(mods, skill.stats);
    for conditional in skill.conditional_stats {
        if conditional.weapon_kinds.is_empty()
            || conditional
                .weapon_kinds
                .contains(&gear.weapon_kind.as_str())
        {
            apply_stat_kv(mods, conditional.stats);
        }
    }
}

/// `EffectStats.statValues` passive half: every learned passive skill applies
/// its block when its condition/requirements hold, plus each conditional block
/// whose own condition/requirements hold.
fn apply_passive_skills(
    mods: &mut EffectStatModifiers,
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
    gear: &GearContext,
    situation: &StatSituation,
) {
    for &(self_id, level) in &ch.passive_skills {
        let name = world_data
            .skill_def(self_id)
            .map(|def| def.name.as_str())
            .unwrap_or("");
        let semantic = resolve_rule(self_id as i32, level, name, 0.0, 0.0, false, 0.0);
        if !passive_condition_met(semantic.condition.as_ref(), situation)
            || !passive_requires_met(semantic.requires.as_ref(), gear)
        {
            continue;
        }
        apply_semantic_stats(mods, &semantic.stats);
        for entry in &semantic.conditional_stats {
            if cond_stat_condition_met(&entry.condition, situation)
                && cond_stat_requires_met(entry.requires.as_ref(), gear)
            {
                apply_semantic_stats(mods, &entry.stats);
            }
        }
    }
}

/// `EffectStats` active-effect conditional blocks: each block applies when its
/// HP/posture condition and gear requirement hold (e.g. 292 Totem Spirit:
/// Bison at <= 60% HP -> pAtkMul 1.125, pCritRateAdd 200).
fn apply_effect_conditional_stats(
    mods: &mut EffectStatModifiers,
    effects: &[ActiveEffect],
    now_ms: u64,
    gear: &GearContext,
    situation: &StatSituation,
) {
    for eff in effects {
        if eff.expires_at_ms.is_some_and(|exp| exp <= now_ms) {
            continue;
        }
        for entry in &eff.conditional_stats {
            if cond_stat_condition_met(&entry.condition, situation)
                && effect_cond_stat_requires_met(entry.requires.as_ref(), gear)
            {
                for (key, value) in &entry.stats {
                    if value.is_finite() {
                        mods.apply_stat(key, *value);
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct KindBitEncoder<'a> {
    kinds: [&'a str; 32],
    len: usize,
}

impl<'a> KindBitEncoder<'a> {
    fn try_bit(&mut self, kind: &'a str) -> Option<u32> {
        if let Some(idx) = self.kinds[..self.len].iter().position(|&k| k == kind) {
            return Some(1u32 << idx);
        }
        if self.len >= self.kinds.len() {
            return None;
        }
        let idx = self.len;
        self.kinds[idx] = kind;
        self.len += 1;
        Some(1u32 << idx)
    }

    fn try_mask(&mut self, kinds: impl IntoIterator<Item = &'a str>) -> Option<u32> {
        let mut mask = 0u32;
        for kind in kinds {
            mask |= self.try_bit(kind)?;
        }
        Some(mask)
    }
}

#[derive(Default)]
struct GearRequirements<'a> {
    weapon_kinds: &'a [&'a str],
    armor_kind: Option<&'a str>,
    armor_kinds: &'a [&'a str],
    excluded_armor_kinds: &'a [&'a str],
    armor_set_kind: Option<&'a str>,
    excluded_armor_set_kinds: &'a [&'a str],
    shield: bool,
}

/// Evaluates gear requirements via the verified bitmask evaluator
/// (`l2_stat_core::requirements_bitmask_holds`).
fn eval_gear_requirements<'a>(
    req: GearRequirements<'a>,
    gear: &'a GearContext,
    extra_armor_kinds: impl IntoIterator<Item = &'a str>,
    extra_excluded_armor_kinds: impl IntoIterator<Item = &'a str>,
) -> bool {
    let mut enc = KindBitEncoder::default();
    let mut req_flags = 0u32;
    let mut req_weapon = 0u32;
    let mut req_armor_all = 0u32;
    let mut req_armor_any = 0u32;
    let mut excl_armor = 0u32;
    let mut req_set = 0u32;
    let mut excl_set = 0u32;

    if !req.weapon_kinds.is_empty() {
        let Some(mask) = enc.try_mask(req.weapon_kinds.iter().copied()) else {
            return false;
        };
        req_flags |= REQ_FLAG_WEAPON;
        req_weapon = mask;
    }
    if let Some(kind) = req.armor_kind {
        let Some(bit) = enc.try_bit(kind) else {
            return false;
        };
        req_flags |= REQ_FLAG_ARMOR_ALL;
        req_armor_all |= bit;
    }
    let any_iter = req.armor_kinds.iter().copied().chain(extra_armor_kinds);
    let mut has_any = false;
    for kind in any_iter {
        let Some(bit) = enc.try_bit(kind) else {
            return false;
        };
        req_armor_any |= bit;
        has_any = true;
    }
    if has_any {
        req_flags |= REQ_FLAG_ARMOR_ANY;
    }
    let excl_iter = req
        .excluded_armor_kinds
        .iter()
        .copied()
        .chain(extra_excluded_armor_kinds);
    let mut has_excl = false;
    for kind in excl_iter {
        let Some(bit) = enc.try_bit(kind) else {
            return false;
        };
        excl_armor |= bit;
        has_excl = true;
    }
    if has_excl {
        req_flags |= REQ_FLAG_EXCL_ARMOR;
    }
    if let Some(kind) = req.armor_set_kind {
        let Some(bit) = enc.try_bit(kind) else {
            return false;
        };
        req_flags |= REQ_FLAG_SET;
        req_set = bit;
    }
    if !req.excluded_armor_set_kinds.is_empty() {
        let Some(mask) = enc.try_mask(req.excluded_armor_set_kinds.iter().copied()) else {
            return false;
        };
        req_flags |= REQ_FLAG_EXCL_SET;
        excl_set = mask;
    }
    if req.shield {
        req_flags |= REQ_FLAG_SHIELD;
    }
    if req_flags == 0 {
        return true;
    }

    let gear_weapon = if (req_flags & REQ_FLAG_WEAPON) != 0 && !gear.weapon_kind.is_empty() {
        enc.try_bit(gear.weapon_kind.as_str()).unwrap_or(0)
    } else {
        0
    };
    let gear_armor = if (req_flags & (REQ_FLAG_ARMOR_ALL | REQ_FLAG_ARMOR_ANY | REQ_FLAG_EXCL_ARMOR))
        != 0
    {
        let mut mask = 0u32;
        for worn in &gear.armor_kinds {
            if !worn.is_empty() {
                let Some(bit) = enc.try_bit(worn.as_str()) else {
                    return false;
                };
                mask |= bit;
            }
        }
        mask
    } else {
        0
    };
    let gear_set =
        if (req_flags & (REQ_FLAG_SET | REQ_FLAG_EXCL_SET)) != 0 && !gear.set_kind.is_empty() {
            let Some(bit) = enc.try_bit(gear.set_kind.as_str()) else {
                return false;
            };
            bit
        } else {
            0
        };

    requirements_bitmask_holds(
        req_flags,
        req_weapon,
        req_armor_all,
        req_armor_any,
        excl_armor,
        req_set,
        excl_set,
        gear_weapon,
        gear_armor,
        gear_set,
        gear.shield,
    )
}

/// Gear requirements for an active-effect conditional block (`SkillRequirements`).
fn effect_cond_stat_requires_met(
    requires: Option<&EffectConditionalRequires>,
    gear: &GearContext,
) -> bool {
    let Some(requires) = requires else {
        return true;
    };
    eval_gear_requirements(
        GearRequirements {
            armor_kind: requires.armor_kind.as_deref(),
            ..Default::default()
        },
        gear,
        requires.armor_kinds.iter().map(String::as_str),
        requires.excluded_armor_kinds.iter().map(String::as_str),
    )
}

/// Per-second player HP/MP/CP regeneration (before the hot-world posture state
/// multiplier) derived from the C4 revitalize table, effective CON/MEN, and the
/// `regHp`/`regMp`/`regCp` effect/grade/weight modifiers.
pub(super) fn player_regen_per_second(
    world_data: &LoadedWorldData,
    level: i32,
    eff_con: i32,
    eff_men: i32,
    mods: &EffectStatModifiers,
) -> (f64, f64, f64) {
    let level_f = f64::from(level.max(1));
    let rev = world_data.static_world.revitalize();
    let (hp_tick, mp_tick, cp_tick) = l2_stat_core::player_regen_tick_amounts(
        rev.hp_at(level_f),
        rev.mp_at(level_f),
        level_f,
        f64::from(eff_con),
        f64::from(eff_men),
        mods.reg_hp_mul,
        mods.reg_hp_add,
        mods.reg_mp_mul,
        mods.reg_mp_add,
        mods.reg_cp_mul,
    );
    let tick = l2_stat_core::REGEN_TICK_SECONDS;
    (hp_tick / tick, mp_tick / tick, cp_tick / tick)
}

/// True when any passive or active-effect conditional stat block depends on the
/// moving/walking situation (171, 1297, 225, ...), so a hot-world movement
/// transition must rebuild the actor stats and regen fields.
pub(super) fn has_movement_conditioned_stats(
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
    effects: &[ActiveEffect],
    now_ms: u64,
) -> bool {
    let gear = build_gear_context(world_data, ch);
    for eff in effects {
        if eff.expires_at_ms.is_some_and(|exp| exp <= now_ms) {
            continue;
        }
        for entry in &eff.conditional_stats {
            if (entry.condition.moving.is_some() || entry.condition.walking.is_some())
                && effect_cond_stat_requires_met(entry.requires.as_ref(), &gear)
            {
                return true;
            }
        }
    }
    for &(self_id, level) in &ch.passive_skills {
        let name = world_data
            .skill_def(self_id)
            .map(|def| def.name.as_str())
            .unwrap_or("");
        let semantic = resolve_rule(self_id as i32, level, name, 0.0, 0.0, false, 0.0);
        if !passive_requires_met(semantic.requires.as_ref(), &gear) {
            continue;
        }
        for entry in &semantic.conditional_stats {
            if (entry.condition.moving.is_some() || entry.condition.walking.is_some())
                && cond_stat_requires_met(entry.requires.as_ref(), &gear)
            {
                return true;
            }
        }
    }
    false
}

fn apply_semantic_stats(mods: &mut EffectStatModifiers, stats: &[(String, StatValue)]) {
    for (key, value) in stats {
        if let StatValue::Num(number) = value {
            if number.is_finite() {
                mods.apply_stat(key, *number);
            }
        }
    }
}

fn apply_stat_kv(mods: &mut EffectStatModifiers, stats: &[StatKv]) {
    for kv in stats {
        if kv.val.is_finite() {
            mods.apply_stat(kv.key, kv.val);
        }
    }
}

/// `SkillRequirements.requirementsMet` for a passive skill's own block.
fn passive_requires_met(requires: Option<&RequiresDef>, gear: &GearContext) -> bool {
    let Some(requires) = requires else {
        return true;
    };
    eval_gear_requirements(
        GearRequirements {
            weapon_kinds: requires.weapon_kinds,
            armor_kind: requires.armor_kind,
            armor_set_kind: requires.armor_set_kind,
            excluded_armor_set_kinds: requires.excluded_armor_set_kinds,
            shield: requires.shield == Some(true),
            ..Default::default()
        },
        gear,
        std::iter::empty(),
        std::iter::empty(),
    )
}

/// `SkillRequirements.requirementsMet` for a conditional stat block.
fn cond_stat_requires_met(requires: Option<&CondStatRequiresDef>, gear: &GearContext) -> bool {
    let Some(requires) = requires else {
        return true;
    };
    eval_gear_requirements(
        GearRequirements {
            armor_kind: requires.armor_kind,
            armor_kinds: requires.armor_kinds,
            excluded_armor_kinds: requires.excluded_armor_kinds,
            ..Default::default()
        },
        gear,
        std::iter::empty(),
        std::iter::empty(),
    )
}

/// `SkillRequirements.conditionMet` for a passive skill's own condition. The
/// rule table's active-skill-only flags (standing, siege, clan, seeds) are not
/// checked by the JS passive path either.
fn passive_condition_met(condition: Option<&ConditionDef>, situation: &StatSituation) -> bool {
    let Some(condition) = condition else {
        return true;
    };
    if let Some(at_most) = condition.actor_hp_percent_at_most {
        if !hp_percent_at_most(situation, at_most) {
            return false;
        }
    }
    if let Some(night) = condition.night {
        if situation.night != night {
            return false;
        }
    }
    true
}

/// `SkillRequirements.conditionMet` for a conditional stat block.
fn cond_stat_condition_met(
    condition: &CondStatConditionDef,
    situation: &StatSituation,
) -> bool {
    if let Some(at_most) = condition.actor_hp_percent_at_most {
        if !hp_percent_at_most(situation, at_most) {
            return false;
        }
    }
    if let Some(moving) = condition.moving {
        if situation.moving != moving {
            return false;
        }
    }
    if let Some(walking) = condition.walking {
        if situation.walking != walking {
            return false;
        }
    }
    if let Some(seated) = condition.seated {
        if situation.seated != seated {
            return false;
        }
    }
    true
}

fn hp_percent_at_most(situation: &StatSituation, threshold: f64) -> bool {
    hp_condition_holds(situation.hp, situation.max_hp, threshold)
}

/// C4 Expertise penalty grade: highest equipped item rank minus the learned
/// Expertise level, floored at 0 (`C4GradePenalty.penalty`). The wire
/// `EtcStatusUpdate` flag is `min(grade, 1)`.
pub(super) fn expertise_penalty_grade(world_data: &LoadedWorldData, ch: &CharacterRecord) -> i32 {
    let expertise = ch
        .passive_skills
        .iter()
        .find(|&&(skill_id, _)| skill_id == EXPERTISE_SKILL_ID)
        .map_or(0, |&(_, level)| level.max(0));
    let equipped_rank = ch
        .items
        .iter()
        .filter(|item| item.equipped)
        .map(|item| {
            world_data
                .static_world
                .get_item_meta(item.self_id)
                .map_or(0, |meta| rank_index(&meta.rank))
        })
        .max()
        .unwrap_or(0);
    (equipped_rank - expertise).max(0)
}

/// `C4GradePenalty.sync`: wearing an item above the learned Expertise level
/// applies skill 4267's 0.22 multipliers.
fn apply_grade_penalty(
    mods: &mut EffectStatModifiers,
    world_data: &LoadedWorldData,
    ch: &CharacterRecord,
) {
    if expertise_penalty_grade(world_data, ch) > 0 {
        for key in [
            "pAtkSpdMul",
            "castSpdMul",
            "pEvasionMul",
            "runSpdMul",
            "expMul",
            "regHp",
            "regMp",
            "regCp",
        ] {
            mods.apply_stat(key, GRADE_PENALTY_RATE);
        }
    }
}

fn rank_index(rank: &str) -> i32 {
    match rank.trim().to_ascii_lowercase().as_str() {
        "d" => 1,
        "c" => 2,
        "b" => 3,
        "a" => 4,
        "s" => 5,
        _ => 0,
    }
}

// ---------------------------------------------------------------------------
// JS GameTime day/night parity (EffectStats.SituationContext.night).
// ---------------------------------------------------------------------------

/// Returns the authoritative game-clock night flag from `WorldState` (so
/// `worldTimeScale` stays consistent across `SunRise`/`SunSet`, `Shadow Sense`,
/// night spawns, and combat hit-chance), falling back to wall-clock
/// `is_game_night_now()` when `None`.
pub(super) fn is_game_night_for(last_is_night: Option<bool>) -> bool {
    #[cfg(test)]
    if let Some(value) = NIGHT_OVERRIDE.with(|cell| cell.get()) {
        return value;
    }
    last_is_night.unwrap_or_else(is_game_night_now)
}

/// JS `GameTime.isNight()` at the current wall clock. Shared by the stat
/// condition sources and the hot combat hit-chance context.
pub(super) fn is_game_night_now() -> bool {
    #[cfg(test)]
    if let Some(value) = NIGHT_OVERRIDE.with(|cell| cell.get()) {
        return value;
    }
    let unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0);
    is_game_night_at(unix_ms)
}

// Test-only thread-local night override so hot combat tests can pin day/night
// without depending on the wall clock. Runtime builds compile this out.
#[cfg(test)]
thread_local! {
    static NIGHT_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) struct TestNightOverride(Option<bool>);

#[cfg(test)]
impl Drop for TestNightOverride {
    fn drop(&mut self) {
        NIGHT_OVERRIDE.with(|cell| cell.set(self.0));
    }
}

/// Forces `is_game_night_now()` to return `value` until the returned guard is
/// dropped (restoring the previous thread-local override).
#[cfg(test)]
pub(super) fn force_game_night_for_test(value: bool) -> TestNightOverride {
    let previous = NIGHT_OVERRIDE.with(|cell| cell.replace(Some(value)));
    TestNightOverride(previous)
}

fn is_game_night_at(unix_ms: u64) -> bool {
    let offset_secs = local_utc_offset_seconds((unix_ms / 1000) as i64);
    game_is_night(unix_ms as i64, offset_secs)
}

/// `GameTime.elapsedInGameDay` = time since local midnight modulo the 4-hour
/// real day; night is the first 60 game minutes (00:00-01:00 local of each
/// 4-hour cycle).
fn game_is_night(unix_ms: i64, offset_secs: i32) -> bool {
    let local_ms = unix_ms.saturating_add(i64::from(offset_secs) * 1000);
    let since_midnight = local_ms.rem_euclid(GAME_DAY_MS);
    let in_cycle = since_midnight.rem_euclid(GAME_CYCLE_MS);
    let game_minute = (in_cycle / GAME_MINUTE_MS) % 1440;
    l2_world_data::spawn::is_night_game_minute(game_minute)
}

#[derive(Clone, Debug, Default)]
struct LocalTimezone {
    transitions: Vec<i64>,
    offsets: Vec<i32>,
    default_offset: i32,
}

static LOCAL_TIMEZONE: OnceLock<LocalTimezone> = OnceLock::new();

fn local_utc_offset_seconds(epoch_secs: i64) -> i32 {
    let tz = LOCAL_TIMEZONE.get_or_init(load_local_timezone);
    let index = tz.transitions.partition_point(|&at| at <= epoch_secs);
    if index == 0 {
        tz.default_offset
    } else {
        tz.offsets
            .get(index - 1)
            .copied()
            .unwrap_or(tz.default_offset)
    }
}

fn load_local_timezone() -> LocalTimezone {
    let bytes = std::fs::read("/etc/localtime").ok().or_else(|| {
        let tz = std::env::var("TZ").ok()?;
        let raw = tz.trim().trim_start_matches(':');
        if raw.is_empty() {
            return None;
        }
        if raw.starts_with('/') {
            std::fs::read(raw).ok()
        } else {
            std::fs::read(format!("/usr/share/zoneinfo/{raw}")).ok()
        }
    });
    bytes
        .as_deref()
        .and_then(parse_tzif)
        .unwrap_or_default()
}

/// Pure-safe TZif (v1/v2/v3/v4) parser for the current UTC offset. Returns the
/// transition list + default offset; UTC is the fallback when unavailable.
fn parse_tzif(bytes: &[u8]) -> Option<LocalTimezone> {
    if bytes.len() < 44 || &bytes[0..4] != b"TZif" {
        return None;
    }
    let read_u32 = |at: usize| -> Option<usize> {
        let raw = bytes.get(at..at + 4)?;
        Some(u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize)
    };
    let (header_at, time_size) = if matches!(bytes[4], b'2' | b'3' | b'4') {
        let isutcnt = read_u32(20)?;
        let isstdcnt = read_u32(24)?;
        let leapcnt = read_u32(28)?;
        let timecnt = read_u32(32)?;
        let typecnt = read_u32(36)?;
        let charcnt = read_u32(40)?;
        let v1_size = timecnt
            .checked_mul(5)?
            .checked_add(typecnt.checked_mul(6)?)?
            .checked_add(charcnt)?
            .checked_add(leapcnt.checked_mul(8)?)?
            .checked_add(isstdcnt)?
            .checked_add(isutcnt)?;
        let second = 44usize.checked_add(v1_size)?;
        if bytes.get(second..second + 4) != Some(b"TZif") {
            return None;
        }
        (second, 8usize)
    } else {
        (0usize, 4usize)
    };

    let isutcnt = read_u32(header_at + 20)?;
    let isstdcnt = read_u32(header_at + 24)?;
    let leapcnt = read_u32(header_at + 28)?;
    let timecnt = read_u32(header_at + 32)?;
    let typecnt = read_u32(header_at + 36)?;
    let charcnt = read_u32(header_at + 40)?;
    let transitions_at = header_at.checked_add(44)?;
    let indices_at = transitions_at.checked_add(timecnt.checked_mul(time_size)?)?;
    let types_at = indices_at.checked_add(timecnt)?;
    let block_end = types_at
        .checked_add(typecnt.checked_mul(6)?)?
        .checked_add(charcnt)?
        .checked_add(leapcnt.checked_mul(12)?)?
        .checked_add(isstdcnt)?
        .checked_add(isutcnt)?;
    if block_end > bytes.len() || typecnt == 0 {
        return None;
    }

    let mut type_offsets = Vec::with_capacity(typecnt);
    let mut type_is_dst = Vec::with_capacity(typecnt);
    for i in 0..typecnt {
        let at = types_at + i * 6;
        let raw = bytes.get(at..at + 4)?;
        type_offsets.push(i32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]));
        type_is_dst.push(*bytes.get(at + 4)? != 0);
    }
    let mut transitions = Vec::with_capacity(timecnt);
    let mut offsets = Vec::with_capacity(timecnt);
    for i in 0..timecnt {
        let at = transitions_at + i * time_size;
        let when = if time_size == 8 {
            let raw = bytes.get(at..at + 8)?;
            i64::from_be_bytes([raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7]])
        } else {
            let raw = bytes.get(at..at + 4)?;
            i64::from(i32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]))
        };
        let type_index = usize::from(*bytes.get(indices_at + i)?);
        transitions.push(when);
        offsets.push(type_offsets.get(type_index).copied().unwrap_or(0));
    }
    let default_offset = type_offsets
        .iter()
        .enumerate()
        .find_map(|(idx, offset)| (!type_is_dst[idx]).then_some(*offset))
        .or_else(|| type_offsets.first().copied())
        .unwrap_or(0);
    Some(LocalTimezone {
        transitions,
        offsets,
        default_offset,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_clock_night_windows_match_js_game_time() {
        // 2026-12-15 23:50 local at UTC+2 => day (game minute 1380).
        let day_ms = 1_797_371_400_000i64;
        assert!(!game_is_night(day_ms, 2 * 3600));
        // 00:10 local => game minute 60 => night.
        let midnight = 1_797_372_000_000i64; // 2026-12-16 00:00 +02:00
        assert!(game_is_night(midnight + 10 * 60_000, 2 * 3600));
        // 01:00 local => game minute 360 => day.
        assert!(!game_is_night(midnight + 60 * 60_000, 2 * 3600));
        // 04:30 local => second 4-hour cycle night window.
        assert!(game_is_night(midnight + 4 * 3_600_000 + 30 * 60_000, 2 * 3600));
        // 05:00 local => day again.
        assert!(!game_is_night(midnight + 5 * 3_600_000, 2 * 3600));
        // UTC fallback (offset 0): 23:50 UTC is day.
        assert!(!game_is_night(day_ms, 0));
    }

    fn synthetic_tzif_v2(offset_secs: i32) -> Vec<u8> {
        fn push_header(out: &mut Vec<u8>) {
            out.extend_from_slice(b"TZif");
            out.push(b'2');
            out.extend_from_slice(&[0u8; 15]);
            for count in [0u32, 0, 0, 1, 1, 1] {
                out.extend_from_slice(&count.to_be_bytes());
            }
        }
        let mut out = Vec::new();
        push_header(&mut out);
        // v1 block: one 32-bit transition at 0 -> type 0.
        out.extend_from_slice(&0i32.to_be_bytes());
        out.push(0);
        out.extend_from_slice(&offset_secs.to_be_bytes());
        out.push(0); // isdst
        out.push(0); // abbreviation index
        out.push(b'X');
        push_header(&mut out);
        // v2 block: one 64-bit transition at 0 -> type 0.
        out.extend_from_slice(&0i64.to_be_bytes());
        out.push(0);
        out.extend_from_slice(&offset_secs.to_be_bytes());
        out.push(0);
        out.push(0);
        out.push(b'X');
        out
    }

    #[test]
    fn tzif_parser_reads_v2_transitions_and_offsets() {
        let tz = parse_tzif(&synthetic_tzif_v2(7200)).expect("parse synthetic TZif");
        assert_eq!(tz.transitions, vec![0]);
        assert_eq!(tz.offsets, vec![7200]);
        assert_eq!(tz.default_offset, 7200);
        assert!(parse_tzif(b"not tzif").is_none());
        // System zoneinfo parses too when present.
        if let Ok(bytes) = std::fs::read("/etc/localtime") {
            if let Some(real) = parse_tzif(&bytes) {
                assert!(real.transitions.is_empty() || !real.offsets.is_empty());
            }
        }
    }

    #[test]
    fn worn_set_kind_prefers_full_body_and_matching_chest_legs() {
        assert_eq!(
            worn_set_kind(Some("Armor.Fabric"), Some("Armor.Leather"), Some("Armor.Chain")),
            "Armor.Fabric"
        );
        assert_eq!(
            worn_set_kind(None, Some("Armor.Leather"), Some("Armor.Leather")),
            "Armor.Leather"
        );
        assert_eq!(worn_set_kind(None, Some("Armor.Leather"), Some("Armor.Chain")), "");
        assert_eq!(worn_set_kind(None, None, None), "");
    }

    #[test]
    fn grade_rank_index_and_penalty_threshold() {
        assert_eq!(rank_index("none"), 0);
        assert_eq!(rank_index("D"), 1);
        assert_eq!(rank_index("c"), 2);
        assert_eq!(rank_index("b"), 3);
        assert_eq!(rank_index("A"), 4);
        assert_eq!(rank_index("s"), 5);
        assert_eq!(rank_index("weird"), 0);
    }
}

#[cfg(test)]
mod source_tests {
    use super::*;
    use crate::data_loader::LoadedWorldData;
    use crate::persistence::{CharacterRecord, ItemRecord};
    use std::path::Path;
    use std::sync::OnceLock;

    fn real_world() -> &'static LoadedWorldData {
        static WORLD: OnceLock<LoadedWorldData> = OnceLock::new();
        WORLD.get_or_init(|| {
            let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
            LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir")
        })
    }

    fn gear(id: i64, self_id: u32, slot: i32, enchant: i16) -> ItemRecord {
        ItemRecord {
            id,
            self_id,
            name: String::new(),
            amount: 1,
            enchant,
            equipped: true,
            slot,
            class1: 0,
            class2: 0,
        }
    }

    fn character(items: Vec<ItemRecord>, passives: Vec<(u32, i32)>) -> CharacterRecord {
        CharacterRecord {
            id: 1,
            username: "headless_1".to_string(),
            name: "StatProbe".to_string(),
            title: String::new(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: 60,
            exp: 0,
            sp: 0,
            hp: 1000.0,
            max_hp: 1000.0,
            mp: 500.0,
            max_mp: 500.0,
            cp: 100.0,
            max_cp: 100.0,
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            head: 0,
            pvp: 0,
            pk: 0,
            karma: 0,
            eval_score: 0,
            rec_remain: 0,
            clan_id: 0,
            clan_privileges: 0,
            clan_crest_id: 0,
            clan_large_crest_id: 0,
            clan_ally_id: 0,
            clan_ally_crest_id: 0,
            clan_leader_id: 0,
            clan_join_expiry_time: 0,
            clan_create_expiry_time: 0,
            items,
            passive_skills: passives,
        }
    }

    fn situation(hp: f64, max_hp: f64) -> StatSituation {
        StatSituation {
            hp,
            max_hp,
            moving: false,
            walking: false,
            seated: false,
            night: false,
        }
    }

    fn add(ch: &CharacterRecord) -> StatSourceAdditions {
        add_with(ch, &situation(ch.hp, ch.max_hp))
    }

    fn add_with(ch: &CharacterRecord, sit: &StatSituation) -> StatSourceAdditions {
        compute_stat_additions(
            real_world(),
            ch,
            &EffectStatModifiers::default(),
            &[],
            0,
            sit,
        )
    }

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn passive_weapon_kind_requirements_apply_only_to_matching_weapon() {
        // 217 Sword/Blunt Mastery lvl 8 requires Sword/GreatSword/Blunt/BigBlunt.
        let sword = character(vec![gear(1, 2369, 7, 0)], vec![(217, 8)]);
        let greatsword = character(vec![gear(1, 70, 14, 0)], vec![(217, 8)]);
        let knife = character(vec![gear(1, 10, 7, 0)], vec![(217, 8)]);
        let no_passive = character(vec![gear(1, 2369, 7, 0)], vec![]);

        close(add(&sword).mods.p_atk_add, 11.1);
        close(add(&greatsword).mods.p_atk_add, 11.1);
        // Negative controls: wrong weapon kind and absent passive.
        close(add(&knife).mods.p_atk_add, 0.0);
        close(add(&no_passive).mods.p_atk_add, 0.0);
    }

    #[test]
    fn passive_armor_kind_and_set_kind_requirements() {
        let leather = vec![gear(1, 1146, 10, 0), gear(2, 1147, 11, 0)];
        let chain = vec![gear(1, 354, 10, 0), gear(2, 381, 11, 0)];
        let fabric = vec![gear(1, 425, 10, 0), gear(2, 461, 11, 0)];

        // 142 Armor Mastery lvl 5: block 1 needs Leather/Chain (not Fabric);
        // block 2 needs Leather only (excluded Chain/Fabric).
        let l = add(&character(leather.clone(), vec![(142, 5)])).mods;
        let c = add(&character(chain.clone(), vec![(142, 5)])).mods;
        let f = add(&character(fabric, vec![(142, 5)])).mods;
        close(l.p_def_add, 14.0);
        close(l.p_evasion_rate_add, 3.0);
        close(c.p_def_add, 14.0);
        close(c.p_evasion_rate_add, 0.0);
        close(f.p_def_add, 0.0);
        close(f.p_evasion_rate_add, 0.0);

        // 232 Heavy Armor Mastery lvl 15 requires Armor.Chain.
        close(
            add(&character(chain.clone(), vec![(232, 15)])).mods.p_def_add,
            50.0,
        );
        close(
            add(&character(leather.clone(), vec![(232, 15)])).mods.p_def_add,
            0.0,
        );

        // 233 Light Armor Mastery lvl 5 requires Leather chest+legs and excludes Chain/Fabric.
        let l233 = add(&character(leather.clone(), vec![(233, 5)])).mods;
        let c233 = add(&character(chain, vec![(233, 5)])).mods;
        let mixed = vec![gear(1, 1146, 10, 0), gear(2, 381, 11, 0)];
        let m233 = add(&character(mixed, vec![(233, 5)])).mods;
        close(l233.p_def_add, 5.3);
        close(l233.p_evasion_rate_add, 7.0);
        close(c233.p_def_add, 0.0);
        close(m233.p_def_add, 0.0);
    }

    #[test]
    fn armor_set_activation_and_shield_piece_bonus() {
        // Avadon Robe Set (3523): pDefMul 1.0547, castSpdMul 1.15; robe maxMp 561.
        let full = character(
            vec![
                gear(1, 2406, 15, 0),
                gear(2, 2415, 6, 0),
                gear(3, 5716, 9, 0),
                gear(4, 5732, 12, 0),
            ],
            vec![(239, 3)],
        );
        let missing_head = character(
            vec![gear(1, 2406, 15, 0), gear(2, 5716, 9, 0), gear(3, 5732, 12, 0)],
            vec![(239, 3)],
        );
        let full_add = add(&full);
        close(full_add.mods.p_def_mul, 1.0547);
        close(full_add.mods.cast_spd_mul, 1.15);
        close(full_add.armor_bonus_mp, 561.0);
        // Negative control: one missing set piece disables the whole set bonus.
        let partial_add = add(&missing_head);
        close(partial_add.mods.p_def_mul, 1.0);
        close(partial_add.mods.cast_spd_mul, 1.0);
        // Armor max MP is per worn piece (the robe is still worn), not a set bonus.
        close(partial_add.armor_bonus_mp, 561.0);
        close(add(&character(vec![], vec![])).armor_bonus_mp, 0.0);

        // Avadon Heavy Set (3519 maxHpAdd 294) + shield bonus 3548 (rShldMul 1.24).
        let heavy = vec![
            gear(1, 2376, 10, 0),
            gear(2, 2379, 11, 0),
            gear(3, 2415, 6, 0),
            gear(4, 5714, 9, 0),
            gear(5, 5730, 12, 0),
        ];
        let mut with_shield = heavy.clone();
        with_shield.push(gear(6, 673, 8, 0));
        let shielded = add(&character(with_shield, vec![(239, 3)])).mods;
        let unshielded = add(&character(heavy, vec![(239, 3)])).mods;
        close(shielded.max_hp_add, 294.0);
        close(shielded.r_shld_mul, 1.24);
        close(unshielded.max_hp_add, 294.0);
        close(unshielded.r_shld_mul, 1.0);
    }

    #[test]
    fn armor_set_conditional_bow_bonus_uses_weapon_kind() {
        // Majestic Light Set (3539): maxMpAdd 240, maxLoad 5759, DEX +1, CON -1;
        // the pAtkMul 1.08 block requires a Bow/Crossbow.
        let pieces = vec![
            gear(1, 2395, 15, 0),
            gear(2, 2419, 6, 0),
            gear(3, 5775, 9, 0),
            gear(4, 5787, 12, 0),
        ];
        let mut bow_items = pieces.clone();
        bow_items.push(gear(5, 13, 14, 0));
        let mut sword_items = pieces.clone();
        sword_items.push(gear(5, 2369, 7, 0));
        let partial_bow = vec![gear(1, 2395, 15, 0), gear(5, 13, 14, 0)];

        let bow = add(&character(bow_items, vec![])).mods;
        let sword = add(&character(sword_items, vec![])).mods;
        close(bow.max_mp_add, 240.0);
        close(bow.max_load_add, 5759.0);
        close(bow.dex_add, 1.0);
        close(bow.con_add, -1.0);
        close(bow.p_atk_mul, 1.08);
        // Negative controls: sword does not trigger the bow block; partial set is inactive.
        close(sword.p_atk_mul, 1.0);
        close(add(&character(partial_bow, vec![])).mods.p_atk_mul, 1.0);
    }

    #[test]
    fn equipment_item_skills_and_weapon_sa_conditions() {
        // SA passive 3010 lvl 2 (Focus): pCritRateAdd 82.2.
        close(add(&character(vec![gear(1, 4687, 7, 0)], vec![])).mods.p_crit_rate_add, 82.2);
        // SA passive 3013 lvl 1 (Health): maxHpMul 1.25.
        close(add(&character(vec![gear(1, 4700, 7, 0)], vec![])).mods.max_hp_mul, 1.25);

        // SA passive 3030 lvl 6 (Rsk. Evasion): hp <= 60% -> pEvasionRateAdd 5.87.
        let rsk = character(vec![gear(1, 4808, 14, 0)], vec![]);
        close(add_with(&rsk, &situation(61.0, 100.0)).mods.p_evasion_rate_add, 0.0);
        close(add_with(&rsk, &situation(60.0, 100.0)).mods.p_evasion_rate_add, 5.87);

        // Dual-sword SA conditional: 2558 grants maxHpMul 1.25 only at +4.
        close(add(&character(vec![gear(1, 2558, 14, 3)], vec![])).mods.max_hp_mul, 1.0);
        close(add(&character(vec![gear(1, 2558, 14, 4)], vec![])).mods.max_hp_mul, 1.25);
    }

    #[test]
    fn target_and_pvp_damage_modifier_stats_flow_through_full_snapshot() {
        // 6602 Demon Splinter - Focus: inline weapon SA stats include
        // pvpPhysDmg / pvpPhysSkillsDmg / pvpMagicalDmg 1.05.
        let pvp = add(&character(vec![gear(1, 6602, 7, 0)], vec![])).mods;
        close(pvp.pvp_phys_dmg_mul, 1.05);
        close(pvp.pvp_phys_skills_dmg_mul, 1.05);
        close(pvp.pvp_magical_dmg_mul, 1.05);

        // 6657 Necklace of Valakas (equipment item skill 3557): fireVuln 0.85.
        let fire = add(&character(vec![gear(1, 6657, 3, 0)], vec![])).mods;
        close(fire.fire_vuln_mul, 0.85);
        close(fire.pvp_phys_dmg_mul, 1.0);

        // The same snapshot populates PlayerCombatStats.damage_modifiers.
        let ch = character(vec![gear(1, 6602, 7, 0), gear(2, 6657, 3, 0)], vec![]);
        let additions = add(&ch);
        let combat = l2_hot_combat_core::compute_player_combat_stats_with_effects(
            &l2_hot_combat_core::PlayerGearInputs {
                level: 60,
                is_spellcaster: false,
                base_str: 40,
                base_dex: 30,
                base_con: 43,
                base_int: 21,
                base_wit: 11,
                base_men: 25,
                tmpl_p_atk: 4.0,
                tmpl_m_atk: 6.0,
                tmpl_p_def: 80.0,
                tmpl_m_def: 41.0,
                tmpl_crit: 40.0,
                tmpl_atk_spd: 300.0,
                tmpl_walk_spd: 80,
                tmpl_run_spd: 115,
                tmpl_swim_spd: 50,
                weapon_equipped: true,
                weapon_kind: l2_hot_combat_core::WeaponKind::DualFist,
                weapon_p_atk: 100.0,
                weapon_p_atk_rnd: 10.0,
                weapon_m_atk: 50.0,
                weapon_atk_spd: 300.0,
                weapon_crit: 80.0,
                weapon_accur: 0.0,
                weapon_attack_range: 0.0,
                weapon_reuse_delay: 1500.0,
                head_p_def: None,
                chest_p_def: None,
                pants_p_def: None,
                full_armor_p_def: None,
                hands_p_def: None,
                feet_p_def: None,
                underwear_p_def: None,
                cloak_p_def: None,
                shield_p_def: 0.0,
                shield_rate: 0.0,
                neck_m_def: None,
                ear_r_m_def: None,
                ear_l_m_def: None,
                ring_r_m_def: None,
                ring_l_m_def: None,
                armor_evasion: 0.0,
            },
            &additions.mods,
        );
        close(combat.damage_modifiers.pvp_phys_dmg_mul, 1.05);
        close(combat.damage_modifiers.pvp_phys_skills_dmg_mul, 1.05);
        close(combat.damage_modifiers.pvp_magical_dmg_mul, 1.05);
        close(combat.damage_modifiers.target_vuln_mul("fireVuln"), 0.85);

        // Active-effect base modifiers (e.g. Holy Blade 196 pAtkUndeadMul 1.3,
        // Eye of Hunter 359 race bonuses, Mental Shield 1035 resist adds) pass
        // through compute_stat_additions into the full snapshot.
        let mut active = EffectStatModifiers::default();
        active.apply_stat("pAtkUndeadMul", 1.3);
        active.apply_stat("pAtk-insects", 1.5);
        active.apply_stat("pAtk-plants", 1.5);
        active.apply_stat("rootResist", 70.0);
        active.apply_stat("sleepResist", 70.0);
        active.apply_stat("mentalResist", 70.0);
        let plain = character(vec![], vec![]);
        let resolved = compute_stat_additions(
            real_world(),
            &plain,
            &active,
            &[],
            0,
            &situation(plain.hp, plain.max_hp),
        );
        close(resolved.mods.p_atk_undead_mul, 1.3);
        close(resolved.mods.p_atk_insects_mul, 1.5);
        close(resolved.mods.p_atk_plants_mul, 1.5);
        close(resolved.mods.root_resist, 70.0);
        close(resolved.mods.sleep_resist, 70.0);
        close(resolved.mods.mental_resist, 70.0);
    }

    #[test]
    fn non_sa_item_skill_and_epic_jewelry_dedupe() {
        // 6658 Ring of Baium (no weapon_sa entry; item skill 3561):
        // pAtkSpdMul 1.04, castSpdMul 1.04, pAccuracyCombatAdd 2.
        let ring = add(&character(vec![gear(1, 6658, 4, 0)], vec![])).mods;
        close(ring.p_atk_spd_mul, 1.04);
        close(ring.cast_spd_mul, 1.04);
        close(ring.p_accuracy_combat_add, 2.0);

        // 6660-6662 share one epic key: two Rings of Queen Ant grant one 2 accuracy bonus.
        let two_rings = character(vec![gear(1, 6660, 4, 0), gear(2, 6660, 5, 0)], vec![]);
        let m = add(&two_rings).mods;
        close(m.p_accuracy_combat_add, 2.0);
        close(m.p_crit_damage_mul, 1.15);

        // Non-epic item skills use distinct instance keys, so two Health weapons stack.
        let two_health = character(vec![gear(1, 4700, 7, 0), gear(2, 4700, 7, 0)], vec![]);
        close(add(&two_health).mods.max_hp_mul, 1.5625);
    }

    #[test]
    fn grade_penalty_applies_only_when_equipped_rank_exceeds_expertise() {
        let c_grade = character(vec![gear(1, 84, 7, 0)], vec![]);
        let pen = add(&c_grade).mods;
        close(pen.p_atk_spd_mul, 0.22);
        close(pen.cast_spd_mul, 0.22);
        close(pen.p_evasion_mul, 0.22);
        close(pen.run_spd_mul, 0.22);
        close(pen.reg_hp_mul, 0.22);
        close(pen.reg_mp_mul, 0.22);
        close(pen.reg_cp_mul, 0.22);
        close(pen.exp_mul, 0.22);

        // C-grade (2) matches Expertise level 2 -> no penalty.
        let exp2 = character(vec![gear(1, 84, 7, 0)], vec![(239, 2)]);
        close(add(&exp2).mods.p_atk_spd_mul, 1.0);
        close(add(&exp2).mods.exp_mul, 1.0);
        // C-grade (2) above Expertise level 1 -> penalty.
        let exp1 = character(vec![gear(1, 84, 7, 0)], vec![(239, 1)]);
        close(add(&exp1).mods.p_atk_spd_mul, 0.22);
        close(add(&exp1).mods.exp_mul, 0.22);
        // Rank-none gear never triggers the penalty, even without Expertise.
        let none_grade = character(vec![gear(1, 2369, 7, 0)], vec![]);
        close(add(&none_grade).mods.p_atk_spd_mul, 1.0);
        close(add(&none_grade).mods.exp_mul, 1.0);
        // B-grade (3) with Expertise 3 (ton14-style) -> no penalty.
        let b_grade = character(vec![gear(1, 2406, 15, 0)], vec![(239, 3)]);
        close(add(&b_grade).mods.p_atk_spd_mul, 1.0);
        close(add(&b_grade).mods.exp_mul, 1.0);
    }

    #[test]
    fn night_hp_moving_and_seated_conditions() {
        // 294 Shadow Sense: +3 accuracy at night only.
        let shadow = character(vec![], vec![(294, 1)]);
        let mut night = situation(1000.0, 1000.0);
        night.night = true;
        close(add_with(&shadow, &night).mods.p_accuracy_combat_add, 3.0);
        close(add(&shadow).mods.p_accuracy_combat_add, 0.0);

        // 290 lvl 14: pAtkAdd 129.3 while HP <= 30% of max.
        let guts = character(vec![], vec![(290, 14)]);
        close(add_with(&guts, &situation(300.0, 1000.0)).mods.p_atk_add, 129.3);
        close(add_with(&guts, &situation(301.0, 1000.0)).mods.p_atk_add, 0.0);

        // 148 lvl 8: seated-only regen; 225 lvl 3: moving-only evasion.
        let seated = character(vec![], vec![(148, 8)]);
        let mut sit = situation(1000.0, 1000.0);
        sit.seated = true;
        close(add_with(&seated, &sit).mods.reg_hp_add, 6.7);
        close(add_with(&seated, &sit).mods.reg_mp_add, 2.5);
        close(add(&seated).mods.reg_hp_add, 0.0);
        let acro = character(vec![], vec![(225, 3)]);
        let mut moving = situation(1000.0, 1000.0);
        moving.moving = true;
        close(add_with(&acro, &moving).mods.p_evasion_rate_add, 6.0);
        close(add(&acro).mods.p_evasion_rate_add, 0.0);
    }

    #[test]
    fn shield_requirement_and_unconditional_weapon_mastery() {
        let with_shield = character(vec![gear(1, 18, 8, 0)], vec![(153, 2)]);
        let without_shield = character(vec![], vec![(153, 2)]);
        close(add(&with_shield).mods.r_shld_mul, 1.7);
        close(add(&without_shield).mods.r_shld_mul, 1.0);

        // 249 Weapon Mastery lvl 28 has no gear requirement.
        let mastery = add(&character(vec![], vec![(249, 28)])).mods;
        close(mastery.p_atk_mul, 1.45);
        close(mastery.m_atk_mul, 1.17);
    }

    #[test]
    fn hp_conditions_use_effective_max_hp_from_active_buff() {
        // Class 0 lvl 60 base maxHp = 1000.4 * CON(43) 1.58 = 1580.632.
        // Rsk. Evasion (4808 -> SA passive 3030 lvl 6) applies at <= 60%;
        // Final Frenzy (290 lvl 14) at <= 30%. ch.max_hp is a stale cap of 1000.
        let mut rsk = character(vec![gear(1, 4808, 14, 0)], vec![(239, 4), (290, 14)]);
        rsk.hp = 1100.0;
        rsk.max_hp = 1000.0;
        let buff = EffectStatModifiers {
            max_hp_mul: 1.2,
            ..EffectStatModifiers::default()
        };
        let with_buff = resolve_stat_additions(real_world(), &rsk, &buff, false);
        close(with_buff.situation.max_hp, 1896.7584);
        // 1100 / 1896.7584 = 58.0% -> Rsk Evasion applies; 30% block does not.
        close(with_buff.additions.mods.p_evasion_rate_add, 5.87);
        close(with_buff.additions.mods.p_atk_add, 0.0);
        // Without the max-HP buff: 1100 / 1580.632 = 69.6% -> no Rsk Evasion.
        let no_buff = resolve_stat_additions(real_world(), &rsk, &EffectStatModifiers::default(), false);
        close(no_buff.situation.max_hp, 1580.632);
        close(no_buff.additions.mods.p_evasion_rate_add, 0.0);

        // 30% threshold: 550 / 1896.7584 = 29.0% triggers Final Frenzy only with the buff.
        let mut low = character(vec![], vec![(290, 14)]);
        low.hp = 550.0;
        low.max_hp = 1000.0;
        let low_buff = resolve_stat_additions(real_world(), &low, &buff, false);
        close(low_buff.additions.mods.p_atk_add, 129.3);
        let low_plain = resolve_stat_additions(real_world(), &low, &EffectStatModifiers::default(), false);
        close(low_plain.additions.mods.p_atk_add, 0.0);
        // Stale persisted max (1000) would have read 55% and wrongly omitted the 30% block.
    }

    #[test]
    fn hp_conditions_use_effective_max_hp_from_equipped_armor_set() {
        // Avadon Heavy Set adds maxHpAdd 294 on top of the 1580.632 base.
        let mut heavy_items = vec![
            gear(1, 4808, 14, 0),
            gear(2, 2376, 10, 0),
            gear(3, 2379, 11, 0),
            gear(4, 2415, 6, 0),
            gear(5, 5714, 9, 0),
            gear(6, 5730, 12, 0),
        ];
        let mut with_set = character(heavy_items.clone(), vec![(239, 4)]);
        with_set.hp = 1100.0;
        with_set.max_hp = 1580.0; // previous hot max before the set was worn
        let set = resolve_stat_additions(real_world(), &with_set, &EffectStatModifiers::default(), false);
        close(set.situation.max_hp, 1874.632);
        // 1100 / 1874.632 = 58.68% <= 60% -> Rsk Evasion applies.
        close(set.additions.mods.p_evasion_rate_add, 5.87);

        // Negative control: without the chest piece the set is inactive; the same
        // HP reads 69.6% of the 1580.632 base and Rsk Evasion must not apply.
        heavy_items.retain(|item| item.self_id != 2376);
        let mut no_set = character(heavy_items, vec![(239, 4)]);
        no_set.hp = 1100.0;
        no_set.max_hp = 1580.0;
        let plain = resolve_stat_additions(real_world(), &no_set, &EffectStatModifiers::default(), false);
        close(plain.situation.max_hp, 1580.632);
        close(plain.additions.mods.p_evasion_rate_add, 0.0);
    }

    #[test]
    fn weight_penalty_grades_and_block_helpers_match_c4_thresholds() {
        // C4 v2.1 Weight Penalty 4270 thresholds: 50% / 66.6% (333/500) / 80% / 100%.
        assert_eq!(weight_penalty_grade_for(0.0, 100.0), 0);
        assert_eq!(weight_penalty_grade_for(49.0, 100.0), 0);
        assert_eq!(weight_penalty_grade_for(50.0, 100.0), 1);
        assert_eq!(weight_penalty_grade_for(66.0, 100.0), 1);
        assert_eq!(weight_penalty_grade_for(66.6, 100.0), 2);
        assert_eq!(weight_penalty_grade_for(66.7, 100.0), 2);
        assert_eq!(weight_penalty_grade_for(79.0, 100.0), 2);
        assert_eq!(weight_penalty_grade_for(80.0, 100.0), 3);
        assert_eq!(weight_penalty_grade_for(99.0, 100.0), 3);
        assert_eq!(weight_penalty_grade_for(100.0, 100.0), 4);
        assert_eq!(weight_penalty_grade_for(150.0, 100.0), 4);
        // No max load (or no load) never penalizes.
        assert_eq!(weight_penalty_grade_for(500.0, 0.0), 0);
        assert_eq!(weight_penalty_grade_for(0.0, 0.0), 0);
        // Exact 333/500 boundary matches canonical C4Spec.Stats.weightGrade.
        assert_eq!(weight_penalty_grade_for(49.6, 100.0), 0);
        assert_eq!(weight_penalty_grade_for(665.9, 1000.0), 1);
        assert_eq!(weight_penalty_grade_for(666.0, 1000.0), 2);
        assert_eq!(weight_penalty_grade_for(7505.0 * 6.0, 67620.0), 1);
        assert_eq!(weight_penalty_grade_for(7506.0 * 6.0, 67620.0), 2);
        assert_eq!(weight_penalty_grade_for(99.6, 100.0), 3);

        // C4 v2.1 Weight Penalty does not block combat; Lv4 blocks movement.
        assert!(!weight_penalty_blocks_combat(2));
        assert!(!weight_penalty_blocks_combat(3));
        assert!(!weight_penalty_blocks_combat(4));
        assert!(!weight_penalty_blocks_move(3));
        assert!(weight_penalty_blocks_move(4));
        assert!(!weight_penalty_blocks_combat(0));
        assert!(!weight_penalty_blocks_move(0));
    }

    #[test]
    fn hp_condition_thresholds_collect_only_live_blocks() {
        let ch = character(
            vec![gear(1, 4808, 14, 0)],
            vec![(239, 4), (290, 14), (294, 1)],
        );
        let sit = StatSituation {
            hp: 1000.0,
            max_hp: 1600.0,
            moving: false,
            walking: false,
            seated: false,
            night: true,
        };
        // 290 Final Frenzy (30%) + SA passive 3030 Rsk. Evasion (60%).
        assert_eq!(hp_condition_thresholds(real_world(), &ch, &sit), vec![30.0, 60.0]);
        // Night-only Shadow Sense has no HP threshold; a passive whose gear
        // requirement fails contributes nothing.
        let only_290 = character(vec![], vec![(290, 14)]);
        assert_eq!(hp_condition_thresholds(real_world(), &only_290, &sit), vec![30.0]);
        let bow_only = character(vec![gear(1, 2369, 7, 0)], vec![(113, 2)]);
        assert!(hp_condition_thresholds(real_world(), &bow_only, &sit).is_empty());
    }

    #[test]
    fn gear_requirements_delegate_to_bitmask_evaluator() {
        let gear = GearContext {
            weapon_kind: "Weapon.Pole".to_string(),
            armor_kinds: vec!["Armor.Leather".to_string(), "Armor.Jewel".to_string()],
            set_kind: "Armor.Leather".to_string(),
            shield: false,
            equipped_self_ids: Vec::new(),
        };
        let pole_req = RequiresDef {
            weapons_allowed: None,
            weapon_kinds: &["Weapon.Pole"],
            item_kind: None,
            armor_kind: Some("Armor.Leather"),
            armor_set_kind: Some("Armor.Leather"),
            excluded_armor_set_kinds: &["Armor.Chain"],
            shield: None,
            charges: None,
            condition: None,
            condition_value: None,
        };
        assert!(passive_requires_met(Some(&pole_req), &gear));

        let wrong_weapon = RequiresDef {
            weapon_kinds: &["Weapon.Sword"],
            ..pole_req
        };
        assert!(!passive_requires_met(Some(&wrong_weapon), &gear));

        let wrong_armor = RequiresDef {
            armor_kind: Some("Armor.Chain"),
            ..pole_req
        };
        assert!(!passive_requires_met(Some(&wrong_armor), &gear));

        let wrong_set = RequiresDef {
            armor_set_kind: Some("Armor.Fabric"),
            ..pole_req
        };
        assert!(!passive_requires_met(Some(&wrong_set), &gear));

        let excl_set = RequiresDef {
            excluded_armor_set_kinds: &["Armor.Leather"],
            ..pole_req
        };
        assert!(!passive_requires_met(Some(&excl_set), &gear));

        let need_shield = RequiresDef {
            shield: Some(true),
            ..pole_req
        };
        assert!(!passive_requires_met(Some(&need_shield), &gear));
        let mut with_shield = GearContext {
            weapon_kind: gear.weapon_kind.clone(),
            armor_kinds: gear.armor_kinds.clone(),
            set_kind: gear.set_kind.clone(),
            shield: true,
            equipped_self_ids: Vec::new(),
        };
        assert!(passive_requires_met(Some(&need_shield), &with_shield));
        with_shield.weapon_kind.clear();
        assert!(!passive_requires_met(Some(&pole_req), &with_shield));

        let cond_any = CondStatRequiresDef {
            armor_kind: None,
            armor_kinds: &["Armor.Chain", "Armor.Leather"],
            excluded_armor_kinds: &["Armor.Fabric"],
        };
        assert!(cond_stat_requires_met(Some(&cond_any), &gear));
        let cond_excl = CondStatRequiresDef {
            armor_kind: None,
            armor_kinds: &[],
            excluded_armor_kinds: &["Armor.Leather"],
        };
        assert!(!cond_stat_requires_met(Some(&cond_excl), &gear));
        let cond_unknown = CondStatRequiresDef {
            armor_kind: Some("Armor.SyntheticUnknown"),
            armor_kinds: &[],
            excluded_armor_kinds: &[],
        };
        assert!(!cond_stat_requires_met(Some(&cond_unknown), &gear));

        let eff_ok = EffectConditionalRequires {
            armor_kind: Some("Armor.Leather".to_string()),
            armor_kinds: vec!["Armor.Chain".to_string(), "Armor.Jewel".to_string()],
            excluded_armor_kinds: vec!["Armor.Fabric".to_string()],
        };
        assert!(effect_cond_stat_requires_met(Some(&eff_ok), &gear));
        let eff_excl = EffectConditionalRequires {
            excluded_armor_kinds: vec!["Armor.Leather".to_string()],
            ..eff_ok
        };
        assert!(!effect_cond_stat_requires_met(Some(&eff_excl), &gear));
    }
}
