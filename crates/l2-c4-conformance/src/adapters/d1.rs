#![forbid(unsafe_code)]
//! D1 conformance adapters: progression, rewards, rates, quests, karma,
//! death and resurrection.

use std::fs;
use std::path::{Path, PathBuf};

use l2_c4_rules_core::pvp::{
    flags_attacker, kill_outcome, pvp_flag_expiry, pvp_flag_phase, tally_after_kill, KillOutcome,
    PVP_FLAG_BLINK_MS, PVP_FLAG_MS,
};
use l2_c4_rules_core::{calc_resurrect_restore_pct, servitor_exp_penalty_pct};
use l2_clan_core::clan_rules_ext::{
    evaluate_clan_sp_reward, ALLIANCE_SP_REWARD, ALLIANCE_SP_ROUNDING, AMBITION_SP_REWARD,
    AMBITION_SP_ROUNDING, CLAN_QUEST_EXP_REWARD,
};
use l2_cold_world_core::death::{
    c4_death_exp_loss_half_bps, c4_death_experience_loss, c4_death_penalty, death_level_interval,
    death_no_penalty_reason, derive_death_penalty_context, DeathContextInputs, DeathPenaltyContext,
    DeathSourceKind,
};
use l2_cold_world_core::karma::{
    c4_karma_wash_for_experience, death_karma_wash, karma_lost_for_experience,
};
use l2_cold_world_core::pk_drop::{
    c4_pk_drop_configured_chance, pk_death_drop_allowed, pk_drop_enabled,
    pk_drop_karma_item_chance, roll_pk_drop_plan_for_karma, PkDeathDropContext, PkDropCandidate,
    PkDropItemInfo,
};
use l2_cold_world_core::resurrect::{
    c4_resurrect_recovery_percent, clamp_pet_recovery_percent, death_restoration,
    mass_resurrect_targets, pet_resurrect_recovery_percent, pet_revive_restored_exp,
    resurrect_base_power, resurrect_skill_uses_wit, DeathEntitlement, MassResurrectCandidate,
    MassResurrectCaster,
};
use l2_cold_world_core::rewards::{
    c4_partial_damage_pool, c4_quest_reward_experience, c4_resolve_overhit, c4_scale_kill_reward,
    c4_scale_kill_reward_trunc, calc_acquired_exp, kill_base_rewards, mob_experience_rewards,
    progression_preset_multiplier, quest_adena_rate, quest_rates, quest_reward_experience,
    scale_kill_reward, OverhitInput, OVERHIT_MAX_BONUS_RATIO,
};
use l2_cold_world_core::rng::SliceRng;
use l2_party_core::{
    bonus_index, comp_shares_experience, low_level_count, normalized_level, party_bonus,
    party_bonus_for_levels, party_bonus_with_rate, shares_for_levels,
    shares_for_levels_with_rate_and_rolls, valid_member_indexes, PARTY_QUEST_MAX_HEIGHT_DIFFERENCE,
    PARTY_QUEST_RADIUS,
};
use l2_progression_verified::{
    apply_exp_award, clamp_level, clamp_total_experience, effective_level_cap,
    level_for_experience, maximum_allowed_experience,
};
use l2_quest_core::beginner_reward::{
    flag_for_new_character, is_eligible, plan as beginner_plan, BeginnerRewardSpec, NewbiePolicy,
};
use l2_skills_core::skill_rules_data::RULES as SKILL_RULES;
use serde_json::{json, Map, Value};

use crate::{
    arr, as_f64, as_i64, cmp_b, cmp_f, cmp_i, cmp_s, f as jf, finish, i as ji, obj, s as js,
    AdapterFn, Outcome,
};

/// Resolve an adapter for a D1 rule id.
pub fn adapter(rule: &str) -> Option<AdapterFn> {
    match rule {
        "exp.acquired_exp" => Some(exp_acquired_exp),
        "exp.strong_type_reward" => Some(exp_strong_type_reward),
        "exp.level_gap_factor" => Some(exp_level_gap_factor),
        "exp.overhit_bonus" => Some(exp_overhit_bonus),
        "exp.kill_pipeline_rounding" => Some(exp_kill_pipeline_rounding),
        "exp.party_bonus_table" => Some(exp_party_bonus_table),
        "exp.party_valid_cutoff" => Some(exp_party_valid_cutoff),
        "exp.party_shares" => Some(exp_party_shares),
        "exp.experience_table" => Some(exp_experience_table),
        "exp.kill_reward_eligibility" => Some(exp_kill_reward_eligibility),
        "exp.exp_mul_application" => Some(exp_exp_mul_application),
        "death.exp_loss_brackets" => Some(death_exp_loss_brackets),
        "death.quarter_penalty" => Some(death_quarter_penalty),
        "death.level_interval_rounding" => Some(death_level_interval_rounding),
        "death.lucky_protection" => Some(death_no_penalty),
        "death.no_penalty_contexts" => Some(death_no_penalty),
        "death.penalty_context_derivation" => Some(death_penalty_context_derivation),
        "death.karma_item_drop" => Some(death_karma_item_drop),
        "death.npc_kill_item_drop" => Some(death_npc_kill_item_drop),
        "quest.reward_scaling" => Some(quest_reward_scaling),
        "quest.adena_scaling" => Some(quest_adena_scaling),
        "quest.state_machine" => Some(quest_state_machine),
        "quest.item_rewards" => Some(quest_item_rewards),
        "quest.kill_credit" => Some(quest_kill_credit),
        "quest.beginner_reward_policy" => Some(quest_beginner_reward_policy),
        "quest.clan_sp_reward" => Some(quest_clan_sp_reward),
        "resurrect.restore_percent" => Some(resurrect_restore_percent),
        "resurrect.skill_recovery" => Some(resurrect_skill_recovery),
        "resurrect.mass" => Some(resurrect_mass),
        "resurrect.pet" => Some(resurrect_pet),
        "resurrect.death_restoration" => Some(resurrect_death_restoration),
        "resurrect.entitlement_lifecycle" => Some(resurrect_entitlement_lifecycle),
        "progression.max_level" => Some(progression_max_level),
        "progression.exp_cap_award" => Some(progression_exp_cap_award),
        "progression.level_resolution" => Some(progression_level_resolution),
        "progression.overcap_policy" => Some(progression_overcap_policy),
        "progression.level_up_skills" => Some(progression_level_up_skills),
        "rates.progression_profile" => Some(rates_progression_profile),
        "rates.preset_normalization" => Some(rates_preset_normalization),
        "karma.exp_wash" => Some(karma_exp_wash),
        "pvp.kill_tally" => Some(pvp_kill_tally),
        "servitor.exp_penalty" => Some(servitor_exp_penalty),
        "sp.give_sp_skill" => Some(sp_give_sp_skill),
        "party.group_scope" => Some(party_group_scope),
        "pet.owner_share" => Some(pet_owner_share),
        "pet.damage_share" => Some(pet_damage_share),
        "pet.level_penalty" => Some(pet_level_penalty),
        "pet.xp_rates_and_caps" => Some(pet_xp_rates_and_caps),
        "pet.death_loss" => Some(pet_death_loss),
        "pet.reward_pipeline" => Some(pet_reward_pipeline),
        "event.seven_signs_festival_kill" => Some(event_seven_signs_festival_kill),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Generic helpers
// ---------------------------------------------------------------------------

fn parse_f64_loose(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(raw)) => {
            let t = raw.trim();
            match t.to_ascii_lowercase().as_str() {
                "nan" => Some(f64::NAN),
                "infinity" | "+infinity" | "inf" | "+inf" => Some(f64::INFINITY),
                "-infinity" | "-inf" => Some(f64::NEG_INFINITY),
                _ => t.parse::<f64>().ok(),
            }
        }
        _ => None,
    }
}

/// JS Number(value) for rule inputs: numbers and numeric strings; empty or
/// non-numeric strings yield NaN (which callers treat as a fallback trigger).
fn parse_js_number_like(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(raw) => {
            let t = raw.trim();
            if t.is_empty() {
                return Some(f64::NAN);
            }
            match t.to_ascii_lowercase().as_str() {
                "nan" => Some(f64::NAN),
                "infinity" | "+infinity" | "inf" | "+inf" => Some(f64::INFINITY),
                "-infinity" | "-inf" => Some(f64::NEG_INFINITY),
                _ => Some(t.parse::<f64>().unwrap_or(f64::NAN)),
            }
        }
        _ => Some(f64::NAN),
    }
}

/// JS numberOr(value, fallback) for ProgressionRates: null/undefined,
/// non-finite and negative values collapse to fallback.
fn number_or(v: Option<&Value>, fallback: f64) -> f64 {
    match v {
        None | Some(Value::Null) => fallback,
        Some(val) => match parse_js_number_like(val) {
            Some(n) if n.is_finite() && n >= 0.0 => n,
            _ => fallback,
        },
    }
}

/// Value used by core quest_rates/quest_adena_rate for the base
/// questRewardRate: null/undefined become NaN so the core numberOr falls back
/// to 1; negative values also fall back to 1 inside the core helper.
fn present_or_nan(v: Option<&Value>) -> f64 {
    match v {
        None | Some(Value::Null) => f64::NAN,
        Some(val) => parse_js_number_like(val).unwrap_or(f64::NAN),
    }
}

/// Nullish coalescing for an optional override (questAdenaRate ?? ...):
/// absent or null is None; any present value (including "" or "abc") is
/// Some(value) where non-numeric values are NaN so the core helper falls back
/// to 1 instead of the base rate.
fn present_option(v: Option<&Value>) -> Option<f64> {
    match v {
        None | Some(Value::Null) => None,
        Some(val) => parse_js_number_like(val),
    }
}

fn js_nonneg_u64(v: Option<&Value>) -> Option<u64> {
    match v {
        None | Some(Value::Null) => Some(0),
        Some(Value::Number(n)) => {
            let x = n.as_f64()?;
            if !x.is_finite() || x <= 0.0 {
                Some(0)
            } else if x > u64::MAX as f64 {
                None
            } else {
                Some(x.trunc() as u64)
            }
        }
        Some(Value::String(raw)) => {
            let t = raw.trim();
            if t.is_empty() {
                return Some(0);
            }
            let x = t.parse::<f64>().ok()?;
            if !x.is_finite() || x <= 0.0 {
                Some(0)
            } else if x > u64::MAX as f64 {
                None
            } else {
                Some(x.trunc() as u64)
            }
        }
        _ => None,
    }
}

fn js_signed_i64(v: Option<&Value>) -> Option<i64> {
    match v {
        None | Some(Value::Null) => Some(0),
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                Some(i)
            } else {
                let x = n.as_f64()?;
                if !x.is_finite() {
                    Some(0)
                } else {
                    Some(x.trunc() as i64)
                }
            }
        }
        Some(Value::String(raw)) => {
            let t = raw.trim();
            if t.is_empty() {
                return Some(0);
            }
            match t.parse::<f64>() {
                Ok(x) if x.is_finite() => Some(x.trunc() as i64),
                _ => Some(0),
            }
        }
        _ => None,
    }
}

fn js_trunc_u32(v: Option<&Value>) -> u32 {
    let x = match v {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(raw)) => raw.trim().parse::<f64>().ok(),
        _ => None,
    };
    match x {
        Some(x) if x.is_finite() && x > 0.0 && x <= u32::MAX as f64 => x.trunc() as u32,
        _ => 0,
    }
}

fn cmp_val(label: &str, expected: &Value, actual: &Value, diffs: &mut Vec<String>) {
    if expected != actual {
        diffs.push(format!("{label}: expected {expected}, actual {actual}"));
    }
}

fn check_opt_str(
    label: &str,
    expected: &Value,
    key: &str,
    actual: Option<&str>,
    diffs: &mut Vec<String>,
) {
    match expected.get(key) {
        None => diffs.push(format!("{label}: missing in expected")),
        Some(Value::Null) => {
            if let Some(a) = actual {
                diffs.push(format!("{label}: expected null, actual {a:?}"));
            }
        }
        Some(Value::String(s)) => match actual {
            Some(a) => cmp_s(label, s, a, diffs),
            None => diffs.push(format!("{label}: expected {s:?}, actual null")),
        },
        Some(other) => diffs.push(format!("{label}: unsupported expected {other}")),
    }
}

fn jbool(v: &Value, key: &str) -> Option<bool> {
    v.get(key).and_then(Value::as_bool)
}

fn inputs_expected<'a>(vector: &'a Value) -> Option<(&'a Value, &'a Value)> {
    let inputs = vector.get("inputs")?;
    let expected = vector.get("expected")?;
    if !inputs.is_object() || !expected.is_object() {
        return None;
    }
    Some((inputs, expected))
}

// ---------------------------------------------------------------------------
// Data / table helpers (read-only)
// ---------------------------------------------------------------------------

fn repo_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    roots.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    roots
}

fn read_repo_json(rel: &str) -> Option<Value> {
    for root in repo_roots() {
        if let Ok(text) = fs::read_to_string(root.join(rel)) {
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                return Some(value);
            }
        }
    }
    None
}

fn c4_experience_table() -> Option<Vec<u64>> {
    let doc = read_repo_json("data/Templates/Experience/experience.json")?;
    let rows = doc.as_array()?;
    let levels: Vec<u64> = rows.iter().filter_map(Value::as_u64).collect();
    if levels.len() != rows.len() {
        return None;
    }
    Some(levels)
}

fn table_for_id(id: &str) -> Option<Vec<u64>> {
    match id {
        "c4" => c4_experience_table(),
        "flat1000" => Some((0..=80u64).map(|x| x * 1000).collect()),
        "sparse" => Some(vec![100, 200, 300]),
        "tieTable" => Some(vec![0, 4, 9, 34, 34]),
        _ => None,
    }
}

/// Normalized preset name plus native multiplier (G-07: any positive finite
/// xN is accepted by progression_preset_multiplier).
fn normalize_preset_native(raw: &str) -> (String, f64) {
    let trimmed = raw.trim().to_ascii_lowercase();
    let mult = progression_preset_multiplier(raw);
    let normalized = if let Some(rest) = trimmed.strip_prefix('x') {
        match rest.parse::<f64>() {
            Ok(v) if v.is_finite() && v > 0.0 => trimmed,
            _ => "x1".to_string(),
        }
    } else {
        "x1".to_string()
    };
    (normalized, mult)
}

// ---------------------------------------------------------------------------
// exp.*
// ---------------------------------------------------------------------------

fn exp_acquired_exp(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(level), Some(coeff)) = (ji(inputs, "level"), jf(inputs, "rewardExpCoefficient"))
    else {
        return Outcome::Unsupported("acquired_exp needs level/rewardExpCoefficient".to_string());
    };
    let actual = calc_acquired_exp(level as i32, coeff);
    let mut diffs = Vec::new();
    match jf(expected, "acquiredExp") {
        Some(exp) => cmp_f("acquiredExp", exp, actual, &mut diffs),
        None => return Outcome::Unsupported("expected acquiredExp missing".to_string()),
    }
    finish(diffs)
}

fn collect_binding_rows_exact(
    rows: &[Value],
    skip_npc_ids: &std::collections::BTreeSet<u32>,
    seen: &mut std::collections::BTreeSet<(u32, i32, i32)>,
    out: &mut Vec<(u32, i32, i32)>,
) {
    for row in rows {
        let Some(npc_id) = row.get("npcId").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()) else {
            continue;
        };
        if skip_npc_ids.contains(&npc_id) {
            continue;
        }
        let Some(skill_id_raw) = row.get("skillId").and_then(Value::as_i64) else {
            continue;
        };
        if skill_id_raw <= 0 || skill_id_raw > i64::from(i32::MAX) {
            continue;
        }
        let skill_id = skill_id_raw as i32;
        let level = row
            .get("level")
            .and_then(Value::as_i64)
            .map(|value| value.clamp(1, i64::from(i32::MAX)) as i32)
            .unwrap_or(1);
        if seen.insert((npc_id, skill_id, level)) {
            out.push((npc_id, skill_id, level));
        }
    }
}

fn npc_strong_type_muls() -> Result<&'static std::collections::BTreeMap<u32, f64>, String> {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::OnceLock;
    static CACHE: OnceLock<Result<BTreeMap<u32, f64>, String>> = OnceLock::new();
    let res = CACHE.get_or_init(|| {
        let root = crate::repo_root()?;
        let data_dir = root.join("data");
        let skills_dir = data_dir.join("Npcs").join("Skills");
        let grand_bosses_path = data_dir.join("RaidBoss").join("c4_grand_bosses.json");
        let grand_bosses = if grand_bosses_path.exists() {
            let text = std::fs::read_to_string(&grand_bosses_path)
                .map_err(|e| format!("read {}: {e}", grand_bosses_path.display()))?;
            Some(serde_json::from_str::<Value>(&text)
                .map_err(|e| format!("parse {}: {e}", grand_bosses_path.display()))?)
        } else {
            None
        };
        let epic_ids: BTreeSet<u32> = grand_bosses
            .as_ref()
            .and_then(|v| v.get("npcs"))
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|r| r.get("selfId").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()))
                    .collect()
            })
            .unwrap_or_default();
        let mut seen: BTreeSet<(u32, i32, i32)> = BTreeSet::new();
        let mut bindings: Vec<(u32, i32, i32)> = Vec::new();
        if skills_dir.exists() {
            let mut files = Vec::new();
            for entry_res in std::fs::read_dir(&skills_dir)
                .map_err(|e| format!("read_dir {}: {e}", skills_dir.display()))?
            {
                let entry = entry_res
                    .map_err(|e| format!("read_dir entry {}: {e}", skills_dir.display()))?;
                let path = entry.path();
                if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("json") {
                    files.push(path);
                }
            }
            files.sort();
            for path in files {
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("read {}: {e}", path.display()))?;
                let val: Value = serde_json::from_str(&text)
                    .map_err(|e| format!("parse {}: {e}", path.display()))?;
                if let Some(arr) = val.as_array() {
                    collect_binding_rows_exact(arr, &epic_ids, &mut seen, &mut bindings);
                } else if let Some(rows) = val.get("rows").and_then(Value::as_array) {
                    collect_binding_rows_exact(rows, &epic_ids, &mut seen, &mut bindings);
                }
            }
        }
        let quest_npcs_path = data_dir.join("Pets").join("c4-quest-npcs.json");
        if quest_npcs_path.exists() {
            let text = std::fs::read_to_string(&quest_npcs_path)
                .map_err(|e| format!("read {}: {e}", quest_npcs_path.display()))?;
            let val: Value = serde_json::from_str(&text)
                .map_err(|e| format!("parse {}: {e}", quest_npcs_path.display()))?;
            if let Some(rows) = val.get("skills").and_then(Value::as_array) {
                collect_binding_rows_exact(rows, &epic_ids, &mut seen, &mut bindings);
            }
        }
        if let Some(rows) = grand_bosses
            .as_ref()
            .and_then(|v| v.get("skillRows"))
            .and_then(Value::as_array)
        {
            let no_skip = BTreeSet::new();
            collect_binding_rows_exact(rows, &no_skip, &mut seen, &mut bindings);
        }
        let mut muls: BTreeMap<u32, f64> = BTreeMap::new();
        let mut skill_cache: BTreeMap<(i32, i32), Option<f64>> = BTreeMap::new();
        for (npc_id, skill_id, level) in bindings {
            let resolved = *skill_cache.entry((skill_id, level)).or_insert_with(|| {
                let sem = l2_skills_core::skill_rules::resolve_rule(
                    skill_id, level, "", 0.0, 0.0, false, 0.0,
                );
                if sem.skill_type != "passive" {
                    return None;
                }
                let mut mul = 1.0;
                let mut found = false;
                for (k, v) in &sem.stats {
                    if k != "maxHpMul" {
                        continue;
                    }
                    if let l2_skills_core::skill_rules::StatValue::Num(num) = v {
                        if num.is_finite() && *num > 0.0 {
                            mul *= *num;
                            found = true;
                        }
                    }
                }
                found.then_some(mul)
            });
            if let Some(mul) = resolved {
                if mul.is_finite() && mul > 0.0 {
                    *muls.entry(npc_id).or_insert(1.0) *= mul;
                }
            }
        }
        muls.retain(|_, v| v.is_finite() && *v > 0.0 && *v != 1.0);
        Ok(muls)
    });
    res.as_ref().map_err(Clone::clone)
}

