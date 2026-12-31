#![forbid(unsafe_code)]
//! D8 conformance adapters: ECMAScript rounding, RNG roll boundaries and
//! C4 table-schema invariants.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use l2_cold_world_core::hit_rules::{
    hit_chance as cold_hit_chance, hit_succeeds, roll_critical as cold_roll_critical,
};
use l2_cold_world_core::rates::{
    drop_item_selection_weight, reward_group_roll, select_drop_item, RateProfile,
    MIN_DEEP_BLUE_CHANCE,
};
use l2_cold_world_core::rng::{js_round, SliceRng};
use l2_hot_combat_core::{hit_chance as hot_hit_chance, PositionContext};
use l2_progression_verified::maximum_allowed_experience;
use l2_world_data::{DropGroup, DropItemEntry, ExperienceTable};
use serde_json::{json, Value};

use crate::{arr, as_f64, as_i64, b, cmp_b, cmp_f, cmp_i, cmp_s, f, finish, s, AdapterFn, Outcome};

/// Resolve an adapter for a rule id in this domain.
pub fn adapter(rule: &str) -> Option<AdapterFn> {
    match rule {
        "math.f64_rounding" => Some(math_f64_rounding),
        "rng.roll_semantics" => Some(rng_roll_semantics),
        "data.c4_table_schema" => Some(data_c4_table_schema),
        _ => None,
    }
}

fn parse_special(raw: &str) -> Option<f64> {
    match raw {
        "NaN" => Some(f64::NAN),
        "Infinity" | "+Infinity" => Some(f64::INFINITY),
        "-Infinity" => Some(f64::NEG_INFINITY),
        _ => None,
    }
}

fn num_from_json(v: Option<&Value>) -> Option<f64> {
    match v {
        None => None,
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(raw)) => parse_special(raw),
        _ => None,
    }
}

