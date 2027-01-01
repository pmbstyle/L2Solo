#![forbid(unsafe_code)]
//! Conformance adapters for D3 (combat, stats, skills, requirements, effects).
//!
//! Every adapter calls existing pure-core functions/constants, or performs a
//! read-only data read for committed data-snapshot vectors with no pure API;
//! vector shapes whose helpers live only in private `l2-server` runtime modules
//! return `Outcome::Unsupported` with the reason. Mismatches between oracle
//! expectations and pure-core behavior are reported as `Outcome::Fail`.

use std::sync::OnceLock;

use crate::{
    arr, as_f64, as_i64, as_u64, b, cmp_b, cmp_f, cmp_i, cmp_s, cmp_u, finish, i, obj, opt_i, s, u,
    AdapterFn, Outcome,
};
use super::d4::cmp_value;
use l2_c4_rules_core::skills_buffs::c4_skill_reflect_applies_bucket;
use l2_c4_rules_core::{
    base_stat_mod, calc_magic_success_rate, debuff_resist_stat_code, enchant_stat_bonus,
    is_magic_weapon, magic_resist_outcome, resolve_effect_level_depend, weapon_enchant_class,
    MAGIC_WEAPON_IDS, STAT_CON, STAT_DEX, STAT_INT, STAT_MEN, STAT_WIT, MAGIC_OUTCOME_FULL,
    MAGIC_OUTCOME_HALF, MAGIC_OUTCOME_RESISTED, MAX_CAST_SPD, MAX_PATK_SPD,
    MAX_RUN_SPD,
};
use l2_c4_rules_verified::{
    armor_enchant_def_bonus, base_stat_bonus_pct, clamp_base_stat_index, clamp_cast_spd,
    clamp_crit_rate, clamp_patk_spd, clamp_run_spd, weapon_enchant_matk_bonus,
    weapon_enchant_patk_bonus,
};
use l2_cold_world_core::hit_rules::{
    absorbed_hp, blow_land_chance, blow_lands, calc_blow_damage as cold_calc_blow_damage,
    calc_heal_amount, calc_lethal_strike_chance, dot_tick_damage, effect_land_chance,
    lethal_strike, lethal_strike_with_cp, magic_level_lands,
    physical_skill_crit_rate as cold_physical_skill_crit_rate, roll_shield_use,
    shield_block_rate, shield_chances, CombatView, SHIELD_DEFENSE_PERFECT_BLOCK,
    SHIELD_DEFENSE_SUCCEED,
};
use l2_cold_world_core::rewards::{
    capture_overhit, resolve_overhit, spoil_magic_failure_threshold, OverhitInput,
};
use l2_cold_world_core::rng::{js_round as cold_js_round, SliceRng};
use l2_hot_combat_core::effects::{
    abnormal_mask_for_key, can_attack, can_cast, can_move, can_use_basic_action,
    check_effect_displacement, residence_regen_rate, resolve_effect_stack_order,
    select_slot_evictions, EffectImpairments, EffectKind, EffectStackMeta,
    BUFF_LIMIT, DEBUFF_RESERVED_SLOTS, HP_REGEN_UP_SKILL_IDS, PARTY_PACKET_LIMIT,
    SELF_PACKET_LIMIT, STACK_FAMILY_ORDER_STATS,
};
use l2_hot_combat_core::shots::{
    action_shot_kind, effect_land_shot_modifier, is_compatible, melee_swung_with_soulshot,
    melee_used_soulshot, shot_id_for, shot_grade_flag, soulshot_attack_flags, try_charge_shot,
    LoadedShots, ShotKind, finish_melee_swing,
};
use l2_hot_combat_core::{
    attack_times, c4_blow_crit_chance_pct, c4_blow_crit_rolls, c4_blow_land_chance, c4_blow_lands, c4_blow_raw_damage, c4_calc_melee_damage,
    c4_magic_crit_rate_pct, c4_magic_outcome, c4_magic_outcome_damage, c4_roll_shield,
    c4_shield_chances, calc_accur, calc_atk_spd, calc_blow_damage, calc_bow_attack_times,
    calc_cast_spd, calc_critical_with_mods, calc_evasion, calc_level_mod, calc_magic_damage,
    calc_melee_damage, calc_m_def, calc_p_atk, calc_p_def, calc_skill_hit_time,
    calc_skill_mp_cost, calc_speed, critical_anger_add, critical_anger_proc, hit_chance,
    is_playable_entity_id, js_round, magic_crit_and_damage, physical_skill_crit_rate,
    pvp_multiplier, resolve_damage_edge_rounding, roll_critical, roll_physical_skill_crit,
    sa_critical_drain_heal, sa_hp_drain_3pct, sa_proc_extra_damage, sa_proc_triggered,
    target_modifier, DamageModifierStats, EffectStatModifiers, PositionContext, PvpDamageKind,
    TargetModifierHit, WeaponKind, SA_CRITICAL_DRAIN_REF_MAX_HP,
};
use l2_items_core::armor_sets::{
    active_set_indices, resolve_skill as resolve_armor_set_skill, ArmorSetDef, ARMOR_SETS,
};
use l2_items_core::equipment_skills::merge_stats;
use l2_items_core::equipment_skills_data::StatKv;
use l2_items_core::item_skills::{resolve as resolve_item_skill, ItemSkillDef, ITEM_SKILLS};
use l2_skills_core::lifecycle::{
    aggro_hate_for_skill, aggro_reduce_amount, calc_heal_clamped, calc_heal_percent,
    calc_heal_with_gain_mul, select_bane_effects, select_cancel_effects_with_vuln,
    select_negate_effects, select_skill_targets, CleanEffectEntry, TargetCandidate,
};
use l2_skills_core::skill_rules::{hits_area, provokes_npc, resolve_rule};
use l2_skills_core::weapon_mask::compute_weapon_mask;
use l2_stat_core::{player_regen_tick_amounts, regen_posture_multiplier};
use l2_world_data::{
    RevitalizeTable, RESIST_STAT_CON, RESIST_STAT_MEN, RESIST_STAT_NONE, RESIST_STAT_WIT,
};
use l2_stat_verified::{clamp_vital_index, requirements_bitmask_holds};
use serde_json::{json, Value};

pub fn adapter(rule: &str) -> Option<AdapterFn> {
    match rule {
        "npc.strong_type_max_hp" => Some(npc_strong_type_max_hp),
        "crit.magic" => Some(crit_magic),
        "crit.physical" => Some(crit_physical),
        "crit.physical_skill" => Some(crit_physical_skill),
        "damage.blow_formula" => Some(damage_blow_formula),
        "damage.life_steal" => Some(damage_life_steal),
        "damage.magic_formula" => Some(damage_magic_formula),
        "damage.physical_formula" => Some(damage_physical_formula),
        "damage.physical_skill_resolution" => Some(damage_physical_skill_resolution),
        "damage.rounding_and_minimum" => Some(damage_rounding_and_minimum),
        "damage.target_modifiers" => Some(damage_target_modifiers),
        "damage.reflection" => Some(damage_reflection),
        "effect.buff_slot_limits" => Some(effect_buff_slot_limits),
        "effect.damage_reflection" => Some(effect_damage_reflection),
        "effect.impairment_gates" => Some(effect_impairment_gates),
        "effect.periodic_ticks" => Some(effect_periodic_ticks),
        "effect.stack_displacement" => Some(effect_stack_displacement),
        "enchant.stat_scaling" => Some(enchant_stat_scaling),
        "hit.attack_timing" => Some(hit_attack_timing),
        "hit.blow_land" => Some(hit_blow_land),
        "hit.cast_break" => Some(hit_cast_break),
        "hit.effect_land" => Some(hit_effect_land),
        "hit.lethal_strike" => Some(hit_lethal_strike),
        "hit.night" => Some(hit_physical),
        "hit.physical" => Some(hit_physical),
        "hit.shield_block" => Some(hit_shield_block),
        "pvp.damage_multiplier" => Some(pvp_damage_multiplier),
        "magic.resist_outcome" => Some(magic_resist_outcome_adapter),
        "magic.success_rate" => Some(magic_success_rate),
        "regen.posture_residence" => Some(regen_posture_residence),
        "regen.tick_formula" => Some(regen_tick_formula),
        "req.bitmask_evaluator" => Some(req_bitmask_evaluator),
        "req.gear_requirements" => Some(req_gear_requirements),
        "sets.armor_set_bonus" => Some(sets_armor_set_bonus),
        "skill.hot_mana_hot" => Some(skill_hot_mana_hot),
        "skill.item_skill_use" => Some(skill_item_skill_use),
        "damage.overhit_capture" => Some(damage_overhit_capture),
        "shot.item_grade_compatibility" => Some(shot_item_grade_compatibility),
        "shot.loading_consumption" => Some(shot_loading_consumption),
        "skill.aggro_effects" => Some(skill_aggro_effects),
        "skill.area_and_party_targets" => Some(skill_area_and_party_targets),
        "skill.cast_timeline" => Some(skill_cast_timeline),
        "skill.heal" => Some(skill_heal),
        "skill.lethal_strike" => Some(skill_lethal_strike),
        "skillreq.weapon_mask_and_weapons_allowed" => Some(skillreq_weapon_mask_and_weapons_allowed),
        "stats.accuracy_evasion_crit_speed" => Some(stats_accuracy_evasion_crit_speed),
        "stats.conditional_stat_gating" => Some(stats_conditional_stat_gating),
        "stats.hard_caps" => Some(stats_hard_caps),
        "stats.vitals_and_load" => Some(stats_vitals_and_load),
        "stats.attack_defense_formulas" => Some(stats_attack_defense_formulas),
        "stats.base_stat_composition" => Some(stats_base_stat_composition),
        "stats.base_stat_tables" => Some(stats_base_stat_tables),
        "stats.situational_stat_multipliers" => Some(stats_situational_stat_multipliers),
        "stats.effect_stat_keys" => Some(stats_effect_stat_keys),
        "sa.attack_angle" => Some(sa_attack_angle),
        "sa.weapon_passives" => Some(sa_weapon_passives),
        "sa.weapon_procs" => Some(sa_weapon_procs),
        "shot.cost_modifiers" => Some(shot_cost_modifiers),
        "shot.damage_heal_multipliers" => Some(shot_damage_heal_multipliers),
        "skill.cleanse_cancel_bane" => Some(skill_cleanse_cancel_bane),
        "skill.cp_and_balance" => Some(skill_cp_and_balance),
        "skill.mana_restore" => Some(skill_mana_restore),
        "skill.recall_escape" => Some(skill_recall_escape),
        "skillreq.conditions_and_reagents" => Some(skillreq_conditions_and_reagents),
        "req.condition_flags" => Some(req_condition_flags),
        "skill.toggle_lifecycle" => Some(skill_toggle_lifecycle),
        "effect.expiry_persistence" => Some(effect_expiry_persistence),
        "skill.npc_skill_execution" => Some(skill_npc_skill_execution),
        "summon.pet_cubic" => Some(summon_pet_cubic),
        "summon.servitor_lifecycle" => Some(summon_servitor_lifecycle),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

fn inputs_of<'a>(vector: &'a Value) -> Option<&'a Value> {
    vector.get("inputs")
}

fn expected_of<'a>(vector: &'a Value) -> Option<&'a Value> {
    vector.get("expected")
}

fn opt_f(v: &Value, key: &str) -> Option<f64> {
    match v.get(key) {
        None | Some(Value::Null) => None,
        Some(x) => x.as_f64().or_else(|| x.as_i64().map(|n| n as f64)),
    }
}

fn f_or(v: &Value, key: &str, fallback: f64) -> f64 {
    opt_f(v, key).unwrap_or(fallback)
}

fn b_or(v: &Value, key: &str, fallback: bool) -> bool {
    b(v, key).unwrap_or(fallback)
}

fn compare_f(exp: &Value, key: &str, actual: f64, diffs: &mut Vec<String>) {
    if let Some(e) = exp.get(key).and_then(as_f64) {
        cmp_f(key, e, actual, diffs);
    }
}

fn compare_i(exp: &Value, key: &str, actual: i64, diffs: &mut Vec<String>) {
    if let Some(e) = exp.get(key).and_then(as_i64) {
        cmp_i(key, e, actual, diffs);
    }
}

fn compare_b(exp: &Value, key: &str, actual: bool, diffs: &mut Vec<String>) {
    if let Some(e) = exp.get(key).and_then(Value::as_bool) {
        cmp_b(key, e, actual, diffs);
    }
}

fn compare_s(exp: &Value, key: &str, actual: &str, diffs: &mut Vec<String>) {
    if let Some(e) = exp.get(key).and_then(Value::as_str) {
        cmp_s(key, e, actual, diffs);
    }
}

fn compare_opt_s(exp: &Value, key: &str, actual: Option<&str>, diffs: &mut Vec<String>) {
    if let Some(e) = exp.get(key) {
        let expected = e.as_str();
        if expected != actual {
            diffs.push(format!("{key}: expected {expected:?}, actual {actual:?}"));
        }
    }
}

fn compare_keys(exp: &Value, key: &str, actual: &[String], diffs: &mut Vec<String>) {
    if let Some(list) = exp.get(key).and_then(Value::as_array) {
        let expected: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
        let actual_refs: Vec<&str> = actual.iter().map(String::as_str).collect();
        if expected != actual_refs {
            diffs.push(format!("{key}: expected {expected:?}, actual {actual_refs:?}"));
        }
    }
}

fn parse_shot_kind(name: &str) -> Option<ShotKind> {
    match name {
        "soulshot" => Some(ShotKind::Soulshot),
        "spiritshot" => Some(ShotKind::Spiritshot),
        "blessedSpiritshot" => Some(ShotKind::BlessedSpiritshot),
        _ => None,
    }
}

fn parse_loaded(v: &Value) -> LoadedShots {
    LoadedShots {
        soulshot: b_or(v, "soulshot", false),
        spiritshot: b_or(v, "spiritshot", false),
        blessed_spiritshot: b_or(v, "blessedSpiritshot", false),
    }
}

fn compare_loaded(exp: &Value, loaded: &LoadedShots, diffs: &mut Vec<String>) {
    if let Some(l) = exp.get("loaded") {
        compare_b(l, "soulshot", loaded.soulshot, diffs);
        compare_b(l, "spiritshot", loaded.spiritshot, diffs);
        compare_b(l, "blessedSpiritshot", loaded.blessed_spiritshot, diffs);
    } else {
        compare_b(exp, "soulshot", loaded.soulshot, diffs);
        compare_b(exp, "spiritshot", loaded.spiritshot, diffs);
        compare_b(exp, "blessedSpiritshot", loaded.blessed_spiritshot, diffs);
    }
}

// ---------------------------------------------------------------------------
// npc.strong_type_max_hp
// ---------------------------------------------------------------------------

fn d3_norm_num(v: f64) -> Option<Value> {
    if !v.is_finite() {
        return None;
    }
    if v.fract() == 0.0 && v >= (i64::MIN as f64) && v < 9_223_372_036_854_775_808.0 {
        let n = v as i64;
        Some(serde_json::json!(if n == 0 { 0 } else { n }))
    } else {
        Some(serde_json::json!(v))
    }
}

fn d3_key_fmt(v: f64) -> Option<String> {
    if !v.is_finite() {
        return None;
    }
    if v.fract() == 0.0 && v >= (i64::MIN as f64) && v < 9_223_372_036_854_775_808.0 {
        let n = v as i64;
        Some(format!("{}", if n == 0 { 0 } else { n }))
    } else {
        Some(format!("{v}"))
    }
}

fn d3_exact_cmp(label: &str, expected: &Value, actual: &Value, diffs: &mut Vec<String>) {
    match (expected, actual) {
        (Value::Object(eo), Value::Object(ao)) => {
            for (k, ev) in eo {
                match ao.get(k) {
                    Some(av) => d3_exact_cmp(&format!("{label}.{k}"), ev, av, diffs),
                    None => diffs.push(format!("{label}.{k}: missing in actual")),
                }
            }
            for k in ao.keys() {
                if !eo.contains_key(k) {
                    diffs.push(format!("{label}.{k}: unexpected key missing from expected"));
                }
            }
        }
        (Value::Array(ea), Value::Array(aa)) => {
            if ea.len() != aa.len() {
                diffs.push(format!("{label}: array len expected {}, actual {}", ea.len(), aa.len()));
                return;
            }
            for (idx, (ev, av)) in ea.iter().zip(aa.iter()).enumerate() {
                d3_exact_cmp(&format!("{label}[{idx}]"), ev, av, diffs);
            }
        }
        _ => cmp_value(label, expected, actual, diffs),
    }
}

fn d3_repo_root() -> Option<std::path::PathBuf> {
    std::fs::canonicalize(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).ok()
}

/// Resolves a relative repo path strictly within `root`.
/// Returns `Ok(None)` only when the target does not exist; escapes/invalid paths return `Err`.
fn d3_resolve_repo_path(root: &std::path::Path, rel: &str) -> Result<Option<std::path::PathBuf>, String> {
    if rel.is_empty() {
        return Err("empty relative path".into());
    }
    let p = std::path::Path::new(rel);
    if p.is_absolute()
        || !p
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return Err(format!("invalid relative path: {rel}"));
    }
    let joined = root.join(p);
    match std::fs::canonicalize(&joined) {
        Ok(canon) => {
            if canon.starts_with(root) {
                Ok(Some(canon))
            } else {
                Err(format!("path escapes repo root: {rel}"))
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("canonicalize {rel}: {e}")),
    }
}

fn npc_strong_type_max_hp(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    if vector.get("id").and_then(Value::as_str) == Some("data-audit-all-strong-type-npcs")
        && inputs.get("sourceFiles").is_some()
    {
        use l2_skills_core::skill_rules::{resolve_rule, StatValue};
        use l2_skills_core::skill_rules_data::RULES;
        use std::collections::{BTreeMap, BTreeSet};

        let Some(root) = d3_repo_root() else {
            return Outcome::Unsupported("npc.strong_type_max_hp: repo root unavailable".into());
        };
        let req_path = |rel: &str| -> Result<std::path::PathBuf, String> {
            match d3_resolve_repo_path(&root, rel)? {
                Some(p) => Ok(p),
                None => Err(format!("missing {rel}")),
            }
        };
        let skills_dir = match req_path("data/Npcs/Skills") {
            Ok(p) => p,
            Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
        };
        let npcs_dir = match req_path("data/Npcs") {
            Ok(p) => p,
            Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
        };
        let qn_path = match req_path("data/Pets/c4-quest-npcs.json") {
            Ok(p) => p,
            Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
        };

        // Derive passive maxHpMul and passive maxHpAdd skill ids strictly from RULES.
        let mut strong_skill_ids_set = BTreeSet::<i32>::new();
        let mut max_hp_add_skill_ids = BTreeSet::<i32>::new();
        for entry in RULES {
            let sem = resolve_rule(entry.skill_id, 1, "", 0.0, 0.0, false, 0.0);
            if sem.skill_type == "passive" {
                if sem
                    .stats
                    .iter()
                    .find(|(k, _)| k == "maxHpMul")
                    .is_some_and(|(_, v)| matches!(v, StatValue::Num(n) if n.is_finite() && *n != 1.0))
                {
                    strong_skill_ids_set.insert(entry.skill_id);
                }
                if sem
                    .stats
                    .iter()
                    .find(|(k, _)| k == "maxHpAdd")
                    .is_some_and(|(_, v)| matches!(v, StatValue::Num(n) if n.is_finite() && *n != 0.0))
                {
                    max_hp_add_skill_ids.insert(entry.skill_id);
                }
            }
        }
        let read_json = |path: &std::path::Path| -> Result<Value, String> {
            let raw = std::fs::read_to_string(path)
                .map_err(|e| format!("read {}: {e}", path.display()))?;
            serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))
        };

        // Optional grand boss overlay (matches data_loader.rs epic_ids/skillRows/npcs).
        let gb_val = match d3_resolve_repo_path(&root, "data/RaidBoss/c4_grand_bosses.json") {
            Ok(Some(p)) => match read_json(&p) {
                Ok(v) => Some(v),
                Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
            },
            Ok(None) => None,
            Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
        };
        let mut epic_ids = BTreeSet::<i64>::new();
        if let Some(ref gb) = gb_val {
            if let Some(rows) = gb.get("npcs").and_then(Value::as_array) {
                for r in rows {
                    if let Some(nid) = i(r, "selfId") {
                        epic_ids.insert(nid);
                    } else {
                        return Outcome::Unsupported("npc.strong_type_max_hp: grand boss row missing selfId".into());
                    }
                }
            } else if gb.get("npcs").is_some() {
                return Outcome::Unsupported("npc.strong_type_max_hp: grand boss npcs not array".into());
            }
        }

        // 1. Scan skill bindings in data/Npcs/Skills/*.json + c4-quest-npcs.json#skills + grand boss skillRows.
        // Honor row["level"] (default 1, integer >= 1) and deduplicate (npcId, skillId, level).
        let mut bindings = 0i64;
        let mut passive_add_bindings = 0i64;
        let mut seen_bindings = BTreeSet::<(i64, i32, i32)>::new();
        let mut catalog_npcs = BTreeSet::<i64>::new();
        let mut quest_npcs = BTreeSet::<i64>::new();
        let mut by_npc = BTreeMap::<i64, Vec<(i32, f64)>>::new();
        let mut strong_skill_muls = BTreeMap::<i32, f64>::new();
        for &sid in &strong_skill_ids_set {
            let sem = resolve_rule(sid, 1, "", 0.0, 0.0, false, 0.0);
            if let Some(StatValue::Num(m)) = sem.stats.iter().find(|(k, _)| k == "maxHpMul").map(|(_, v)| v) {
                if m.is_finite() && *m != 1.0 {
                    strong_skill_muls.insert(sid, *m);
                }
            }
        }
        let mut scan_skill_rows = |rows: &[Value], is_quest: bool, skip_epics: bool| -> Result<(), String> {
            for r in rows {
                let (Some(npc_id), Some(skill_id)) = (i(r, "npcId"), i(r, "skillId")) else {
                    return Err("skill row missing npcId/skillId".into());
                };
                if skip_epics && epic_ids.contains(&npc_id) {
                    continue;
                }
                let Ok(sid) = i32::try_from(skill_id) else {
                    return Err("skillId overflow".into());
                };
                let level = match r.get("level") {
                    None => 1i32,
                    Some(v) => v
                        .as_i64()
                        .and_then(|n| i32::try_from(n).ok())
                        .filter(|&n| n >= 1)
                        .ok_or_else(|| "skill row has invalid level".to_string())?,
                };
                if !seen_bindings.insert((npc_id, sid, level)) {
                    continue;
                }
                if max_hp_add_skill_ids.contains(&sid) {
                    passive_add_bindings += 1;
                }
                if strong_skill_ids_set.contains(&sid) {
                    let sem = resolve_rule(sid, level, "", 0.0, 0.0, false, 0.0);
                    let Some(StatValue::Num(mul)) = sem
                        .stats
                        .iter()
                        .find(|(k, _)| k == "maxHpMul")
                        .map(|(_, v)| v)
                        .filter(|v| matches!(v, StatValue::Num(n) if n.is_finite() && *n != 1.0))
                    else {
                        return Err(format!("missing finite maxHpMul for skill {sid} level {level}"));
                    };
                    bindings += 1;
                    if is_quest {
                        quest_npcs.insert(npc_id);
                    } else {
                        catalog_npcs.insert(npc_id);
                    }
                    by_npc.entry(npc_id).or_default().push((sid, *mul));
                }
            }
            Ok(())
        };

        let Ok(skill_entries) = std::fs::read_dir(&skills_dir) else {
            return Outcome::Unsupported("npc.strong_type_max_hp: read_dir Skills failed".into());
        };
        let mut skill_files = Vec::new();
        for entry_res in skill_entries {
            let Ok(entry) = entry_res else {
                return Outcome::Unsupported("npc.strong_type_max_hp: read_dir entry error".into());
            };
            let p = entry.path();
            if p.is_file() && p.extension().and_then(|s| s.to_str()) == Some("json") {
                skill_files.push(p);
            }
        }
        skill_files.sort();
        for p in skill_files {
            let Ok(cp) = std::fs::canonicalize(&p) else {
                return Outcome::Unsupported(format!("npc.strong_type_max_hp: canonicalize {}", p.display()));
            };
            if !cp.starts_with(&skills_dir) {
                return Outcome::Unsupported(format!("npc.strong_type_max_hp: escaped path {}", p.display()));
            }
            let val = match read_json(&cp) {
                Ok(v) => v,
                Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
            };
            let rows = if let Some(a) = val.as_array() {
                a
            } else if let Some(a) = val.get("rows").and_then(Value::as_array) {
                a
            } else {
                continue;
            };
            if !rows.is_empty() && rows[0].get("npcId").is_none() {
                // Template catalog JSON (e.g. active.json / *_templates.json) without npcId bindings.
                continue;
            }
            if let Err(e) = scan_skill_rows(rows, false, true) {
                return Outcome::Unsupported(format!("npc.strong_type_max_hp: {}: {e}", cp.display()));
            }
        }
        let qn_val = match read_json(&qn_path) {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
        };
        let Some(qn_skills) = qn_val.get("skills").and_then(Value::as_array) else {
            return Outcome::Unsupported("npc.strong_type_max_hp: missing c4-quest-npcs skills".into());
        };
        if let Err(e) = scan_skill_rows(qn_skills, true, false) {
            return Outcome::Unsupported(format!("npc.strong_type_max_hp: c4-quest-npcs skills: {e}"));
        }
        if let Some(ref gb) = gb_val {
            if let Some(rows) = gb.get("skillRows").and_then(Value::as_array) {
                if let Err(e) = scan_skill_rows(rows, false, false) {
                    return Outcome::Unsupported(format!("npc.strong_type_max_hp: grand boss skillRows: {e}"));
                }
            } else if gb.get("skillRows").is_some() {
                return Outcome::Unsupported("npc.strong_type_max_hp: grand boss skillRows not array".into());
            }
        }

        // 2. Load base maxHp following canonical l2-server data_loader.rs order & first-write-wins semantics.
        let mut base_hp_map = BTreeMap::<i64, f64>::new();
        let record_npcs = |map: &mut BTreeMap<i64, f64>, rows: &[Value], skip_ids: Option<&BTreeSet<i64>>, skip_135: bool| -> Result<(), String> {
            for r in rows {
                let Some(nid) = i(r, "selfId").or_else(|| i(r, "id")) else {
                    return Err("npc row missing selfId/id".into());
                };
                if skip_135 && nid == 135 {
                    continue;
                }
                if skip_ids.is_some_and(|s| s.contains(&nid)) {
                    continue;
                }
                let hp_val = r
                    .get("vitals")
                    .and_then(|v| v.get("maxHp"))
                    .or_else(|| r.get("maxHp"))
                    .or_else(|| r.get("stats").and_then(|v| v.get("maxHp")));
                let Some(hp_v) = hp_val else {
                    continue;
                };
                let Some(hp) = as_f64(hp_v).filter(|n| n.is_finite()) else {
                    return Err(format!("npc {nid} invalid/non-finite maxHp"));
                };
                map.entry(nid).or_insert(hp);
            }
            Ok(())
        };
        let load_npc_array = |rel: &str, path: &std::path::Path| -> Result<Vec<Value>, String> {
            let val = read_json(path)?;
            val.as_array()
                .cloned()
                .ok_or_else(|| format!("{rel} is not an array"))
        };

        let legacy_rows = match d3_resolve_repo_path(&root, "data/Npcs/c4_legacy_monsters.json") {
            Ok(Some(lp)) => match load_npc_array("data/Npcs/c4_legacy_monsters.json", &lp) {
                Ok(a) => a,
                Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
            },
            Ok(None) => Vec::new(),
            Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
        };
        let mut legacy_ids = BTreeSet::<i64>::new();
        for r in &legacy_rows {
            let Some(nid) = i(r, "selfId").or_else(|| i(r, "id")) else {
                return Outcome::Unsupported("npc.strong_type_max_hp: legacy row missing selfId/id".into());
            };
            legacy_ids.insert(nid);
        }

        for head_name in [
            "c4_christmas.json",
            "c4_heine.json",
            "c4_goddard_rune.json",
            "c4_symbol_makers.json",
        ] {
            let rel = format!("data/Npcs/{head_name}");
            match d3_resolve_repo_path(&root, &rel) {
                Ok(Some(p)) => match load_npc_array(&rel, &p) {
                    Ok(arr) => {
                        if let Err(e) = record_npcs(&mut base_hp_map, &arr, None, false) {
                            return Outcome::Unsupported(format!("npc.strong_type_max_hp: {rel}: {e}"));
                        }
                    }
                    Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
                },
                Ok(None) => {}
                Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
            }
        }
        let Some(qn_npcs) = qn_val.get("npcs").and_then(Value::as_array) else {
            return Outcome::Unsupported("npc.strong_type_max_hp: c4-quest-npcs missing npcs array".into());
        };
        if let Err(e) = record_npcs(&mut base_hp_map, qn_npcs, None, false) {
            return Outcome::Unsupported(format!("npc.strong_type_max_hp: c4-quest-npcs npcs: {e}"));
        }
        match d3_resolve_repo_path(&root, "data/Npcs/npcs.json") {
            Ok(Some(npcs_base)) => match load_npc_array("data/Npcs/npcs.json", &npcs_base) {
                Ok(arr) => {
                    if let Err(e) = record_npcs(&mut base_hp_map, &arr, Some(&legacy_ids), true) {
                        return Outcome::Unsupported(format!("npc.strong_type_max_hp: npcs.json: {e}"));
                    }
                }
                Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
            },
            Ok(None) => {}
            Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
        }
        if !legacy_rows.is_empty() {
            if let Err(e) = record_npcs(&mut base_hp_map, &legacy_rows, None, false) {
                return Outcome::Unsupported(format!("npc.strong_type_max_hp: legacy: {e}"));
            }
        }
        match d3_resolve_repo_path(&root, "data/Npcs/summons.json") {
            Ok(Some(sp)) => match load_npc_array("data/Npcs/summons.json", &sp) {
                Ok(arr) => {
                    if let Err(e) = record_npcs(&mut base_hp_map, &arr, None, false) {
                        return Outcome::Unsupported(format!("npc.strong_type_max_hp: summons.json: {e}"));
                    }
                }
                Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
            },
            Ok(None) => {}
            Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
        }
        let Ok(npc_entries) = std::fs::read_dir(&npcs_dir) else {
            return Outcome::Unsupported("npc.strong_type_max_hp: read_dir Npcs failed".into());
        };
        let mut extra_c4 = Vec::new();
        for entry_res in npc_entries {
            let Ok(entry) = entry_res else {
                return Outcome::Unsupported("npc.strong_type_max_hp: read_dir Npcs entry error".into());
            };
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let Some(fname) = p.file_name().and_then(|s| s.to_str()) else { continue };
            if !fname.starts_with("c4_") || !fname.ends_with(".json") {
                continue;
            }
            if matches!(
                fname,
                "c4_christmas.json"
                    | "c4_heine.json"
                    | "c4_goddard_rune.json"
                    | "c4_symbol_makers.json"
                    | "c4_legacy_monsters.json"
                    | "c4_mobius_monsters.json"
                    | "c4_heine_shops.json"
                    | "c4_goddard_rune_shops.json"
                    | "c4_goddard_rune_source.json"
            ) {
                continue;
            }
            extra_c4.push(p);
        }
        extra_c4.sort();
        for p in extra_c4 {
            let Ok(cp) = std::fs::canonicalize(&p) else {
                return Outcome::Unsupported(format!("npc.strong_type_max_hp: canonicalize {}", p.display()));
            };
            if !cp.starts_with(&npcs_dir) {
                return Outcome::Unsupported(format!("npc.strong_type_max_hp: escaped path {}", p.display()));
            }
            let rel = cp.display().to_string();
            match load_npc_array(&rel, &cp) {
                Ok(arr) => {
                    if let Err(e) = record_npcs(&mut base_hp_map, &arr, None, false) {
                        return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}"));
                    }
                }
                Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
            }
        }
        for tail_name in ["c4_mobius_monsters.json", "clan_halls.json"] {
            let rel = format!("data/Npcs/{tail_name}");
            match d3_resolve_repo_path(&root, &rel) {
                Ok(Some(tp)) => match load_npc_array(&rel, &tp) {
                    Ok(arr) => {
                        if let Err(e) = record_npcs(&mut base_hp_map, &arr, None, false) {
                            return Outcome::Unsupported(format!("npc.strong_type_max_hp: {rel}: {e}"));
                        }
                    }
                    Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
                },
                Ok(None) => {}
                Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp: {e}")),
            }
        }
        // Apply grand boss overlay replacement matching data_loader.rs::apply_grand_boss_npc_overlay.
        if let Some(ref gb) = gb_val {
            if let Some(rows) = gb.get("npcs").and_then(Value::as_array) {
                for &id in &epic_ids {
                    base_hp_map.remove(&id);
                }
                if let Err(e) = record_npcs(&mut base_hp_map, rows, None, false) {
                    return Outcome::Unsupported(format!("npc.strong_type_max_hp: grand boss npcs: {e}"));
                }
            }
        }

        let mut skill_muls_json = serde_json::Map::new();
        for (&sid, &m) in &strong_skill_muls {
            let Some(v) = d3_norm_num(m) else {
                return Outcome::Unsupported(format!("npc.strong_type_max_hp: non-finite mul for {sid}"));
            };
            skill_muls_json.insert(sid.to_string(), v);
        }
        let mut mul_dist = serde_json::Map::new();
        let mut base_by_npc = serde_json::Map::new();
        let mut mul_by_npc = serde_json::Map::new();
        let mut eff_by_npc = serde_json::Map::new();
        let mut multi_skill_count = 0i64;
        for (&nid, list) in &by_npc {
            if list.len() > 1 {
                multi_skill_count += 1;
            }
            let mut combined_mul = 1.0;
            for &(_, m) in list {
                combined_mul *= m;
            }
            let Some(dk) = d3_key_fmt(combined_mul) else {
                return Outcome::Unsupported(format!("npc.strong_type_max_hp: non-finite mul for npc {nid}"));
            };
            let prev = mul_dist.get(&dk).and_then(Value::as_i64).unwrap_or(0);
            mul_dist.insert(dk, serde_json::json!(prev + 1));
            let Some(&base_hp) = base_hp_map.get(&nid) else {
                return Outcome::Unsupported(format!("npc.strong_type_max_hp: missing base maxHp for npc {nid}"));
            };
            let eff_hp = cold_js_round(base_hp * combined_mul).max(1.0);
            let (Some(bv), Some(mv), Some(ev)) = (
                d3_norm_num(base_hp),
                d3_norm_num(combined_mul),
                d3_norm_num(eff_hp),
            ) else {
                return Outcome::Unsupported(format!("npc.strong_type_max_hp: non-finite hp for npc {nid}"));
            };
            base_by_npc.insert(nid.to_string(), bv);
            mul_by_npc.insert(nid.to_string(), mv);
            eff_by_npc.insert(nid.to_string(), ev);
        }
        let strong_skill_ids: Vec<i32> = strong_skill_muls.keys().copied().collect();
        let add_skill_ids: Vec<i32> = max_hp_add_skill_ids.into_iter().collect();
        let actual = serde_json::json!({
            "strongNpcCount": by_npc.len(),
            "catalogStrongNpcCount": catalog_npcs.len(),
            "questStrongNpcCount": quest_npcs.len(),
            "strongTypeSkillIds": strong_skill_ids,
            "skillMultipliers": skill_muls_json,
            "multiplierDistribution": mul_dist,
            "strongTypeBindingRowCount": bindings,
            "multiSkillNpcCount": multi_skill_count,
            "maxHpAddSkillIds": add_skill_ids,
            "passiveMaxHpAddBindingCount": passive_add_bindings,
            "baseMaxHpByNpc": base_by_npc,
            "maxHpMulByNpc": mul_by_npc,
            "effectiveMaxHpByNpc": eff_by_npc,
        });
        let mut diffs = Vec::new();
        d3_exact_cmp("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    let Some(base) = opt_f(inputs, "baseMaxHp") else {
        return Outcome::Unsupported("npc.strong_type_max_hp: data-audit vector (no baseMaxHp)".into());
    };
    let mul = f_or(inputs, "maxHpMul", 1.0);
    let add = f_or(inputs, "maxHpAdd", 0.0);
    let product = base * mul + add;
    let effective = cold_js_round(product).max(1.0);
    let mut diffs = Vec::new();
    compare_f(exp, "product", product, &mut diffs);
    compare_f(exp, "effectiveMaxHp", effective, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// crit.physical_skill
// ---------------------------------------------------------------------------

fn crit_physical_skill(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    if vector.get("id").and_then(Value::as_str) == Some("data-audit-base-crit-rate-skills")
        && s(inputs, "source").is_some_and(|src| src.starts_with("crates/l2-skills-core/src/skill_rules_data.rs"))
    {
        use l2_skills_core::skill_rules::resolve_rule;
        use l2_skills_core::skill_rules_data::RULES;
        let Some(root) = d3_repo_root() else {
            return Outcome::Unsupported("crit.physical_skill: repo root unavailable".into());
        };
        let active_path = match d3_resolve_repo_path(&root, "data/Skills/Active/active.json") {
            Ok(Some(p)) => p,
            Ok(None) => return Outcome::Unsupported("crit.physical_skill: active.json unavailable".into()),
            Err(e) => return Outcome::Unsupported(format!("crit.physical_skill: {e}")),
        };
        let raw = match std::fs::read_to_string(&active_path) {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("crit.physical_skill: read active.json: {e}")),
        };
        let val: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("crit.physical_skill: parse active.json: {e}")),
        };
        let Some(rows) = val.as_array() else {
            return Outcome::Unsupported("crit.physical_skill: active.json not array".into());
        };
        let mut names = std::collections::BTreeMap::<i32, String>::new();
        for row in rows {
            let Some(sid) = i(row, "selfId").and_then(|v| i32::try_from(v).ok()) else {
                return Outcome::Unsupported("crit.physical_skill: active row missing selfId".into());
            };
            let Some(name) = row
                .get("template")
                .and_then(|t| t.get("name"))
                .and_then(Value::as_str)
            else {
                return Outcome::Unsupported(format!("crit.physical_skill: skill {sid} missing template.name"));
            };
            names.entry(sid).or_insert_with(|| name.to_string());
        }
        let mut skill_rows: Vec<(i32, String, Value, String)> = Vec::new();
        let mut blow_count = 0i64;
        for entry in RULES {
            let sem = resolve_rule(entry.skill_id, 1, "", 0.0, 0.0, false, 0.0);
            let Some(bcr) = sem.base_crit_rate.filter(|r| r.is_finite() && *r > 0.0) else {
                continue;
            };
            if sem.skill_type == "blow" {
                blow_count += 1;
            }
            let Some(name) = names.get(&entry.skill_id) else {
                return Outcome::Unsupported(format!(
                    "crit.physical_skill: missing name for skill {}",
                    entry.skill_id
                ));
            };
            let Some(bcr_json) = d3_norm_num(bcr) else {
                return Outcome::Unsupported(format!(
                    "crit.physical_skill: non-finite baseCritRate for skill {}",
                    entry.skill_id
                ));
            };
            skill_rows.push((entry.skill_id, name.clone(), bcr_json, sem.skill_type.to_string()));
        }
        skill_rows.sort_by_key(|(id, _, _, _)| *id);
        let skills: Vec<Value> = skill_rows
            .into_iter()
            .map(|(skill_id, name, base_crit_rate, skill_type)| {
                serde_json::json!({
                    "skillId": skill_id,
                    "name": name,
                    "baseCritRate": base_crit_rate,
                    "skillType": skill_type,
                })
            })
            .collect();
        let actual = serde_json::json!({
            "skillCount": skills.len(),
            "skills": skills,
            "blowSkillCountWithBaseCritRate": blow_count,
        });
        if exp.as_object().is_none_or(|m| m.is_empty()) {
            return Outcome::Unsupported("crit.physical_skill: empty expected".into());
        }
        let mut diffs = Vec::new();
        d3_exact_cmp("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    let Some(base_rate) = opt_f(inputs, "baseCritRate") else {
        return Outcome::Unsupported("crit.physical_skill: data-audit vector (no baseCritRate)".into());
    };
    let Some(str_stat) = opt_f(inputs, "str") else {
        return Outcome::Unsupported("crit.physical_skill: missing str".into());
    };
    let rate = physical_skill_crit_rate(base_rate, str_stat);
    let mut diffs = Vec::new();
    if let Some(p_atk) = opt_f(inputs, "pAtk") {
        // Physical skill crit damage: roll the skill crit rate; the base hit is the
        // non-critical melee/blow formula and a crit doubles the rounded damage.
        let p_atk_rnd = f_or(inputs, "pAtkRnd", 0.0);
        let p_def = f_or(inputs, "pDef", 0.0);
        let power = f_or(inputs, "power", 0.0);
        let crit_mul = f_or(inputs, "critDamageMul", 1.0);
        let crit_add = f_or(inputs, "critDamageAdd", 0.0);
        let spread_roll = f_or(inputs, "spreadRoll", 0.0);
        let crit_roll = f_or(inputs, "critRoll", 1.0);
        let blow = b_or(inputs, "blow", false);
        let critical = roll_physical_skill_crit(base_rate, str_stat, crit_roll);
        let raw = if blow {
            calc_blow_damage(p_atk, p_atk_rnd, p_def, power, false, crit_mul, crit_add, spread_roll)
        } else {
            calc_melee_damage(p_atk, p_atk_rnd, p_def, false, false, power, crit_mul, crit_add, spread_roll)
        };
        let mut damage = js_round(raw);
        if critical {
            damage *= 2.0;
        }
        compare_f(exp, "damage", damage, &mut diffs);
        compare_b(exp, "critical", critical, &mut diffs);
        compare_f(exp, "skillCritRate", rate, &mut diffs);
    } else if let Some(roll) = opt_f(inputs, "roll") {
        let critical = roll_physical_skill_crit(base_rate, str_stat, roll);
        compare_f(exp, "ratePerMille", rate, &mut diffs);
        compare_b(exp, "critical", critical, &mut diffs);
    } else {
        compare_f(exp, "ratePerMille", rate, &mut diffs);
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// damage.reflection / effect.damage_reflection
// ---------------------------------------------------------------------------

fn compare_reflection(exp: &Value, damage: f64, percent: f64, max_hp: f64, bow: bool, diffs: &mut Vec<String>) {
    let raw_dmg = damage.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32;
    let (out_damage, raw_reflected) =
        l2_hot_combat_core::c4_additive_melee_reflection(raw_dmg, percent, bow);
    let max_cap = max_hp.max(0.0).min(f64::from(i32::MAX)) as i32;
    let reflected = raw_reflected.min(max_cap);
    compare_f(exp, "outDamage", f64::from(out_damage), diffs);
    compare_f(exp, "reflected", f64::from(reflected), diffs);
}

fn damage_reflection(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let Some(damage) = opt_f(inputs, "damage") else {
        return Outcome::Unsupported("damage.reflection: missing damage".into());
    };
    let mut diffs = Vec::new();
    compare_reflection(
        exp,
        damage,
        f_or(inputs, "percent", 0.0),
        f_or(inputs, "maxHp", 0.0),
        b_or(inputs, "bow", false),
        &mut diffs,
    );
    finish(diffs)
}

fn effect_damage_reflection(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    if let Some(damage) = opt_f(inputs, "damage") {
        let mut diffs = Vec::new();
        compare_reflection(
            exp,
            damage,
            f_or(inputs, "percent", 0.0),
            f_or(inputs, "maxHp", 0.0),
            b_or(inputs, "bow", false),
            &mut diffs,
        );
        return finish(diffs);
    }
    if exp.get("reflectsSkill").is_some() {
        let chance = f_or(inputs, "chance", 0.0);
        let roll = f_or(inputs, "roll", 1.0);
        let mut diffs = Vec::new();
        let reflects = c4_skill_reflect_applies_bucket(true, 1, 0.0, chance, 0.0, roll * 100.0);
        compare_b(exp, "reflectsSkill", reflects, &mut diffs);
        return finish(diffs);
    }
    if s(inputs, "audit") == Some("reflect stat entries") {
        use l2_items_core::equipment_skills_data::SKILLS as EQUIP_SKILLS;
        let float_matches = |want: f64, actual: f64| {
            let mut tmp = Vec::new();
            crate::cmp_f("v", want, actual, &mut tmp);
            tmp.is_empty()
        };
        let armor_3551 = resolve_armor_set_skill(3551)
            .and_then(|sk| sk.stats.iter().find(|kv| kv.key == "reflectDam").map(|kv| kv.val));
        let reflect_skill_entries = EQUIP_SKILLS
            .iter()
            .filter(|sk| {
                sk.levels.iter().any(|lv| {
                    lv.stats
                        .iter()
                        .any(|kv| kv.key == "reflectSkillPhysic" || kv.key == "reflectSkillMagic")
                })
            })
            .count();
        let inf_dam_vals: Vec<f64> = EQUIP_SKILLS
            .iter()
            .filter(|sk| sk.name.contains("Infinity"))
            .flat_map(|sk| sk.levels.iter())
            .flat_map(|lv| lv.stats.iter())
            .filter(|kv| kv.key == "reflectDam")
            .map(|kv| kv.val)
            .collect();
        let inf_skill_vals: Vec<f64> = EQUIP_SKILLS
            .iter()
            .filter(|sk| sk.name.contains("Infinity"))
            .flat_map(|sk| sk.levels.iter())
            .flat_map(|lv| lv.stats.iter())
            .filter(|kv| kv.key == "reflectSkillPhysic" || kv.key == "reflectSkillMagic")
            .map(|kv| kv.val)
            .collect();
        let mut diffs = Vec::new();
        let mut checked = 0usize;
        if let Some(want) = opt_f(exp, "armorSet3551ReflectDam") {
            match armor_3551 {
                Some(actual) => crate::cmp_f("armorSet3551ReflectDam", want, actual, &mut diffs),
                None => diffs.push(format!(
                    "armorSet3551ReflectDam: expected {want}, actual missing armor set 3551 reflectDam"
                )),
            }
            checked += 1;
        }
        if let Some(want) = opt_f(exp, "infinityReflectDam") {
            if inf_dam_vals.is_empty() || inf_dam_vals.iter().any(|&v| !float_matches(want, v)) {
                diffs.push(format!("infinityReflectDam: expected all {want}, actual {inf_dam_vals:?}"));
            }
            checked += 1;
        }
        if let Some(want) = opt_f(exp, "infinityReflectSkill") {
            if inf_skill_vals.is_empty() || inf_skill_vals.iter().any(|&v| !float_matches(want, v)) {
                diffs.push(format!("infinityReflectSkill: expected all {want}, actual {inf_skill_vals:?}"));
            }
            checked += 1;
        }
        if !diffs.is_empty() {
            return finish(diffs);
        }
        if let Some(want) = i(exp, "equipmentReflectSkillEntryCount") {
            cmp_i("equipmentReflectSkillEntryCount", want, reflect_skill_entries as i64, &mut diffs);
            checked += 1;
        }
        if let Some(want) = exp.get("raidBossExcluded").and_then(Value::as_bool) {
            let actual = !l2_hot_combat_core::skill_reflect_allowed(true)
                && l2_hot_combat_core::skill_reflect_allowed(false);
            cmp_b("raidBossExcluded", want, actual, &mut diffs);
            checked += 1;
        }
        if checked == 0 {
            return Outcome::Unsupported("effect.damage_reflection: no recognized numeric expected fields".into());
        }
        return finish(diffs);
    }
    Outcome::Unsupported("effect.damage_reflection: data-audit vector".into())
}

// ---------------------------------------------------------------------------
// effect.buff_slot_limits
// ---------------------------------------------------------------------------

fn effect_buff_slot_limits(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let mut diffs = Vec::new();
    if exp.get("mask").is_some() {
        let key = s(inputs, "key").unwrap_or("");
        let mask = abnormal_mask_for_key(key) as i64;
        compare_i(exp, "mask", mask, &mut diffs);
        return finish(diffs);
    }
    if let Some(audit) = exp.get("buffLimit") {
        let _ = audit;
        compare_i(exp, "buffLimit", BUFF_LIMIT as i64, &mut diffs);
        compare_i(exp, "debuffReservedSlots", DEBUFF_RESERVED_SLOTS as i64, &mut diffs);
        compare_i(exp, "selfPacketLimit", SELF_PACKET_LIMIT as i64, &mut diffs);
        compare_i(exp, "partyPacketLimit", PARTY_PACKET_LIMIT as i64, &mut diffs);
        return finish(diffs);
    }
    let Some(effects_v) = arr(inputs, "effects") else {
        return Outcome::Unsupported("effect.buff_slot_limits: unknown vector shape".into());
    };
    let mut keys: Vec<String> = Vec::with_capacity(effects_v.len());
    let mut families: Vec<Option<String>> = Vec::with_capacity(effects_v.len());
    for e in effects_v {
        keys.push(s(e, "key").unwrap_or("").to_string());
        let fam = s(e, "family").map(|x| x.to_string());
        families.push(match fam.as_deref() {
            Some("common") | None | Some("") => None,
            Some(_) => fam,
        });
    }
    let mut metas: Vec<EffectStackMeta<'_>> = Vec::with_capacity(effects_v.len());
    for (idx, e) in effects_v.iter().enumerate() {
        let debuff = b_or(e, "debuff", false);
        let item_passive = b_or(e, "itemPassive", false);
        let kind = if debuff {
            EffectKind::Debuff
        } else if item_passive {
            EffectKind::ItemPassive
        } else {
            EffectKind::Buff
        };
        metas.push(EffectStackMeta {
            key: &keys[idx],
            id: u(e, "id").unwrap_or(0) as u32,
            level: i(e, "level").unwrap_or(1) as i32,
            kind,
            toggle: b_or(e, "toggle", false),
            stack_family: families[idx].as_deref(),
            stack_order: f_or(e, "order", 0.0),
            sequence: u(e, "sequence").unwrap_or(idx as u64),
        });
    }
    let debuff_count = metas.iter().filter(|m| m.kind == EffectKind::Debuff).count();
    let allowed = BUFF_LIMIT.saturating_sub(debuff_count.saturating_sub(DEBUFF_RESERVED_SLOTS));
    let evicted = select_slot_evictions(&metas);
    let evicted_keys: Vec<String> = evicted.iter().map(|&idx| keys[idx].clone()).collect();
    let remaining = metas.len().saturating_sub(evicted.len());
    compare_i(exp, "allowed", allowed as i64, &mut diffs);
    compare_keys(exp, "evictedKeys", &evicted_keys, &mut diffs);
    compare_i(exp, "remainingCount", remaining as i64, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// effect.impairment_gates
// ---------------------------------------------------------------------------

fn effect_impairment_gates(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let Some(effects_v) = arr(inputs, "effects") else {
        return Outcome::Unsupported("effect.impairment_gates: missing effects".into());
    };
    let mut imp = EffectImpairments {
        fake_death: b_or(inputs, "fakeDeath", false),
        ..Default::default()
    };
    for e in effects_v {
        let key = s(e, "key").unwrap_or("");
        let category = s(e, "category").unwrap_or("");
        let debuff = b_or(e, "debuff", true);
        if debuff {
            imp.absorb_control(key, category);
        }
        if let Some(bool_stats) = obj(e, "boolStats") {
            for (k, v) in bool_stats {
                if let Some(value) = v.as_bool() {
                    imp.absorb_bool_stat(k, value);
                }
            }
        }
    }
    let mut diffs = Vec::new();
    if let Some(exp_imp) = exp.get("impairments") {
        compare_b(exp_imp, "disabled", imp.disabled, &mut diffs);
        compare_b(exp_imp, "afraid", imp.afraid, &mut diffs);
        compare_b(exp_imp, "confused", imp.confused, &mut diffs);
        compare_b(exp_imp, "rooted", imp.rooted, &mut diffs);
        compare_b(exp_imp, "silenced", imp.silenced, &mut diffs);
        compare_b(exp_imp, "physicalMuted", imp.physical_muted, &mut diffs);
        compare_b(exp_imp, "magicMuted", imp.magic_muted, &mut diffs);
        if exp_imp.get("slowed").and_then(Value::as_bool) == Some(true) {
            diffs.push("slowed: expected true, actual false (EffectImpairments has no slowed field)".into());
        }
    }
    compare_b(exp, "canAttack", can_attack(&imp), &mut diffs);
    compare_b(exp, "canMove", can_move(&imp), &mut diffs);
    compare_b(exp, "canCastPhysical", can_cast(&imp, false), &mut diffs);
    compare_b(exp, "canCastMagic", can_cast(&imp, true), &mut diffs);
    compare_b(exp, "canBasic", can_use_basic_action(&imp), &mut diffs);
    if !diffs.is_empty() {
        diffs.push(
            "note: runtime follows TON14/L2Solo#193 physical/magic mute split; model/oracle follow pre-cutover JS EffectRestrictions; physicalMute canAttack/canCast split and missing slowed field are NOT recorded in reference-divergences"
                .to_string(),
        );
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// effect.periodic_ticks
// ---------------------------------------------------------------------------

fn effect_periodic_ticks(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    if exp.get("taken").is_some() || exp.get("hpAfter").is_some() {
        let hp = f_or(inputs, "hp", 0.0);
        let damage = f_or(inputs, "damage", 0.0);
        let kills = b_or(inputs, "kills", false);
        let taken = dot_tick_damage(hp, damage, kills);
        let hp_after = hp - taken;
        let mut diffs = Vec::new();
        compare_f(exp, "taken", taken, &mut diffs);
        compare_f(exp, "hpAfter", hp_after, &mut diffs);
        return finish(diffs);
    }
    if let Some(kind_str) = inputs.get("kind").and_then(Value::as_str) {
        let kind = match kind_str {
            "dot" => l2_hot_combat_core::effects::PeriodicEffectKind::Dot,
            "hot" => l2_hot_combat_core::effects::PeriodicEffectKind::Hot,
            "manaDot" => l2_hot_combat_core::effects::PeriodicEffectKind::ManaDot,
            "manaHot" => l2_hot_combat_core::effects::PeriodicEffectKind::ManaHot,
            _ => return Outcome::Unsupported(format!("effect.periodic_ticks: unknown kind {kind_str}")),
        };
        if exp.get("ticksFired").is_none() && exp.get("hp").is_none() && exp.get("mp").is_none() {
            return Outcome::Unsupported(
                "effect.periodic_ticks: missing expected ticksFired/hp/mp".into(),
            );
        }
        let (Some(count), Some(interval_ms), Some(elapsed_ms), Some(amount)) = (
            inputs.get("count").and_then(as_i64).and_then(|v| u32::try_from(v).ok()),
            inputs.get("intervalMs").and_then(as_i64).and_then(|v| u64::try_from(v).ok()),
            inputs.get("elapsedMs").and_then(as_i64).and_then(|v| u64::try_from(v).ok()),
            inputs.get("amount").and_then(as_f64),
        ) else {
            return Outcome::Unsupported("effect.periodic_ticks: invalid schedule inputs".into());
        };
        let hp_in = f_or(inputs, "hp", 0.0);
        let max_hp = f_or(inputs, "maxHp", hp_in);
        let mp_in = f_or(inputs, "mp", 0.0);
        let max_mp = f_or(inputs, "maxMp", mp_in);
        let kills = b_or(inputs, "kills", false);
        let (cur, max_val) = match kind {
            l2_hot_combat_core::effects::PeriodicEffectKind::Dot
            | l2_hot_combat_core::effects::PeriodicEffectKind::Hot => (hp_in, max_hp),
            l2_hot_combat_core::effects::PeriodicEffectKind::ManaDot
            | l2_hot_combat_core::effects::PeriodicEffectKind::ManaHot => (mp_in, max_mp),
        };
        let (fired, final_val) = l2_hot_combat_core::effects::simulate_periodic_effect_schedule(
            kind,
            count,
            interval_ms,
            elapsed_ms,
            amount,
            cur,
            max_val,
            kills,
            dot_tick_damage,
        );
        let (actual_hp, actual_mp) = match kind {
            l2_hot_combat_core::effects::PeriodicEffectKind::Dot
            | l2_hot_combat_core::effects::PeriodicEffectKind::Hot => (final_val, mp_in),
            l2_hot_combat_core::effects::PeriodicEffectKind::ManaDot
            | l2_hot_combat_core::effects::PeriodicEffectKind::ManaHot => (hp_in, final_val),
        };
        let mut diffs = Vec::new();
        if let Some(v) = exp.get("ticksFired") {
            match as_i64(v) {
                Some(x) => cmp_i("ticksFired", x, i64::from(fired), &mut diffs),
                None => diffs.push(format!("ticksFired: expected int {v}")),
            }
        }
        if let Some(v) = exp.get("hp") {
            match as_f64(v) {
                Some(x) => cmp_f("hp", x, actual_hp, &mut diffs),
                None => diffs.push(format!("hp: expected number {v}")),
            }
        }
        if let Some(v) = exp.get("mp") {
            match as_f64(v) {
                Some(x) => cmp_f("mp", x, actual_mp, &mut diffs),
                None => diffs.push(format!("mp: expected number {v}")),
            }
        }
        return finish(diffs);
    }
    if inputs.get("audit").and_then(Value::as_str) == Some("Dot tick entries") {
        if exp.get("dotCount").is_none()
            && exp.get("hotCount").is_none()
            && exp.get("manadotCount").is_none()
            && exp.get("samples").is_none()
        {
            return Outcome::Unsupported(
                "effect.periodic_ticks: missing expected audit fields".into(),
            );
        }
        let summary = l2_skills_core::skill_rules::periodic_rule_summary();
        let mut diffs = Vec::new();
        if let Some(v) = exp.get("dotCount") {
            match as_i64(v) {
                Some(x) => cmp_i("dotCount", x, summary.dot_count as i64, &mut diffs),
                None => diffs.push(format!("dotCount: expected int {v}")),
            }
        }
        if let Some(v) = exp.get("hotCount") {
            match as_i64(v) {
                Some(x) => cmp_i("hotCount", x, summary.hot_count as i64, &mut diffs),
                None => diffs.push(format!("hotCount: expected int {v}")),
            }
        }
        if let Some(v) = exp.get("manadotCount") {
            match as_i64(v) {
                Some(x) => cmp_i("manadotCount", x, summary.manadot_count as i64, &mut diffs),
                None => diffs.push(format!("manadotCount: expected int {v}")),
            }
        }
        if let Some(samples) = exp.get("samples") {
            let Some(arr) = samples.as_array() else {
                diffs.push(format!("samples: expected array, got {samples}"));
                return finish(diffs);
            };
            for (idx, sample) in arr.iter().enumerate() {
                let Some(skill_id) = sample
                    .get("skillId")
                    .and_then(as_i64)
                    .and_then(|v| i32::try_from(v).ok())
                else {
                    diffs.push(format!("samples[{idx}].skillId: invalid"));
                    continue;
                };
                let Some(def) = l2_skills_core::skill_rules::periodic_tick_def(skill_id) else {
                    diffs.push(format!("samples[{idx}]: skill {skill_id} missing periodic rule"));
                    continue;
                };
                if let Some(v) = sample.get("count") {
                    match as_i64(v) {
                        Some(x) => cmp_i(&format!("samples[{idx}].count"), x, i64::from(def.count), &mut diffs),
                        None => diffs.push(format!("samples[{idx}].count: expected int {v}")),
                    }
                }
                if let Some(v) = sample.get("intervalMs") {
                    match as_i64(v) {
                        Some(x) => cmp_i(&format!("samples[{idx}].intervalMs"), x, i64::from(def.interval_ms), &mut diffs),
                        None => diffs.push(format!("samples[{idx}].intervalMs: expected int {v}")),
                    }
                }
                if let Some(v) = sample.get("amount") {
                    match v {
                        Value::Null => {
                            if def.amount.is_some() {
                                diffs.push(format!("samples[{idx}].amount: expected null, got {:?}", def.amount));
                            }
                        }
                        _ => match as_f64(v) {
                            Some(x) => match def.amount {
                                Some(act) => cmp_f(&format!("samples[{idx}].amount"), x, act, &mut diffs),
                                None => diffs.push(format!("samples[{idx}].amount: expected {x}, got null")),
                            },
                            None => diffs.push(format!("samples[{idx}].amount: expected number or null, got {v}")),
                        },
                    }
                }
                if let Some(abl) = sample.get("amountByLevel") {
                    let Some(abl_arr) = abl.as_array() else {
                        diffs.push(format!("samples[{idx}].amountByLevel: expected array"));
                        continue;
                    };
                    if abl_arr.len() != def.amount_by_level.len() {
                        diffs.push(format!(
                            "samples[{idx}].amountByLevel length: expected {}, actual {}",
                            abl_arr.len(),
                            def.amount_by_level.len()
                        ));
                    } else {
                        for (j, (ev, &av)) in abl_arr.iter().zip(def.amount_by_level.iter()).enumerate() {
                            match as_f64(ev) {
                                Some(x) => cmp_f(&format!("samples[{idx}].amountByLevel[{j}]"), x, av, &mut diffs),
                                None => diffs.push(format!("samples[{idx}].amountByLevel[{j}]: expected number {ev}")),
                            }
                        }
                    }
                }
            }
        }
        return finish(diffs);
    }
    Outcome::Unsupported("effect.periodic_ticks: unknown vector shape".into())
}

// ---------------------------------------------------------------------------
// effect.stack_displacement
// ---------------------------------------------------------------------------

fn effect_stack_displacement(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let Some(existing_v) = arr(inputs, "existing") else {
        if s(inputs, "audit") == Some("stack family order and HP_REGEN_UP ids") {
            let ids: Vec<Value> = HP_REGEN_UP_SKILL_IDS.iter().map(|id| json!(*id)).collect();
            let mut order_map = serde_json::Map::new();
            for (fam, stat) in STACK_FAMILY_ORDER_STATS {
                order_map.insert(fam.to_string(), Value::String(stat.to_string()));
            }
            let actual = json!({
                "hpRegenUpIds": ids,
                "familyOrder": order_map,
            });
            let mut diffs = Vec::new();
            cmp_value("out", exp, &actual, &mut diffs);
            return finish(diffs);
        }
        return Outcome::Unsupported("effect.stack_displacement: data-audit vector".into());
    };
    let Some(inc_v) = inputs.get("incoming") else {
        return Outcome::Unsupported("effect.stack_displacement: missing incoming".into());
    };
    let mut ex_keys: Vec<String> = Vec::with_capacity(existing_v.len());
    let mut ex_fams: Vec<Option<String>> = Vec::with_capacity(existing_v.len());
    for e in existing_v {
        ex_keys.push(s(e, "key").unwrap_or("").to_string());
        ex_fams.push(s(e, "family").map(|x| x.to_string()));
    }
    let mut existing: Vec<EffectStackMeta<'_>> = Vec::with_capacity(existing_v.len());
    for (idx, e) in existing_v.iter().enumerate() {
        let fam = ex_fams[idx].as_deref().filter(|x| *x != "common");
        let level = i(e, "level").unwrap_or(0) as i32;
        let order = resolve_effect_stack_order(opt_f(e, "order"), fam, &[], level);
        let debuff = b_or(e, "debuff", false);
        existing.push(EffectStackMeta {
            key: &ex_keys[idx],
            id: u(e, "id").unwrap_or(0) as u32,
            level,
            kind: if debuff { EffectKind::Debuff } else { EffectKind::Buff },
            toggle: b_or(e, "toggle", false),
            stack_family: fam,
            stack_order: order,
            sequence: u(e, "sequence").unwrap_or(idx as u64),
        });
    }
    let inc_key = s(inc_v, "key").unwrap_or("").to_string();
    let inc_fam_owned = s(inc_v, "family").map(|x| x.to_string());
    let inc_fam = inc_fam_owned.as_deref().filter(|x| *x != "common");
    let inc_level = i(inc_v, "level").unwrap_or(0) as i32;
    let inc_order = resolve_effect_stack_order(opt_f(inc_v, "order"), inc_fam, &[], inc_level);
    let inc_debuff = b_or(inc_v, "debuff", false);
    let incoming = EffectStackMeta {
        key: &inc_key,
        id: u(inc_v, "id").unwrap_or(0) as u32,
        level: inc_level,
        kind: if inc_debuff { EffectKind::Debuff } else { EffectKind::Buff },
        toggle: b_or(inc_v, "toggle", false),
        stack_family: inc_fam,
        stack_order: inc_order,
        sequence: u(inc_v, "sequence").unwrap_or(existing_v.len() as u64),
    };
    let displaced = check_effect_displacement(&existing, &incoming);
    let (blocked, removed_indices) = match displaced {
        None => (true, Vec::new()),
        Some(indices) => (false, indices),
    };
    let removed_keys: Vec<String> = removed_indices.iter().map(|&idx| ex_keys[idx].clone()).collect();
    let kept_keys: Vec<String> = (0..ex_keys.len())
        .filter(|idx| !removed_indices.contains(idx))
        .map(|idx| ex_keys[idx].clone())
        .collect();
    let mut diffs = Vec::new();
    compare_b(exp, "blocked", blocked, &mut diffs);
    compare_keys(exp, "removedKeys", &removed_keys, &mut diffs);
    compare_keys(exp, "keptKeys", &kept_keys, &mut diffs);
    if !diffs.is_empty() {
        let vector_id = vector.get("id").and_then(Value::as_str).unwrap_or("");
        let note = match vector_id {
            "stack-no-family-level-zero-fallback" => "note: reference/model expect replacement; check_effect_displacement blocks equal level-0 debuffs (no incoming level||1 / existing level||0 fallback)",
            "stack-no-family-multiple-same-key" => "note: model generalizes to max-level over all same-key entries; reference/runtime use first same-key entry; input unreachable in unique-key EffectStore; known model limit documented in PR body only (not in reference-divergences)",
            _ => "note: check_effect_displacement semantics differ from reference model",
        };
        diffs.push(note.to_string());
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// hit.blow_land
// ---------------------------------------------------------------------------

fn hit_blow_land(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    if let (Some(dex_factor), Some(blow_rate_factor), Some(blow_chance_param), Some(caster_blow_mult)) = (
        opt_f(inputs, "dexFactor"),
        opt_f(inputs, "blowRateFactor"),
        opt_f(inputs, "blowChanceParam"),
        opt_f(inputs, "casterBlowMult"),
    ) {
        let z_diff = f_or(inputs, "zDiff", 0.0);
        let behind = b_or(inputs, "behind", false);
        let front = b_or(inputs, "front", false);
        let chance = c4_blow_land_chance(
            dex_factor,
            blow_rate_factor,
            blow_chance_param,
            caster_blow_mult,
            z_diff,
            behind,
            front,
        );
        let mut diffs = Vec::new();
        compare_f(exp, "chance", chance, &mut diffs);
        if let Some(roll) = opt_f(inputs, "roll") {
            let lands = c4_blow_lands(
                dex_factor,
                blow_rate_factor,
                blow_chance_param,
                caster_blow_mult,
                z_diff,
                behind,
                front,
                roll,
            );
            compare_b(exp, "lands", lands, &mut diffs);
        }
        return finish(diffs);
    }
    let cond = u(inputs, "condition").unwrap_or(0) as u32;
    let dex = f_or(inputs, "dex", 20.0);
    let rate_mul = f_or(inputs, "rateMul", 1.0);
    let behind = b_or(inputs, "behind", false);
    let front = b_or(inputs, "front", false);
    let chance = blow_land_chance(cond, dex, rate_mul, behind, front);
    let mut diffs = Vec::new();
    compare_f(exp, "chance", chance, &mut diffs);
    if let Some(roll) = opt_f(inputs, "roll") {
        let rolls = [roll];
        let mut rng = SliceRng::new(&rolls, roll);
        let lands = blow_lands(cond, dex, rate_mul, behind, front, &mut rng);
        compare_b(exp, "lands", lands, &mut diffs);
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// hit.effect_land
// ---------------------------------------------------------------------------

fn hit_effect_land(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let effect = s(inputs, "effect").unwrap_or("");
    let trait_name = s(inputs, "trait").unwrap_or("");
    let effect_trait = s(inputs, "effectTrait").unwrap_or(trait_name);
    let mut diffs = Vec::new();
    if exp.get("resistStatCode").is_some() {
        let code = debuff_resist_stat_code(effect_trait, effect) as i64;
        compare_i(exp, "resistStatCode", code, &mut diffs);
        return finish(diffs);
    }
    let Some(base_chance) = opt_f(inputs, "baseChance") else {
        return Outcome::Unsupported("hit.effect_land: missing baseChance".into());
    };
    let level_depend = resolve_effect_level_depend(
        opt_f(inputs, "levelDepend"),
        effect,
        effect_trait,
        trait_name,
    );
    let target_base_stat = opt_f(inputs, "targetBaseStat");
    let c4_resist_code = debuff_resist_stat_code(effect_trait, effect);
    // effect_land_chance takes the HitRules world-data RESIST_STAT_* codes.
    let resist_stat_code = match c4_resist_code {
        STAT_CON => RESIST_STAT_CON,
        STAT_MEN => RESIST_STAT_MEN,
        STAT_WIT => RESIST_STAT_WIT,
        _ => RESIST_STAT_NONE,
    };
    let chance = effect_land_chance(
        base_chance,
        b_or(inputs, "magic", false),
        f_or(inputs, "mAtk", 0.0),
        f_or(inputs, "mDef", 0.0),
        b_or(inputs, "soulshot", false),
        b_or(inputs, "spiritshot", false),
        b_or(inputs, "blessedSpiritshot", false),
        f_or(inputs, "attackerLevel", 0.0),
        f_or(inputs, "targetLevel", 0.0),
        f_or(inputs, "magicLevel", 0.0),
        level_depend,
        f_or(inputs, "resistModifier", 1.0),
        resist_stat_code,
        target_base_stat,
    );
    compare_f(exp, "chance", chance, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// magic.resist_outcome / magic.success_rate
// ---------------------------------------------------------------------------

fn magic_resist_outcome_adapter(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let mut diffs = Vec::new();
    if let Some(outcome) = s(inputs, "outcome") {
        let damage = i(inputs, "damage").unwrap_or(0) as f64;
        let code = match outcome {
            "full" => 0,
            "half" => 1,
            "resisted" => 2,
            _ => return Outcome::Unsupported("magic.resist_outcome: unknown damage outcome".into()),
        };
        let magic_crit = b_or(inputs, "magicCritical", false);
        let actual = c4_magic_outcome_damage(damage, code, magic_crit);
        compare_i(exp, "damage", actual, &mut diffs);
        return finish(diffs);
    }
    let raw = if inputs.get("skillMagicLevel").is_some()
        || inputs.get("casterWitFactor").is_some()
        || inputs.get("targetWitFactor").is_some()
    {
        c4_magic_outcome(
            f_or(inputs, "targetLevel", 0.0),
            f_or(inputs, "skillMagicLevel", 0.0),
            f_or(inputs, "targetWitFactor", 1.0),
            f_or(inputs, "casterWitFactor", 1.0),
            i(inputs, "casterState").unwrap_or(0) as i32,
            f_or(inputs, "roll1", 0.5),
            f_or(inputs, "roll2", 0.5),
        )
    } else {
        magic_resist_outcome(
            f_or(inputs, "attackerLevel", 0.0),
            f_or(inputs, "targetLevel", 0.0),
            f_or(inputs, "magicLevel", 0.0),
            f_or(inputs, "levelDepend", 0.0),
            f_or(inputs, "roll1", 0.5),
            f_or(inputs, "roll2", 0.5),
        )
    };
    let name = match raw {
        MAGIC_OUTCOME_FULL => "full",
        MAGIC_OUTCOME_HALF => "half",
        MAGIC_OUTCOME_RESISTED => "resisted",
        _ => return Outcome::Unsupported("magic.resist_outcome: unexpected outcome code".into()),
    };
    compare_s(exp, "outcome", name, &mut diffs);
    finish(diffs)
}

fn magic_success_rate(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let attacker = f_or(inputs, "attackerLevel", 0.0);
    let target = f_or(inputs, "targetLevel", 0.0);
    let magic_level = f_or(inputs, "magicLevel", 0.0);
    let level_depend = f_or(inputs, "levelDepend", 0.0);
    let mut diffs = Vec::new();
    if exp.get("threshold").is_some() {
        let threshold = spoil_magic_failure_threshold(attacker, target, magic_level);
        compare_f(exp, "threshold", threshold, &mut diffs);
        return finish(diffs);
    }
    let chance = calc_magic_success_rate(attacker, target, magic_level, level_depend);
    compare_f(exp, "chance", chance, &mut diffs);
    if let Some(roll) = opt_f(inputs, "roll") {
        let rolls = [roll];
        let mut rng = SliceRng::new(&rolls, roll);
        let success = magic_level_lands(attacker, target, magic_level, level_depend, &mut rng);
        compare_b(exp, "success", success, &mut diffs);
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// regen.posture_residence
// ---------------------------------------------------------------------------

fn regen_posture_residence(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let seated = b_or(inputs, "seated", false);
    let moving = b_or(inputs, "moving", false);
    let walking = b_or(inputs, "walking", false);
    if exp.get("multiplier").is_some() {
        let multiplier = regen_posture_multiplier(seated, moving, walking);
        let mut diffs = Vec::new();
        compare_f(exp, "multiplier", multiplier, &mut diffs);
        return finish(diffs);
    }
    if exp.get("newHp").is_some() {
        let hp = f_or(inputs, "hp", 0.0);
        let max_hp = f_or(inputs, "maxHp", 0.0);
        let base_rate = f_or(inputs, "baseRate", 0.0);
        let dt = f_or(inputs, "dt", 0.0);
        let rate = base_rate * regen_posture_multiplier(seated, moving, walking) * dt;
        let new_hp = (hp + rate).min(max_hp);
        let mut diffs = Vec::new();
        compare_f(exp, "newHp", new_hp, &mut diffs);
        return finish(diffs);
    }
    if exp.get("value").is_some() {
        let Some(table) = revitalize_table() else {
            return Outcome::Unsupported("regen.posture_residence: cannot read revitalize table".into());
        };
        let kind = s(inputs, "kind").unwrap_or("");
        let level = f_or(inputs, "level", 0.0);
        let value = match kind {
            "hp" => table.hp_at(level),
            "mp" => table.mp_at(level),
            _ => return Outcome::Unsupported("regen.posture_residence: unknown revitalize kind".into()),
        };
        let mut diffs = Vec::new();
        compare_f(exp, "value", value, &mut diffs);
        return finish(diffs);
    }
    if exp.get("rate").is_some() {
        let base_rate = f_or(inputs, "baseRate", 0.0);
        let hall_pct = f_or(inputs, "hallPct", 0.0);
        let castle_pct = f_or(inputs, "castlePct", 0.0);
        let mut diffs = Vec::new();
        compare_f(exp, "rate", residence_regen_rate(base_rate, hall_pct, castle_pct), &mut diffs);
        return finish(diffs);
    }
    if s(inputs, "audit") == Some("NPC/summon regen") {
        let rev_hp = f_or(inputs, "revHp", 9.0);
        let rev_mp = f_or(inputs, "revMp", 3.0);
        let hp_level = i(inputs, "clanHallHpLevel").unwrap_or(40);
        let mp_level = i(inputs, "clanHallMpLevel").unwrap_or(5);
        let (npc_hp, npc_mp, quest_hp, quest_mp) =
            match l2_server::game_server::probe_npc_and_quest_regen(rev_hp, rev_mp) {
                Ok(v) => v,
                Err(e) => return Outcome::Unsupported(format!("regen.posture_residence: {e}")),
            };
        let ((in_hp, in_mp), (out_hp, out_mp), (exp_hp, exp_mp)) =
            l2_server::game_server::probe_clan_hall_regen_zone(hp_level, mp_level);
        let actual = json!({
            "npcHpRegenPerSec": f64::from(npc_hp),
            "npcMpRegenPerSec": f64::from(npc_mp),
            "questNpcHpRegenPerSec": f64::from(quest_hp),
            "questNpcMpRegenPerSec": f64::from(quest_mp),
            "clanHallInsideActive": [in_hp, in_mp],
            "clanHallOutsideActive": [out_hp, out_mp],
            "clanHallInsideExpired": [exp_hp, exp_mp],
        });
        let mut diffs = Vec::new();
        cmp_value("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("regen.posture_residence: data-audit vector".into())
}

// ---------------------------------------------------------------------------
// req.bitmask_evaluator
// ---------------------------------------------------------------------------

fn req_bitmask_evaluator(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let req = inputs.get("req").unwrap_or(&Value::Null);
    let gear = inputs.get("gear").unwrap_or(&Value::Null);
    let holds = requirements_bitmask_holds(
        u(inputs, "reqFlags").unwrap_or(0) as u32,
        u(req, "weapon").unwrap_or(0) as u32,
        u(req, "armorAll").unwrap_or(0) as u32,
        u(req, "armorAny").unwrap_or(0) as u32,
        u(req, "exclArmor").unwrap_or(0) as u32,
        u(req, "set").unwrap_or(0) as u32,
        u(req, "exclSet").unwrap_or(0) as u32,
        u(gear, "weapon").unwrap_or(0) as u32,
        u(gear, "armor").unwrap_or(0) as u32,
        u(gear, "set").unwrap_or(0) as u32,
        b_or(gear, "shield", false),
    );
    let mut diffs = Vec::new();
    compare_b(exp, "holds", holds, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// damage.overhit_capture
// ---------------------------------------------------------------------------

fn damage_overhit_capture(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    if exp.get("ratio").is_some() {
        let input = OverhitInput {
            eligible: true,
            overhit_damage: f_or(inputs, "overhitDamage", 0.0),
            target_max_hp: f_or(inputs, "maxHp", 0.0),
        };
        let outcome = resolve_overhit(input, 100.0);
        let mut diffs = Vec::new();
        compare_f(exp, "ratio", outcome.bonus_ratio, &mut diffs);
        return finish(diffs);
    }
    if exp.get("context").is_some() {
        let over_hit = b_or(inputs, "overHit", false);
        let damage = f_or(inputs, "damage", 0.0);
        let hp_before = f_or(inputs, "hpBefore", 0.0);
        let max_hp = f_or(inputs, "maxHp", 0.0);
        let captured = capture_overhit(over_hit, damage, hp_before, max_hp);
        let mut diffs = Vec::new();
        if let Some(ctx) = exp.get("context") {
            if ctx.is_null() {
                if captured.eligible {
                    diffs.push(format!(
                        "context: expected null, got eligible overhitDamage={}",
                        captured.overhit_damage
                    ));
                }
            } else if !captured.eligible {
                diffs.push("context: expected overhit context, got none".into());
            } else {
                compare_f(ctx, "overhitDamage", captured.overhit_damage, &mut diffs);
                compare_f(ctx, "targetMaxHp", captured.target_max_hp, &mut diffs);
            }
        }
        return finish(diffs);
    }
    Outcome::Unsupported(
        "damage.overhit_capture: unsupported vector shape".into(),
    )
}

// ---------------------------------------------------------------------------
// shot.item_grade_compatibility
// ---------------------------------------------------------------------------

fn shot_item_grade_compatibility(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let mut diffs = Vec::new();
    if exp.get("shotId").is_some() {
        let Some(kind) = s(inputs, "kind").and_then(parse_shot_kind) else {
            return Outcome::Unsupported("shot.item_grade_compatibility: unknown kind".into());
        };
        let rank = s(inputs, "rank").unwrap_or("none");
        compare_i(exp, "shotId", shot_id_for(kind, rank) as i64, &mut diffs);
        return finish(diffs);
    }
    if exp.get("compatible").is_some() {
        let Some(kind) = s(inputs, "kind").and_then(parse_shot_kind) else {
            return Outcome::Unsupported("shot.item_grade_compatibility: unknown kind".into());
        };
        let item_id = i(inputs, "itemId").unwrap_or(0) as i32;
        let rank = s(inputs, "rank").unwrap_or("none");
        compare_b(exp, "compatible", is_compatible(kind, item_id, rank), &mut diffs);
        return finish(diffs);
    }
    if exp.get("kind").is_some() {
        let item_id = i(inputs, "itemId").unwrap_or(0) as i32;
        let kind = ShotKind::from_item_id(item_id).map(|k| k.as_str().to_string());
        compare_opt_s(exp, "kind", kind.as_deref(), &mut diffs);
        return finish(diffs);
    }
    if exp.get("shotKind").is_some() {
        let magic = b_or(inputs, "magic", false);
        let ss_boost = f_or(inputs, "ssBoost", 0.0);
        let kind = action_shot_kind(magic, ss_boost).map(|k| k.as_str().to_string());
        compare_opt_s(exp, "shotKind", kind.as_deref(), &mut diffs);
        return finish(diffs);
    }
    if exp.get("flags").is_some() {
        let used = b_or(inputs, "usedSoulshot", false);
        let rank = s(inputs, "rank").unwrap_or("none");
        compare_i(exp, "flags", soulshot_attack_flags(used, rank) as i64, &mut diffs);
        return finish(diffs);
    }
    if exp.get("rank").is_some() || s(inputs, "audit") == Some("all-weapon-templates") {
        let Some(root) = d3_repo_root() else {
            return Outcome::Unsupported("shot.item_grade_compatibility: cannot locate repo root".into());
        };
        let weapons_dir = root.join("data/Items/Weapons");
        let Ok(entries) = std::fs::read_dir(&weapons_dir) else {
            return Outcome::Unsupported("shot.item_grade_compatibility: cannot read data/Items/Weapons".into());
        };
        let mut rows: Vec<(String, i64, Value)> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !fname.ends_with(".json") || fname.starts_with('.') {
                continue;
            }
            let rel = format!("data/Items/Weapons/{fname}");
            let Some(doc) = repo_json_abs(&rel) else {
                continue;
            };
            if let Some(list) = doc.as_array() {
                for row in list {
                    let sid = i(row, "selfId").unwrap_or(0);
                    rows.push((rel.clone(), sid, row.clone()));
                }
            }
        }
        if exp.get("rank").is_some() {
            let target_id = i(inputs, "selfId").unwrap_or(0);
            let target_path = s(inputs, "sourcePath");
            let found = rows.iter().find(|(rel, sid, _)| {
                *sid == target_id && target_path.is_none_or(|p| rel == p)
            });
            let Some((_, _, row)) = found else {
                return Outcome::Unsupported(format!(
                    "shot.item_grade_compatibility: weapon {target_id} not found in data/Items/Weapons"
                ));
            };
            let etc = row.get("etc").unwrap_or(&Value::Null);
            let rank = s(etc, "rank").unwrap_or("none");
            let ss_cost = i(etc, "soulshot").unwrap_or(1);
            let sp_cost = i(etc, "spiritshot").unwrap_or(1);
            compare_s(exp, "rank", rank, &mut diffs);
            compare_i(exp, "soulshotCost", ss_cost, &mut diffs);
            compare_i(exp, "spiritshotCost", sp_cost, &mut diffs);
            return finish(diffs);
        }
        let mut rank_dist: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
        let mut ss_dist: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
        let mut sp_dist: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
        let mut min_ss = i64::MAX;
        let mut min_sp = i64::MAX;
        for (_, _, row) in &rows {
            let etc = row.get("etc").unwrap_or(&Value::Null);
            let rank = s(etc, "rank").unwrap_or("none").to_string();
            let ss_cost = i(etc, "soulshot").unwrap_or(1);
            let sp_cost = i(etc, "spiritshot").unwrap_or(1);
            min_ss = min_ss.min(ss_cost);
            min_sp = min_sp.min(sp_cost);
            *rank_dist.entry(rank).or_insert(0) += 1;
            *ss_dist.entry(ss_cost.to_string()).or_insert(0) += 1;
            *sp_dist.entry(sp_cost.to_string()).or_insert(0) += 1;
        }
        let actual = json!({
            "totalWeaponRows": rows.len() as i64,
            "minSoulshotCost": if rows.is_empty() { 0 } else { min_ss },
            "minSpiritshotCost": if rows.is_empty() { 0 } else { min_sp },
            "rankDistribution": rank_dist,
            "soulshotCostDistribution": ss_dist,
            "spiritshotCostDistribution": sp_dist,
        });
        cmp_value("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    let _ = shot_grade_flag;
    Outcome::Unsupported("shot.item_grade_compatibility: unknown vector shape".into())
}

// ---------------------------------------------------------------------------
// shot.loading_consumption
// ---------------------------------------------------------------------------

fn shot_loading_consumption(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let mut diffs = Vec::new();
    if let Some(cost) = u(inputs, "cost") {
        let Some(kind) = s(inputs, "kind").and_then(parse_shot_kind) else {
            return Outcome::Unsupported("shot.loading_consumption: unknown kind".into());
        };
        let owned = i(inputs, "owned").unwrap_or(0);
        let mut loaded = parse_loaded(inputs.get("loaded").unwrap_or(&Value::Null));
        let out = try_charge_shot(kind, owned, cost as u32, &mut loaded);
        compare_b(exp, "charged", out.charged, &mut diffs);
        compare_i(exp, "consumed", out.consumed, &mut diffs);
        compare_loaded(exp, &loaded, &mut diffs);
        return finish(diffs);
    }
    if let Some(landed) = b(inputs, "landed") {
        let before = parse_loaded(inputs.get("loaded").unwrap_or(&Value::Null));
        let swung = melee_swung_with_soulshot(&before);
        let used = melee_used_soulshot(&before, landed);
        let mut after = before;
        finish_melee_swing(&mut after, swung);
        let discharged = before.soulshot;
        compare_b(exp, "swung", swung, &mut diffs);
        compare_b(exp, "used", used, &mut diffs);
        compare_b(exp, "discharged", discharged, &mut diffs);
        compare_loaded(exp, &after, &mut diffs);
        return finish(diffs);
    }
    if let Some(magic) = b(inputs, "magic") {
        let mut loaded = parse_loaded(inputs.get("loaded").unwrap_or(&Value::Null));
        loaded.clear_for_cast(magic);
        compare_loaded(exp, &loaded, &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("shot.loading_consumption: unknown vector shape".into())
}

// ---------------------------------------------------------------------------
// skill.aggro_effects / skill.area_and_party_targets
// ---------------------------------------------------------------------------

fn skill_aggro_effects(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    if let Some(skill_type) = s(inputs, "skillType") {
        let target = s(inputs, "target").unwrap_or("");
        let source_target = s(inputs, "sourceTarget");
        let provokes = provokes_npc(target, source_target, skill_type);
        let mut diffs = Vec::new();
        compare_b(exp, "provokesNpc", provokes, &mut diffs);
        return finish(diffs);
    }
    if exp.get("hate").is_some() {
        let points = i(inputs, "points").unwrap_or(0);
        let npc_level = i(inputs, "npcLevel").unwrap_or(1);
        let mut diffs = Vec::new();
        compare_i(exp, "hate", aggro_hate_for_skill(points, npc_level), &mut diffs);
        return finish(diffs);
    }
    if exp.get("aggroAfter").is_some() {
        let current = i(inputs, "current").unwrap_or(0);
        let reduce = i(inputs, "reduce").unwrap_or(0);
        let mut diffs = Vec::new();
        compare_i(exp, "aggroAfter", aggro_reduce_amount(current, reduce), &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported(
        "skill.aggro_effects: unrecognized vector shape".into(),
    )
}

fn skill_area_and_party_targets(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    if exp.get("hitsArea").is_some() {
        let source_target = s(inputs, "sourceTarget");
        let mut diffs = Vec::new();
        compare_b(exp, "hitsArea", hits_area(source_target), &mut diffs);
        return finish(diffs);
    }
    if let (Some(kind), Some(actors_v)) = (s(inputs, "kind"), arr(inputs, "actors")) {
        let radius = f_or(inputs, "radius", 0.0);
        let caster = inputs.get("caster").unwrap_or(&Value::Null);
        let cx = f_or(caster, "x", 0.0);
        let cy = f_or(caster, "y", 0.0);
        let heading = f_or(caster, "heading", 0.0);
        let actors: Vec<TargetCandidate> = actors_v
            .iter()
            .map(|a| TargetCandidate {
                id: i(a, "id").unwrap_or(0),
                x: f_or(a, "x", 0.0),
                y: f_or(a, "y", 0.0),
                party: b_or(a, "party", false),
                enemy: b_or(a, "enemy", false),
                alive: b_or(a, "alive", true),
            })
            .collect();
        let selected: Vec<Value> = select_skill_targets(kind, radius, cx, cy, heading, &actors)
            .into_iter()
            .map(|id| json!(id))
            .collect();
        let mut diffs = Vec::new();
        if let Some(et) = exp.get("targets") {
            let actual = Value::Array(selected);
            if et != &actual {
                diffs.push(format!("targets: expected {et}, actual {actual}"));
            }
        }
        return finish(diffs);
    }
    Outcome::Unsupported(
        "skill.area_and_party_targets: unrecognized vector shape".into(),
    )
}

// ---------------------------------------------------------------------------
// skill.lethal_strike
// ---------------------------------------------------------------------------

fn opt_b_strict(v: &Value, key: &str) -> Result<Option<bool>, ()> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(val) => val.as_bool().map(Some).ok_or(()),
    }
}

fn skill_lethal_strike(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let (Ok(source_formula_opt), Ok(guarded_opt)) = (
        opt_b_strict(inputs, "sourceFormula"),
        opt_b_strict(inputs, "guarded"),
    ) else {
        return Outcome::Unsupported("skill.lethal_strike: non-bool sourceFormula/guarded".into());
    };
    let source_formula = source_formula_opt.unwrap_or(false);
    let magic_level = f_or(inputs, "magicLevel", 0.0);
    let kill_chance = f_or(inputs, "killChance", 0.0);
    let half_kill_chance = f_or(inputs, "halfKillChance", 0.0);
    let attacker_level = f_or(inputs, "attackerLevel", 0.0);
    let target_level = f_or(inputs, "targetLevel", 0.0);
    let hp = f_or(inputs, "hp", 0.0);
    let max_hp = f_or(inputs, "maxHp", 0.0);
    let cp = f_or(inputs, "cp", 0.0);
    let roll = f_or(inputs, "roll", 0.0);
    let guarded = guarded_opt.unwrap_or(false);
    let rolls = [roll];
    let mut rng = SliceRng::new(&rolls, roll);
    let outcome = lethal_strike_with_cp(
        source_formula,
        magic_level,
        kill_chance,
        half_kill_chance,
        attacker_level,
        target_level,
        hp,
        max_hp,
        cp,
        guarded,
        &mut rng,
    );
    let hp_after = outcome.map_or(hp, |o| o.hp_after);
    let cp_after = outcome.map_or(cp, |o| o.cp_after);
    let kind: Option<&str> = outcome.map(|o| o.kind);
    let mut diffs = Vec::new();
    compare_f(exp, "hpAfter", hp_after, &mut diffs);
    if let Some(cp_val) = exp.get("cpAfter") {
        let Some(exp_cp) = as_f64(cp_val) else {
            return Outcome::Unsupported("skill.lethal_strike: non-numeric expected.cpAfter".into());
        };
        cmp_f("cpAfter", exp_cp, cp_after, &mut diffs);
    }
    compare_opt_s(exp, "kind", kind, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// skillreq.weapon_mask_and_weapons_allowed
// ---------------------------------------------------------------------------

fn skillreq_weapon_mask_and_weapons_allowed(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let kind = s(inputs, "kind").unwrap_or("");
    let slot = i(inputs, "slot").map(|v| v as i32);
    let has_shield = b_or(inputs, "hasShield", false);
    let mask = compute_weapon_mask(kind, slot, has_shield);
    let mut diffs = Vec::new();
    compare_i(exp, "mask", mask as i64, &mut diffs);
    if let Some(Some(allowed_mask)) = opt_i(inputs, "weaponsAllowed") {
        let allowed = allowed_mask == 0 || (mask & allowed_mask as i32) != 0;
        compare_b(exp, "allowed", allowed, &mut diffs);
            compare_b(exp, "expectedAllowed", allowed, &mut diffs);
        if allowed {
            if exp.get("reason").is_some() && exp.get("reason") != Some(&Value::Null) {
                diffs.push(format!("reason: expected {:?}, actual None", exp.get("reason")));
            }
        } else {
            compare_s(exp, "reason", "Incorrect weapon.", &mut diffs);
        }
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// stats.accuracy_evasion_crit_speed
// ---------------------------------------------------------------------------

fn stats_accuracy_evasion_crit_speed(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let formula = s(inputs, "formula").unwrap_or("");
    let dex = i(inputs, "dex").unwrap_or(0) as i32;
    let level = f_or(inputs, "level", 0.0);
    let mut diffs = Vec::new();
    match formula {
        "accuracy" => {
            let acc = calc_accur(level, dex, f_or(inputs, "wpnAccur", 0.0))
                + f_or(inputs, "pAccuracyCombatAdd", 0.0);
            compare_f(exp, "accuracy", acc, &mut diffs);
        }
        "evasion" => {
            let raw = (calc_evasion(level, dex, f_or(inputs, "armorEvasion", 0.0))
                + f_or(inputs, "pEvasionRateAdd", 0.0))
                * f_or(inputs, "pEvasionMul", 1.0);
            let evasion = js_round(raw);
            compare_f(exp, "evasion", evasion, &mut diffs);
        }
        "critical" => {
            let crit = calc_critical_with_mods(
                dex,
                f_or(inputs, "weaponCrit", 0.0),
                f_or(inputs, "pCritRateMul", 1.0),
                f_or(inputs, "pCritRateAdd", 0.0),
            );
            compare_f(exp, "critical", crit, &mut diffs);
        }
        "atkSpd" => {
            let base = js_round(calc_atk_spd(dex, f_or(inputs, "weaponAtkSpd", 0.0)));
            let raw = js_round(base * f_or(inputs, "pAtkSpdMul", 1.0));
            let atk_spd = raw.clamp(1.0, f64::from(MAX_PATK_SPD));
            compare_f(exp, "atkSpd", atk_spd, &mut diffs);
        }
        "castSpd" => {
            let wit = i(inputs, "wit").unwrap_or(0) as i32;
            let raw = js_round(calc_cast_spd(wit) * f_or(inputs, "castSpdMul", 1.0));
            let cast_spd = raw.clamp(1.0, f64::from(MAX_CAST_SPD));
            compare_f(exp, "castSpd", cast_spd, &mut diffs);
        }
        "speed" => {
            let base_speed = f_or(inputs, "baseSpeed", 0.0);
            let mut raw = calc_speed(dex, base_speed) + f_or(inputs, "runSpdAdd", 0.0);
            let mul = f_or(inputs, "runSpdMul", 1.0);
            if mul != 1.0 {
                raw = js_round(raw * mul);
            }
            let raw = raw.clamp(0.0, f64::from(MAX_RUN_SPD));
            compare_f(exp, "speed", js_round(raw), &mut diffs);
        }
        _ => return Outcome::Unsupported("stats.accuracy_evasion_crit_speed: unknown formula".into()),
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// stats.attack_defense_formulas
// ---------------------------------------------------------------------------

fn stats_attack_defense_formulas(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let formula = s(inputs, "formula").unwrap_or("");
    let level = f_or(inputs, "level", 0.0);
    let mut diffs = Vec::new();
    match formula {
        "pAtk" => {
            let str_stat = i(inputs, "str").unwrap_or(0) as i32;
            let base = js_round(calc_p_atk(level, str_stat, f_or(inputs, "wpnPAtk", 0.0)));
            let p_atk = js_round(base * f_or(inputs, "pAtkMul", 1.0)) + f_or(inputs, "pAtkAdd", 0.0);
            compare_f(exp, "pAtk", p_atk, &mut diffs);
        }
        "mAtk" => {
            let int_stat = i(inputs, "int").unwrap_or(0) as i32;
            let lv_mod = calc_level_mod(level);
            let int_mod = base_stat_mod(STAT_INT, int_stat);
            let m_atk = js_round(
                lv_mod * lv_mod * int_mod * int_mod * f_or(inputs, "wpnMAtk", 0.0) * f_or(inputs, "mAtkMul", 1.0),
            ) + f_or(inputs, "mAtkAdd", 0.0);
            compare_f(exp, "mAtk", m_atk, &mut diffs);
        }
        "pDef" => {
            let base = js_round(calc_p_def(level, f_or(inputs, "armorPDef", 0.0)));
            let p_def = js_round(base * f_or(inputs, "pDefMul", 1.0)) + f_or(inputs, "pDefAdd", 0.0);
            compare_f(exp, "pDef", p_def, &mut diffs);
        }
        "mDef" => {
            let men = i(inputs, "men").unwrap_or(0) as i32;
            let m_def = js_round(calc_m_def(level, men, f_or(inputs, "armorMDef", 0.0)) * f_or(inputs, "mDefMul", 1.0))
                + f_or(inputs, "mDefAdd", 0.0);
            compare_f(exp, "mDef", m_def, &mut diffs);
        }
        _ => return Outcome::Unsupported("stats.attack_defense_formulas: unknown formula".into()),
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// stats.base_stat_composition
// ---------------------------------------------------------------------------

fn stats_base_stat_composition(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let Some(base) = i(inputs, "base") else {
        return Outcome::Unsupported("stats.base_stat_composition: missing base".into());
    };
    let effective = l2_hot_combat_core::apply_base_stat_mod(
        base as i32,
        f_or(inputs, "add", 0.0),
        f_or(inputs, "mul", 1.0),
    );
    let mut diffs = Vec::new();
    compare_i(exp, "effective", i64::from(effective), &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// stats.situational_stat_multipliers
// ---------------------------------------------------------------------------

fn stats_situational_stat_multipliers(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    if s(inputs, "audit") == Some("behind-target-equipment-blocks") {
        use l2_items_core::equipment_skills_data::CONDITIONAL_SKILL_STATS;
        let mut entry_count = 0i64;
        let mut mul_vals: Vec<f64> = Vec::new();
        let mut add_vals: Vec<f64> = Vec::new();
        for skill in CONDITIONAL_SKILL_STATS {
            for lvl in skill.levels {
                for entry in lvl.entries {
                    if entry.behind_target == Some(true) {
                        entry_count += 1;
                        for kv in entry.stats {
                            if !kv.val.is_finite() {
                                return Outcome::Unsupported("stats.situational_stat_multipliers: non-finite stat value".into());
                            }
                            match kv.key {
                                "pCritRateMul" => mul_vals.push(kv.val),
                                "pCritRateAdd" => add_vals.push(kv.val),
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        mul_vals.sort_by(|a, b| a.total_cmp(b));
        add_vals.sort_by(|a, b| a.total_cmp(b));
        let mul_json: Option<Vec<Value>> = mul_vals.into_iter().map(d3_norm_num).collect();
        let add_json: Option<Vec<Value>> = add_vals.into_iter().map(d3_norm_num).collect();
        let (Some(mul_json), Some(add_json)) = (mul_json, add_json) else {
            return Outcome::Unsupported("stats.situational_stat_multipliers: non-finite output".into());
        };
        let actual = serde_json::json!({
            "behindEntryCount": entry_count,
            "pCritRateMulValues": mul_json,
            "pCritRateAddValues": add_json,
        });
        if exp.as_object().is_none_or(|m| m.is_empty()) {
            return Outcome::Unsupported("stats.situational_stat_multipliers: empty expected".into());
        }
        let mut diffs = Vec::new();
        d3_exact_cmp("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    if exp.get("critRate").is_none() {
        return Outcome::Unsupported("stats.situational_stat_multipliers: data-audit vector".into());
    }
    let Some(entries_v) = arr(inputs, "entries") else {
        return Outcome::Unsupported("stats.situational_stat_multipliers: missing entries".into());
    };
    let position = s(inputs, "position").unwrap_or("");
    let base_crit = f_or(inputs, "baseCritRate", 0.0);
    let mut merged: std::collections::BTreeMap<&'static str, f64> = std::collections::BTreeMap::new();
    for entry in entries_v {
        if s(entry, "position") != Some(position) {
            continue;
        }
        let Some(stats_obj) = obj(entry, "stats") else { continue };
        let mut kvs: Vec<StatKv> = Vec::new();
        for (k, v) in stats_obj {
            let Some(val) = v.as_f64() else { continue };
            let static_key: &'static str = match k.as_str() {
                "pCritRateMul" => "pCritRateMul",
                "pCritRateAdd" => "pCritRateAdd",
                _ => continue,
            };
            kvs.push(StatKv { key: static_key, val });
        }
        merge_stats(&mut merged, &kvs);
    }
    let mul = merged.get("pCritRateMul").copied().unwrap_or(1.0);
    let add = merged.get("pCritRateAdd").copied().unwrap_or(0.0);
    let crit_rate = (base_crit * mul + add).clamp(0.0, 500.0);
    let mut diffs = Vec::new();
    compare_f(exp, "critRate", crit_rate, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// Static data helpers (read-only repo JSON) + shared comparators
// ---------------------------------------------------------------------------

fn repo_json(rel: &str) -> Option<Value> {
    let text = std::fs::read_to_string(rel).ok()?;
    serde_json::from_str(&text).ok()
}

fn revitalize_table() -> Option<&'static RevitalizeTable> {
    static CACHE: OnceLock<Option<RevitalizeTable>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let root = repo_json("data/Templates/Revitalize/revitalize.json")?;
            let hp = root
                .get("hp")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect())
                .unwrap_or_default();
            let mp = root
                .get("mp")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect())
                .unwrap_or_default();
            Some(RevitalizeTable::new(hp, mp))
        })
        .as_ref()
}

fn class_vitals_json() -> Option<&'static serde_json::Map<String, Value>> {
    static CACHE: OnceLock<Option<Value>> = OnceLock::new();
    let root: &'static Option<Value> = CACHE.get_or_init(|| repo_json("data/Templates/class-vitals.json"));
    root.as_ref()?.get("classes")?.as_object()
}

fn vital_rows(classes: &serde_json::Map<String, Value>, class_id: i64, key: &str) -> Vec<f64> {
    let entry = classes
        .get(&class_id.to_string())
        .or_else(|| classes.get("0"));
    entry
        .and_then(|c| c.get(key))
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect())
        .unwrap_or_default()
}

fn vital_at(rows: &[f64], level: i64) -> f64 {
    if rows.is_empty() {
        return 0.0;
    }
    let idx = clamp_vital_index(level, rows.len() as u64) as usize;
    rows.get(idx).copied().unwrap_or(0.0)
}

fn compare_opt_i(exp: &Value, key: &str, actual: Option<i64>, diffs: &mut Vec<String>) {
    if let Some(e) = exp.get(key) {
        let expected = e.as_i64();
        if expected != actual {
            diffs.push(format!("{key}: expected {expected:?}, actual {actual:?}"));
        }
    }
}

fn compare_opt_f(exp: &Value, key: &str, actual: Option<f64>, diffs: &mut Vec<String>) {
    if let Some(e) = exp.get(key) {
        match (e.as_f64(), actual) {
            (None, None) => {}
            (Some(e), Some(a)) => cmp_f(key, e, a, diffs),
            (expected, actual) => diffs.push(format!("{key}: expected {expected:?}, actual {actual:?}")),
        }
    }
}

fn compare_str_array(exp: &Value, key: &str, actual: &[&'static str], diffs: &mut Vec<String>) {
    if let Some(list) = exp.get(key).and_then(Value::as_array) {
        let expected: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
        let actual_refs: Vec<&str> = actual.to_vec();
        if expected != actual_refs {
            diffs.push(format!("{key}: expected {expected:?}, actual {actual_refs:?}"));
        }
    }
}

fn compare_num_array(exp: &Value, key: &str, actual: &[f64], diffs: &mut Vec<String>) {
    if let Some(list) = exp.get(key).and_then(Value::as_array) {
        let expected: Vec<f64> = list.iter().filter_map(as_f64).collect();
        let same = expected.len() == actual.len()
            && expected
                .iter()
                .zip(actual.iter())
                .all(|(e, a)| (e - a).abs() <= 1e-9 * e.abs().max(1.0));
        if !same {
            diffs.push(format!("{key}: expected {expected:?}, actual {actual:?}"));
        }
    }
}

// ---------------------------------------------------------------------------
// regen.tick_formula
// ---------------------------------------------------------------------------

fn regen_tick_formula(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let Some(table) = revitalize_table() else {
        return Outcome::Unsupported("regen.tick_formula: cannot read revitalize table".into());
    };
    let level = f_or(inputs, "level", 1.0);
    let lookup_level = if level.is_finite() && level != 0.0 { level } else { 1.0 };
    let rev_hp = table.hp_at(lookup_level);
    let rev_mp = table.mp_at(lookup_level);
    let reg = inputs.get("reg").unwrap_or(&Value::Null);
    let (hp, mp, cp) = player_regen_tick_amounts(
        rev_hp,
        rev_mp,
        level,
        f_or(inputs, "effCon", 0.0),
        f_or(inputs, "effMen", 0.0),
        f_or(reg, "regHpMul", 1.0),
        f_or(reg, "regHpAdd", 0.0),
        f_or(reg, "regMpMul", 1.0),
        f_or(reg, "regMpAdd", 0.0),
        f_or(reg, "regCpMul", 1.0),
    );
    let mut diffs = Vec::new();
    compare_f(exp, "hp", hp, &mut diffs);
    compare_f(exp, "mp", mp, &mut diffs);
    compare_f(exp, "cp", cp, &mut diffs);
    compare_f(exp, "hpPerSecond", hp / 3.0, &mut diffs);
    compare_f(exp, "mpPerSecond", mp / 3.0, &mut diffs);
    compare_f(exp, "cpPerSecond", cp / 3.0, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// stats.vitals_and_load
// ---------------------------------------------------------------------------

fn stats_vitals_and_load(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let mut diffs = Vec::new();
    if s(inputs, "formula") == Some("maxLoad") {
        let eff_con = i(inputs, "effCon").unwrap_or(0) as i32;
        let con_mod = base_stat_mod(STAT_CON, eff_con);
        let max_load = con_mod * 69000.0 * f_or(inputs, "maxLoadMul", 1.0) + f_or(inputs, "maxLoadAdd", 0.0);
        compare_f(exp, "maxLoad", max_load, &mut diffs);
        return finish(diffs);
    }
    let Some(classes) = class_vitals_json() else {
        return Outcome::Unsupported("stats.vitals_and_load: cannot read class-vitals table".into());
    };
    let class_id = i(inputs, "classId").unwrap_or(0);
    let level = i(inputs, "level").unwrap_or(0);
    let eff_con = i(inputs, "effCon").unwrap_or(0) as i32;
    let eff_men = i(inputs, "effMen").unwrap_or(0) as i32;
    let hp_rows = vital_rows(classes, class_id, "hp");
    let mp_rows = vital_rows(classes, class_id, "mp");
    let cp_rows = vital_rows(classes, class_id, "cp");
    let con_mod = base_stat_mod(STAT_CON, eff_con);
    let men_mod = base_stat_mod(STAT_MEN, eff_men);
    let base_hp = vital_at(&hp_rows, level) * con_mod;
    let base_mp = vital_at(&mp_rows, level) * men_mod;
    let base_cp = vital_at(&cp_rows, level) * con_mod;
    let caps = inputs.get("caps").unwrap_or(&Value::Null);
    let max_hp = ((base_hp * f_or(caps, "maxHpMul", 1.0)) + f_or(caps, "maxHpAdd", 0.0)).max(1.0);
    let armor_bonus_mp = f_or(caps, "armorBonusMp", 0.0);
    let max_mp = (((base_mp + armor_bonus_mp) * f_or(caps, "maxMpMul", 1.0)) + f_or(caps, "maxMpAdd", 0.0)).max(1.0);
    let max_cp = ((base_cp * f_or(caps, "maxCpMul", 1.0)) + f_or(caps, "maxCpAdd", 0.0)).max(0.0);
    compare_f(exp, "baseHp", base_hp, &mut diffs);
    compare_f(exp, "baseMp", base_mp, &mut diffs);
    compare_f(exp, "baseCp", base_cp, &mut diffs);
    compare_f(exp, "maxHp", max_hp, &mut diffs);
    compare_f(exp, "maxMp", max_mp, &mut diffs);
    compare_f(exp, "maxCp", max_cp, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// req.gear_requirements / stats.conditional_stat_gating
// ---------------------------------------------------------------------------

fn passive_requirements_hold(req: Option<&Value>, situation: &Value) -> bool {
    let Some(req) = req.filter(|r| !r.is_null()) else {
        return true;
    };
    if let Some(kinds) = req.get("weaponKinds").and_then(Value::as_array) {
        if !kinds.is_empty() {
            let actual = s(situation, "weaponKind").unwrap_or("");
            if !kinds.iter().filter_map(Value::as_str).any(|k| k == actual) {
                return false;
            }
        }
    }
    if let Some(kind) = s(req, "armorKind") {
        if s(situation, "armorKind") != Some(kind) {
            return false;
        }
    }
    if let Some(kind) = s(req, "armorSetKind") {
        if s(situation, "armorSetKind") != Some(kind) {
            return false;
        }
    }
    if let Some(excluded) = req.get("excludedArmorSetKinds").and_then(Value::as_array) {
        let actual = s(situation, "armorSetKind").unwrap_or("");
        if excluded.iter().filter_map(Value::as_str).any(|k| k == actual) {
            return false;
        }
    }
    if b_or(req, "shield", false) && !b_or(situation, "hasShield", false) {
        return false;
    }
    true
}

fn condition_holds(cond: Option<&Value>, situation: &Value) -> bool {
    let Some(cond) = cond.filter(|c| !c.is_null()) else {
        return true;
    };
    if let Some(threshold) = opt_f(cond, "hpPercentAtMost") {
        let max_hp = f_or(situation, "maxHp", 0.0);
        if !(max_hp > 0.0) {
            return false;
        }
        if f_or(situation, "hp", 0.0) * 100.0 > max_hp * threshold {
            return false;
        }
    }
    for (key, sit_key) in [("night", "isNight"), ("seated", "seated"), ("moving", "moving"), ("walking", "walking")] {
        if let Some(expected) = b(cond, key) {
            if b_or(situation, sit_key, false) != expected {
                return false;
            }
        }
    }
    if b_or(cond, "standing", false) && b_or(situation, "seated", false) {
        return false;
    }
    true
}

fn req_gear_requirements(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let actual = inputs.get("actual").unwrap_or(&Value::Null);
    let req = inputs.get("requirements").unwrap_or(&Value::Null);
    let kind = s(actual, "weaponKind").unwrap_or("");
    let slot = i(actual, "weaponSlot").map(|v| v as i32);
    let has_shield = b_or(actual, "hasShield", false);
    let weapon_mask = compute_weapon_mask(kind, slot, has_shield);
    let mut allowed = true;
    let mut reason: Option<&'static str> = None;
    if let Some(mask_req) = i(req, "weaponsAllowed") {
        if mask_req != 0 && (mask_req as i32 & weapon_mask) == 0 {
            allowed = false;
            reason = Some("weapon");
        }
    }
    if allowed && b_or(req, "shield", false) && !has_shield {
        allowed = false;
        reason = Some("shield");
    }
    if allowed {
        if let Some(need) = i(req, "charges") {
            if need > 0 && i(actual, "charges").unwrap_or(0) < need {
                allowed = false;
                reason = Some("charges");
            }
        }
    }
    if allowed {
        if let Some(need) = i(req, "itemCount") {
            if need > 0 && i(actual, "itemCount").unwrap_or(0) < need {
                allowed = false;
                reason = Some("items");
            }
        }
    }
    if allowed && !passive_requirements_hold(Some(req), actual) {
        allowed = false;
        reason = Some("gear");
    }
    if allowed && !condition_holds(req.get("condition"), actual) {
        allowed = false;
        reason = Some("condition");
    }
    let mut diffs = Vec::new();
    compare_b(exp, "allowed", allowed, &mut diffs);
    compare_opt_s(exp, "reason", reason, &mut diffs);
    compare_i(exp, "weaponMask", weapon_mask as i64, &mut diffs);
    finish(diffs)
}

fn stats_conditional_stat_gating(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let situation = inputs.get("situation").unwrap_or(&Value::Null);
    let applies = passive_requirements_hold(inputs.get("requirements"), situation)
        && condition_holds(inputs.get("condition"), situation);
    let mut diffs = Vec::new();
    compare_b(exp, "applies", applies, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// sets.armor_set_bonus
// ---------------------------------------------------------------------------

fn compare_armor_set(exp: &Value, set: &ArmorSetDef, diffs: &mut Vec<String>) {
    compare_s(exp, "name", set.name, diffs);
    compare_i(exp, "chest", i64::from(set.chest), diffs);
    compare_i(exp, "legs", i64::from(set.legs), diffs);
    compare_i(exp, "head", i64::from(set.head), diffs);
    compare_i(exp, "gloves", i64::from(set.gloves), diffs);
    compare_i(exp, "feet", i64::from(set.feet), diffs);
    compare_i(exp, "skillId", i64::from(set.skill_id), diffs);
    compare_i(exp, "shield", i64::from(set.shield), diffs);
    compare_i(exp, "shieldSkillId", i64::from(set.shield_skill_id), diffs);
}

fn find_armor_set(name: &str) -> Option<(usize, &'static ArmorSetDef)> {
    ARMOR_SETS
        .iter()
        .enumerate()
        .find(|(_, set)| set.name == name)
}

fn sets_armor_set_bonus(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let mut diffs = Vec::new();
    if exp.get("setCount").is_some() {
        compare_i(exp, "setCount", ARMOR_SETS.len() as i64, &mut diffs);
        if let Some(first) = exp.get("first") {
            if let Some(set) = ARMOR_SETS.first() {
                compare_armor_set(first, set, &mut diffs);
            }
        }
        if let Some(last) = exp.get("last") {
            if let Some(set) = ARMOR_SETS.last() {
                compare_armor_set(last, set, &mut diffs);
            }
        }
        return finish(diffs);
    }
    let Some(set_name) = s(inputs, "setName") else {
        if s(inputs, "audit") == Some("set conditionals and notable stats") {
            let reflect_3551 = resolve_armor_set_skill(3551)
                .and_then(|sk| sk.stats.iter().find(|kv| kv.key == "reflectDam").map(|kv| kv.val))
                .unwrap_or(0.0);
            let absorb_3538 = resolve_armor_set_skill(3538)
                .and_then(|sk| sk.stats.iter().find(|kv| kv.key == "absorbDam").map(|kv| kv.val))
                .unwrap_or(0.0);
            let bow_kinds: Vec<Value> = resolve_armor_set_skill(3539)
                .and_then(|sk| sk.conditional_stats.first())
                .map(|c| {
                    c.weapon_kinds
                        .iter()
                        .filter(|wk| **wk == "Weapon.Bow")
                        .map(|wk| Value::String((*wk).to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let mut actual_map = serde_json::Map::new();
            actual_map.insert(
                "weaponKindConditionalExample".to_string(),
                json!({ "set": "bow bonus", "weaponKinds": bow_kinds }),
            );
            actual_map.insert(
                "reflectDamSet".to_string(),
                json!({ "skillId": 3551, "reflectDam": reflect_3551 }),
            );
            actual_map.insert(
                "absorbDamSet".to_string(),
                json!({ "skillId": 3538, "absorbDam": absorb_3538 }),
            );
            cmp_value("out", exp, &Value::Object(actual_map), &mut diffs);
            return finish(diffs);
        }
        return Outcome::Unsupported("sets.armor_set_bonus: conditional/audit shape".into());
    };
    let Some((idx, set)) = find_armor_set(set_name) else {
        return Outcome::Unsupported("sets.armor_set_bonus: set not found in catalog".into());
    };
    if let Some(parts_v) = arr(inputs, "parts") {
        let parts: Vec<i32> = parts_v.iter().filter_map(|x| as_i64(x).map(|n| n as i32)).collect();
        let active = active_set_indices(&parts).contains(&(idx as u32));
        let missing = if set.head != 0 {
            let filtered: Vec<i32> = parts.iter().copied().filter(|&p| p != set.head).collect();
            active_set_indices(&filtered).contains(&(idx as u32))
        } else {
            false
        };
        compare_b(exp, "active", active, &mut diffs);
        compare_b(exp, "missingPartInactive", missing, &mut diffs);
        return finish(diffs);
    }
    if let Some(equipped_v) = arr(inputs, "equipped") {
        let equipped: Vec<i32> = equipped_v.iter().filter_map(|x| as_i64(x).map(|n| n as i32)).collect();
        let active = active_set_indices(&equipped).contains(&(idx as u32));
        compare_b(exp, "active", active, &mut diffs);
        compare_i(exp, "shieldRequired", i64::from(set.shield), &mut diffs);
        compare_i(exp, "shieldSkillId", i64::from(set.shield_skill_id), &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("sets.armor_set_bonus: unknown vector shape".into())
}

// ---------------------------------------------------------------------------
// skill.item_skill_use / skill.hot_mana_hot
// ---------------------------------------------------------------------------

fn compare_item_skill_fields(exp: &Value, def: &ItemSkillDef, diffs: &mut Vec<String>) {
    compare_i(exp, "selfId", i64::from(def.self_id), diffs);
    compare_i(exp, "skillId", i64::from(def.skill_id), diffs);
    compare_i(exp, "level", i64::from(def.level), diffs);
    compare_b(exp, "consume", def.consume, diffs);
    compare_opt_s(exp, "handler", def.handler, diffs);
    compare_str_array(exp, "foodFor", def.food_for, diffs);
    compare_opt_s(exp, "teleport", def.teleport, diffs);
    compare_opt_i(exp, "npcId", def.npc_id.map(i64::from), diffs);
    compare_opt_i(exp, "summonType", def.summon_type.map(i64::from), diffs);
    compare_opt_s(exp, "grade", def.grade, diffs);
}

fn skill_item_skill_use(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    let mut diffs = Vec::new();
    if exp.get("totalEntries").is_some() {
        compare_i(exp, "totalEntries", ITEM_SKILLS.len() as i64, &mut diffs);
        if let Some(first) = exp.get("sampleFirst") {
            if let Some(def) = resolve_item_skill(729) {
                compare_item_skill_fields(first, &def, &mut diffs);
            } else {
                diffs.push("sampleFirst item 729 missing".to_string());
            }
        }
        if let Some(last) = exp.get("sampleLast") {
            if let Some(def) = ITEM_SKILLS.last() {
                compare_item_skill_fields(last, def, &mut diffs);
            } else {
                diffs.push("sampleLast ITEM_SKILLS empty".to_string());
            }
        }
        return finish(diffs);
    }
    if exp.get("hotTickCount").is_some() {
        let item_id = i(inputs, "itemId").unwrap_or(0) as i32;
        let skill_id = i(inputs, "skillId").unwrap_or(0) as i32;
        let hot_ticks = i(inputs, "hotTicks").unwrap_or(0);
        let Some(def) = resolve_item_skill(item_id) else {
            return Outcome::Unsupported("skill.item_skill_use: item id not in catalog".into());
        };
        let sem = resolve_rule(skill_id, def.level, "", 0.0, 0.0, false, 0.0);
        let Some(tick) = sem.hot.or(sem.mana_hot) else {
            return Outcome::Unsupported("skill.item_skill_use: skill has no HOT tick".into());
        };
        let consumed = if def.consume { 1 } else { 0 };
        compare_i(exp, "consumed", consumed, &mut diffs);
        compare_i(exp, "hotTickCount", hot_ticks, &mut diffs);
        compare_i(exp, "intervalMs", i64::from(tick.interval_ms), &mut diffs);
        compare_f(exp, "healTotal", hot_ticks as f64 * tick.amount.unwrap_or(0.0), &mut diffs);
        return finish(diffs);
    }
    if exp.get("remaining").is_some() {
        let item_id = i(inputs, "itemId").unwrap_or(0) as i32;
        let owned = i(inputs, "owned").unwrap_or(0);
        let success = b_or(inputs, "success", false);
        let consume = resolve_item_skill(item_id).map(|d| d.consume).unwrap_or(false);
        let consumed = if success && consume { 1 } else { 0 };
        compare_i(exp, "consumed", consumed, &mut diffs);
        compare_i(exp, "remaining", owned - consumed, &mut diffs);
        return finish(diffs);
    }
    if exp.get("selfId").is_some() {
        let self_id = i(inputs, "selfId").unwrap_or(0) as i32;
        let Some(def) = resolve_item_skill(self_id) else {
            return Outcome::Unsupported("skill.item_skill_use: item id not in catalog".into());
        };
        compare_item_skill_fields(exp, &def, &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("skill.item_skill_use: unknown vector shape".into())
}

fn skill_hot_mana_hot(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else { return Outcome::Unsupported("missing inputs".into()) };
    let Some(exp) = expected_of(vector) else { return Outcome::Unsupported("missing expected".into()) };
    if exp.get("ticksFired").is_some() {
        let kind = s(inputs, "kind").unwrap_or("hot");
        let (Some(count), Some(interval_ms), Some(elapsed_ms), Some(amount)) = (
            i(inputs, "count"),
            i(inputs, "intervalMs"),
            i(inputs, "elapsedMs"),
            opt_f(inputs, "amount"),
        ) else {
            return Outcome::Unsupported("skill.hot_mana_hot: incomplete tick schedule inputs".into());
        };
        let (Ok(count_u), Ok(interval_u), Ok(elapsed_u)) = (
            u32::try_from(count),
            u64::try_from(interval_ms),
            u64::try_from(elapsed_ms),
        ) else {
            return Outcome::Unsupported("skill.hot_mana_hot: negative tick schedule input".into());
        };
        let hp = opt_f(inputs, "hp").unwrap_or(0.0);
        let max_hp = opt_f(inputs, "maxHp").unwrap_or(0.0);
        let mp = opt_f(inputs, "mp").unwrap_or(0.0);
        let max_mp = opt_f(inputs, "maxMp").unwrap_or(0.0);
        let (fired, final_hp, final_mp) = match kind {
            "hot" | "HOT" => {
                let (f, v) = l2_hot_combat_core::effects::simulate_periodic_heal_schedule(
                    count_u, interval_u, elapsed_u, amount, hp, max_hp,
                );
                (f, v, mp)
            }
            "manaHot" | "MANA_HOT" => {
                let (f, v) = l2_hot_combat_core::effects::simulate_periodic_heal_schedule(
                    count_u, interval_u, elapsed_u, amount, mp, max_mp,
                );
                (f, hp, v)
            }
            _ => return Outcome::Unsupported("skill.hot_mana_hot: unknown tick kind".into()),
        };
        let mut diffs = Vec::new();
        compare_i(exp, "ticksFired", i64::from(fired), &mut diffs);
        if exp.get("hp").is_some() {
            compare_f(exp, "hp", final_hp, &mut diffs);
        }
        if exp.get("mp").is_some() {
            compare_f(exp, "mp", final_mp, &mut diffs);
        }
        return finish(diffs);
    }
    let Some(skill_id) = i(inputs, "skillId") else {
        return Outcome::Unsupported("skill.hot_mana_hot: missing skillId".into());
    };
    let level = i(inputs, "level").unwrap_or(1) as i32;
    let kind = s(inputs, "kind").unwrap_or("HOT");
    let sem = resolve_rule(skill_id as i32, level, "", 0.0, 0.0, false, 0.0);
    let tick = match kind {
        "HOT" => sem.hot,
        "MANA_HOT" => sem.mana_hot,
        _ => None,
    };
    let Some(tick) = tick else {
        return Outcome::Unsupported("skill.hot_mana_hot: skill has no matching tick".into());
    };
    let mut diffs = Vec::new();
    compare_i(exp, "count", i64::from(tick.count), &mut diffs);
    compare_i(exp, "intervalMs", i64::from(tick.interval_ms), &mut diffs);
    let amount = if tick.amount_by_level.is_empty() { tick.amount } else { None };
    compare_opt_f(exp, "amount", amount, &mut diffs);
    let by_level: Vec<f64> = if tick.amount_by_level.is_empty() {
        vec![0.0]
    } else {
        tick.amount_by_level.to_vec()
    };
    compare_num_array(exp, "amountByLevel", &by_level, &mut diffs);
    compare_f(exp, "amountAtLevel", tick.amount.unwrap_or(0.0), &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// sa.weapon_passives (data/Items/weapon_sa.json snapshot + HP-drain correction)
// ---------------------------------------------------------------------------

/// Read a repo-relative JSON data file independently of the process cwd.
fn repo_json_abs(rel: &str) -> Option<Value> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel);
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn weapon_sa_doc() -> Option<&'static Value> {
    static CACHE: OnceLock<Option<Value>> = OnceLock::new();
    CACHE
        .get_or_init(|| repo_json_abs("data/Items/weapon_sa.json"))
        .as_ref()
}

fn sa_weapon_passives(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    let Some(exp) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".into());
    };
    let Some(doc) = weapon_sa_doc() else {
        return Outcome::Unsupported(
            "sa.weapon_passives: cannot read data/Items/weapon_sa.json".into(),
        );
    };
    let Some(weapons) = doc.get("weapons").and_then(Value::as_object) else {
        return Outcome::Unsupported(
            "sa.weapon_passives: weapon_sa.json missing weapons object".into(),
        );
    };
    if inputs.get("audit").is_some() {
        let count = |pred: &dyn Fn(&Value) -> bool| -> i64 {
            weapons.values().filter(|w| pred(w)).count() as i64
        };
        let actual = json!({
            "weaponCount": weapons.len() as i64,
            "passiveCount": count(&|w| w.get("passive").is_some_and(|v| !v.is_null())),
            "inlineStatsCount": count(&|w| {
                w.get("stats")
                    .and_then(Value::as_object)
                    .is_some_and(|m| !m.is_empty())
            }),
            "conditionalCount": count(&|w| {
                w.get("conditionalStats")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty())
            }),
            "oncritCount": count(&|w| w.get("oncrit").is_some_and(|v| !v.is_null())),
            "oncastCount": count(&|w| w.get("oncast").is_some_and(|v| !v.is_null())),
            "cheapShotCount": count(&|w| w.get("cheapShot").is_some_and(|v| !v.is_null())),
            "miserCount": count(&|w| w.get("miser").is_some_and(|v| !v.is_null())),
            "procCount": doc
                .get("procs")
                .and_then(Value::as_object)
                .map_or(0i64, |m| m.len() as i64),
            "attackAngleCount": count(&|w| w.get("attackAngle").is_some_and(|v| !v.is_null())),
        });
        let mut diffs = Vec::new();
        cmp_value("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    let Some(self_id) = i(inputs, "selfId") else {
        return Outcome::Unsupported(
            "sa.weapon_passives: vector missing selfId/audit".into(),
        );
    };
    let Some(w) = weapons.get(&self_id.to_string()) else {
        return Outcome::Unsupported(format!(
            "sa.weapon_passives: weapon {self_id} not in data/Items/weapon_sa.json"
        ));
    };
    let stats = w.get("stats").cloned().unwrap_or_else(|| json!({}));
    let conditional_stats = w
        .get("conditionalStats")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let passive = w.get("passive").cloned().unwrap_or(Value::Null);
    let raw_absorb = stats.get("absorbDam").and_then(as_f64);
    let correction = u32::try_from(self_id)
        .ok()
        .and_then(l2_items_core::equipment_skills::weapon_sa_hp_drain_correction);
    let expected_absorb = raw_absorb.or(correction);
    let hp_drain_correction_applied = raw_absorb.is_none() && correction.is_some();
    let actual = json!({
        "name": w.get("name").and_then(Value::as_str).unwrap_or(""),
        "stats": stats,
        "conditionalStats": conditional_stats,
        "passive": passive,
        "expectedAbsorbDam": expected_absorb,
        "hpDrainCorrectionApplied": hp_drain_correction_applied,
    });
    let mut diffs = Vec::new();
    cmp_value("out", exp, &actual, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// skill.cleanse_cancel_bane (runtime effect-removal selection)
// ---------------------------------------------------------------------------

fn skill_cleanse_cancel_bane(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    if let Some(family) = s(inputs, "family") {
        let Some(expected) = expected_of(vector) else {
            return Outcome::Unsupported("missing expected".into());
        };
        let Some(effects_v) = arr(inputs, "effects") else {
            return Outcome::Unsupported("skill.cleanse_cancel_bane: missing effects".into());
        };
        let entries: Vec<CleanEffectEntry<'_>> = effects_v
            .iter()
            .map(|e| CleanEffectEntry {
                key: s(e, "key").unwrap_or(""),
                category: s(e, "category").unwrap_or(""),
                stack_family: s(e, "stackFamily"),
                kind_type: s(e, "type").unwrap_or(""),
                level: i(e, "level").unwrap_or(0),
                magic_level: i(e, "magicLevel").unwrap_or(0),
                dispellable: b_or(e, "dispellable", true),
                debuff: b_or(e, "debuff", false),
            })
            .collect();
        let sel = select_bane_effects(
            &entries,
            family,
            i(inputs, "level").unwrap_or(0),
            f_or(inputs, "roll", 1.0),
        );
        let mut diffs = Vec::new();
        if let Some(er) = expected.get("removed") {
            let act = json!(sel.removed);
            if er != &act {
                diffs.push(format!("removed: expected {er}, actual {act}"));
            }
        }
        if let Some(ek) = expected.get("kept") {
            let act = json!(sel.kept);
            if ek != &act {
                diffs.push(format!("kept: expected {ek}, actual {act}"));
            }
        }
        compare_f(expected, "rate", sel.rate, &mut diffs);
        return finish(diffs);
    }
    if let Some(options) = inputs.get("options") {
        if let Some(neg_stats_v) = arr(options, "negateStats") {
            let Some(expected) = expected_of(vector) else {
                return Outcome::Unsupported("missing expected".into());
            };
            let Some(effects_v) = arr(inputs, "effects") else {
                return Outcome::Unsupported("skill.cleanse_cancel_bane: missing effects".into());
            };
            let entries: Vec<CleanEffectEntry<'_>> = effects_v
                .iter()
                .map(|e| CleanEffectEntry {
                    key: s(e, "key").unwrap_or(""),
                    category: s(e, "category").unwrap_or(""),
                    stack_family: s(e, "stackFamily"),
                    kind_type: s(e, "type").unwrap_or(""),
                    level: i(e, "level").unwrap_or(0),
                    magic_level: i(e, "magicLevel").unwrap_or(0),
                    dispellable: b_or(e, "dispellable", true),
                    debuff: b_or(e, "debuff", false),
                })
                .collect();
            let stats: Vec<&str> = neg_stats_v.iter().filter_map(Value::as_str).collect();
            let sel = select_negate_effects(
                &entries,
                &stats,
                i(options, "negatePower").unwrap_or(0),
                b_or(options, "landed", true),
            );
            let mut diffs = Vec::new();
            if let Some(er) = expected.get("removed") {
                let act = json!(sel.removed);
                if er != &act {
                    diffs.push(format!("removed: expected {er}, actual {act}"));
                }
            }
            if let Some(ek) = expected.get("kept") {
                let act = json!(sel.kept);
                if ek != &act {
                    diffs.push(format!("kept: expected {ek}, actual {act}"));
                }
            }
            if let Some(ea) = expected.get("attempts") {
                let act = json!([]);
                if ea != &act {
                    diffs.push(format!("attempts: expected {ea}, actual {act}"));
                }
            }
            return finish(diffs);
        }
        if options.get("category").is_some()
            || options.get("skillId").is_some()
            || options.get("maxLevel").is_some()
        {
            let Some(expected) = expected_of(vector) else {
                return Outcome::Unsupported("missing expected".into());
            };
            if expected.get("removed").is_none() && expected.get("kept").is_none() {
                return Outcome::Unsupported("skill.cleanse_cancel_bane: missing expected removed/kept".into());
            }
            let Some(effects) = inputs.get("effects").and_then(Value::as_array) else {
                return Outcome::Unsupported("skill.cleanse_cancel_bane: missing effects array".into());
            };
            let opt_cat = match options.get("category") {
                None | Some(Value::Null) => None,
                Some(Value::String(st)) => Some(st.as_str()),
                Some(_) => {
                    return Outcome::Unsupported("skill.cleanse_cancel_bane: invalid category".into());
                }
            };
            let opt_sid = match options.get("skillId") {
                None | Some(Value::Null) => None,
                Some(v) => match as_i64(v).and_then(|n| i32::try_from(n).ok()) {
                    Some(id) => Some(id),
                    None => return Outcome::Unsupported("skill.cleanse_cancel_bane: invalid skillId".into()),
                },
            };
            let opt_max_lv = match options.get("maxLevel") {
                None | Some(Value::Null) => None,
                Some(v) => match as_i64(v).and_then(|n| i32::try_from(n).ok()) {
                    Some(lv) => Some(lv),
                    None => return Outcome::Unsupported("skill.cleanse_cancel_bane: invalid maxLevel".into()),
                },
            };
            let mut removed = Vec::new();
            let mut kept = Vec::new();
            for eff in effects {
                let Some(key) = eff.get("key").and_then(Value::as_str) else {
                    return Outcome::Unsupported("skill.cleanse_cancel_bane: invalid effect key".into());
                };
                let Some(cat) = eff.get("category").and_then(Value::as_str) else {
                    return Outcome::Unsupported("skill.cleanse_cancel_bane: invalid effect category".into());
                };
                let Some(sid) = eff
                    .get("skillId")
                    .and_then(as_i64)
                    .and_then(|n| i32::try_from(n).ok())
                else {
                    return Outcome::Unsupported("skill.cleanse_cancel_bane: invalid effect skillId".into());
                };
                let Some(lv) = eff
                    .get("level")
                    .and_then(as_i64)
                    .and_then(|n| i32::try_from(n).ok())
                else {
                    return Outcome::Unsupported("skill.cleanse_cancel_bane: invalid effect level".into());
                };
                if l2_skills_core::lifecycle::cleanse_matches(
                    key, cat, sid, lv, opt_cat, opt_sid, opt_max_lv,
                ) {
                    removed.push(Value::String(key.to_string()));
                } else {
                    kept.push(Value::String(key.to_string()));
                }
            }
            let mut diffs = Vec::new();
            if let Some(exp_rem) = expected.get("removed") {
                let act_rem = Value::Array(removed);
                if exp_rem != &act_rem {
                    diffs.push(format!("removed: expected {exp_rem}, actual {act_rem}"));
                }
            }
            if let Some(exp_kept) = expected.get("kept") {
                let act_kept = Value::Array(kept);
                if exp_kept != &act_kept {
                    diffs.push(format!("kept: expected {exp_kept}, actual {act_kept}"));
                }
            }
            return finish(diffs);
        }
        if options.get("rolls").is_some()
            || options.get("maxCancelled").is_some()
            || options.get("landed").is_some()
        {
            let Some(expected) = expected_of(vector) else {
                return Outcome::Unsupported("missing expected".into());
            };
            let Some(effects_v) = arr(inputs, "effects") else {
                return Outcome::Unsupported("skill.cleanse_cancel_bane: missing effects".into());
            };
            let entries: Vec<CleanEffectEntry<'_>> = effects_v
                .iter()
                .map(|e| CleanEffectEntry {
                    key: s(e, "key").unwrap_or(""),
                    category: s(e, "category").unwrap_or(""),
                    stack_family: s(e, "stackFamily"),
                    kind_type: s(e, "type").unwrap_or(""),
                    level: i(e, "level").unwrap_or(0),
                    magic_level: i(e, "magicLevel").unwrap_or(0),
                    dispellable: b_or(e, "dispellable", true),
                    debuff: b_or(e, "debuff", false),
                })
                .collect();
            let rolls: Vec<f64> = arr(options, "rolls")
                .map(|vs| vs.iter().filter_map(as_f64).collect())
                .unwrap_or_default();
            let max_c = u(options, "maxCancelled").unwrap_or(0) as usize;
            let sel = select_cancel_effects_with_vuln(
                &entries,
                max_c,
                &rolls,
                b_or(options, "landed", true),
                0.0,
                1.0,
            );
            let mut diffs = Vec::new();
            if let Some(er) = expected.get("removed") {
                let act = json!(sel.removed);
                if er != &act {
                    diffs.push(format!("removed: expected {er}, actual {act}"));
                }
            }
            if let Some(ek) = expected.get("kept") {
                let act = json!(sel.kept);
                if ek != &act {
                    diffs.push(format!("kept: expected {ek}, actual {act}"));
                }
            }
            if let Some(ea) = expected.get("attempts") {
                let act: Vec<Value> = sel
                    .attempts
                    .iter()
                    .map(|a| {
                        json!({
                            "key": a.key,
                            "level": a.level,
                            "rate": a.rate,
                            "roll": a.roll,
                            "hit": a.hit,
                        })
                    })
                    .collect();
                cmp_value("attempts", ea, &Value::Array(act), &mut diffs);
            }
            return finish(diffs);
        }
    }
    Outcome::Unsupported(
        "skill.cleanse_cancel_bane: unknown effect-removal shape; no public pure function evaluates cleanse/cancel/bane over direct effects/options"
            .into(),
    )
}

// ---------------------------------------------------------------------------
// skillreq.conditions_and_reagents (runtime requirement/charge/reagent gates)
// ---------------------------------------------------------------------------

fn skillreq_conditions_and_reagents(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    if let Some(op_val) = inputs.get("op") {
        let Some(op) = op_val.as_str() else {
            return Outcome::Unsupported("skillreq.conditions_and_reagents: invalid non-string op".into());
        };
        let Some(expected) = expected_of(vector) else {
            return Outcome::Unsupported("missing expected".into());
        };
        let Some(current) = inputs
            .get("current")
            .and_then(as_i64)
            .and_then(|n| i32::try_from(n).ok())
        else {
            return Outcome::Unsupported("skillreq.conditions_and_reagents: invalid current charges".into());
        };
        let mut diffs = Vec::new();
        match op {
            "add" => {
                let Some(max) = inputs
                    .get("max")
                    .and_then(as_i64)
                    .and_then(|n| i32::try_from(n).ok())
                else {
                    return Outcome::Unsupported("skillreq.conditions_and_reagents: invalid max charges".into());
                };
                if expected.get("charges").is_none() {
                    return Outcome::Unsupported("skillreq.conditions_and_reagents: missing expected.charges".into());
                }
                let next = l2_skills_core::lifecycle::next_charge_add(current, 1, max);
                if let Some(v) = expected.get("charges") {
                    match as_i64(v) {
                        Some(x) => cmp_i("charges", x, i64::from(next), &mut diffs),
                        None => diffs.push(format!("charges: expected int {v}")),
                    }
                }
                if let Some(v) = expected.get("expiryMs") {
                    match as_u64(v) {
                        Some(x) => cmp_u("expiryMs", x, l2_skills_core::lifecycle::CHARGE_EXPIRY_MS, &mut diffs),
                        None => diffs.push(format!("expiryMs: expected uint {v}")),
                    }
                }
                return finish(diffs);
            }
            "consume" => {
                let Some(need) = inputs
                    .get("need")
                    .and_then(as_i64)
                    .and_then(|n| i32::try_from(n).ok())
                else {
                    return Outcome::Unsupported("skillreq.conditions_and_reagents: invalid need charges".into());
                };
                if expected.get("allowed").is_none() && expected.get("charges").is_none() {
                    return Outcome::Unsupported("skillreq.conditions_and_reagents: missing expected allowed/charges".into());
                }
                let (allowed, next) = l2_skills_core::lifecycle::next_charge_consume(current, need);
                if let Some(v) = expected.get("allowed") {
                    match v.as_bool() {
                        Some(x) => cmp_b("allowed", x, allowed, &mut diffs),
                        None => diffs.push(format!("allowed: expected bool {v}")),
                    }
                }
                if let Some(v) = expected.get("charges") {
                    match as_i64(v) {
                        Some(x) => cmp_i("charges", x, i64::from(next), &mut diffs),
                        None => diffs.push(format!("charges: expected int {v}")),
                    }
                }
                return finish(diffs);
            }
            "expire" | "death" => {
                let (next_charges, _) = l2_skills_core::lifecycle::clear_charges_state();
                if let Some(v) = expected.get("charges") {
                    match as_i64(v) {
                        Some(x) => cmp_i("charges", x, i64::from(next_charges), &mut diffs),
                        None => diffs.push(format!("charges: expected int {v}")),
                    }
                } else {
                    return Outcome::Unsupported(
                        "skillreq.conditions_and_reagents: missing expected.charges".into(),
                    );
                }
                return finish(diffs);
            }
            _ => {
                return Outcome::Unsupported(format!(
                    "skillreq.conditions_and_reagents: unknown charge op {op}"
                ));
            }
        }
    }
    if let (Some(state_obj), Some(req_obj)) = (
        inputs.get("state").and_then(Value::as_object),
        inputs.get("requirements").and_then(Value::as_object),
    ) {
        let Some(expected) = expected_of(vector) else {
            return Outcome::Unsupported("missing expected".into());
        };
        if expected.get("allowed").is_none()
            && expected.get("reason").is_none()
            && expected.get("message").is_none()
            && expected.get("weaponMask").is_none()
        {
            return Outcome::Unsupported(
                "skillreq.conditions_and_reagents: missing expected allowed/reason/message/weaponMask"
                    .into(),
            );
        }
        let weapon_kind = state_obj
            .get("weaponKind")
            .and_then(Value::as_str)
            .unwrap_or("");
        let has_shield = state_obj
            .get("hasShield")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let weapon_slot = if weapon_kind.is_empty() { None } else { Some(7) };
        let weapon_mask =
            l2_skills_core::weapon_mask::compute_weapon_mask(weapon_kind, weapon_slot, has_shield);
        let st = l2_skills_core::lifecycle::SkillRequirementState {
            skill_id: state_obj
                .get("skillId")
                .and_then(as_i64)
                .and_then(|n| i32::try_from(n).ok()),
            hp: state_obj.get("hp").and_then(as_f64).unwrap_or(0.0),
            max_hp: state_obj.get("maxHp").and_then(as_f64).unwrap_or(0.0),
            is_summon: state_obj
                .get("isSummon")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            mounted: state_obj
                .get("mounted")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            summon_valid: state_obj
                .get("summonValid")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            item_count: state_obj.get("itemCount").and_then(as_i64).unwrap_or(0),
            material_count: state_obj
                .get("materialCount")
                .and_then(as_i64)
                .unwrap_or(0),
            charges: state_obj
                .get("charges")
                .and_then(as_i64)
                .and_then(|n| i32::try_from(n).ok())
                .unwrap_or(0),
            weapon_mask,
            has_shield,
            seated: state_obj
                .get("seated")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            clan_leader: state_obj
                .get("clanLeader")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            elemental_seeds: state_obj
                .get("elementalSeeds")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            is_night: state_obj
                .get("isNight")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            siege_attacker: state_obj
                .get("siegeAttacker")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            in_restricted_territory: state_obj
                .get("inRestrictedTerritory")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            ..Default::default()
        };
        let req = l2_skills_core::lifecycle::SkillRequirementInput {
            hp_cost: req_obj.get("hpCost").and_then(as_f64),
            spell: req_obj
                .get("spell")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            summon: req_obj
                .get("summon")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            generic_reagent: req_obj
                .get("genericReagent")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            item_count: req_obj.get("itemCount").and_then(as_i64).unwrap_or(0),
            create_item_material: req_obj
                .get("createItemMaterial")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            material_count: req_obj.get("materialCount").and_then(as_i64).unwrap_or(0),
            charges: req_obj
                .get("charges")
                .and_then(as_i64)
                .and_then(|n| i32::try_from(n).ok())
                .unwrap_or(0),
            weapons_allowed: req_obj
                .get("weaponsAllowed")
                .and_then(as_i64)
                .and_then(|n| i32::try_from(n).ok()),
            shield: req_obj
                .get("shield")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            standing: req_obj
                .get("standing")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            hp_percent_at_most: req_obj.get("hpPercentAtMost").and_then(as_f64),
            clan_leader: req_obj
                .get("clanLeader")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            elemental_seeds: req_obj
                .get("elementalSeeds")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            night: req_obj
                .get("night")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            siege_attacker: req_obj
                .get("siegeAttacker")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            not_territory: req_obj
                .get("notTerritory")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            ..Default::default()
        };
        let failure = l2_skills_core::lifecycle::evaluate_active_skill_requirements(&st, &req);
        let allowed = failure.is_none();
        let reason = failure.as_ref().map(|f| f.reason);
        let message = failure.as_ref().map(|f| f.message.as_str());
        let mut diffs = Vec::new();
        if let Some(v) = expected.get("allowed") {
            match v.as_bool() {
                Some(x) => cmp_b("allowed", x, allowed, &mut diffs),
                None => diffs.push(format!("allowed: expected bool {v}")),
            }
        }
        if let Some(v) = expected.get("reason") {
            match v {
                Value::Null => {
                    if reason.is_some() {
                        diffs.push(format!("reason: expected null, actual {reason:?}"));
                    }
                }
                Value::String(s) => {
                    if reason != Some(s.as_str()) {
                        diffs.push(format!("reason: expected Some({s:?}), actual {reason:?}"));
                    }
                }
                _ => diffs.push(format!("reason: expected string or null, got {v}")),
            }
        }
        if let Some(v) = expected.get("message") {
            match v {
                Value::Null => {
                    if message.is_some() {
                        diffs.push(format!("message: expected null, actual {message:?}"));
                    }
                }
                Value::String(s) => {
                    if message != Some(s.as_str()) {
                        diffs.push(format!("message: expected Some({s:?}), actual {message:?}"));
                    }
                }
                _ => diffs.push(format!("message: expected string or null, got {v}")),
            }
        }
        if let Some(v) = expected.get("weaponMask") {
            match as_i64(v) {
                Some(x) => cmp_i("weaponMask", x, i64::from(weapon_mask), &mut diffs),
                None => diffs.push(format!("weaponMask: expected int {v}")),
            }
        }
        return finish(diffs);
    }
    if inputs.get("createItem").and_then(Value::as_bool) == Some(true) {
        let Some(expected) = expected_of(vector) else {
            return Outcome::Unsupported("missing expected".into());
        };
        if expected.get("allowed").is_none()
            && expected.get("materialConsumed").is_none()
            && expected.get("productsCreated").is_none()
            && expected.get("itemConsumed").is_none()
        {
            return Outcome::Unsupported(
                "skillreq.conditions_and_reagents: missing expected createItem fields".into(),
            );
        }
        let success = inputs
            .get("success")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mat_count = inputs.get("materialCount").and_then(as_i64).unwrap_or(0);
        let mat_req = inputs
            .get("materialRequired")
            .and_then(as_i64)
            .unwrap_or(0);
        let prod_count = inputs.get("productCount").and_then(as_i64).unwrap_or(0);
        let (allowed, mat_consumed, products_created, item_consumed) =
            l2_skills_core::lifecycle::resolve_create_item_outcome(
                success, mat_count, mat_req, prod_count,
            );
        let mut diffs = Vec::new();
        if let Some(v) = expected.get("allowed") {
            match v.as_bool() {
                Some(x) => cmp_b("allowed", x, allowed, &mut diffs),
                None => diffs.push(format!("allowed: expected bool {v}")),
            }
        }
        if let Some(v) = expected.get("materialConsumed") {
            match as_i64(v) {
                Some(x) => cmp_i("materialConsumed", x, mat_consumed, &mut diffs),
                None => diffs.push(format!("materialConsumed: expected int {v}")),
            }
        }
        if let Some(v) = expected.get("productsCreated") {
            match as_i64(v) {
                Some(x) => cmp_i("productsCreated", x, products_created, &mut diffs),
                None => diffs.push(format!("productsCreated: expected int {v}")),
            }
        }
        if let Some(v) = expected.get("itemConsumed") {
            match as_i64(v) {
                Some(x) => cmp_i("itemConsumed", x, item_consumed, &mut diffs),
                None => diffs.push(format!("itemConsumed: expected int {v}")),
            }
        }
        return finish(diffs);
    }
    if let Some(skill_type) = inputs.get("skillType").and_then(Value::as_str) {
        let Some(expected) = expected_of(vector) else {
            return Outcome::Unsupported("missing expected".into());
        };
        if expected.get("itemConsumed").is_none() && expected.get("remaining").is_none() {
            return Outcome::Unsupported(
                "skillreq.conditions_and_reagents: missing expected itemConsumed/remaining".into(),
            );
        }
        let success = inputs
            .get("success")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let item_count = inputs.get("itemCount").and_then(as_i64).unwrap_or(0);
        let required = inputs.get("required").and_then(as_i64).unwrap_or(0);
        let should_consume = inputs
            .get("shouldConsume")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let (consumed, remaining) = l2_skills_core::lifecycle::resolve_skill_reagent_outcome(
            skill_type,
            success,
            item_count,
            required,
            should_consume,
        );
        let mut diffs = Vec::new();
        if let Some(v) = expected.get("itemConsumed") {
            match as_i64(v) {
                Some(x) => cmp_i("itemConsumed", x, consumed, &mut diffs),
                None => diffs.push(format!("itemConsumed: expected int {v}")),
            }
        }
        if let Some(v) = expected.get("remaining") {
            match as_i64(v) {
                Some(x) => cmp_i("remaining", x, remaining, &mut diffs),
                None => diffs.push(format!("remaining: expected int {v}")),
            }
        }
        return finish(diffs);
    }
    Outcome::Unsupported("skillreq.conditions_and_reagents: unknown vector shape".into())
}

// ---------------------------------------------------------------------------
// summon.servitor_lifecycle (rule-table audit + active skill data snapshot)
// ---------------------------------------------------------------------------

fn summon_servitor_lifecycle(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    let Some(exp) = expected_of(vector) else {
        return Outcome::Unsupported("missing expected".into());
    };
    if inputs.get("audit").is_some() {
        use l2_skills_core::skill_rules::resolve_rule;
        use l2_skills_core::skill_rules_data::RULES;
        let mut ids: Vec<i64> = RULES
            .iter()
            .filter(|entry| {
                resolve_rule(entry.skill_id, 1, "", 0.0, 0.0, false, 0.0).skill_type == "summon"
            })
            .map(|entry| i64::from(entry.skill_id))
            .collect();
        ids.sort_unstable();
        let actual = json!({
            "summonCount": ids.len() as i64,
            "summonSkillIds": ids,
        });
        let mut diffs = Vec::new();
        cmp_value("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    if let Some(skill_id) = i(inputs, "skillId") {
        // Expected values are a data snapshot of data/Skills/Active/active.json
        // (the skill-level mp/item/power table only lives in l2-server's
        // private data_loader; same read-only data read as d1 sp.give_sp_skill).
        let Some(active) = repo_json_abs("data/Skills/Active/active.json") else {
            return Outcome::Unsupported(
                "summon.servitor_lifecycle: cannot read data/Skills/Active/active.json".into(),
            );
        };
        let Some(rows) = active.as_array() else {
            return Outcome::Unsupported(
                "summon.servitor_lifecycle: active.json is not an array".into(),
            );
        };
        let Some(row) = rows
            .iter()
            .find(|r| i(r, "selfId") == Some(skill_id) || i(r, "id") == Some(skill_id))
        else {
            return Outcome::Unsupported(format!(
                "summon.servitor_lifecycle: skill {skill_id} not found in active.json"
            ));
        };
        let levels = row
            .get("levels")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let first = levels.first().cloned().unwrap_or(Value::Null);
        let actual = json!({
            "name": row
                .get("template")
                .and_then(|t| s(t, "name"))
                .unwrap_or(""),
            "levelCount": levels.len() as i64,
            "firstLevel": {
                "mp": i(&first, "mp").unwrap_or(0),
                "itemId": i(&first, "itemId").unwrap_or(0),
                "itemCount": i(&first, "itemCount").unwrap_or(0),
                "power": i(&first, "power").unwrap_or(0),
            },
        });
        let mut diffs = Vec::new();
        cmp_value("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    if inputs.get("actions").is_some() {
        let Some(root) = d3_repo_root() else {
            return Outcome::Unsupported("summon.servitor_lifecycle: repo root unavailable".into());
        };
        let probe = match l2_server::game_server::probe_summon_action_dispatch(&root.join("data")) {
            Ok(p) => p,
            Err(e) => return Outcome::Unsupported(format!("summon.servitor_lifecycle: {e}")),
        };
        let actual = json!({
            "follow": probe.follow_actions,
            "stop": probe.stop_actions,
            "unsummon": probe.unsummon_actions,
            "moveToPawn": probe.move_to_pawn_actions,
            "servitorSkillActions": probe.skill_actions_dispatched,
            "unknownActionPackets": probe.unknown_action_emitted_packets,
        });
        let mut diffs = Vec::new();
        cmp_value("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("summon.servitor_lifecycle: unknown vector shape".into())
}

// ---------------------------------------------------------------------------
// RTO-05 A6 combat advisory adapters (7 rules)
// ---------------------------------------------------------------------------

fn shield_code_name(code: u8) -> &'static str {
    if code == SHIELD_DEFENSE_PERFECT_BLOCK {
        "perfect"
    } else if code == SHIELD_DEFENSE_SUCCEED {
        "succeed"
    } else {
        "failed"
    }
}

fn combat_view_from_json(v: &Value) -> CombatView {
    CombatView {
        p_atk: opt_f(v, "pAtk").unwrap_or(0.0),
        p_atk_rnd: opt_f(v, "pAtkRnd").unwrap_or(0.0),
        m_atk: opt_f(v, "mAtk").unwrap_or(0.0),
        p_def: opt_f(v, "pDef").unwrap_or(0.0),
        m_def: opt_f(v, "mDef").unwrap_or(0.0),
        crit_rate: opt_f(v, "critRate").unwrap_or(0.0),
        crit_damage_mul: opt_f(v, "critDamageMul").unwrap_or(1.0),
        crit_damage_add: opt_f(v, "critDamageAdd").unwrap_or(0.0),
        m_crit_rate: opt_f(v, "mCritRate").unwrap_or(0.0),
        dex: opt_f(v, "dex").unwrap_or(20.0),
        shield_p_def: opt_f(v, "shieldPDef").unwrap_or(0.0),
        shield_rate: opt_f(v, "shieldRate").unwrap_or(0.0),
    }
}

fn parse_rolls(rolls_v: &[Value]) -> Option<Vec<f64>> {
    rolls_v.iter().map(|x| x.as_f64()).collect()
}

fn hit_shield_block(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("hit.shield_block: missing inputs/expected".into());
    };
    let (Some(sr), Some(dex), Some(facing), Some(bow)) = (
        opt_f(inputs, "shieldRate"),
        opt_f(inputs, "dex"),
        b(inputs, "facing"),
        b(inputs, "bow"),
    ) else {
        return Outcome::Unsupported("hit.shield_block: missing base shield inputs".into());
    };
    let mut diffs = Vec::new();
    if let Some(exp_rate) = opt_f(exp, "rate") {
        cmp_f("rate", exp_rate, shield_block_rate(sr, dex, facing, bow), &mut diffs);
        return finish(diffs);
    }
    if let (Some(ep), Some(es)) = (opt_f(exp, "perfect"), opt_f(exp, "succeed")) {
        let (perfect, succeed) = if let Some(df) = opt_f(inputs, "targetDexFactor") {
            c4_shield_chances(sr, df, facing, bow)
        } else {
            shield_chances(sr, dex, facing, bow)
        };
        cmp_f("perfect", ep, perfect, &mut diffs);
        cmp_f("succeed", es, succeed, &mut diffs);
        return finish(diffs);
    }
    if let (Some(rolls_v), Some(exp_out)) = (arr(inputs, "rolls"), s(exp, "outcome")) {
        let Some(rolls) = parse_rolls(rolls_v) else {
            return Outcome::Unsupported("hit.shield_block: non-numeric roll entry".into());
        };
        let actual = if let Some(df) = opt_f(inputs, "targetDexFactor") {
            let rb = rolls.first().copied().unwrap_or(0.5);
            let rp = rolls.get(1).copied().unwrap_or(0.5);
            shield_code_name(c4_roll_shield(sr, df, facing, bow, rb, rp))
        } else {
            let mut rng = SliceRng::new(&rolls, 0.5);
            shield_code_name(roll_shield_use(sr, dex, facing, bow, &mut rng))
        };
        cmp_s("outcome", exp_out, actual, &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("hit.shield_block: unknown vector shape".into())
}

fn damage_physical_formula(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("damage.physical_formula: missing inputs/expected".into());
    };
    let (Some(p_atk), Some(p_atk_rnd), Some(p_def), Some(spread_roll)) = (
        opt_f(inputs, "pAtk"),
        opt_f(inputs, "pAtkRnd"),
        opt_f(inputs, "pDef"),
        opt_f(inputs, "spreadRoll"),
    ) else {
        return Outcome::Unsupported("damage.physical_formula: missing base melee inputs".into());
    };
    let critical = b(inputs, "critical").unwrap_or(false);
    let soulshot = b(inputs, "soulshot").unwrap_or(false);
    let skill_power = opt_f(inputs, "skillPower").unwrap_or(0.0);
    let crit_mul = opt_f(inputs, "critDamageMul")
        .or_else(|| opt_f(inputs, "critMul"))
        .unwrap_or(1.0);
    let crit_add = opt_f(inputs, "critDamageAdd")
        .or_else(|| opt_f(inputs, "critAdd"))
        .unwrap_or(0.0);
    let raw = c4_calc_melee_damage(
        p_atk,
        p_atk_rnd,
        p_def,
        critical,
        soulshot,
        skill_power,
        crit_mul,
        crit_add,
        spread_roll,
    );
    let rounded = js_round(raw);
    let mut diffs = Vec::new();
    if let Some(er) = opt_f(exp, "raw") {
        cmp_f("raw", er, raw, &mut diffs);
    }
    if let Some(erd) = opt_f(exp, "rounded") {
        cmp_f("rounded", erd, rounded, &mut diffs);
    }
    if let Some(en) = opt_f(exp, "nativeDamage") {
        cmp_f("nativeDamage", en, rounded.max(0.0), &mut diffs);
    }
    if let Some(ed) = opt_f(exp, "damage") {
        cmp_f("damage", ed, raw.trunc().max(0.0), &mut diffs);
    }
    finish(diffs)
}

fn damage_physical_skill_resolution(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported(
            "damage.physical_skill_resolution: missing inputs/expected".into(),
        );
    };
    let (Some(att_v), Some(def_v), Some(opt_v), Some(rolls_v)) = (
        inputs.get("attacker"),
        inputs.get("defender"),
        inputs.get("options"),
        arr(inputs, "rolls"),
    ) else {
        return Outcome::Unsupported(
            "damage.physical_skill_resolution: missing attacker/defender/options/rolls".into(),
        );
    };
    let attacker = combat_view_from_json(att_v);
    let defender = combat_view_from_json(def_v);
    let power = opt_f(opt_v, "power").unwrap_or(0.0);
    let blow = b(opt_v, "blow").unwrap_or(false);
    let soulshot = b(opt_v, "soulshot").unwrap_or(false);
    let facing = b(opt_v, "facing").unwrap_or(true);
    let bow = b(opt_v, "bow").unwrap_or(false);
    let modifier = opt_f(opt_v, "modifier").unwrap_or(1.0);
    let base_crit_rate = opt_f(opt_v, "baseCritRate").unwrap_or(0.0);
    let str_val = opt_f(att_v, "str").unwrap_or(40.0);
    let skill_crit_rate = cold_physical_skill_crit_rate(base_crit_rate, str_val);
    let Some(rolls) = parse_rolls(rolls_v) else {
        return Outcome::Unsupported(
            "damage.physical_skill_resolution: non-numeric roll entry".into(),
        );
    };
    let roll_block = rolls.first().copied().unwrap_or(0.5);
    let roll_perfect = rolls.get(1).copied().unwrap_or(0.5);
    let roll_spread = rolls.get(2).copied().unwrap_or(0.5);
    let roll_crit = rolls.get(3).copied().unwrap_or(0.5);
    let dex_i32 = if defender.dex.is_finite() {
        defender.dex.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32
    } else {
        20
    };
    let dex_factor = base_stat_mod(STAT_DEX, dex_i32);
    let shield = c4_roll_shield(
        defender.shield_rate,
        dex_factor,
        facing,
        bow,
        roll_block,
        roll_perfect,
    );
    let effective_p_def = defender.p_def
        + if shield == SHIELD_DEFENSE_SUCCEED {
            defender.shield_p_def
        } else {
            0.0
        };
    let (damage, critical) = if shield == SHIELD_DEFENSE_PERFECT_BLOCK {
        (1.0, false)
    } else {
        let rnd = attacker.p_atk_rnd.max(0.0);
        let spread = 1.0 + (2.0 * roll_spread.clamp(0.0, 1.0) - 1.0) * (rnd / 100.0);
        let raw = if blow {
            c4_blow_raw_damage(
                attacker.p_atk,
                power,
                if soulshot { 2.0 } else { 1.0 },
                spread,
                attacker.crit_damage_mul,
                1.0,
                0.0,
                attacker.crit_damage_add,
                1.0,
                1.0,
                1.0,
                0.0,
                effective_p_def,
                false,
                false,
            )
        } else {
            c4_calc_melee_damage(
                attacker.p_atk,
                attacker.p_atk_rnd,
                effective_p_def,
                false,
                soulshot,
                power,
                attacker.crit_damage_mul,
                attacker.crit_damage_add,
                roll_spread,
            )
        };
        let critical = skill_crit_rate > 0.0 && roll_crit * 1000.0 < skill_crit_rate;
        let scaled = raw * modifier * if critical { 2.0 } else { 1.0 };
        (scaled.trunc().max(0.0), critical)
    };
    let mut diffs = Vec::new();
    if let Some(ed) = opt_f(exp, "damage") {
        cmp_f("damage", ed, damage, &mut diffs);
    }
    if let Some(ec) = b(exp, "critical") {
        cmp_b("critical", ec, critical, &mut diffs);
    }
    if let Some(es) = s(exp, "shield") {
        cmp_s("shield", es, shield_code_name(shield), &mut diffs);
    }
    if let Some(ep) = opt_f(exp, "effectivePDef") {
        cmp_f("effectivePDef", ep, effective_p_def, &mut diffs);
    }
    if let Some(er) = opt_f(exp, "skillCritRate") {
        cmp_f("skillCritRate", er, skill_crit_rate, &mut diffs);
    }
    finish(diffs)
}

fn damage_blow_formula(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("damage.blow_formula: missing inputs/expected".into());
    };
    let (Some(p_atk), Some(power), Some(p_def)) = (
        opt_f(inputs, "pAtk"),
        opt_f(inputs, "power"),
        opt_f(inputs, "pDef"),
    ) else {
        return Outcome::Unsupported("damage.blow_formula: missing pAtk/power/pDef".into());
    };
    let (Ok(critical_opt), Ok(target_is_player_opt)) = (
        opt_b_strict(inputs, "critical"),
        opt_b_strict(inputs, "targetIsPlayer"),
    ) else {
        return Outcome::Unsupported("damage.blow_formula: non-bool critical/targetIsPlayer".into());
    };
    let mut critical = critical_opt.unwrap_or(false);
    let target_is_player = target_is_player_opt.unwrap_or(false);
    let mut crit_chance_pct = None;
    if let (Some(dex_factor), Some(crit_param), Some(roll)) = (
        opt_f(inputs, "dexFactor"),
        opt_f(inputs, "critParam"),
        opt_f(inputs, "roll"),
    ) {
        let pct = c4_blow_crit_chance_pct(dex_factor, crit_param);
        crit_chance_pct = Some(pct);
        if !critical {
            critical = c4_blow_crit_rolls(dex_factor, crit_param, roll);
        }
    } else if inputs.get("roll").is_some() || exp.get("critChancePct").is_some() {
        return Outcome::Unsupported("damage.blow_formula: missing dexFactor/critParam/roll".into());
    }
    let raw_no_crit = if inputs.get("burst").is_some()
        || inputs.get("positionalCritMul").is_some()
        || inputs.get("shieldPDef").is_some()
    {
        c4_blow_raw_damage(
            p_atk,
            power,
            opt_f(inputs, "burst").unwrap_or(1.0),
            opt_f(inputs, "spread").unwrap_or(1.0),
            opt_f(inputs, "critDamage").unwrap_or(1.0),
            opt_f(inputs, "positionalCritMul").unwrap_or(1.0),
            opt_f(inputs, "positionalCritAdd").unwrap_or(0.0),
            opt_f(inputs, "critAdd").unwrap_or(0.0),
            opt_f(inputs, "targetMod").unwrap_or(1.0),
            opt_f(inputs, "attributeMod").unwrap_or(1.0),
            opt_f(inputs, "pvpMod").unwrap_or(1.0),
            opt_f(inputs, "shieldPDef").unwrap_or(0.0),
            p_def,
            target_is_player,
            false,
        )
    } else {
        cold_calc_blow_damage(
            p_atk,
            0.0,
            p_def,
            power,
            false,
            opt_f(inputs, "critDamage").unwrap_or(1.0),
            opt_f(inputs, "critAdd").unwrap_or(0.0),
            0.0,
        )
    };
    let raw_expected_field = if inputs.get("roll").is_some() {
        raw_no_crit
    } else if critical {
        2.0 * raw_no_crit
    } else {
        raw_no_crit
    };
    let final_raw = if critical { 2.0 * raw_no_crit } else { raw_no_crit };
    if exp.as_object().is_none_or(|m| m.is_empty()) {
        return Outcome::Unsupported("damage.blow_formula: empty expected object".into());
    }
    let mut diffs = Vec::new();
    let mut checked = 0usize;
    if let Some(v) = exp.get("raw") {
        let Some(er) = as_f64(v) else {
            return Outcome::Unsupported("damage.blow_formula: non-numeric expected.raw".into());
        };
        cmp_f("raw", er, raw_expected_field, &mut diffs);
        checked += 1;
    }
    if let Some(v) = exp.get("damage") {
        let Some(ed) = as_f64(v) else {
            return Outcome::Unsupported("damage.blow_formula: non-numeric expected.damage".into());
        };
        cmp_f("damage", ed, js_round(final_raw), &mut diffs);
        checked += 1;
    }
    if let Some(v) = exp.get("critical") {
        let Some(ec) = v.as_bool() else {
            return Outcome::Unsupported("damage.blow_formula: non-bool expected.critical".into());
        };
        if ec != critical {
            diffs.push(format!("critical: expected {ec}, actual {critical}"));
        }
        checked += 1;
    }
    if let Some(v) = exp.get("critChancePct") {
        let Some(ep) = as_f64(v) else {
            return Outcome::Unsupported("damage.blow_formula: non-numeric expected.critChancePct".into());
        };
        match crit_chance_pct {
            Some(ap) => cmp_f("critChancePct", ep, ap, &mut diffs),
            None => diffs.push(format!("critChancePct: expected {ep}, actual none")),
        }
        checked += 1;
    }
    if checked == 0 {
        return Outcome::Unsupported("damage.blow_formula: no recognized expected fields".into());
    }
    finish(diffs)
}

fn damage_magic_formula(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("damage.magic_formula: missing inputs/expected".into());
    };
    let (Some(m_atk), Some(power), Some(m_def)) = (
        opt_f(inputs, "mAtk"),
        opt_f(inputs, "power"),
        opt_f(inputs, "mDef"),
    ) else {
        return Outcome::Unsupported("damage.magic_formula: missing mAtk/power/mDef".into());
    };
    let spiritshot = b(inputs, "spiritshot").unwrap_or(false);
    let blessed = b(inputs, "blessedSpiritshot").unwrap_or(false);
    let magic_crit = b(inputs, "magicCritical").unwrap_or(false);
    let raw = calc_magic_damage(m_atk, power, m_def, spiritshot, blessed, magic_crit);
    let rounded = js_round(raw);
    let mut diffs = Vec::new();
    if let Some(er) = opt_f(exp, "raw") {
        cmp_f("raw", er, raw, &mut diffs);
    }
    if let Some(erd) = opt_f(exp, "rounded") {
        cmp_f("rounded", erd, rounded, &mut diffs);
    }
    if let Some(en) = opt_f(exp, "nativeDamage") {
        cmp_f("nativeDamage", en, rounded.max(0.0), &mut diffs);
    }
    if let Some(ed) = opt_f(exp, "damage") {
        cmp_f("damage", ed, rounded, &mut diffs);
    }
    finish(diffs)
}

fn damage_rounding_and_minimum(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("damage.rounding_and_minimum: missing inputs/expected".into());
    };
    if let Some(kind) = s(inputs, "kind") {
        let raw = f_or(inputs, "raw", 0.0);
        let (native_dmg, c4_fail, trunc_v) = resolve_damage_edge_rounding(raw, kind);
        let mut diffs = Vec::new();
        compare_f(exp, "nativeDamage", native_dmg, &mut diffs);
        if let Some(ef) = exp.get("c4MagicFailureDamage") {
            let act = match c4_fail {
                Some(v) => json!(v),
                None => Value::Null,
            };
            cmp_value("c4MagicFailureDamage", ef, &act, &mut diffs);
        }
        if let Some(et) = opt_f(exp, "trunc") {
            match trunc_v {
                Some(tv) => cmp_f("trunc", et, tv, &mut diffs),
                None => diffs.push(format!("trunc: expected {et}, got None")),
            }
        }
        return finish(diffs);
    }
    let Some(raw) = opt_f(inputs, "raw") else {
        return Outcome::Unsupported("damage.rounding_and_minimum: missing raw".into());
    };
    let rounded = js_round(raw);
    let mut diffs = Vec::new();
    if let Some(ej) = opt_f(exp, "jsRounded") {
        cmp_f("jsRounded", ej, rounded, &mut diffs);
    }
    if let Some(en) = opt_f(exp, "nativeDamage") {
        cmp_f("nativeDamage", en, rounded.max(0.0), &mut diffs);
    }
    finish(diffs)
}

fn crit_magic(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("crit.magic: missing inputs/expected".into());
    };
    if inputs.get("relation").is_some() {
        use l2_skills_core::skill_rules_data::RULES;
        let mut mul_ids: Vec<i64> = Vec::new();
        let mut add_count = 0usize;
        for entry in RULES {
            let sem = resolve_rule(entry.skill_id, 1, "", 0.0, 0.0, false, 0.0);
            if sem.stats.iter().any(|(k, _)| *k == "mCritRateAdd") {
                add_count += 1;
            }
            if sem.stats.iter().any(|(k, _)| *k == "mCritRateMul") {
                mul_ids.push(i64::from(entry.skill_id));
            }
        }
        mul_ids.sort_unstable();
        let mut diffs = Vec::new();
        compare_i(exp, "mCritRateMulSkillCount", mul_ids.len() as i64, &mut diffs);
        compare_i(exp, "mCritRateAddSkillCount", add_count as i64, &mut diffs);
        if let Some(exp_skills) = arr(exp, "mCritRateMulSkills") {
            let mut exp_ids: Vec<i64> = exp_skills.iter().filter_map(|v| i(v, "skillId")).collect();
            exp_ids.sort_unstable();
            if mul_ids != exp_ids {
                diffs.push(format!("mCritRateMulSkills ids: expected {exp_ids:?}, actual {mul_ids:?}"));
            }
        }
        return finish(diffs);
    }
    if inputs.get("critRoll").is_some()
        || exp.get("rawDamage").is_some()
        || exp.get("damage").is_some()
    {
        let wf = f_or(inputs, "casterWitFactor", 1.0);
        let mul = f_or(inputs, "mul", 1.0);
        let add = f_or(inputs, "add", 0.0);
        let m_atk = f_or(inputs, "mAtk", 0.0);
        let power = f_or(inputs, "power", 0.0);
        let m_def = f_or(inputs, "mDef", 0.0);
        let roll = f_or(inputs, "critRoll", 1.0);
        let (rate, critical, dmg) = magic_crit_and_damage(wf, mul, add, m_atk, power, m_def, roll);
        let mut diffs = Vec::new();
        compare_f(exp, "magicCritRate", rate, &mut diffs);
        compare_b(exp, "critical", critical, &mut diffs);
        compare_f(exp, "rawDamage", dmg, &mut diffs);
        compare_f(exp, "damage", dmg, &mut diffs);
        return finish(diffs);
    }
    let Some(wit_factor) = opt_f(inputs, "casterWitFactor") else {
        return Outcome::Unsupported("crit.magic: missing casterWitFactor".into());
    };
    let (Some(mul), Some(add)) = (opt_f(inputs, "mul"), opt_f(inputs, "add")) else {
        return Outcome::Unsupported("crit.magic: missing mul/add".into());
    };
    let rate = c4_magic_crit_rate_pct(wit_factor, mul, add);
    let mut diffs = Vec::new();
    if let Some(er) = opt_f(exp, "magicCritRate") {
        cmp_f("magicCritRate", er, rate, &mut diffs);
    }
    if let (Some(roll), Some(ec)) = (opt_f(inputs, "roll"), b(exp, "critical")) {
        cmp_b("critical", ec, roll * 100.0 < rate, &mut diffs);
    }
    finish(diffs)
}

fn hit_physical(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("hit.physical: missing inputs/expected".into());
    };
    let (Some(accuracy), Some(evasion), Some(ctx_v), Some(z_diff)) = (
        opt_f(inputs, "accuracy"),
        opt_f(inputs, "evasion"),
        inputs.get("context"),
        opt_f(inputs, "zDiff"),
    ) else {
        return Outcome::Unsupported("hit.physical: missing accuracy/evasion/context/zDiff".into());
    };
    let (Some(behind), Some(front), Some(night)) = (
        b(ctx_v, "behind"),
        b(ctx_v, "front"),
        b(ctx_v, "night"),
    ) else {
        return Outcome::Unsupported("hit.physical: missing context flags".into());
    };
    let ctx = PositionContext {
        behind,
        front,
        night,
    };
    let chance = hit_chance(accuracy, evasion, ctx, z_diff);
    let mut diffs = Vec::new();
    let mut checked = false;
    if let Some(ec) = opt_f(exp, "chance") {
        checked = true;
        cmp_f("chance", ec, chance, &mut diffs);
    }
    if let Some(eh) = b(exp, "hit") {
        let Some(roll) = opt_f(inputs, "roll") else {
            return Outcome::Unsupported("hit.physical: expected.hit requires inputs.roll".into());
        };
        checked = true;
        cmp_b("hit", eh, chance >= roll, &mut diffs);
    }
    if !checked {
        return Outcome::Unsupported("hit.physical: no checkable expected fields".into());
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// Batch 2 advisory adapters (5 rules, ~394 vectors)
// ---------------------------------------------------------------------------

fn stats_hard_caps(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("stats.hard_caps: missing inputs/expected".into());
    };
    let (Some(clamp_name), Some(val), Some(exp_val)) = (
        s(inputs, "clamp"),
        i(inputs, "value"),
        i(exp, "value"),
    ) else {
        return Outcome::Unsupported("stats.hard_caps: missing clamp/value/expected.value".into());
    };
    let Ok(val_i32) = i32::try_from(val) else {
        return Outcome::Unsupported("stats.hard_caps: value out of i32 range".into());
    };
    let actual: i64 = match clamp_name {
        "clampCritRate" => i64::from(clamp_crit_rate(val_i32)),
        "clampPatkSpd" => i64::from(clamp_patk_spd(val_i32)),
        "clampCastSpd" => i64::from(clamp_cast_spd(val_i32)),
        "clampRunSpd" => i64::from(clamp_run_spd(val_i32)),
        "clampBaseStatIndex" => clamp_base_stat_index(val_i32) as i64,
        _ => return Outcome::Unsupported("stats.hard_caps: unknown clamp name".into()),
    };
    let mut diffs = Vec::new();
    cmp_i("value", exp_val, actual, &mut diffs);
    finish(diffs)
}

fn enchant_stat_scaling(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("enchant.stat_scaling: missing inputs/expected".into());
    };
    if let Some(audit) = s(inputs, "audit") {
        if audit == "MAGIC_WEAPON_IDS" {
            let mut diffs = Vec::new();
            let sorted = MAGIC_WEAPON_IDS.windows(2).all(|w| w[0] < w[1]);
            if let Some(ec) = i(exp, "count") {
                cmp_i("count", ec, MAGIC_WEAPON_IDS.len() as i64, &mut diffs);
            }
            if let Some(es) = b(exp, "sortedAscending") {
                cmp_b("sortedAscending", es, sorted, &mut diffs);
            }
            if let Some(ef) = i(exp, "first") {
                cmp_i("first", ef, i64::from(*MAGIC_WEAPON_IDS.first().unwrap_or(&0)), &mut diffs);
            }
            if let Some(el) = i(exp, "last") {
                cmp_i("last", el, i64::from(*MAGIC_WEAPON_IDS.last().unwrap_or(&0)), &mut diffs);
            }
            return finish(diffs);
        }
        return Outcome::Unsupported("enchant.stat_scaling: unknown audit vector".into());
    }
    let mut diffs = Vec::new();
    if let Some(kind) = s(inputs, "kind") {
        let Some(level) = i(inputs, "level").and_then(|x| i32::try_from(x).ok()) else {
            return Outcome::Unsupported("enchant.stat_scaling: missing/invalid level".into());
        };
        let Some(exp_bonus) = i(exp, "bonus") else {
            return Outcome::Unsupported("enchant.stat_scaling: missing expected.bonus".into());
        };
        let actual = match kind {
            "weaponPatk" => {
                let (Some(g), Some(wc)) = (
                    i(inputs, "grade").and_then(|x| u8::try_from(x).ok()),
                    i(inputs, "weaponClass").and_then(|x| u8::try_from(x).ok()),
                ) else {
                    return Outcome::Unsupported(
                        "enchant.stat_scaling: weaponPatk missing/invalid grade/weaponClass".into(),
                    );
                };
                weapon_enchant_patk_bonus(g, wc, level)
            }
            "weaponMatk" => {
                let Some(g) = i(inputs, "grade").and_then(|x| u8::try_from(x).ok()) else {
                    return Outcome::Unsupported(
                        "enchant.stat_scaling: weaponMatk missing/invalid grade".into(),
                    );
                };
                weapon_enchant_matk_bonus(g, level)
            }
            "armorDef" => armor_enchant_def_bonus(level),
            _ => return Outcome::Unsupported("enchant.stat_scaling: unknown kind".into()),
        };
        cmp_i("bonus", exp_bonus, i64::from(actual), &mut diffs);
        return finish(diffs);
    }
    if let (Some(item_id), Some(kind_id), Some(slot), Some(patk), Some(matk)) = (
        i(inputs, "itemId").and_then(|x| u32::try_from(x).ok()),
        i(inputs, "kindId").and_then(|x| u8::try_from(x).ok()),
        i(inputs, "slot").and_then(|x| u32::try_from(x).ok()),
        opt_f(inputs, "patk"),
        opt_f(inputs, "matk"),
    ) {
        if let (Some(is_weapon), Some(is_patk), Some(grade), Some(level), Some(exp_bonus)) = (
            b(inputs, "isWeapon"),
            b(inputs, "isPatk"),
            i(inputs, "grade").and_then(|x| u8::try_from(x).ok()),
            i(inputs, "level").and_then(|x| i32::try_from(x).ok()),
            i(exp, "bonus"),
        ) {
            let actual = enchant_stat_bonus(
                is_weapon,
                is_patk,
                item_id,
                kind_id,
                slot,
                grade,
                level,
                patk,
                matk,
            );
            cmp_i("bonus", exp_bonus, i64::from(actual), &mut diffs);
            return finish(diffs);
        }
        let mut checked = false;
        if let Some(exp_wc) = i(exp, "weaponClass") {
            checked = true;
            let actual = weapon_enchant_class(item_id, kind_id, slot, patk, matk);
            cmp_i("weaponClass", exp_wc, i64::from(actual), &mut diffs);
        }
        if let Some(exp_m) = b(exp, "isMagicWeapon") {
            checked = true;
            let actual = is_magic_weapon(item_id, kind_id, patk, matk);
            cmp_b("isMagicWeapon", exp_m, actual, &mut diffs);
        }
        if !checked {
            return Outcome::Unsupported("enchant.stat_scaling: no checkable class fields".into());
        }
        return finish(diffs);
    }
    Outcome::Unsupported("enchant.stat_scaling: unknown vector shape".into())
}

fn hit_lethal_strike(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("hit.lethal_strike: missing inputs/expected".into());
    };
    if let Some(exp_chance) = opt_f(exp, "chancePct") {
        let (Some(att_lv), Some(tgt_lv), Some(mag_lv)) = (
            opt_f(inputs, "attackerLevel"),
            opt_f(inputs, "targetLevel"),
            opt_f(inputs, "magicLevel"),
        ) else {
            return Outcome::Unsupported("hit.lethal_strike: missing level inputs".into());
        };
        let actual = calc_lethal_strike_chance(att_lv, tgt_lv, mag_lv);
        let mut diffs = Vec::new();
        cmp_f("chancePct", exp_chance, actual, &mut diffs);
        return finish(diffs);
    }
    if let Some(exp_out) = exp.get("outcome") {
        let source_formula = b_or(inputs, "sourceFormula", false);
        let magic_level = f_or(inputs, "magicLevel", 0.0);
        let kill_chance = f_or(inputs, "killChance", 0.0);
        let half_kill_chance = f_or(inputs, "halfKillChance", 0.0);
        let attacker_level = f_or(inputs, "attackerLevel", 0.0);
        let target_level = f_or(inputs, "targetLevel", 0.0);
        let hp = f_or(inputs, "hp", 0.0);
        let max_hp = f_or(inputs, "maxHp", 0.0);
        let roll = f_or(inputs, "roll", 0.0);
        let guarded = b_or(inputs, "guarded", false);
        let rolls = [roll];
        let mut rng = SliceRng::new(&rolls, roll);
        let outcome = lethal_strike(
            source_formula,
            magic_level,
            kill_chance,
            half_kill_chance,
            attacker_level,
            target_level,
            hp,
            max_hp,
            guarded,
            &mut rng,
        );
        let actual = match outcome {
            None => Value::Null,
            Some(rem) => {
                let kind = if source_formula {
                    "lethal"
                } else if rem <= 1.0 {
                    "kill"
                } else {
                    "half"
                };
                json!({ "kind": kind, "hp": rem })
            }
        };
        let mut diffs = Vec::new();
        cmp_value("outcome", exp_out, &actual, &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("hit.lethal_strike: unknown vector shape".into())
}

fn damage_life_steal(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("damage.life_steal: missing inputs/expected".into());
    };
    let (Some(percent), Some(hp_damage), Some(hp), Some(max_hp), Some(exp_heal)) = (
        opt_f(inputs, "percent"),
        opt_f(inputs, "hpDamage"),
        opt_f(inputs, "hp"),
        opt_f(inputs, "maxHp"),
        opt_f(exp, "heal"),
    ) else {
        return Outcome::Unsupported("damage.life_steal: missing inputs/expected.heal".into());
    };
    let actual = absorbed_hp(percent, hp_damage, hp, max_hp);
    let mut diffs = Vec::new();
    cmp_f("heal", exp_heal, actual, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// Batch 3 advisory adapters (3 rules: crit.physical, shot.damage_heal_multipliers, sa.weapon_procs)
// ---------------------------------------------------------------------------

fn crit_physical(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("crit.physical: missing inputs/expected".into());
    };
    if inputs.get("baseCritRate").is_some() {
        let (Some(p_atk), Some(p_atk_rnd), Some(p_def), Some(power), Some(spread), Some(base_cr), Some(str_val), Some(crit_roll)) = (
            opt_f(inputs, "pAtk"),
            opt_f(inputs, "pAtkRnd"),
            opt_f(inputs, "pDef"),
            opt_f(inputs, "power"),
            opt_f(inputs, "spreadRoll"),
            opt_f(inputs, "baseCritRate"),
            opt_f(inputs, "str"),
            opt_f(inputs, "critRoll"),
        ) else {
            return Outcome::Unsupported("crit.physical: incomplete blow crit+damage inputs".into());
        };
        let mul = opt_f(inputs, "critDamageMul").unwrap_or(1.0);
        let add = opt_f(inputs, "critDamageAdd").unwrap_or(0.0);
        let skill_cr = cold_physical_skill_crit_rate(base_cr, str_val);
        let is_crit = roll_critical(skill_cr, crit_roll);
        let raw = calc_blow_damage(p_atk, p_atk_rnd, p_def, power, false, mul, add, spread);
        let dmg = raw.trunc() * if is_crit { 2.0 } else { 1.0 };
        let mut diffs = Vec::new();
        if let Some(ec) = b(exp, "critical") {
            cmp_b("critical", ec, is_crit, &mut diffs);
        }
        if let Some(er) = opt_f(exp, "skillCritRate") {
            cmp_f("skillCritRate", er, skill_cr, &mut diffs);
        }
        if let Some(ed) = opt_f(exp, "damage") {
            cmp_f("damage", ed, dmg, &mut diffs);
        }
        return finish(diffs);
    }
    // Rate-only shape: dex, weaponCrit, pCritRateMul, pCritRateAdd
    if let (Some(dex), Some(wcrit)) = (
        i(inputs, "dex").and_then(|x| i32::try_from(x).ok()),
        opt_f(inputs, "weaponCrit"),
    ) {
        let mul = opt_f(inputs, "pCritRateMul").unwrap_or(1.0);
        let add = opt_f(inputs, "pCritRateAdd").unwrap_or(0.0);
        let Some(er) = opt_f(exp, "critRate") else {
            return Outcome::Unsupported("crit.physical: missing expected.critRate".into());
        };
        let mut diffs = Vec::new();
        cmp_f("critRate", er, calc_critical_with_mods(dex, wcrit, mul, add), &mut diffs);
        return finish(diffs);
    }
    // Roll-only shape: critical, roll
    if let (Some(critical), Some(roll), Some(exp_c)) = (
        opt_f(inputs, "critical"),
        opt_f(inputs, "roll"),
        b(exp, "critical"),
    ) {
        let mut diffs = Vec::new();
        cmp_b("critical", exp_c, roll_critical(critical, roll), &mut diffs);
        return finish(diffs);
    }
    // Melee crit + damage shape
    if let (Some(p_atk), Some(p_atk_rnd), Some(p_def), Some(crit_rate), Some(crit_roll), Some(spread)) = (
        opt_f(inputs, "pAtk"),
        opt_f(inputs, "pAtkRnd"),
        opt_f(inputs, "pDef"),
        opt_f(inputs, "critRate"),
        opt_f(inputs, "critRoll"),
        opt_f(inputs, "spreadRoll"),
    ) {
        let weapon_id = match inputs.get("weaponSelfId") {
            None | Some(Value::Null) => 0,
            Some(v) => {
                let Some(id) = v.as_i64().and_then(|x| u32::try_from(x).ok()) else {
                    return Outcome::Unsupported("crit.physical: invalid weaponSelfId".into());
                };
                id
            }
        };
        let hp = opt_f(inputs, "hp").unwrap_or(0.0);
        let is_crit = roll_critical(crit_rate, crit_roll);
        let anger_add = if is_crit { critical_anger_add(weapon_id, hp) } else { 0.0 };
        let mul = opt_f(inputs, "critDamageMul").unwrap_or(1.0);
        let add = opt_f(inputs, "critDamageAdd").unwrap_or(0.0) + anger_add;
        let raw = calc_melee_damage(p_atk, p_atk_rnd, p_def, is_crit, false, 0.0, mul, add, spread);
        let mut diffs = Vec::new();
        let mut checked = false;
        if let Some(ec) = b(exp, "critical") {
            checked = true;
            cmp_b("critical", ec, is_crit, &mut diffs);
        }
        if let Some(ea) = b(exp, "anger") {
            checked = true;
            cmp_b("anger", ea, anger_add > 0.0, &mut diffs);
        }
        if let Some(er) = opt_f(exp, "rawDamage") {
            checked = true;
            cmp_f("rawDamage", er, raw, &mut diffs);
        }
        if let Some(ed) = opt_f(exp, "damage") {
            checked = true;
            cmp_f("damage", ed, js_round(raw), &mut diffs);
        }
        if !checked {
            return Outcome::Unsupported("crit.physical: no checkable expected fields".into());
        }
        return finish(diffs);
    }
    Outcome::Unsupported("crit.physical: unknown vector shape".into())
}

fn shot_damage_heal_multipliers(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("shot.damage_heal_multipliers: missing inputs/expected".into());
    };
    let mut diffs = Vec::new();
    // Effect-land shot modifier shape
    if let (Some(ss), Some(sp), Some(bss), Some(exp_mod)) = (
        b(inputs, "soulshot"),
        b(inputs, "spiritshot"),
        b(inputs, "blessedSpiritshot"),
        opt_f(exp, "modifier"),
    ) {
        cmp_f("modifier", exp_mod, effect_land_shot_modifier(ss, sp, bss), &mut diffs);
        return finish(diffs);
    }
    // Cast hit time shape
    if let (Some(base), Some(speed), Some(magic), Some(ss), Some(static_ht), Some(exp_ht)) = (
        opt_f(inputs, "baseHitTime"),
        opt_f(inputs, "speed"),
        b(inputs, "magic"),
        b(inputs, "spiritshot"),
        b(inputs, "staticHitTime"),
        opt_f(exp, "hitTime"),
    ) {
        cmp_f(
            "hitTime",
            exp_ht,
            calc_skill_hit_time(base, speed, magic, ss, static_ht),
            &mut diffs,
        );
        return finish(diffs);
    }
    // Heal amount shape
    if let (Some(power), Some(exp_amt)) = (opt_f(inputs, "power"), opt_f(exp, "amount")) {
        let ss = b(inputs, "spiritshot").unwrap_or(false);
        let bss = b(inputs, "blessedSpiritshot").unwrap_or(false);
        cmp_f("amount", exp_amt, calc_heal_amount(power, ss, bss), &mut diffs);
        return finish(diffs);
    }
    // Magic damage multiplier shape (oracle expected.damage is unrounded f64)
    if let (Some(m_atk), Some(power), Some(m_def), Some(exp_dmg)) = (
        opt_f(inputs, "mAtk"),
        opt_f(inputs, "power"),
        opt_f(inputs, "mDef"),
        opt_f(exp, "damage"),
    ) {
        let ss = b(inputs, "spiritshot").unwrap_or(false);
        let bss = b(inputs, "blessedSpiritshot").unwrap_or(false);
        let actual = calc_magic_damage(m_atk, power, m_def, ss, bss, false);
        cmp_f("damage", exp_dmg, actual, &mut diffs);
        return finish(diffs);
    }
    // Melee/blow soulshot multiplier shape (oracle expected.damage is unrounded f64)
    if let (Some(p_atk), Some(p_atk_rnd), Some(p_def), Some(ss), Some(roll), Some(exp_dmg)) = (
        opt_f(inputs, "pAtk"),
        opt_f(inputs, "pAtkRnd"),
        opt_f(inputs, "pDef"),
        b(inputs, "soulshot"),
        opt_f(inputs, "rngRoll"),
        opt_f(exp, "damage"),
    ) {
        let actual = if let Some(power) = opt_f(inputs, "power") {
            cold_calc_blow_damage(p_atk, p_atk_rnd, p_def, power, ss, 1.0, 0.0, roll)
        } else {
            calc_melee_damage(p_atk, p_atk_rnd, p_def, false, ss, 0.0, 1.0, 0.0, roll)
        };
        cmp_f("damage", exp_dmg, actual, &mut diffs);
        return finish(diffs);
    }
    // Cool-time shape
    if let (Some(base_cool), Some(speed), Some(magic), Some(ss), Some(exp_cool)) = (
        opt_f(inputs, "baseCoolMs"),
        opt_f(inputs, "speed"),
        b(inputs, "magic"),
        b(inputs, "spiritshot"),
        opt_f(exp, "coolTime"),
    ) {
        let Ok(static_ht_opt) = opt_b_strict(inputs, "staticHitTime") else {
            return Outcome::Unsupported("shot.damage_heal_multipliers: non-bool staticHitTime".into());
        };
        let static_ht = static_ht_opt.unwrap_or(false);
        let actual = l2_hot_combat_core::shots::compute_skill_cool_time_ms(
            base_cool, speed, magic, ss, static_ht,
        );
        cmp_f("coolTime", exp_cool, actual, &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("shot.damage_heal_multipliers: unrecognized vector shape".into())
}

fn sa_weapon_procs(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("sa.weapon_procs: missing inputs/expected".into());
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "proc-5606" {
        // Weapon 5606 uses live-wired constants in `l2_hot_combat_core` consumed by `skills.rs`.
        let wid = i(inputs, "weaponId").unwrap_or(0);
        if wid != i64::from(l2_hot_combat_core::SA_5606_WEAPON_ID) {
            return Outcome::Fail(format!(
                "weaponId: expected {}, actual {wid}",
                l2_hot_combat_core::SA_5606_WEAPON_ID
            ));
        }
        let m_atk = f_or(inputs, "mAtk", 0.0);
        let power = f_or(inputs, "power", 0.0);
        let m_def = f_or(inputs, "mDef", 0.0);
        let extra = sa_proc_extra_damage(m_atk, l2_hot_combat_core::SA_5606_POWER, m_def);
        let mut diffs = Vec::new();
        cmp_f("power", l2_hot_combat_core::SA_5606_POWER, power, &mut diffs);
        if let Some(ec) = opt_f(exp, "chance") {
            cmp_f("chance", ec, l2_hot_combat_core::SA_5606_PROC_CHANCE_PCT, &mut diffs);
        }
        if let Some(ee) = opt_f(exp, "extraDamage") {
            cmp_f("extraDamage", ee, extra, &mut diffs);
        }
        return finish(diffs);
    }
    if vid == "sa-proc-audit" {
        let Some(sa_doc) = weapon_sa_doc() else {
            return Outcome::Unsupported("sa.weapon_procs: cannot read data/Items/weapon_sa.json".into());
        };
        let proc_count = sa_doc.get("procs").and_then(Value::as_object).map(|m| m.len() as i64).unwrap_or(-1);
        let weapons = sa_doc.get("weapons").and_then(Value::as_object);
        let mut oncrit_count = 0i64;
        let mut oncast_count = 0i64;
        let mut cheap_shot_count = 0i64;
        let mut miser_count = 0i64;
        let mut hp_drain_ids: Vec<i64> = Vec::new();
        if let Some(map) = weapons {
            for (k, w) in map {
                if w.get("oncrit").is_some_and(|v| !v.is_null()) {
                    oncrit_count += 1;
                }
                if w.get("oncast").is_some_and(|v| !v.is_null()) {
                    oncast_count += 1;
                }
                let name = s(w, "name").unwrap_or("");
                if name.contains("Cheap Shot") {
                    cheap_shot_count += 1;
                }
                if name.contains("Miser") {
                    miser_count += 1;
                }
                if name.contains("HP Drain") {
                    if let Ok(id) = k.parse::<i64>() {
                        hp_drain_ids.push(id);
                    }
                }
            }
        }
        hp_drain_ids.sort_unstable();
        let mut crit_drain = serde_json::Map::new();
        if let Some(exp_cd) = exp.get("criticalDrain").and_then(Value::as_object) {
            for k in exp_cd.keys() {
                if let Ok(wid) = k.parse::<u32>() {
                    if let Some(cap) = l2_hot_combat_core::sa_critical_drain_cap(wid) {
                        crit_drain.insert(k.clone(), json!(cap as i64));
                    }
                }
            }
        }
        let actual = json!({
            "procCount": proc_count,
            "oncritCount": oncrit_count,
            "oncastCount": oncast_count,
            "cheapShotCount": cheap_shot_count,
            "miserCount": miser_count,
            "criticalDrain": crit_drain,
            "hpDrainIds": hp_drain_ids,
            "criticalAngerWeapon": l2_hot_combat_core::CRITICAL_ANGER_WEAPON_SELF_ID,
            "criticalAngerAdd": l2_hot_combat_core::CRITICAL_ANGER_ADD as i64,
            "criticalAngerHpThreshold": l2_hot_combat_core::CRITICAL_ANGER_MIN_HP as i64,
        });
        let mut diffs = Vec::new();
        cmp_value("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    if vid == "sa-proc-samples" {
        let Some(sa_doc) = weapon_sa_doc() else {
            return Outcome::Unsupported("sa.weapon_procs: cannot read data/Items/weapon_sa.json".into());
        };
        let Some(procs) = sa_doc.get("procs").and_then(Value::as_object) else {
            return Outcome::Unsupported("sa.weapon_procs: weapon_sa.json missing procs".into());
        };
        let Some(exp_samples) = exp.get("samples").and_then(Value::as_array) else {
            return Outcome::Unsupported("sa.weapon_procs: missing expected.samples".into());
        };
        let mut diffs = Vec::new();
        for es in exp_samples {
            let Some(key) = s(es, "key") else {
                diffs.push("sample missing key".into());
                continue;
            };
            let Some(actual_row) = procs.get(key) else {
                diffs.push(format!("sample '{key}' missing from weapon_sa.json procs"));
                continue;
            };
            let mut normalized = json!({
                "key": key,
                "selfId": actual_row.get("selfId").cloned().unwrap_or(Value::Null),
                "level": actual_row.get("level").cloned().unwrap_or(Value::Null),
                "name": actual_row.get("name").cloned().unwrap_or(Value::Null),
                "spell": actual_row.get("spell").cloned().unwrap_or(Value::Null),
                "power": actual_row.get("power").cloned().unwrap_or(Value::Null),
                "semantic": actual_row.get("semantic").cloned().unwrap_or(Value::Null),
            });
            if es.get("power").is_none() {
                if let Some(o) = normalized.as_object_mut() {
                    o.remove("power");
                }
            }
            cmp_value(&format!("samples.{key}"), es, &normalized, &mut diffs);
        }
        return finish(diffs);
    }
    if vid == "proc-magic-paralyze-data" {
        let Some(root) = d3_repo_root() else {
            return Outcome::Unsupported("sa.weapon_procs: repo root unavailable".into());
        };
        let Some(raw_keys) = inputs.get("skillKeys").and_then(Value::as_array) else {
            return Outcome::Unsupported("sa.weapon_procs: missing inputs.skillKeys".into());
        };
        let mut skill_keys = Vec::new();
        for pair in raw_keys {
            let Some(arr) = pair.as_array().filter(|a| a.len() == 2) else {
                return Outcome::Unsupported("sa.weapon_procs: malformed skillKeys entry".into());
            };
            let (Some(sid), Some(lv)) = (as_i64(&arr[0]), as_i64(&arr[1])) else {
                return Outcome::Unsupported("sa.weapon_procs: non-integer skillKeys entry".into());
            };
            skill_keys.push((sid as u32, lv as i32));
        }
        let probe = l2_server::game_server::probe_weapon_sa_proc_catalog(
            &root.join("data"),
            &skill_keys,
            &[],
        );
        if probe.skills.is_empty() {
            return Outcome::Fail("no Magic Paralyze proc skills loaded".into());
        }
        let first = &probe.skills[0];
        let mut diffs = Vec::new();
        for sk in &probe.skills {
            if sk.duration_ms != first.duration_ms
                || sk.base_land_rate != first.base_land_rate
                || sk.skill_type != first.skill_type
                || sk.effect != first.effect
                || sk.effect_type != first.effect_type
                || sk.target != first.target
                || sk.trait_name != first.trait_name
                || sk.stack_family != first.stack_family
                || sk.stack_order != first.stack_order
            {
                diffs.push(format!("inconsistent proc semantic on skill {}:{}", sk.skill_id, sk.level));
            }
        }
        let mut by_skill: std::collections::BTreeMap<String, Vec<Value>> =
            std::collections::BTreeMap::new();
        for sk in &probe.skills {
            by_skill
                .entry(sk.skill_id.to_string())
                .or_default()
                .push(json!([sk.level, sk.magic_level.unwrap_or(0.0) as i64]));
        }
        let actual = json!({
            "abnormalTimeMs": first.duration_ms.unwrap_or(0.0) as i64,
            "activateRate": first.base_land_rate.unwrap_or(0.0) as i64,
            "lvBonusRate": first.level_depend.unwrap_or(0.0) as i64,
            "effect": first.effect,
            "effectType": first.effect_type,
            "basicProperty": first.resist_stat,
            "target": first.target,
            "trait": first.trait_name,
            "stackFamily": first.stack_family,
            "stackOrder": first.stack_order.unwrap_or(0.0) as i64,
            "skillLevels": by_skill,
        });
        cmp_value("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    if vid == "proc-magic-paralyze-bindings" {
        let Some(root) = d3_repo_root() else {
            return Outcome::Unsupported("sa.weapon_procs: repo root unavailable".into());
        };
        let Some(raw_wids) = inputs.get("weaponIds").and_then(Value::as_array) else {
            return Outcome::Unsupported("sa.weapon_procs: missing inputs.weaponIds".into());
        };
        let wids: Vec<u32> = raw_wids
            .iter()
            .filter_map(as_i64)
            .filter_map(|v| u32::try_from(v).ok())
            .collect();
        let probe = l2_server::game_server::probe_weapon_sa_proc_catalog(
            &root.join("data"),
            &[],
            &wids,
        );
        let mut c4_bindings = serde_json::Map::new();
        for b in &probe.oncast_bindings {
            c4_bindings.insert(
                b.weapon_id.to_string(),
                json!({
                    "skillId": b.skill_id,
                    "level": b.level,
                    "chance": b.chance as i64,
                }),
            );
        }
        let actual = json!({
            "c4Bindings": c4_bindings,
            "has3079Level3": probe.has_3079_level_3,
        });
        let mut diffs = Vec::new();
        cmp_value("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    if let (Some(chance), Some(roll)) = (opt_f(inputs, "chance"), opt_f(inputs, "roll")) {
        let Some(triggered) = sa_proc_triggered(chance, roll) else {
            return Outcome::Unsupported("sa.weapon_procs: invalid chance/roll".into());
        };
        let mut diffs = Vec::new();
        if let Some(et) = exp.get("triggered").and_then(Value::as_bool) {
            cmp_b("triggered", et, triggered, &mut diffs);
        } else {
            return Outcome::Unsupported("sa.weapon_procs: missing expected.triggered".into());
        }
        // Weapon SA proc rolls do not pass through magic-resist gating; compare only triggered.
        return finish(diffs);
    }
    if let (Some(hp), Some(hp_dmg), Some(crit_drain)) = (
        opt_f(inputs, "hp"),
        opt_f(inputs, "hpDamage"),
        opt_f(inputs, "critDrain"),
    ) {
        let Some(heal) =
            sa_critical_drain_heal(hp, SA_CRITICAL_DRAIN_REF_MAX_HP, hp_dmg, crit_drain)
        else {
            return Outcome::Unsupported("sa.weapon_procs: invalid critical drain input".into());
        };
        let Some(eh) = opt_f(exp, "heal") else {
            return Outcome::Unsupported("sa.weapon_procs: missing expected.heal".into());
        };
        let mut diffs = Vec::new();
        cmp_f("heal", eh, heal, &mut diffs);
        return finish(diffs);
    }
    if let (Some(_hp), Some(damage)) = (opt_f(inputs, "hp"), opt_f(inputs, "damage")) {
        let Some(heal) = sa_hp_drain_3pct(damage) else {
            return Outcome::Unsupported("sa.weapon_procs: invalid hp drain input".into());
        };
        let Some(eh) = opt_f(exp, "heal") else {
            return Outcome::Unsupported("sa.weapon_procs: missing expected.heal".into());
        };
        let mut diffs = Vec::new();
        cmp_f("heal", eh, heal, &mut diffs);
        return finish(diffs);
    }
    if let (Some(wid), Some(hp)) = (
        i(inputs, "weaponId").and_then(|x| u32::try_from(x).ok()),
        opt_f(inputs, "hp"),
    ) {
        let (add, hp_cost, hp_after) = critical_anger_proc(wid, hp);
        let mut diffs = Vec::new();
        if let Some(ea) = opt_f(exp, "add") {
            cmp_f("add", ea, add, &mut diffs);
        }
        if let Some(ec) = opt_f(exp, "hpCost") {
            cmp_f("hpCost", ec, hp_cost, &mut diffs);
        }
        if let Some(eh) = opt_f(exp, "hpAfter") {
            cmp_f("hpAfter", eh, hp_after, &mut diffs);
        }
        return finish(diffs);
    }
    Outcome::Unsupported("sa.weapon_procs: unrecognized vector shape".into())
}

// ---------------------------------------------------------------------------
// Batch 4 advisory adapters (stats.base_stat_tables, damage.target_modifiers, pvp.damage_multiplier)
// ---------------------------------------------------------------------------

fn stats_base_stat_tables(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("stats.base_stat_tables: missing inputs/expected".into());
    };
    let (Some(stat_kind), Some(stat_val)) = (
        i(inputs, "statKind").and_then(|x| u8::try_from(x).ok()),
        i(inputs, "statVal").and_then(|x| i32::try_from(x).ok()),
    ) else {
        return Outcome::Unsupported("stats.base_stat_tables: missing/invalid statKind/statVal".into());
    };
    let mut diffs = Vec::new();
    let mut checked = false;
    if let Some(eb) = i(exp, "bonusPct") {
        checked = true;
        cmp_i("bonusPct", eb, i64::from(base_stat_bonus_pct(stat_kind, stat_val)), &mut diffs);
    }
    if let Some(em) = opt_f(exp, "mod") {
        checked = true;
        cmp_f("mod", em, base_stat_mod(stat_kind, stat_val), &mut diffs);
    }
    if !checked {
        return Outcome::Unsupported("stats.base_stat_tables: no checkable expected fields".into());
    }
    finish(diffs)
}

fn damage_mods_from_json(v: &Value) -> DamageModifierStats {
    let mut mods = EffectStatModifiers::default();
    if let Some(obj) = v.as_object() {
        for (k, raw) in obj {
            if let Some(val) = raw.as_f64().or_else(|| raw.as_i64().map(|n| n as f64)) {
                mods.apply_stat(k, val);
            }
        }
    }
    DamageModifierStats::from_modifiers(&mods)
}


struct LoadedNpcDamageAudit {
    loaded_templates: usize,
    base_templates: usize,
    synthetic_gatekeeper_templates: usize,
    seven_signs_static_templates: usize,
    templates: std::collections::HashMap<u32, std::sync::Arc<l2_server::data_loader::NpcTemplate>>,
    source_meta: std::collections::HashMap<u32, (String, bool)>,
    contributing_skills: Vec<String>,
}

fn collect_raw_npc_source_meta(
    data_dir: &std::path::Path,
) -> Result<std::collections::HashMap<u32, (String, bool)>, String> {
    use std::collections::{HashMap, HashSet};
    let read_arr = |path: &std::path::Path| -> Result<Vec<Value>, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        let val: Value = serde_json::from_str(&text)
            .map_err(|e| format!("parse {}: {e}", path.display()))?;
        Ok(val.as_array().cloned().unwrap_or_default())
    };
    let insert_first = |rows: &[Value],
                        rel: &str,
                        skip_ids: Option<&HashSet<u32>>,
                        skip_135: bool,
                        out: &mut HashMap<u32, (String, bool)>| {
        for raw in rows {
            let Some(id) = raw.get("selfId").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()) else {
                continue;
            };
            if skip_135 && id == 135 {
                continue;
            }
            if skip_ids.is_some_and(|s| s.contains(&id)) {
                continue;
            }
            let undead_flag = raw
                .get("traits")
                .and_then(|t| t.get("undead"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            out.entry(id).or_insert_with(|| (rel.to_string(), undead_flag));
        }
    };

    let npcs_dir = data_dir.join("Npcs");
    let mut out = HashMap::with_capacity(4096);
    let legacy_path = npcs_dir.join("c4_legacy_monsters.json");
    let legacy_arr = if legacy_path.exists() { read_arr(&legacy_path)? } else { Vec::new() };
    let legacy_ids: HashSet<u32> = legacy_arr
        .iter()
        .filter_map(|v| v.get("selfId").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()))
        .collect();

    for name in [
        "c4_christmas.json",
        "c4_heine.json",
        "c4_goddard_rune.json",
        "c4_symbol_makers.json",
    ] {
        let p = npcs_dir.join(name);
        if p.exists() {
            let rows = read_arr(&p)?;
            insert_first(&rows, &format!("data/Npcs/{name}"), None, false, &mut out);
        }
    }
    let quest_path = data_dir.join("Pets").join("c4-quest-npcs.json");
    if quest_path.exists() {
        let text = std::fs::read_to_string(&quest_path)
            .map_err(|e| format!("read {}: {e}", quest_path.display()))?;
        let val: Value = serde_json::from_str(&text)
            .map_err(|e| format!("parse {}: {e}", quest_path.display()))?;
        if let Some(arr) = val.get("npcs").and_then(Value::as_array) {
            insert_first(arr, "data/Pets/c4-quest-npcs.json", None, false, &mut out);
        }
    }
    let npcs_base = npcs_dir.join("npcs.json");
    if npcs_base.exists() {
        let rows = read_arr(&npcs_base)?;
        insert_first(&rows, "data/Npcs/npcs.json", Some(&legacy_ids), true, &mut out);
    }
    if !legacy_arr.is_empty() {
        insert_first(&legacy_arr, "data/Npcs/c4_legacy_monsters.json", None, false, &mut out);
    }
    let summons_path = npcs_dir.join("summons.json");
    if summons_path.exists() {
        let rows = read_arr(&summons_path)?;
        insert_first(&rows, "data/Npcs/summons.json", None, false, &mut out);
    }
    let mut extra_c4_files = Vec::new();
    for entry_res in std::fs::read_dir(&npcs_dir).map_err(|e| format!("readdir: {e}"))? {
        let entry = entry_res.map_err(|e| format!("dirent: {e}"))?;
        let path = entry.path();
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !path.is_file() || !fname.starts_with("c4_") || !fname.ends_with(".json") {
            continue;
        }
        if matches!(
            fname,
            "c4_christmas.json"
                | "c4_heine.json"
                | "c4_goddard_rune.json"
                | "c4_symbol_makers.json"
                | "c4_legacy_monsters.json"
                | "c4_mobius_monsters.json"
                | "c4_heine_shops.json"
                | "c4_goddard_rune_shops.json"
                | "c4_goddard_rune_source.json"
        ) {
            continue;
        }
        extra_c4_files.push((fname.to_string(), path));
    }
    extra_c4_files.sort_by(|a, b| a.0.cmp(&b.0));
    for (fname, path) in extra_c4_files {
        let rows = read_arr(&path)?;
        insert_first(&rows, &format!("data/Npcs/{fname}"), None, false, &mut out);
    }
    for tail_name in ["c4_mobius_monsters.json", "clan_halls.json"] {
        let p = npcs_dir.join(tail_name);
        if p.exists() {
            let rows = read_arr(&p)?;
            insert_first(&rows, &format!("data/Npcs/{tail_name}"), None, false, &mut out);
        }
    }
    let gb_path = data_dir.join("RaidBoss").join("c4_grand_bosses.json");
    if gb_path.exists() {
        let text = std::fs::read_to_string(&gb_path)
            .map_err(|e| format!("read {}: {e}", gb_path.display()))?;
        let val: Value = serde_json::from_str(&text)
            .map_err(|e| format!("parse {}: {e}", gb_path.display()))?;
        if let Some(rows) = val.get("npcs").and_then(Value::as_array) {
            for raw in rows {
                if let Some(id) = raw.get("selfId").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()) {
                    out.remove(&id);
                }
            }
            insert_first(rows, "data/RaidBoss/c4_grand_bosses.json", None, false, &mut out);
        }
    }
    Ok(out)
}

fn loaded_npc_damage_audit() -> Result<&'static LoadedNpcDamageAudit, String> {
    static CACHE: OnceLock<Result<LoadedNpcDamageAudit, String>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            use l2_server::data_loader::{
                apply_grand_boss_npc_overlay, apply_npc_passive_damage_modifiers,
                collect_npc_skill_bindings, load_npc_spawns, load_npc_templates,
                load_seven_signs_npcs, resolved_passive_damage_modifiers,
                synthetic_late_town_npc_ids, synthetic_ziggurat_npc_ids,
            };
            use std::collections::{BTreeSet, HashSet};
            let root = d3_repo_root().ok_or_else(|| "repo root unavailable".to_string())?;
            let data_dir = root.join("data");
            let source_meta = collect_raw_npc_source_meta(&data_dir)?;
            let (mut templates, mut clans) = load_npc_templates(&data_dir)
                .map_err(|e| format!("load_npc_templates: {e:?}"))?;
            let before_seven_signs = templates.len();
            let spawns = load_npc_spawns(&data_dir)
                .map_err(|e| format!("load_npc_spawns: {e:?}"))?;
            load_seven_signs_npcs(&data_dir, &mut templates, &spawns)
                .map_err(|e| format!("load_seven_signs_npcs: {e:?}"))?;
            let seven_signs_static_templates = templates.len().saturating_sub(before_seven_signs);
            apply_grand_boss_npc_overlay(&data_dir, &mut templates, &mut clans)
                .map_err(|e| format!("apply_grand_boss_npc_overlay: {e:?}"))?;
            apply_npc_passive_damage_modifiers(&data_dir, &mut templates)
                .map_err(|e| format!("apply_npc_passive_damage_modifiers: {e:?}"))?;
            let syn_ids: HashSet<u32> = synthetic_late_town_npc_ids()
                .into_iter()
                .chain(synthetic_ziggurat_npc_ids())
                .collect();
            let synthetic_gatekeeper_templates = syn_ids
                .iter()
                .filter(|id| templates.contains_key(id) && !source_meta.contains_key(id))
                .count();
            let base_templates = source_meta
                .keys()
                .filter(|id| templates.contains_key(id))
                .count();
            let loaded_templates = templates.len();
            let default_mods = DamageModifierStats::default();
            let mut skills_set: BTreeSet<(i32, i32)> = BTreeSet::new();
            for (npc_id, skill_id, level) in collect_npc_skill_bindings(&data_dir)
                .map_err(|e| format!("collect_npc_skill_bindings: {e:?}"))?
            {
                if !templates.contains_key(&npc_id) {
                    continue;
                }
                if let Some(m) = resolved_passive_damage_modifiers(skill_id, level) {
                    if m != default_mods {
                        skills_set.insert((skill_id, level));
                    }
                }
            }
            let contributing_skills = skills_set
                .into_iter()
                .map(|(sid, lv)| format!("{sid}:{lv}"))
                .collect();
            Ok(LoadedNpcDamageAudit {
                loaded_templates,
                base_templates,
                synthetic_gatekeeper_templates,
                seven_signs_static_templates,
                templates,
                source_meta,
                contributing_skills,
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn damage_modifier_fields(m: &DamageModifierStats) -> Vec<(&'static str, f64)> {
    let all = [
        ("bowWpnVuln", m.bow_wpn_vuln_mul),
        ("bluntWpnVuln", m.blunt_wpn_vuln_mul),
        ("daggerWpnVuln", m.dagger_wpn_vuln_mul),
        ("fireVuln", m.fire_vuln_mul),
        ("waterVuln", m.water_vuln_mul),
        ("windVuln", m.wind_vuln_mul),
        ("earthVuln", m.earth_vuln_mul),
        ("holyVuln", m.holy_vuln_mul),
        ("darkVuln", m.dark_vuln_mul),
    ];
    all.into_iter().filter(|&(_, v)| (v - 1.0).abs() > 1e-12).collect()
}

fn check_exact_u64_map(
    label: &str,
    expected: Option<&Value>,
    actual: &std::collections::BTreeMap<String, u64>,
    diffs: &mut Vec<String>,
) {
    let Some(exp_obj) = expected.and_then(Value::as_object) else {
        diffs.push(format!("{label}: missing expected object"));
        return;
    };
    for (k, v) in exp_obj {
        match as_u64(v) {
            Some(ev) => cmp_u(&format!("{label}.{k}"), ev, actual.get(k).copied().unwrap_or(0), diffs),
            None => diffs.push(format!("{label}.{k}: non-integer expected {v}")),
        }
    }
    for k in actual.keys() {
        if !exp_obj.contains_key(k) {
            diffs.push(format!("{label}.{k}: unexpected actual key"));
        }
    }
}

fn damage_target_modifiers_audit(audit_kind: &str, exp: &Value) -> Outcome {
    let audit = match loaded_npc_damage_audit() {
        Ok(a) => a,
        Err(err) => return Outcome::Unsupported(format!("damage.target_modifiers: {err}")),
    };
    let mut diffs = Vec::new();
    match audit_kind {
        "loaded_npc_traits" => {
            use std::collections::BTreeMap;
            let mut race_present = 0u64;
            let mut race_mapped = 0u64;
            let mut mapped_by_race: BTreeMap<String, u64> = BTreeMap::new();
            let mut unmapped_by_race: BTreeMap<String, u64> = BTreeMap::new();
            let mut undead_flag_count = 0u64;
            let mut undead_count = 0u64;
            let mut race_only_undead = 0u64;
            for (&id, tmpl) in &audit.templates {
                let raw_flag = audit.source_meta.get(&id).is_some_and(|(_, fl)| *fl);
                if raw_flag {
                    undead_flag_count += 1;
                }
                if tmpl.undead {
                    undead_count += 1;
                    if !raw_flag {
                        race_only_undead += 1;
                    }
                }
                if !tmpl.race.is_empty() {
                    race_present += 1;
                    if l2_hot_combat_core::race_stat(&tmpl.race).is_some() {
                        race_mapped += 1;
                        *mapped_by_race.entry(tmpl.race.clone()).or_default() += 1;
                    } else {
                        *unmapped_by_race.entry(tmpl.race.clone()).or_default() += 1;
                    }
                }
            }
            let sum_live = audit.base_templates + audit.synthetic_gatekeeper_templates + audit.seven_signs_static_templates;
            if audit.loaded_templates != sum_live {
                diffs.push(format!(
                    "loadedTemplates internal mismatch: loaded={} vs base+synthetic+sevenSigns={sum_live}",
                    audit.loaded_templates
                ));
            }
            let exact_counts = [
                ("loadedTemplates", audit.loaded_templates as u64),
                ("baseTemplates", audit.base_templates as u64),
                ("syntheticGatekeeperTemplates", audit.synthetic_gatekeeper_templates as u64),
                ("sevenSignsStaticTemplates", audit.seven_signs_static_templates as u64),
                ("racePresent", race_present),
                ("raceMapped", race_mapped),
                ("undeadFlag", undead_flag_count),
                ("undeadJs", undead_count),
                ("raceOnlyUndead", race_only_undead),
            ];
            for (k, actual_v) in exact_counts {
                match u(exp, k) {
                    Some(ev) => cmp_u(k, ev, actual_v, &mut diffs),
                    None => return Outcome::Unsupported(format!("damage.target_modifiers: missing expected.{k}")),
                }
            }
            check_exact_u64_map("raceMappedByRace", exp.get("raceMappedByRace"), &mapped_by_race, &mut diffs);
            check_exact_u64_map("raceUnmappedByRace", exp.get("raceUnmappedByRace"), &unmapped_by_race, &mut diffs);
            let Some(examples) = exp.get("examples").and_then(Value::as_array) else {
                return Outcome::Unsupported("damage.target_modifiers: missing expected.examples".into());
            };
            for (idx, ex) in examples.iter().enumerate() {
                let Some(id) = u(ex, "selfId").and_then(|v| u32::try_from(v).ok()) else {
                    diffs.push(format!("examples[{idx}]: missing selfId"));
                    continue;
                };
                let Some(tmpl) = audit.templates.get(&id) else {
                    diffs.push(format!("examples[{idx}]: NPC {id} missing"));
                    continue;
                };
                let (src, raw_flag) = audit
                    .source_meta
                    .get(&id)
                    .map(|(s, f)| (s.as_str(), *f))
                    .unwrap_or(("", false));
                let actual = json!({
                    "selfId": id,
                    "name": tmpl.name,
                    "sourcePath": src,
                    "race": tmpl.race,
                    "undeadFlag": raw_flag,
                    "undead": tmpl.undead,
                });
                cmp_value(&format!("examples[{idx}]"), ex, &actual, &mut diffs);
            }
            return finish(diffs);
        }
        "loaded_npc_passive_modifiers" => {
            use std::collections::BTreeMap;
            let default_mods = DamageModifierStats::default();
            let mut passive_modified = 0u64;
            let mut key_counts: BTreeMap<String, u64> = BTreeMap::new();
            for tmpl in audit.templates.values() {
                let m = &tmpl.passive_damage_modifiers;
                if *m != default_mods {
                    passive_modified += 1;
                    for (k, _) in damage_modifier_fields(m) {
                        *key_counts.entry(k.to_string()).or_default() += 1;
                    }
                }
            }
            match u(exp, "passiveModifiedTemplates") {
                Some(ev) => cmp_u("passiveModifiedTemplates", ev, passive_modified, &mut diffs),
                None => return Outcome::Unsupported("damage.target_modifiers: missing expected.passiveModifiedTemplates".into()),
            }
            check_exact_u64_map("modifierKeyTemplateCounts", exp.get("modifierKeyTemplateCounts"), &key_counts, &mut diffs);
            let actual_skills = Value::Array(
                audit
                    .contributing_skills
                    .iter()
                    .map(|s| Value::String(s.clone()))
                    .collect(),
            );
            match exp.get("contributingSkills") {
                Some(exp_skills) => cmp_value("contributingSkills", exp_skills, &actual_skills, &mut diffs),
                None => return Outcome::Unsupported("damage.target_modifiers: missing expected.contributingSkills".into()),
            }
            let Some(examples) = exp.get("examples").and_then(Value::as_array) else {
                return Outcome::Unsupported("damage.target_modifiers: missing expected.examples".into());
            };
            for (idx, ex) in examples.iter().enumerate() {
                let Some(id) = u(ex, "selfId").and_then(|v| u32::try_from(v).ok()) else {
                    diffs.push(format!("examples[{idx}]: missing selfId"));
                    continue;
                };
                let Some(tmpl) = audit.templates.get(&id) else {
                    diffs.push(format!("examples[{idx}]: NPC {id} missing"));
                    continue;
                };
                let mut mods_map = serde_json::Map::new();
                for (k, v) in damage_modifier_fields(&tmpl.passive_damage_modifiers) {
                    mods_map.insert(k.to_string(), json!(v));
                }
                let actual_mods = Value::Object(mods_map);
                if let Some(exp_name) = s(ex, "name") {
                    cmp_s(&format!("examples[{idx}].name"), exp_name, &tmpl.name, &mut diffs);
                }
                if let Some(exp_mods) = ex.get("modifiers").and_then(Value::as_object) {
                    for (k, ev) in exp_mods {
                        match (as_f64(ev), actual_mods.get(k).and_then(as_f64)) {
                            (Some(ef), Some(af)) => cmp_f(&format!("examples[{idx}].modifiers.{k}"), ef, af, &mut diffs),
                            _ => diffs.push(format!("examples[{idx}].modifiers.{k}: expected {ev}, actual {:?}", actual_mods.get(k))),
                        }
                    }
                    if let Some(am) = actual_mods.as_object() {
                        for k in am.keys() {
                            if !exp_mods.contains_key(k) {
                                diffs.push(format!("examples[{idx}].modifiers.{k}: unexpected actual modifier"));
                            }
                        }
                    }
                } else {
                    diffs.push(format!("examples[{idx}].modifiers: missing object"));
                }
            }
            finish(diffs)
        }
        other => Outcome::Unsupported(format!(
            "damage.target_modifiers: unsupported audit kind '{other}'"
        )),
    }
}

fn damage_target_modifiers(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("damage.target_modifiers: missing inputs/expected".into());
    };
    if let Some(audit_kind) = s(inputs, "audit") {
        return damage_target_modifiers_audit(audit_kind, exp);
    }
    let (Some(hit_v), Some(exp_mod)) = (inputs.get("hit"), opt_f(exp, "modifier")) else {
        return Outcome::Unsupported("damage.target_modifiers: missing hit/expected.modifier".into());
    };
    let target = inputs
        .get("targetStats")
        .map(damage_mods_from_json)
        .unwrap_or_default();
    let attacker = inputs
        .get("attackerStats")
        .map(damage_mods_from_json)
        .unwrap_or_default();
    let hit = TargetModifierHit {
        magic: b_or(hit_v, "magic", false),
        skill: b_or(hit_v, "skill", false),
        trait_name: s(hit_v, "trait").unwrap_or(""),
        weapon_kind: WeaponKind::from_kind_str(s(hit_v, "weaponKind").unwrap_or("")),
        race: s(hit_v, "race").unwrap_or(""),
        undead: b_or(hit_v, "undead", false),
    };
    let actual = target_modifier(hit, &target, &attacker);
    let mut diffs = Vec::new();
    cmp_f("modifier", exp_mod, actual, &mut diffs);
    finish(diffs)
}

fn pvp_damage_multiplier(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("pvp.damage_multiplier: missing inputs/expected".into());
    };
    if s(inputs, "audit") == Some("pvp_damage_stat_sources") {
        use l2_items_core::equipment_skills_data::SKILLS as EQUIP_SKILLS;
        let Some(root) = d3_repo_root() else {
            return Outcome::Unsupported("pvp.damage_multiplier: repo root unavailable".into());
        };
        let wsa_path = match d3_resolve_repo_path(&root, "data/Items/weapon_sa.json") {
            Ok(Some(p)) => p,
            Ok(None) => return Outcome::Unsupported("pvp.damage_multiplier: weapon_sa.json unavailable".into()),
            Err(e) => return Outcome::Unsupported(format!("pvp.damage_multiplier: {e}")),
        };
        let raw = match std::fs::read_to_string(&wsa_path) {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("pvp.damage_multiplier: read: {e}")),
        };
        let doc: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("pvp.damage_multiplier: parse: {e}")),
        };
        let Some(weapons) = doc.get("weapons").and_then(Value::as_object) else {
            return Outcome::Unsupported("pvp.damage_multiplier: missing weapons map".into());
        };
        const PVP_KEYS: [&str; 3] = ["pvpPhysDmg", "pvpPhysSkillsDmg", "pvpMagicalDmg"];
        let mut wsa_ids: Vec<i64> = Vec::new();
        let mut wsa_vals: Vec<f64> = Vec::new();
        let mut wsa_occ = std::collections::BTreeMap::<&str, i64>::new();
        for k in PVP_KEYS {
            wsa_occ.insert(k, 0);
        }
        for (id_str, wobj) in weapons {
            let Ok(wid) = id_str.parse::<i64>() else {
                return Outcome::Unsupported(format!("pvp.damage_multiplier: non-int weapon id {id_str}"));
            };
            let Some(stats) = wobj.get("stats").and_then(Value::as_object) else {
                return Outcome::Unsupported(format!("pvp.damage_multiplier: weapon {id_str} missing stats"));
            };
            let mut hit = false;
            for k in PVP_KEYS {
                if let Some(v) = stats.get(k) {
                    let Some(fv) = v.as_f64().filter(|n| n.is_finite()) else {
                        return Outcome::Unsupported(format!("pvp.damage_multiplier: weapon {id_str}.{k} non-numeric"));
                    };
                    *wsa_occ.entry(k).or_insert(0) += 1;
                    if !wsa_vals.iter().any(|x| x.to_bits() == fv.to_bits()) {
                        wsa_vals.push(fv);
                    }
                    hit = true;
                }
            }
            if hit {
                wsa_ids.push(wid);
            }
        }
        wsa_ids.sort_unstable();
        wsa_vals.sort_by(|a, b| a.total_cmp(b));
        let mut equip_occ = std::collections::BTreeMap::<&str, i64>::new();
        for k in PVP_KEYS {
            equip_occ.insert(k, 0);
        }
        for sk in EQUIP_SKILLS {
            for lvl in sk.levels {
                for kv in lvl.stats {
                    if let Some(c) = equip_occ.get_mut(kv.key) {
                        *c += 1;
                    }
                }
            }
        }
        let mut examples_actual = serde_json::Map::new();
        let Some(exp_examples) = exp.get("examples").and_then(Value::as_object).filter(|m| !m.is_empty()) else {
            return Outcome::Unsupported("pvp.damage_multiplier: missing or empty expected.examples".into());
        };
        for ex_id in exp_examples.keys() {
            let Some(wobj) = weapons.get(ex_id) else {
                return Outcome::Unsupported(format!("pvp.damage_multiplier: example {ex_id} missing from weapon_sa.json"));
            };
            let (Some(Value::String(name)), Some(stats)) = (wobj.get("name"), wobj.get("stats")) else {
                return Outcome::Unsupported(format!("pvp.damage_multiplier: example {ex_id} missing string name/stats"));
            };
            examples_actual.insert(
                ex_id.clone(),
                serde_json::json!({ "name": name, "stats": stats }),
            );
        }
        let actual = serde_json::json!({
            "weaponSaPvpWeaponCount": wsa_ids.len(),
            "weaponSaPvpWeaponIds": wsa_ids,
            "weaponSaPvpValues": wsa_vals,
            "weaponSaPvpKeyOccurrences": wsa_occ,
            "equipmentSkillPvpKeyOccurrences": equip_occ,
            "examples": examples_actual,
        });
        let mut diffs = Vec::new();
        d3_exact_cmp("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    let (Some(att_playable), Some(tgt_playable), Some(kind_str), Some(exp_mul)) = (
        b(inputs, "attackerPlayable"),
        b(inputs, "targetPlayable"),
        s(inputs, "kind"),
        opt_f(exp, "multiplier"),
    ) else {
        return Outcome::Unsupported(
            "pvp.damage_multiplier: missing playable/kind/expected.multiplier".into(),
        );
    };
    let kind = match kind_str {
        "melee" => PvpDamageKind::Melee,
        "physicalSkill" | "physSkill" | "skill" => PvpDamageKind::PhysicalSkill,
        "magic" | "magical" => PvpDamageKind::Magic,
        _ => return Outcome::Unsupported("pvp.damage_multiplier: unknown damage kind".into()),
    };
    let attacker = inputs
        .get("attackerStats")
        .map(damage_mods_from_json)
        .unwrap_or_default();
    let mut diffs = Vec::new();
    let eff_att_playable = if let Some(exp_ap) = b(exp, "attackerPlayable") {
        let Some(att_id) = i(inputs, "attackerId").and_then(|x| u32::try_from(x).ok()) else {
            return Outcome::Unsupported(
                "pvp.damage_multiplier: expected.attackerPlayable requires valid attackerId".into(),
            );
        };
        let actual_ap = is_playable_entity_id(att_id);
        cmp_b("attackerPlayable", exp_ap, actual_ap, &mut diffs);
        actual_ap
    } else {
        att_playable
    };
    let eff_tgt_playable = if let Some(exp_tp) = b(exp, "targetPlayable") {
        let Some(tgt_id) = i(inputs, "targetId").and_then(|x| u32::try_from(x).ok()) else {
            return Outcome::Unsupported(
                "pvp.damage_multiplier: expected.targetPlayable requires valid targetId".into(),
            );
        };
        let actual_tp = is_playable_entity_id(tgt_id);
        cmp_b("targetPlayable", exp_tp, actual_tp, &mut diffs);
        actual_tp
    } else {
        tgt_playable
    };
    let actual = pvp_multiplier(eff_att_playable, eff_tgt_playable, kind, &attacker);
    cmp_f("multiplier", exp_mul, actual, &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// Batch 5 advisory adapters (hit.attack_timing, skill.cast_timeline, skill.heal)
// ---------------------------------------------------------------------------

fn hit_attack_timing(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("hit.attack_timing: missing inputs/expected".into());
    };
    let Some(kind) = s(inputs, "kind") else {
        return Outcome::Unsupported("hit.attack_timing: missing kind".into());
    };
    let mut diffs = Vec::new();
    match kind {
        "melee" => {
            let Some(atk_spd) = opt_f(inputs, "atkSpd") else {
                return Outcome::Unsupported("hit.attack_timing: melee missing atkSpd".into());
            };
            let t = attack_times(atk_spd, false, 0.0, 1.0);
            let mut checked = false;
            if let Some(ec) = opt_f(exp, "cycleMs") {
                checked = true;
                cmp_f("cycleMs", ec, t.cycle_ms, &mut diffs);
            }
            if let Some(ed) = opt_f(exp, "drawMs") {
                checked = true;
                cmp_f("drawMs", ed, t.draw_ms, &mut diffs);
            }
            if !checked {
                return Outcome::Unsupported("hit.attack_timing: no checkable melee fields".into());
            }
            finish(diffs)
        }
        "bow" => {
            let (Some(atk_spd), Some(rd), Some(rm)) = (
                opt_f(inputs, "atkSpd"),
                opt_f(inputs, "reuseDelay"),
                opt_f(inputs, "reuseModifier"),
            ) else {
                return Outcome::Unsupported("hit.attack_timing: bow missing inputs".into());
            };
            let (draw, reuse, cycle) = calc_bow_attack_times(atk_spd, rd, rm);
            let mut checked = false;
            if let Some(ed) = opt_f(exp, "drawMs") {
                checked = true;
                cmp_f("drawMs", ed, draw, &mut diffs);
            }
            if let Some(er) = opt_f(exp, "reuseMs") {
                checked = true;
                cmp_f("reuseMs", er, reuse, &mut diffs);
            }
            if let Some(ec) = opt_f(exp, "cycleMs") {
                checked = true;
                cmp_f("cycleMs", ec, cycle, &mut diffs);
            }
            if !checked {
                return Outcome::Unsupported("hit.attack_timing: no checkable bow fields".into());
            }
            finish(diffs)
        }
        "skillHit" => skill_cast_timeline(vector),
        "mpCost" => skill_cast_timeline(vector),
        _ => Outcome::Unsupported("hit.attack_timing: unknown kind".into()),
    }
}

fn skill_cast_timeline(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("skill.cast_timeline: missing inputs/expected".into());
    };
    if let (Some(base), Some(speed), Some(magic), Some(ss), Some(static_ht), Some(exp_ht)) = (
        opt_f(inputs, "baseHitTime"),
        opt_f(inputs, "speed"),
        b(inputs, "magic"),
        b(inputs, "spiritshot"),
        b(inputs, "staticHitTime"),
        opt_f(exp, "hitTime"),
    ) {
        let mut diffs = Vec::new();
        cmp_f(
            "hitTime",
            exp_ht,
            calc_skill_hit_time(base, speed, magic, ss, static_ht),
            &mut diffs,
        );
        return finish(diffs);
    }
    if let (Some(base_mp), Some(mp_mul), Some(mp_rate), Some(exp_mp)) = (
        opt_f(inputs, "baseMp"),
        opt_f(inputs, "mpMul"),
        opt_f(inputs, "mpRate"),
        opt_f(exp, "mpCost"),
    ) {
        let mut diffs = Vec::new();
        cmp_f(
            "mpCost",
            exp_mp,
            calc_skill_mp_cost(base_mp, mp_mul, mp_rate),
            &mut diffs,
        );
        return finish(diffs);
    }
    if let (Some(base_cool), Some(speed), Some(magic), Some(ss), Some(static_ht), Some(exp_ct)) = (
        opt_f(inputs, "baseCoolMs"),
        opt_f(inputs, "speed"),
        b(inputs, "magic"),
        b(inputs, "spiritshot"),
        b(inputs, "staticHitTime"),
        opt_f(exp, "coolTime"),
    ) {
        let mut diffs = Vec::new();
        cmp_f(
            "coolTime",
            exp_ct,
            l2_hot_combat_core::shots::compute_skill_cool_time_ms(
                base_cool, speed, magic, ss, static_ht,
            ),
            &mut diffs,
        );
        return finish(diffs);
    }
    Outcome::Unsupported("skill.cast_timeline: unrecognized vector shape".into())
}

fn skill_heal(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("skill.heal: missing inputs/expected".into());
    };
    if let Some(kind) = s(inputs, "kind") {
        let mut diffs = Vec::new();
        match kind {
            "healPercent" => {
                let amt = calc_heal_percent(f_or(inputs, "maxHp", 0.0), f_or(inputs, "pct", 0.0));
                compare_f(exp, "amount", amt, &mut diffs);
                return finish(diffs);
            }
            "healStatic" => {
                let amt = calc_heal_amount(f_or(inputs, "power", 0.0), false, false);
                compare_f(exp, "amount", amt, &mut diffs);
                return finish(diffs);
            }
            "healCleanse" => {
                let amt = calc_heal_amount(f_or(inputs, "power", 0.0), false, false);
                let cleansed = l2_skills_core::lifecycle::skill_type_cleanses_before_heal(kind);
                compare_f(exp, "amount", amt, &mut diffs);
                compare_b(exp, "cleansed", cleansed, &mut diffs);
                return finish(diffs);
            }
            "healClamp" => {
                let new_hp = calc_heal_clamped(
                    f_or(inputs, "hp", 0.0),
                    f_or(inputs, "maxHp", 0.0),
                    f_or(inputs, "power", 0.0),
                );
                compare_f(exp, "newHp", new_hp, &mut diffs);
                return finish(diffs);
            }
            _ => {}
        }
    }
    if let Some(gain_mul) = opt_f(inputs, "gainHpMul") {
        let (Some(power), Some(exp_amt)) = (opt_f(inputs, "power"), opt_f(exp, "amount")) else {
            return Outcome::Unsupported("skill.heal: missing power/expected.amount".into());
        };
        let mut diffs = Vec::new();
        cmp_f("amount", exp_amt, calc_heal_with_gain_mul(power, gain_mul), &mut diffs);
        return finish(diffs);
    }
    let (Some(power), Some(exp_amt)) = (opt_f(inputs, "power"), opt_f(exp, "amount")) else {
        return Outcome::Unsupported("skill.heal: missing power/expected.amount".into());
    };
    let ss = b(inputs, "spiritshot").unwrap_or(false);
    let bss = b(inputs, "blessedSpiritshot").unwrap_or(false);
    let mut diffs = Vec::new();
    cmp_f("amount", exp_amt, calc_heal_amount(power, ss, bss), &mut diffs);
    finish(diffs)
}

fn strict_opt_bool(v: &Value, key: &str) -> Option<bool> {
    match v.get(key) {
        None | Some(Value::Null) => Some(false),
        Some(Value::Bool(flag)) => Some(*flag),
        Some(_) => None,
    }
}

fn strict_opt_f64(v: &Value, key: &str, default: f64) -> Option<f64> {
    match v.get(key) {
        None | Some(Value::Null) => Some(default),
        Some(x) => x.as_f64().or_else(|| x.as_i64().map(|n| n as f64)),
    }
}

fn req_condition_flags(vector: &Value) -> Outcome {
    use l2_c4_rules_core::condition_flags_hold;
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("req.condition_flags: missing inputs/expected".into());
    };
    let (Some(flags_u), Some(sit)) = (
        u(inputs, "flags").and_then(|v| u32::try_from(v).ok()),
        inputs.get("situation").filter(|v| v.is_object()),
    ) else {
        return Outcome::Unsupported("req.condition_flags: missing flags/situation".into());
    };
    let (Some(seated), Some(is_night), Some(moving), Some(walking), Some(hp), Some(max_hp)) = (
        strict_opt_bool(sit, "seated"),
        strict_opt_bool(sit, "isNight"),
        strict_opt_bool(sit, "moving"),
        strict_opt_bool(sit, "walking"),
        strict_opt_f64(sit, "hp", 0.0),
        strict_opt_f64(sit, "maxHp", f64::NAN),
    ) else {
        return Outcome::Unsupported("req.condition_flags: invalid situation field type".into());
    };
    let hp_pct_at_most = match inputs.get("hpPercentAtMost") {
        None | Some(Value::Null) => None,
        Some(x) => match x.as_f64().or_else(|| x.as_i64().map(|n| n as f64)) {
            Some(v) => Some(v),
            None => {
                return Outcome::Unsupported(
                    "req.condition_flags: invalid hpPercentAtMost type".into(),
                );
            }
        },
    };
    let holds = condition_flags_hold(
        flags_u,
        seated,
        is_night,
        moving,
        walking,
        hp,
        max_hp,
        hp_pct_at_most,
    );
    let Some(exp_holds) = b(exp, "holds") else {
        return Outcome::Unsupported("req.condition_flags: missing expected.holds".into());
    };
    let mut diffs = Vec::new();
    cmp_b("holds", exp_holds, holds, &mut diffs);
    finish(diffs)
}

fn skill_toggle_lifecycle(vector: &Value) -> Outcome {
    use l2_c4_rules_core::{should_stop_toggle, toggle_mp_drain};
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("skill.toggle_lifecycle: missing inputs/expected".into());
    };
    if s(inputs, "audit") == Some("data/Skills/Switch/switch.json") {
        let root = match std::fs::canonicalize(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        ) {
            Ok(p) => p,
            Err(e) => return Outcome::Unsupported(format!("skill.toggle_lifecycle: repo root: {e}")),
        };
        let path = match std::fs::canonicalize(root.join("data/Skills/Switch/switch.json")) {
            Ok(p) if p.starts_with(&root) => p,
            _ => return Outcome::Unsupported("skill.toggle_lifecycle: switch.json unavailable".into()),
        };
        let raw = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => return Outcome::Unsupported(format!("skill.toggle_lifecycle: read: {e}")),
        };
        let val: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(e) => return Outcome::Unsupported(format!("skill.toggle_lifecycle: parse: {e}")),
        };
        let Some(arr) = val.as_array() else {
            return Outcome::Unsupported("skill.toggle_lifecycle: switch.json not array".into());
        };
        let mut ids: Vec<i64> = Vec::with_capacity(arr.len());
        for row in arr {
            let Some(sid) = i(row, "selfId") else {
                return Outcome::Unsupported("skill.toggle_lifecycle: switch row missing selfId".into());
            };
            ids.push(sid);
        }
        ids.sort_unstable();
        let mut diffs = Vec::new();
        match i(exp, "toggleCount") {
            Some(ec) => cmp_i("toggleCount", ec, ids.len() as i64, &mut diffs),
            None => diffs.push("toggleCount: missing expected int".into()),
        }
        match exp.get("toggleIds").and_then(Value::as_array) {
            Some(earr) => {
                let exp_ids: Option<Vec<i64>> = earr.iter().map(as_i64).collect();
                match exp_ids {
                    Some(eids) if eids == ids => {}
                    Some(eids) => diffs.push(format!("toggleIds: expected {eids:?}, actual {ids:?}")),
                    None => diffs.push("toggleIds: invalid expected array".into()),
                }
            }
            None => diffs.push("toggleIds: missing expected array".into()),
        }
        return finish(diffs);
    }
    if let (Some(level_i), Some(consume), Some(per_level), Some(interval_ms)) = (
        i(inputs, "level").and_then(|v| i32::try_from(v).ok()),
        opt_f(inputs, "consume"),
        b(inputs, "perLevel"),
        opt_f(inputs, "intervalMs"),
    ) {
        let Some(exp_drain) = opt_f(exp, "mpDrain") else {
            return Outcome::Unsupported("skill.toggle_lifecycle: missing expected.mpDrain".into());
        };
        let actual = toggle_mp_drain(level_i, consume, per_level, interval_ms);
        let mut diffs = Vec::new();
        cmp_f("mpDrain", exp_drain, actual, &mut diffs);
        return finish(diffs);
    }
    if let (
        Some(requires_seated),
        Some(seated),
        Some(hp),
        Some(max_hp),
        Some(mp),
        Some(mp_drain),
        Some(hp_drain),
        Some(stop_at_full_hp),
    ) = (
        b(inputs, "requiresSeated"),
        b(inputs, "seated"),
        opt_f(inputs, "hp"),
        opt_f(inputs, "maxHp"),
        opt_f(inputs, "mp"),
        opt_f(inputs, "mpDrain"),
        opt_f(inputs, "hpDrain"),
        b(inputs, "stopAtFullHp"),
    ) {
        let Some(exp_stop) = b(exp, "stop") else {
            return Outcome::Unsupported("skill.toggle_lifecycle: missing expected.stop".into());
        };
        let actual = should_stop_toggle(
            requires_seated,
            seated,
            hp,
            max_hp,
            mp,
            mp_drain,
            hp_drain,
            stop_at_full_hp,
        );
        let mut diffs = Vec::new();
        cmp_b("stop", exp_stop, actual, &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("skill.toggle_lifecycle: unrecognized shape".into())
}

fn hit_cast_break(vector: &Value) -> Outcome {
    use l2_c4_rules_core::skills_buffs::{c4_cast_break_chance_pct, c4_cast_break_rolls};
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("hit.cast_break: missing inputs/expected".into());
    };
    let (
        Some(damage),
        Some(max_hp),
        Some(target_lv_i),
        Some(attacker_lv_i),
        Some(cancel_add),
    ) = (
        opt_f(inputs, "damage"),
        opt_f(inputs, "maxHp"),
        i(inputs, "targetLevel"),
        i(inputs, "attackerLevel"),
        opt_f(inputs, "cancelAdd"),
    ) else {
        return Outcome::Unsupported(
            "hit.cast_break: missing damage/maxHp/targetLevel/attackerLevel/cancelAdd".into(),
        );
    };
    let (Ok(target_level), Ok(attacker_level)) =
        (i32::try_from(target_lv_i), i32::try_from(attacker_lv_i))
    else {
        return Outcome::Unsupported("hit.cast_break: level out of i32".into());
    };
    let target_men = i(inputs, "men").unwrap_or(20) as i32;
    let cancel_mul = opt_f(inputs, "cancelMul").unwrap_or(1.0);
    let chance = c4_cast_break_chance_pct(
        damage,
        max_hp,
        target_level,
        attacker_level,
        target_men,
        cancel_mul,
        cancel_add,
    );
    let mut diffs = Vec::new();
    let Some(exp_chance) = opt_f(exp, "chancePct") else {
        return Outcome::Unsupported("hit.cast_break: missing expected.chancePct".into());
    };
    cmp_f("chancePct", exp_chance, chance, &mut diffs);
    if inputs.get("roll").is_some() || exp.get("breaks").is_some() {
        let (Some(roll), Some(exp_breaks)) = (opt_f(inputs, "roll"), b(exp, "breaks")) else {
            return Outcome::Unsupported("hit.cast_break: incomplete roll/breaks".into());
        };
        cmp_b(
            "breaks",
            exp_breaks,
            c4_cast_break_rolls(
                damage,
                max_hp,
                target_level,
                attacker_level,
                target_men,
                cancel_mul,
                cancel_add,
                roll,
            ),
            &mut diffs,
        );
    }
    finish(diffs)
}

fn sa_attack_angle(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("sa.attack_angle: missing inputs/expected".into());
    };
    if inputs.get("audit").is_some() {
        let Some(doc) = weapon_sa_doc() else {
            return Outcome::Unsupported("sa.attack_angle: weapon_sa.json unavailable".into());
        };
        let Some(weapons) = doc.get("weapons").and_then(Value::as_object) else {
            return Outcome::Unsupported("sa.attack_angle: missing weapons object".into());
        };
        let mut entries: Vec<(i64, Value)> = Vec::new();
        for (k, w) in weapons {
            let Some(angle) = w.get("attackAngle").and_then(as_f64) else {
                continue;
            };
            let Ok(self_id) = k.parse::<i64>() else {
                continue;
            };
            let name = w.get("name").and_then(Value::as_str).unwrap_or("");
            entries.push((self_id, json!({
                "selfId": self_id,
                "name": name,
                "attackAngle": angle,
            })));
        }
        entries.sort_by_key(|(id, _)| *id);
        let sorted_entries: Vec<Value> = entries.into_iter().map(|(_, v)| v).collect();
        let actual = json!({
            "entries": sorted_entries,
            "defaultAngle": l2_hot_combat_core::DEFAULT_ATTACK_ANGLE_DEG,
            "maxTargetsBase": l2_hot_combat_core::BASE_POLEARM_MAX_TARGETS,
        });
        let mut diffs = Vec::new();
        cmp_value("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    let (Some(angle), Some(offset)) = (opt_f(inputs, "attackAngle"), opt_f(inputs, "targetOffsetDeg")) else {
        return Outcome::Unsupported("sa.attack_angle: missing attackAngle/targetOffsetDeg".into());
    };
    let facing = l2_hot_combat_core::attack_angle_facing(angle, offset);
    let mut diffs = Vec::new();
    let Some(exp_facing) = b(exp, "facing") else {
        return Outcome::Unsupported("sa.attack_angle: missing expected.facing".into());
    };
    cmp_b("facing", exp_facing, facing, &mut diffs);
    if let Some(exp_ef) = b(exp, "expectedFacing") {
        cmp_b("expectedFacing", exp_ef, facing, &mut diffs);
    }
    finish(diffs)
}

fn shot_cost_modifiers(vector: &Value) -> Outcome {
    use l2_hot_combat_core::shots::{expected_cheap_shot_mp, roll_cheap_shot_mp, roll_miser_shots};
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("shot.cost_modifiers: missing inputs/expected".into());
    };
    if inputs.get("audit").is_some() {
        let Some(doc) = weapon_sa_doc() else {
            return Outcome::Unsupported("shot.cost_modifiers: weapon_sa.json unavailable".into());
        };
        let Some(weapons) = doc.get("weapons").and_then(Value::as_object) else {
            return Outcome::Unsupported("shot.cost_modifiers: missing weapons object".into());
        };
        let mut cheap_entries: Vec<(i64, Value)> = Vec::new();
        let mut miser_entries: Vec<(i64, Value)> = Vec::new();
        for (k, w) in weapons {
            let Ok(self_id) = k.parse::<i64>() else {
                continue;
            };
            let name = w.get("name").and_then(Value::as_str).unwrap_or("");
            if let Some(cs) = w.get("cheapShot").filter(|v| !v.is_null()) {
                cheap_entries.push((self_id, json!({
                    "selfId": self_id,
                    "name": name,
                    "cheapShot": cs,
                })));
            }
            if let Some(ms) = w.get("miser").filter(|v| !v.is_null()) {
                miser_entries.push((self_id, json!({
                    "selfId": self_id,
                    "name": name,
                    "miser": ms,
                })));
            }
        }
        cheap_entries.sort_by_key(|(id, _)| *id);
        miser_entries.sort_by_key(|(id, _)| *id);
        let cheap_vals: Vec<Value> = cheap_entries.into_iter().map(|(_, v)| v).collect();
        let miser_vals: Vec<Value> = miser_entries.into_iter().map(|(_, v)| v).collect();
        let actual = json!({
            "cheapShotEntries": cheap_vals,
            "miserEntries": miser_vals,
            "cheapShotCount": cheap_vals.len() as i64,
            "miserCount": miser_vals.len() as i64,
        });
        let mut diffs = Vec::new();
        cmp_value("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    if let (Some(cheap), Some(normal_mp)) = (inputs.get("cheapShot").and_then(Value::as_object), i(inputs, "normalMp")) {
        let (Some(cheap_mp), Some(chance)) = (
            cheap.get("mp").and_then(as_i64),
            cheap.get("chance").and_then(as_f64),
        ) else {
            return Outcome::Unsupported("shot.cost_modifiers: invalid cheapShot object".into());
        };
        let mut diffs = Vec::new();
        if let Some(roll) = opt_f(inputs, "roll") {
            let Some(exp_cost) = i(exp, "bowMpCost") else {
                return Outcome::Unsupported("shot.cost_modifiers: missing expected.bowMpCost".into());
            };
            cmp_i("bowMpCost", exp_cost, roll_cheap_shot_mp(normal_mp, cheap_mp, chance, roll), &mut diffs);
        } else if let Some(exp_avg) = opt_f(exp, "expectedBowMp") {
            cmp_f("expectedBowMp", exp_avg, expected_cheap_shot_mp(normal_mp, cheap_mp, chance), &mut diffs);
        } else {
            return Outcome::Unsupported("shot.cost_modifiers: missing roll/expectedBowMp".into());
        }
        return finish(diffs);
    }
    if let (Some(miser), Some(normal_shots), Some(roll)) = (
        inputs.get("miser").and_then(Value::as_object),
        i(inputs, "normalShots"),
        opt_f(inputs, "roll"),
    ) {
        let (Some(count), Some(chance)) = (
            miser.get("count").and_then(as_i64),
            miser.get("chance").and_then(as_f64),
        ) else {
            return Outcome::Unsupported("shot.cost_modifiers: invalid miser object".into());
        };
        let Some(exp_cost) = i(exp, "soulshotCost") else {
            return Outcome::Unsupported("shot.cost_modifiers: missing expected.soulshotCost".into());
        };
        let mut diffs = Vec::new();
        cmp_i("soulshotCost", exp_cost, roll_miser_shots(normal_shots, count, chance, roll), &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("shot.cost_modifiers: unrecognized shape".into())
}

fn skill_cp_and_balance(vector: &Value) -> Outcome {
    use l2_hot_combat_core::{balance_life, combat_point_damage, combat_point_heal};
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("skill.cp_and_balance: missing inputs/expected".into());
    };
    let Some(kind) = s(inputs, "kind") else {
        return Outcome::Unsupported("skill.cp_and_balance: missing inputs.kind".into());
    };
    let mut diffs = Vec::new();
    match kind {
        "combatPointHeal" => {
            let (Some(power), Some(cur), Some(max), Some(exp_cp)) = (
                opt_f(inputs, "power"),
                opt_f(inputs, "currentCp"),
                opt_f(inputs, "maxCp"),
                opt_f(exp, "cp"),
            ) else {
                return Outcome::Unsupported("skill.cp_and_balance: incomplete combatPointHeal".into());
            };
            cmp_f("cp", exp_cp, combat_point_heal(power, cur, max), &mut diffs);
        }
        "combatPointDamage" => {
            let (Some(cur), Some(max), Some(pct), Some(exp_cp)) = (
                opt_f(inputs, "currentCp"),
                opt_f(inputs, "maxCp"),
                opt_f(inputs, "pct"),
                opt_f(exp, "cp"),
            ) else {
                return Outcome::Unsupported("skill.cp_and_balance: incomplete combatPointDamage".into());
            };
            cmp_f("cp", exp_cp, combat_point_damage(cur, max, pct), &mut diffs);
        }
        "balanceLife" => {
            let Some(arr) = inputs.get("members").and_then(Value::as_array) else {
                return Outcome::Unsupported("skill.cp_and_balance: missing members".into());
            };
            let mut members = Vec::with_capacity(arr.len());
            for m in arr {
                let (Some(id), Some(hp), Some(max_hp)) = (i(m, "id"), opt_f(m, "hp"), opt_f(m, "maxHp")) else {
                    return Outcome::Unsupported("skill.cp_and_balance: invalid member".into());
                };
                let Ok(alive_opt) = opt_b_strict(m, "alive") else {
                    return Outcome::Unsupported("skill.cp_and_balance: non-bool member.alive".into());
                };
                members.push((id, hp, max_hp, alive_opt.unwrap_or(true)));
            }
            let (avg, out) = balance_life(&members);
            let out_json: Vec<Value> = out.into_iter().map(|(id, hp)| json!({ "id": id, "hp": hp })).collect();
            let actual = json!({ "average": avg, "members": out_json });
            cmp_value("out", exp, &actual, &mut diffs);
        }
        other => return Outcome::Unsupported(format!("skill.cp_and_balance: unsupported kind {other}")),
    }
    finish(diffs)
}

fn skill_mana_restore(vector: &Value) -> Outcome {
    use l2_hot_combat_core::{mana_heal_amount, mana_heal_percent, mana_recharge_amount};
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("skill.mana_restore: missing inputs/expected".into());
    };
    let Some(exp_amt) = opt_f(exp, "amount") else {
        return Outcome::Unsupported("skill.mana_restore: missing expected.amount".into());
    };
    let actual = match s(inputs, "kind") {
        Some("manaHealPercent") => {
            let (Some(max_mp), Some(pct)) = (opt_f(inputs, "maxMp"), opt_f(inputs, "pct")) else {
                return Outcome::Unsupported("skill.mana_restore: incomplete manaHealPercent".into());
            };
            mana_heal_percent(max_mp, pct)
        }
        Some("manaHeal") => {
            let (Some(power), Some(cur), Some(max_mp)) = (
                opt_f(inputs, "power"),
                opt_f(inputs, "currentMp"),
                opt_f(inputs, "maxMp"),
            ) else {
                return Outcome::Unsupported("skill.mana_restore: incomplete manaHeal".into());
            };
            mana_heal_amount(power, cur, max_mp)
        }
        None => {
            let (Some(power), Some(gain_mp), Some(cl_i), Some(tl_i)) = (
                opt_f(inputs, "power"),
                opt_f(inputs, "gainMp"),
                i(inputs, "casterLevel"),
                i(inputs, "targetLevel"),
            ) else {
                return Outcome::Unsupported("skill.mana_restore: incomplete recharge".into());
            };
            let (Ok(cl), Ok(tl)) = (i32::try_from(cl_i), i32::try_from(tl_i)) else {
                return Outcome::Unsupported("skill.mana_restore: level out of i32".into());
            };
            mana_recharge_amount(power, gain_mp, cl, tl)
        }
        Some(other) => return Outcome::Unsupported(format!("skill.mana_restore: unsupported kind {other}")),
    };
    let mut diffs = Vec::new();
    cmp_f("amount", exp_amt, actual, &mut diffs);
    finish(diffs)
}

fn skill_recall_escape(vector: &Value) -> Outcome {
    use l2_world_data::restart::{evaluate_recall_escape, RecallEscapeState};
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("skill.recall_escape: missing inputs/expected".into());
    };
    let (Some(where_type), Some(st_val)) = (s(inputs, "teleportWhereType"), inputs.get("state")) else {
        return Outcome::Unsupported("skill.recall_escape: missing teleportWhereType/state".into());
    };
    if !st_val.is_object() {
        return Outcome::Unsupported("skill.recall_escape: state not object".into());
    }
    let Ok(has_session_opt) = opt_b_strict(st_val, "hasSession") else {
        return Outcome::Unsupported("skill.recall_escape: non-bool hasSession".into());
    };
    let Some(has_session) = has_session_opt else {
        return Outcome::Unsupported("skill.recall_escape: missing hasSession".into());
    };
    let (Ok(alive), Ok(private_store), Ok(olympiad), Ok(has_ch), Ok(has_castle)) = (
        opt_b_strict(st_val, "alive"),
        opt_b_strict(st_val, "privateStore"),
        opt_b_strict(st_val, "olympiad"),
        opt_b_strict(st_val, "hasClanHall"),
        opt_b_strict(st_val, "hasCastle"),
    ) else {
        return Outcome::Unsupported("skill.recall_escape: non-bool state flag".into());
    };
    let karma = match st_val.get("karma") {
        None | Some(Value::Null) => 0,
        Some(v) => match as_i64(v) {
            Some(k) => k,
            None => return Outcome::Unsupported("skill.recall_escape: non-integer karma".into()),
        },
    };
    let out = evaluate_recall_escape(
        where_type,
        RecallEscapeState {
            has_session,
            alive: alive.unwrap_or(false),
            private_store: private_store.unwrap_or(false),
            olympiad: olympiad.unwrap_or(false),
            has_clan_hall: has_ch.unwrap_or(false),
            has_castle: has_castle.unwrap_or(false),
            karma,
        },
    );
    let actual = json!({
        "allowed": out.allowed,
        "destination": out.destination,
        "reason": out.reason,
    });
    let mut diffs = Vec::new();
    cmp_value("out", exp, &actual, &mut diffs);
    finish(diffs)
}

fn npc_skill_dir_audit() -> Result<&'static Value, String> {
    static CACHE: OnceLock<Result<Value, String>> = OnceLock::new();
    let res = CACHE.get_or_init(|| {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/Npcs/Skills");
        let entries = std::fs::read_dir(&dir)
            .map_err(|err| format!("cannot read data/Npcs/Skills: {err}"))?;
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|err| format!("read_dir entry: {err}"))?;
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if name.ends_with(".json") {
                names.push(name);
            }
        }
        names.sort();
        let mut binding_count: usize = 0;
        let mut unique_npc_ids = std::collections::BTreeSet::new();
        let mut skill_def_ids: Vec<i64> = Vec::new();
        for name in &names {
            let raw = std::fs::read_to_string(dir.join(name))
                .map_err(|err| format!("cannot read {name}: {err}"))?;
            let parsed: Value = serde_json::from_str(&raw)
                .map_err(|err| format!("cannot parse {name}: {err}"))?;
            let Some(rows) = parsed.as_array() else {
                continue;
            };
            if name == "active.json" {
                for row in rows {
                    if let Some(id) = row
                        .get("selfId")
                        .or_else(|| row.get("id"))
                        .and_then(Value::as_i64)
                    {
                        skill_def_ids.push(id);
                    }
                }
                continue;
            }
            for row in rows {
                if let (Some(npc_id), Some(_)) = (
                    row.get("npcId").and_then(Value::as_i64),
                    row.get("skillId"),
                ) {
                    binding_count = binding_count.saturating_add(1);
                    unique_npc_ids.insert(npc_id);
                }
            }
        }
        skill_def_ids.sort();
        Ok(json!({
            "fileCount": names.len(),
            "bindingCount": binding_count,
            "uniqueNpcIds": unique_npc_ids.len(),
            "skillDefCount": skill_def_ids.len(),
            "skillDefIds": skill_def_ids,
        }))
    });
    res.as_ref().map_err(Clone::clone)
}

fn skill_npc_skill_execution(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    let Some(exp) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".into());
    };
    if exp.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("skill.npc_skill_execution: empty expected".into());
    }
    if s(inputs, "audit") == Some("data/Npcs/Skills") {
        let audit = match npc_skill_dir_audit() {
            Ok(v) => v,
            Err(err) => return Outcome::Unsupported(err),
        };
        let mut diffs = Vec::new();
        cmp_value("out", exp, audit, &mut diffs);
        return finish(diffs);
    }
    if opt_f(inputs, "baseChance").is_some() {
        if !exp.get("chance").and_then(Value::as_f64).is_some_and(f64::is_finite) {
            return Outcome::Unsupported(
                "skill.npc_skill_execution: missing or non-numeric expected.chance".into(),
            );
        }
        return hit_effect_land(vector);
    }
    Outcome::Unsupported("skill.npc_skill_execution: unrecognized shape".into())
}

fn normalize_persisted_effect(raw: &Value) -> Option<Value> {
    let obj = raw.as_object()?;
    let key = obj.get("key")?.as_str()?;
    let id = obj.get("id")?.as_i64()?;
    let level = obj.get("level")?.as_i64()?;
    let eff_type = obj.get("type")?.as_str()?;
    let name = obj.get("name")?.as_str()?;
    let category = obj.get("category")?.as_str()?;
    let stack_family = match obj.get("stackFamily") {
        None | Some(Value::Null) => Value::Null,
        Some(v @ Value::String(_)) => v.clone(),
        Some(_) => return None,
    };
    let stack_order = obj.get("stackOrder").filter(|v| v.as_f64().is_some_and(f64::is_finite))?.clone();
    let dispellable = obj.get("dispellable")?.as_bool()?;
    let toggle = obj.get("toggle")?.as_bool()?;
    let toggle_active = match obj.get("toggleActive") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return None,
    };
    let toggle_mp_drain = match obj.get("toggleMpDrain") {
        None | Some(Value::Null) => Value::Null,
        Some(v @ Value::Object(_)) => v.clone(),
        Some(_) => return None,
    };
    let stats = match obj.get("stats") {
        None => json!({}),
        Some(v @ Value::Object(_)) => v.clone(),
        Some(_) => return None,
    };
    let conditional_stats = match obj.get("conditionalStats") {
        None => json!([]),
        Some(v @ Value::Array(_)) => v.clone(),
        Some(_) => return None,
    };
    let expires_at = match obj.get("expiresAt") {
        None | Some(Value::Null) => Value::Null,
        Some(v) if v.as_u64().is_some() => v.clone(),
        Some(_) => return None,
    };
    let periodic = match obj.get("periodic") {
        None | Some(Value::Null) => Value::Null,
        Some(v @ Value::Object(_)) => v.clone(),
        Some(_) => return None,
    };
    let sequence = obj.get("sequence")?.as_i64()?;
    Some(json!({
        "key": key,
        "id": id,
        "level": level,
        "type": eff_type,
        "name": name,
        "category": category,
        "stackFamily": stack_family,
        "stackOrder": stack_order,
        "dispellable": dispellable,
        "toggle": toggle,
        "toggleActive": toggle_active,
        "toggleMpDrain": toggle_mp_drain,
        "stats": stats,
        "conditionalStats": conditional_stats,
        "expiresAt": expires_at,
        "periodic": periodic,
        "sequence": sequence,
    }))
}

fn build_effect_stack_meta<'a>(
    row: &'a Value,
    fallback_seq: u64,
) -> Result<l2_hot_combat_core::EffectStackMeta<'a>, String> {
    use l2_hot_combat_core::{EffectKind, EffectStackMeta};
    let key = row
        .get("key")
        .and_then(Value::as_str)
        .ok_or_else(|| "row missing string key".to_string())?;
    let id = match row.get("id") {
        None | Some(Value::Null) => 0u32,
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| "row has invalid id".to_string())?,
    };
    let level = match row.get("level") {
        None | Some(Value::Null) => 1i32,
        Some(v) => v
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .ok_or_else(|| "row has invalid level".to_string())?,
    };
    let debuff_flag = match row.get("debuff") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("row has invalid debuff flag".to_string()),
    };
    let type_str = match row.get("type") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => return Err("row has invalid type".to_string()),
    };
    let kind = if debuff_flag || type_str == Some("debuff") {
        EffectKind::Debuff
    } else {
        EffectKind::Buff
    };
    let stack_family = match row.get("stackFamily") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => return Err("row has invalid stackFamily".to_string()),
    };
    let stack_order = match row.get("stackOrder") {
        None | Some(Value::Null) => 0.0,
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| "row has invalid stackOrder".to_string())?,
    };
    let toggle = match row.get("toggle") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("row has invalid toggle".to_string()),
    };
    let sequence = match row.get("sequence") {
        None | Some(Value::Null) => fallback_seq,
        Some(v) => v
            .as_u64()
            .ok_or_else(|| "row has invalid sequence".to_string())?,
    };
    Ok(EffectStackMeta {
        key,
        id,
        level,
        kind,
        stack_family,
        stack_order,
        toggle,
        sequence,
    })
}

fn effect_expiry_persistence(vector: &Value) -> Outcome {
    use l2_hot_combat_core::{
        check_effect_displacement, is_effect_active, should_persist_effect_all,
    };
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    let Some(exp) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".into());
    };
    if exp.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("effect.expiry_persistence: empty expected".into());
    }
    if let Some(probe_kind) = s(inputs, "probe") {
        match probe_kind {
            "roundtrip" => {
                let now_ms = inputs.get("nowMs").and_then(Value::as_u64).unwrap_or(10_000);
                let p = l2_server::game_server::probe_effect_restore_roundtrip(now_ms);
                let actual = json!({
                    "persistedKeys": p.persisted_keys,
                    "restoredKeys": p.restored_keys,
                    "toggleExpiresIsNone": p.toggle_expires_is_none,
                    "dotPreserved": p.dot_preserved,
                    "dotIntervalMs": p.dot_interval_ms,
                    "dotRemaining": p.dot_remaining,
                    "dotAmount": p.dot_amount as i64,
                });
                let mut diffs = Vec::new();
                cmp_value("out", exp, &actual, &mut diffs);
                return finish(diffs);
            }
            "enter-world-order" => {
                let p_def_add = f_or(inputs, "pDefAdd", 50.0);
                let duration_ms = inputs.get("durationMs").and_then(Value::as_u64).unwrap_or(60_000);
                let p = l2_server::game_server::probe_effect_restore_before_userinfo(
                    p_def_add,
                    duration_ms,
                );
                let actual = json!({
                    "restoredCount": p.restored_count,
                    "pDefDelta": (p.p_def_with - p.p_def_without).round() as i64,
                    "pDefIncreased": p.p_def_with > p.p_def_without,
                    "abnormalPacketOpcode": p.abnormal_packet_opcode,
                    "shortBuffPacketOpcode": p.short_buff_packet_opcode,
                });
                let mut diffs = Vec::new();
                cmp_value("out", exp, &actual, &mut diffs);
                return finish(diffs);
            }
            other => {
                return Outcome::Unsupported(format!(
                    "effect.expiry_persistence: unknown probe '{other}'"
                ));
            }
        }
    }
    if let (Some(exp_at), Some(now_ms)) = (
        inputs.get("expiresAt").and_then(Value::as_u64),
        inputs.get("nowMs").and_then(Value::as_u64),
    ) {
        let mut diffs = Vec::new();
        cmp_value(
            "out",
            exp,
            &json!({ "active": is_effect_active(Some(exp_at), now_ms) }),
            &mut diffs,
        );
        return finish(diffs);
    }
    let Some(now_ms) = inputs.get("nowMs").and_then(Value::as_u64) else {
        return Outcome::Unsupported("effect.expiry_persistence: missing nowMs".into());
    };
    if let Some(effects) = inputs.get("effects").and_then(Value::as_array) {
        let mut persisted = Vec::new();
        let mut includes_buffs = false;
        let mut includes_debuffs = false;
        let mut includes_toggles = false;
        let mut includes_periodic = false;
        let mut expired_excluded = false;
        for row in effects {
            let exp_opt = match row.get("expiresAt") {
                Some(Value::Null) | None => None,
                Some(v) => match v.as_u64() {
                    Some(n) => Some(n),
                    None => {
                        return Outcome::Unsupported(
                            "effect.expiry_persistence: invalid expiresAt".into(),
                        );
                    }
                },
            };
            if !should_persist_effect_all(exp_opt, now_ms) {
                expired_excluded = true;
                continue;
            }
            let Some(norm) = normalize_persisted_effect(row) else {
                return Outcome::Unsupported(
                    "effect.expiry_persistence: incomplete effect row".into(),
                );
            };
            match norm.get("type").and_then(Value::as_str) {
                Some("buff") => includes_buffs = true,
                Some("debuff") => includes_debuffs = true,
                Some("toggle") => includes_toggles = true,
                _ => {}
            }
            if norm.get("toggle").and_then(Value::as_bool) == Some(true) {
                includes_toggles = true;
            }
            if norm.get("periodic").is_some_and(|v| !v.is_null()) {
                includes_periodic = true;
            }
            persisted.push(norm);
        }
        let fields = if persisted.is_empty() {
            Vec::new()
        } else {
            l2_hot_combat_core::PERSISTED_EFFECT_FIELDS.to_vec()
        };
        let first_disp = persisted
            .first()
            .and_then(|v| v.get("dispellable"))
            .cloned()
            .unwrap_or(Value::Null);
        let first_family = persisted
            .first()
            .and_then(|v| v.get("stackFamily"))
            .cloned()
            .unwrap_or(Value::Null);
        let first_order = persisted
            .first()
            .and_then(|v| v.get("stackOrder"))
            .cloned()
            .unwrap_or(Value::Null);
        let first_exp = persisted
            .first()
            .and_then(|v| v.get("expiresAt"))
            .cloned()
            .unwrap_or(Value::Null);
        let actual = json!({
            "persisted": persisted,
            "count": persisted.len(),
            "includesBuffs": includes_buffs,
            "includesDebuffs": includes_debuffs,
            "includesToggles": includes_toggles,
            "includesPeriodic": includes_periodic,
            "expiredExcluded": expired_excluded,
            "fields": fields,
            "dispellable": first_disp,
            "stackFamily": first_family,
            "stackOrder": first_order,
            "expiresAt": first_exp,
        });
        let mut diffs = Vec::new();
        cmp_value("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    if let Some(serialized) = inputs.get("serialized").and_then(Value::as_array) {
        let mut expired_excluded_keys: Vec<String> = Vec::new();
        let mut boundary_excluded = false;
        let mut candidates: Vec<(u64, usize, &Value)> = Vec::new();
        for (idx, row) in serialized.iter().enumerate() {
            let Some(key) = row.get("key").and_then(Value::as_str) else {
                return Outcome::Unsupported("effect.expiry_persistence: row missing key".into());
            };
            let exp_opt = match row.get("expiresAt") {
                Some(Value::Null) | None => None,
                Some(v) => match v.as_u64() {
                    Some(n) => Some(n),
                    None => {
                        return Outcome::Unsupported(
                            "effect.expiry_persistence: invalid serialized expiresAt".into(),
                        );
                    }
                },
            };
            if !is_effect_active(exp_opt, now_ms) {
                if exp_opt == Some(now_ms) {
                    boundary_excluded = true;
                }
                expired_excluded_keys.push(key.to_string());
                continue;
            }
            let seq = match row.get("sequence") {
                None | Some(Value::Null) => idx as u64,
                Some(v) => match v.as_u64() {
                    Some(n) => n,
                    None => {
                        return Outcome::Unsupported(
                            "effect.expiry_persistence: invalid serialized sequence".into(),
                        );
                    }
                },
            };
            candidates.push((seq, idx, row));
        }
        candidates.sort_by_key(|(seq, idx, _)| (*seq, *idx));

        let mut active: Vec<(u64, &Value)> = Vec::new();
        let mut removed_keys: Vec<String> = Vec::new();
        let mut blocked_keys: Vec<String> = Vec::new();
        for (seq, _, row) in candidates {
            let incoming = match build_effect_stack_meta(row, seq) {
                Ok(m) => m,
                Err(msg) => return Outcome::Unsupported(format!("effect.expiry_persistence: {msg}")),
            };
            let mut existing_meta = Vec::with_capacity(active.len());
            for (es, er) in &active {
                match build_effect_stack_meta(er, *es) {
                    Ok(m) => existing_meta.push(m),
                    Err(msg) => return Outcome::Unsupported(format!("effect.expiry_persistence: {msg}")),
                }
            }
            let Some(mut to_remove) = check_effect_displacement(&existing_meta, &incoming) else {
                blocked_keys.push(incoming.key.to_string());
                continue;
            };
            to_remove.sort_unstable();
            for ei in to_remove.into_iter().rev() {
                if let Some(rk) = active.remove(ei).1.get("key").and_then(Value::as_str) {
                    removed_keys.push(rk.to_string());
                }
            }
            active.push((seq, row));
        }

        let restored_keys: Vec<String> = active
            .iter()
            .filter_map(|(_, e)| e.get("key").and_then(Value::as_str).map(str::to_string))
            .collect();
        let first = active.first().map(|(_, r)| *r);
        let periodic = first.and_then(|e| e.get("periodic")).filter(|v| !v.is_null());
        let mp_drain = first
            .and_then(|e| e.get("toggleMpDrain"))
            .cloned()
            .unwrap_or(Value::Null);
        let toggle_active = first
            .and_then(|e| e.get("toggleActive"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let toggle = first
            .and_then(|e| e.get("toggle"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let expires_at = first
            .and_then(|e| e.get("expiresAt"))
            .cloned()
            .unwrap_or(Value::Null);
        let mut actual = json!({
            "restoredKeys": restored_keys,
            "expiredExcludedKeys": expired_excluded_keys,
            "boundaryExcluded": boundary_excluded,
            "removedKeys": removed_keys,
            "blockedKeys": blocked_keys,
            "stackDisplacementReapplied": !removed_keys.is_empty(),
            "periodicNeverNone": periodic.is_some(),
            "toggle": toggle,
            "toggleActive": toggle_active,
            "expiresAt": expires_at,
            "mpDrain": mp_drain,
            "mpDrainContinues": !mp_drain.is_null() && toggle_active,
            "persistsWithoutExpiry": toggle && toggle_active && expires_at.is_null(),
        });
        if let Some(p) = periodic {
            for field in [
                "periodicKind",
                "intervalMs",
                "remainingMs",
                "phaseMs",
                "nextTickAt",
                "remainingTicks",
            ] {
                if let Some(val) = p.get(field) {
                    actual[field] = val.clone();
                }
            }
        }
        let mut diffs = Vec::new();
        cmp_value("out", exp, &actual, &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("effect.expiry_persistence: unrecognized shape".into())
}

fn pet_stats_doc() -> Result<&'static Value, String> {
    static CACHE: OnceLock<Result<Value, String>> = OnceLock::new();
    let res = CACHE.get_or_init(|| {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/Pets/c4-stats.json");
        let raw = std::fs::read_to_string(&path)
            .map_err(|err| format!("cannot read data/Pets/c4-stats.json: {err}"))?;
        let parsed: Value = serde_json::from_str(&raw)
            .map_err(|err| format!("invalid data/Pets/c4-stats.json: {err}"))?;
        let rows = parsed
            .get("rows")
            .and_then(Value::as_array)
            .ok_or_else(|| "data/Pets/c4-stats.json missing rows".to_string())?;
        let first = rows
            .first()
            .cloned()
            .ok_or_else(|| "data/Pets/c4-stats.json rows is empty".to_string())?;
        Ok(json!({
            "rowCount": rows.len(),
            "firstRow": first,
        }))
    });
    res.as_ref().map_err(Clone::clone)
}

fn summon_pet_cubic(vector: &Value) -> Outcome {
    let Some(inputs) = inputs_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing inputs".into());
    };
    let Some(exp) = expected_of(vector).filter(|v| v.is_object()) else {
        return Outcome::Unsupported("missing expected".into());
    };
    if exp.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("summon.pet_cubic: empty expected".into());
    }
    if let Some(lvl_i) = inputs.get("mastery143Level").and_then(Value::as_i64) {
        let Ok(lvl) = i32::try_from(lvl_i) else {
            return Outcome::Unsupported("summon.pet_cubic: mastery143Level out of i32".into());
        };
        let mut diffs = Vec::new();
        cmp_value(
            "out",
            exp,
            &json!({ "slots": l2_hot_combat_core::cubic_slots(lvl) }),
            &mut diffs,
        );
        return finish(diffs);
    }
    if s(inputs, "audit") == Some("data/Pets/c4-stats.json") {
        let audit = match pet_stats_doc() {
            Ok(v) => v,
            Err(err) => return Outcome::Unsupported(err),
        };
        let mut diffs = Vec::new();
        cmp_value("out", exp, audit, &mut diffs);
        return finish(diffs);
    }
    if s(inputs, "audit") == Some("CubicControl.CubicSkills") {
        use std::collections::BTreeSet;
        let Some(active) = repo_json_abs("data/Skills/Active/active.json") else {
            return Outcome::Unsupported("summon.pet_cubic: cannot read active.json".into());
        };
        let Some(active_rows) = active.as_array() else {
            return Outcome::Unsupported("summon.pet_cubic: active.json is not an array".into());
        };
        let skill_name = |sid: i64| -> String {
            active_rows
                .iter()
                .find(|r| i(r, "selfId") == Some(sid))
                .and_then(|r| r.get("template"))
                .and_then(|t| s(t, "name"))
                .unwrap_or("")
                .to_string()
        };
        let Some(exp_table) = exp.get("table").and_then(Value::as_object) else {
            return Outcome::Unsupported("summon.pet_cubic: missing expected.table".into());
        };
        let mut diffs = Vec::new();
        let mut seen_ids: BTreeSet<i64> = BTreeSet::new();
        for (cid_str, exp_entries_v) in exp_table {
            let Ok(cid) = cid_str.parse::<i16>() else {
                diffs.push(format!("invalid cubic id {cid_str}"));
                continue;
            };
            let Some(exp_entries) = exp_entries_v.as_array() else {
                diffs.push(format!("cubic {cid}: expected array"));
                continue;
            };
            for (roll_idx, entry) in exp_entries.iter().enumerate() {
                let Some(exp_powers) = entry.get("powers").and_then(Value::as_array) else {
                    diffs.push(format!("cubic {cid}[{roll_idx}]: missing powers"));
                    continue;
                };
                let mut actual_powers = Vec::with_capacity(exp_powers.len());
                let exp_id = i(entry, "id");
                let exp_name = s(entry, "name");
                let exp_buff = entry.get("buff").and_then(Value::as_u64).unwrap_or(0);
                for lvl in 1..=(exp_powers.len() as i32) {
                    let Some(spec) = l2_hot_combat_core::cubic_action_spec(cid, lvl, roll_idx) else {
                        diffs.push(format!("cubic_action_spec({cid}, {lvl}, {roll_idx}) returned None"));
                        continue;
                    };
                    let got_id = i64::from(spec.action_skill_id);
                    if let Some(eid) = exp_id {
                        cmp_i(&format!("table.{cid}[{roll_idx}].lvl{lvl}.id"), eid, got_id, &mut diffs);
                    }
                    if let Some(ename) = exp_name {
                        cmp_s(&format!("table.{cid}[{roll_idx}].lvl{lvl}.name"), ename, &skill_name(got_id), &mut diffs);
                    }
                    cmp_i(
                        &format!("table.{cid}[{roll_idx}].lvl{lvl}.buff"),
                        i64::try_from(exp_buff).unwrap_or(i64::MAX),
                        i64::try_from(spec.buff_duration_ms).unwrap_or(i64::MAX),
                        &mut diffs,
                    );
                    actual_powers.push(json!(spec.power as i64));
                    seen_ids.insert(got_id);
                }
                cmp_value(&format!("table.{cid}[{roll_idx}].powers"), &json!(exp_powers), &json!(actual_powers), &mut diffs);
            }
        }
        if let Some(exp_ids) = exp.get("cubicSkillIds") {
            let actual_ids: Vec<i64> = seen_ids.into_iter().collect();
            cmp_value("cubicSkillIds", exp_ids, &json!(actual_ids), &mut diffs);
        }
        return finish(diffs);
    }
    if let Some(item_id) = inputs.get("selfId").and_then(Value::as_i64) {
        let Ok(id_i32) = i32::try_from(item_id) else {
            return Outcome::Unsupported("summon.pet_cubic: selfId out of i32".into());
        };
        let mapping = resolve_item_skill(id_i32).map(|def| {
            json!({
                "selfId": def.self_id,
                "skillId": def.skill_id,
                "level": def.level,
            })
        });
        let mut diffs = Vec::new();
        cmp_value("out", exp, &json!({ "mapping": mapping }), &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("summon.pet_cubic: unrecognized shape".into())
}

// ---------------------------------------------------------------------------
// stats.effect_stat_keys
// ---------------------------------------------------------------------------

fn d3_load_all_skill_names(
    root: &std::path::Path,
) -> Result<std::collections::BTreeMap<i32, String>, String> {
    let mut names = std::collections::BTreeMap::<i32, String>::new();
    for rel in [
        "data/Skills/Active/active.json",
        "data/Skills/Passive/passive.json",
        "data/Skills/Switch/switch.json",
    ] {
        let Some(path) = d3_resolve_repo_path(root, rel)? else {
            return Err(format!("{rel} unavailable"));
        };
        let raw = std::fs::read_to_string(&path).map_err(|e| format!("read {rel}: {e}"))?;
        let val: Value = serde_json::from_str(&raw).map_err(|e| format!("parse {rel}: {e}"))?;
        let Some(rows) = val.as_array() else {
            return Err(format!("{rel} not array"));
        };
        for row in rows {
            let Some(sid) = i(row, "selfId").and_then(|v| i32::try_from(v).ok()) else {
                continue;
            };
            if let Some(name) = row
                .get("template")
                .and_then(|t| t.get("name"))
                .and_then(Value::as_str)
            {
                names.entry(sid).or_insert_with(|| name.to_string());
            }
        }
    }
    Ok(names)
}

fn modifier_stat_value(mods: &EffectStatModifiers, key: &str) -> Option<f64> {
    use l2_hot_combat_core::{
        ATTACKER_BONUS_STAT_KEYS, DAMAGE_VULN_STAT_KEYS, PVP_DAMAGE_STAT_KEYS,
        TRAIT_RESIST_STAT_KEYS,
    };
    let snapshot = DamageModifierStats::from_modifiers(mods);
    if DAMAGE_VULN_STAT_KEYS.contains(&key) {
        Some(snapshot.target_vuln_mul(key))
    } else if ATTACKER_BONUS_STAT_KEYS.contains(&key) {
        Some(snapshot.attacker_bonus_mul(key))
    } else if PVP_DAMAGE_STAT_KEYS.contains(&key) {
        let kind = match key {
            "pvpPhysDmg" => PvpDamageKind::Melee,
            "pvpPhysSkillsDmg" => PvpDamageKind::PhysicalSkill,
            "pvpMagicalDmg" => PvpDamageKind::Magic,
            _ => return None,
        };
        Some(snapshot.pvp_damage_mul(kind))
    } else if TRAIT_RESIST_STAT_KEYS.contains(&key) {
        Some(mods.trait_resist_add(key))
    } else {
        None
    }
}

fn audit_modifier_key_domain(exp: &Value) -> Outcome {
    use std::collections::{BTreeMap, BTreeSet};
    use l2_hot_combat_core::{
        ATTACKER_BONUS_STAT_KEYS, DAMAGE_VULN_STAT_KEYS, PVP_DAMAGE_STAT_KEYS,
        TRAIT_RESIST_STAT_KEYS,
    };
    use l2_items_core::armor_sets::SET_SKILLS;
    use l2_items_core::equipment_skills_data::{CONDITIONAL_SKILL_STATS, SKILLS};
    use l2_skills_core::skill_rules::{RuleAttr, StatValue};
    use l2_skills_core::skill_rules_data::RULES;

    let Some(root) = d3_repo_root() else {
        return Outcome::Unsupported("stats.effect_stat_keys: repo root unavailable".into());
    };
    let ws_path = match d3_resolve_repo_path(&root, "data/Items/weapon_sa.json") {
        Ok(Some(p)) => p,
        Ok(None) => {
            return Outcome::Unsupported("stats.effect_stat_keys: weapon_sa.json unavailable".into());
        }
        Err(e) => return Outcome::Unsupported(format!("stats.effect_stat_keys: {e}")),
    };
    let ws_raw = match std::fs::read_to_string(&ws_path) {
        Ok(s) => s,
        Err(e) => {
            return Outcome::Unsupported(format!(
                "stats.effect_stat_keys: read weapon_sa.json: {e}"
            ));
        }
    };
    let ws_val: Value = match serde_json::from_str(&ws_raw) {
        Ok(v) => v,
        Err(e) => {
            return Outcome::Unsupported(format!(
                "stats.effect_stat_keys: parse weapon_sa.json: {e}"
            ));
        }
    };
    let Some(weapons) = ws_val.get("weapons").and_then(Value::as_object) else {
        return Outcome::Unsupported(
            "stats.effect_stat_keys: weapon_sa.json missing weapons".into(),
        );
    };

    let mut impl_keys = BTreeSet::<&'static str>::new();
    for k in ATTACKER_BONUS_STAT_KEYS
        .iter()
        .chain(DAMAGE_VULN_STAT_KEYS.iter())
        .chain(PVP_DAMAGE_STAT_KEYS.iter())
        .chain(TRAIT_RESIST_STAT_KEYS.iter())
    {
        impl_keys.insert(*k);
    }
    let handled_existing = ["reflectDam"];
    // Classify residual modifier-family keys independently of `exp` so empty or
    // mutated expectations cannot pass and newly added `*Vuln`/`*Resist`/`*Dmg` keys fail loudly.
    let is_unhandled_modifier_key = |k: &str| -> bool {
        !impl_keys.contains(k)
            && k != "reflectDam"
            && (k.ends_with("Vuln")
                || k.ends_with("Resist")
                || k.ends_with("Dmg")
                || matches!(
                    k,
                    "absorbDam"
                        | "absorbDamMul"
                        | "atkReuseMul"
                        | "breathAdd"
                        | "cancelAdd"
                        | "gainHpMul"
                        | "mCritRate"
                        | "reflectSkillMagic"
                        | "reflectSkillPhysic"
                        | "shieldDefAngle"
                ))
    };

    let count_map = |raw_counts: &BTreeMap<String, i64>| -> serde_json::Map<String, Value> {
        let mut out = serde_json::Map::new();
        for (k, c) in raw_counts {
            if impl_keys.contains(k.as_str()) {
                out.insert(k.clone(), json!(c));
            }
        }
        out
    };
    let unhandled_list = |raw_counts: &BTreeMap<String, i64>| -> Vec<String> {
        raw_counts
            .keys()
            .filter(|k| is_unhandled_modifier_key(k.as_str()))
            .cloned()
            .collect()
    };

    let mut ws_counts = BTreeMap::<String, i64>::new();
    for w in weapons.values() {
        if let Some(st) = w.get("stats").and_then(Value::as_object) {
            for k in st.keys() {
                *ws_counts.entry(k.clone()).or_default() += 1;
            }
        }
        if let Some(conds) = w.get("conditionalStats").and_then(Value::as_array) {
            for c in conds {
                if let Some(st) = c.get("stats").and_then(Value::as_object) {
                    for k in st.keys() {
                        *ws_counts.entry(k.clone()).or_default() += 1;
                    }
                }
            }
        }
    }

    let mut eq_counts = BTreeMap::<String, i64>::new();
    for sk in SKILLS {
        for lvl in sk.levels {
            for kv in lvl.stats {
                *eq_counts.entry(kv.key.to_string()).or_default() += 1;
            }
        }
    }
    for csk in CONDITIONAL_SKILL_STATS {
        for lvl in csk.levels {
            for entry in lvl.entries {
                for kv in entry.stats {
                    *eq_counts.entry(kv.key.to_string()).or_default() += 1;
                }
            }
        }
    }

    let mut ar_counts = BTreeMap::<String, i64>::new();
    for sk in SET_SKILLS {
        for kv in sk.stats {
            *ar_counts.entry(kv.key.to_string()).or_default() += 1;
        }
        for entry in sk.conditional_stats {
            for kv in entry.stats {
                *ar_counts.entry(kv.key.to_string()).or_default() += 1;
            }
        }
    }

    let mut sr_counts = BTreeMap::<String, i64>::new();
    for rule in RULES {
        for attr in rule.attrs {
            match attr {
                RuleAttr::Stats(list) => {
                    for (k, v) in *list {
                        if matches!(v, StatValue::Num(_)) {
                            *sr_counts.entry((*k).to_string()).or_default() += 1;
                        }
                    }
                }
                RuleAttr::StatsByLevel(list) => {
                    for (k, _) in *list {
                        *sr_counts.entry((*k).to_string()).or_default() += 1;
                    }
                }
                RuleAttr::SelfEffect(eff) => {
                    for (k, v) in eff.stats {
                        if matches!(v, StatValue::Num(_)) {
                            *sr_counts.entry((*k).to_string()).or_default() += 1;
                        }
                    }
                }
                RuleAttr::ConditionalStats(conds) => {
                    for c in *conds {
                        for (k, v) in c.stats {
                            if matches!(v, StatValue::Num(_)) {
                                *sr_counts.entry((*k).to_string()).or_default() += 1;
                            }
                        }
                        for (k, _) in c.stats_by_level {
                            *sr_counts.entry((*k).to_string()).or_default() += 1;
                        }
                    }
                }
                RuleAttr::SituationalStats(sits) => {
                    for s in *sits {
                        for (k, v) in s.stats {
                            if matches!(v, StatValue::Num(_)) {
                                *sr_counts.entry((*k).to_string()).or_default() += 1;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let mut resist_with = Vec::<&str>::new();
    let mut resist_without = Vec::<&str>::new();
    for k in TRAIT_RESIST_STAT_KEYS {
        let present = ws_counts.contains_key(k)
            || eq_counts.contains_key(k)
            || ar_counts.contains_key(k)
            || sr_counts.contains_key(k);
        if present {
            resist_with.push(k);
        } else {
            resist_without.push(k);
        }
    }
    resist_with.sort_unstable();
    resist_without.sort_unstable();

    let actual = json!({
        "implementedKeys": impl_keys.iter().copied().collect::<Vec<_>>(),
        "handledExistingModifierKeys": handled_existing,
        "sources": [
            "data/Items/weapon_sa.json",
            "crates/l2-items-core/src/equipment_skills_data.rs",
            "crates/l2-items-core/src/armor_sets.rs",
            "crates/l2-skills-core/src/skill_rules_data.rs",
        ],
        "weaponSaOccurrences": Value::Object(count_map(&ws_counts)),
        "equipmentSkillOccurrences": Value::Object(count_map(&eq_counts)),
        "armorSetOccurrences": Value::Object(count_map(&ar_counts)),
        "skillRuleOccurrences": Value::Object(count_map(&sr_counts)),
        "handledExistingModifierKeyOccurrences": {
            "reflectDam": {
                "weaponSa": ws_counts.get("reflectDam").copied().unwrap_or(0),
                "equipmentSkills": eq_counts.get("reflectDam").copied().unwrap_or(0),
                "armorSets": ar_counts.get("reflectDam").copied().unwrap_or(0),
                "skillRules": sr_counts.get("reflectDam").copied().unwrap_or(0),
            }
        },
        "resistKeysWithDataSource": resist_with,
        "resistKeysWithoutDataSource": resist_without,
        "unhandledModifierKeysBySource": {
            "weaponSa": unhandled_list(&ws_counts),
            "equipmentSkills": unhandled_list(&eq_counts),
            "armorSets": unhandled_list(&ar_counts),
            "skillRules": unhandled_list(&sr_counts),
        },
    });
    let mut diffs = Vec::new();
    for key in [
        "implementedKeys",
        "handledExistingModifierKeys",
        "sources",
        "resistKeysWithDataSource",
        "resistKeysWithoutDataSource",
    ] {
        let mut e_list: Vec<String> = exp
            .get(key)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default();
        let mut a_list: Vec<String> = actual
            .get(key)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default();
        e_list.sort();
        a_list.sort();
        if e_list != a_list {
            diffs.push(format!("{key}: expected {e_list:?}, actual {a_list:?}"));
        }
    }
    for key in [
        "weaponSaOccurrences",
        "equipmentSkillOccurrences",
        "armorSetOccurrences",
        "skillRuleOccurrences",
        "handledExistingModifierKeyOccurrences",
        "unhandledModifierKeysBySource",
    ] {
        match (exp.get(key), actual.get(key)) {
            (Some(ev), Some(av)) => d3_exact_cmp(key, ev, av, &mut diffs),
            _ => diffs.push(format!("missing {key}")),
        }
    }
    finish(diffs)
}

fn audit_crit_stat_keys(exp: &Value) -> Outcome {
    use std::collections::{BTreeMap, BTreeSet};
    use l2_hot_combat_core::{
        CRITICAL_ANGER_ADD, CRITICAL_ANGER_MIN_HP, CRITICAL_ANGER_WEAPON_SELF_ID,
    };
    use l2_items_core::equipment_skills_data::{ITEM_SKILLS, SKILLS};
    use l2_skills_core::skill_rules::{RuleAttr, StatValue};
    use l2_skills_core::skill_rules_data::RULES;

    let Some(root) = d3_repo_root() else {
        return Outcome::Unsupported("stats.effect_stat_keys: repo root unavailable".into());
    };
    let names = match d3_load_all_skill_names(&root) {
        Ok(m) => m,
        Err(e) => return Outcome::Unsupported(format!("stats.effect_stat_keys: {e}")),
    };
    let ws_path = match d3_resolve_repo_path(&root, "data/Items/weapon_sa.json") {
        Ok(Some(p)) => p,
        Ok(None) => {
            return Outcome::Unsupported("stats.effect_stat_keys: weapon_sa.json unavailable".into());
        }
        Err(e) => return Outcome::Unsupported(format!("stats.effect_stat_keys: {e}")),
    };
    let ws_raw = match std::fs::read_to_string(&ws_path) {
        Ok(s) => s,
        Err(e) => {
            return Outcome::Unsupported(format!(
                "stats.effect_stat_keys: read weapon_sa.json: {e}"
            ));
        }
    };
    let ws_val: Value = match serde_json::from_str(&ws_raw) {
        Ok(v) => v,
        Err(e) => {
            return Outcome::Unsupported(format!(
                "stats.effect_stat_keys: parse weapon_sa.json: {e}"
            ));
        }
    };
    let Some(weapons) = ws_val.get("weapons").and_then(Value::as_object) else {
        return Outcome::Unsupported(
            "stats.effect_stat_keys: weapon_sa.json missing weapons".into(),
        );
    };

    let collect_base_skills = |stat_key: &str| -> Vec<Value> {
        let mut rows = Vec::<(i32, Value)>::new();
        for rule in RULES {
            let mut vals = Vec::<Value>::new();
            for attr in rule.attrs {
                match attr {
                    RuleAttr::Stats(list) => {
                        for (k, v) in *list {
                            if *k == stat_key {
                                if let StatValue::Num(n) = v {
                                    if let Some(jv) = d3_norm_num(*n) {
                                        vals.push(jv);
                                    }
                                }
                            }
                        }
                    }
                    RuleAttr::StatsByLevel(list) => {
                        for (k, arr) in *list {
                            if *k == stat_key {
                                for v in *arr {
                                    if let StatValue::Num(n) = v {
                                        if let Some(jv) = d3_norm_num(*n) {
                                            vals.push(jv);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            if !vals.is_empty() {
                let sem = resolve_rule(rule.skill_id, 1, "", 0.0, 0.0, false, 0.0);
                let name = names.get(&rule.skill_id).cloned().unwrap_or_default();
                rows.push((
                    rule.skill_id,
                    json!({
                        "skillId": rule.skill_id,
                        "name": name,
                        "skillType": sem.skill_type,
                        "values": vals,
                    }),
                ));
            }
        }
        rows.sort_by_key(|(id, _)| *id);
        rows.into_iter().map(|(_, v)| v).collect()
    };

    let mut sit_rows = Vec::<(i32, Value)>::new();
    for rule in RULES {
        let mut entries = Vec::<Value>::new();
        for attr in rule.attrs {
            if let RuleAttr::SituationalStats(sits) = attr {
                for s in *sits {
                    let mut vals = Vec::<Value>::new();
                    for (k, v) in s.stats {
                        if *k == "pCritDamageMul" {
                            if let StatValue::Num(n) = v {
                                if let Some(jv) = d3_norm_num(*n) {
                                    vals.push(jv);
                                }
                            }
                        }
                    }
                    if !vals.is_empty() {
                        entries.push(json!({
                            "position": s.position,
                            "weaponKinds": s.weapon_kinds,
                            "values": vals,
                        }));
                    }
                }
            }
        }
        if !entries.is_empty() {
            let sem = resolve_rule(rule.skill_id, 1, "", 0.0, 0.0, false, 0.0);
            let name = names.get(&rule.skill_id).cloned().unwrap_or_default();
            sit_rows.push((
                rule.skill_id,
                json!({
                    "skillId": rule.skill_id,
                    "name": name,
                    "skillType": sem.skill_type,
                    "situational": entries,
                }),
            ));
        }
    }
    sit_rows.sort_by_key(|(id, _)| *id);
    let p_crit_dmg_mul_sit: Vec<Value> = sit_rows.into_iter().map(|(_, v)| v).collect();

    let skill_by_id: BTreeMap<i32, &_> = SKILLS.iter().map(|s| (s.skill_id, s)).collect();
    let collect_equip_items = |stat_key: &str| -> Vec<Value> {
        let mut rows = Vec::<(i32, Value)>::new();
        for item in ITEM_SKILLS {
            let Some(sk) = skill_by_id.get(&item.skill_id) else {
                continue;
            };
            let Some(lvl) = sk.levels.iter().find(|l| l.level == item.level) else {
                continue;
            };
            if let Some(kv) = lvl.stats.iter().find(|kv| kv.key == stat_key) {
                if let Some(jv) = d3_norm_num(kv.val) {
                    rows.push((
                        item.self_id,
                        json!({
                            "itemSelfId": item.self_id,
                            "name": item.name,
                            "skillId": item.skill_id,
                            "level": item.level,
                            "value": jv,
                        }),
                    ));
                }
            }
        }
        rows.sort_by_key(|(id, _)| *id);
        rows.into_iter().map(|(_, v)| v).collect()
    };

    let mut sa_entries = Vec::<(i64, Value)>::new();
    let mut uncond_count = 0i64;
    let mut cond_count = 0i64;
    let mut min_enchants = BTreeSet::<i64>::new();
    for (wid_str, w) in weapons {
        let Ok(wid) = wid_str.parse::<i64>() else {
            continue;
        };
        let name = w.get("name").and_then(Value::as_str).unwrap_or("");
        if let Some(val) = w
            .get("stats")
            .and_then(|s| s.get("pCritDamageAdd"))
            .and_then(Value::as_f64)
        {
            if let Some(jv) = d3_norm_num(val) {
                uncond_count += 1;
                sa_entries.push((
                    wid,
                    json!({
                        "weaponSelfId": wid,
                        "name": name,
                        "kind": "unconditional",
                        "value": jv,
                    }),
                ));
            }
        }
        if let Some(conds) = w.get("conditionalStats").and_then(Value::as_array) {
            for c in conds {
                if let Some(val) = c
                    .get("stats")
                    .and_then(|s| s.get("pCritDamageAdd"))
                    .and_then(Value::as_f64)
                {
                    if let Some(jv) = d3_norm_num(val) {
                        cond_count += 1;
                        let cond = c.get("condition").cloned().unwrap_or(Value::Null);
                        if let Some(me) = cond.get("minEnchantLevel").and_then(as_i64) {
                            min_enchants.insert(me);
                        }
                        sa_entries.push((
                            wid,
                            json!({
                                "weaponSelfId": wid,
                                "name": name,
                                "kind": "conditional",
                                "value": jv,
                                "condition": cond,
                            }),
                        ));
                    }
                }
            }
        }
    }
    sa_entries.sort_by_key(|(id, _)| *id);
    let sa_values: Vec<Value> = sa_entries.into_iter().map(|(_, v)| v).collect();

    let anger_item = ITEM_SKILLS
        .iter()
        .find(|it| it.self_id as u32 == CRITICAL_ANGER_WEAPON_SELF_ID);
    let anger_json = match anger_item {
        Some(it) => json!({
            "itemSelfId": it.self_id,
            "name": it.name,
            "passiveSkillId": it.skill_id,
            "passiveLevel": it.level,
            "add": d3_norm_num(CRITICAL_ANGER_ADD).unwrap_or(json!(CRITICAL_ANGER_ADD)),
            "hpHigherThan": d3_norm_num(CRITICAL_ANGER_MIN_HP).unwrap_or(json!(CRITICAL_ANGER_MIN_HP)),
        }),
        None => Value::Null,
    };

    let actual = json!({
        "pCritDamageAddSkills": collect_base_skills("pCritDamageAdd"),
        "pCritDamageMulSkills": collect_base_skills("pCritDamageMul"),
        "pCritDamageMulSituationalSkills": p_crit_dmg_mul_sit,
        "mCritRateMulSkills": collect_base_skills("mCritRateMul"),
        "mCritRateAddSkills": collect_base_skills("mCritRateAdd"),
        "pCritDamageAddEquipmentItems": collect_equip_items("pCritDamageAdd"),
        "pCritDamageAddWeaponSaEntries": sa_values,
        "pCritDamageAddWeaponSaSummary": {
            "entryCount": uncond_count + cond_count,
            "unconditionalCount": uncond_count,
            "conditionalCount": cond_count,
            "conditionalMinEnchantLevels": min_enchants.into_iter().collect::<Vec<_>>(),
        },
        "pCritDamageMulEquipmentItems": collect_equip_items("pCritDamageMul"),
        "mCritRateMulEquipmentItems": collect_equip_items("mCritRateMul"),
        "mCritRateAddEquipmentItems": collect_equip_items("mCritRateAdd"),
        "criticalAngerWeapon": anger_json,
        "residualUnhandledFlatMcritRateEquipmentItems": collect_equip_items("mCritRate"),
    });
    let mut diffs = Vec::new();
    d3_exact_cmp("out", exp, &actual, &mut diffs);
    finish(diffs)
}

fn stats_effect_stat_keys(vector: &Value) -> Outcome {
    let (Some(inputs), Some(exp)) = (inputs_of(vector), expected_of(vector)) else {
        return Outcome::Unsupported("stats.effect_stat_keys: missing inputs/expected".into());
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "data-audit-modifier-key-domain" {
        return audit_modifier_key_domain(exp);
    }
    if vid == "data-audit-crit-stat-keys" {
        return audit_crit_stat_keys(exp);
    }
    if let Some(entries) = inputs.get("entries").and_then(Value::as_array) {
        let mut mods = EffectStatModifiers::default();
        for entry in entries {
            let (Some(key), Some(val)) = (s(entry, "key"), opt_f(entry, "value")) else {
                return Outcome::Unsupported("stats.effect_stat_keys: invalid entry".into());
            };
            mods.apply_stat(key, val);
        }
        let Some(exp_mods) = exp.get("modifiers").and_then(Value::as_object) else {
            return Outcome::Unsupported("stats.effect_stat_keys: missing expected.modifiers".into());
        };
        if exp_mods.is_empty() {
            return Outcome::Unsupported("stats.effect_stat_keys: empty expected.modifiers".into());
        }
        let mut diffs = Vec::new();
        for (key, raw) in exp_mods {
            let Some(want) = raw.as_f64().or_else(|| raw.as_i64().map(|n| n as f64)) else {
                diffs.push(format!("modifiers.{key}: non-numeric expected"));
                continue;
            };
            match modifier_stat_value(&mods, key) {
                Some(got) => {
                    if (got - want).abs() > 1e-12 * want.abs().max(1.0) {
                        diffs.push(format!("modifiers.{key}: expected {want}, got {got}"));
                    }
                }
                None => diffs.push(format!("modifiers.{key}: unknown modifier key")),
            }
        }
        return finish(diffs);
    }
    if let Some(modifiers) = inputs.get("modifiers").and_then(Value::as_array) {
        let mut mods = EffectStatModifiers::default();
        for entry in modifiers {
            let (Some(key), Some(val)) = (s(entry, "key"), opt_f(entry, "value")) else {
                return Outcome::Unsupported("stats.effect_stat_keys: invalid modifier".into());
            };
            mods.apply_stat(key, val);
        }
        let mut diffs = Vec::new();
        for (key, actual) in [
            ("pCritDamageMul", mods.p_crit_damage_mul),
            ("pCritDamageAdd", mods.p_crit_damage_add),
            ("mCritRateMul", mods.m_crit_rate_mul),
            ("mCritRateAdd", mods.m_crit_rate_add),
        ] {
            let Some(want) = exp.get(key).and_then(as_f64) else {
                return Outcome::Unsupported(format!(
                    "stats.effect_stat_keys: missing or non-numeric expected.{key}"
                ));
            };
            cmp_f(key, want, actual, &mut diffs);
        }
        return finish(diffs);
    }
    Outcome::Unsupported("stats.effect_stat_keys: unrecognized shape".into())
}

#[cfg(test)]
mod reflect_audit_tests {
    use super::*;

    #[test]
    fn stats_effect_stat_keys_rejects_non_numeric_expected_values() {
        let non_numeric = json!({
            "id": "crit-non-numeric",
            "inputs": { "modifiers": [] },
            "expected": {
                "pCritDamageMul": "invalid",
                "pCritDamageAdd": 0.0,
                "mCritRateMul": 1.0,
                "mCritRateAdd": 0.0
            }
        });
        assert!(matches!(
            stats_effect_stat_keys(&non_numeric),
            Outcome::Unsupported(_)
        ));
    }

    #[test]
    fn reflect_source_audit_checks_stat_drift_and_reports_dynamic_count_gap() {
        // Drift on each stat value must fail immediately even when raidBossExcluded is present.
        for (field, want, needle) in [
            ("armorSet3551ReflectDam", 6, "armorSet3551ReflectDam: expected 6, actual 5"),
            ("infinityReflectDam", 11, "infinityReflectDam: expected all 11"),
            ("infinityReflectSkill", 12, "infinityReflectSkill: expected all 12"),
        ] {
            let mut expected = serde_json::Map::new();
            expected.insert(field.to_string(), json!(want));
            expected.insert("raidBossExcluded".to_string(), json!(true));
            let vec_json = json!({
                "inputs": { "audit": "reflect stat entries" },
                "expected": expected
            });
            match effect_damage_reflection(&vec_json) {
                Outcome::Fail(msg) => assert!(msg.contains(needle), "expected {needle:?} in {msg:?}"),
                other => panic!("expected Fail for {field}={want}, got {other:?}"),
            }
        }

        // Canonical effects.json shape now passes against the 5 Infinity reflectSkill entries
        // and l2_hot_combat_core::skill_reflect_allowed(is_raid_boss).
        let audit_vec = json!({
            "inputs": { "audit": "reflect stat entries" },
            "expected": {
                "armorSet3551ReflectDam": 5,
                "infinityReflectDam": 9,
                "infinityReflectSkill": 10,
                "equipmentReflectSkillEntryCount": 5,
                "raidBossExcluded": true
            }
        });
        assert_eq!(effect_damage_reflection(&audit_vec), Outcome::Pass);

        // Negative control: wrong entry count fails instead of passing silently.
        let count_only = json!({
            "inputs": { "audit": "reflect stat entries" },
            "expected": {
                "armorSet3551ReflectDam": 5,
                "infinityReflectDam": 9,
                "infinityReflectSkill": 10,
                "equipmentReflectSkillEntryCount": 6
            }
        });
        assert!(matches!(effect_damage_reflection(&count_only), Outcome::Fail(_)));

        // Negative control: inverted raidBossExcluded fails.
        let raid_only = json!({
            "inputs": { "audit": "reflect stat entries" },
            "expected": {
                "armorSet3551ReflectDam": 5,
                "infinityReflectDam": 9,
                "infinityReflectSkill": 10,
                "equipmentReflectSkillEntryCount": 5,
                "raidBossExcluded": false
            }
        });
        assert!(matches!(effect_damage_reflection(&raid_only), Outcome::Fail(_)));

        // Empty expected object must return Unsupported (checked == 0 guard).
        let empty = json!({
            "inputs": { "audit": "reflect stat entries" },
            "expected": {}
        });
        assert!(matches!(effect_damage_reflection(&empty), Outcome::Unsupported(_)));

        // Positive control: additive C4 melee reflection keeps full target damage (100) and reflects 20.
        let melee = json!({
            "inputs": { "damage": 100, "percent": 20, "maxHp": 500, "bow": false },
            "expected": { "outDamage": 100, "reflected": 20 }
        });
        assert_eq!(effect_damage_reflection(&melee), Outcome::Pass);
    }
}

#[cfg(test)]
mod w6_d3_closure_tests {
    use super::*;

    #[test]
    fn d3_honest_unsupported_and_cubic_per_level_controls() {
        let sa_pos = json!({
            "id": "proc-5606",
            "inputs": { "weaponId": 5606, "mAtk": 100, "power": 8, "mDef": 50 },
            "expected": { "chance": 30, "extraDamage": 145.6 }
        });
        assert_eq!(sa_weapon_procs(&sa_pos), Outcome::Pass);
        let sa_neg = json!({
            "id": "proc-5606",
            "inputs": { "weaponId": 5606, "mAtk": 100, "power": 8, "mDef": 50 },
            "expected": { "chance": 25, "extraDamage": 145.6 }
        });
        assert!(matches!(sa_weapon_procs(&sa_neg), Outcome::Fail(_)));
        let mp_data = json!({
            "id": "proc-magic-paralyze-data",
            "inputs": { "skillKeys": [[3075, 1], [3075, 2], [3079, 1], [3079, 2], [3079, 3], [3079, 4], [3079, 5], [3079, 6]] },
            "expected": {
                "abnormalTimeMs": 120000,
                "activateRate": 20,
                "lvBonusRate": 1,
                "effect": "paralyze",
                "effectType": "debuff",
                "basicProperty": "wit",
                "target": "enemy",
                "trait": "paralyze",
                "stackFamily": "paralyze",
                "stackOrder": 1,
                "skillLevels": {
                    "3075": [[1, 64], [2, 67]],
                    "3079": [[1, 46], [2, 49], [3, 52], [4, 55], [5, 28], [6, 61]]
                }
            }
        });
        assert_eq!(sa_weapon_procs(&mp_data), Outcome::Pass);
        let mut mp_data_neg = mp_data;
        mp_data_neg["expected"]["abnormalTimeMs"] = json!(15000);
        assert!(matches!(sa_weapon_procs(&mp_data_neg), Outcome::Fail(_)));
        let mp_bind = json!({
            "id": "proc-magic-paralyze-bindings",
            "inputs": { "weaponIds": [5639, 6315, 7718] },
            "expected": {
                "c4Bindings": {
                    "5639": { "skillId": 3075, "level": 1, "chance": 5 },
                    "6315": { "skillId": 3079, "level": 3, "chance": 5 },
                    "7718": { "skillId": 3079, "level": 3, "chance": 5 }
                },
                "has3079Level3": true
            }
        });
        assert_eq!(sa_weapon_procs(&mp_bind), Outcome::Pass);
        let mut mp_bind_neg = mp_bind;
        mp_bind_neg["expected"]["c4Bindings"]["5639"]["chance"] = json!(10);
        assert!(matches!(sa_weapon_procs(&mp_bind_neg), Outcome::Fail(_)));

        let eff_rt = json!({
            "inputs": { "probe": "roundtrip", "nowMs": 10000 },
            "expected": {
                "persistedKeys": ["buff1", "debuff1", "toggle1", "dot1"],
                "restoredKeys": ["buff1", "debuff1", "toggle1", "dot1"],
                "toggleExpiresIsNone": true,
                "dotPreserved": true,
                "dotIntervalMs": 3000,
                "dotRemaining": 4,
                "dotAmount": 18
            }
        });
        assert_eq!(effect_expiry_persistence(&eff_rt), Outcome::Pass);
        let mut eff_rt_neg = eff_rt;
        eff_rt_neg["expected"]["toggleExpiresIsNone"] = json!(false);
        assert!(matches!(effect_expiry_persistence(&eff_rt_neg), Outcome::Fail(_)));
        let eff_ord = json!({
            "inputs": { "probe": "enter-world-order", "pDefAdd": 50, "durationMs": 60000 },
            "expected": {
                "restoredCount": 1,
                "pDefDelta": 50,
                "pDefIncreased": true,
                "abnormalPacketOpcode": 0x7f,
                "shortBuffPacketOpcode": 0xf4
            }
        });
        assert_eq!(effect_expiry_persistence(&eff_ord), Outcome::Pass);
        let mut eff_ord_neg = eff_ord;
        eff_ord_neg["expected"]["pDefDelta"] = json!(49);
        assert!(matches!(effect_expiry_persistence(&eff_ord_neg), Outcome::Fail(_)));

        let regen = json!({
            "inputs": { "audit": "NPC/summon regen", "revHp": 9.0, "revMp": 3.0, "clanHallHpLevel": 40, "clanHallMpLevel": 5 },
            "expected": {
                "npcHpRegenPerSec": 3.0,
                "npcMpRegenPerSec": 1.0,
                "questNpcHpRegenPerSec": 3.0,
                "questNpcMpRegenPerSec": 1.0,
                "clanHallInsideActive": [1.4, 1.05],
                "clanHallOutsideActive": [1.0, 1.0],
                "clanHallInsideExpired": [1.0, 1.0]
            }
        });
        assert_eq!(regen_posture_residence(&regen), Outcome::Pass);
        let mut regen_neg = regen;
        regen_neg["expected"]["questNpcHpRegenPerSec"] = json!(9.0);
        assert!(matches!(regen_posture_residence(&regen_neg), Outcome::Fail(_)));

        let sum = json!({
            "inputs": { "actions": ["follow", "stop", "unsummon", "move-to-pawn", "summon-skill"], "unknownAction": 9999 },
            "expected": {
                "follow": [15, 21],
                "stop": [17, 23],
                "unsummon": [52],
                "moveToPawn": [53, 54],
                "servitorSkillActions": [45, 46, 1005, 1016, 1017],
                "unknownActionPackets": 0
            }
        });
        assert_eq!(summon_servitor_lifecycle(&sum), Outcome::Pass);
        let mut sum_neg = sum;
        sum_neg["expected"]["unsummon"] = json!([53, 54]);
        assert!(matches!(summon_servitor_lifecycle(&sum_neg), Outcome::Fail(_)));
        let dtm_pos = json!({
            "inputs": { "audit": "loaded_npc_passive_modifiers" },
            "expected": {
                "passiveModifiedTemplates": 1327,
                "modifierKeyTemplateCounts": {
                    "bowWpnVuln": 384,
                    "holyVuln": 588,
                    "fireVuln": 155,
                    "darkVuln": 346,
                    "daggerWpnVuln": 155,
                    "bluntWpnVuln": 322,
                    "windVuln": 129,
                    "earthVuln": 12,
                    "waterVuln": 34
                },
                "contributingSkills": [
                    "4009:2", "4009:3", "4010:3", "4011:3", "4021:1",
                    "4062:1", "4071:2", "4071:3", "4071:4", "4071:5",
                    "4122:1", "4273:2", "4273:3", "4274:1", "4275:1",
                    "4275:3", "4276:1", "4279:1", "4279:2", "4280:2",
                    "4281:2", "4282:2", "4333:3", "4336:3", "4337:4"
                ],
                "examples": [
                    { "selfId": 956, "name": "Past Knight", "modifiers": { "holyVuln": 1.2, "bluntWpnVuln": 1.1 } }
                ]
            }
        });
        assert_eq!(damage_target_modifiers(&dtm_pos), Outcome::Pass);
        let mut dtm_neg = dtm_pos;
        dtm_neg["expected"]["passiveModifiedTemplates"] = json!(959);
        assert!(matches!(damage_target_modifiers(&dtm_neg), Outcome::Fail(_)));
        let dtm_traits_neg = json!({
            "inputs": { "audit": "loaded_npc_traits" },
            "expected": {
                "loadedTemplates": 3848,
                "baseTemplates": 3790,
                "syntheticGatekeeperTemplates": 32,
                "sevenSignsStaticTemplates": 26,
                "racePresent": 2401,
                "raceMapped": 799,
                "undeadFlag": 348,
                "undeadJs": 368,
                "raceOnlyUndead": 20,
                "raceMappedByRace": {
                    "plant": 38, "insect": 164, "beast": 194, "construct": 197,
                    "dragon": 30, "animal": 152, "giant": 24
                },
                "raceUnmappedByRace": {
                    "humanoid": 633, "undead": 368, "fairy": 41, "demonic": 209,
                    "castle_guard": 141, "etc": 19, "human": 20, "spirit": 58,
                    "divine": 100, "mercenary": 10, "dwarf": 4
                },
                "examples": []
            }
        });
        assert!(matches!(damage_target_modifiers(&dtm_traits_neg), Outcome::Fail(_)));

        let cubic_pos = json!({
            "inputs": { "audit": "CubicControl.CubicSkills" },
            "expected": { "table": { "4": [{ "id": 4052, "name": "Poison", "buff": 30000, "powers": [70, 70] }] }, "cubicSkillIds": [4052] }
        });
        assert_eq!(summon_pet_cubic(&cubic_pos), Outcome::Pass);
        let cubic_bad_buff = json!({
            "inputs": { "audit": "CubicControl.CubicSkills" },
            "expected": { "table": { "4": [{ "id": 4052, "name": "Poison", "powers": [70, 70] }] }, "cubicSkillIds": [4052] }
        });
        assert!(matches!(summon_pet_cubic(&cubic_bad_buff), Outcome::Fail(_)));
        let cubic_bad_id = json!({
            "inputs": { "audit": "CubicControl.CubicSkills" },
            "expected": { "table": { "3": [{ "id": 4052, "name": "Poison", "powers": [201, 241] }] }, "cubicSkillIds": [4052] }
        });
        assert!(matches!(summon_pet_cubic(&cubic_bad_id), Outcome::Fail(_)));
    }

    #[test]
    fn hit_physical_c4_curve_positional_height_and_no_night_penalty() {
        let base_80_100 = 0.5085375171909481;
        let front = json!({
            "inputs": { "accuracy": 80.0, "evasion": 100.0, "context": { "behind": false, "front": true, "night": false }, "zDiff": 0.0 },
            "expected": { "chance": base_80_100 }
        });
        let side = json!({
            "inputs": { "accuracy": 80.0, "evasion": 100.0, "context": { "behind": false, "front": false, "night": false }, "zDiff": 0.0 },
            "expected": { "chance": base_80_100 * 1.2 }
        });
        let behind = json!({
            "inputs": { "accuracy": 80.0, "evasion": 100.0, "context": { "behind": true, "front": false, "night": false }, "zDiff": 0.0 },
            "expected": { "chance": base_80_100 * 1.3 }
        });
        let night = json!({
            "inputs": { "accuracy": 80.0, "evasion": 100.0, "context": { "behind": false, "front": true, "night": true }, "zDiff": 0.0 },
            "expected": { "chance": base_80_100 }
        });
        let uphill = json!({
            "inputs": { "accuracy": 20.0, "evasion": 20.0, "context": { "behind": false, "front": true, "night": false }, "zDiff": -300.0 },
            "expected": { "chance": 0.45423076923076915 }
        });
        let low_clamp = json!({
            "inputs": { "accuracy": 0.0, "evasion": 500.0, "context": { "behind": false, "front": true, "night": false }, "zDiff": 0.0 },
            "expected": { "chance": 0.30 }
        });
        let neg_old_linear = json!({
            "inputs": { "accuracy": 80.0, "evasion": 100.0, "context": { "behind": false, "front": true, "night": false }, "zDiff": 0.0 },
            "expected": { "chance": 0.40 }
        });
        assert_eq!(hit_physical(&front), Outcome::Pass);
        assert_eq!(hit_physical(&side), Outcome::Pass);
        assert_eq!(hit_physical(&behind), Outcome::Pass);
        assert_eq!(hit_physical(&night), Outcome::Pass);
        assert_eq!(hit_physical(&uphill), Outcome::Pass);
        assert_eq!(hit_physical(&low_clamp), Outcome::Pass);
        assert!(matches!(hit_physical(&neg_old_linear), Outcome::Fail(_)));
    }

    #[test]
    fn stats_effect_stat_keys_positive_and_negative_controls() {
        let mult_ok = json!({
            "id": "multiplicative-target-pvp-stat-stacking",
            "inputs": { "entries": [
                { "key": "pAtkUndeadMul", "value": 1.3 },
                { "key": "pAtkUndeadMul", "value": 1.2 },
                { "key": "pvpPhysDmg", "value": 1.05 },
                { "key": "pvpPhysDmg", "value": 1.02 }
            ] },
            "expected": { "modifiers": { "pAtkUndeadMul": 1.56, "pvpPhysDmg": 1.0710000000000002 } }
        });
        assert_eq!(stats_effect_stat_keys(&mult_ok), Outcome::Pass);
        let mult_neg = json!({
            "id": "multiplicative-target-pvp-stat-stacking",
            "inputs": mult_ok["inputs"],
            "expected": { "modifiers": { "pAtkUndeadMul": 1.5, "pvpPhysDmg": 1.0710000000000002 } }
        });
        assert!(matches!(stats_effect_stat_keys(&mult_neg), Outcome::Fail(_)));

        let crit_ok = json!({
            "id": "stat-aggregate-wild-magic-and-prophecy-of-water",
            "inputs": { "modifiers": [
                { "key": "mCritRateMul", "value": 4 },
                { "key": "mCritRateMul", "value": 2 }
            ] },
            "expected": { "pCritDamageMul": 1, "pCritDamageAdd": 0, "mCritRateMul": 8, "mCritRateAdd": 0 }
        });
        assert_eq!(stats_effect_stat_keys(&crit_ok), Outcome::Pass);
        let crit_neg = json!({
            "id": "stat-aggregate-wild-magic-and-prophecy-of-water",
            "inputs": crit_ok["inputs"],
            "expected": { "pCritDamageMul": 1, "pCritDamageAdd": 0, "mCritRateMul": 6, "mCritRateAdd": 0 }
        });
        assert!(matches!(stats_effect_stat_keys(&crit_neg), Outcome::Fail(_)));
        let crit_missing = json!({
            "id": "stat-aggregate-missing-field",
            "inputs": crit_ok["inputs"],
            "expected": { "mCritRateMul": 8 }
        });
        assert!(matches!(stats_effect_stat_keys(&crit_missing), Outcome::Unsupported(_)));
        let empty_mods = json!({
            "id": "empty-expected-modifiers",
            "inputs": mult_ok["inputs"],
            "expected": { "modifiers": {} }
        });
        assert!(matches!(stats_effect_stat_keys(&empty_mods), Outcome::Unsupported(_)));

        // Non-circularity controls for data-audit-modifier-key-domain:
        // empty or injected `expected.unhandledModifierKeysBySource` must fail.
        let dm_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../verification/c4/oracle-vectors/damage-modifiers.json");
        let dm_doc: Value = serde_json::from_str(&std::fs::read_to_string(&dm_path).unwrap()).unwrap();
        let audit_ok = dm_doc["vectors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == "data-audit-modifier-key-domain")
            .unwrap()
            .clone();
        assert_eq!(stats_effect_stat_keys(&audit_ok), Outcome::Pass);
        let mut audit_empty = audit_ok.clone();
        audit_empty["expected"]["unhandledModifierKeysBySource"] = json!({
            "weaponSa": [],
            "equipmentSkills": [],
            "armorSets": [],
            "skillRules": []
        });
        assert!(matches!(stats_effect_stat_keys(&audit_empty), Outcome::Fail(_)));
        let mut audit_injected = audit_ok;
        audit_injected["expected"]["unhandledModifierKeysBySource"]["weaponSa"]
            .as_array_mut()
            .unwrap()
            .push(json!("pAtkAdd"));
        assert!(matches!(stats_effect_stat_keys(&audit_injected), Outcome::Fail(_)));
    }
}