fn exp_strong_type_reward(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    if inputs.get("l2soloRewardExpCoefficient").is_some()
        || expected.get("allEffectiveExpAgreeAfterRounding").is_some()
    {
        let (Some(self_id_i64), Some(source_path)) = (ji(inputs, "selfId"), js(inputs, "sourcePath")) else {
            return Outcome::Fail(
                "exp.strong_type_reward: cross-audit vector missing selfId/sourcePath".to_string(),
            );
        };
        let Ok(self_id) = u32::try_from(self_id_i64) else {
            return Outcome::Fail(format!(
                "exp.strong_type_reward: selfId {self_id_i64} out of u32 range"
            ));
        };
        let doc = match crate::read_repo_json(source_path) {
            Ok(v) => v,
            Err(err) => return Outcome::Fail(format!("exp.strong_type_reward: {err}")),
        };
        let Some(rows) = doc.as_array().or_else(|| doc.get("npcs").and_then(Value::as_array)) else {
            return Outcome::Fail(format!(
                "exp.strong_type_reward: {source_path} is not an NPC array"
            ));
        };
        let Some(npc) = rows
            .iter()
            .find(|r| r.get("selfId").and_then(Value::as_u64) == Some(u64::from(self_id)))
        else {
            return Outcome::Fail(format!(
                "exp.strong_type_reward: NPC {self_id} not found in {source_path}"
            ));
        };
        let Some(level_i64) = npc.pointer("/template/level").and_then(as_i64) else {
            return Outcome::Fail(format!(
                "exp.strong_type_reward: NPC {self_id} missing /template/level"
            ));
        };
        let Ok(level) = i32::try_from(level_i64) else {
            return Outcome::Fail(format!(
                "exp.strong_type_reward: NPC {self_id} level {level_i64} out of i32 range"
            ));
        };
        let Some(coeff) = npc.pointer("/rewards/exp").and_then(as_f64) else {
            return Outcome::Fail(format!(
                "exp.strong_type_reward: NPC {self_id} missing /rewards/exp"
            ));
        };
        let Some(reward_sp) = npc.pointer("/rewards/sp").and_then(as_f64) else {
            return Outcome::Fail(format!(
                "exp.strong_type_reward: NPC {self_id} missing /rewards/sp"
            ));
        };
        let muls = match npc_strong_type_muls() {
            Ok(m) => m,
            Err(err) => return Outcome::Fail(format!("exp.strong_type_reward: {err}")),
        };
        let strong_mul = muls.get(&self_id).copied().unwrap_or(1.0);
        let base_exp = calc_acquired_exp(level, coeff);
        let base_exp_rounded = base_exp.round();
        let eff_exp = base_exp * strong_mul;
        let eff_exp_rounded = eff_exp.round();
        let eff_sp = (reward_sp * strong_mul).round();
        let mut diffs = Vec::new();
        let req_i = |obj: &Value, key: &str, actual: i64, diffs: &mut Vec<String>| match ji(obj, key) {
            Some(v) => cmp_i(key, v, actual, diffs),
            None => diffs.push(format!("{key}: missing")),
        };
        let req_f = |obj: &Value, key: &str, actual: f64, diffs: &mut Vec<String>| match jf(obj, key) {
            Some(v) => cmp_f(key, v, actual, diffs),
            None => diffs.push(format!("{key}: missing")),
        };
        req_i(inputs, "level", level_i64, &mut diffs);
        req_f(inputs, "l2soloRewardExpCoefficient", coeff, &mut diffs);
        req_f(inputs, "l2soloRewardSp", reward_sp, &mut diffs);
        req_f(inputs, "l2soloStrongTypeMultiplier", strong_mul, &mut diffs);
        req_f(expected, "baseExpWithoutStrongType", base_exp, &mut diffs);
        req_f(expected, "baseExpRounded", base_exp_rounded, &mut diffs);
        req_f(expected, "l2soloEffectiveExp", eff_exp, &mut diffs);
        req_f(expected, "l2soloEffectiveExpRounded", eff_exp_rounded, &mut diffs);
        req_f(expected, "l2soloEffectiveSp", eff_sp, &mut diffs);
        req_f(expected, "lisvusStoredFullExp", base_exp_rounded, &mut diffs);
        req_f(expected, "mobiusStoredAcquireExp", eff_exp_rounded, &mut diffs);
        let (Some(lisvus_eff_exp), Some(mobius_eff_exp), Some(lisvus_eff_sp), Some(mobius_eff_sp)) = (
            jf(expected, "lisvusEffectiveExp"),
            jf(expected, "mobiusEffectiveExp"),
            jf(expected, "lisvusEffectiveSp"),
            jf(expected, "mobiusEffectiveSp"),
        ) else {
            diffs.push("expected lisvusEffective*/mobiusEffective* field missing".to_string());
            return finish(diffs);
        };
        match jbool(expected, "allEffectiveExpAgreeAfterRounding") {
            Some(v) => {
                let agree = (eff_exp_rounded - lisvus_eff_exp).abs() < 1e-9
                    && (eff_exp_rounded - mobius_eff_exp).abs() < 1e-9;
                cmp_b("allEffectiveExpAgreeAfterRounding", v, agree, &mut diffs);
            }
            None => diffs.push("allEffectiveExpAgreeAfterRounding: missing".to_string()),
        }
        match jbool(expected, "allEffectiveSpAgree") {
            Some(v) => {
                let agree = (eff_sp - lisvus_eff_sp).abs() < 1e-9
                    && (eff_sp - mobius_eff_sp).abs() < 1e-9;
                cmp_b("allEffectiveSpAgree", v, agree, &mut diffs);
            }
            None => diffs.push("allEffectiveSpAgree: missing".to_string()),
        }
        return finish(diffs);
    }
    let (Some(level), Some(coeff), Some(reward_sp), Some(mult)) = (
        ji(inputs, "level"),
        jf(inputs, "rewardExpCoefficient"),
        jf(inputs, "rewardSp"),
        jf(inputs, "strongTypeMultiplier"),
    ) else {
        return Outcome::Unsupported(
            "strong_type_reward needs level/rewardExpCoefficient/rewardSp/strongTypeMultiplier"
                .to_string(),
        );
    };
    let base_exp = calc_acquired_exp(level as i32, coeff);
    let base_sp = reward_sp;
    let effective_exp = base_exp * mult;
    let effective_sp = base_sp * mult;
    let mut diffs = Vec::new();
    if let Some(exp) = jf(expected, "baseExp") {
        cmp_f("baseExp", exp, base_exp, &mut diffs);
    } else {
        return Outcome::Unsupported("expected baseExp missing".to_string());
    }
    for (key, actual) in [
        ("baseSp", base_sp),
        ("effectiveExp", effective_exp),
        ("effectiveSp", effective_sp),
    ] {
        match jf(expected, key) {
            Some(exp) => cmp_f(key, exp, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    finish(diffs)
}

fn exp_level_gap_factor(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(base_exp), Some(base_sp), Some(killer), Some(target)) = (
        jf(inputs, "baseExp"),
        jf(inputs, "baseSp"),
        jf(inputs, "killerLevel"),
        jf(inputs, "targetLevel"),
    ) else {
        return Outcome::Unsupported(
            "level_gap needs baseExp/baseSp/killerLevel/targetLevel".to_string(),
        );
    };
    let gap = killer - target;
    let factor = if gap > 5.0 {
        (5.0_f64 / 6.0_f64).powf(gap - 5.0)
    } else {
        1.0
    };
    let (gap_exp, gap_sp) = mob_experience_rewards(base_exp, base_sp, killer, target);
    let mut diffs = Vec::new();
    for (key, actual) in [
        ("gap", gap),
        ("factor", factor),
        ("gapExp", gap_exp),
        ("gapSp", gap_sp),
    ] {
        match jf(expected, key) {
            Some(exp) => cmp_f(key, exp, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    finish(diffs)
}

fn exp_overhit_bonus(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(base_exp), Some(eligible), Some(damage), Some(max_hp)) = (
        jf(inputs, "baseExp"),
        jbool(inputs, "eligible"),
        jf(inputs, "overhitDamage"),
        jf(inputs, "targetMaxHp"),
    ) else {
        return Outcome::Unsupported(
            "overhit needs baseExp/eligible/overhitDamage/targetMaxHp".to_string(),
        );
    };
    let outcome = c4_resolve_overhit(
        OverhitInput {
            eligible,
            overhit_damage: damage,
            target_max_hp: max_hp,
        },
        base_exp,
    );
    let mut diffs = Vec::new();
    match jbool(expected, "eligible") {
        Some(exp) => cmp_b("eligible", exp, outcome.eligible, &mut diffs),
        None => return Outcome::Unsupported("expected eligible missing".to_string()),
    }
    for (key, actual) in [
        ("baseExp", outcome.base_exp),
        ("bonusRatio", outcome.bonus_ratio),
        ("bonusExp", outcome.bonus_exp),
        ("adjustedExp", outcome.adjusted_exp),
    ] {
        match jf(expected, key) {
            Some(exp) => cmp_f(key, exp, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    finish(diffs)
}

fn shares_json(shares: &[l2_party_core::PartyShare]) -> Value {
    Value::Array(
        shares
            .iter()
            .map(|s| {
                json!({
                    "index": s.index,
                    "exp": s.exp,
                    "sp": s.sp,
                })
            })
            .collect(),
    )
}

fn exp_kill_pipeline_rounding(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(participants_v) = arr(inputs, "participants") else {
        return Outcome::Unsupported("kill_pipeline needs participants".to_string());
    };
    let participants: Vec<f64> = participants_v.iter().filter_map(as_f64).collect();
    if participants.len() != participants_v.len() {
        return Outcome::Unsupported("non-numeric participant level".to_string());
    }
    let Some(exp_rates) = arr(inputs, "expMuls") else {
        return Outcome::Unsupported("kill_pipeline needs expMuls".to_string());
    };
    let exp_muls: Vec<f64> = exp_rates.iter().filter_map(as_f64).collect();
    if exp_muls.len() != exp_rates.len() {
        return Outcome::Unsupported("non-numeric expMul".to_string());
    }
    let (Some(base_exp), Some(base_sp), Some(killer), Some(npc)) = (
        jf(inputs, "baseExp"),
        jf(inputs, "baseSp"),
        jf(inputs, "killerLevel"),
        jf(inputs, "npcLevel"),
    ) else {
        return Outcome::Unsupported(
            "kill_pipeline needs baseExp/baseSp/killerLevel/npcLevel".to_string(),
        );
    };
    let (Some(exp_rate), Some(sp_rate)) = (jf(inputs, "expRate"), jf(inputs, "spRate")) else {
        return Outcome::Unsupported("kill_pipeline needs expRate/spRate".to_string());
    };
    let overhit_input = match inputs.get("overhit") {
        Some(Value::Null) | None => OverhitInput::none(),
        Some(oh) if oh.is_object() => OverhitInput {
            eligible: jbool(oh, "eligible").unwrap_or(false),
            overhit_damage: jf(oh, "overhitDamage").unwrap_or(0.0),
            target_max_hp: jf(oh, "targetMaxHp").unwrap_or(0.0),
        },
        _ => return Outcome::Unsupported("unsupported overhit shape".to_string()),
    };
    let reward_level = participants
        .iter()
        .copied()
        .fold(killer, |acc, lv| acc.max(lv));
    let (adjusted_exp, gap_sp, overhit_outcome) =
        kill_base_rewards(base_exp, base_sp, reward_level, npc, overhit_input);
    let shares = shares_for_levels(&participants, adjusted_exp, gap_sp);
    let grants: Vec<Value> = shares
        .iter()
        .map(|share| {
            let exp_mul = exp_muls.get(share.index).copied().unwrap_or(1.0);
            let (granted_exp, granted_sp) = scale_kill_reward(
                share.exp as f64,
                share.sp as f64,
                exp_rate,
                sp_rate,
                exp_mul,
            );
            json!({
                "index": share.index,
                "exp": granted_exp,
                "sp": granted_sp,
            })
        })
        .collect();

    if expected.get("rewardLevel").is_none() && expected.get("poolExp").is_some() {
        let party_exprate = jf(inputs, "partyExprate").unwrap_or(1.0);
        let rolls_exp = usize_vec(inputs, "rollsExp");
        let rolls_sp = usize_vec(inputs, "rollsSp");
        let (pool_exp, pool_sp) = match (jf(inputs, "partyDamage"), jf(inputs, "totalDamage")) {
            (Some(pd), Some(td)) => c4_partial_damage_pool(base_exp, base_sp, pd, td),
            _ => (base_exp, base_sp),
        };
        let bonus = party_bonus_for_levels(&participants, party_exprate);
        let raw_shares = shares_for_levels_with_rate_and_rolls(
            &participants,
            pool_exp,
            pool_sp,
            party_exprate,
            &rolls_exp,
            &rolls_sp,
        );
        let raw_overhit_ratio = overhit_input.overhit_damage / overhit_input.target_max_hp;
        let overhit_active = overhit_input.eligible
            && overhit_input.overhit_damage > 0.0
            && overhit_input.target_max_hp > 0.0
            && !raw_overhit_ratio.is_nan();
        let overhit_bonus_ratio = if overhit_active {
            OVERHIT_MAX_BONUS_RATIO.min(raw_overhit_ratio)
        } else {
            0.0
        };
        let overhit_mul = 1.0 + overhit_bonus_ratio;
        let exp_shares: Vec<i64> = raw_shares.iter().map(|s| s.exp).collect();
        let sp_shares: Vec<i64> = raw_shares.iter().map(|s| s.sp).collect();
        let mut diffs = Vec::new();
        if let Some(exp_v) = jf(expected, "poolExp") {
            cmp_f("poolExp", exp_v, pool_exp, &mut diffs);
        }
        if let Some(exp_v) = jf(expected, "poolSp") {
            cmp_f("poolSp", exp_v, pool_sp, &mut diffs);
        }
        if let Some(exp_v) = jf(expected, "bonus") {
            cmp_f("bonus", exp_v, bonus, &mut diffs);
        }
        if let Some(exp_v) = expected.get("expShares") {
            cmp_val("expShares", exp_v, &json!(exp_shares), &mut diffs);
        }
        if let Some(exp_v) = expected.get("spShares") {
            cmp_val("spShares", exp_v, &json!(sp_shares), &mut diffs);
        }
        if let Some(exp_v) = jf(expected, "overhitMultiplier") {
            cmp_f("overhitMultiplier", exp_v, overhit_mul, &mut diffs);
        }
        if let Some(exp_v) = jbool(expected, "systemMessage361") {
            cmp_b("systemMessage361", exp_v, overhit_active, &mut diffs);
        }
        if let Some(exp_grants) = expected.get("grants") {
            let v2_grants: Vec<Value> = raw_shares
                .iter()
                .map(|raw| {
                    let member_level = participants.get(raw.index).copied().unwrap_or(killer);
                    let (gap_exp, gap_sp) =
                        mob_experience_rewards(raw.exp as f64, raw.sp as f64, member_level, npc);
                    let gapped_exp = gap_exp.trunc().max(0.0);
                    let gapped_sp = gap_sp.trunc().max(0.0);
                    let overhit_exp = (gapped_exp * overhit_mul).trunc().max(0.0);
                    let exp_mul = exp_muls.get(raw.index).copied().unwrap_or(1.0);
                    let (granted_exp, granted_sp) = c4_scale_kill_reward_trunc(
                        overhit_exp,
                        gapped_sp,
                        exp_rate,
                        sp_rate,
                        exp_mul,
                    );
                    json!({
                        "index": raw.index,
                        "shareExp": raw.exp,
                        "shareSp": raw.sp,
                        "exp": granted_exp,
                        "sp": granted_sp,
                    })
                })
                .collect();
            if let Some(arr_exp) = exp_grants.as_array() {
                if arr_exp.len() != v2_grants.len() {
                    diffs.push(format!(
                        "grants: expected len {}, actual {}",
                        arr_exp.len(),
                        v2_grants.len()
                    ));
                } else {
                    for (idx, (ev, av)) in arr_exp.iter().zip(v2_grants.iter()).enumerate() {
                        for k in ["index", "shareExp", "shareSp", "exp", "sp"] {
                            if let Some(ek) = ev.get(k) {
                                cmp_val(&format!("grants[{idx}].{k}"), ek, &av[k], &mut diffs);
                            }
                        }
                    }
                }
            } else {
                diffs.push(format!("grants: expected array, got {exp_grants}"));
            }
        }
        return finish(diffs);
    }

    let mut diffs = Vec::new();
    if let Some(exp) = jf(expected, "rewardLevel") {
        cmp_f("rewardLevel", exp, reward_level, &mut diffs);
    } else {
        return Outcome::Unsupported("expected rewardLevel missing".to_string());
    }
    for (key, actual) in [("gapExp", overhit_outcome.base_exp), ("gapSp", gap_sp)] {
        match jf(expected, key) {
            Some(exp) => cmp_f(key, exp, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    if let Some(exp_shares) = expected.get("shares") {
        cmp_val("shares", exp_shares, &shares_json(&shares), &mut diffs);
    } else {
        return Outcome::Unsupported("expected shares missing".to_string());
    }
    if let Some(exp_grants) = expected.get("grants") {
        cmp_val("grants", exp_grants, &Value::Array(grants), &mut diffs);
    } else {
        return Outcome::Unsupported("expected grants missing".to_string());
    }
    if let Some(exp_overhit) = expected.get("overhit") {
        match jbool(exp_overhit, "eligible") {
            Some(exp) => cmp_b(
                "overhit.eligible",
                exp,
                overhit_outcome.eligible,
                &mut diffs,
            ),
            None => return Outcome::Unsupported("expected overhit.eligible missing".to_string()),
        }
        for (key, actual) in [
            ("baseExp", overhit_outcome.base_exp),
            ("bonusRatio", overhit_outcome.bonus_ratio),
            ("bonusExp", overhit_outcome.bonus_exp),
            ("adjustedExp", overhit_outcome.adjusted_exp),
        ] {
            match jf(exp_overhit, key) {
                Some(exp) => cmp_f(&format!("overhit.{key}"), exp, actual, &mut diffs),
                None => {
                    return Outcome::Unsupported(format!("expected overhit.{key} missing"));
                }
            }
        }
    } else {
        return Outcome::Unsupported("expected overhit missing".to_string());
    }
    match jbool(expected, "systemMessage361") {
        Some(exp) => cmp_b(
            "systemMessage361",
            exp,
            overhit_outcome.eligible,
            &mut diffs,
        ),
        None => return Outcome::Unsupported("expected systemMessage361 missing".to_string()),
    }
    finish(diffs)
}

fn usize_vec(v: &Value, key: &str) -> Vec<usize> {
    arr(v, key)
        .map(|a| {
            a.iter()
                .filter_map(as_i64)
                .filter_map(|n| usize::try_from(n).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn exp_party_bonus_table(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(count) = ji(inputs, "memberCount") else {
        return Outcome::Unsupported("party_bonus needs memberCount".to_string());
    };
    let actual = if let Some(rate) = jf(inputs, "partyExprate") {
        party_bonus_with_rate(count.max(0) as usize, rate)
    } else {
        party_bonus(count.max(0) as usize)
    };
    let mut diffs = Vec::new();
    match jf(expected, "bonus") {
        Some(exp) => cmp_f("bonus", exp, actual, &mut diffs),
        None => return Outcome::Unsupported("expected bonus missing".to_string()),
    }
    finish(diffs)
}

fn exp_party_valid_cutoff(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(levels_v) = arr(inputs, "levels") else {
        return Outcome::Unsupported("party_valid_cutoff needs levels".to_string());
    };
    let levels: Vec<f64> = levels_v.iter().filter_map(as_f64).collect();
    if levels.len() != levels_v.len() {
        return Outcome::Unsupported("non-numeric level".to_string());
    }
    let valid = valid_member_indexes(&levels);
    let shares_all = comp_shares_experience(&levels);
    let squared_sum: f64 = levels
        .iter()
        .map(|&lv| {
            let n = normalized_level(lv);
            n * n
        })
        .sum();
    let party_exprate = jf(inputs, "partyExprate").unwrap_or(1.0);
    let current_bonus = party_bonus_for_levels(&levels, party_exprate);
    let mut diffs = Vec::new();
    if expected.get("validIndexes").is_none() && expected.get("bonus").is_some() {
        let mut checked = false;
        if let Some(exp) = jf(expected, "bonus") {
            checked = true;
            cmp_f("bonus", exp, current_bonus, &mut diffs);
        }
        if let Some(exp) = ji(expected, "bonusIndex") {
            checked = true;
            cmp_i("bonusIndex", exp, bonus_index(&levels) as i64, &mut diffs);
        }
        if let Some(exp) = ji(expected, "lowLevelCount") {
            checked = true;
            cmp_i("lowLevelCount", exp, low_level_count(&levels) as i64, &mut diffs);
        }
        if let Some(exp) = ji(expected, "eligibleCount") {
            checked = true;
            cmp_i("eligibleCount", exp, valid.len() as i64, &mut diffs);
        }
        if let Some(exp) = jf(expected, "squaredLevelSum") {
            checked = true;
            cmp_f("squaredLevelSum", exp, squared_sum, &mut diffs);
        }
        if !checked {
            return Outcome::Unsupported("expected cutoff fields missing".to_string());
        }
        return finish(diffs);
    }
    let n = levels.len();
    let prev_bonus = party_bonus(n.saturating_sub(1));
    let cutoff = squared_sum * (1.0 - (1.0 / (1.0 + party_bonus(n) - prev_bonus)));
    match expected.get("validIndexes") {
        Some(exp) => cmp_val("validIndexes", exp, &json!(valid), &mut diffs),
        None => return Outcome::Unsupported("expected validIndexes missing".to_string()),
    }
    match jbool(expected, "sharesAll") {
        Some(exp) => cmp_b("sharesAll", exp, shares_all, &mut diffs),
        None => return Outcome::Unsupported("expected sharesAll missing".to_string()),
    }
    match jf(expected, "squaredLevelSum") {
        Some(exp) => cmp_f("squaredLevelSum", exp, squared_sum, &mut diffs),
        None => return Outcome::Unsupported("expected squaredLevelSum missing".to_string()),
    }
    match jf(expected, "cutoff") {
        Some(exp) => cmp_f("cutoff", exp, cutoff, &mut diffs),
        None => return Outcome::Unsupported("expected cutoff missing".to_string()),
    }
    finish(diffs)
}

fn exp_party_shares(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(levels_v) = arr(inputs, "levels") else {
        return Outcome::Unsupported("party_shares needs levels".to_string());
    };
    let levels: Vec<f64> = levels_v.iter().filter_map(as_f64).collect();
    if levels.len() != levels_v.len() {
        return Outcome::Unsupported("non-numeric level".to_string());
    }
    let (Some(exp), Some(sp)) = (jf(inputs, "exp"), jf(inputs, "sp")) else {
        return Outcome::Unsupported("party_shares needs exp/sp".to_string());
    };
    let (pool_exp, pool_sp) = match (jf(inputs, "partyDamage"), jf(inputs, "totalDamage")) {
        (Some(pd), Some(td)) => c4_partial_damage_pool(exp, sp, pd, td),
        _ => (exp, sp),
    };
    let party_exprate = jf(inputs, "partyExprate").unwrap_or(1.0);
    let rolls_exp = usize_vec(inputs, "rollsExp");
    let rolls_sp = usize_vec(inputs, "rollsSp");
    let shares = shares_for_levels_with_rate_and_rolls(
        &levels,
        pool_exp,
        pool_sp,
        party_exprate,
        &rolls_exp,
        &rolls_sp,
    );
    let mut diffs = Vec::new();
    if expected.get("shares").is_none()
        && (expected.get("expShares").is_some() || expected.get("bonus").is_some())
    {
        let mut checked = false;
        if let Some(exp_bonus) = jf(expected, "bonus") {
            checked = true;
            cmp_f(
                "bonus",
                exp_bonus,
                party_bonus_for_levels(&levels, party_exprate),
                &mut diffs,
            );
        }
        if let Some(exp_shares) = expected.get("expShares") {
            checked = true;
            let actual: Vec<Value> = shares
                .iter()
                .map(|s| json!({ "index": s.index, "exp": s.exp }))
                .collect();
            cmp_val("expShares", exp_shares, &Value::Array(actual), &mut diffs);
        }
        if let Some(exp_shares) = expected.get("spShares") {
            checked = true;
            let actual: Vec<Value> = shares
                .iter()
                .map(|s| json!({ "index": s.index, "sp": s.sp }))
                .collect();
            cmp_val("spShares", exp_shares, &Value::Array(actual), &mut diffs);
        }
        if !checked {
            return Outcome::Unsupported("expected shares fields missing".to_string());
        }
        return finish(diffs);
    }
    match expected.get("shares") {
        Some(exp_shares) => cmp_val("shares", exp_shares, &shares_json(&shares), &mut diffs),
        None => return Outcome::Unsupported("expected shares missing".to_string()),
    }
    finish(diffs)
}

fn exp_experience_table(vector: &Value) -> Outcome {
    use std::sync::OnceLock;
    static TABLE: OnceLock<Result<l2_world_data::ExperienceTable, String>> = OnceLock::new();
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Fail("exp.experience_table: missing inputs/expected".to_string());
    };
    let Some(level_i64) = ji(inputs, "level").filter(|&l| l >= 1) else {
        return Outcome::Fail("exp.experience_table: missing or invalid inputs.level".to_string());
    };
    let Ok(level) = u32::try_from(level_i64) else {
        return Outcome::Fail(format!(
            "exp.experience_table: level {level_i64} out of u32 range"
        ));
    };
    let table_res = TABLE.get_or_init(|| {
        let doc = crate::read_repo_json("data/Templates/Experience/experience.json")?;
        let rows = doc
            .as_array()
            .ok_or_else(|| "data/Templates/Experience/experience.json is not an array".to_string())?;
        let mut levels = Vec::with_capacity(rows.len());
        for (idx, row) in rows.iter().enumerate() {
            let v = row.as_u64().ok_or_else(|| {
                format!("experience.json[{idx}] is not a non-negative integer: {row}")
            })?;
            levels.push(v);
        }
        Ok(l2_world_data::ExperienceTable::new(levels))
    });
    let exp_table = match table_res {
        Ok(t) => t,
        Err(err) => return Outcome::Fail(format!("exp.experience_table: {err}")),
    };
    let Some(actual) = exp_table.exp_for_level(level) else {
        return Outcome::Fail(format!(
            "exp.experience_table: level {level} out of bounds (table len {})",
            exp_table.max_level()
        ));
    };
    let mut diffs = Vec::new();
    match inputs.get("l2soloThreshold").and_then(crate::as_u64) {
        Some(v) => crate::cmp_u("inputs.l2soloThreshold", v, actual, &mut diffs),
        None => diffs.push("inputs.l2soloThreshold: missing".to_string()),
    }
    let Some(lv) = expected.get("lisvusThreshold").and_then(crate::as_u64) else {
        diffs.push("lisvusThreshold: missing".to_string());
        return finish(diffs);
    };
    let Some(mv) = expected.get("mobiusThreshold").and_then(crate::as_u64) else {
        diffs.push("mobiusThreshold: missing".to_string());
        return finish(diffs);
    };
    crate::cmp_u("lisvusThreshold", lv, actual, &mut diffs);
    crate::cmp_u("mobiusThreshold", mv, actual, &mut diffs);
    match jbool(expected, "lisvusMatchesMobius") {
        Some(exp_agree) => cmp_b("lisvusMatchesMobius", exp_agree, lv == mv, &mut diffs),
        None => diffs.push("lisvusMatchesMobius: missing".to_string()),
    }
    match jbool(expected, "l2soloMatchesReferences") {
        Some(exp_match) => cmp_b(
            "l2soloMatchesReferences",
            exp_match,
            actual == lv && actual == mv,
            &mut diffs,
        ),
        None => diffs.push("l2soloMatchesReferences: missing".to_string()),
    }
    finish(diffs)
}

fn parse_kill_candidate(v: &Value) -> Option<l2_c4_rules_core::KillRewardCandidate> {
    let level = as_i64(v.get("level")?)?;
    let alive = v.get("alive")?.as_bool()?;
    let in_world = v.get("inWorld")?.as_bool()?;
    let dx = v.get("dx").and_then(|x| x.as_f64().or_else(|| x.as_i64().map(|n| n as f64)))?;
    let dy = v.get("dy").and_then(|x| x.as_f64().or_else(|| x.as_i64().map(|n| n as f64)))?;
    let dz = v.get("dz").and_then(|x| x.as_f64().or_else(|| x.as_i64().map(|n| n as f64)))?;
    Some(l2_c4_rules_core::KillRewardCandidate {
        level,
        alive,
        in_world,
        dx,
        dy,
        dz,
    })
}

fn exp_kill_reward_eligibility(vector: &Value) -> Outcome {
    use l2_c4_rules_core::evaluate_kill_reward_eligibility;
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(attackable) = jbool(inputs, "attackable") else {
        return Outcome::Unsupported("kill_eligibility needs attackable".to_string());
    };
    let Some(killer_val) = inputs.get("killer").filter(|k| k.is_object()) else {
        return Outcome::Unsupported("kill_eligibility needs killer object".to_string());
    };
    let Some(killer) = parse_kill_candidate(killer_val) else {
        return Outcome::Unsupported("kill_eligibility: incomplete killer dx/dy/dz".to_string());
    };
    let mut party = Vec::new();
    match inputs.get("party") {
        None | Some(Value::Null) => {}
        Some(Value::Array(arr)) => {
            for member in arr {
                let Some(m) = parse_kill_candidate(member) else {
                    return Outcome::Unsupported("kill_eligibility: incomplete party member".to_string());
                };
                party.push(m);
            }
        }
        Some(_) => return Outcome::Unsupported("kill_eligibility: non-array party".to_string()),
    }
    let (eligible, killer_eligible, eligible_party_indexes, reward_level) =
        evaluate_kill_reward_eligibility(attackable, killer, &party);
    let mut diffs = Vec::new();
    match jbool(expected, "eligible") {
        Some(exp) => cmp_b("eligible", exp, eligible, &mut diffs),
        None => return Outcome::Unsupported("expected eligible missing".to_string()),
    }
    match jbool(expected, "killerEligible") {
        Some(exp) => cmp_b("killerEligible", exp, killer_eligible, &mut diffs),
        None => return Outcome::Unsupported("expected killerEligible missing".to_string()),
    }
    match expected.get("eligiblePartyIndexes") {
        Some(exp) => cmp_val(
            "eligiblePartyIndexes",
            exp,
            &json!(eligible_party_indexes),
            &mut diffs,
        ),
        None => return Outcome::Unsupported("expected eligiblePartyIndexes missing".to_string()),
    }
    match expected.get("rewardLevel") {
        Some(Value::Null) => {
            if reward_level.is_some() {
                diffs.push(format!("rewardLevel: expected null, actual {reward_level:?}"));
            }
        }
        Some(exp) => {
            let Some(exp_i) = as_i64(exp) else {
                return Outcome::Unsupported("expected rewardLevel non-integer".to_string());
            };
            match reward_level {
                Some(act) => cmp_i("rewardLevel", exp_i, act, &mut diffs),
                None => diffs.push(format!("rewardLevel: expected {exp_i}, actual null")),
            }
        }
        None => return Outcome::Unsupported("expected rewardLevel missing".to_string()),
    }
    if expected.get("gapExp").is_some() || expected.get("gapSp").is_some() {
        let (gap_exp, gap_sp) = if eligible {
            let (Some(base_exp), Some(base_sp), Some(npc_level)) = (
                jf(inputs, "baseExp"),
                jf(inputs, "baseSp"),
                jf(inputs, "npcLevel"),
            ) else {
                return Outcome::Unsupported("kill_eligibility needs baseExp/baseSp/npcLevel".to_string());
            };
            mob_experience_rewards(base_exp, base_sp, reward_level.unwrap_or(1) as f64, npc_level)
        } else {
            (0.0, 0.0)
        };
        if let Some(raw_exp) = expected.get("gapExp") {
            let Some(exp) = as_f64(raw_exp) else {
                return Outcome::Unsupported("expected gapExp non-numeric".to_string());
            };
            cmp_f("gapExp", exp, gap_exp, &mut diffs);
        }
        if let Some(raw_exp) = expected.get("gapSp") {
            let Some(exp) = as_f64(raw_exp) else {
                return Outcome::Unsupported("expected gapSp non-numeric".to_string());
            };
            cmp_f("gapSp", exp, gap_sp, &mut diffs);
        }
    }
    finish(diffs)
}

fn exp_exp_mul_application(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(mode) = js(inputs, "mode") else {
        return Outcome::Unsupported("exp_mul_application needs mode".to_string());
    };
    let (Some(exp_mul), Some(exp_mul_alt)) = (jf(inputs, "expMul"), jf(inputs, "expMulAlt")) else {
        return Outcome::Unsupported("exp_mul_application needs expMul/expMulAlt".to_string());
    };
    let (exp, sp, exp_alt, sp_alt) = match mode {
        "kill" => {
            let (Some(share_exp), Some(share_sp), Some(exp_rate), Some(sp_rate)) = (
                jf(inputs, "shareExp"),
                jf(inputs, "shareSp"),
                jf(inputs, "expRate"),
                jf(inputs, "spRate"),
            ) else {
                return Outcome::Unsupported(
                    "kill exp_mul needs shareExp/shareSp/expRate/spRate".to_string(),
                );
            };
            let (e, s) = c4_scale_kill_reward(share_exp, share_sp, exp_rate, sp_rate, exp_mul);
            let (ea, sa) =
                c4_scale_kill_reward(share_exp, share_sp, exp_rate, sp_rate, exp_mul_alt);
            (e, s, ea, sa)
        }
        "quest" => {
            let (Some(step_exp), Some(step_sp), Some(q_exp), Some(q_sp)) = (
                ji(inputs, "stepExp"),
                ji(inputs, "stepSp"),
                jf(inputs, "questExpRate"),
                jf(inputs, "questSpRate"),
            ) else {
                return Outcome::Unsupported(
                    "quest exp_mul needs stepExp/stepSp/questExpRate/questSpRate".to_string(),
                );
            };
            let (e, s) = c4_quest_reward_experience(step_exp, step_sp, q_exp, q_sp, exp_mul);
            let (ea, sa) =
                c4_quest_reward_experience(step_exp, step_sp, q_exp, q_sp, exp_mul_alt);
            (e, s, ea, sa)
        }
        "pet-split" => {
            use l2_c4_rules_core::pet_rules::{pet_owner_split, PetOwnerSplitInput};
            let (Some(exp_b), Some(sp_b), Some(owner_share), Some(exp_rate), Some(sp_rate)) = (
                jf(inputs, "exp"),
                jf(inputs, "sp"),
                jf(inputs, "ownerShare"),
                jf(inputs, "expRate"),
                jf(inputs, "spRate"),
            ) else {
                return Outcome::Unsupported(
                    "pet-split exp_mul needs exp/sp/ownerShare/expRate/spRate".to_string(),
                );
            };
            let a = pet_owner_split(PetOwnerSplitInput {
                exp: exp_b,
                sp: sp_b,
                pet_present: true,
                owner_share,
                servitor_penalty: 0.0,
                exp_rate,
                sp_rate,
                exp_mul,
            });
            let b = pet_owner_split(PetOwnerSplitInput {
                exp: exp_b,
                sp: sp_b,
                pet_present: true,
                owner_share,
                servitor_penalty: 0.0,
                exp_rate,
                sp_rate,
                exp_mul: exp_mul_alt,
            });
            let mut diffs = Vec::new();
            for (key, actual) in [
                ("ownerExp", a.owner_exp),
                ("ownerSp", a.owner_sp),
                ("petExp", a.pet_exp),
                ("petSp", a.pet_sp),
                ("ownerExpWithAlt", b.owner_exp),
                ("ownerSpWithAlt", b.owner_sp),
                ("petExpWithAlt", b.pet_exp),
                ("petSpWithAlt", b.pet_sp),
            ] {
                match ji(expected, key) {
                    Some(exp_val) => cmp_i(key, exp_val, actual, &mut diffs),
                    None => return Outcome::Unsupported(format!("expected {key} missing")),
                }
            }
            match jbool(expected, "spUnaffectedByExpMul") {
                Some(exp_bool) => cmp_b(
                    "spUnaffectedByExpMul",
                    exp_bool,
                    a.owner_sp == b.owner_sp && a.pet_sp == b.pet_sp,
                    &mut diffs,
                ),
                None => {
                    return Outcome::Unsupported("expected spUnaffectedByExpMul missing".to_string())
                }
            }
            return finish(diffs);
        }
        other => return Outcome::Unsupported(format!("unknown exp_mul mode {other}")),
    };
    let mut diffs = Vec::new();
    for (key, actual) in [
        ("exp", exp),
        ("sp", sp),
        ("expWithAlt", exp_alt),
        ("spWithAlt", sp_alt),
    ] {
        match ji(expected, key) {
            Some(exp_val) => cmp_i(key, exp_val, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    match jbool(expected, "spUnaffectedByExpMul") {
        Some(exp_bool) => cmp_b("spUnaffectedByExpMul", exp_bool, sp == sp_alt, &mut diffs),
        None => return Outcome::Unsupported("expected spUnaffectedByExpMul missing".to_string()),
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// death.*
// ---------------------------------------------------------------------------

fn death_exp_loss_brackets(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(level) = ji(inputs, "level") else {
        return Outcome::Unsupported("exp_loss_brackets needs level".to_string());
    };
    let quarter = jbool(inputs, "quarterPenalty").unwrap_or(false);
    let half_bps = c4_death_exp_loss_half_bps(level.max(1) as u32, false);
    let bps = f64::from(half_bps) / if quarter { 8.0 } else { 2.0 };
    let mut diffs = Vec::new();
    match jf(expected, "bps") {
        Some(exp) => cmp_f("bps", exp, bps, &mut diffs),
        None => return Outcome::Unsupported("expected bps missing".to_string()),
    }
    finish(diffs)
}

fn death_quarter_penalty(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(level) = ji(inputs, "level") else {
        return Outcome::Unsupported("quarter_penalty needs level".to_string());
    };
    let quarter = jbool(inputs, "quarterPenalty").unwrap_or(true);
    let half_bps = c4_death_exp_loss_half_bps(level.max(1) as u32, quarter);
    let base_bps = f64::from(half_bps) / 2.0;
    let bps = f64::from(half_bps) / if quarter { 8.0 } else { 2.0 };
    let mut diffs = Vec::new();
    match jf(expected, "bps") {
        Some(exp) => cmp_f("bps", exp, bps, &mut diffs),
        None => return Outcome::Unsupported("expected bps missing".to_string()),
    }
    if let Some(exp) = jf(expected, "halfBps") {
        cmp_f("halfBps", exp, f64::from(half_bps), &mut diffs);
    }
    if let Some(exp) = jf(expected, "percent") {
        cmp_f("percent", exp, bps / 100.0, &mut diffs);
    }
    if let Some(exp) = jf(expected, "baseBps") {
        cmp_f("baseBps", exp, base_bps, &mut diffs);
    }
    if let Some(exp) = jf(expected, "basePercent") {
        cmp_f("basePercent", exp, base_bps / 100.0, &mut diffs);
    }
    finish(diffs)
}

fn death_level_interval_rounding(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(level), Some(max_level), Some(exp_before)) = (
        ji(inputs, "level"),
        ji(inputs, "maxLevel"),
        ji(inputs, "expBefore"),
    ) else {
        return Outcome::Unsupported("level_interval needs level/maxLevel/expBefore".to_string());
    };
    let Some(table_id) = js(inputs, "tableId") else {
        return Outcome::Unsupported("level_interval needs tableId".to_string());
    };
    let Some(table) = table_for_id(table_id) else {
        return Outcome::Unsupported(format!("no table for tableId {table_id}"));
    };
    let quarter = jbool(inputs, "quarterPenalty").unwrap_or(false);
    let interval = death_level_interval(level as i32, max_level as u32, &table);
    let loss = c4_death_experience_loss(level as i32, max_level as u32, &table, quarter);
    let bps = f64::from(c4_death_exp_loss_half_bps(level.max(1) as u32, false))
        / if quarter { 8.0 } else { 2.0 };
    let ctx = DeathPenaltyContext {
        clan_war: quarter,
        ..DeathPenaltyContext::default()
    };
    let outcome = c4_death_penalty(exp_before, level as i32, max_level as u32, &table, ctx);
    let mut diffs = Vec::new();
    match ji(expected, "interval") {
        Some(exp) => cmp_i("interval", exp, interval, &mut diffs),
        None => return Outcome::Unsupported("expected interval missing".to_string()),
    }
    match jf(expected, "bps") {
        Some(exp) => cmp_f("bps", exp, bps, &mut diffs),
        None => return Outcome::Unsupported("expected bps missing".to_string()),
    }
    match ji(expected, "loss") {
        Some(exp) => cmp_i("loss", exp, loss, &mut diffs),
        None => return Outcome::Unsupported("expected loss missing".to_string()),
    }
    match ji(expected, "expAfter") {
        Some(exp) => cmp_i("expAfter", exp, outcome.exp_after, &mut diffs),
        None => return Outcome::Unsupported("expected expAfter missing".to_string()),
    }
    match ji(expected, "expLost") {
        Some(exp) => cmp_i("expLost", exp, outcome.exp_lost, &mut diffs),
        None => return Outcome::Unsupported("expected expLost missing".to_string()),
    }
    match jbool(expected, "eligible") {
        Some(exp) => cmp_b("eligible", exp, outcome.eligible, &mut diffs),
        None => return Outcome::Unsupported("expected eligible missing".to_string()),
    }
    match js(expected, "reason") {
        Some(exp) => cmp_s("reason", exp, outcome.reason, &mut diffs),
        None => return Outcome::Unsupported("expected reason missing".to_string()),
    }
    finish(diffs)
}

fn leak_str(text: &str) -> &'static str {
    Box::leak(text.to_string().into_boxed_str())
}

fn context_from_vector(ctx: &Value) -> DeathPenaltyContext {
    DeathPenaltyContext {
        explicit_no_penalty: jbool(ctx, "noPenalty").unwrap_or(false),
        explicit_reason: ctx.get("reason").and_then(Value::as_str).map(leak_str),
        arena: jbool(ctx, "arena").unwrap_or(false),
        event: jbool(ctx, "event").unwrap_or(false),
        duel: jbool(ctx, "duel").unwrap_or(false),
        pvp_zone: jbool(ctx, "pvpZone").unwrap_or(false),
        siege_zone: jbool(ctx, "siegeZone").unwrap_or(false),
        siege_participant: jbool(ctx, "siegeParticipant").unwrap_or(false),
        killer_playable: jbool(ctx, "killerPlayable").unwrap_or(false),
        killer_siege_npc: jbool(ctx, "killerSiegeNpc").unwrap_or(false),
        clan_war: jbool(ctx, "clanWar").unwrap_or(false),
        festival: jbool(ctx, "festival").unwrap_or(false),
        lucky: jbool(ctx, "lucky").unwrap_or(false),
        lucky_skill: jbool(ctx, "knowsLuckySkill").unwrap_or(false),
        dont_decexp: jbool(ctx, "dontDecexp").unwrap_or(false),
        peace_cell: jbool(ctx, "peaceCell").unwrap_or(false),
        special_zone: jbool(ctx, "specialZone").unwrap_or(false),
        zone_multiplier: jf(ctx, "zoneMultiplier").unwrap_or(1.0),
    }
}

fn death_no_penalty(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(level), Some(exp_before), Some(max_level)) = (
        ji(inputs, "level"),
        ji(inputs, "expBefore"),
        ji(inputs, "maxLevel"),
    ) else {
        return Outcome::Unsupported("death_no_penalty needs level/expBefore/maxLevel".to_string());
    };
    let Some(table_id) = js(inputs, "tableId") else {
        return Outcome::Unsupported("death_no_penalty needs tableId".to_string());
    };
    let Some(table) = table_for_id(table_id) else {
        return Outcome::Unsupported(format!("no table for tableId {table_id}"));
    };
    let Some(ctx_val) = inputs.get("context") else {
        return Outcome::Unsupported("death_no_penalty needs context".to_string());
    };
    let ctx = context_from_vector(ctx_val);
    let outcome = c4_death_penalty(exp_before, level as i32, max_level as u32, &table, ctx);
    let no_penalty_reason = death_no_penalty_reason(level as i32, ctx);
    let mut diffs = Vec::new();
    match jbool(expected, "eligible") {
        Some(exp) => cmp_b("eligible", exp, outcome.eligible, &mut diffs),
        None => return Outcome::Unsupported("expected eligible missing".to_string()),
    }
    match js(expected, "reason") {
        Some(exp) => cmp_s("reason", exp, outcome.reason, &mut diffs),
        None => return Outcome::Unsupported("expected reason missing".to_string()),
    }
    match ji(expected, "expLost") {
        Some(exp) => cmp_i("expLost", exp, outcome.exp_lost, &mut diffs),
        None => return Outcome::Unsupported("expected expLost missing".to_string()),
    }
    match ji(expected, "expAfter") {
        Some(exp) => cmp_i("expAfter", exp, outcome.exp_after, &mut diffs),
        None => return Outcome::Unsupported("expected expAfter missing".to_string()),
    }
    check_opt_str(
        "noPenaltyReason",
        expected,
        "noPenaltyReason",
        no_penalty_reason,
        &mut diffs,
    );
    finish(diffs)
}

fn source_from_str(name: &str) -> Option<DeathSourceKind> {
    match name {
        "none" => Some(DeathSourceKind::None),
        "self" => Some(DeathSourceKind::SelfSource),
        "player" => Some(DeathSourceKind::Playable),
        "owned_summon" => Some(DeathSourceKind::OwnedSummon),
        "npc" => Some(DeathSourceKind::Npc),
        "siege_guard" => Some(DeathSourceKind::SiegeGuard),
        _ => None,
    }
}

fn death_inputs_from_vector(inputs: &Value) -> Option<DeathContextInputs> {
    let source_name = js(inputs, "source").unwrap_or("none");
    let source = source_from_str(source_name)?;
    Some(DeathContextInputs {
        source,
        victim_clan_id: ji(inputs, "victimClanId").unwrap_or(0),
        killer_clan_id: ji(inputs, "killerClanId").unwrap_or(0),
        clan_war_outgoing: jbool(inputs, "clanWarOutgoing").unwrap_or(false),
        clan_war_incoming: jbool(inputs, "clanWarIncoming").unwrap_or(false),
        active_siege_participant: jbool(inputs, "activeSiegeParticipant").unwrap_or(false),
        arena: jbool(inputs, "arena").unwrap_or(false),
        explicit_duel: jbool(inputs, "explicitDuel").unwrap_or(false),
        event: jbool(inputs, "event").unwrap_or(false),
        festival: jbool(inputs, "festival").unwrap_or(false),
        pvp_zone: jbool(inputs, "pvpZone").unwrap_or(false),
        explicit_clan_war: jbool(inputs, "explicitClanWar").unwrap_or(false)
            || jbool(inputs, "realEnemy").unwrap_or(false)
            || jbool(inputs, "victimFlags").unwrap_or(false),
        explicit_siege_zone: jbool(inputs, "explicitSiegeZone").unwrap_or(false),
        explicit_siege_participant: jbool(inputs, "explicitSiegeParticipant").unwrap_or(false),
        explicit_killer_siege_npc: jbool(inputs, "explicitKillerSiegeNpc").unwrap_or(false),
        explicit_no_penalty: jbool(inputs, "explicitNoPenalty").unwrap_or(false),
        explicit_reason: inputs
            .get("explicitReason")
            .and_then(Value::as_str)
            .map(leak_str),
        lucky: jbool(inputs, "lucky").unwrap_or(false),
        lucky_skill: jbool(inputs, "luckySkill").unwrap_or(false),
        dont_decexp: jbool(inputs, "dontDecexp").unwrap_or(false),
        peace_cell: jbool(inputs, "peaceCell").unwrap_or(false),
        special_zone: jbool(inputs, "specialZone").unwrap_or(false),
        zone_multiplier: jf(inputs, "zoneMultiplier").unwrap_or(1.0),
    })
}

fn death_penalty_context_derivation(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(level), Some(exp_before)) = (ji(inputs, "level"), ji(inputs, "expBefore")) else {
        return Outcome::Unsupported("derivation needs level/expBefore".to_string());
    };
    let Some(derived_inputs) = death_inputs_from_vector(inputs) else {
        return Outcome::Unsupported("unknown source kind".to_string());
    };
    let Some(table) = table_for_id("flat1000") else {
        return Outcome::Unsupported("flat1000 table unavailable".to_string());
    };
    let derived = derive_death_penalty_context(derived_inputs);
    let outcome = c4_death_penalty(exp_before, level as i32, 78, &table, derived.context);
    let no_penalty_reason = death_no_penalty_reason(level as i32, derived.context);
    let ctx = derived.context;
    let actual_context = json!({
        "explicitNoPenalty": ctx.explicit_no_penalty,
        "explicitReason": ctx.explicit_reason,
        "arena": ctx.arena,
        "event": ctx.event,
        "duel": ctx.duel,
        "pvpZone": ctx.pvp_zone,
        "siegeZone": ctx.siege_zone,
        "siegeParticipant": ctx.siege_participant,
        "killerPlayable": ctx.killer_playable,
        "killerSiegeNpc": ctx.killer_siege_npc,
        "clanWar": ctx.clan_war,
        "festival": ctx.festival,
        "lucky": ctx.lucky,
        "luckySkill": ctx.lucky_skill,
        "dontDecexp": ctx.dont_decexp,
        "peaceCell": ctx.peace_cell,
        "specialZone": ctx.special_zone,
        "zoneMultiplier": if ctx.zone_multiplier.is_finite()
            && ctx.zone_multiplier.fract() == 0.0
            && ctx.zone_multiplier >= 0.0
            && ctx.zone_multiplier < (1u64 << 53) as f64
        {
            json!(ctx.zone_multiplier as i64)
        } else {
            json!(ctx.zone_multiplier)
        },
    });
    let mut diffs = Vec::new();
    match expected.get("context") {
        Some(exp) => cmp_val("context", exp, &actual_context, &mut diffs),
        None => return Outcome::Unsupported("expected context missing".to_string()),
    }
    match jbool(expected, "pkDropSuppressed") {
        Some(exp) => cmp_b(
            "pkDropSuppressed",
            exp,
            derived.pk_drop_suppressed,
            &mut diffs,
        ),
        None => return Outcome::Unsupported("expected pkDropSuppressed missing".to_string()),
    }
    match jbool(expected, "eligible") {
        Some(exp) => cmp_b("eligible", exp, outcome.eligible, &mut diffs),
        None => return Outcome::Unsupported("expected eligible missing".to_string()),
    }
    match js(expected, "reason") {
        Some(exp) => cmp_s("reason", exp, outcome.reason, &mut diffs),
        None => return Outcome::Unsupported("expected reason missing".to_string()),
    }
    match ji(expected, "expLost") {
        Some(exp) => cmp_i("expLost", exp, outcome.exp_lost, &mut diffs),
        None => return Outcome::Unsupported("expected expLost missing".to_string()),
    }
    match ji(expected, "expAfter") {
        Some(exp) => cmp_i("expAfter", exp, outcome.exp_after, &mut diffs),
        None => return Outcome::Unsupported("expected expAfter missing".to_string()),
    }
    check_opt_str(
        "noPenaltyReason",
        expected,
        "noPenaltyReason",
        no_penalty_reason,
        &mut diffs,
    );
    finish(diffs)
}

fn death_karma_item_drop(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(kind) = js(inputs, "kind") else {
        return Outcome::Unsupported("karma_item_drop needs kind".to_string());
    };
    let mut diffs = Vec::new();
    match kind {
        "enabled" => {
            let (Some(karma), Some(pk)) = (ji(inputs, "karma"), ji(inputs, "pk")) else {
                return Outcome::Unsupported("enabled needs karma/pk".to_string());
            };
            let actual = pk_drop_enabled(karma as i32, pk as i32);
            match jbool(expected, "enabled") {
                Some(exp) => cmp_b("enabled", exp, actual, &mut diffs),
                None => return Outcome::Unsupported("expected enabled missing".to_string()),
            }
        }
        "dropChance" => {
            let Some(configured) = jf(inputs, "configured") else {
                return Outcome::Unsupported("dropChance needs configured".to_string());
            };
            let actual = c4_pk_drop_configured_chance(configured);
            match jf(expected, "dropChance") {
                Some(exp) => cmp_f("dropChance", exp, actual, &mut diffs),
                None => return Outcome::Unsupported("expected dropChance missing".to_string()),
            }
        }
        "chance" | "itemChance" => {
            let karma = ji(inputs, "karma").unwrap_or(3000) as i32;
            let battlefield = jbool(inputs, "battlefield").unwrap_or(false);
            let actual = pk_drop_karma_item_chance(
                karma,
                jbool(inputs, "equipped").unwrap_or(false),
                jbool(inputs, "isWeapon").unwrap_or(false),
                battlefield,
            );
            match jf(expected, "chance") {
                Some(exp) => cmp_f("chance", exp, actual, &mut diffs),
                None => return Outcome::Unsupported("expected chance missing".to_string()),
            }
        }
        "eligible" => {
            let Some(item) = inputs.get("item") else {
                return Outcome::Unsupported("eligible needs item".to_string());
            };
            let info = PkDropItemInfo {
                self_id: item.get("selfId").and_then(as_i64).unwrap_or(0) as u32,
                kind: item.get("kind").and_then(Value::as_str).unwrap_or(""),
                amount: item.get("amount").and_then(as_i64).unwrap_or(0),
                is_quest: jbool(item, "isQuest").unwrap_or(false),
                is_shadow: jbool(item, "isShadow").unwrap_or(false),
                is_hero: jbool(item, "isHero").unwrap_or(false),
                is_starter: jbool(item, "isStarter").unwrap_or(false),
                is_newbie: jbool(item, "isNewbie").unwrap_or(false),
                droppable: item
                    .get("droppable")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                pet_locked: jbool(item, "petLocked").unwrap_or(false),
            };
            match jbool(expected, "eligible") {
                Some(exp) => cmp_b("eligible", exp, info.eligible(), &mut diffs),
                None => return Outcome::Unsupported("expected eligible missing".to_string()),
            }
        }
        "allowed" => {
            let Some(guards) = inputs.get("guards") else {
                return Outcome::Unsupported("allowed needs guards".to_string());
            };
            let ctx = PkDeathDropContext {
                siege_or_arena: jbool(guards, "siegeOrArena").unwrap_or(false),
                pvp_zone_with_playable_killer: jbool(guards, "pvpZoneWithPlayableKiller")
                    .unwrap_or(false),
                clan_war_either_direction: jbool(guards, "clanWarEitherDirection").unwrap_or(false),
            };
            let (Some(karma), Some(pk)) = (ji(inputs, "karma"), ji(inputs, "pk")) else {
                return Outcome::Unsupported("allowed needs karma/pk".to_string());
            };
            let actual = pk_death_drop_allowed(karma as i32, pk as i32, ctx);
            match jbool(expected, "allowed") {
                Some(exp) => cmp_b("allowed", exp, actual, &mut diffs),
                None => return Outcome::Unsupported("expected allowed missing".to_string()),
            }
        }
        "rollPlan" => {
            let Some(candidates_v) = arr(inputs, "candidates") else {
                return Outcome::Unsupported("rollPlan needs candidates".to_string());
            };
            let candidates: Vec<PkDropCandidate> = candidates_v
                .iter()
                .map(|c| PkDropCandidate {
                    equipped: jbool(c, "equipped").unwrap_or(false),
                    is_weapon: jbool(c, "isWeapon").unwrap_or(false),
                })
                .collect();
            let Some(rolls_v) = arr(inputs, "rolls") else {
                return Outcome::Unsupported("rollPlan needs rolls".to_string());
            };
            let rolls: Vec<f64> = rolls_v.iter().filter_map(as_f64).collect();
            if rolls.len() != rolls_v.len() {
                return Outcome::Unsupported("non-numeric roll".to_string());
            }
            let Some(drop_chance) = jf(inputs, "dropChance") else {
                return Outcome::Unsupported("rollPlan needs dropChance".to_string());
            };
            let karma = ji(inputs, "karma").unwrap_or(3000) as i32;
            let battlefield = jbool(inputs, "battlefield").unwrap_or(false);
            let mut rng = SliceRng::new(&rolls, 0.0);
            let picks = roll_pk_drop_plan_for_karma(&candidates, karma, battlefield, drop_chance, &mut rng);
            match expected.get("picks") {
                Some(exp) => cmp_val("picks", exp, &json!(picks), &mut diffs),
                None => return Outcome::Unsupported("expected picks missing".to_string()),
            }
            match ji(expected, "draws") {
                Some(exp) => cmp_i("draws", exp, rng.used() as i64, &mut diffs),
                None => return Outcome::Unsupported("expected draws missing".to_string()),
            }
        }
        other => return Outcome::Unsupported(format!("unknown karma_item_drop kind {other}")),
    }
    finish(diffs)
}

fn death_npc_kill_item_drop(vector: &Value) -> Outcome {
    use l2_c4_rules_core::{plan_npc_death_drop, NpcDeathDropCandidate, NpcDeathDropInput};
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("death.npc_kill_item_drop: missing inputs/expected".into());
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "lisvus-config-defaults" {
        use l2_c4_rules_core::{
            DEFAULT_PLAYER_DROP_LIMIT, DEFAULT_PLAYER_RATE_DROP_PCT, NPC_DEATH_DROP_EQUIP_PCT,
            NPC_DEATH_DROP_EQUIP_WEAPON_PCT, NPC_DEATH_DROP_ITEM_PCT,
            NPC_DEATH_DROP_MIN_LEVEL_EXCLUSIVE,
        };
        let actual = json!({
            "playerRateDropPct": DEFAULT_PLAYER_RATE_DROP_PCT as i64,
            "playerRateDropItemPct": NPC_DEATH_DROP_ITEM_PCT,
            "playerRateDropEquipPct": NPC_DEATH_DROP_EQUIP_PCT,
            "playerRateDropEquipWeaponPct": NPC_DEATH_DROP_EQUIP_WEAPON_PCT,
            "playerDropLimit": DEFAULT_PLAYER_DROP_LIMIT,
            "minLevelExclusive": NPC_DEATH_DROP_MIN_LEVEL_EXCLUSIVE,
        });
        let mut diffs = Vec::new();
        cmp_val("out", expected, &actual, &mut diffs);
        return finish(diffs);
    }
    let (Some(killer_kind), Some(level)) = (
        inputs.get("killerKind").and_then(Value::as_str),
        ji(inputs, "level"),
    ) else {
        return Outcome::Unsupported("death.npc_kill_item_drop: missing killerKind/level".into());
    };
    let opt_bool = |k: &str| -> Result<bool, &'static str> {
        match inputs.get(k) {
            None => Ok(false),
            Some(Value::Bool(v)) => Ok(*v),
            Some(_) => Err("invalid bool field"),
        }
    };
    let (Ok(gm), Ok(war), Ok(pvp_z), Ok(fest), Ok(lucky)) = (
        opt_bool("gm"),
        opt_bool("mutualClanWar"),
        opt_bool("pvpZonePlayableKiller"),
        opt_bool("festival"),
        opt_bool("luckyVsRaid"),
    ) else {
        return Outcome::Unsupported("death.npc_kill_item_drop: invalid bool flag".into());
    };
    let rate_pct = match inputs.get("playerRateDrop") {
        None => l2_c4_rules_core::DEFAULT_PLAYER_RATE_DROP_PCT,
        Some(v) => match as_f64(v) {
            Some(n) if n.is_finite() => n,
            _ => return Outcome::Unsupported("death.npc_kill_item_drop: invalid playerRateDrop".into()),
        },
    };
    let limit = match inputs.get("playerDropLimit") {
        None => l2_c4_rules_core::DEFAULT_PLAYER_DROP_LIMIT,
        Some(v) => match as_i64(v).and_then(|n| usize::try_from(n).ok()) {
            Some(n) => n,
            None => return Outcome::Unsupported("death.npc_kill_item_drop: invalid playerDropLimit".into()),
        },
    };
    let mut cands = Vec::new();
    if let Some(arr_v) = inputs.get("candidates") {
        let Some(arr) = arr_v.as_array() else {
            return Outcome::Unsupported("death.npc_kill_item_drop: candidates not array".into());
        };
        for c in arr {
            let Some(item_id) = ji(c, "itemId") else {
                return Outcome::Unsupported("death.npc_kill_item_drop: candidate missing itemId".into());
            };
            let eligible = match c.get("eligible") {
                None => true,
                Some(Value::Bool(v)) => *v,
                Some(_) => return Outcome::Unsupported("death.npc_kill_item_drop: invalid eligible".into()),
            };
            let equipped = match c.get("equipped") {
                None => false,
                Some(Value::Bool(v)) => *v,
                Some(_) => return Outcome::Unsupported("death.npc_kill_item_drop: invalid equipped".into()),
            };
            let is_weapon = match c.get("isWeapon") {
                None => false,
                Some(Value::Bool(v)) => *v,
                Some(_) => return Outcome::Unsupported("death.npc_kill_item_drop: invalid isWeapon".into()),
            };
            cands.push(NpcDeathDropCandidate {
                item_id,
                eligible,
                equipped,
                is_weapon,
            });
        }
    }
    let mut rolls = Vec::new();
    if let Some(arr_v) = inputs.get("rolls") {
        let Some(arr) = arr_v.as_array() else {
            return Outcome::Unsupported("death.npc_kill_item_drop: rolls not array".into());
        };
        for r in arr {
            let Some(n) = as_f64(r).filter(|x| x.is_finite()) else {
                return Outcome::Unsupported("death.npc_kill_item_drop: invalid roll".into());
            };
            rolls.push(n);
        }
    }
    let out = plan_npc_death_drop(&NpcDeathDropInput {
        killer_kind,
        level,
        gm,
        mutual_clan_war: war,
        pvp_zone_playable_killer: pvp_z,
        festival: fest,
        lucky_vs_raid: lucky,
        player_rate_drop_pct: rate_pct,
        player_drop_limit: limit,
        candidates: &cands,
        rolls: &rolls,
    });
    let mut diffs = Vec::new();
    if let Some(exp_b) = expected.get("branch").and_then(Value::as_str) {
        cmp_s("branch", exp_b, out.branch, &mut diffs);
    }
    if let Some(exp_h) = expected.get("dropRollHit").and_then(Value::as_bool) {
        cmp_b("dropRollHit", exp_h, out.drop_roll_hit, &mut diffs);
    }
    if let Some(exp_d) = expected.get("dropped").and_then(Value::as_array) {
        let exp_ids: Option<Vec<i64>> = exp_d.iter().map(as_i64).collect();
        match exp_ids {
            Some(ids) if ids == out.dropped => {}
            Some(ids) => diffs.push(format!("dropped: expected {ids:?}, actual {:?}", out.dropped)),
            None => diffs.push("dropped: invalid expected array".into()),
        }
    }
    if let Some(exp_draws) = ji(expected, "rngDraws") {
        cmp_i("rngDraws", exp_draws, out.rng_draws as i64, &mut diffs);
    }
    if let Some(exp_lim) = ji(expected, "playerDropLimit") {
        cmp_i("playerDropLimit", exp_lim, out.player_drop_limit as i64, &mut diffs);
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// quest.*
// ---------------------------------------------------------------------------

fn general_map<'a>(inputs: &'a Value, empty: &'a Map<String, Value>) -> &'a Map<String, Value> {
    obj(inputs, "general").unwrap_or(empty)
}

fn quest_reward_scaling(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(preset) = js(inputs, "preset") else {
        return Outcome::Unsupported("quest_reward_scaling needs preset".to_string());
    };
    let empty = Map::new();
    let general = general_map(inputs, &empty);
    let reward_val = present_or_nan(general.get("questRewardRate"));
    let exp_opt = present_option(general.get("questExpRate"));
    let sp_opt = present_option(general.get("questSpRate"));
    let (q_exp, q_sp) = quest_rates(preset, reward_val, exp_opt, sp_opt);
    let (Some(step_exp), Some(step_sp), Some(exp_mul)) = (
        ji(inputs, "stepExp"),
        ji(inputs, "stepSp"),
        jf(inputs, "expMul"),
    ) else {
        return Outcome::Unsupported(
            "quest_reward_scaling needs stepExp/stepSp/expMul".to_string(),
        );
    };
    let reward_requested = step_exp != 0 || step_sp != 0;
    let (granted_exp, granted_sp) =
        quest_reward_experience(step_exp, step_sp, q_exp, q_sp, exp_mul);
    let mut diffs = Vec::new();
    for (key, actual) in [("questExpRate", q_exp), ("questSpRate", q_sp)] {
        match jf(expected, key) {
            Some(exp) => cmp_f(key, exp, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    match jbool(expected, "rewardRequested") {
        Some(exp) => cmp_b("rewardRequested", exp, reward_requested, &mut diffs),
        None => return Outcome::Unsupported("expected rewardRequested missing".to_string()),
    }
    match ji(expected, "grantedExp") {
        Some(exp) => cmp_i("grantedExp", exp, granted_exp, &mut diffs),
        None => return Outcome::Unsupported("expected grantedExp missing".to_string()),
    }
    match ji(expected, "grantedSp") {
        Some(exp) => cmp_i("grantedSp", exp, granted_sp, &mut diffs),
        None => return Outcome::Unsupported("expected grantedSp missing".to_string()),
    }
    finish(diffs)
}

fn quest_adena_scaling(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(preset) = js(inputs, "preset") else {
        return Outcome::Unsupported("quest_adena_scaling needs preset".to_string());
    };
    let empty = Map::new();
    let general = general_map(inputs, &empty);
    let reward_val = present_or_nan(general.get("questRewardRate"));
    let adena_opt = present_option(general.get("questAdenaRate"));
    let rate = quest_adena_rate(preset, reward_val, adena_opt);
    let Some(authored) = jf(inputs, "authoredAdena") else {
        return Outcome::Unsupported("quest_adena_scaling needs authoredAdena".to_string());
    };
    let granted = (authored * rate).floor() as i64;
    let mut diffs = Vec::new();
    match jf(expected, "questAdenaRate") {
        Some(exp) => cmp_f("questAdenaRate", exp, rate, &mut diffs),
        None => return Outcome::Unsupported("expected questAdenaRate missing".to_string()),
    }
    match ji(expected, "grantedAdena") {
        Some(exp) => cmp_i("grantedAdena", exp, granted, &mut diffs),
        None => return Outcome::Unsupported("expected grantedAdena missing".to_string()),
    }
    if inputs.get("takenAdena").is_some() {
        match (ji(inputs, "takenAdena"), ji(expected, "takenAdenaUnscaled")) {
            (Some(inp), Some(exp)) => cmp_i("takenAdenaUnscaled", exp, inp, &mut diffs),
            _ => {
                return Outcome::Unsupported(
                    "takenAdena vector missing takenAdenaUnscaled".to_string(),
                )
            }
        }
    }
    if inputs.get("rawStageGivesAdena").is_some() {
        match (
            ji(inputs, "rawStageGivesAdena"),
            ji(expected, "rawStageGivesAdenaUnscaled"),
        ) {
            (Some(inp), Some(exp)) => cmp_i("rawStageGivesAdenaUnscaled", exp, inp, &mut diffs),
            _ => {
                return Outcome::Unsupported(
                    "rawStageGivesAdena vector missing rawStageGivesAdenaUnscaled".to_string(),
                )
            }
        }
    }
    finish(diffs)
}

fn parse_quest_state_rec(v: Option<&Value>) -> Option<l2_quest_core::runtime_rules::QuestStateRecord> {
    let obj = v?.as_object()?;
    let status = obj.get("status")?.as_str()?.to_string();
    let revision = as_i64(obj.get("revision")?)?;
    let vars_obj = obj.get("variables")?.as_object()?;
    let mut variables = std::collections::BTreeMap::new();
    for (k, val) in vars_obj {
        variables.insert(k.clone(), val.as_str()?.to_string());
    }
    Some(l2_quest_core::runtime_rules::QuestStateRecord {
        status,
        revision,
        variables,
    })
}

fn quest_state_rec_to_json(r: &l2_quest_core::runtime_rules::QuestStateRecord) -> Value {
    let mut vars = Map::new();
    for (k, v) in &r.variables {
        vars.insert(k.clone(), json!(v));
    }
    json!({
        "status": r.status,
        "revision": r.revision,
        "variables": Value::Object(vars),
    })
}

fn quest_state_machine(vector: &Value) -> Outcome {
    use l2_quest_core::runtime_rules::{
        quest_can_start, quest_save_matches_session, quest_state_cas, quest_state_exit,
    };
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("quest.state_machine: missing inputs/expected".to_string());
    };
    match js(inputs, "kind") {
        Some("cas") => {
            let (Some(cur), Some(exp_cur), Some(next_status), Some(next_vars_obj)) = (
                parse_quest_state_rec(inputs.get("current")),
                parse_quest_state_rec(inputs.get("expected")),
                js(inputs, "nextStatus"),
                inputs.get("nextVariables").and_then(Value::as_object),
            ) else {
                return Outcome::Unsupported("quest.state_machine: incomplete cas inputs".to_string());
            };
            let mut next_vars = std::collections::BTreeMap::new();
            for (k, val) in next_vars_obj {
                let Some(s) = val.as_str() else {
                    return Outcome::Unsupported("quest.state_machine: non-string nextVariable".to_string());
                };
                next_vars.insert(k.clone(), s.to_string());
            }
            let Some((applied, state)) = quest_state_cas(&cur, &exp_cur, next_status, &next_vars) else {
                return Outcome::Unsupported("quest.state_machine: invalid status or revision".to_string());
            };
            let actual = json!({ "applied": applied, "state": quest_state_rec_to_json(&state) });
            let mut diffs = Vec::new();
            cmp_val("out", expected, &actual, &mut diffs);
            finish(diffs)
        }
        Some("exit") => {
            let (Some(cur), Some(repeatable)) = (
                parse_quest_state_rec(inputs.get("current")),
                jbool(inputs, "repeatable"),
            ) else {
                return Outcome::Unsupported("quest.state_machine: incomplete exit inputs".to_string());
            };
            let Some((applied, state)) = quest_state_exit(&cur, repeatable) else {
                return Outcome::Unsupported("quest.state_machine: invalid status or revision".to_string());
            };
            let actual = json!({ "applied": applied, "state": quest_state_rec_to_json(&state) });
            let mut diffs = Vec::new();
            cmp_val("out", expected, &actual, &mut diffs);
            finish(diffs)
        }
        Some("completed") => {
            let Some(status) = js(inputs, "status") else {
                return Outcome::Unsupported("quest.state_machine: missing status".to_string());
            };
            let Some(can_start) = quest_can_start(status) else {
                return Outcome::Unsupported("quest.state_machine: invalid status".to_string());
            };
            let actual = json!({ "canStart": can_start });
            let mut diffs = Vec::new();
            cmp_val("out", expected, &actual, &mut diffs);
            finish(diffs)
        }
        Some("stale") => {
            let (Some(loaded), Some(session)) = (ji(inputs, "loadedActorId"), ji(inputs, "sessionActorId")) else {
                return Outcome::Unsupported("quest.state_machine: incomplete stale inputs".to_string());
            };
            let actual = json!({ "saved": quest_save_matches_session(loaded, session) });
            let mut diffs = Vec::new();
            cmp_val("out", expected, &actual, &mut diffs);
            finish(diffs)
        }
        Some(other) => Outcome::Unsupported(format!("quest.state_machine: unsupported kind {other}")),
        None => Outcome::Unsupported("quest.state_machine: missing inputs.kind".to_string()),
    }
}

fn quest_item_rewards(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("quest.item_rewards: missing inputs/expected".to_string());
    };
    let Some(kind) = js(inputs, "kind") else {
        return Outcome::Unsupported("quest.item_rewards: missing inputs.kind".to_string());
    };
    let mut diffs = Vec::new();
    match kind {
        "take" => {
            let (Some(held), Some(take)) = (ji(inputs, "held"), ji(inputs, "take")) else {
                return Outcome::Unsupported(
                    "quest.item_rewards take: missing held/take".to_string(),
                );
            };
            // `split_stack` is the existing pure stack primitive: some(remaining) iff
            // 0 < take <= held <= MAX_STACK. Keep its domain explicit instead of
            // recomputing takeHeld for out-of-domain shapes.
            if take <= 0
                || held < 0
                || held > l2_economy_verified::MAX_STACK as i64
                || take > l2_economy_verified::MAX_STACK as i64
            {
                return Outcome::Unsupported(format!(
                    "quest.item_rewards take: held={held}, take={take} outside split_stack domain (take > 0, held/take <= MAX_STACK); takeHeld is not exposed as a pure function"
                ));
            }
            let split = l2_economy_verified::split_stack(held as u64, take as u64);
            let ok = split.is_some();
            let actual_remaining = split.as_ref().map(|pair| pair.first as i64);
            match expected.get("ok").and_then(Value::as_bool) {
                Some(exp) => cmp_b("ok", exp, ok, &mut diffs),
                None => return Outcome::Unsupported("expected ok missing".to_string()),
            }
            match expected.get("remaining") {
                Some(Value::Null) => {
                    if let Some(act) = actual_remaining {
                        diffs.push(format!("remaining: expected null, actual {act}"));
                    }
                }
                Some(v) => match as_i64(v) {
                    Some(exp) => match actual_remaining {
                        Some(act) => cmp_i("remaining", exp, act, &mut diffs),
                        None => diffs.push(format!("remaining: expected {exp}, actual null")),
                    },
                    None => {
                        return Outcome::Unsupported(
                            "expected remaining is not an integer".to_string(),
                        )
                    }
                },
                None => return Outcome::Unsupported("expected remaining missing".to_string()),
            }
        }
        "trial" => {
            let (Some(equipped), Some(self_id), Some(quest_id)) = (
                jbool(inputs, "equipped"),
                ji(inputs, "selfId"),
                ji(inputs, "questId"),
            ) else {
                return Outcome::Unsupported(
                    "quest.item_rewards trial: missing equipped/selfId/questId".to_string(),
                );
            };
            let (Ok(self_id_i32), Ok(quest_id_i32)) = (i32::try_from(self_id), i32::try_from(quest_id)) else {
                return Outcome::Unsupported(
                    "quest.item_rewards trial: selfId/questId outside i32 range".to_string(),
                );
            };
            let trial_items = l2_quest_core::second_prof::meta(quest_id_i32)
                .map(|meta| meta.equipped_quest_items)
                .unwrap_or(&[]);
            let eligible = !equipped || trial_items.contains(&self_id_i32);
            match expected.get("eligible").and_then(Value::as_bool) {
                Some(exp) => cmp_b("eligible", exp, eligible, &mut diffs),
                None => return Outcome::Unsupported("expected eligible missing".to_string()),
            }
        }
        "capacity" => {
            let (Some(free_slots), Some(needed)) = (ji(inputs, "freeSlots"), ji(inputs, "needed")) else {
                return Outcome::Unsupported(
                    "quest.item_rewards capacity: missing freeSlots/needed".to_string(),
                );
            };
            if needed <= 0 || free_slots < 0 {
                return Outcome::Unsupported(format!(
                    "quest.item_rewards capacity: freeSlots={free_slots}, needed={needed} outside the slots-only pickup_capacity_refusal projection (needed > 0)"
                ));
            }
            let Ok(limit) = usize::try_from(free_slots) else {
                return Outcome::Unsupported(
                    "quest.item_rewards capacity: freeSlots does not fit usize".to_string(),
                );
            };
            // Slots-only projection over the existing pure pickup capacity check:
            // `needed` non-stackable incoming rows (one row per unit) against
            // `freeSlots`, zero load and no weight limit.
            let refusal = l2_items_core::paperdoll::pickup_capacity_refusal(
                0,
                0.0,
                limit,
                f64::NAN,
                false,
                false,
                0.0,
                needed,
            );
            let admits = refusal.is_none();
            match expected.get("admits").and_then(Value::as_bool) {
                Some(exp) => cmp_b("admits", exp, admits, &mut diffs),
                None => return Outcome::Unsupported("expected admits missing".to_string()),
            }
        }
        "give" => {
            let (Some(stackable), Some(amount)) = (jbool(inputs, "stackable"), ji(inputs, "amount")) else {
                return Outcome::Unsupported("quest.item_rewards give: missing stackable/amount".to_string());
            };
            let Some((rows, per_row, total)) =
                l2_quest_core::runtime_rules::expand_item_give_rows(stackable, amount)
            else {
                return Outcome::Unsupported("quest.item_rewards give: negative amount".to_string());
            };
            let actual = json!({ "rows": rows, "perRowAmount": per_row, "total": total });
            cmp_val("out", expected, &actual, &mut diffs);
        }
        "quest-drop" => {
            let Some(authored) = ji(inputs, "authored") else {
                return Outcome::Unsupported("quest.item_rewards quest-drop: missing authored".to_string());
            };
            let rate = l2_quest_core::runtime_rules::QUEST_DROP_RATE;
            let Some(obj_qty) =
                l2_quest_core::runtime_rules::quest_drop_objective_quantity(authored, rate)
            else {
                return Outcome::Unsupported("quest.item_rewards quest-drop: invalid authored".to_string());
            };
            let actual = json!({
                "authored": authored,
                "objectiveQuantity": obj_qty,
                "questDropRate": rate,
            });
            cmp_val("out", expected, &actual, &mut diffs);
        }
        other => {
            return Outcome::Unsupported(format!("quest.item_rewards: unsupported kind {other}"));
        }
    }
    finish(diffs)
}

fn member_eligible(member: &Value, npc_z: f64) -> bool {
    let alive = jbool(member, "alive").unwrap_or(false);
    let in_world = jbool(member, "inWorld").unwrap_or(false);
    let leaving = jbool(member, "leaving").unwrap_or(false);
    let is_bot = jbool(member, "isBot").unwrap_or(false);
    let distance = jf(member, "distance").unwrap_or(f64::INFINITY);
    let z = jf(member, "z").unwrap_or(0.0);
    alive
        && in_world
        && !leaving
        && !is_bot
        && distance <= PARTY_QUEST_RADIUS
        && (z - npc_z).abs() <= PARTY_QUEST_MAX_HEIGHT_DIFFERENCE
}

fn quest_kill_credit(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(kind) = js(inputs, "kind") else {
        return Outcome::Unsupported("kill_credit needs kind".to_string());
    };
    let mut diffs = Vec::new();
    match kind {
        "recipient" => {
            let owner_id = ji(inputs, "ownerId").unwrap_or(0) as u32;
            let npc_z = jf(inputs, "npcZ").unwrap_or(0.0);
            let killer = inputs.get("killer");
            let killer_id = killer.and_then(|k| ji(k, "id")).unwrap_or(0) as u32;
            let killer_dead = killer
                .map(|k| jbool(k, "dead").unwrap_or(false))
                .unwrap_or(false);
            let killer_leaving = killer
                .map(|k| jbool(k, "leaving").unwrap_or(false))
                .unwrap_or(false);
            let recipient: Option<u32> = if owner_id != 0 {
                if killer_id == owner_id && !killer_dead && !killer_leaving {
                    Some(owner_id)
                } else {
                    let participants = arr(inputs, "participants").cloned().unwrap_or_default();
                    let found = participants.iter().any(|p| {
                        (ji(p, "id").unwrap_or(0) as u32) == owner_id
                            && !jbool(p, "leaving").unwrap_or(false)
                            && (jf(p, "z").unwrap_or(0.0) - npc_z).abs()
                                <= PARTY_QUEST_MAX_HEIGHT_DIFFERENCE
                    });
                    if found {
                        Some(owner_id)
                    } else {
                        None
                    }
                }
            } else if killer_id != 0 && !killer_dead && !killer_leaving {
                Some(killer_id)
            } else {
                None
            };
            match expected.get("recipient") {
                Some(Value::Null) => {
                    if recipient.is_some() {
                        diffs.push(format!("recipient: expected null, actual {recipient:?}"));
                    }
                }
                Some(exp) => match recipient {
                    Some(actual) => cmp_i(
                        "recipient",
                        exp.as_i64().unwrap_or(-1),
                        i64::from(actual),
                        &mut diffs,
                    ),
                    None => diffs.push(format!("recipient: expected {exp}, actual null")),
                },
                None => return Outcome::Unsupported("expected recipient missing".to_string()),
            }
        }
        "member" => {
            let npc_z = jf(inputs, "npcZ").unwrap_or(0.0);
            let eligible = member_eligible(inputs, npc_z);
            match jbool(expected, "eligible") {
                Some(exp) => cmp_b("eligible", exp, eligible, &mut diffs),
                None => return Outcome::Unsupported("expected eligible missing".to_string()),
            }
        }
        "delivery" => {
            let npc_z = jf(inputs, "npcZ").unwrap_or(0.0);
            let quests = arr(inputs, "quests").cloned().unwrap_or_default();
            let members = arr(inputs, "members").cloned().unwrap_or_default();
            let mut rewarded_ids: Vec<i64> = Vec::new();
            let mut deliveries = Map::new();
            for member in &members {
                let id = ji(member, "id").unwrap_or(0);
                let eligible = member_eligible(member, npc_z);
                if !eligible {
                    deliveries.insert(id.to_string(), json!({"eligible": false, "quests": []}));
                    continue;
                }
                let exp = jf(member, "exp").unwrap_or(0.0);
                let sp = jf(member, "sp").unwrap_or(0.0);
                let rewarded = exp != 0.0 || sp != 0.0;
                if rewarded {
                    rewarded_ids.push(id);
                }
                let mut delivered: Vec<Value> = Vec::new();
                for quest in &quests {
                    let party_kill_credit = jbool(quest, "partyKillCredit").unwrap_or(false);
                    if !party_kill_credit || rewarded {
                        if let Some(qid) = js(quest, "id") {
                            delivered.push(json!(qid));
                        }
                    }
                }
                deliveries.insert(
                    id.to_string(),
                    json!({"eligible": true, "rewarded": rewarded, "quests": delivered}),
                );
            }
            match expected.get("rewardedIds") {
                Some(exp) => cmp_val("rewardedIds", exp, &json!(rewarded_ids), &mut diffs),
                None => return Outcome::Unsupported("expected rewardedIds missing".to_string()),
            }
            match expected.get("deliveries") {
                Some(exp) => cmp_val("deliveries", exp, &Value::Object(deliveries), &mut diffs),
                None => return Outcome::Unsupported("expected deliveries missing".to_string()),
            }
        }
        other => return Outcome::Unsupported(format!("unknown kill_credit kind {other}")),
    }
    finish(diffs)
}

fn quest_beginner_reward_policy(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(kind) = js(inputs, "kind") else {
        return Outcome::Unsupported("beginner_reward needs kind".to_string());
    };
    let policy = NewbiePolicy::parse(js(inputs, "policy").unwrap_or("strict"));
    let mut diffs = Vec::new();
    match kind {
        "policy" => {
            let Some(flag) = ji(inputs, "flag") else {
                return Outcome::Unsupported("policy needs flag".to_string());
            };
            let eligible = is_eligible(policy, flag as i32);
            match jbool(expected, "eligible") {
                Some(exp) => cmp_b("eligible", exp, eligible, &mut diffs),
                None => return Outcome::Unsupported("expected eligible missing".to_string()),
            }
        }
        "plan" => {
            let (Some(flag), Some(received), Some(threshold), Some(mage)) = (
                ji(inputs, "flag"),
                ji(inputs, "received"),
                ji(inputs, "threshold"),
                jbool(inputs, "mage"),
            ) else {
                return Outcome::Unsupported("plan needs flag/received/threshold/mage".to_string());
            };
            let spec = BeginnerRewardSpec {
                threshold: threshold as i32,
                soulshots: 1,
                spiritshots: 1,
                orc_uses_soulshots: false,
                receipt_key: None,
            };
            let class_id = if mage { 10 } else { 0 };
            let actual = beginner_plan(policy, flag as i32, 0, class_id, received as i32, &spec);
            match expected.get("plan") {
                Some(Value::Null) => {
                    if let Some(grant) = actual {
                        diffs.push(format!(
                            "plan: expected null, actual itemId {} received {}",
                            grant.item_id, grant.received
                        ));
                    }
                }
                Some(exp_plan) => match actual {
                    Some(grant) => {
                        let actual_json = json!({
                            "itemId": grant.item_id,
                            "amount": grant.amount,
                            "received": grant.received,
                        });
                        cmp_val("plan", exp_plan, &actual_json, &mut diffs);
                    }
                    None => diffs.push(format!("plan: expected {exp_plan}, actual null")),
                },
                None => return Outcome::Unsupported("expected plan missing".to_string()),
            }
        }
        "flag" => {
            let existing = ji(inputs, "existingCount").unwrap_or(0);
            let flag = flag_for_new_character(policy, existing);
            match ji(expected, "flag") {
                Some(exp) => cmp_i("flag", exp, i64::from(flag), &mut diffs),
                None => return Outcome::Unsupported("expected flag missing".to_string()),
            }
        }
        other => return Outcome::Unsupported(format!("unknown beginner_reward kind {other}")),
    }
    finish(diffs)
}

fn quest_clan_sp_reward(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    if inputs.get("source").is_some() {
        let mut diffs = Vec::new();
        match ji(expected, "q501AllianceSpReward") {
            Some(exp) => cmp_i(
                "q501AllianceSpReward",
                exp,
                i64::from(ALLIANCE_SP_REWARD),
                &mut diffs,
            ),
            None => diffs.push("q501AllianceSpReward: missing expected int".into()),
        }
        match ji(expected, "q503AmbitionSpReward") {
            Some(exp) => cmp_i(
                "q503AmbitionSpReward",
                exp,
                i64::from(AMBITION_SP_REWARD),
                &mut diffs,
            ),
            None => diffs.push("q503AmbitionSpReward: missing expected int".into()),
        }
        match expected.get("q501AppliesTo").and_then(Value::as_str) {
            Some(exp) if exp == ALLIANCE_SP_ROUNDING.as_str() => {}
            Some(exp) => diffs.push(format!(
                "q501AppliesTo: expected {exp}, actual {}",
                ALLIANCE_SP_ROUNDING.as_str()
            )),
            None => diffs.push("q501AppliesTo: missing expected string".into()),
        }
        match expected.get("q503AppliesTo").and_then(Value::as_str) {
            Some(exp) if exp == AMBITION_SP_ROUNDING.as_str() => {}
            Some(exp) => diffs.push(format!(
                "q503AppliesTo: expected {exp}, actual {}",
                AMBITION_SP_ROUNDING.as_str()
            )),
            None => diffs.push("q503AppliesTo: missing expected string".into()),
        }
        match ji(expected, "expAwarded") {
            Some(exp) => cmp_i("expAwarded", exp, CLAN_QUEST_EXP_REWARD, &mut diffs),
            None => diffs.push("expAwarded: missing expected int".into()),
        }
        if let Some(obj) = expected.as_object() {
            for k in obj.keys() {
                if !matches!(
                    k.as_str(),
                    "q501AllianceSpReward"
                        | "q503AmbitionSpReward"
                        | "q501AppliesTo"
                        | "q503AppliesTo"
                        | "expAwarded"
                ) {
                    diffs.push(format!("{k}: unexpected key in expected"));
                }
            }
        }
        return finish(diffs);
    }
    let Some(quest_id) = ji(inputs, "questId") else {
        return Outcome::Unsupported("clan_sp_reward needs questId".to_string());
    };
    let (Some(rate), Some(sp_before)) = (jf(inputs, "questSpRate"), ji(inputs, "spBefore")) else {
        return Outcome::Unsupported("clan_sp_reward needs questSpRate/spBefore".to_string());
    };
    let Some(outcome) = evaluate_clan_sp_reward(quest_id, rate, sp_before) else {
        return match quest_id {
            501 | 503 => {
                Outcome::Unsupported("clan_sp_reward: non-finite or out-of-range SP reward".to_string())
            }
            other => Outcome::Unsupported(format!("unknown clan SP quest {other}")),
        };
    };
    let reward = outcome.reward;
    let sp_after = outcome.sp_after;
    let mut diffs = Vec::new();
    match ji(expected, "reward") {
        Some(exp) => cmp_i("reward", exp, reward, &mut diffs),
        None => return Outcome::Unsupported("expected reward missing".to_string()),
    }
    match ji(expected, "spAfter") {
        Some(exp) => cmp_i("spAfter", exp, sp_after, &mut diffs),
        None => return Outcome::Unsupported("expected spAfter missing".to_string()),
    }
    match ji(expected, "expGranted") {
        Some(exp) => cmp_i("expGranted", exp, outcome.exp_granted, &mut diffs),
        None => return Outcome::Unsupported("expected expGranted missing".to_string()),
    }
    match jbool(expected, "expMulApplied") {
        Some(exp) => cmp_b("expMulApplied", exp, outcome.exp_mul_applied, &mut diffs),
        None => return Outcome::Unsupported("expected expMulApplied missing".to_string()),
    }
    for echo in ["takes", "gives"] {
        if let Some(exp_echo) = expected.get(echo) {
            match inputs.get(echo) {
                Some(actual) => cmp_val(echo, exp_echo, actual, &mut diffs),
                None => diffs.push(format!("{echo}: expected {exp_echo}, actual missing")),
            }
        }
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// resurrect.*
// ---------------------------------------------------------------------------

fn resurrect_restore_percent(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(base_power), Some(caster_wit)) = (jf(inputs, "basePower"), ji(inputs, "casterWit"))
    else {
        return Outcome::Unsupported("restore_percent needs basePower/casterWit".to_string());
    };
    let actual = calc_resurrect_restore_pct(base_power, caster_wit as i32);
    let mut diffs = Vec::new();
    match jf(expected, "restorePercent") {
        Some(exp) => cmp_f("restorePercent", exp, actual, &mut diffs),
        None => return Outcome::Unsupported("expected restorePercent missing".to_string()),
    }
    finish(diffs)
}

fn resurrect_skill_recovery(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(skill_id), Some(skill_level), Some(caster_wit)) = (
        ji(inputs, "skillId"),
        ji(inputs, "skillLevel"),
        ji(inputs, "casterWit"),
    ) else {
        return Outcome::Unsupported(
            "skill_recovery needs skillId/skillLevel/casterWit".to_string(),
        );
    };
    let Some(base) = resurrect_base_power(skill_id as u32, skill_level.max(0) as u32) else {
        return Outcome::Unsupported(format!(
            "no resurrection base power for skill {skill_id} level {skill_level}"
        ));
    };
    let Some(recovery) = c4_resurrect_recovery_percent(
        skill_id as u32,
        skill_level.max(0) as u32,
        caster_wit as i32,
    ) else {
        return Outcome::Unsupported("c4_resurrect_recovery_percent returned None".to_string());
    };
    let wit_scoped = resurrect_skill_uses_wit(skill_id as u32);
    let mut diffs = Vec::new();
    for (key, actual) in [("basePower", base), ("recoveryPercent", recovery)] {
        match jf(expected, key) {
            Some(exp) => cmp_f(key, exp, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    match jbool(expected, "witScoped") {
        Some(exp) => cmp_b("witScoped", exp, wit_scoped, &mut diffs),
        None => return Outcome::Unsupported("expected witScoped missing".to_string()),
    }
    match ji(expected, "casterWit") {
        Some(exp) => cmp_i("casterWit", exp, caster_wit, &mut diffs),
        None => return Outcome::Unsupported("expected casterWit missing".to_string()),
    }
    finish(diffs)
}

fn parses_mass_caster(v: &Value) -> Option<MassResurrectCaster> {
    let ally_id = v.get("allyId").and_then(as_i64).unwrap_or(0);
    let party_id = v.get("partyId").and_then(as_i64).unwrap_or(0);
    if v.get("allyId").is_none() && v.get("partyId").is_none() {
        return None;
    }
    Some(MassResurrectCaster {
        id: v.get("id").and_then(as_i64)? as u32,
        clan_id: v.get("clanId").and_then(as_i64)?,
        ally_id,
        party_id,
        x: v.get("x").and_then(as_f64)?,
        y: v.get("y").and_then(as_f64)?,
    })
}

fn parses_mass_candidate(v: &Value) -> Option<MassResurrectCandidate> {
    let ally_id = v.get("allyId").and_then(as_i64).unwrap_or(0);
    let party_id = v.get("partyId").and_then(as_i64).unwrap_or(0);
    if v.get("allyId").is_none() && v.get("partyId").is_none() {
        return None;
    }
    Some(MassResurrectCandidate {
        id: v.get("id").and_then(as_i64)? as u32,
        clan_id: v.get("clanId").and_then(as_i64)?,
        ally_id,
        party_id,
        dead: v.get("dead").and_then(Value::as_bool).unwrap_or(false),
        x: v.get("x").and_then(as_f64)?,
        y: v.get("y").and_then(as_f64)?,
    })
}

fn resurrect_mass(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(caster_v) = inputs.get("caster") else {
        return Outcome::Unsupported("mass needs caster".to_string());
    };
    let Some(caster) = parses_mass_caster(caster_v) else {
        return Outcome::Unsupported("unsupported caster shape".to_string());
    };
    let Some(candidates_v) = arr(inputs, "candidates") else {
        return Outcome::Unsupported("mass needs candidates".to_string());
    };
    let candidates: Vec<MassResurrectCandidate> = candidates_v
        .iter()
        .filter_map(parses_mass_candidate)
        .collect();
    if candidates.len() != candidates_v.len() {
        return Outcome::Unsupported("unsupported candidate shape".to_string());
    }
    let radius = jf(inputs, "radius").unwrap_or(0.0);
    let targets = mass_resurrect_targets(caster, &candidates, radius);
    let mut diffs = Vec::new();
    if expected.get("targets").is_some() {
        match expected.get("targets") {
            Some(exp) => cmp_val("targets", exp, &json!(targets), &mut diffs),
            None => return Outcome::Unsupported("expected targets missing".to_string()),
        }
        return finish(diffs);
    }
    // Restoration shape.
    let (Some(skill_id), Some(skill_level), Some(caster_wit)) = (
        ji(inputs, "skillId"),
        ji(inputs, "skillLevel"),
        ji(inputs, "casterWit"),
    ) else {
        return Outcome::Unsupported("mass restore needs skillId/skillLevel/casterWit".to_string());
    };
    let Some(recovery) = c4_resurrect_recovery_percent(
        skill_id as u32,
        skill_level.max(0) as u32,
        caster_wit as i32,
    ) else {
        return Outcome::Unsupported("mass recovery returned None".to_string());
    };
    let Some(table) = table_for_id("c4") else {
        return Outcome::Unsupported("c4 experience table unavailable".to_string());
    };
    match expected.get("selectedTargets") {
        Some(exp) => cmp_val("selectedTargets", exp, &json!(targets), &mut diffs),
        None => return Outcome::Unsupported("expected selectedTargets missing".to_string()),
    }
    let unselected: Vec<u32> = candidates
        .iter()
        .filter(|cand| !targets.contains(&cand.id))
        .map(|cand| cand.id)
        .fold(Vec::new(), |mut acc, id| {
            if !acc.contains(&id) {
                acc.push(id);
            }
            acc
        });
    match expected.get("unselectedTargetIds") {
        Some(exp) => cmp_val("unselectedTargetIds", exp, &json!(unselected), &mut diffs),
        None => return Outcome::Unsupported("expected unselectedTargetIds missing".to_string()),
    }
    match jf(expected, "recoveryPercent") {
        Some(exp) => cmp_f("recoveryPercent", exp, recovery, &mut diffs),
        None => return Outcome::Unsupported("expected recoveryPercent missing".to_string()),
    }
    let Some(exp_per_target) = expected.get("perTarget").and_then(Value::as_array) else {
        return Outcome::Unsupported("expected perTarget missing".to_string());
    };
    let mut actual_per_target: Vec<Value> = Vec::new();
    for exp_entry in exp_per_target {
        let Some(id) = exp_entry.get("id").and_then(as_i64) else {
            return Outcome::Unsupported("perTarget entry id missing".to_string());
        };
        let Some(raw_cand) = candidates_v
            .iter()
            .find(|c| c.get("id").and_then(as_i64) == Some(id))
        else {
            return Outcome::Unsupported(format!("perTarget candidate {id} not found"));
        };
        let (Some(exp_lost), Some(exp_before), Some(current_exp), Some(cand_level)) = (
            ji(raw_cand, "expLost"),
            ji(raw_cand, "expBeforeDeath"),
            ji(raw_cand, "currentExp"),
            ji(raw_cand, "level"),
        ) else {
            return Outcome::Unsupported(format!("perTarget candidate {id} exp fields missing"));
        };
        let restoration = death_restoration(exp_lost, exp_before, current_exp, recovery);
        let level = level_for_experience(
            restoration.total_exp.max(0) as u64,
            cand_level.max(1) as u32,
            78,
            &table,
        );
        actual_per_target.push(json!({
            "id": id,
            "creditedExp": restoration.credited_exp,
            "restoredExp": restoration.restored_exp,
            "totalExp": restoration.total_exp,
            "level": level,
        }));
    }
    cmp_val(
        "perTarget",
        &Value::Array(exp_per_target.clone()),
        &Value::Array(actual_per_target),
        &mut diffs,
    );
    finish(diffs)
}

fn resurrect_pet(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(skill_id), Some(npc_id), Some(exp), Some(lost_exp)) = (
        ji(inputs, "skillId"),
        ji(inputs, "npcId"),
        ji(inputs, "exp"),
        ji(inputs, "lostExp"),
    ) else {
        return Outcome::Unsupported("pet needs skillId/npcId/exp/lostExp".to_string());
    };
    if skill_id != 2179 {
        return Outcome::Unsupported(format!("unsupported pet resurrection skill {skill_id}"));
    }
    let recovery_raw = if let Some(r) = parse_f64_loose(inputs.get("recoveryPercent")) {
        r
    } else if let (Some(power), Some(caster_wit)) = (jf(inputs, "power"), ji(inputs, "casterWit")) {
        pet_resurrect_recovery_percent(power, caster_wit as i32)
    } else {
        return Outcome::Unsupported("pet needs recoveryPercent or power+casterWit".to_string());
    };
    let clamped_recovery = clamp_pet_recovery_percent(recovery_raw);
    let restored = pet_revive_restored_exp(lost_exp, recovery_raw);
    let exp_after = exp + restored;
    let Some(pets) = read_repo_json("data/Pets/c4-stats.json") else {
        return Outcome::Unsupported("cannot read data/Pets/c4-stats.json".to_string());
    };
    let Some(rows) = pets.get("rows").and_then(Value::as_array) else {
        return Outcome::Unsupported("pet stats rows missing".to_string());
    };
    let mut level: i64 = 1;
    for row in rows {
        if row.get("npcId").and_then(as_i64) != Some(npc_id) {
            continue;
        }
        let Some(row_level) = row.get("level").and_then(as_i64) else {
            continue;
        };
        let Some(row_exp) = row.get("exp").and_then(as_i64) else {
            continue;
        };
        if row_exp <= exp_after && row_level > level {
            level = row_level;
        }
    }
    let mut diffs = Vec::new();
    for (key, actual) in [
        ("recoveryPercent", clamped_recovery),
        ("restoredExp", restored as f64),
        ("expAfter", exp_after as f64),
        ("level", level as f64),
    ] {
        match jf(expected, key) {
            Some(exp_val) => cmp_f(key, exp_val, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    finish(diffs)
}

fn resurrect_death_restoration(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(exp_lost), Some(exp_before), Some(current_exp), Some(level), Some(cap_level)) = (
        ji(inputs, "expLost"),
        ji(inputs, "expBeforeDeath"),
        ji(inputs, "currentExp"),
        ji(inputs, "level"),
        ji(inputs, "capLevel"),
    ) else {
        return Outcome::Unsupported(
            "death_restoration needs expLost/expBeforeDeath/currentExp/level/capLevel".to_string(),
        );
    };
    let Some(restore_percent_raw) = parse_f64_loose(inputs.get("restorePercent")) else {
        return Outcome::Unsupported("death_restoration needs restorePercent".to_string());
    };
    let Some(table) = table_for_id("c4") else {
        return Outcome::Unsupported("c4 experience table unavailable".to_string());
    };
    let restoration = death_restoration(exp_lost, exp_before, current_exp, restore_percent_raw);
    let actual_level = level_for_experience(
        restoration.total_exp.max(0) as u64,
        level.max(1) as u32,
        cap_level.max(1) as u32,
        &table,
    );
    let mut diffs = Vec::new();
    match jf(expected, "restorePercent") {
        Some(exp) => cmp_f(
            "restorePercent",
            exp,
            restoration.restore_percent,
            &mut diffs,
        ),
        None => return Outcome::Unsupported("expected restorePercent missing".to_string()),
    }
    match ji(expected, "creditedExp") {
        Some(exp) => cmp_i("creditedExp", exp, restoration.credited_exp, &mut diffs),
        None => return Outcome::Unsupported("expected creditedExp missing".to_string()),
    }
    match ji(expected, "restoredExp") {
        Some(exp) => cmp_i("restoredExp", exp, restoration.restored_exp, &mut diffs),
        None => return Outcome::Unsupported("expected restoredExp missing".to_string()),
    }
    match ji(expected, "totalExp") {
        Some(exp) => cmp_i("totalExp", exp, restoration.total_exp, &mut diffs),
        None => return Outcome::Unsupported("expected totalExp missing".to_string()),
    }
    match ji(expected, "level") {
        Some(exp) => cmp_i("level", exp, i64::from(actual_level), &mut diffs),
        None => return Outcome::Unsupported("expected level missing".to_string()),
    }
    finish(diffs)
}

fn resurrect_entitlement_lifecycle(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(initial_exp), Some(initial_level)) =
        (ji(inputs, "initialExp"), ji(inputs, "initialLevel"))
    else {
        return Outcome::Unsupported(
            "entitlement_lifecycle needs initialExp/initialLevel".to_string(),
        );
    };
    let Some(events) = arr(inputs, "events") else {
        return Outcome::Unsupported("entitlement_lifecycle needs events".to_string());
    };
    let Some(table) = table_for_id("c4") else {
        return Outcome::Unsupported("c4 experience table unavailable".to_string());
    };
    let mut exp = initial_exp;
    let mut entitlement: Option<DeathEntitlement> = None;
    let mut last_duplicate = false;
    let mut deaths: i64 = 0;
    let mut clears: i64 = 0;
    let mut restores: i64 = 0;
    let mut restored_total: i64 = 0;
    let mut resolution: Option<String> = None;
    for event in events {
        last_duplicate = false;
        let Some(etype) = js(event, "type") else {
            return Outcome::Unsupported("event type missing".to_string());
        };
        match etype {
            "death" => {
                let eligible = jbool(event, "eligible").unwrap_or(false);
                if !eligible {
                    if let Some(mut ent) = entitlement.take() {
                        if ent.clear() {
                            clears += 1;
                        }
                    }
                    resolution = Some(js(event, "reason").unwrap_or("").to_string());
                } else {
                    let before = ji(event, "expBeforeDeath").unwrap_or(exp);
                    let lost = ji(event, "expLost").unwrap_or(0);
                    let duplicate = entitlement
                        .as_ref()
                        .map(|ent| ent.is_duplicate(exp))
                        .unwrap_or(false);
                    if duplicate {
                        last_duplicate = true;
                    } else {
                        let ent = DeathEntitlement::pending(before, lost);
                        exp = ent.exp_after_death;
                        entitlement = Some(ent);
                        deaths += 1;
                        resolution = Some(String::new());
                    }
                }
            }
            "resurrect" => {
                let pct = parse_f64_loose(event.get("restorePercent")).unwrap_or(0.0);
                let restored = entitlement.as_mut().and_then(|ent| ent.restore(exp, pct));
                if let Some(r) = restored {
                    exp = r.total_exp;
                    restored_total += r.restored_exp;
                    restores += 1;
                    resolution = Some("resurrection".to_string());
                    entitlement = None;
                }
            }
            "restart" | "invalidate" => {
                let reason = js(event, "reason").unwrap_or("").to_string();
                if let Some(mut ent) = entitlement.take() {
                    if ent.clear() {
                        clears += 1;
                    }
                }
                resolution = Some(reason);
            }
            "relogin" => {}
            other => {
                return Outcome::Unsupported(format!("unknown lifecycle event {other}"));
            }
        }
    }
    let pending = entitlement.is_some();
    let level = level_for_experience(exp.max(0) as u64, initial_level.max(1) as u32, 78, &table);
    let mut diffs = Vec::new();
    match jbool(expected, "pending") {
        Some(exp_p) => cmp_b("pending", exp_p, pending, &mut diffs),
        None => return Outcome::Unsupported("expected pending missing".to_string()),
    }
    match expected.get("exp") {
        Some(exp_v) => match exp_v.as_i64() {
            Some(exp_i) => cmp_i("exp", exp_i, exp, &mut diffs),
            None => diffs.push(format!("exp: expected {exp_v}, actual {exp}")),
        },
        None => return Outcome::Unsupported("expected exp missing".to_string()),
    }
    match ji(expected, "level") {
        Some(exp_l) => cmp_i("level", exp_l, i64::from(level), &mut diffs),
        None => return Outcome::Unsupported("expected level missing".to_string()),
    }
    for (key, actual) in [
        ("restoredExp", restored_total),
        ("restores", restores),
        ("clears", clears),
        ("deaths", deaths),
    ] {
        match ji(expected, key) {
            Some(exp_val) => cmp_i(key, exp_val, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    match jbool(expected, "lastDuplicate") {
        Some(exp_b) => cmp_b("lastDuplicate", exp_b, last_duplicate, &mut diffs),
        None => return Outcome::Unsupported("expected lastDuplicate missing".to_string()),
    }
    check_opt_str(
        "resolutionReason",
        expected,
        "resolutionReason",
        resolution.as_deref(),
        &mut diffs,
    );
    finish(diffs)
}

// ---------------------------------------------------------------------------
// progression.*
// ---------------------------------------------------------------------------

fn progression_max_level(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let max_raw = inputs.get("maxLevel").and_then(as_f64);
    let Some(max_raw) = max_raw else {
        return Outcome::Unsupported("max_level needs maxLevel".to_string());
    };
    let mut diffs = Vec::new();
    let valid = max_raw.is_finite() && max_raw.fract() == 0.0 && max_raw >= 1.0 && max_raw <= 78.0;
    if !valid {
        let error = if !(max_raw.is_finite() && max_raw.fract() == 0.0 && max_raw >= 1.0) {
            "max_level_not_positive_integer"
        } else {
            "max_level_exceeds_c4_cap"
        };
        match expected.get("valid") {
            Some(Value::Bool(false)) => match js(expected, "error") {
                Some(exp) => cmp_s("error", exp, error, &mut diffs),
                None => return Outcome::Unsupported("expected error missing".to_string()),
            },
            Some(exp) => diffs.push(format!("valid: expected {exp}, actual false ({error})")),
            None => return Outcome::Unsupported("expected valid missing".to_string()),
        }
        return finish(diffs);
    }
    let max_level = max_raw as u32;
    let content_cap = match inputs.get("contentCap") {
        None | Some(Value::Null) => max_level,
        Some(cap_v) => {
            let Some(cap_raw) = cap_v.as_f64() else {
                return Outcome::Unsupported("contentCap not numeric".to_string());
            };
            if !(cap_raw.is_finite() && cap_raw.fract() == 0.0 && cap_raw >= 1.0) {
                match expected.get("valid") {
                    Some(Value::Bool(false)) => match js(expected, "error") {
                        Some(exp) => {
                            cmp_s("error", exp, "content_cap_not_positive_integer", &mut diffs)
                        }
                        None => return Outcome::Unsupported("expected error missing".to_string()),
                    },
                    _ => diffs.push(
                        "valid: expected true, actual false (content_cap_not_positive_integer)"
                            .to_string(),
                    ),
                }
                return finish(diffs);
            }
            if cap_raw > max_raw {
                match expected.get("valid") {
                    Some(Value::Bool(false)) => match js(expected, "error") {
                        Some(exp) => {
                            cmp_s("error", exp, "content_cap_exceeds_max_level", &mut diffs)
                        }
                        None => return Outcome::Unsupported("expected error missing".to_string()),
                    },
                    _ => diffs.push(
                        "valid: expected true, actual false (content_cap_exceeds_max_level)"
                            .to_string(),
                    ),
                }
                return finish(diffs);
            }
            cap_raw as u32
        }
    };
    let Some(table) = table_for_id("c4") else {
        return Outcome::Unsupported("c4 experience table unavailable".to_string());
    };
    let effective_cap = effective_level_cap(max_level, content_cap);
    let Some(max_allowed) = maximum_allowed_experience(effective_cap, &table) else {
        return Outcome::Unsupported("max allowed exp unavailable".to_string());
    };
    let level_start = table
        .get((effective_cap - 1) as usize)
        .copied()
        .unwrap_or(0);
    let level_raw = jf(inputs, "level").unwrap_or(1.0);
    let clamped_level = if level_raw < 1.0 {
        1
    } else if level_raw > effective_cap as f64 {
        effective_cap
    } else {
        clamp_level(level_raw as u32, effective_cap)
    };
    match jbool(expected, "valid") {
        Some(exp) => cmp_b("valid", exp, true, &mut diffs),
        None => return Outcome::Unsupported("expected valid missing".to_string()),
    }
    for (key, actual) in [
        ("maxLevel", i64::from(max_level)),
        ("contentCap", i64::from(content_cap)),
        ("effectiveCap", i64::from(effective_cap)),
    ] {
        match ji(expected, key) {
            Some(exp) => cmp_i(key, exp, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    for (key, actual) in [
        ("maxAllowedExp", max_allowed as i64),
        ("levelStartExp", level_start as i64),
        ("clampedLevel", i64::from(clamped_level)),
    ] {
        match ji(expected, key) {
            Some(exp) => cmp_i(key, exp, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    finish(diffs)
}

fn progression_exp_cap_award(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(current) = js_nonneg_u64(inputs.get("currentExp")) else {
        return Outcome::Unsupported("bad currentExp".to_string());
    };
    let Some(requested) = js_nonneg_u64(inputs.get("requestedExp")) else {
        return Outcome::Unsupported("bad requestedExp".to_string());
    };
    let Some(cap_level) = ji(inputs, "capLevel") else {
        return Outcome::Unsupported("exp_cap_award needs capLevel".to_string());
    };
    let Some(table) = table_for_id("c4") else {
        return Outcome::Unsupported("c4 experience table unavailable".to_string());
    };
    let Some(max_allowed) = maximum_allowed_experience(cap_level.max(1) as u32, &table) else {
        return Outcome::Unsupported("max allowed exp unavailable".to_string());
    };
    let award = apply_exp_award(current, requested, max_allowed);
    let mut diffs = Vec::new();
    for (key, actual) in [
        ("requested", award.requested as i64),
        ("accepted", award.accepted as i64),
        ("discarded", award.discarded as i64),
        ("totalExp", award.total_exp as i64),
        ("maxAllowedExp", max_allowed as i64),
    ] {
        match ji(expected, key) {
            Some(exp) => cmp_i(key, exp, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    finish(diffs)
}

fn progression_level_resolution(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(table_id) = js(inputs, "tableId") else {
        return Outcome::Unsupported("level_resolution needs tableId".to_string());
    };
    let Some(table) = table_for_id(table_id) else {
        return Outcome::Unsupported(format!("no table for tableId {table_id}"));
    };
    let Some(total_signed) = js_signed_i64(inputs.get("totalExp")) else {
        return Outcome::Unsupported("bad totalExp".to_string());
    };
    let total = total_signed.max(0) as u64;
    let fallback = ji(inputs, "fallback").unwrap_or(1).max(0) as u32;
    let cap_level = ji(inputs, "capLevel").unwrap_or(78).max(1) as u32;
    let Some(max_allowed) = maximum_allowed_experience(cap_level, &table) else {
        return Outcome::Unsupported("max allowed exp unavailable".to_string());
    };
    let clamped = clamp_total_experience(total, max_allowed);
    let level = level_for_experience(total, fallback, cap_level, &table);
    let mut diffs = Vec::new();
    match ji(expected, "level") {
        Some(exp) => cmp_i("level", exp, i64::from(level), &mut diffs),
        None => return Outcome::Unsupported("expected level missing".to_string()),
    }
    match ji(expected, "clampedExp") {
        Some(exp) => cmp_i("clampedExp", exp, clamped as i64, &mut diffs),
        None => return Outcome::Unsupported("expected clampedExp missing".to_string()),
    }
    match ji(expected, "maxAllowedExp") {
        Some(exp) => cmp_i("maxAllowedExp", exp, max_allowed as i64, &mut diffs),
        None => return Outcome::Unsupported("expected maxAllowedExp missing".to_string()),
    }
    finish(diffs)
}

fn progression_overcap_policy(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(path) = js(inputs, "path") else {
        return Outcome::Unsupported("overcap_policy needs path".to_string());
    };
    let Some(table_id) = js(inputs, "tableId") else {
        return Outcome::Unsupported("overcap_policy needs tableId".to_string());
    };
    let Some(table) = table_for_id(table_id) else {
        return Outcome::Unsupported(format!("no table for tableId {table_id}"));
    };
    let Some(current) = js_nonneg_u64(inputs.get("currentExp")) else {
        return Outcome::Unsupported("bad currentExp".to_string());
    };
    let Some(requested) = js_nonneg_u64(inputs.get("requestedExp")) else {
        return Outcome::Unsupported("bad requestedExp".to_string());
    };
    let (Some(current_level), Some(cap_level)) =
        (ji(inputs, "currentLevel"), ji(inputs, "capLevel"))
    else {
        return Outcome::Unsupported("overcap_policy needs currentLevel/capLevel".to_string());
    };
    let Some(max_allowed) = maximum_allowed_experience(cap_level.max(1) as u32, &table) else {
        return Outcome::Unsupported("max allowed exp unavailable".to_string());
    };
    let award = apply_exp_award(current, requested, max_allowed);
    let resolved_level = level_for_experience(
        award.total_exp,
        current_level.max(1) as u32,
        cap_level.max(1) as u32,
        &table,
    );
    let level = match path {
        "kill" => resolved_level,
        "quest" => resolved_level.max(current_level.max(1) as u32),
        other => return Outcome::Unsupported(format!("unknown overcap path {other}")),
    };
    let mut diffs = Vec::new();
    for (key, actual) in [
        ("totalExp", award.total_exp as i64),
        ("level", i64::from(level)),
        ("acceptedExp", award.accepted as i64),
        ("discardedExp", award.discarded as i64),
    ] {
        match ji(expected, key) {
            Some(exp) => cmp_i(key, exp, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    finish(diffs)
}

struct SkillTreeData {
    trees: std::collections::BTreeMap<i64, Vec<(i32, Vec<(i32, i32)>)>>,
    defined_levels: std::collections::BTreeMap<i32, Vec<i32>>,
    distinct_skill_ids: usize,
    total_entries: usize,
    missing_defs: Vec<i32>,
}

fn load_skill_tree_data() -> Result<&'static SkillTreeData, &'static str> {
    static CACHE: std::sync::OnceLock<Result<SkillTreeData, &'static str>> =
        std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| {
            let root = repo_roots()
                .into_iter()
                .find(|r| r.join("data/Skills/Tree/tree.json").exists())
                .ok_or("data/Skills/Tree/tree.json not found")?;
            let read = |rel: &str| -> Result<Value, &'static str> {
                let text = fs::read_to_string(root.join(rel))
                    .map_err(|_| "failed to read skill tree data file")?;
                serde_json::from_str(&text).map_err(|_| "failed to parse skill tree JSON")
            };
            let active = read("data/Skills/Active/active.json")?;
            let passive = read("data/Skills/Passive/passive.json")?;
            let switch_val = read("data/Skills/Switch/switch.json")?;
            let tree_val = read("data/Skills/Tree/tree.json")?;
            let mut defined_levels = std::collections::BTreeMap::new();
            for arr in [
                active.as_array().ok_or("active.json not array")?,
                passive.as_array().ok_or("passive.json not array")?,
                switch_val.as_array().ok_or("switch.json not array")?,
            ] {
                for row in arr {
                    let sid = row
                        .get("selfId")
                        .and_then(as_i64)
                        .and_then(|n| i32::try_from(n).ok())
                        .ok_or("skill def missing selfId")?;
                    let lvs: Vec<i32> = row
                        .get("levels")
                        .and_then(Value::as_array)
                        .ok_or("skill def missing levels")?
                        .iter()
                        .map(|e| {
                            e.get("level")
                                .and_then(as_i64)
                                .and_then(|n| i32::try_from(n).ok())
                                .ok_or("skill def level missing level")
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    // First-wins matches refResolveSkillLevel / JS DataCache.
                    defined_levels.entry(sid).or_insert(lvs);
                }
            }
            let tree_arr = tree_val.as_array().ok_or("tree.json not array")?;
            let mut trees = std::collections::BTreeMap::new();
            let mut distinct = std::collections::BTreeSet::new();
            let mut total_entries = 0usize;
            for v in tree_arr {
                let class_id = v
                    .get("classId")
                    .and_then(as_i64)
                    .ok_or("tree class missing classId")?;
                let skills_arr = v
                    .get("skills")
                    .and_then(Value::as_array)
                    .ok_or("tree class missing skills array")?;
                let mut entries = Vec::with_capacity(skills_arr.len());
                for e in skills_arr {
                    let sid = e
                        .get("selfId")
                        .and_then(as_i64)
                        .and_then(|n| i32::try_from(n).ok())
                        .ok_or("tree entry missing selfId")?;
                    let lv_arr = e
                        .get("levels")
                        .and_then(Value::as_array)
                        .ok_or("tree entry missing levels")?;
                    let mut levels = Vec::with_capacity(lv_arr.len());
                    for lv in lv_arr {
                        let plv = lv
                            .get("pLevel")
                            .and_then(as_i64)
                            .and_then(|n| i32::try_from(n).ok())
                            .ok_or("tree level missing pLevel")?;
                        let slv = lv
                            .get("level")
                            .and_then(as_i64)
                            .and_then(|n| i32::try_from(n).ok())
                            .ok_or("tree level missing level")?;
                        levels.push((plv, slv));
                    }
                    distinct.insert(sid);
                    total_entries += 1;
                    entries.push((sid, levels));
                }
                trees.insert(class_id, entries);
            }
            let missing_defs: Vec<i32> = distinct
                .iter()
                .copied()
                .filter(|sid| !defined_levels.contains_key(sid))
                .collect();
            Ok(SkillTreeData {
                trees,
                defined_levels,
                distinct_skill_ids: distinct.len(),
                total_entries,
                missing_defs,
            })
        })
        .as_ref()
        .map_err(|e| *e)
}

fn eval_tree_skill(
    data: &SkillTreeData,
    class_id: i64,
    target_level: i32,
    skill_id: i32,
) -> Option<(i32, i32, i32)> {
    let entries = data.trees.get(&class_id)?;
    let (_, levels) = entries.iter().find(|(sid, _)| *sid == skill_id)?;
    let (p_level, requested) =
        l2_skills_core::lifecycle::select_tree_skill_level(levels, target_level)?;
    let lvs = data.defined_levels.get(&skill_id)?;
    // Exact parity with SkillDef::resolve_level: max { lv in levels | lv <= requested }.
    let resolved = lvs.iter().copied().filter(|&lv| lv <= requested).max()?;
    Some((p_level, requested, resolved))
}

fn eval_tree_award_count(data: &SkillTreeData, class_id: i64, target_level: i32) -> usize {
    let Some(entries) = data.trees.get(&class_id) else {
        return 0;
    };
    entries
        .iter()
        .filter(|(sid, _)| eval_tree_skill(data, class_id, target_level, *sid).is_some())
        .count()
}

fn progression_level_up_skills(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("progression.level_up_skills: missing inputs/expected".into());
    };
    let data = match load_skill_tree_data() {
        Ok(d) => d,
        Err(e) => return Outcome::Unsupported(format!("progression.level_up_skills: {e}")),
    };
    let mut diffs = Vec::new();
    if inputs.get("source").and_then(Value::as_str) == Some("data/Skills/Tree/tree.json") {
        if let Some(c) = ji(expected, "classes") {
            cmp_i("classes", c, data.trees.len() as i64, &mut diffs);
        }
        if let Some(d) = ji(expected, "distinctSkillIds") {
            cmp_i("distinctSkillIds", d, data.distinct_skill_ids as i64, &mut diffs);
        }
        if let Some(e) = ji(expected, "entries") {
            cmp_i("entries", e, data.total_entries as i64, &mut diffs);
        }
        if let Some(m) = expected.get("missingDefinitions").and_then(Value::as_array) {
            let exp_ids: Option<Vec<i32>> = m
                .iter()
                .map(|v| as_i64(v).and_then(|n| i32::try_from(n).ok()))
                .collect();
            match exp_ids {
                Some(ids) if ids == data.missing_defs => {}
                _ => diffs.push(format!(
                    "missingDefinitions: expected {m:?}, actual {:?}",
                    data.missing_defs
                )),
            }
        }
        return finish(diffs);
    }
    let (Some(class_id), Some(target_level)) = (
        ji(inputs, "classId"),
        ji(inputs, "targetLevel").and_then(|n| i32::try_from(n).ok()),
    ) else {
        return Outcome::Unsupported("progression.level_up_skills: missing classId/targetLevel".into());
    };
    let skill_ids: Option<Vec<i32>> = inputs
        .get("skillIds")
        .and_then(Value::as_array)
        .and_then(|arr| arr.iter().map(|v| as_i64(v).and_then(|n| i32::try_from(n).ok())).collect());
    let Some(skill_ids) = skill_ids else {
        return Outcome::Unsupported("progression.level_up_skills: missing skillIds".into());
    };
    let cmp_skill_map = |label: &str, exp_obj: &serde_json::Map<String, Value>, level: i32, diffs: &mut Vec<String>| {
        let mut actual_keys = std::collections::BTreeSet::new();
        for &sid in &skill_ids {
            let k = sid.to_string();
            actual_keys.insert(k.clone());
            let act = eval_tree_skill(data, class_id, level, sid);
            match (exp_obj.get(&k), act) {
                (Some(Value::Null), None) => {}
                (Some(v), Some((pl, req, res))) if v.is_object() => {
                    if let Some(ep) = ji(v, "pLevel") {
                        cmp_i(&format!("{label}.{k}.pLevel"), ep, pl as i64, diffs);
                    }
                    if let Some(er) = ji(v, "requested") {
                        cmp_i(&format!("{label}.{k}.requested"), er, req as i64, diffs);
                    }
                    if let Some(es) = ji(v, "resolved") {
                        cmp_i(&format!("{label}.{k}.resolved"), es, res as i64, diffs);
                    }
                }
                (ev, av) => diffs.push(format!("{label}.{k}: expected {ev:?}, actual {av:?}")),
            }
        }
        for k in exp_obj.keys() {
            if !actual_keys.contains(k) {
                diffs.push(format!("{label}.{k}: extra key in expected"));
            }
        }
    };
    if let Some(owned_arr) = inputs.get("owned").and_then(Value::as_array) {
        let mut owned_map = std::collections::BTreeMap::new();
        for pair in owned_arr {
            let Some(arr) = pair.as_array().filter(|a| a.len() == 2) else {
                return Outcome::Unsupported("progression.level_up_skills: invalid owned row".into());
            };
            let (Some(sid), Some(lv)) = (
                as_i64(&arr[0]).and_then(|n| i32::try_from(n).ok()),
                as_i64(&arr[1]).and_then(|n| i32::try_from(n).ok()),
            ) else {
                return Outcome::Unsupported("progression.level_up_skills: invalid owned entry".into());
            };
            owned_map.insert(sid, lv);
        }
        let mut upserts = Vec::new();
        for &sid in &skill_ids {
            if let Some((_, _, res)) = eval_tree_skill(data, class_id, target_level, sid) {
                let stored = owned_map.get(&sid).copied().unwrap_or(0);
                if l2_skills_core::lifecycle::should_upsert_skill_level(stored, res) {
                    upserts.push((sid, res));
                    owned_map.insert(sid, res);
                }
            }
        }
        let Some(exp_u) = expected.get("upserts").and_then(Value::as_array) else {
            return Outcome::Unsupported("progression.level_up_skills: missing upserts".into());
        };
        if exp_u.len() != upserts.len() {
            diffs.push(format!("upserts len: expected {}, actual {}", exp_u.len(), upserts.len()));
        } else {
            for (idx, (ev, &(sid, lv))) in exp_u.iter().zip(upserts.iter()).enumerate() {
                if let Some(es) = ji(ev, "selfId") {
                    cmp_i(&format!("upserts[{idx}].selfId"), es, sid as i64, &mut diffs);
                }
                if let Some(el) = ji(ev, "level") {
                    cmp_i(&format!("upserts[{idx}].level"), el, lv as i64, &mut diffs);
                }
            }
        }
        return finish(diffs);
    }
    if let Some(jump_from) = ji(inputs, "jumpFrom").and_then(|n| i32::try_from(n).ok()) {
        if let Some(obj) = expected.get("atJumpFrom").and_then(Value::as_object) {
            cmp_skill_map("atJumpFrom", obj, jump_from, &mut diffs);
        }
        if let Some(obj) = expected.get("atTarget").and_then(Value::as_object) {
            cmp_skill_map("atTarget", obj, target_level, &mut diffs);
        }
        if let Some(exp_cnt) = ji(expected, "totalAwardsAtJumpFrom") {
            cmp_i(
                "totalAwardsAtJumpFrom",
                exp_cnt,
                eval_tree_award_count(data, class_id, jump_from) as i64,
                &mut diffs,
            );
        }
        if let Some(exp_cnt) = ji(expected, "totalAwardsAtTarget") {
            cmp_i(
                "totalAwardsAtTarget",
                exp_cnt,
                eval_tree_award_count(data, class_id, target_level) as i64,
                &mut diffs,
            );
        }
        return finish(diffs);
    }
    if let Some(obj) = expected.get("skills").and_then(Value::as_object) {
        cmp_skill_map("skills", obj, target_level, &mut diffs);
    }
    if let Some(exp_cnt) = ji(expected, "awardCount") {
        cmp_i("awardCount", exp_cnt, eval_tree_award_count(data, class_id, target_level) as i64, &mut diffs);
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// rates.*
// ---------------------------------------------------------------------------

fn rates_preset_normalization(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(preset) = js(inputs, "preset") else {
        return Outcome::Unsupported("preset_normalization needs preset".to_string());
    };
    let (normalized, mult) = normalize_preset_native(preset);
    let mut diffs = Vec::new();
    match js(expected, "normalizedPreset") {
        Some(exp) => cmp_s("normalizedPreset", exp, &normalized, &mut diffs),
        None => return Outcome::Unsupported("expected normalizedPreset missing".to_string()),
    }
    match jf(expected, "multiplier") {
        Some(exp) => cmp_f("multiplier", exp, mult, &mut diffs),
        None => return Outcome::Unsupported("expected multiplier missing".to_string()),
    }
    finish(diffs)
}

fn rates_progression_profile(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let empty = Map::new();
    let general = general_map(inputs, &empty);
    let preset_raw = general
        .get("progressionPreset")
        .and_then(Value::as_str)
        .unwrap_or("x1");
    let (normalized, mult) = normalize_preset_native(preset_raw);
    let reward_val = present_or_nan(general.get("questRewardRate"));
    let exp_opt = present_option(general.get("questExpRate"));
    let sp_opt = present_option(general.get("questSpRate"));
    let adena_opt = present_option(general.get("questAdenaRate"));
    let (quest_exp, quest_sp) = quest_rates(preset_raw, reward_val, exp_opt, sp_opt);
    let quest_adena = quest_adena_rate(preset_raw, reward_val, adena_opt);
    let exp = number_or(general.get("expRate"), 1.0) * mult;
    let sp_source = match general.get("spRate") {
        None | Some(Value::Null) => general.get("expRate"),
        Some(v) => Some(v),
    };
    let sp = number_or(sp_source, 1.0) * mult;
    let adena = number_or(general.get("adenaRate"), 1.0) * mult;
    let drop = number_or(general.get("dropChanceRate"), 1.0) * mult;
    let epic_drop = number_or(general.get("epicDropChanceRate"), 1.0);
    let spoil_source = match general.get("spoilRate") {
        None | Some(Value::Null) => general.get("dropChanceRate"),
        Some(v) => Some(v),
    };
    let spoil = number_or(spoil_source, 1.0) * mult;
    let quest_reward = number_or(general.get("questRewardRate"), 1.0) * mult;
    let quest_drop = 1.0;
    let mut diffs = Vec::new();
    match js(expected, "preset") {
        Some(exp) => cmp_s("preset", exp, &normalized, &mut diffs),
        None => return Outcome::Unsupported("expected preset missing".to_string()),
    }
    for (key, actual) in [
        ("multiplier", mult),
        ("exp", exp),
        ("sp", sp),
        ("adena", adena),
        ("drop", drop),
        ("epicDrop", epic_drop),
        ("spoil", spoil),
        ("questDrop", quest_drop),
        ("questReward", quest_reward),
        ("questAdena", quest_adena),
        ("questExp", quest_exp),
        ("questSp", quest_sp),
    ] {
        match jf(expected, key) {
            Some(exp_val) => cmp_f(key, exp_val, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// karma.*, pvp.*, servitor.*, sp.*, party.*
// ---------------------------------------------------------------------------

fn karma_exp_wash(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(karma_held), Some(exp)) = (ji(inputs, "karmaHeld"), ji(inputs, "exp")) else {
        return Outcome::Unsupported("exp_wash needs karmaHeld/exp".to_string());
    };
    let Some(path) = js(inputs, "path") else {
        return Outcome::Unsupported("exp_wash needs path".to_string());
    };
    let pvp_zone = inputs.get("context").and_then(|c| jbool(c, "pvpZone"));
    let level = ji(inputs, "level").unwrap_or(1) as i32;
    let wash = c4_karma_wash_for_experience(exp, level);
    let lost = i64::from(karma_lost_for_experience(karma_held as i32, exp, level));
    let applied = match path {
        "death_exp_loss" => match pvp_zone {
            Some(flag) => i64::from(death_karma_wash(karma_held as i32, exp, level, flag)),
            None => lost,
        },
        "exp_gain" => lost,
        other => return Outcome::Unsupported(format!("unknown exp_wash path {other}")),
    };
    let karma_after = (karma_held - applied).max(0);
    let magnitude = i64::try_from(exp.unsigned_abs()).unwrap_or(i64::MAX);
    let mut diffs = Vec::new();
    for (key, actual) in [
        ("expMagnitude", magnitude),
        ("wash", wash),
        ("lost", lost),
        ("appliedKarmaLost", applied),
        ("karmaAfter", karma_after),
    ] {
        match ji(expected, key) {
            Some(exp_val) => cmp_i(key, exp_val, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    finish(diffs)
}

fn pvp_outcome_for(
    killer_karma: i32,
    victim_karma: i32,
    victim_flagged: bool,
    mutual_war: bool,
    victim_is_player: bool,
    arena_suppressed: bool,
    active_siege: bool,
) -> (Option<&'static str>, KillOutcome, bool) {
    if arena_suppressed {
        return (None, KillOutcome::None, false);
    }
    let raw = kill_outcome(
        killer_karma,
        victim_karma,
        victim_flagged,
        mutual_war,
        victim_is_player,
    );
    if active_siege && matches!(raw, KillOutcome::Pk | KillOutcome::Karma) {
        // Siege battlefield suppresses PK/karma flags; PvP stays.
        return (Some("none"), KillOutcome::None, false);
    }
    let applied = !matches!(raw, KillOutcome::None);
    (Some(raw.as_str()), raw, applied)
}

fn pvp_kill_tally(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let mut diffs = Vec::new();
    if let Some(exp_blink_ms) = ji(expected, "blinkMs") {
        let Some(exp_flag_ms) = ji(expected, "flagMs") else {
            return Outcome::Unsupported("flag-duration vector missing expected.flagMs".to_string());
        };
        let active_ms = ji(inputs, "activeSampleMs").unwrap_or(14_999).max(0) as u64;
        let blink_ms = ji(inputs, "blinkSampleMs").unwrap_or(15_000).max(0) as u64;
        let expired_ms = ji(inputs, "expiredSampleMs").unwrap_or(20_000).max(0) as u64;
        let refresh_at = ji(inputs, "refreshMarkAtMs").unwrap_or(5_000).max(0) as u64;
        let blink = jbool(inputs, "blink").unwrap_or(true);
        let (active_phase, _, _) = pvp_flag_phase(active_ms, 0, PVP_FLAG_MS, blink);
        let (blink_phase, _, _) = pvp_flag_phase(blink_ms, 0, PVP_FLAG_MS, blink);
        let (expired_phase, _, _) = pvp_flag_phase(expired_ms, 0, PVP_FLAG_MS, blink);
        let refreshed = pvp_flag_expiry(refresh_at, PVP_FLAG_MS) as i64;
        cmp_i("flagMs", exp_flag_ms, PVP_FLAG_MS as i64, &mut diffs);
        cmp_i("blinkMs", exp_blink_ms, PVP_FLAG_BLINK_MS as i64, &mut diffs);
        if let Some(aw) = ji(expected, "activeWindowMs") {
            cmp_i("activeWindowMs", aw, (PVP_FLAG_MS - PVP_FLAG_BLINK_MS) as i64, &mut diffs);
        }
        check_opt_str("activeSamplePhase", expected, "activeSamplePhase", Some(active_phase), &mut diffs);
        check_opt_str("blinkSamplePhase", expected, "blinkSamplePhase", Some(blink_phase), &mut diffs);
        check_opt_str("expiredSamplePhase", expected, "expiredSamplePhase", Some(expired_phase), &mut diffs);
        if let Some(re) = ji(expected, "refreshedExpiryMs") {
            cmp_i("refreshedExpiryMs", re, refreshed, &mut diffs);
        }
        return finish(diffs);
    }
    if let Some(exp_flag_ms) = ji(expected, "flagMs") {
        if exp_flag_ms != PVP_FLAG_MS as i64 {
            cmp_i("flagMs", exp_flag_ms, PVP_FLAG_MS as i64, &mut diffs);
            return finish(diffs);
        }
    }
    if let Some(target_karma) = ji(inputs, "targetKarma") {
        let actual = flags_attacker(target_karma as i32);
        match jbool(expected, "flagsAttacker") {
            Some(exp) => cmp_b("flagsAttacker", exp, actual, &mut diffs),
            None => return Outcome::Unsupported("expected flagsAttacker missing".to_string()),
        }
        return finish(diffs);
    }
    if inputs.get("killer").is_some() && inputs.get("victim").is_some() {
        let killer = inputs.get("killer").unwrap();
        let victim = inputs.get("victim").unwrap();
        let (k_pvp, k_pk, k_karma, k_level) = (
            ji(killer, "pvp").unwrap_or(0) as i32,
            ji(killer, "pk").unwrap_or(0) as i32,
            ji(killer, "karma").unwrap_or(0) as i32,
            ji(killer, "level").unwrap_or(1) as i32,
        );
        let mutual_war = jbool(inputs, "mutualWar").unwrap_or(false);
        let arena_suppressed = jbool(inputs, "arenaSuppressed").unwrap_or(false);
        let active_siege = jbool(inputs, "activeSiegeBattlefield").unwrap_or(false);
        let (outcome_str, raw_outcome, applied) = pvp_outcome_for(
            k_karma,
            ji(victim, "karma").unwrap_or(0) as i32,
            jbool(victim, "flagged").unwrap_or(false),
            mutual_war,
            jbool(victim, "isPlayer").unwrap_or(false),
            arena_suppressed,
            active_siege,
        );
        check_opt_str("outcome", expected, "outcome", outcome_str, &mut diffs);
        match jbool(expected, "applied") {
            Some(exp) => cmp_b("applied", exp, applied, &mut diffs),
            None => return Outcome::Unsupported("expected applied missing".to_string()),
        }
        match expected.get("tally") {
            Some(Value::Null) => {
                if applied {
                    diffs.push("tally: expected null, actual tally".to_string());
                }
            }
            Some(exp_tally) => {
                if !applied {
                    diffs.push(format!("tally: expected {exp_tally}, actual null"));
                } else {
                    let victim_level = ji(victim, "level").unwrap_or(1) as i32;
                    let tally =
                        tally_after_kill(k_pvp, k_pk, k_karma, k_level, raw_outcome, victim_level);
                    let actual = json!({
                        "pvp": tally.pvp,
                        "pk": tally.pk,
                        "karma": tally.karma,
                    });
                    cmp_val("tally", exp_tally, &actual, &mut diffs);
                }
            }
            None => return Outcome::Unsupported("expected tally missing".to_string()),
        }
        return finish(diffs);
    }
    if let Some(killer) = inputs.get("killer") {
        let (Some(outcome_raw), Some(victim_level)) =
            (js(inputs, "outcome"), ji(inputs, "victimLevel"))
        else {
            return Outcome::Unsupported("tally needs outcome/victimLevel".to_string());
        };
        let Some(outcome) = KillOutcome::parse(outcome_raw) else {
            return Outcome::Unsupported(format!("unknown outcome {outcome_raw}"));
        };
        let tally = tally_after_kill(
            ji(killer, "pvp").unwrap_or(0) as i32,
            ji(killer, "pk").unwrap_or(0) as i32,
            ji(killer, "karma").unwrap_or(0) as i32,
            ji(killer, "level").unwrap_or(1) as i32,
            outcome,
            victim_level as i32,
        );
        for (key, actual) in [
            ("pvp", i64::from(tally.pvp)),
            ("pk", i64::from(tally.pk)),
            ("karma", i64::from(tally.karma)),
        ] {
            match ji(expected, key) {
                Some(exp) => cmp_i(key, exp, actual, &mut diffs),
                None => return Outcome::Unsupported(format!("expected {key} missing")),
            }
        }
        return finish(diffs);
    }
    if inputs.get("killerKarma").is_some() {
        let (outcome_str, _, _) = pvp_outcome_for(
            ji(inputs, "killerKarma").unwrap_or(0) as i32,
            ji(inputs, "victimKarma").unwrap_or(0) as i32,
            jbool(inputs, "victimFlagged").unwrap_or(false),
            jbool(inputs, "mutualWar").unwrap_or(false),
            jbool(inputs, "victimIsPlayer").unwrap_or(false),
            jbool(inputs, "arenaSuppressed").unwrap_or(false),
            jbool(inputs, "activeSiegeBattlefield").unwrap_or(false),
        );
        check_opt_str("outcome", expected, "outcome", outcome_str, &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("unsupported pvp.kill_tally vector shape".to_string())
}

fn servitor_exp_penalty(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let skill_id = js_trunc_u32(inputs.get("skillId"));
    let penalty = servitor_exp_penalty_pct(skill_id);
    let mut diffs = Vec::new();
    match ji(expected, "penaltyPct") {
        Some(exp) => cmp_i("penaltyPct", exp, i64::from(penalty), &mut diffs),
        None => return Outcome::Unsupported("expected penaltyPct missing".to_string()),
    }
    finish(diffs)
}

fn sp_give_sp_skill(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let mut diffs = Vec::new();
    if let Some(skill_id) = ji(inputs, "skillId") {
        let Some(active) = read_repo_json("data/Skills/Active/active.json") else {
            return Outcome::Unsupported("cannot read active skill data".to_string());
        };
        let Some(rows) = active.as_array() else {
            return Outcome::Unsupported("active skill data not an array".to_string());
        };
        let Some(row) = rows.iter().find(|r| ji(r, "selfId") == Some(skill_id)) else {
            return Outcome::Unsupported(format!("skill {skill_id} not found in active data"));
        };
        let name = row
            .get("template")
            .and_then(|t| js(t, "name"))
            .unwrap_or("");
        let levels_v = row
            .get("levels")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let actual_levels: Vec<Value> = levels_v
            .iter()
            .map(|l| {
                json!({
                    "level": ji(l, "level").unwrap_or(0),
                    "power": ji(l, "power").unwrap_or(0),
                })
            })
            .collect();
        let actual_powers: Vec<i64> = levels_v.iter().filter_map(|l| ji(l, "power")).collect();
        match js(expected, "name") {
            Some(exp) => cmp_s("name", exp, name, &mut diffs),
            None => return Outcome::Unsupported("expected name missing".to_string()),
        }
        if let Some(exp_levels) = expected.get("levels") {
            cmp_val(
                "levels",
                exp_levels,
                &Value::Array(actual_levels),
                &mut diffs,
            );
        } else {
            return Outcome::Unsupported("expected levels missing".to_string());
        }
        if let Some(exp_powers) = expected.get("powers") {
            cmp_val("powers", exp_powers, &json!(actual_powers), &mut diffs);
        } else {
            return Outcome::Unsupported("expected powers missing".to_string());
        }
        if skill_id == 2167 && !SKILL_RULES.iter().any(|r| r.skill_id == 2167) {
            diffs.push("SKILL_RULES missing skill 2167 giveSp row".to_string());
        }
        return finish(diffs);
    }
    let (Some(sp), power_v) = (ji(inputs, "sp"), inputs.get("power")) else {
        return Outcome::Unsupported("give_sp needs sp/power".to_string());
    };
    let power = parse_f64_loose(power_v).unwrap_or(0.0);
    let (amount, sp_after) = l2_skills_core::lifecycle::apply_give_sp(sp, power);
    match ji(expected, "amount") {
        Some(exp) => cmp_i("amount", exp, amount, &mut diffs),
        None => return Outcome::Unsupported("expected amount missing".to_string()),
    }
    match ji(expected, "spAfter") {
        Some(exp) => cmp_i("spAfter", exp, sp_after, &mut diffs),
        None => return Outcome::Unsupported("expected spAfter missing".to_string()),
    }
    finish(diffs)
}

fn party_group_scope(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let Some(levels_v) = arr(inputs, "partyLevels") else {
        return Outcome::Unsupported("group_scope needs partyLevels".to_string());
    };
    let levels: Vec<f64> = levels_v.iter().filter_map(as_f64).collect();
    if levels.len() != levels_v.len() {
        return Outcome::Unsupported("non-numeric party level".to_string());
    }
    let (Some(exp), Some(sp)) = (jf(inputs, "exp"), jf(inputs, "sp")) else {
        return Outcome::Unsupported("group_scope needs exp/sp".to_string());
    };
    let (pool_exp, pool_sp) = match (jf(inputs, "partyDamage"), jf(inputs, "totalDamage")) {
        (Some(pd), Some(td)) => c4_partial_damage_pool(exp, sp, pd, td),
        _ => (exp, sp),
    };
    let channel_extra = arr(inputs, "channelExtraLevels")
        .cloned()
        .unwrap_or_default();
    let party_exprate = jf(inputs, "partyExprate").unwrap_or(1.0);
    let rolls_exp = usize_vec(inputs, "rollsExp");
    let rolls_sp = usize_vec(inputs, "rollsSp");
    let bonus = party_bonus_for_levels(&levels, party_exprate);
    let valid = valid_member_indexes(&levels);
    let shares = shares_for_levels_with_rate_and_rolls(
        &levels,
        pool_exp,
        pool_sp,
        party_exprate,
        &rolls_exp,
        &rolls_sp,
    );
    let npc_kind = js(inputs, "npcKind").unwrap_or("ordinary");
    let command_channel = jbool(inputs, "commandChannel").unwrap_or(false);
    let mut diffs = Vec::new();
    for (key, actual) in [
        ("partySize", levels.len() as i64),
        ("channelMembersIgnored", channel_extra.len() as i64),
    ] {
        match ji(expected, key) {
            Some(exp_val) => cmp_i(key, exp_val, actual, &mut diffs),
            None => return Outcome::Unsupported(format!("expected {key} missing")),
        }
    }
    match jf(expected, "bonus") {
        Some(exp_val) => cmp_f("bonus", exp_val, bonus, &mut diffs),
        None => return Outcome::Unsupported("expected bonus missing".to_string()),
    }
    if expected.get("validIndexes").is_none()
        && (expected.get("expShares").is_some() || expected.get("spShares").is_some())
    {
        if let Some(exp_val) = expected.get("expShares") {
            let actual: Vec<Value> = shares
                .iter()
                .map(|s| json!({ "index": s.index, "exp": s.exp }))
                .collect();
            cmp_val("expShares", exp_val, &Value::Array(actual), &mut diffs);
        }
        if let Some(exp_val) = expected.get("spShares") {
            let actual: Vec<Value> = shares
                .iter()
                .map(|s| json!({ "index": s.index, "sp": s.sp }))
                .collect();
            cmp_val("spShares", exp_val, &Value::Array(actual), &mut diffs);
        }
        if let Some(exp_val) = ji(expected, "eligibleCount") {
            cmp_i("eligibleCount", exp_val, valid.len() as i64, &mut diffs);
        }
        if let Some(exp_val) = jbool(expected, "commandChannel") {
            cmp_b("commandChannel", exp_val, command_channel, &mut diffs);
        }
        if let Some(exp_val) = jbool(expected, "raidBossUsesPartyBonus") {
            cmp_b("raidBossUsesPartyBonus", exp_val, true, &mut diffs);
        }
        return finish(diffs);
    }
    match expected.get("validIndexes") {
        Some(exp_val) => cmp_val("validIndexes", exp_val, &json!(valid), &mut diffs),
        None => return Outcome::Unsupported("expected validIndexes missing".to_string()),
    }
    match expected.get("shares") {
        Some(exp_val) => cmp_val("shares", exp_val, &shares_json(&shares), &mut diffs),
        None => return Outcome::Unsupported("expected shares missing".to_string()),
    }
    match js(expected, "npcKind") {
        Some(exp_val) => cmp_s("npcKind", exp_val, npc_kind, &mut diffs),
        None => return Outcome::Unsupported("expected npcKind missing".to_string()),
    }
    match jbool(expected, "commandChannel") {
        Some(exp_val) => cmp_b("commandChannel", exp_val, command_channel, &mut diffs),
        None => return Outcome::Unsupported("expected commandChannel missing".to_string()),
    }
    match jbool(expected, "raidBossUsesPartyBonus") {
        Some(exp_val) => cmp_b("raidBossUsesPartyBonus", exp_val, true, &mut diffs),
        None => return Outcome::Unsupported("expected raidBossUsesPartyBonus missing".to_string()),
    }
    finish(diffs)
}

fn pet_reward_pipeline(vector: &Value) -> Outcome {
    use l2_c4_rules_core::pet_rules::{
        compute_pet_damage_shares, pet_owner_split_with_pet_share, PetDamageShareEntry,
    };
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("pet.reward_pipeline: missing inputs/expected".to_string());
    };
    let Some(pets) = arr(inputs, "pets") else {
        return Outcome::Unsupported("pet.reward_pipeline: missing pets array".to_string());
    };
    let Some(participants_v) = arr(inputs, "participants") else {
        return Outcome::Unsupported("pet.reward_pipeline: missing participants".to_string());
    };
    let Some(participant_levels) = participants_v.iter().map(as_f64).collect::<Option<Vec<f64>>>()
    else {
        return Outcome::Unsupported(
            "pet.reward_pipeline: non-numeric participant level".to_string(),
        );
    };
    let Some(members) = arr(inputs, "members") else {
        return Outcome::Unsupported("pet.reward_pipeline: missing members".to_string());
    };
    let (Some(base_exp), Some(base_sp), Some(npc_level), Some(killer_level)) = (
        jf(inputs, "baseExp"),
        jf(inputs, "baseSp"),
        jf(inputs, "npcLevel"),
        jf(inputs, "killerLevel"),
    ) else {
        return Outcome::Unsupported(
            "pet.reward_pipeline: missing baseExp/baseSp/npcLevel/killerLevel".to_string(),
        );
    };
    let npc_max_hp = jf(inputs, "npcMaxHp").unwrap_or(0.0);
    let reward_level = participant_levels
        .iter()
        .map(|&level| normalized_level(level))
        .fold(normalized_level(killer_level), f64::max);
    let overhit_v = inputs.get("overhit").unwrap_or(&Value::Null);
    let overhit_input = OverhitInput {
        eligible: jbool(overhit_v, "overHitEligible").unwrap_or(false),
        overhit_damage: jf(overhit_v, "overhitDamage").unwrap_or(0.0),
        target_max_hp: jf(overhit_v, "targetMaxHp").unwrap_or(0.0),
    };
    // Stage 1-2: level-gap base rewards and overhit bonus (pure cold-world core).
    let (gap_exp, _mob_gap_sp) =
        mob_experience_rewards(base_exp, base_sp, reward_level, npc_level);
    let (adjusted_exp, gap_sp, overhit_outcome) = kill_base_rewards(
        base_exp,
        base_sp,
        reward_level,
        npc_level,
        overhit_input,
    );
    // Stage 3: pet damage shares via l2_c4_rules_core::pet_rules::compute_pet_damage_shares.
    let pet_entries: Vec<PetDamageShareEntry> = pets
        .iter()
        .map(|p| PetDamageShareEntry {
            npc_id: ji(p, "npcId").unwrap_or(0),
            pet_level: ji(p, "petLevel").unwrap_or(1),
            damage: jf(p, "damage").unwrap_or(0.0),
            recorded_hp: jf(p, "recordedHp"),
            distance: jf(p, "distance").unwrap_or(0.0),
        })
        .collect();
    let pet_dmg = compute_pet_damage_shares(
        npc_max_hp,
        npc_level.round() as i64,
        adjusted_exp,
        gap_sp,
        &pet_entries,
    );
    // Stage 4: party shares over the remaining EXP/SP base after pet damage shares.
    let shares = shares_for_levels(&participant_levels, pet_dmg.party_exp_base, pet_dmg.party_sp_base);
    let exp_rate = jf(inputs, "expRate").unwrap_or(1.0);
    let sp_rate = jf(inputs, "spRate").unwrap_or(1.0);
    let exp_mul = jf(inputs, "expMul").unwrap_or(1.0);
    let mut diffs = Vec::new();

    let Some(reward_level_expected) = expected.get("rewardLevel").and_then(as_f64) else {
        return Outcome::Unsupported("expected rewardLevel missing".to_string());
    };
    cmp_f("rewardLevel", reward_level_expected, reward_level, &mut diffs);
    let Some(gap_exp_expected) = expected.get("gapExp").and_then(as_f64) else {
        return Outcome::Unsupported("expected gapExp missing".to_string());
    };
    cmp_f("gapExp", gap_exp_expected, gap_exp, &mut diffs);
    let Some(gap_sp_expected) = expected.get("gapSp").and_then(as_f64) else {
        return Outcome::Unsupported("expected gapSp missing".to_string());
    };
    cmp_f("gapSp", gap_sp_expected, gap_sp, &mut diffs);

    let Some(overhit_expected) = expected.get("overhit").and_then(Value::as_object) else {
        return Outcome::Unsupported("expected overhit missing".to_string());
    };
    let Some(exp) = overhit_expected.get("eligible").and_then(Value::as_bool) else {
        return Outcome::Unsupported("expected overhit.eligible missing".to_string());
    };
    cmp_b("overhit.eligible", exp, overhit_outcome.eligible, &mut diffs);
    for (key, actual) in [
        ("baseExp", overhit_outcome.base_exp),
        ("bonusRatio", overhit_outcome.bonus_ratio),
        ("bonusExp", overhit_outcome.bonus_exp),
        ("adjustedExp", overhit_outcome.adjusted_exp),
    ] {
        let Some(exp) = overhit_expected.get(key).and_then(as_f64) else {
            return Outcome::Unsupported(format!("expected overhit.{key} missing"));
        };
        cmp_f(&format!("overhit.{key}"), exp, actual, &mut diffs);
    }

    let Some(pet_damage_expected) = expected.get("petDamage").and_then(Value::as_object) else {
        return Outcome::Unsupported("expected petDamage missing".to_string());
    };
    for (key, actual) in [
        ("used", pet_dmg.used),
        ("remaining", pet_dmg.remaining),
        ("partyExpBase", pet_dmg.party_exp_base),
        ("partySpBase", pet_dmg.party_sp_base),
    ] {
        let Some(exp) = pet_damage_expected.get(key).and_then(as_f64) else {
            return Outcome::Unsupported(format!("expected petDamage.{key} missing"));
        };
        cmp_f(&format!("petDamage.{key}"), exp, actual, &mut diffs);
    }
    match pet_damage_expected.get("awards") {
        Some(Value::Array(exp_awards)) => {
            if exp_awards.len() != pet_dmg.awards.len() {
                diffs.push(format!(
                    "petDamage.awards: expected {}, actual {} entries",
                    exp_awards.len(),
                    pet_dmg.awards.len()
                ));
            } else {
                for (idx, (ea, a)) in exp_awards.iter().zip(pet_dmg.awards.iter()).enumerate() {
                    let prefix = format!("petDamage.awards[{idx}]");
                    if let Some(v) = ea.get("npcId").and_then(as_i64) {
                        cmp_i(&format!("{prefix}.npcId"), v, a.npc_id, &mut diffs);
                    }
                    if let Some(v) = ea.get("share").and_then(as_f64) {
                        cmp_f(&format!("{prefix}.share"), v, a.share, &mut diffs);
                    }
                    if let Some(v) = ea.get("consumed").and_then(Value::as_bool) {
                        cmp_b(&format!("{prefix}.consumed"), v, a.consumed, &mut diffs);
                    }
                    if let Some(v) = ea.get("awarded").and_then(Value::as_bool) {
                        cmp_b(&format!("{prefix}.awarded"), v, a.awarded, &mut diffs);
                    }
                    if let Some(v) = ea.get("exp").and_then(as_i64) {
                        cmp_i(&format!("{prefix}.exp"), v, a.exp, &mut diffs);
                    }
                    if let Some(v) = ea.get("sp").and_then(as_i64) {
                        cmp_i(&format!("{prefix}.sp"), v, a.sp, &mut diffs);
                    }
                    if let Some(v) = ea.get("expBase").and_then(as_f64) {
                        cmp_f(&format!("{prefix}.expBase"), v, a.exp_base, &mut diffs);
                    }
                    if let Some(v) = ea.get("spBase").and_then(as_f64) {
                        cmp_f(&format!("{prefix}.spBase"), v, a.sp_base, &mut diffs);
                    }
                }
            }
        }
        Some(_) => diffs.push("petDamage.awards: expected array".to_string()),
        None => return Outcome::Unsupported("expected petDamage.awards missing".to_string()),
    }

    match expected.get("shares") {
        Some(exp_val) => cmp_val("shares", exp_val, &shares_json(&shares), &mut diffs),
        None => return Outcome::Unsupported("expected shares missing".to_string()),
    }

    let Some(member_awards_expected) = expected.get("memberAwards").and_then(Value::as_array)
    else {
        return Outcome::Unsupported("expected memberAwards missing".to_string());
    };
    if member_awards_expected.len() != members.len() {
        diffs.push(format!(
            "memberAwards length: expected {}, actual {}",
            member_awards_expected.len(),
            members.len()
        ));
    } else {
        for (exp_m, member) in member_awards_expected.iter().zip(members.iter()) {
            let Some(exp_obj) = exp_m.as_object() else {
                return Outcome::Unsupported("expected memberAwards entry not object".to_string());
            };
            let Some(index) = ji(member, "index") else {
                return Outcome::Unsupported("member missing index".to_string());
            };
            let Ok(index_usize) = usize::try_from(index) else {
                return Outcome::Unsupported("member index outside usize".to_string());
            };
            let Some(share) = shares.iter().find(|share| share.index == index_usize) else {
                return Outcome::Unsupported(format!(
                    "member index {index} absent from shares_for_levels (level cutoff)"
                ));
            };
            // Vector `ownerShare` (or fallback `petShare`) is the pet's taken fraction.
            let pet_taken_share = jf(member, "ownerShare")
                .or_else(|| jf(member, "petShare"))
                .unwrap_or(0.0);
            let servitor_penalty = jf(member, "servitorPenalty").unwrap_or(0.0);
            let split = pet_owner_split_with_pet_share(
                share.exp as f64,
                share.sp as f64,
                pet_taken_share,
                servitor_penalty,
                exp_rate,
                sp_rate,
                exp_mul,
            );
            let Some(exp_index) = exp_obj.get("index").and_then(as_i64) else {
                return Outcome::Unsupported("expected memberAwards.index missing".to_string());
            };
            cmp_i(&format!("memberAwards[index={index}].index"), exp_index, index, &mut diffs);
            for (key, actual) in [("shareExp", share.exp), ("shareSp", share.sp)] {
                let Some(exp) = exp_obj.get(key).and_then(as_i64) else {
                    return Outcome::Unsupported(format!("expected memberAwards.{key} missing"));
                };
                cmp_i(&format!("memberAwards[index={index}].{key}"), exp, actual, &mut diffs);
            }
            for (key, actual) in [
                ("ownerShare", pet_taken_share),
                ("servitorPenalty", servitor_penalty),
            ] {
                let Some(exp) = exp_obj.get(key).and_then(as_f64) else {
                    return Outcome::Unsupported(format!("expected memberAwards.{key} missing"));
                };
                cmp_f(&format!("memberAwards[index={index}].{key}"), exp, actual, &mut diffs);
            }
            for (key, actual) in [
                ("playerExp", split.owner_exp),
                ("playerSp", split.owner_sp),
                ("petExpGain", split.pet_exp),
                ("petSpGain", split.pet_sp),
            ] {
                let Some(exp) = exp_obj.get(key).and_then(as_i64) else {
                    return Outcome::Unsupported(format!("expected memberAwards.{key} missing"));
                };
                cmp_i(&format!("memberAwards[index={index}].{key}"), exp, actual, &mut diffs);
            }
        }
    }
    finish(diffs)
}

fn pet_stats_tables() -> Option<&'static std::collections::HashMap<i64, Vec<(i64, i64)>>> {
    static TABLES: std::sync::OnceLock<Option<std::collections::HashMap<i64, Vec<(i64, i64)>>>> =
        std::sync::OnceLock::new();
    TABLES
        .get_or_init(|| {
            let doc = read_repo_json("data/Pets/c4-stats.json")?;
            let rows = doc.get("rows")?.as_array()?;
            let mut map: std::collections::HashMap<i64, Vec<(i64, i64)>> =
                std::collections::HashMap::new();
            for row in rows {
                let (Some(npc_id), Some(level), Some(exp)) = (
                    row.get("npcId").and_then(Value::as_i64),
                    row.get("level").and_then(Value::as_i64),
                    row.get("exp").and_then(Value::as_i64),
                ) else {
                    continue;
                };
                map.entry(npc_id).or_default().push((level, exp));
            }
            for entries in map.values_mut() {
                entries.sort_by_key(|&(lv, _)| lv);
            }
            Some(map)
        })
        .as_ref()
}

fn pet_owner_share(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let mut diffs = Vec::new();
    // Shape 1: npcId / level lookup.
    if let (Some(npc_id), Some(level)) = (ji(inputs, "npcId"), ji(inputs, "level")) {
        let (exp_type_pct, owner_share_pct, pet_share_pct) =
            l2_c4_rules_core::pet_rules::pet_owner_share_pct(npc_id, level);
        if let Some(exp_v) = expected.get("getExpTypePct") {
            match exp_v {
                Value::Null => {
                    if let Some(actual) = exp_type_pct {
                        diffs.push(format!("getExpTypePct: expected null, actual {actual}"));
                    }
                }
                _ => {
                    if let Some(ei) = as_i64(exp_v) {
                        match exp_type_pct {
                            Some(actual) => cmp_i("getExpTypePct", ei, actual, &mut diffs),
                            None => diffs.push(format!("getExpTypePct: expected {ei}, actual null")),
                        }
                    } else {
                        diffs.push(format!("getExpTypePct: unsupported expected value {exp_v}"));
                    }
                }
            }
        }
        if let Some(exp_ctrl) = expected.get("controlItemId") {
            let act_ctrl = inputs.get("controlItemId").unwrap_or(&Value::Null);
            cmp_val("controlItemId", exp_ctrl, act_ctrl, &mut diffs);
        }
        if let Some(ef) = jf(expected, "ownerSharePct") {
            cmp_f("ownerSharePct", ef, owner_share_pct, &mut diffs);
        }
        if let Some(ef) = jf(expected, "petSharePct") {
            cmp_f("petSharePct", ef, pet_share_pct, &mut diffs);
        }
        return finish(diffs);
    }
    // Shape 2: party share (getExpType / petDamage / avgMemberDamage).
    if inputs.get("petDamage").is_some() && inputs.get("avgMemberDamage").is_some() {
        let (owner_share, pet_share) = l2_c4_rules_core::pet_rules::pet_party_owner_share(
            inputs.get("getExpType").and_then(as_f64),
            jf(inputs, "petDamage").unwrap_or(0.0),
            jf(inputs, "avgMemberDamage").unwrap_or(0.0),
        );
        if let Some(ef) = jf(expected, "ownerShare") {
            cmp_f("ownerShare", ef, owner_share, &mut diffs);
        }
        if let Some(ef) = jf(expected, "petShare") {
            cmp_f("petShare", ef, pet_share, &mut diffs);
        }
        return finish(diffs);
    }
    // Shape 3: owner/pet split (with optional expRate/spRate/expMul truncation).
    if let (Some(exp), Some(sp)) = (jf(inputs, "exp"), jf(inputs, "sp")) {
        let out = l2_c4_rules_core::pet_rules::pet_owner_split(
            l2_c4_rules_core::pet_rules::PetOwnerSplitInput {
                exp,
                sp,
                pet_present: jbool(inputs, "petPresent").unwrap_or(true),
                owner_share: jf(inputs, "ownerShare").unwrap_or(1.0),
                servitor_penalty: jf(inputs, "servitorPenalty").unwrap_or(0.0),
                exp_rate: jf(inputs, "expRate").unwrap_or(1.0),
                sp_rate: jf(inputs, "spRate").unwrap_or(1.0),
                exp_mul: jf(inputs, "expMul").unwrap_or(1.0),
            },
        );
        if let Some(ef) = jf(expected, "effectiveOwnerShare") {
            cmp_f("effectiveOwnerShare", ef, out.effective_owner_share, &mut diffs);
        }
        if let Some(ef) = jf(expected, "effectivePetShare") {
            cmp_f("effectivePetShare", ef, out.effective_pet_share, &mut diffs);
        }
        if let Some(ef) = jf(expected, "ownerExpBase") {
            cmp_f("ownerExpBase", ef, out.owner_exp_base, &mut diffs);
        }
        if let Some(ef) = jf(expected, "ownerSpBase") {
            cmp_f("ownerSpBase", ef, out.owner_sp_base, &mut diffs);
        }
        if let Some(ef) = jf(expected, "petExpBase") {
            cmp_f("petExpBase", ef, out.pet_exp_base, &mut diffs);
        }
        if let Some(ef) = jf(expected, "petSpBase") {
            cmp_f("petSpBase", ef, out.pet_sp_base, &mut diffs);
        }
        if let Some(ei) = ji(expected, "ownerExp") {
            cmp_i("ownerExp", ei, out.owner_exp, &mut diffs);
        }
        if let Some(ei) = ji(expected, "petExp") {
            cmp_i("petExp", ei, out.pet_exp, &mut diffs);
        }
        if let Some(ei) = ji(expected, "ownerSp") {
            cmp_i("ownerSp", ei, out.owner_sp, &mut diffs);
        }
        if let Some(ei) = ji(expected, "petSp") {
            cmp_i("petSp", ei, out.pet_sp, &mut diffs);
        }
        return finish(diffs);
    }
    Outcome::Unsupported("pet.owner_share: unrecognized vector shape".to_string())
}

fn pet_level_penalty(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(pet_lv), Some(mob_lv)) = (ji(inputs, "petLevel"), ji(inputs, "mobLevel")) else {
        return Outcome::Unsupported("pet.level_penalty needs petLevel/mobLevel".to_string());
    };
    let diff = pet_lv.saturating_sub(mob_lv);
    let penalty = l2_c4_rules_core::pet_rules::pet_owner_share_level_penalty(pet_lv, mob_lv);
    let mut diffs = Vec::new();
    if let Some(ei) = ji(expected, "diff") {
        cmp_i("diff", ei, diff, &mut diffs);
    }
    if let Some(ef) = jf(expected, "penalty") {
        cmp_f("penalty", ef, penalty, &mut diffs);
    }
    finish(diffs)
}

fn pet_damage_share(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(max_hp), Some(mob_lv), Some(adj_exp), Some(base_sp), Some(pets_v)) = (
        jf(inputs, "npcMaxHp"),
        ji(inputs, "mobLevel"),
        jf(inputs, "adjustedExp"),
        jf(inputs, "baseSp"),
        arr(inputs, "pets"),
    ) else {
        return Outcome::Unsupported("pet.damage_share: missing required inputs".to_string());
    };
    let entries: Vec<l2_c4_rules_core::pet_rules::PetDamageShareEntry> = pets_v
        .iter()
        .map(|p| l2_c4_rules_core::pet_rules::PetDamageShareEntry {
            npc_id: ji(p, "npcId").unwrap_or(0),
            pet_level: ji(p, "petLevel").unwrap_or(1),
            damage: jf(p, "damage").unwrap_or(0.0),
            recorded_hp: jf(p, "recordedHp"),
            distance: jf(p, "distance").unwrap_or(0.0),
        })
        .collect();
    let outcome = l2_c4_rules_core::pet_rules::compute_pet_damage_shares(
        max_hp, mob_lv, adj_exp, base_sp, &entries,
    );
    let mut diffs = Vec::new();
    let exp_awards = arr(expected, "awards");
    if let Some(ea_all) = exp_awards {
        if ea_all.len() != outcome.awards.len() {
            diffs.push(format!(
                "awards: expected len {}, actual {}",
                ea_all.len(),
                outcome.awards.len()
            ));
        }
    }
    for (idx, actual) in outcome.awards.iter().enumerate() {
        if let Some(ea) = exp_awards.and_then(|a| a.get(idx)) {
            if let Some(ei) = ji(ea, "npcId") {
                cmp_i(&format!("awards[{idx}].npcId"), ei, actual.npc_id, &mut diffs);
            }
            if let Some(ef) = jf(ea, "share") {
                cmp_f(&format!("awards[{idx}].share"), ef, actual.share, &mut diffs);
            }
            if let Some(eb) = jbool(ea, "consumed") {
                cmp_b(&format!("awards[{idx}].consumed"), eb, actual.consumed, &mut diffs);
            }
            if let Some(eb) = jbool(ea, "awarded") {
                cmp_b(&format!("awards[{idx}].awarded"), eb, actual.awarded, &mut diffs);
            }
            if let Some(ei) = ji(ea, "exp") {
                cmp_i(&format!("awards[{idx}].exp"), ei, actual.exp, &mut diffs);
            }
            if let Some(ei) = ji(ea, "sp") {
                cmp_i(&format!("awards[{idx}].sp"), ei, actual.sp, &mut diffs);
            }
            if let Some(ef) = jf(ea, "expBase") {
                cmp_f(&format!("awards[{idx}].expBase"), ef, actual.exp_base, &mut diffs);
            }
            if let Some(ef) = jf(ea, "spBase") {
                cmp_f(&format!("awards[{idx}].spBase"), ef, actual.sp_base, &mut diffs);
            }
        }
    }
    if let Some(ef) = jf(expected, "used") {
        cmp_f("used", ef, outcome.used, &mut diffs);
    }
    if let Some(ef) = jf(expected, "remaining") {
        cmp_f("remaining", ef, outcome.remaining, &mut diffs);
    }
    if let Some(ef) = jf(expected, "partyExpBase") {
        cmp_f("partyExpBase", ef, outcome.party_exp_base, &mut diffs);
    }
    if let Some(ef) = jf(expected, "partySpBase") {
        cmp_f("partySpBase", ef, outcome.party_sp_base, &mut diffs);
    }
    finish(diffs)
}

fn pet_xp_rates_and_caps(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(npc_id), Some(exp), Some(sp)) = (ji(inputs, "npcId"), ji(inputs, "exp"), ji(inputs, "sp")) else {
        return Outcome::Unsupported("pet.xp_rates_and_caps needs npcId/exp/sp".to_string());
    };
    let Some(tables) = pet_stats_tables() else {
        return Outcome::Unsupported("pet.xp_rates_and_caps: cannot load data/Pets/c4-stats.json".to_string());
    };
    let Some(table) = tables.get(&npc_id) else {
        return Outcome::Unsupported(format!("pet.xp_rates_and_caps: no table for npcId {npc_id}"));
    };
    let out = l2_c4_rules_core::pet_rules::apply_pet_xp_gain_f64(
        table,
        exp,
        sp,
        exp.max(0) as f64,
        sp.max(0) as f64,
        jf(inputs, "expRate").unwrap_or(1.0),
        jf(inputs, "spRate").unwrap_or(1.0),
        1.0,
    );
    let mut diffs = Vec::new();
    for (key, actual) in [
        ("expGain", out.exp_gain),
        ("spGain", out.sp_gain),
        ("expAfter", out.exp_after),
        ("spAfter", out.sp_after),
        ("level", out.level),
        ("maxExp", out.max_exp),
    ] {
        if let Some(ei) = ji(expected, key) {
            cmp_i(key, ei, actual, &mut diffs);
        }
    }
    finish(diffs)
}

fn pet_death_loss(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("missing inputs/expected".to_string());
    };
    let (Some(npc_id), Some(level), Some(exp_before)) = (
        ji(inputs, "npcId"),
        ji(inputs, "level"),
        ji(inputs, "expBefore"),
    ) else {
        return Outcome::Unsupported("pet.death_loss needs npcId/level/expBefore".to_string());
    };
    let Some(tables) = pet_stats_tables() else {
        return Outcome::Unsupported("pet.death_loss: cannot load data/Pets/c4-stats.json".to_string());
    };
    let Some(table) = tables.get(&npc_id) else {
        return Outcome::Unsupported(format!("pet.death_loss: no table for npcId {npc_id}"));
    };
    let Some(out) = l2_c4_rules_core::pet_rules::compute_pet_death_loss(
        table,
        l2_c4_rules_core::pet_rules::PetDeathLossInput {
            level,
            exp_before,
            peace_zone: jbool(inputs, "peaceZone").unwrap_or(false),
            pvp_flag: jbool(inputs, "pvpFlag").unwrap_or(false),
            safe_cell: jbool(inputs, "safeCell").unwrap_or(false),
            recovery: jf(inputs, "recovery").unwrap_or(0.0),
        },
    ) else {
        return Outcome::Unsupported(format!("pet.death_loss: short table for npcId {npc_id}"));
    };

    let mut diffs = Vec::new();
    if let Some(exp_b) = jbool(expected, "peaceExempt") {
        cmp_b("peaceExempt", exp_b, out.peace_exempt, &mut diffs);
    }
    if let Some(exp_b) = jbool(expected, "quarterApplied") {
        cmp_b("quarterApplied", exp_b, out.quarter_applied, &mut diffs);
    }
    if let Some(exp_f) = jf(expected, "recovery") {
        cmp_f("recovery", exp_f, out.recovery, &mut diffs);
    }
    for (key, actual) in [
        ("baseLoss", out.base_loss),
        ("deathLoss", out.death_loss),
        ("lostExp", out.lost_exp),
        ("expAfter", out.exp_after),
        ("levelAfter", out.level_after),
        ("restored", out.restored),
        ("expAfterRevive", out.exp_after_revive),
        ("levelAfterRevive", out.level_after_revive),
    ] {
        if let Some(exp_i) = ji(expected, key) {
            cmp_i(key, exp_i, actual, &mut diffs);
        }
    }
    finish(diffs)
}

fn event_seven_signs_festival_kill(vector: &Value) -> Outcome {
    use l2_siege_core::seven_signs::{evaluate_festival_kill, FestivalRound, FestivalTag};
    let Some((inputs, expected)) = inputs_expected(vector) else {
        return Outcome::Unsupported("event.seven_signs_festival_kill: missing inputs/expected".into());
    };
    let (Some(actor_id), Some(now)) = (ji(inputs, "actorId"), ji(inputs, "now")) else {
        return Outcome::Unsupported("event.seven_signs_festival_kill: missing actorId/now".into());
    };
    let actor_present = match inputs.get("actorPresent") {
        None => true,
        Some(Value::Bool(v)) => *v,
        Some(_) => return Outcome::Unsupported("event.seven_signs_festival_kill: invalid actorPresent".into()),
    };
    let distance = match inputs.get("distance") {
        None => f64::INFINITY,
        Some(v) => match as_f64(v) {
            Some(n) => n,
            None => return Outcome::Unsupported("event.seven_signs_festival_kill: invalid distance".into()),
        },
    };
    let score_before = match inputs.get("scoreBefore") {
        None | Some(Value::Null) => None,
        Some(v) => match as_i64(v) {
            Some(n) => Some(n),
            None => return Outcome::Unsupported("event.seven_signs_festival_kill: invalid scoreBefore".into()),
        },
    };
    let tag = match inputs.get("festivalRun") {
        None | Some(Value::Null) => None,
        Some(v) if v.is_object() => {
            let (Some(key), Some(start), Some(delay), Some(offerings), Some(counted)) = (
                v.get("key").and_then(Value::as_str),
                ji(v, "start"),
                ji(v, "delay"),
                ji(v, "offerings"),
                v.get("counted").and_then(Value::as_bool),
            ) else {
                return Outcome::Unsupported("event.seven_signs_festival_kill: invalid festivalRun".into());
            };
            let respawn = match v.get("respawn") {
                None | Some(Value::Null) => None,
                Some(rv) => match as_i64(rv) {
                    Some(n) => Some(n),
                    None => return Outcome::Unsupported("event.seven_signs_festival_kill: invalid respawn".into()),
                },
            };
            Some(FestivalTag {
                key: key.to_string(),
                start,
                delay,
                offerings,
                counted,
                respawn,
            })
        }
        Some(_) => return Outcome::Unsupported("event.seven_signs_festival_kill: invalid festivalRun".into()),
    };
    let (has_run, round) = match inputs.get("run") {
        None | Some(Value::Null) => (false, None),
        Some(rv) if rv.is_object() => {
            let r = tag.as_ref().and_then(|t| {
                rv.get("rounds")
                    .and_then(Value::as_object)
                    .and_then(|rounds| rounds.get(&t.key))
            });
            let parsed_round = match r {
                None => None,
                Some(ro) => {
                    let (Some(admitted), Some(start), Some(end), Some(score), Some(mems)) = (
                        ro.get("admitted").and_then(Value::as_bool),
                        ji(ro, "start"),
                        ji(ro, "end"),
                        ji(ro, "score"),
                        ro.get("members").and_then(Value::as_array),
                    ) else {
                        return Outcome::Unsupported("event.seven_signs_festival_kill: invalid round".into());
                    };
                    let members: Option<Vec<i64>> = mems.iter().map(as_i64).collect();
                    let Some(members) = members else {
                        return Outcome::Unsupported("event.seven_signs_festival_kill: invalid round members".into());
                    };
                    Some(FestivalRound {
                        admitted,
                        start,
                        end,
                        members,
                        score,
                    })
                }
            };
            (true, parsed_round)
        }
        Some(_) => return Outcome::Unsupported("event.seven_signs_festival_kill: invalid run".into()),
    };
    let out = evaluate_festival_kill(
        tag.as_ref(),
        has_run,
        round.as_ref(),
        actor_id,
        actor_present,
        now,
        distance,
        score_before,
    );
    let mut diffs = Vec::new();
    let cmp_opt_i = |k: &str, actual: Option<i64>, diffs: &mut Vec<String>| match (expected.get(k), actual) {
        (Some(Value::Null), None) => {}
        (Some(ev), Some(a)) => match as_i64(ev) {
            Some(e) => cmp_i(k, e, a, diffs),
            None => diffs.push(format!("{k}: invalid expected int")),
        },
        (ev, av) => diffs.push(format!("{k}: expected {ev:?}, actual {av:?}")),
    };
    if let Some(v) = expected.get("handledByFestival").and_then(Value::as_bool) {
        cmp_b("handledByFestival", v, out.handled_by_festival, &mut diffs);
    }
    if let Some(v) = expected.get("normalRewards").and_then(Value::as_bool) {
        cmp_b("normalRewards", v, out.normal_rewards, &mut diffs);
    }
    if let Some(v) = ji(expected, "offeringsAdded") {
        cmp_i("offeringsAdded", v, out.offerings_added, &mut diffs);
    }
    if let Some(v) = expected.get("counted").and_then(Value::as_bool) {
        cmp_b("counted", v, out.counted, &mut diffs);
    }
    cmp_opt_i("respawnMs", out.respawn_ms, &mut diffs);
    cmp_opt_i("scoreAfter", out.score_after, &mut diffs);
    finish(diffs)
}

#[cfg(test)]
mod w6_d1_closure_tests {
    use super::*;

    #[test]
    fn pvp_kill_tally_flag_duration_verifies_canonical_20s_and_catches_mismatch() {
        let pos = json!({
            "inputs": {
                "blink": true,
                "activeSampleMs": 14999,
                "blinkSampleMs": 15000,
                "expiredSampleMs": 20000,
                "refreshMarkAtMs": 5000
            },
            "expected": {
                "flagMs": 20000,
                "blinkMs": 5000,
                "activeWindowMs": 15000,
                "activeSamplePhase": "active",
                "blinkSamplePhase": "blink",
                "expiredSamplePhase": "inactive",
                "refreshedExpiryMs": 25000
            }
        });
        assert_eq!(pvp_kill_tally(&pos), Outcome::Pass);
        let mut neg_flag = pos.clone();
        neg_flag["expected"]["flagMs"] = json!(15000);
        assert!(matches!(pvp_kill_tally(&neg_flag), Outcome::Fail(_)));
        let mut neg_phase = pos;
        neg_phase["expected"]["blinkSamplePhase"] = json!("active");
        assert!(matches!(pvp_kill_tally(&neg_phase), Outcome::Fail(_)));
    }
}