fn special_name(x: f64) -> Option<&'static str> {
    if x.is_nan() {
        Some("NaN")
    } else if x == f64::INFINITY {
        Some("Infinity")
    } else if x == f64::NEG_INFINITY {
        Some("-Infinity")
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// math.f64_rounding
// ---------------------------------------------------------------------------

fn math_f64_rounding(vector: &Value) -> Outcome {
    let inputs = match vector.get("inputs") {
        Some(v) if v.is_object() => v,
        _ => return Outcome::Unsupported("missing inputs object".to_string()),
    };
    let expected = match vector.get("expected") {
        Some(v) if v.is_object() => v,
        _ => return Outcome::Unsupported("missing expected object".to_string()),
    };
    let op = match s(inputs, "op") {
        Some(op) => op,
        None => return Outcome::Unsupported("missing op".to_string()),
    };
    let x = if let Some(sp) = s(inputs, "special") {
        match parse_special(sp) {
            Some(v) => v,
            None => return Outcome::Unsupported(format!("unknown special value {sp}")),
        }
    } else {
        match num_from_json(inputs.get("x")) {
            Some(v) => v,
            None => return Outcome::Unsupported("missing numeric x".to_string()),
        }
    };
    let result = match op {
        "round" => js_round(x),
        "floor" => x.floor(),
        "ceil" => x.ceil(),
        other => return Outcome::Unsupported(format!("unknown op {other}")),
    };

    let mut diffs = Vec::new();
    if let Some(expected_special) = s(expected, "special") {
        let actual_special = special_name(result).unwrap_or("<finite>");
        cmp_s("special", expected_special, actual_special, &mut diffs);
    } else {
        match expected.get("value") {
            None | Some(Value::Null) => {
                diffs.push(format!("value: expected non-finite, actual {result}"));
            }
            Some(ev) => {
                if let Some(exp_i) = as_i64(ev) {
                    let actual_i = if result.is_finite()
                        && result.fract() == 0.0
                        && result >= i64::MIN as f64
                        && result <= i64::MAX as f64
                    {
                        Some(result as i64)
                    } else {
                        None
                    };
                    match actual_i {
                        Some(actual) => cmp_i("value", exp_i, actual, &mut diffs),
                        None => {
                            diffs.push(format!("value: expected integer {exp_i}, actual {result}"))
                        }
                    }
                } else if let Some(exp_f) = as_f64(ev) {
                    cmp_f("value", exp_f, result, &mut diffs);
                } else {
                    return Outcome::Unsupported("unsupported expected.value shape".to_string());
                }
            }
        }
        if let Some(expected_neg_zero) = expected.get("negativeZero").and_then(Value::as_bool) {
            let actual_neg_zero = result == 0.0 && result.is_sign_negative();
            cmp_b(
                "negativeZero",
                expected_neg_zero,
                actual_neg_zero,
                &mut diffs,
            );
        }
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// rng.roll_semantics
// ---------------------------------------------------------------------------

fn make_drop_group(overall: f64, weights: &[f64]) -> DropGroup {
    DropGroup {
        overall,
        stream_overall: overall,
        epic: false,
        has_adena: false,
        items: weights
            .iter()
            .enumerate()
            .map(|(idx, &w)| DropItemEntry {
                item_id: (idx as u32) + 1,
                min: 1,
                max: 1,
                chance: w,
            })
            .collect(),
    }
}

fn rng_roll_semantics(vector: &Value) -> Outcome {
    let inputs = match vector.get("inputs") {
        Some(v) if v.is_object() => v,
        _ => return Outcome::Unsupported("missing inputs object".to_string()),
    };
    let expected = match vector.get("expected") {
        Some(v) if v.is_object() => v,
        _ => return Outcome::Unsupported("missing expected object".to_string()),
    };
    let kind = match s(inputs, "kind") {
        Some(k) => k,
        None => return Outcome::Unsupported("missing inputs.kind".to_string()),
    };
    let mut diffs = Vec::new();
    match kind {
        "roll" => {
            let (Some(u), Some(chance), Some(inclusive)) =
                (f(inputs, "u"), f(inputs, "chance"), b(inputs, "inclusive"))
            else {
                return Outcome::Unsupported("roll needs u/chance/inclusive".to_string());
            };
            let hit = if inclusive { u <= chance } else { u < chance };
            match b(expected, "hit") {
                Some(exp) => cmp_b("hit", exp, hit, &mut diffs),
                None => return Outcome::Unsupported("roll expected.hit missing".to_string()),
            }
        }
        "group" => {
            let (Some(overall), Some(rate), Some(min_chance), Some(roll)) = (
                f(inputs, "overall"),
                f(inputs, "rate"),
                f(inputs, "minimumChance"),
                f(inputs, "roll"),
            ) else {
                return Outcome::Unsupported(
                    "group needs overall/rate/minimumChance/roll".to_string(),
                );
            };
            let (npc_level, killer_level) = if min_chance > 0.0 {
                if overall != 0.0 || (min_chance - MIN_DEEP_BLUE_CHANCE).abs() > 1e-12 {
                    return Outcome::Unsupported(
                        "group minimumChance shape outside deep-blue minimum contract".to_string(),
                    );
                }
                (1.0, 10.0) // gap 9 -> active deep blue with minimum chance 0.0001
            } else {
                (1.0, 1.0)
            };
            let rates = RateProfile {
                drop: rate,
                ..RateProfile::default()
            };
            let group = make_drop_group(overall, &[]);
            let rolls = [roll];
            let mut rng = SliceRng::new(&rolls, 0.0);
            let outcome =
                reward_group_roll(&group, false, npc_level, killer_level, &rates, &mut rng);
            if let Some(exp_chance) = f(expected, "chance") {
                cmp_f("chance", exp_chance, outcome.chance, &mut diffs);
            } else {
                return Outcome::Unsupported("group expected.chance missing".to_string());
            }
            if let Some(exp_hit) = b(expected, "hit") {
                cmp_b("hit", exp_hit, outcome.hit, &mut diffs);
            } else {
                return Outcome::Unsupported("group expected.hit missing".to_string());
            }
        }
        "hit" => {
            let (Some(accuracy), Some(evasion), Some(roll), Some(mode)) = (
                f(inputs, "accuracy"),
                f(inputs, "evasion"),
                f(inputs, "roll"),
                s(inputs, "mode"),
            ) else {
                return Outcome::Unsupported("hit needs accuracy/evasion/roll/mode".to_string());
            };
            let (chance, hit) = match mode {
                "cold" => {
                    let chance = cold_hit_chance(accuracy, evasion);
                    let rolls = [roll];
                    let mut rng = SliceRng::new(&rolls, 0.0);
                    let hit = hit_succeeds(accuracy, evasion, &mut rng);
                    (chance, hit)
                }
                "hot" => {
                    let ctx = inputs.get("context").and_then(Value::as_object);
                    let behind = ctx
                        .and_then(|c| c.get("behind"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let front = ctx
                        .and_then(|c| c.get("front"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let night = ctx
                        .and_then(|c| c.get("night"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let z_diff = f(inputs, "zDiff").unwrap_or(0.0);
                    let chance = hot_hit_chance(
                        accuracy,
                        evasion,
                        PositionContext {
                            behind,
                            front,
                            night,
                        },
                        z_diff,
                    );
                    // Hot melee hit roll: landed = chance >= rng.next_f64().
                    let hit = chance >= roll;
                    (chance, hit)
                }
                other => return Outcome::Unsupported(format!("unknown hit mode {other}")),
            };
            if let Some(exp_chance) = f(expected, "chance") {
                cmp_f("chance", exp_chance, chance, &mut diffs);
            } else {
                return Outcome::Unsupported("hit expected.chance missing".to_string());
            }
            if let Some(exp_hit) = b(expected, "hit") {
                cmp_b("hit", exp_hit, hit, &mut diffs);
            } else {
                return Outcome::Unsupported("hit expected.hit missing".to_string());
            }
        }
        "weighted" => {
            let Some(weights_v) = arr(inputs, "weights") else {
                return Outcome::Unsupported("weighted needs weights".to_string());
            };
            let weights: Vec<f64> = weights_v.iter().filter_map(as_f64).collect();
            if weights.len() != weights_v.len() {
                return Outcome::Unsupported("non-numeric weight".to_string());
            }
            let Some(roll) = f(inputs, "roll") else {
                return Outcome::Unsupported("weighted needs roll".to_string());
            };
            let group = make_drop_group(100.0, &weights);
            let total: f64 = group
                .items
                .iter()
                .map(|item| drop_item_selection_weight(&group, item, 1.0))
                .sum();
            let rolls = [roll];
            let mut rng = SliceRng::new(&rolls, 0.0);
            let selected = select_drop_item(&group, 1.0, &mut rng);
            let actual_index = selected.map(|idx| idx as i64);
            let expected_index = match expected.get("selectedIndex") {
                None | Some(Value::Null) => None,
                Some(v) => match as_i64(v) {
                    Some(idx) => Some(idx),
                    None => return Outcome::Unsupported("bad selectedIndex".to_string()),
                },
            };
            match (expected_index, actual_index) {
                (Some(exp), Some(act)) => cmp_i("selectedIndex", exp, act, &mut diffs),
                (None, None) => {}
                (exp, act) => diffs.push(format!(
                    "selectedIndex: expected {:?}, actual {:?}",
                    exp, act
                )),
            }
            if let Some(exp_total) = f(expected, "total") {
                cmp_f("total", exp_total, total, &mut diffs);
            } else {
                return Outcome::Unsupported("weighted expected.total missing".to_string());
            }
        }
        "remainder" => {
            let (Some(remainder), Some(roll)) = (f(inputs, "remainder"), f(inputs, "roll")) else {
                return Outcome::Unsupported("remainder needs remainder/roll".to_string());
            };
            let bonus = roll * 100.0 < remainder;
            match b(expected, "bonus") {
                Some(exp) => cmp_b("bonus", exp, bonus, &mut diffs),
                None => {
                    return Outcome::Unsupported("remainder expected.bonus missing".to_string())
                }
            }
        }
        "crit" => {
            let (Some(rate_permille), Some(roll)) = (f(inputs, "ratePermille"), f(inputs, "roll"))
            else {
                return Outcome::Unsupported("crit needs ratePermille/roll".to_string());
            };
            let rolls = [roll];
            let mut rng = SliceRng::new(&rolls, 0.0);
            let critical = cold_roll_critical(rate_permille, &mut rng);
            match b(expected, "critical") {
                Some(exp) => cmp_b("critical", exp, critical, &mut diffs),
                None => return Outcome::Unsupported("crit expected.critical missing".to_string()),
            }
        }
        other => return Outcome::Unsupported(format!("unknown rng kind {other}")),
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// data.c4_table_schema
// ---------------------------------------------------------------------------

fn repo_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    roots.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    roots
}

fn read_repo_text(rel: &str) -> Option<String> {
    for root in repo_roots() {
        let path = root.join(rel);
        if let Ok(text) = fs::read_to_string(&path) {
            return Some(text);
        }
    }
    None
}

fn read_repo_json(rel: &str) -> Option<Value> {
    let text = read_repo_text(rel)?;
    serde_json::from_str(&text).ok()
}

fn data_c4_table_schema(vector: &Value) -> Outcome {
    let inputs = match vector.get("inputs") {
        Some(v) if v.is_object() => v,
        _ => return Outcome::Unsupported("missing inputs object".to_string()),
    };
    let expected = match vector.get("expected") {
        Some(v) if v.is_object() => v,
        _ => return Outcome::Unsupported("missing expected object".to_string()),
    };
    let mut diffs = Vec::new();

    // Experience table schema.
    if let Some(table_path) = s(inputs, "table") {
        if table_path.ends_with("Experience/experience.json") {
            let Some(doc) = read_repo_json(table_path) else {
                return Outcome::Unsupported(format!("cannot read {table_path}"));
            };
            let levels: Vec<u64> = match doc.as_array() {
                Some(rows) => rows.iter().filter_map(Value::as_u64).collect(),
                None => return Outcome::Unsupported("experience table not an array".to_string()),
            };
            let exp_table = ExperienceTable::new(levels.clone());
            let length = exp_table.max_level() as u64;
            let first = levels.first().copied().unwrap_or(0);
            let last = levels.last().copied().unwrap_or(0);
            let strictly_increasing = levels.windows(2).all(|w| w[0] < w[1]);
            let max_allowed = maximum_allowed_experience(78, &levels);
            let cap_threshold = levels.get(78).copied();
            let level78_start = levels.get(77).copied();
            let mut check = |key: &str, actual: Value| match expected.get(key) {
                Some(exp) if exp == &actual => {}
                Some(exp) => diffs.push(format!("{key}: expected {exp}, actual {actual}")),
                None => diffs.push(format!("{key}: missing in expected")),
            };
            check("length", json!(length));
            check("first", json!(first));
            check("last", json!(last));
            check("strictlyIncreasing", json!(strictly_increasing));
            check("c4CapThreshold", json!(cap_threshold));
            check("c4MaxAllowedExp", json!(max_allowed));
            check("level78StartThreshold", json!(level78_start));
            return finish(diffs);
        }
        if table_path.ends_with("Pets/c4-stats.json") {
            let Some(doc) = read_repo_json(table_path) else {
                return Outcome::Unsupported(format!("cannot read {table_path}"));
            };
            let Some(rows) = doc.get("rows").and_then(Value::as_array) else {
                return Outcome::Unsupported("pet stats rows missing".to_string());
            };
            let mut per_npc: BTreeMap<i64, Vec<u64>> = BTreeMap::new();
            let mut max_exp_sentinel: BTreeMap<String, u64> = BTreeMap::new();
            for row in rows {
                let Some(npc_id) = row.get("npcId").and_then(Value::as_i64) else {
                    continue;
                };
                let level = row.get("level").and_then(Value::as_u64).unwrap_or(0);
                let exp = row.get("exp").and_then(Value::as_u64).unwrap_or(0);
                per_npc.entry(npc_id).or_default().push(level);
                if level == 81 {
                    max_exp_sentinel.insert(npc_id.to_string(), exp);
                }
            }
            let npc_ids: Vec<i64> = per_npc.keys().copied().collect();
            let rows_per_npc: BTreeMap<String, usize> = per_npc
                .iter()
                .map(|(id, levels)| (id.to_string(), levels.len()))
                .collect();
            let levels1to81 = per_npc.values().all(|levels| {
                let mut sorted = levels.clone();
                sorted.sort_unstable();
                sorted == (1..=81).collect::<Vec<u64>>()
            });
            let mut check = |key: &str, actual: Value| match expected.get(key) {
                Some(exp) if exp == &actual => {}
                Some(exp) => diffs.push(format!("{key}: expected {exp}, actual {actual}")),
                None => diffs.push(format!("{key}: missing in expected")),
            };
            check("rows", json!(rows.len()));
            check("npcIds", json!(npc_ids));
            check("rowsPerNpc", json!(rows_per_npc));
            check("levels1to81", json!(levels1to81));
            // The oracle pins a subset of NPC sentinels; verify every pinned key.
            let expected_sentinels = expected.get("maxExpSentinel").and_then(Value::as_object);
            match expected_sentinels {
                Some(exp_map) => {
                    for (npc_id, exp_val) in exp_map {
                        let actual = max_exp_sentinel.get(npc_id).map(|v| json!(v));
                        match actual {
                            Some(actual) if &actual == exp_val => {}
                            Some(actual) => diffs.push(format!(
                                "maxExpSentinel.{npc_id}: expected {exp_val}, actual {actual}"
                            )),
                            None => diffs.push(format!(
                                "maxExpSentinel.{npc_id}: expected {exp_val}, actual missing"
                            )),
                        }
                    }
                }
                None => diffs.push("maxExpSentinel: missing in expected".to_string()),
            }
            return finish(diffs);
        }
        if table_path.ends_with("Skills/Active/active.json") {
            let Some(doc) = read_repo_json(table_path) else {
                return Outcome::Unsupported(format!("cannot read {table_path}"));
            };
            let Some(rows) = doc.as_array() else {
                return Outcome::Unsupported("active skill table not an array".to_string());
            };
            let mut unique_ids: BTreeSet<i64> = BTreeSet::new();
            let mut by_id: BTreeMap<i64, &Value> = BTreeMap::new();
            for row in rows {
                if let Some(id) = row.get("selfId").and_then(Value::as_i64) {
                    unique_ids.insert(id);
                    by_id.insert(id, row);
                }
            }
            let powers = |id: i64| -> Vec<u64> {
                by_id
                    .get(&id)
                    .and_then(|row| row.get("levels"))
                    .and_then(Value::as_array)
                    .map(|levels| {
                        levels
                            .iter()
                            .filter_map(|l| l.get("power").and_then(Value::as_u64))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let level_power = |id: i64| -> Vec<Value> {
                by_id
                    .get(&id)
                    .and_then(|row| row.get("levels"))
                    .and_then(Value::as_array)
                    .map(|levels| {
                        levels
                            .iter()
                            .map(|l| {
                                json!({
                                    "level": l.get("level").and_then(Value::as_i64).unwrap_or(0),
                                    "power": l.get("power").and_then(Value::as_i64).unwrap_or(0),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let power_item = |id: i64| -> Vec<Value> {
                by_id
                    .get(&id)
                    .and_then(|row| row.get("levels"))
                    .and_then(Value::as_array)
                    .map(|levels| {
                        levels
                            .iter()
                            .map(|l| {
                                json!({
                                    "power": l.get("power").and_then(Value::as_i64).unwrap_or(0),
                                    "itemId": l.get("itemId").and_then(Value::as_i64).unwrap_or(0),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let mut check = |key: &str, actual: Value| match expected.get(key) {
                Some(exp) if exp == &actual => {}
                Some(exp) => diffs.push(format!("{key}: expected {exp}, actual {actual}")),
                None => diffs.push(format!("{key}: missing in expected")),
            };
            check("count", json!(rows.len()));
            check("uniqueIds", json!(unique_ids.len()));
            check("skill1016Powers", json!(powers(1016)));
            check("skill1254Powers", json!(powers(1254)));
            check("skill2014", json!(power_item(2014)));
            check("skill2049", json!(power_item(2049)));
            check("skill2062", json!(power_item(2062)));
            check("skill2167", json!(level_power(2167)));
            check("skill2179", json!(power_item(2179)));
            return finish(diffs);
        }
        if table_path.ends_with("Skills/Tree/tree.json") {
            let Some(doc) = read_repo_json(table_path) else {
                return Outcome::Unsupported(format!("cannot read {table_path}"));
            };
            let Some(classes) = doc.as_array() else {
                return Outcome::Unsupported("skill tree table not an array".to_string());
            };
            let mut distinct: BTreeSet<i64> = BTreeSet::new();
            let mut entries: u64 = 0;
            let mut p_min: Option<u64> = None;
            let mut p_max: Option<u64> = None;
            for class in classes {
                if let Some(skills) = class.get("skills").and_then(Value::as_array) {
                    for skill in skills {
                        entries += 1;
                        if let Some(id) = skill.get("selfId").and_then(Value::as_i64) {
                            distinct.insert(id);
                        }
                        if let Some(levels) = skill.get("levels").and_then(Value::as_array) {
                            for level in levels {
                                if let Some(p) = level.get("pLevel").and_then(Value::as_u64) {
                                    p_min = Some(p_min.map_or(p, |cur| cur.min(p)));
                                    p_max = Some(p_max.map_or(p, |cur| cur.max(p)));
                                }
                            }
                        }
                    }
                }
            }
            // Skill definitions across active/passive/switch tables.
            let mut defs: BTreeSet<i64> = BTreeSet::new();
            for path in [
                "data/Skills/Active/active.json",
                "data/Skills/Passive/passive.json",
                "data/Skills/Switch/switch.json",
            ] {
                let Some(def_doc) = read_repo_json(path) else {
                    return Outcome::Unsupported(format!("cannot read {path}"));
                };
                if let Some(rows) = def_doc.as_array() {
                    for row in rows {
                        if let Some(id) = row.get("selfId").and_then(Value::as_i64) {
                            defs.insert(id);
                        }
                    }
                }
            }
            let missing = distinct.difference(&defs).count() as u64;
            let mut check = |key: &str, actual: Value| match expected.get(key) {
                Some(exp) if exp == &actual => {}
                Some(exp) => diffs.push(format!("{key}: expected {exp}, actual {actual}")),
                None => diffs.push(format!("{key}: missing in expected")),
            };
            check("classes", json!(classes.len()));
            check("distinctSkillIds", json!(distinct.len()));
            check("entries", json!(entries));
            check("missingDefinitions", json!(missing));
            check("pLevelMin", json!(p_min));
            check("pLevelMax", json!(p_max));
            return finish(diffs);
        }
    }
    if let Some(manifest_path) = s(inputs, "manifest") {
        if manifest_path.ends_with("d2-baseline.json") {
            let Some(doc) = read_repo_json(manifest_path) else {
                return Outcome::Unsupported(format!("cannot read {manifest_path}"));
            };
            let baseline_id = doc.get("baselineId").cloned().unwrap_or(Value::Null);
            let source_files = doc
                .get("sourceFiles")
                .and_then(Value::as_object)
                .map(|m| m.len())
                .unwrap_or(0);
            let sections = doc
                .get("expected")
                .and_then(Value::as_object)
                .map(|m| m.len())
                .unwrap_or(0);
            let mut check = |key: &str, actual: Value| match expected.get(key) {
                Some(exp) if exp == &actual => {}
                Some(exp) => diffs.push(format!("{key}: expected {exp}, actual {actual}")),
                None => diffs.push(format!("{key}: missing in expected")),
            };
            check("baselineId", baseline_id);
            check("sourceFiles", json!(source_files));
            check("sections", json!(sections));
            return finish(diffs);
        }
    }
    Outcome::Unsupported(format!(
        "unsupported c4 table schema vector shape: {}",
        inputs
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rng_roll_semantics_hit_uses_c4_curve_and_30_pct_floor() {
        let cold_low = json!({
            "inputs": { "kind": "hit", "accuracy": 0.0, "evasion": 100.0, "roll": 0.30, "mode": "cold" },
            "expected": { "chance": 0.30, "hit": false }
        });
        let hot_night = json!({
            "inputs": {
                "kind": "hit",
                "accuracy": 80.0,
                "evasion": 100.0,
                "roll": 0.50,
                "mode": "hot",
                "context": { "behind": false, "front": true, "night": true },
                "zDiff": 0.0
            },
            "expected": { "chance": 0.5085375171909481, "hit": true }
        });
        let neg_old_floor = json!({
            "inputs": { "kind": "hit", "accuracy": 0.0, "evasion": 100.0, "roll": 0.20, "mode": "cold" },
            "expected": { "chance": 0.20, "hit": false }
        });
        assert_eq!(rng_roll_semantics(&cold_low), Outcome::Pass);
        assert_eq!(rng_roll_semantics(&hot_night), Outcome::Pass);
        assert!(matches!(rng_roll_semantics(&neg_old_floor), Outcome::Fail(_)));
    }
}
