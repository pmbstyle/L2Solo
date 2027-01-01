#![forbid(unsafe_code)]
//! Native Rust replacements for standalone repository CI checks:
//! - `--check-tables`: structural integrity validation for committed `data/Bots/*.json` tables
//! - `--check-syntax`: `node --check` syntax validation across remaining JS/CJS files
//! - `--check-ci-workflows`: CI workflow pin, concurrency, path-filter, and guard wiring lint
//! - `--check-pr-issue-tokens`: PR title/body/commit issue-token classifier and 25-case selftest

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DEFAULT_FORK_REPO: &str = "TON14/L2Solo";

const REQUIRED_BOT_TABLES: &[&str] = &[
    "data/Bots/spot-reward-npcs.json",
    "data/Bots/town-ways.json",
];
const OPTIONAL_SPOT_TABLE: &str = "data/Bots/spot-table.json";
const REQUIRED_SPOT_FIELDS: &[&str] = &[
    "minGap", "refGap", "kph", "busy", "deaths", "exp", "sp", "adena", "loot", "shots", "potions",
];

const SYNTAX_ROOTS: &[&str] = &["src", "scripts", "tests", "launcher"];
const SYNTAX_IGNORE_DIRS: &[&str] = &["node_modules", ".git", "dist", "runtime"];

const COMPOSITE_ACTIONS: &[&str] = &[
    ".github/actions/setup-node/action.yml",
    ".github/actions/setup-python/action.yml",
    ".github/actions/setup-lean/action.yml",
    ".github/actions/setup-aeneas/action.yml",
    ".github/actions/setup-rust/action.yml",
];

// =============================================================================
// 1. Bot table structural validator (`--check-tables`)
// =============================================================================

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TableCheckReport {
    pub ok: bool,
    pub strict: bool,
    pub fresh: Vec<String>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

fn is_finite_number(val: &Value) -> bool {
    match val {
        Value::Number(n) => n.as_f64().is_some_and(f64::is_finite),
        _ => false,
    }
}

fn as_finite_f64(val: &Value) -> Option<f64> {
    val.as_f64().filter(|f| f.is_finite())
}

fn is_js_integer(val: &Value) -> bool {
    if val.as_i64().is_some() || val.as_u64().is_some() {
        return true;
    }
    val.as_f64()
        .is_some_and(|f| f.is_finite() && f.fract() == 0.0)
}

fn is_schema_one(val: Option<&Value>) -> bool {
    val.and_then(as_finite_f64).is_some_and(|f| f == 1.0)
}

fn is_finite_coord_array(val: &Value, min_len: usize) -> bool {
    let Some(arr) = val.as_array() else {
        return false;
    };
    arr.len() >= min_len && arr.len() % 3 == 0 && arr.iter().all(is_finite_number)
}

fn validate_spot_reward_catalog(data: &Value, file: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let Some(obj) = data.as_object() else {
        errors.push(format!(
            "Bot table {file}: invalid or missing schema/rows (expected schema 1 and non-empty rows)."
        ));
        return errors;
    };
    let rows = match obj.get("rows").and_then(Value::as_array) {
        Some(r) if !r.is_empty() && is_schema_one(obj.get("schema")) => r,
        _ => {
            errors.push(format!(
                "Bot table {file}: invalid or missing schema/rows (expected schema 1 and non-empty rows)."
            ));
            return errors;
        }
    };

    for (i, row_val) in rows.iter().enumerate() {
        let Some(row) = row_val.as_array() else {
            errors.push(format!(
                "Bot table {file}: malformed spot composition at index {i}."
            ));
            break;
        };
        let spot_name = row.first().and_then(Value::as_str).filter(|s| !s.is_empty());
        let entries = row
            .get(1)
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty());
        let n2 = row.get(2).and_then(as_finite_f64).filter(|&v| v >= 0.0);
        let n3 = row.get(3).and_then(as_finite_f64).filter(|&v| v >= 0.0);
        let (Some(spot_name), Some(entries), Some(_), Some(_)) = (spot_name, entries, n2, n3) else {
            errors.push(format!(
                "Bot table {file}: malformed spot composition at index {i}."
            ));
            break;
        };
        if row.len() >= 5 && !as_finite_f64(&row[4]).is_some_and(|v| v >= 0.0) {
            errors.push(format!(
                "Bot table {file}: malformed spawnArea at spot '{spot_name}'."
            ));
            break;
        }
        let mut bad_entry = false;
        for entry_val in entries {
            let Some(entry) = entry_val.as_array() else {
                bad_entry = true;
                break;
            };
            if entry.len() < 2
                || !is_js_integer(&entry[0])
                || !as_finite_f64(&entry[0]).is_some_and(|v| v > 0.0)
                || !as_finite_f64(&entry[1]).is_some_and(|v| v > 0.0)
            {
                bad_entry = true;
                break;
            }
            if entry.len() >= 3 {
                let Some(pairs) = entry[2].as_array() else {
                    bad_entry = true;
                    break;
                };
                if pairs.iter().any(|p| {
                    let Some(pa) = p.as_array() else {
                        return true;
                    };
                    pa.len() < 2
                        || !as_finite_f64(&pa[0]).is_some_and(|v| v >= 1.0)
                        || !as_finite_f64(&pa[1]).is_some_and(|v| v >= 0.0)
                }) {
                    bad_entry = true;
                    break;
                }
            }
        }
        if bad_entry {
            errors.push(format!(
                "Bot table {file}: malformed NPC entry at spot '{spot_name}'."
            ));
            break;
        }
    }
    errors
}

fn validate_spot_table(data: &Value, file: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let Some(obj) = data.as_object() else {
        errors.push(format!(
            "Bot table {file}: invalid or missing header.schema (expected 1)."
        ));
        return errors;
    };
    let Some(header) = obj.get("header").and_then(Value::as_object) else {
        errors.push(format!(
            "Bot table {file}: invalid or missing header.schema (expected 1)."
        ));
        return errors;
    };
    if !is_schema_one(header.get("schema")) {
        errors.push(format!(
            "Bot table {file}: invalid or missing header.schema (expected 1)."
        ));
        return errors;
    }
    match header.get("generator").and_then(Value::as_str) {
        Some("scripts/generate-spot-table.js") => {}
        other => {
            let shown = other.unwrap_or("undefined");
            errors.push(format!(
                "Bot table {file}: unexpected header.generator '{shown}'."
            ));
        }
    }
    let inputs_ok = header
        .get("inputs")
        .and_then(Value::as_object)
        .is_some_and(|inputs| {
            inputs
                .get("bandLevels")
                .and_then(as_finite_f64)
                .is_some_and(|v| v > 0.0)
                && inputs
                    .get("maxLevel")
                    .and_then(as_finite_f64)
                    .is_some_and(|v| v > 0.0)
        });
    if !inputs_ok {
        errors.push(format!(
            "Bot table {file}: invalid or missing header.inputs (requires positive bandLevels and maxLevel)."
        ));
    }

    let roles = obj
        .get("roles")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty());
    let shots = obj
        .get("shots")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty());
    let gaps = obj
        .get("gaps")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty());
    let row_fields = obj
        .get("rowFields")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty());
    let curve_fields = obj
        .get("curveFields")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty());
    let spots = obj
        .get("spots")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty());
    let rows = obj
        .get("rows")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty());
    let curves = obj.get("curves").and_then(Value::as_object);

    if roles.is_none() {
        errors.push(format!("Bot table {file}: missing roles array."));
    }
    if shots.is_none() {
        errors.push(format!("Bot table {file}: missing shots array."));
    }
    if gaps.is_none() {
        errors.push(format!("Bot table {file}: missing gaps array."));
    }
    if row_fields.is_none() {
        errors.push(format!("Bot table {file}: missing rowFields array."));
    }
    if curve_fields.is_none() {
        errors.push(format!("Bot table {file}: missing curveFields array."));
    }
    if spots.is_none() {
        errors.push(format!("Bot table {file}: missing spots array."));
    }
    if rows.is_none() {
        errors.push(format!("Bot table {file}: missing rows array."));
    }
    if curves.is_none() {
        errors.push(format!("Bot table {file}: missing curves object."));
    }
    if !errors.is_empty() {
        return errors;
    }

    let (
        Some(roles),
        Some(shots),
        Some(gaps),
        Some(row_fields),
        Some(curve_fields),
        Some(spots),
        Some(rows),
        Some(curves),
    ) = (
        roles,
        shots,
        gaps,
        row_fields,
        curve_fields,
        spots,
        rows,
        curves,
    )
    else {
        return errors;
    };

    for req in REQUIRED_SPOT_FIELDS {
        if !row_fields.iter().any(|v| v.as_str() == Some(*req)) {
            errors.push(format!("Bot table {file}: rowFields missing '{req}'."));
        }
    }
    if rows.len() != spots.len() {
        errors.push(format!(
            "Bot table {file}: rows.length ({}) !== spots.length ({}).",
            rows.len(),
            spots.len()
        ));
    }
    if !errors.is_empty() {
        return errors;
    }

    let width = roles.len().saturating_mul(shots.len());
    let field_count = row_fields.len();
    let kph_idx = row_fields.iter().position(|v| v.as_str() == Some("kph"));
    let exp_idx = row_fields.iter().position(|v| v.as_str() == Some("exp"));
    let (Some(kph_idx), Some(exp_idx)) = (kph_idx, exp_idx) else {
        errors.push(format!("Bot table {file}: rowFields missing kph/exp."));
        return errors;
    };
    let mut huntable_rows: usize = 0;

    for (s, spot_val) in spots.iter().enumerate() {
        let Some(spot) = spot_val.as_array() else {
            errors.push(format!("Bot table {file}: malformed spot entry at index {s}."));
            break;
        };
        let Some(spot_name) = spot.first().and_then(Value::as_str).filter(|st| !st.is_empty())
        else {
            errors.push(format!("Bot table {file}: malformed spot entry at index {s}."));
            break;
        };
        if !spot.get(1).is_some_and(is_finite_number) {
            errors.push(format!("Bot table {file}: malformed spot entry at index {s}."));
            break;
        }
        let Some(row_set) = rows[s].as_array() else {
            errors.push(format!(
                "Bot table {file}: spot '{spot_name}' has non-array cells (expected {width})."
            ));
            break;
        };
        if row_set.len() != width {
            errors.push(format!(
                "Bot table {file}: spot '{spot_name}' has {} cells (expected {width}).",
                row_set.len()
            ));
            break;
        }
        let mut bad_row: Option<String> = None;
        for (c, cell) in row_set.iter().enumerate() {
            if cell.is_null() {
                continue;
            }
            let Some(row) = cell.as_array() else {
                bad_row = Some(format!("spot '{spot_name}' cell {c}"));
                break;
            };
            if row.len() != field_count
                || !row
                    .get(kph_idx)
                    .and_then(as_finite_f64)
                    .is_some_and(|v| v >= 0.0)
                || !row
                    .get(exp_idx)
                    .and_then(as_finite_f64)
                    .is_some_and(|v| v >= 0.0)
            {
                bad_row = Some(format!("spot '{spot_name}' cell {c}"));
                break;
            }
            huntable_rows += 1;
        }
        if let Some(where_bad) = bad_row {
            errors.push(format!("Bot table {file}: invalid row at {where_bad}."));
            break;
        }
    }
    if errors.is_empty() && huntable_rows == 0 {
        errors.push(format!("Bot table {file}: contains zero huntable rows."));
    }

    let gap_count = gaps.len();
    for role_val in roles {
        let role = role_val.as_str().unwrap_or("");
        let Some(by_band) = curves
            .get(role)
            .and_then(Value::as_object)
            .filter(|m| !m.is_empty())
        else {
            errors.push(format!(
                "Bot table {file}: missing curves for role '{role}'."
            ));
            break;
        };
        let mut bad_band: Option<String> = None;
        for (band, fields_val) in by_band {
            let Some(fields) = fields_val.as_object() else {
                bad_band = Some(format!("{role}:{band}"));
                break;
            };
            for cf_val in curve_fields {
                let cf = cf_val.as_str().unwrap_or("");
                let Some(values) = fields.get(cf).and_then(Value::as_array) else {
                    bad_band = Some(format!("{role}:{band}.{cf}"));
                    break;
                };
                if values.len() != gap_count
                    || values.iter().any(|v| !v.is_null() && !is_finite_number(v))
                    || (cf == "kph" && !values.iter().any(is_finite_number))
                {
                    bad_band = Some(format!("{role}:{band}.{cf}"));
                    break;
                }
            }
            if bad_band.is_some() {
                break;
            }
        }
        if let Some(bad) = bad_band {
            errors.push(format!("Bot table {file}: malformed curve {bad}."));
            break;
        }
    }
    errors
}

fn validate_town_ways(data: &Value, file: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let Some(obj) = data.as_object() else {
        errors.push(format!(
            "Bot table {file}: invalid or missing header.schema (expected 1)."
        ));
        return errors;
    };
    let Some(header) = obj.get("header").and_then(Value::as_object) else {
        errors.push(format!(
            "Bot table {file}: invalid or missing header.schema (expected 1)."
        ));
        return errors;
    };
    if !is_schema_one(header.get("schema")) {
        errors.push(format!(
            "Bot table {file}: invalid or missing header.schema (expected 1)."
        ));
        return errors;
    }
    match header.get("generator").and_then(Value::as_str) {
        Some("scripts/generate-town-ways.js") => {}
        other => {
            let shown = other.unwrap_or("undefined");
            errors.push(format!(
                "Bot table {file}: unexpected header.generator '{shown}'."
            ));
        }
    }
    let towns = obj
        .get("towns")
        .and_then(Value::as_object)
        .filter(|m| !m.is_empty());
    let ways = obj
        .get("ways")
        .and_then(Value::as_object)
        .filter(|m| !m.is_empty());
    if towns.is_none() {
        errors.push(format!("Bot table {file}: missing or empty towns map."));
    }
    if ways.is_none() {
        errors.push(format!("Bot table {file}: missing or empty ways map."));
    }
    if !errors.is_empty() {
        return errors;
    }
    let (Some(towns), Some(ways)) = (towns, ways) else {
        return errors;
    };

    for (town_key, town_val) in towns {
        let Some(town) = town_val.as_object() else {
            errors.push(format!("Bot table {file}: malformed town '{town_key}'."));
            break;
        };
        if let Some(spurs_val) = town.get("spurs") {
            let Some(spurs) = spurs_val.as_array() else {
                errors.push(format!(
                    "Bot table {file}: town '{town_key}' spurs is not an array."
                ));
                break;
            };
            let mut bad_spur = false;
            for spur_val in spurs {
                let Some(spur) = spur_val.as_object() else {
                    bad_spur = true;
                    break;
                };
                if !spur
                    .get("points")
                    .is_some_and(|v| is_finite_coord_array(v, 3))
                {
                    bad_spur = true;
                    break;
                }
                if let Some(to_npc) = spur.get("toNpc") {
                    let Some(arr) = to_npc.as_array() else {
                        bad_spur = true;
                        break;
                    };
                    if !arr.is_empty() && !is_finite_coord_array(to_npc, 3) {
                        bad_spur = true;
                        break;
                    }
                }
                if let Some(at) = spur.get("at") {
                    if !is_finite_coord_array(at, 3) {
                        bad_spur = true;
                        break;
                    }
                }
            }
            if bad_spur {
                errors.push(format!(
                    "Bot table {file}: town '{town_key}' has malformed spur coordinates."
                ));
                break;
            }
        }
    }

    for (spot_id, way_val) in ways {
        let Some(way) = way_val.as_object() else {
            errors.push(format!(
                "Bot table {file}: malformed way for spot '{spot_id}'."
            ));
            break;
        };
        let town_ok = way
            .get("town")
            .and_then(Value::as_str)
            .is_some_and(|t| towns.contains_key(t));
        if !town_ok || !way.get("out").is_some_and(|v| is_finite_coord_array(v, 6)) {
            errors.push(format!(
                "Bot table {file}: malformed way for spot '{spot_id}'."
            ));
            break;
        }
        if let Some(back) = way.get("back") {
            let Some(arr) = back.as_array() else {
                errors.push(format!(
                    "Bot table {file}: malformed back path for spot '{spot_id}'."
                ));
                break;
            };
            if !arr.is_empty() && !is_finite_coord_array(back, 6) {
                errors.push(format!(
                    "Bot table {file}: malformed back path for spot '{spot_id}'."
                ));
                break;
            }
        }
        if let Some(spurs_val) = way.get("spurs") {
            let bad = match spurs_val.as_array() {
                Some(spurs) => spurs.iter().any(|s| {
                    !s.as_object()
                        .and_then(|o| o.get("points"))
                        .is_some_and(|p| is_finite_coord_array(p, 3))
                }),
                None => true,
            };
            if bad {
                errors.push(format!(
                    "Bot table {file}: malformed spot spurs for spot '{spot_id}'."
                ));
                break;
            }
        }
    }
    errors
}

fn validate_hunt_table(data: &Value, file: &str) -> Vec<String> {
    let valid = data
        .as_object()
        .and_then(|o| o.get("header"))
        .and_then(Value::as_object)
        .is_some_and(|h| {
            is_schema_one(h.get("schema"))
                && h.get("generator").and_then(Value::as_str)
                    == Some("scripts/hunt-tables/build.js")
        });
    if valid {
        Vec::new()
    } else {
        vec![format!(
            "Bot table {file}: invalid header (expected schema 1 from scripts/hunt-tables/build.js)."
        )]
    }
}

fn hunt_files(root: &Path) -> Vec<String> {
    let hunt_dir = root.join("data").join("Bots").join("hunt");
    let Ok(entries) = fs::read_dir(hunt_dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".json") {
                Some(format!("data/Bots/hunt/{name}"))
            } else {
                None
            }
        })
        .collect();
    out.sort();
    out
}

fn parse_json_file(root: &Path, rel: &str) -> Result<Value, String> {
    let raw = fs::read_to_string(root.join(rel))
        .map_err(|e| format!("Bot table {rel}: unreadable JSON ({e})."))?;
    serde_json::from_str(&raw).map_err(|e| format!("Bot table {rel}: unreadable JSON ({e})."))
}

pub fn check_tables(root: &Path, strict: bool) -> TableCheckReport {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut fresh = Vec::new();

    for &file in REQUIRED_BOT_TABLES {
        let full = root.join(file);
        if !full.exists() {
            let rebuild = if file == "data/Bots/town-ways.json" {
                "tables/ways/$sha"
            } else {
                "tables/spot/$sha"
            };
            let msg = format!(
                "Bot table {file} is missing. Rebuild with `npm run tables -- --force` or {rebuild}."
            );
            if strict {
                errors.push(msg);
            } else {
                warnings.push(msg);
            }
            continue;
        }
        match parse_json_file(root, file) {
            Err(e) => errors.push(e),
            Ok(data) => {
                let found = if file == "data/Bots/spot-reward-npcs.json" {
                    validate_spot_reward_catalog(&data, file)
                } else {
                    validate_town_ways(&data, file)
                };
                if found.is_empty() {
                    fresh.push(file.to_string());
                } else {
                    errors.extend(found);
                }
            }
        }
    }

    if root.join(OPTIONAL_SPOT_TABLE).exists() {
        match parse_json_file(root, OPTIONAL_SPOT_TABLE) {
            Err(e) => errors.push(e),
            Ok(data) => {
                let found = validate_spot_table(&data, OPTIONAL_SPOT_TABLE);
                if found.is_empty() {
                    fresh.push(OPTIONAL_SPOT_TABLE.to_string());
                } else {
                    errors.extend(found);
                }
            }
        }
    }

    for file in hunt_files(root) {
        match parse_json_file(root, &file) {
            Err(e) => errors.push(e),
            Ok(data) => {
                let found = validate_hunt_table(&data, &file);
                if found.is_empty() {
                    fresh.push(file);
                } else {
                    errors.extend(found);
                }
            }
        }
    }

    TableCheckReport {
        ok: errors.is_empty(),
        strict,
        fresh,
        warnings,
        errors,
    }
}

// =============================================================================
// 2. JavaScript syntax checker (`--check-syntax`)
// =============================================================================

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyntaxCheckReport {
    pub ok: bool,
    pub checked_files: usize,
    pub failed_file: Option<String>,
    pub error: Option<String>,
}

fn collect_js_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("Failed to read directory {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed to read entry in {}: {e}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if SYNTAX_IGNORE_DIRS.contains(&name.as_str()) {
            continue;
        }
        let full = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| format!("Failed to stat {}: {e}", full.display()))?;
        if file_type.is_dir() {
            collect_js_files(&full, out)?;
        } else if file_type.is_file() && (name.ends_with(".js") || name.ends_with(".cjs")) {
            out.push(full);
        }
    }
    Ok(())
}

fn format_syntax_rel_path(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/")
}

pub fn check_syntax(root: &Path) -> SyntaxCheckReport {
    let mut files = Vec::new();
    for &sub in SYNTAX_ROOTS {
        let dir = root.join(sub);
        if dir.is_dir() {
            if let Err(err) = collect_js_files(&dir, &mut files) {
                return SyntaxCheckReport {
                    ok: false,
                    checked_files: 0,
                    failed_file: None,
                    error: Some(err),
                };
            }
        }
    }
    files.sort();

    let node_bin = std::env::var_os("NODE_BIN")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "node".into());

    for file in &files {
        let output = match Command::new(&node_bin)
            .arg("--check")
            .arg(file)
            .current_dir(root)
            .output()
        {
            Ok(o) => o,
            Err(err) => {
                let rel = format_syntax_rel_path(root, file);
                return SyntaxCheckReport {
                    ok: false,
                    checked_files: files.len(),
                    failed_file: Some(rel.clone()),
                    error: Some(format!(
                        "Failed to spawn {} --check {rel}: {err}",
                        node_bin.to_string_lossy()
                    )),
                };
            }
        };
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let detail = if !stderr.is_empty() { stderr } else { stdout };
            let rel = format_syntax_rel_path(root, file);
            return SyntaxCheckReport {
                ok: false,
                checked_files: files.len(),
                failed_file: Some(rel.clone()),
                error: Some(format!(
                    "node --check failed for {rel} (status {}): {detail}",
                    output.status
                )),
            };
        }
    }

    SyntaxCheckReport {
        ok: true,
        checked_files: files.len(),
        failed_file: None,
        error: None,
    }
}

// =============================================================================
// 3. CI workflow consistency lint (`--check-ci-workflows`)
// =============================================================================

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkflowCheckReport {
    pub ok: bool,
    pub workflow_count: usize,
    pub composite_count: usize,
    pub infos: Vec<String>,
    pub errors: Vec<String>,
}

fn is_exact_semver(s: &str) -> bool {
    let mut parts = s.split('.');
    let (Some(a), Some(b), Some(c), None) = (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    [a, b, c]
        .iter()
        .all(|p| !p.is_empty() && p.bytes().all(|ch| ch.is_ascii_digit()))
}

fn extract_quoted_field(text: &str, key_prefix: &str, quote: char) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix(key_prefix) {
            let rest = rest.trim_start();
            if let Some(inner) = rest.strip_prefix(quote) {
                if let Some(end) = inner.find(quote) {
                    return Some(inner[..end].to_string());
                }
            }
        }
    }
    None
}

fn extract_top_level_toml_value(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        let Some(after_key) = line.strip_prefix(key) else {
            continue;
        };
        let rest = after_key.trim_start();
        let Some(after_eq) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = after_eq.trim_start();
        if let Some(inner) = rest.strip_prefix('"') {
            if let Some(end) = inner.find('"') {
                return Some(inner[..end].to_string());
            }
        }
    }
    None
}

fn is_pr_workflow(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    let Some(on_idx) = lines.iter().position(|l| {
        l.strip_prefix("on:")
            .is_some_and(|rest| rest.trim().is_empty() || rest.trim() == "pull_request:")
    }) else {
        return false;
    };
    if lines[on_idx].trim_end() == "on: pull_request:" {
        return true;
    }
    for line in &lines[on_idx + 1..] {
        if line.starts_with("  pull_request:") {
            return true;
        }
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('#') && !line.starts_with(' ') {
            break;
        }
    }
    false
}

fn extract_uses_refs(text: &str) -> Vec<String> {
    let mut refs = Vec::new();
    let mut search = text;
    while let Some(pos) = search.find("uses:") {
        let after = &search[pos + "uses:".len()..];
        let trimmed = after.trim_start();
        let end = trimmed
            .find(|c: char| c.is_whitespace() || c == '#')
            .unwrap_or(trimmed.len());
        if end > 0 {
            refs.push(trimmed[..end].to_string());
        }
        let consumed = after.len().saturating_sub(trimmed.len()).saturating_add(end);
        search = &after[consumed.min(after.len())..];
    }
    refs
}

fn job_block(text: &str, job_name: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let header = format!("  {job_name}:");
    let Some(start) = lines.iter().position(|&l| l == header) else {
        return String::new();
    };
    let mut end = lines.len();
    for (i, line) in lines.iter().enumerate().skip(start + 1) {
        if is_two_space_job_header(line).is_some() {
            end = i;
            break;
        }
    }
    lines[start..end].join("\n")
}

fn is_two_space_job_header(line: &str) -> Option<&str> {
    let after = line.strip_prefix("  ")?;
    let name = after.strip_suffix(':')?;
    if !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        Some(name)
    } else {
        None
    }
}

fn is_timeout_minutes_line(line: &str) -> bool {
    let Some(after) = line.strip_prefix("    timeout-minutes:") else {
        return false;
    };
    let trimmed = after.trim_start();
    !trimmed.is_empty() && trimmed.bytes().next().is_some_and(|b| b.is_ascii_digit())
}

fn non_comment_lines(text: &str) -> String {
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

fn has_floating_node_22(line: &str) -> bool {
    let Some(idx) = line.find("node-version:") else {
        return false;
    };
    let val = line[idx + "node-version:".len()..].trim();
    matches!(val, "22" | "'22'" | "\"22\"")
}

fn has_bad_action_ref(r: &str) -> bool {
    let Some((_, suffix)) = r.rsplit_once('@') else {
        return false;
    };
    matches!(
        suffix.to_ascii_lowercase().as_str(),
        "main" | "master" | "head" | "latest"
    )
}

fn has_pull_requests_read_in_permissions(block: &str) -> bool {
    let Some(perm_idx) = block.find("permissions:") else {
        return false;
    };
    block[perm_idx..]
        .lines()
        .skip(1)
        .any(|l| l.trim() == "pull-requests: read")
}

fn has_cancel_in_progress(text: &str, expected: bool) -> bool {
    text.lines().any(|line| {
        line.find("cancel-in-progress:").is_some_and(|pos| {
            let val = line[pos + "cancel-in-progress:".len()..].trim();
            val.starts_with(if expected { "true" } else { "false" })
        })
    })
}

pub fn check_ci_workflows(root: &Path) -> WorkflowCheckReport {
    let mut errors = Vec::new();
    let mut infos = Vec::new();

    let read_rel = |rel: &str| fs::read_to_string(root.join(rel)).unwrap_or_default();
    let exists_rel = |rel: &str| root.join(rel).exists();

    // 1. Single-source pins.
    if !exists_rel(".node-version") {
        errors.push("missing .node-version (single source for the Node runtime pin)".to_string());
    } else {
        let node_version = read_rel(".node-version").trim().to_string();
        if !is_exact_semver(&node_version) {
            errors.push(format!(
                ".node-version must be an exact x.y.z version, got {node_version}"
            ));
        }
        let pkg: Value = serde_json::from_str(&read_rel("package.json")).unwrap_or(Value::Null);
        let launcher_pkg: Value =
            serde_json::from_str(&read_rel("launcher/package.json")).unwrap_or(Value::Null);
        let pkg_ver = pkg
            .get("l2soloRelease")
            .and_then(|v| v.get("runtimeVersion"))
            .and_then(Value::as_str);
        if pkg_ver != Some(node_version.as_str()) {
            errors.push(format!(
                "package.json l2soloRelease.runtimeVersion ({}) != .node-version ({node_version})",
                pkg_ver.unwrap_or("undefined")
            ));
        }
        let launcher_ver = launcher_pkg
            .get("serverRuntimeVersion")
            .and_then(Value::as_str);
        if launcher_ver != Some(node_version.as_str()) {
            errors.push(format!(
                "launcher/package.json serverRuntimeVersion ({}) != .node-version ({node_version})",
                launcher_ver.unwrap_or("undefined")
            ));
        }
        if node_version != "22.23.0" {
            errors.push(format!(
                ".node-version expected 22.23.0 for this hardening pass, got {node_version}"
            ));
        }
        infos.push(format!(
            ".node-version = {node_version} (matches package.json + launcher/package.json)"
        ));
    }

    for &rel in COMPOSITE_ACTIONS {
        if !exists_rel(rel) {
            errors.push(format!("missing composite action {rel}"));
        }
    }

    let read_composite = |name: &str| {
        let rel = format!(".github/actions/{name}/action.yml");
        if exists_rel(&rel) {
            read_rel(&rel)
        } else {
            String::new()
        }
    };

    if exists_rel(".github/actions/setup-lean/action.yml") {
        let lean = read_composite("setup-lean");
        if !lean.contains("default: '4.36.0'") {
            errors.push("setup-lean composite must pin Lean default 4.36.0".to_string());
        }
        if !lean.contains("actions/cache@v4") {
            errors.push("setup-lean composite must cache ~/.elan".to_string());
        }
        infos.push("Lean pin: 4.36.0 (composite, cached ~/.elan)".to_string());
    }

    if exists_rel(".github/actions/setup-aeneas/action.yml") {
        let aeneas = read_composite("setup-aeneas");
        if !aeneas.contains("default: 'nightly-2026.12.11-0a8562f'") {
            errors.push(
                "setup-aeneas composite must default to Aeneas nightly-2026.12.11-0a8562f"
                    .to_string(),
            );
        }
        if !aeneas.contains("default: '3f69bd9f4c823f77943875ae377a43b7e2c3117a'") {
            errors.push(
                "setup-aeneas composite must pin Charon commit 3f69bd9f4c823f77943875ae377a43b7e2c3117a"
                    .to_string(),
            );
        }
        if !aeneas.contains("actions/cache@v4") {
            errors.push("setup-aeneas composite must cache the pinned toolchain".to_string());
        }
        let installer = if exists_rel("verification/install-toolchain.sh") {
            read_rel("verification/install-toolchain.sh")
        } else {
            String::new()
        };
        if !installer.contains("nightly-2026.12.11-0a8562f") {
            errors.push(
                "verification/install-toolchain.sh Aeneas default drifted from composite pin"
                    .to_string(),
            );
        }
        if !installer.contains("3f69bd9f4c823f77943875ae377a43b7e2c3117a") {
            errors.push(
                "verification/install-toolchain.sh Charon default drifted from composite pin"
                    .to_string(),
            );
        }
        if !installer.contains("EXPECTED_CHARON_COMMIT=\"${EXPECTED_CHARON_COMMIT:-") {
            errors.push(
                "install-toolchain.sh must allow EXPECTED_CHARON_COMMIT override from the composite action"
                    .to_string(),
            );
        }
        infos.push(
            "Aeneas pin: nightly-2026.12.11-0a8562f + Charon 3f69bd9f... (composite + install-toolchain.sh)"
                .to_string(),
        );
    }

    if exists_rel(".github/actions/setup-rust/action.yml") {
        let rust = read_composite("setup-rust");
        if !rust.contains("default: '1.100.1'") {
            errors.push("setup-rust composite must pin stable default 1.100.1".to_string());
        }
        if !rust.contains("nightly-2026-11-25") {
            errors.push(
                "setup-rust composite must document/accept Charon nightly-2026-11-25".to_string(),
            );
        }
        if !rust.contains("Swatinem/rust-cache@v2") {
            errors.push("setup-rust composite must enable Swatinem/rust-cache".to_string());
        }
        if let Some(pinned) = extract_quoted_field(&rust, "default:", '\'') {
            if exists_rel("Cargo.toml") {
                let cargo_toml = read_rel("Cargo.toml");
                match extract_top_level_toml_value(&cargo_toml, "rust-version") {
                    None => errors.push(format!(
                        "Cargo.toml [workspace.package] is missing rust-version (expected {pinned})"
                    )),
                    Some(rv) if rv != pinned => errors.push(format!(
                        "Cargo.toml [workspace.package] rust-version ({rv}) drifted from setup-rust pin ({pinned})"
                    )),
                    Some(_) => {}
                }
            }
            if exists_rel("clippy.toml") {
                let clippy_toml = read_rel("clippy.toml");
                match extract_top_level_toml_value(&clippy_toml, "msrv") {
                    None => errors.push(format!("clippy.toml is missing msrv (expected {pinned})")),
                    Some(msrv) if msrv != pinned => errors.push(format!(
                        "clippy.toml msrv ({msrv}) drifted from setup-rust pin ({pinned})"
                    )),
                    Some(_) => {}
                }
            }
        }
        let extract = if exists_rel("verification/aeneas/extract-lean.sh") {
            read_rel("verification/aeneas/extract-lean.sh")
        } else {
            String::new()
        };
        if !extract.contains("nightly-2026-11-25") {
            errors.push(
                "verification/aeneas/extract-lean.sh RUSTUP_TOOLCHAIN default drifted from Charon nightly-2026-11-25"
                    .to_string(),
            );
        }
        infos.push(
            "Rust pin: stable 1.100.1 + Charon nightly-2026-11-25 (composite, rust-cache, Cargo.toml/clippy.toml MSRV)"
                .to_string(),
        );
    }

    if exists_rel(".github/actions/setup-python/action.yml") {
        let py = read_composite("setup-python");
        if !py.contains("default: '3.14'") {
            errors.push("setup-python composite must pin Python 3.14".to_string());
        }
        infos.push("Python pin: 3.14 (composite)".to_string());
    }

    if exists_rel(".github/actions/setup-node/action.yml") {
        let node = read_composite("setup-node");
        if !node.contains("node-version-file: .node-version") {
            errors.push("setup-node composite must read .node-version".to_string());
        }
        if !node.contains("actions/setup-node@v4") {
            errors.push("setup-node composite must use actions/setup-node@v4".to_string());
        }
        infos.push("Node pin: .node-version via setup-node composite".to_string());
    }

    // 2. Workflow checks.
    let workflow_dir = root.join(".github/workflows");
    let mut workflow_files = Vec::new();
    if let Ok(entries) = fs::read_dir(&workflow_dir) {
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".yml") || name.ends_with(".yaml") {
                workflow_files.push(name);
            }
        }
    }
    workflow_files.sort();
    if workflow_files.is_empty() {
        errors.push("no workflow files found under .github/workflows".to_string());
    }

    let mut workflows = BTreeMap::new();
    for file in &workflow_files {
        let text = fs::read_to_string(workflow_dir.join(file)).unwrap_or_default();
        workflows.insert(file.clone(), text);
    }

    for (file, text) in &workflows {
        for r in extract_uses_refs(text) {
            if has_bad_action_ref(&r) {
                errors.push(format!("{file}: action ref must be a version tag/SHA, got {r}"));
            }
            if r.starts_with("actions/setup-node@") {
                errors.push(format!(
                    "{file}: use ./.github/actions/setup-node instead of actions/setup-node directly"
                ));
            }
            if r.starts_with("actions/setup-python@") {
                errors.push(format!(
                    "{file}: use ./.github/actions/setup-python instead of actions/setup-python directly"
                ));
            }
        }

        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            if line.trim_start().starts_with("node-version:") {
                let start = i.saturating_sub(4);
                let context = lines[start..i].join("\n");
                if !context.contains("uses: ./.github/actions/setup-node") {
                    errors.push(format!(
                        "{file}:{}: node-version must not be hardcoded in workflows; use the setup-node composite (.node-version)",
                        i + 1
                    ));
                }
                if has_floating_node_22(line) {
                    errors.push(format!(
                        "{file}:{}: floating Node 22 pin is forbidden (use .node-version composite)",
                        i + 1
                    ));
                }
            }
        }

        if is_pr_workflow(text) {
            if !lines.iter().any(|l| l.starts_with("concurrency:")) {
                errors.push(format!("{file}: PR workflow missing concurrency group"));
            }
            if !has_cancel_in_progress(text, true) {
                errors.push(format!(
                    "{file}: PR workflow must set cancel-in-progress: true"
                ));
            }
            if lines.iter().any(|l| l.starts_with("    paths:")) {
                let mut path_lines = Vec::new();
                let mut in_paths = false;
                let mut path_indent = 0usize;
                for line in &lines {
                    let trimmed = line.trim();
                    if trimmed == "paths:" {
                        in_paths = true;
                        path_indent = line.len() - line.trim_start().len();
                        continue;
                    }
                    if in_paths {
                        let indent = line.len() - line.trim_start().len();
                        if trimmed.starts_with("- ") && indent > path_indent {
                            path_lines.push(trimmed);
                        } else if trimmed.is_empty() {
                            continue;
                        } else if indent <= path_indent {
                            break;
                        }
                    }
                }
                if !path_lines.contains(&"- '.github/actions/**'") {
                    errors.push(format!(
                        "{file}: PR path filter must include .github/actions/** (toolchain-pin changes)"
                    ));
                }
                if !path_lines.contains(&"- '.node-version'") {
                    errors.push(format!(
                        "{file}: PR path filter must include .node-version (single-source Node pin)"
                    ));
                }
            }
            infos.push(format!("{file}: pull_request concurrency + path filter checked"));
        }

        match lines.iter().position(|l| l.trim_end() == "jobs:") {
            None => errors.push(format!("{file}: missing jobs section")),
            Some(job_start) => {
                let mut jobs: Vec<(&str, usize)> = Vec::new();
                for (i, line) in lines.iter().enumerate().skip(job_start + 1) {
                    if let Some(name) = is_two_space_job_header(line) {
                        jobs.push((name, i));
                    }
                }
                for (j, (name, start_line)) in jobs.iter().enumerate() {
                    let start = start_line + 1;
                    let end = if j + 1 < jobs.len() {
                        jobs[j + 1].1
                    } else {
                        lines.len()
                    };
                    if !lines[start..end].iter().any(|l| is_timeout_minutes_line(l)) {
                        errors.push(format!("{file}: job {name} is missing timeout-minutes"));
                    }
                }
                infos.push(format!("{file}: {} job(s) have timeout-minutes", jobs.len()));
            }
        }
    }

    if !workflows.is_empty() {
        let wf = |name: &str| workflows.get(name).map(String::as_str).unwrap_or("");

        // c4-verification.yml
        let c4v = wf("c4-verification.yml");
        if c4v.is_empty() {
            errors.push("missing c4-verification.yml".to_string());
        } else {
            for deleted in [
                "verification/c4/check-reference-status.mjs",
                "verification/c4/check-runtime-target-matrix.mjs",
                "verification/c4/gen-crosscutting-catalog.mjs",
                "verification/c4/gen-depth-matrix.mjs",
                "verification/c4/data-audit/check_item_inventory_integrity.mjs",
                "verification/c4/data-audit/check_d2_reconciliation.mjs",
                "verification/c4/data-audit/check_economy_no_arbitrage.mjs",
            ] {
                if c4v.contains(deleted) {
                    errors.push(format!(
                        "c4-verification.yml must not reference deleted legacy script {deleted}; use native l2-base-c4-verifier"
                    ));
                }
            }
            for needle in [
                "uses: ./.github/actions/setup-rust",
                "cargo build --release --locked -p l2-base-c4-verifier",
                "./target/release/l2-base-c4-verifier --c4-reference-status --check",
                "./target/release/l2-base-c4-verifier --c4-reference-status --selftest",
                "./target/release/l2-base-c4-verifier --c4-runtime-target-matrix --check",
                "./target/release/l2-base-c4-verifier --c4-runtime-target-matrix --selftest",
                "uses: ./.github/actions/setup-lean",
                "uses: ./.github/actions/setup-python",
                "uses: ./.github/actions/setup-node",
                "uses: ./.github/actions/setup-aeneas",
                "bash verification/check-proofs.sh c4-spec",
                "bash verification/check-proofs.sh c4-refinement",
                "L2_VERIFIER_BIN: ./target/release/l2-base-c4-verifier",
                "node verification/c4/gen-oracle-vectors.mjs --check",
                "crates/l2-base-c4-verifier/Cargo.toml",
                "crates/l2-base-c4-verifier/src/cli.rs",
                "crates/l2-base-c4-verifier/src/lib.rs",
                "crates/l2-base-c4-verifier/src/main.rs",
                "crates/l2-base-c4-verifier/src/c4_checks/**",
                "./target/release/l2-base-c4-verifier --c4-crosscutting-catalog --check",
                "python3 verification/c4/check-citations.py --check",
                "python3 verification/c4/check-jsref-symbols.py --check",
                "python3 verification/c4/check-coverage.py --check",
                "./target/release/l2-base-c4-verifier --c4-depth-matrix --check",
                "python3 verification/c4/check-depth.py --check --strict",
                "python3 verification/c4/check-theorem-audits.py --check",
                "./target/release/l2-base-c4-verifier --c4-item-integrity --check",
                "./target/release/l2-base-c4-verifier --c4-d2-reconciliation --check",
                "./target/release/l2-base-c4-verifier --c4-economy-no-arbitrage --selftest",
                "./target/release/l2-base-c4-verifier --c4-economy-no-arbitrage --check",
            ] {
                if !c4v.contains(needle) {
                    errors.push(format!(
                        "c4-verification.yml missing required wiring: {needle}"
                    ));
                }
            }
            for job in ["c4-spec", "c4-refinement"] {
                let block = job_block(c4v, job);
                if block.is_empty() {
                    errors.push(format!("c4-verification.yml missing job {job}"));
                    continue;
                }
                if !block.contains("uses: ./.github/actions/setup-python") {
                    errors.push(format!(
                        "c4-verification.yml job {job} must set up pinned Python 3.14 (setup-python)"
                    ));
                }
                if !block.contains("uses: ./.github/actions/setup-lean") {
                    errors.push(format!(
                        "c4-verification.yml job {job} must set up pinned Lean 4.36.0 (setup-lean)"
                    ));
                }
            }
            let spec_block = job_block(c4v, "c4-spec");
            let guard_idx = spec_block.find("l2-base-c4-verifier --c4-reference-status --check");
            let lean_idx = spec_block.find("verification/check-proofs.sh c4-spec");
            let rust_setup_idx = spec_block.find("uses: ./.github/actions/setup-rust");
            let py_setup_idx = spec_block.find("uses: ./.github/actions/setup-python");
            let lean_setup_idx = spec_block.find("uses: ./.github/actions/setup-lean");
            match (guard_idx, lean_idx) {
                (Some(g), Some(l)) if g <= l => {}
                _ => errors.push(
                    "c4-verification.yml should run the stale-reference guard before the c4-spec Lean build (fail fast)"
                        .to_string(),
                ),
            }
            match (rust_setup_idx, py_setup_idx, lean_setup_idx, guard_idx) {
                (Some(r), Some(p), Some(l), Some(g)) if g >= r && g <= p && g <= l => {}
                _ => errors.push(
                    "c4-verification.yml c4-spec should run the native Rust stale-reference guard after setup-rust and before setup-python/setup-lean (fail fast)"
                        .to_string(),
                ),
            }
            if !c4v.lines().any(|l| {
                l.find("fetch-depth:")
                    .is_some_and(|pos| l[pos + "fetch-depth:".len()..].trim() == "0")
            }) {
                errors.push("c4-verification.yml must keep fetch-depth: 0".to_string());
            }
            infos.push(
                "c4-verification.yml: native Rust stale-reference guard (--check + --selftest) wired into c4-spec after setup-rust and before setup-python/setup-lean/Lean build; full C4 check list + strict depth covered"
                    .to_string(),
            );
        }

        // pr-checks.yml (4 parallel jobs: workspace-tests incl. native workflow/syntax/table lint + recipe-e2e + base-game + live-smokes)
        let pr = wf("pr-checks.yml");
        if pr.is_empty() {
            errors.push("missing pr-checks.yml".to_string());
        } else {
            if pr.contains("issue-token-guard:") || pr.contains("check-pr-issue-tokens.js") {
                errors.push(
                    "pr-checks.yml must not run the issue-token guard; it lives in issue-token-guard.yml so PR body edits do not re-run Rust tests"
                        .to_string(),
                );
            }
            if pr.contains("verify-base-c4.mjs") {
                errors.push(
                    "pr-checks.yml must not reference legacy verify-base-c4.mjs; use l2-base-c4-verifier -- --selftest"
                        .to_string(),
                );
            }
            for deleted in [
                "scripts/live-exp-smoke.js",
                "scripts/live-party-trade-smoke.js",
                "scripts/live-no-bots-smoke.js",
                "scripts/live-death-quest-smoke.js",
                "scripts/live-echelon2-smoke.js",
                "scripts/live-c4-e2e-suite.js",
                "scripts/live-npc-dialog-oracle.js",
                "scripts/check-ci-workflows.mjs",
                "scripts/check-syntax.js",
                "scripts/check-tables.js",
            ] {
                if pr.contains(deleted) {
                    errors.push(format!(
                        "pr-checks.yml must not reference deleted legacy script {deleted}; use native l2-base-c4-verifier"
                    ));
                }
            }
            for job in ["rust-workspace-tests", "rust-recipe-e2e", "rust-base-game", "rust-live-smokes"] {
                if job_block(pr, job).is_empty() {
                    errors.push(format!("pr-checks.yml missing required parallel job: {job}"));
                }
            }
            let ws_block = job_block(pr, "rust-workspace-tests");
            if !ws_block.contains("fetch-depth: 0") {
                errors.push(
                    "pr-checks.yml rust-workspace-tests must set fetch-depth: 0 for --clippy-diff base ref resolution"
                        .to_string(),
                );
            }
            if !ws_block.contains("uses: ./.github/actions/setup-node") {
                errors.push(
                    "pr-checks.yml rust-workspace-tests must set up Node.js via setup-node for --check-syntax"
                        .to_string(),
                );
            }
            let pr_non_comment = non_comment_lines(pr);
            for needle in [
                "rustup component add clippy",
                "cargo test --workspace --locked",
                "c4_recipe_quests_a_e2e",
                "c4_recipe_quests_s_e2e",
                "cargo test -p l2-server --no-default-features --lib --bins --tests --locked",
                "cargo tree -p l2-server --no-default-features --locked",
                "cargo tree -p l2-base-c4-verifier --locked",
                "l2-base-c4-verifier -- --selftest",
                "l2-base-c4-verifier --ci-guard",
                "l2-base-c4-verifier --check-ci-workflows",
                "l2-base-c4-verifier --check-syntax",
                "l2-base-c4-verifier --check-tables --strict",
                "l2-base-c4-verifier -- --clippy-diff",
                "l2-base-c4-verifier --ci-smoke --binary target/release/l2-server --suite exp",
                "l2-base-c4-verifier --ci-smoke --binary target/release/l2-server --suite party-trade",
                "l2-base-c4-verifier --ci-smoke --binary target/release/l2-server --suite no-bots",
                "Live TCP EXP smoke",
                "Live TCP party and trade smoke",
                "Live TCP no-bots player-core smoke",
            ] {
                if !pr_non_comment.contains(needle) {
                    errors.push(format!(
                        "pr-checks.yml missing required test gate: {needle}"
                    ));
                }
            }
            infos.push(
                "pr-checks.yml: 4 parallel jobs (workspace-tests incl. native workflow/syntax/table lint + recipe-e2e + base-game + live-smokes) & Rust static/clippy guards wired"
                    .to_string(),
            );
        }

        // issue-token-guard.yml
        let ig = wf("issue-token-guard.yml");
        if ig.is_empty() {
            errors.push("missing issue-token-guard.yml".to_string());
        } else {
            if ig.contains("scripts/check-pr-issue-tokens.js") {
                errors.push(
                    "issue-token-guard.yml must not reference deleted scripts/check-pr-issue-tokens.js; use l2-base-c4-verifier --check-pr-issue-tokens"
                        .to_string(),
                );
            }
            for needle in [
                "issue-token-guard:",
                "contents: read",
                "pull-requests: read",
                "l2-base-c4-verifier --check-pr-issue-tokens --selftest",
                "l2-base-c4-verifier --check-pr-issue-tokens",
                "--event-file \"$GITHUB_EVENT_PATH\"",
                "--commits-file \"$RUNNER_TEMP/pr-tokens/commits.json\"",
                "gh api --paginate --slurp",
                "uses: ./.github/actions/setup-rust",
                "workflow_dispatch:",
            ] {
                if !ig.contains(needle) {
                    errors.push(format!(
                        "issue-token-guard.yml missing required wiring: {needle}"
                    ));
                }
            }
            match ig.lines().find_map(|l| {
                let s = l.trim();
                let rest = s.strip_prefix("types:")?.trim();
                rest.strip_prefix('[')?.strip_suffix(']')
            }) {
                None => errors.push(
                    "issue-token-guard.yml must declare pull_request types including opened, synchronize, reopened, edited"
                        .to_string(),
                ),
                Some(inner) => {
                    let types: Vec<&str> = inner.split(',').map(str::trim).collect();
                    for t in ["opened", "synchronize", "reopened", "edited"] {
                        if !types.contains(&t) {
                            errors.push(format!(
                                "issue-token-guard.yml pull_request types missing {t} (edited is required so PR body edits re-run the guard)"
                            ));
                        }
                    }
                }
            }
            if !ig.contains("if: github.event_name == 'pull_request'") {
                errors.push(
                    "issue-token-guard.yml job must be gated to pull_request events".to_string(),
                );
            }
            let guard_job = job_block(ig, "issue-token-guard");
            if !has_pull_requests_read_in_permissions(&guard_job) {
                errors.push(
                    "issue-token-guard.yml job must grant pull-requests: read for the commits API"
                        .to_string(),
                );
            }
            if !guard_job.lines().any(|l| {
                l.trim_start()
                    .strip_prefix("timeout-minutes:")
                    .is_some_and(|v| v.trim() == "5")
            }) {
                errors.push("issue-token-guard.yml job timeout-minutes must be 5".to_string());
            }
            if !has_cancel_in_progress(ig, true) {
                errors.push(
                    "issue-token-guard.yml must set cancel-in-progress: true".to_string(),
                );
            }
            infos.push(
                "issue-token-guard.yml: native Rust verifier guard on opened/synchronize/reopened/edited (event payload + commits API, pull-requests: read, concurrency) wired"
                    .to_string(),
            );
        }

        // c4-conformance.yml
        let c4c = wf("c4-conformance.yml");
        if c4c.is_empty() {
            errors.push("missing c4-conformance.yml".to_string());
        } else {
            for deleted in [
                "run-conformance.mjs",
                "gen-conformance-mapping.mjs",
                "gen-conformance-report.mjs",
                "check-runtime-wiring.mjs",
            ] {
                if c4c.contains(deleted) {
                    errors.push(format!(
                        "c4-conformance.yml must not reference deleted {deleted}; use native l2-c4-conformance"
                    ));
                }
            }
            if !c4c.contains("l2-c4-conformance run --check --blocking") {
                errors.push("c4-conformance.yml must keep --check --blocking gate".to_string());
            }
            for needle in [
                "l2-c4-conformance run --advisory",
                "cargo build --locked -p l2-c4-conformance",
            ] {
                if !c4c.contains(needle) {
                    errors.push(format!(
                        "c4-conformance.yml missing required pipeline step: {needle}"
                    ));
                }
            }
            if !c4c.contains("uses: ./.github/actions/setup-rust") {
                errors.push("c4-conformance.yml must use setup-rust composite".to_string());
            }
            if !c4c.lines().any(|l| {
                l.find("fetch-depth:")
                    .is_some_and(|pos| l[pos + "fetch-depth:".len()..].trim() == "0")
            }) {
                errors.push("c4-conformance.yml must keep fetch-depth: 0".to_string());
            }
            infos.push("c4-conformance.yml: blocking gate + composites preserved".to_string());
        }

        // lean-verification.yml
        let lv = wf("lean-verification.yml");
        if lv.is_empty() {
            errors.push("missing lean-verification.yml".to_string());
        } else {
            for needle in [
                "uses: ./.github/actions/setup-node",
                "uses: ./.github/actions/setup-python",
                "uses: ./.github/actions/setup-rust",
                "uses: ./.github/actions/setup-aeneas",
                "uses: ./.github/actions/setup-lean",
                "nightly: nightly-2026-11-25",
                "bash verification/aeneas/verify.sh",
                "node verification/aeneas/gen-js-vectors.mjs --check",
                "python3 verification/c4/check-theorem-audits.py --check",
                "Static sorry/admit scan (all 8 Lean crates)",
            ] {
                if !lv.contains(needle) {
                    errors.push(format!(
                        "lean-verification.yml missing required wiring: {needle}"
                    ));
                }
            }
            if lv.matches("nightly: nightly-2026-11-25").count() < 2 {
                errors.push(
                    "lean-verification.yml must pass the pinned Charon nightly to both lean-proofs and promoted-lean-proofs"
                        .to_string(),
                );
            }
            if lv.matches("uses: ./.github/actions/setup-python").count() < 3 {
                errors.push(
                    "lean-verification.yml must use setup-python in all 3 jobs (progression-core + lean-proofs + promoted-lean-proofs)"
                        .to_string(),
                );
            }
            if lv.matches("uses: ./.github/actions/setup-rust").count() < 3 {
                errors.push(
                    "lean-verification.yml must use setup-rust in progression-core, lean-proofs and promoted-lean-proofs"
                        .to_string(),
                );
            }
            if lv.matches("uses: ./.github/actions/setup-aeneas").count() < 2 {
                errors.push(
                    "lean-verification.yml must use setup-aeneas in lean-proofs and promoted-lean-proofs"
                        .to_string(),
                );
            }
            if lv.matches("uses: ./.github/actions/setup-lean").count() < 2 {
                errors.push(
                    "lean-verification.yml must use setup-lean in lean-proofs and promoted-lean-proofs"
                        .to_string(),
                );
            }
            for job in ["progression-core", "lean-proofs", "promoted-lean-proofs"] {
                let block = job_block(lv, job);
                if block.is_empty() {
                    errors.push(format!("lean-verification.yml missing job {job}"));
                    continue;
                }
                if !block.contains("uses: ./.github/actions/setup-python") {
                    errors.push(format!(
                        "lean-verification.yml job {job} must set up pinned Python 3.14 (setup-python); verify.sh/check-proofs.sh call check-theorem-audits.py"
                    ));
                }
            }
            for job in ["lean-proofs", "promoted-lean-proofs"] {
                let block = job_block(lv, job);
                match (
                    block.find("uses: ./.github/actions/setup-python"),
                    block.find("bash verification/aeneas/verify.sh"),
                ) {
                    (Some(py), Some(ver)) if py <= ver => {}
                    _ => errors.push(format!(
                        "lean-verification.yml job {job} must set up Python before running verify.sh"
                    )),
                }
                if !block.contains("uses: ./.github/actions/setup-lean") {
                    errors.push(format!(
                        "lean-verification.yml job {job} must set up Lean 4.36.0"
                    ));
                }
                if !block.contains("uses: ./.github/actions/setup-aeneas") {
                    errors.push(format!(
                        "lean-verification.yml job {job} must set up pinned Aeneas/Charon"
                    ));
                }
                if !block.contains("uses: ./.github/actions/setup-rust") {
                    errors.push(format!(
                        "lean-verification.yml job {job} must set up pinned Rust + Charon nightly"
                    ));
                }
            }
            if lv.contains("rustup toolchain install stable") || lv.contains("if ! (rustc -vV") {
                errors.push(
                    "lean-verification.yml must not install floating stable Rust; use setup-rust composite"
                        .to_string(),
                );
            }
            infos.push(
                "lean-verification.yml: all 3 jobs use pinned Python 3.14; pinned stable + Charon nightly + Lean/Aeneas composites; all 8 verified pairs (extraction drift + proofs + axiom audits + sorry scan) covered"
                    .to_string(),
            );
        }

        // launcher.yml
        let launcher = wf("launcher.yml");
        if launcher.is_empty() {
            errors.push("missing launcher.yml".to_string());
        } else {
            if !launcher.contains("uses: ./.github/actions/setup-node") {
                errors.push("launcher.yml must use setup-node composite".to_string());
            }
            if !launcher.lines().any(|l| {
                l.find("cache:")
                    .is_some_and(|p| l[p + "cache:".len()..].trim() == "'true'")
            }) {
                errors.push(
                    "launcher.yml should enable npm cache via setup-node composite".to_string(),
                );
            }
            let launcher_nc = non_comment_lines(launcher);
            if launcher_nc.contains("crates/") {
                errors.push(
                    "launcher.yml does not install Rust or read crates/**; do not trigger 3-OS Electron builds on Rust crate commits"
                        .to_string(),
                );
            }
            if !launcher_nc.contains("macos-15-intel") {
                errors.push(
                    "launcher.yml must target macos-15-intel (x64 pool, matching release.yml) to avoid GitHub hosted macOS arm64 runner acquisition drops"
                        .to_string(),
                );
            }
            infos.push(
                "launcher.yml: Node pin composite + npm cache + crates-free triggers + macos-15-intel pool"
                    .to_string(),
            );
        }

        // release.yml
        let rel = wf("release.yml");
        if rel.is_empty() {
            errors.push("missing release.yml".to_string());
        } else {
            if !rel.contains("uses: ./.github/actions/setup-rust") {
                errors.push("release.yml must use setup-rust composite".to_string());
            }
            if !rel.contains("uses: ./.github/actions/setup-node") {
                errors.push("release.yml must use setup-node composite".to_string());
            }
            if !has_cancel_in_progress(rel, false) {
                errors.push("release.yml must keep cancel-in-progress: false".to_string());
            }
            infos.push(
                "release.yml: pinned Node/Rust composites + release concurrency preserved"
                    .to_string(),
            );
        }
    }

    WorkflowCheckReport {
        ok: errors.is_empty(),
        workflow_count: workflow_files.len(),
        composite_count: COMPOSITE_ACTIONS.len(),
        infos,
        errors,
    }
}

// =============================================================================
// 4. PR issue-token guard (`--check-pr-issue-tokens`)
// =============================================================================

#[derive(Clone, Debug, Default)]
pub struct IssueTokenInputs {
    pub title: String,
    pub body: String,
    pub commits_raw: Value,
    pub fork_repo: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IssueTokenReport {
    pub fork_repo: String,
    pub title: String,
    pub title_errors: Vec<String>,
    pub close_set: Vec<u64>,
    pub tracked_set: Vec<u64>,
    pub tracked_only: Vec<u64>,
    pub follow_up_body_set: Vec<u64>,
    pub plain_issues: Vec<u64>,
    pub rejected_closing_issues: Vec<u64>,
    pub closing_errors: Vec<String>,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    #[serde(skip_serializing)]
    pub commit_count: usize,
    #[serde(skip_serializing)]
    pub body_source_length: usize,
}

#[derive(Clone, Debug)]
struct NormalizedCommit {
    sha: String,
    subject: String,
    body: String,
}

#[derive(Clone, Debug)]
struct ParsedAtom {
    repo: Option<String>,
    issue: u64,
    qualified: bool,
    raw: String,
}

#[derive(Clone, Debug)]
struct TokenRef {
    issue: u64,
}

#[derive(Clone, Debug)]
struct PlainRef {
    issue: u64,
    line: usize,
    follow_up: bool,
}

#[derive(Clone, Debug)]
struct BareRef {
    source: String,
    line: usize,
    token: String,
}

#[derive(Clone, Debug, Default)]
struct TokenParseResult {
    close_refs: Vec<TokenRef>,
    tracked_refs: Vec<TokenRef>,
    plain_refs: Vec<PlainRef>,
    bare_refs: Vec<BareRef>,
    follow_up_refs: Vec<PlainRef>,
    rejected_closing_refs: Vec<TokenRef>,
    errors: Vec<String>,
    closing_errors: Vec<String>,
}

fn is_js_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_repo_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-'
}

fn starts_with_ascii_ci(bytes: &[u8], pos: usize, needle_lower: &[u8]) -> bool {
    bytes
        .get(pos..pos + needle_lower.len())
        .is_some_and(|slice| {
            slice
                .iter()
                .zip(needle_lower.iter())
                .all(|(a, b)| a.to_ascii_lowercase() == *b)
        })
}

fn contains_bytes_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.len() < needle_lower.len() {
        return false;
    }
    (0..=haystack.len() - needle_lower.len())
        .any(|i| starts_with_ascii_ci(haystack, i, needle_lower))
}

fn has_word_ci(text_bytes: &[u8], word_lower: &[u8]) -> bool {
    if word_lower.is_empty() || text_bytes.len() < word_lower.len() {
        return false;
    }
    let mut i = 0;
    while i + word_lower.len() <= text_bytes.len() {
        let left_ok = i == 0 || !is_js_word(text_bytes[i - 1]);
        if left_ok && starts_with_ascii_ci(text_bytes, i, word_lower) {
            let end = i + word_lower.len();
            if end == text_bytes.len() || !is_js_word(text_bytes[end]) {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn has_word_phrase_ci(text_bytes: &[u8], first_lower: &[u8], second_lower: &[u8]) -> bool {
    let mut i = 0;
    while i + first_lower.len() <= text_bytes.len() {
        let left_ok = i == 0 || !is_js_word(text_bytes[i - 1]);
        if left_ok && starts_with_ascii_ci(text_bytes, i, first_lower) {
            let mut j = i + first_lower.len();
            if j < text_bytes.len() && text_bytes[j].is_ascii_whitespace() {
                while j < text_bytes.len() && text_bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if starts_with_ascii_ci(text_bytes, j, second_lower) {
                    let end = j + second_lower.len();
                    if end == text_bytes.len() || !is_js_word(text_bytes[end]) {
                        return true;
                    }
                }
            }
        }
        i += 1;
    }
    false
}

fn normalize_apostrophes(text: &str) -> Vec<u8> {
    text.replace('\u{2019}', "'").into_bytes()
}

fn is_follow_up_heading(heading: &str) -> bool {
    let b = heading.as_bytes();
    contains_bytes_ci(b, b"followup")
        || contains_bytes_ci(b, b"follow-up")
        || contains_bytes_ci(b, b"follow up")
        || contains_bytes_ci(b, b"remaining")
        || contains_bytes_ci(b, b"clean-core")
        || contains_bytes_ci(b, b"clean core")
        || contains_bytes_ci(b, b"handoff")
        || contains_bytes_ci(b, b"deferred")
        || has_word_ci(b, b"tracked")
        || has_word_phrase_ci(b, b"tracked", b"in")
        || has_word_phrase_ci(b, b"open", b"items")
        || has_word_phrase_ci(b, b"open", b"issues")
        || has_word_phrase_ci(b, b"not", b"fixed")
}

fn is_follow_up_wording(text: &str) -> bool {
    let b = normalize_apostrophes(text);
    for w in [
        b"remaining".as_slice(),
        b"remain",
        b"remains",
        b"deferred",
        b"todo",
        b"future",
        b"later",
        b"eventually",
        b"cannot",
        b"can't",
        b"won't",
        b"never",
        b"will",
        b"would",
        b"should",
        b"could",
        b"may",
        b"might",
        b"follow-up",
        b"follow-ups",
        b"followup",
        b"followups",
        b"clean-core",
    ] {
        if has_word_ci(&b, w) {
            return true;
        }
    }
    has_word_phrase_ci(&b, b"follow", b"up")
        || has_word_phrase_ci(&b, b"follow", b"ups")
        || has_word_phrase_ci(&b, b"stays", b"open")
        || has_word_phrase_ci(&b, b"stay", b"open")
        || has_word_phrase_ci(&b, b"still", b"open")
        || has_word_phrase_ci(&b, b"open", b"item")
        || has_word_phrase_ci(&b, b"open", b"items")
        || has_word_phrase_ci(&b, b"tracked", b"separately")
        || has_word_phrase_ci(&b, b"future", b"work")
        || has_word_phrase_ci(&b, b"clean", b"core")
        || matches_not_yet_verb(&b)
}

fn matches_not_yet_verb(b: &[u8]) -> bool {
    for verb in [
        b"fixed".as_slice(),
        b"implemented",
        b"addressed",
        b"resolved",
        b"closing",
    ] {
        if has_word_phrase_ci(b, b"not", verb) {
            return true;
        }
        let mut i = 0;
        while i + 3 <= b.len() {
            if (i == 0 || !is_js_word(b[i - 1])) && starts_with_ascii_ci(b, i, b"not") {
                let mut j = i + 3;
                if j < b.len() && b[j].is_ascii_whitespace() {
                    while j < b.len() && b[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if starts_with_ascii_ci(b, j, b"yet") {
                        j += 3;
                        if j < b.len() && b[j].is_ascii_whitespace() {
                            while j < b.len() && b[j].is_ascii_whitespace() {
                                j += 1;
                            }
                            if starts_with_ascii_ci(b, j, verb) {
                                let end = j + verb.len();
                                if end == b.len() || !is_js_word(b[end]) {
                                    return true;
                                }
                            }
                        }
                    }
                }
            }
            i += 1;
        }
    }
    false
}

fn has_negation_future(text: &str) -> bool {
    let b = normalize_apostrophes(text);
    for w in [
        b"not".as_slice(),
        b"never",
        b"no",
        b"cannot",
        b"can't",
        b"won't",
        b"wouldn't",
        b"shouldn't",
        b"couldn't",
        b"doesn't",
        b"don't",
        b"didn't",
        b"isn't",
        b"aren't",
        b"wasn't",
        b"weren't",
        b"will",
        b"would",
        b"should",
        b"could",
        b"may",
        b"might",
        b"must",
        b"can",
        b"if",
        b"unless",
        b"when",
        b"until",
        b"before",
        b"after",
        b"to",
        b"remaining",
        b"remain",
        b"remains",
        b"later",
        b"future",
        b"still",
        b"deferred",
        b"pending",
        b"tracked",
        b"open",
        b"follow-up",
        b"follow-ups",
        b"followup",
        b"followups",
        b"todo",
    ] {
        if has_word_ci(&b, w) {
            return true;
        }
    }
    has_word_phrase_ci(&b, b"follow", b"up") || has_word_phrase_ci(&b, b"follow", b"ups")
}

fn has_suffix_future(text: &str) -> bool {
    let b = normalize_apostrophes(text);
    for w in [
        b"not".as_slice(),
        b"never",
        b"cannot",
        b"can't",
        b"won't",
        b"will",
        b"would",
        b"should",
        b"could",
        b"may",
        b"might",
        b"later",
        b"future",
        b"eventually",
        b"if",
        b"unless",
        b"when",
        b"until",
        b"before",
        b"after",
        b"pending",
        b"deferred",
        b"remaining",
        b"follow-up",
        b"follow-ups",
        b"followup",
        b"followups",
        b"todo",
    ] {
        if has_word_ci(&b, w) {
            return true;
        }
    }
    has_word_phrase_ci(&b, b"follow", b"up") || has_word_phrase_ci(&b, b"follow", b"ups")
}

fn is_clause_prefix_ok(prefix: &str) -> bool {
    let mut s = prefix.trim_start();
    if let Some(first) = s.as_bytes().first() {
        if matches!(first, b'-' | b'*' | b'+')
            && s.as_bytes().get(1).is_some_and(u8::is_ascii_whitespace)
        {
            s = s[1..].trim_start();
        } else if first.is_ascii_digit() {
            let digits_end = s.bytes().take_while(u8::is_ascii_digit).count();
            if s.as_bytes()
                .get(digits_end)
                .is_some_and(|&b| b == b'.' || b == b')')
                && s.as_bytes()
                    .get(digits_end + 1)
                    .is_some_and(u8::is_ascii_whitespace)
            {
                s = s[digits_end + 1..].trim_start();
            }
        }
    }
    let hashes = s.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && s.as_bytes().get(hashes).is_some_and(u8::is_ascii_whitespace) {
        s = s[hashes..].trim_start();
    }
    s.is_empty()
}

fn is_list_item_start(line: &str) -> bool {
    let s = line.trim_start();
    if let Some(first) = s.as_bytes().first() {
        if matches!(first, b'-' | b'*' | b'+')
            && s.as_bytes().get(1).is_some_and(u8::is_ascii_whitespace)
        {
            return true;
        }
        if first.is_ascii_digit() {
            let digits_end = s.bytes().take_while(u8::is_ascii_digit).count();
            if s.as_bytes()
                .get(digits_end)
                .is_some_and(|&b| b == b'.' || b == b')')
                && s.as_bytes()
                    .get(digits_end + 1)
                    .is_some_and(u8::is_ascii_whitespace)
            {
                return true;
            }
        }
    }
    false
}

fn mask_inline_code(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let mut j = i;
            while j < bytes.len() && bytes[j] == b'`' {
                j += 1;
            }
            let ticks = &line[i..j];
            if let Some(rel) = line[j..].find(ticks) {
                let end = j + rel + ticks.len();
                for _ in line[i..end].chars() {
                    out.push(' ');
                }
                i = end;
                continue;
            }
            for _ in i..j {
                out.push(' ');
            }
            i = j;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub fn mask_markdown(text: &str) -> String {
    let mut out = Vec::new();
    let mut fence_char: Option<u8> = None;
    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some(fc) = fence_char {
            out.push(String::new());
            let trimmed = line.trim();
            if trimmed.len() >= 3 && trimmed.bytes().all(|b| b == fc) {
                fence_char = None;
            }
            continue;
        }
        let trimmed_start = line.trim_start();
        if let Some(&fc @ (b'`' | b'~')) = trimmed_start.as_bytes().first() {
            let count = trimmed_start.bytes().take_while(|&b| b == fc).count();
            if count >= 3 {
                let ticks = &trimmed_start[..count];
                let rest = &trimmed_start[count..];
                out.push(String::new());
                if !rest.contains(ticks) {
                    fence_char = Some(fc);
                }
                continue;
            }
        }
        if trimmed_start.starts_with('>') {
            out.push(String::new());
            continue;
        }
        out.push(mask_inline_code(line));
    }
    out.join("\n")
}

fn line_index_at(text: &str, byte_index: usize) -> usize {
    text.as_bytes()[..byte_index.min(text.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

fn parse_atom_at(s: &str, pos: usize) -> Option<(usize, ParsedAtom)> {
    let b = &s.as_bytes()[pos..];
    let scheme_len = if starts_with_ascii_ci(b, 0, b"https://github.com/") {
        "https://github.com/".len()
    } else if starts_with_ascii_ci(b, 0, b"http://github.com/") {
        "http://github.com/".len()
    } else {
        0
    };
    if scheme_len > 0 {
        let mut i = scheme_len;
        let owner_start = i;
        while i < b.len() && is_repo_char(b[i]) {
            i += 1;
        }
        if i == owner_start || b.get(i) != Some(&b'/') {
            return None;
        }
        let owner = std::str::from_utf8(&b[owner_start..i]).ok()?;
        i += 1;
        let repo_start = i;
        while i < b.len() && is_repo_char(b[i]) {
            i += 1;
        }
        if i == repo_start || !starts_with_ascii_ci(b, i, b"/issues/") {
            return None;
        }
        let repo_name = std::str::from_utf8(&b[repo_start..i]).ok()?;
        i += "/issues/".len();
        let num_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == num_start {
            return None;
        }
        let issue = std::str::from_utf8(&b[num_start..i]).ok()?.parse::<u64>().ok()?;
        if b.get(i) == Some(&b'/') {
            i += 1;
        }
        let raw = std::str::from_utf8(&b[..i]).ok()?.to_string();
        return Some((
            i,
            ParsedAtom {
                repo: Some(format!("{owner}/{repo_name}")),
                issue,
                qualified: true,
                raw,
            },
        ));
    }

    let mut i = 0;
    while i < b.len() && is_repo_char(b[i]) {
        i += 1;
    }
    if i > 0 && b.get(i) == Some(&b'/') {
        i += 1;
        let r_start = i;
        while i < b.len() && is_repo_char(b[i]) {
            i += 1;
        }
        if i > r_start && b.get(i) == Some(&b'#') {
            let repo = std::str::from_utf8(&b[..i]).ok()?.to_string();
            i += 1;
            let num_start = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if i > num_start {
                let issue = std::str::from_utf8(&b[num_start..i]).ok()?.parse::<u64>().ok()?;
                let raw = std::str::from_utf8(&b[..i]).ok()?.to_string();
                return Some((
                    i,
                    ParsedAtom {
                        repo: Some(repo),
                        issue,
                        qualified: true,
                        raw,
                    },
                ));
            }
        }
    }

    if b.first() == Some(&b'#') {
        let mut j = 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > 1 {
            let issue = std::str::from_utf8(&b[1..j]).ok()?.parse::<u64>().ok()?;
            let raw = std::str::from_utf8(&b[..j]).ok()?.to_string();
            return Some((
                j,
                ParsedAtom {
                    repo: None,
                    issue,
                    qualified: false,
                    raw,
                },
            ));
        }
    }
    None
}

fn scan_atom_list(text: &str, start: usize) -> Option<(usize, Vec<(usize, ParsedAtom)>)> {
    let mut items = Vec::new();
    let (len, first) = parse_atom_at(text, start)?;
    items.push((start, first));
    let mut end = start + len;
    let bytes = text.as_bytes();
    loop {
        let mut i = end;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let sep_end = if bytes[i] == b',' || bytes[i] == b'&' {
            i + 1
        } else if starts_with_ascii_ci(bytes, i, b"and")
            && (i + 3 == bytes.len() || !is_js_word(bytes[i + 3]))
        {
            i + 3
        } else {
            break;
        };
        let mut j = sep_end;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j < bytes.len() {
            if let Some((next_len, next_atom)) = parse_atom_at(text, j) {
                items.push((j, next_atom));
                end = j + next_len;
                continue;
            }
        }
        break;
    }
    Some((end, items))
}

#[derive(Clone)]
struct KeywordMatch {
    kind: &'static str,
    keyword: String,
    start: usize,
    end: usize,
    atoms: Vec<(usize, ParsedAtom)>,
}

fn find_closing_matches(text: &str) -> Vec<KeywordMatch> {
    const KEYWORDS: &[&[u8]] = &[
        b"resolves",
        b"resolved",
        b"resolve",
        b"closes",
        b"closed",
        b"close",
        b"fixes",
        b"fixed",
        b"fix",
    ];
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if i > 0 && is_js_word(bytes[i - 1]) {
            i += 1;
            continue;
        }
        let mut matched: Option<&[u8]> = None;
        for &kw in KEYWORDS {
            if starts_with_ascii_ci(bytes, i, kw) {
                let kw_end = i + kw.len();
                if kw_end == bytes.len() || !is_js_word(bytes[kw_end]) {
                    matched = Some(kw);
                    break;
                }
            }
        }
        if let Some(kw) = matched {
            let kw_end = i + kw.len();
            let mut j = kw_end;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b':' {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
            }
            if j < bytes.len() {
                if let Some((list_end, atoms)) = scan_atom_list(text, j) {
                    let keyword = String::from_utf8_lossy(&bytes[i..kw_end]).into_owned();
                    out.push(KeywordMatch {
                        kind: "closing",
                        keyword,
                        start: i,
                        end: list_end,
                        atoms,
                    });
                    i = list_end;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn find_tracked_matches(text: &str) -> Vec<KeywordMatch> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if i > 0 && is_js_word(bytes[i - 1]) {
            i += 1;
            continue;
        }
        if starts_with_ascii_ci(bytes, i, b"tracked") {
            let t_end = i + "tracked".len();
            if t_end < bytes.len() && bytes[t_end].is_ascii_whitespace() {
                let mut j = t_end;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if starts_with_ascii_ci(bytes, j, b"in") {
                    let in_end = j + 2;
                    if in_end == bytes.len() || !is_js_word(bytes[in_end]) {
                        let mut k = in_end;
                        while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                            k += 1;
                        }
                        if k < bytes.len() && bytes[k] == b':' {
                            k += 1;
                            while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                                k += 1;
                            }
                        }
                        if k < bytes.len() {
                            if let Some((list_end, atoms)) = scan_atom_list(text, k) {
                                let keyword =
                                    String::from_utf8_lossy(&bytes[i..in_end]).into_owned();
                                out.push(KeywordMatch {
                                    kind: "tracked",
                                    keyword,
                                    start: i,
                                    end: list_end,
                                    atoms,
                                });
                                i = list_end;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

fn find_fork_refs(text: &str, fork_repo: &str) -> Vec<(usize, usize, u64)> {
    let bytes = text.as_bytes();
    let fork_lower = fork_repo.to_ascii_lowercase();
    let short_pat = format!("{fork_lower}#");
    let url_http = format!("http://github.com/{fork_lower}/issues/");
    let url_https = format!("https://github.com/{fork_lower}/issues/");
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if (i == 0 || !is_js_word(bytes[i - 1]))
            && starts_with_ascii_ci(bytes, i, short_pat.as_bytes())
        {
            let mut j = i + short_pat.len();
            let num_start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > num_start && (j == bytes.len() || !is_js_word(bytes[j])) {
                if let Ok(issue) = std::str::from_utf8(&bytes[num_start..j])
                    .unwrap_or("")
                    .parse::<u64>()
                {
                    out.push((i, j, issue));
                    i = j;
                    continue;
                }
            }
        }
        let url_len = if starts_with_ascii_ci(bytes, i, url_https.as_bytes()) {
            url_https.len()
        } else if starts_with_ascii_ci(bytes, i, url_http.as_bytes()) {
            url_http.len()
        } else {
            0
        };
        if url_len > 0 {
            let mut j = i + url_len;
            let num_start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > num_start {
                if let Ok(issue) = std::str::from_utf8(&bytes[num_start..j])
                    .unwrap_or("")
                    .parse::<u64>()
                {
                    if j < bytes.len() && bytes[j] == b'/' {
                        j += 1;
                    }
                    out.push((i, j, issue));
                    i = j;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn strip_urls_and_qualified_refs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if starts_with_ascii_ci(bytes, i, b"http://")
            || starts_with_ascii_ci(bytes, i, b"https://")
        {
            let mut j = i;
            while j < bytes.len() && !bytes[j].is_ascii_whitespace() && bytes[j] != b')' {
                j += 1;
            }
            out.push(' ');
            i = j;
            continue;
        }
        if is_repo_char(bytes[i]) {
            let mut j = i;
            while j < bytes.len() && is_repo_char(bytes[j]) {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'/' {
                j += 1;
                let r_start = j;
                while j < bytes.len() && is_repo_char(bytes[j]) {
                    j += 1;
                }
                if j > r_start && j < bytes.len() && bytes[j] == b'#' {
                    j += 1;
                    let n_start = j;
                    while j < bytes.len() && bytes[j].is_ascii_digit() {
                        j += 1;
                    }
                    if j > n_start && (j == bytes.len() || !is_js_word(bytes[j])) {
                        out.push(' ');
                        i = j;
                        continue;
                    }
                }
            }
        }
        if bytes[i].is_ascii() {
            out.push(bytes[i] as char);
            i += 1;
        } else {
            let ch = text[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn clause_bounds(text: &str, keyword_start: usize, list_end: usize) -> (usize, usize) {
    let bytes = text.as_bytes();
    let mut start = 0;
    for i in (0..keyword_start).rev() {
        if matches!(bytes[i], b'\n' | b'.' | b';' | b'!' | b'?' | b':') {
            start = i + 1;
            break;
        }
    }
    let mut end = text.len();
    for (i, &b) in bytes.iter().enumerate().skip(list_end) {
        if matches!(b, b'\n' | b'.' | b';' | b'!' | b'?') {
            end = i;
            break;
        }
    }
    (start, end)
}

struct LineContext {
    lines: Vec<String>,
    section_follow: Vec<bool>,
    block_of_line: Vec<usize>,
    block_follow: HashMap<usize, bool>,
}

fn compute_context(text: &str, is_pr_body: bool) -> LineContext {
    let lines: Vec<String> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect();
    let mut section_follow = vec![false; lines.len()];
    if is_pr_body {
        let mut stack: Vec<(usize, bool)> = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let hashes = line.bytes().take_while(|&b| b == b'#').count();
            if (1..=6).contains(&hashes)
                && line.as_bytes().get(hashes).is_some_and(u8::is_ascii_whitespace)
            {
                let heading_text = line[hashes..].trim_start();
                while stack.last().is_some_and(|&(lvl, _)| lvl >= hashes) {
                    stack.pop();
                }
                stack.push((hashes, is_follow_up_heading(heading_text)));
            }
            section_follow[i] = stack.iter().any(|&(_, f)| f);
        }
    }

    let mut block_of_line = Vec::with_capacity(lines.len());
    let mut next_block_id: usize = 0;
    let mut current_block_id: usize = 0;
    let mut prev_blank = true;
    for line in &lines {
        let is_blank = line.trim().is_empty();
        let is_list_start = is_list_item_start(line);
        if is_blank {
            current_block_id = next_block_id;
            next_block_id += 1;
            prev_blank = true;
            block_of_line.push(current_block_id);
            continue;
        }
        if prev_blank || is_list_start {
            current_block_id = next_block_id;
            next_block_id += 1;
        }
        prev_blank = false;
        block_of_line.push(current_block_id);
    }

    let mut block_lines: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, &bid) in block_of_line.iter().enumerate() {
        block_lines.entry(bid).or_default().push(i);
    }
    let mut block_follow = HashMap::new();
    for (bid, idxs) in block_lines {
        let follow = idxs
            .iter()
            .any(|&i| section_follow[i] || is_follow_up_wording(&lines[i]));
        block_follow.insert(bid, follow);
    }

    LineContext {
        lines,
        section_follow,
        block_of_line,
        block_follow,
    }
}

fn push_unique(vec: &mut Vec<String>, item: String) {
    if !vec.contains(&item) {
        vec.push(item);
    }
}

fn last_n_chars(s: &str, n: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    let start = chars.len().saturating_sub(n);
    chars[start..].iter().collect()
}

fn first_n_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn parse_tokens(text: &str, fork_repo: &str, source: &str, is_pr_body: bool) -> TokenParseResult {
    let original_lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let masked = mask_markdown(text);
    let ctx = compute_context(&masked, is_pr_body);
    let mut result = TokenParseResult::default();
    let mut consumed: Vec<(usize, usize)> = Vec::new();
    let snippet_at = |line_idx: usize| -> String {
        first_n_chars(
            original_lines.get(line_idx).copied().unwrap_or("").trim(),
            160,
        )
    };

    let mut matches = find_closing_matches(&masked);
    for tm in find_tracked_matches(&masked) {
        if matches.iter().any(|x| x.start < tm.end && x.end > tm.start) {
            continue;
        }
        matches.push(tm);
    }
    matches.sort_by_key(|m| m.start);

    for m in matches {
        let line = line_index_at(&masked, m.start);
        let line_idx = line - 1;
        let line_text = ctx.lines.get(line_idx).map(String::as_str).unwrap_or("");
        let snippet = snippet_at(line_idx);
        let block_id = ctx.block_of_line.get(line_idx).copied().unwrap_or(0);
        let block_follow = ctx.block_follow.get(&block_id).copied().unwrap_or(false);
        let section_follow = ctx.section_follow.get(line_idx).copied().unwrap_or(false);
        let keyword_follow = is_follow_up_wording(line_text);
        let near_follow = keyword_follow || block_follow || section_follow;

        for (a_start, atom) in &m.atoms {
            consumed.push((*a_start, *a_start + atom.raw.len()));
        }

        if m.kind == "closing" {
            let issue_list = m
                .atoms
                .iter()
                .map(|(_, p)| {
                    if let Some(repo) = &p.repo {
                        format!("{repo}#{}", p.issue)
                    } else {
                        format!("#{}", p.issue)
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            let (b_start, b_end) = clause_bounds(&masked, m.start, m.end);
            let before_clause = &masked[b_start..m.start];
            let after_clause = &masked[m.end..b_end];
            let invalid_reason = if near_follow {
                Some(format!(
                    "appears in follow-up context ({})",
                    if section_follow {
                        "follow-up section"
                    } else {
                        "follow-up wording"
                    }
                ))
            } else if has_negation_future(before_clause) {
                Some(format!(
                    "is negated/future/conditional within its clause (prefix: \"{}\")",
                    last_n_chars(before_clause.trim(), 60)
                ))
            } else if !is_clause_prefix_ok(before_clause) {
                Some(format!(
                    "must start its clause/sentence/list item (prefix: \"{}\")",
                    last_n_chars(before_clause.trim(), 60)
                ))
            } else if has_suffix_future(after_clause) {
                Some(format!(
                    "has future/conditional/follow-up wording in its clause (suffix: \"{}\")",
                    first_n_chars(after_clause.trim(), 60)
                ))
            } else {
                None
            };
            if let Some(reason) = invalid_reason {
                let msg = format!(
                    "{source}:{line}: closing keyword \"{}\" for {issue_list} {reason}; not treated as a closing token: {snippet}",
                    m.keyword
                );
                result.errors.push(msg.clone());
                result.closing_errors.push(msg);
                for (_, p) in &m.atoms {
                    result.rejected_closing_refs.push(TokenRef { issue: p.issue });
                }
                continue;
            }
        }

        for (_, p) in &m.atoms {
            if !p.qualified {
                result.bare_refs.push(BareRef {
                    source: source.to_string(),
                    line,
                    token: p.raw.clone(),
                });
                let msg = format!(
                    "{source}:{line}: {} token uses bare {}; use {fork_repo}#{}",
                    m.kind, p.raw, p.issue
                );
                result.errors.push(msg.clone());
                if m.kind == "closing" {
                    result.closing_errors.push(msg);
                }
                continue;
            }
            let repo = p.repo.as_deref().unwrap_or("");
            if !repo.eq_ignore_ascii_case(fork_repo) {
                let msg = format!(
                    "{source}:{line}: {} ref {} targets non-fork repo {repo}; use {fork_repo}#{}",
                    m.kind, p.raw, p.issue
                );
                result.errors.push(msg.clone());
                if m.kind == "closing" {
                    result.closing_errors.push(msg);
                }
                continue;
            }
            let tok = TokenRef { issue: p.issue };
            if m.kind == "closing" {
                result.close_refs.push(tok);
            } else {
                result.tracked_refs.push(tok);
            }
        }
    }

    // Plain fork refs not consumed by closing/tracked clauses
    for (start, end, issue) in find_fork_refs(&masked, fork_repo) {
        if consumed.iter().any(|&(a, b)| start < b && end > a) {
            continue;
        }
        let line = line_index_at(&masked, start);
        let line_idx = line - 1;
        let block_id = ctx.block_of_line.get(line_idx).copied().unwrap_or(0);
        let near_follow = ctx.section_follow.get(line_idx).copied().unwrap_or(false)
            || ctx.block_follow.get(&block_id).copied().unwrap_or(false);
        let pref = PlainRef {
            issue,
            line,
            follow_up: near_follow,
        };
        result.plain_refs.push(pref.clone());
        if near_follow {
            result.follow_up_refs.push(pref);
        }
    }

    // Bare #N references outside URLs and owner/repo#N
    let stripped = strip_urls_and_qualified_refs(&masked);
    let sbytes = stripped.as_bytes();
    let mut i = 0;
    while i < sbytes.len() {
        if sbytes[i] == b'#' {
            let left_ok = i == 0 || (!is_js_word(sbytes[i - 1]) && sbytes[i - 1] != b'#');
            let mut j = i + 1;
            while j < sbytes.len() && sbytes[j].is_ascii_digit() {
                j += 1;
            }
            let right_ok = j == sbytes.len() || !is_js_word(sbytes[j]);
            if left_ok && j > i + 1 && right_ok {
                let token = String::from_utf8_lossy(&sbytes[i..j]).into_owned();
                let line = line_index_at(&stripped, i);
                if !result
                    .bare_refs
                    .iter()
                    .any(|b| b.source == source && b.token == token && b.line == line)
                {
                    result.bare_refs.push(BareRef {
                        source: source.to_string(),
                        line,
                        token,
                    });
                }
                i = j;
                continue;
            }
        }
        i += 1;
    }

    let mut reported: HashSet<(String, usize, String)> = HashSet::new();
    for b in &result.bare_refs {
        let key = (b.source.clone(), b.line, b.token.clone());
        if !reported.insert(key) {
            continue;
        }
        let needle = format!("bare {}", b.token);
        if !result.errors.iter().any(|e| e.contains(&needle)) {
            result.errors.push(format!(
                "{}:{}: bare issue ref {}; use {fork_repo}#N (never bare #N)",
                b.source, b.line, b.token
            ));
        }
    }
    result
}

fn flatten_commits(raw: &Value, out: &mut Vec<Value>) {
    match raw {
        Value::Array(arr) => {
            for item in arr {
                flatten_commits(item, out);
            }
        }
        Value::Object(map) => {
            if let Some(Value::Array(arr)) = map.get("commits") {
                for item in arr {
                    flatten_commits(item, out);
                }
            } else {
                out.push(raw.clone());
            }
        }
        _ => {}
    }
}

fn normalize_commits(raw: &Value) -> Vec<NormalizedCommit> {
    let mut flat = Vec::new();
    flatten_commits(raw, &mut flat);
    flat.into_iter()
        .filter_map(|c| {
            let obj = c.as_object()?;
            let sha_full = obj
                .get("oid")
                .or_else(|| obj.get("sha"))
                .or_else(|| obj.get("fullSha"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let sha = if sha_full.is_empty() {
                "(commit)".to_string()
            } else {
                first_n_chars(sha_full, 9)
            };
            let mut headline = obj.get("messageHeadline").and_then(Value::as_str);
            let mut body = obj.get("messageBody").and_then(Value::as_str);
            if headline.is_none() && body.is_none() {
                let msg = obj
                    .get("commit")
                    .and_then(|v| v.get("message"))
                    .or_else(|| obj.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if let Some(idx) = msg.find('\n') {
                    headline = Some(&msg[..idx]);
                    body = Some(&msg[idx + 1..]);
                } else {
                    headline = Some(msg);
                    body = Some("");
                }
            }
            if obj.contains_key("subject") || obj.contains_key("body") {
                if let Some(s) = obj.get("subject").and_then(Value::as_str) {
                    headline = Some(s);
                }
                if let Some(b) = obj.get("body").and_then(Value::as_str) {
                    body = Some(b);
                }
            }
            Some(NormalizedCommit {
                sha,
                subject: headline.unwrap_or("").to_string(),
                body: body.unwrap_or("").to_string(),
            })
        })
        .collect()
}

fn analyze_title(title: &str, fork_repo: &str) -> Vec<String> {
    if title.trim().is_empty() {
        return Vec::new();
    }
    let a = parse_tokens(title, fork_repo, "pr-title", false);
    let mut errors = Vec::new();
    if !a.bare_refs.is_empty() {
        let mut uniq = Vec::new();
        for b in &a.bare_refs {
            if !uniq.contains(&b.token) {
                uniq.push(b.token.clone());
            }
        }
        errors.push(format!(
            "pr-title: bare issue ref(s) are not allowed in PR title: {}",
            uniq.join(", ")
        ));
    }
    if !a.close_refs.is_empty()
        || !a.tracked_refs.is_empty()
        || !a.plain_refs.is_empty()
        || !a.rejected_closing_refs.is_empty()
        || !a.closing_errors.is_empty()
    {
        errors.push(
            "pr-title: PR title must stay clean imperative without fork issue tags/tokens (classify issues in the PR body)"
                .to_string(),
        );
    }
    errors
}

pub fn analyze_pull_request(inputs: &IssueTokenInputs) -> IssueTokenReport {
    let fork_repo = if inputs.fork_repo.trim().is_empty() {
        DEFAULT_FORK_REPO.to_string()
    } else {
        inputs.fork_repo.trim().to_string()
    };
    let commits = normalize_commits(&inputs.commits_raw);
    let title_errors = analyze_title(&inputs.title, &fork_repo);
    let body_analysis = parse_tokens(&inputs.body, &fork_repo, "pr-body", true);
    let commit_analyses: Vec<(NormalizedCommit, TokenParseResult, TokenParseResult)> = commits
        .into_iter()
        .map(|c| {
            let subj_src = format!("commit {} subject", c.sha);
            let body_src = format!("commit {}", c.sha);
            let sa = parse_tokens(&c.subject, &fork_repo, &subj_src, false);
            let ba = parse_tokens(&c.body, &fork_repo, &body_src, false);
            (c, sa, ba)
        })
        .collect();

    let mut errors = Vec::new();
    let mut closing_errors = Vec::new();
    let mut warnings = Vec::new();

    for e in &title_errors {
        push_unique(&mut errors, e.clone());
        push_unique(&mut closing_errors, e.clone());
    }
    for e in &body_analysis.errors {
        push_unique(&mut errors, e.clone());
    }
    for e in &body_analysis.closing_errors {
        push_unique(&mut closing_errors, e.clone());
    }

    for (c, sa, ba) in &commit_analyses {
        for e in &sa.errors {
            push_unique(&mut errors, e.clone());
        }
        for e in &ba.errors {
            push_unique(&mut errors, e.clone());
        }
        for e in &ba.closing_errors {
            push_unique(&mut closing_errors, e.clone());
        }
        if !sa.close_refs.is_empty()
            || !sa.tracked_refs.is_empty()
            || !sa.plain_refs.is_empty()
            || !sa.bare_refs.is_empty()
            || !sa.rejected_closing_refs.is_empty()
        {
            push_unique(
                &mut errors,
                format!(
                    "commit {}: subject must stay clean imperative without issue tags/bare refs; put Closes/Tracked in refs in the commit body",
                    c.sha
                ),
            );
        }
        if !sa.close_refs.is_empty() || !sa.tracked_refs.is_empty() {
            push_unique(
                &mut errors,
                format!(
                    "commit {}: issue tokens belong in the commit body, not the subject",
                    c.sha
                ),
            );
        }
        if c.body.trim().is_empty() {
            if sa.close_refs.is_empty() && sa.tracked_refs.is_empty() {
                push_unique(
                    &mut errors,
                    format!(
                        "commit {} body must contain at least one 'Tracked in {fork_repo}#N' or 'Closes {fork_repo}#N' ref",
                        c.sha
                    ),
                );
            }
        } else if ba.close_refs.is_empty() && ba.tracked_refs.is_empty() {
            push_unique(
                &mut errors,
                format!(
                    "commit {} body must contain at least one 'Tracked in {fork_repo}#N' or 'Closes {fork_repo}#N' ref",
                    c.sha
                ),
            );
        }
    }

    for p in &body_analysis.plain_refs {
        if p.follow_up {
            push_unique(
                &mut errors,
                format!(
                    "pr-body:{}: follow-up mention {fork_repo}#{} is unclassified; use 'Tracked in {fork_repo}#{}' (plain mentions never close)",
                    p.line, p.issue, p.issue
                ),
            );
        } else {
            push_unique(
                &mut errors,
                format!(
                    "pr-body:{}: unclassified fork issue mention {fork_repo}#{}; classify as 'Closes {fork_repo}#{}' (completed) or 'Tracked in {fork_repo}#{}' (follow-up/tracked)",
                    p.line, p.issue, p.issue, p.issue
                ),
            );
        }
    }

    for (c, _, ba) in &commit_analyses {
        for p in &ba.plain_refs {
            if p.follow_up {
                push_unique(
                    &mut errors,
                    format!(
                        "commit {}:{}: follow-up mention {fork_repo}#{} is unclassified; use 'Tracked in {fork_repo}#{}'",
                        c.sha, p.line, p.issue, p.issue
                    ),
                );
            } else {
                push_unique(
                    &mut warnings,
                    format!(
                        "commit {}:{}: plain fork issue mention {fork_repo}#{} (use Tracked in/Closes to classify; it will not be auto-closed)",
                        c.sha, p.line, p.issue
                    ),
                );
            }
        }
    }

    if !inputs.body.trim().is_empty()
        && body_analysis.close_refs.is_empty()
        && body_analysis.tracked_refs.is_empty()
    {
        push_unique(
            &mut warnings,
            "pr-body: no Closes/Tracked in fork issue reference found; every PR should classify its tracking/follow-up issues"
                .to_string(),
        );
    }

    let mut close_set_bt = BTreeSet::new();
    let mut tracked_set_bt = BTreeSet::new();
    for r in &body_analysis.close_refs {
        close_set_bt.insert(r.issue);
    }
    for r in &body_analysis.tracked_refs {
        tracked_set_bt.insert(r.issue);
    }
    let mut follow_up_body_bt = BTreeSet::new();
    for r in &body_analysis.follow_up_refs {
        follow_up_body_bt.insert(r.issue);
    }
    let mut tracked_only_set_bt = tracked_set_bt.clone();
    tracked_only_set_bt.extend(&follow_up_body_bt);

    for (_, _, ba) in &commit_analyses {
        for r in &ba.close_refs {
            close_set_bt.insert(r.issue);
        }
        for r in &ba.tracked_refs {
            tracked_set_bt.insert(r.issue);
        }
    }

    let conflict: Vec<u64> = close_set_bt
        .intersection(&tracked_only_set_bt)
        .copied()
        .collect();
    if !conflict.is_empty() {
        let list = conflict
            .iter()
            .map(|n| format!("{fork_repo}#{n}"))
            .collect::<Vec<_>>()
            .join(", ");
        let msg = format!(
            "same issue(s) marked Closes and Tracked in/follow-up in the PR body or follow-up section: {list} (use Closes only for completed issues; Tracked in for follow-ups)"
        );
        push_unique(&mut errors, msg.clone());
        push_unique(&mut closing_errors, msg);
    }

    let tracked_only: Vec<u64> = tracked_only_set_bt
        .difference(&close_set_bt)
        .copied()
        .collect();
    let plain_issues: Vec<u64> = body_analysis
        .plain_refs
        .iter()
        .map(|r| r.issue)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut rejected_bt: BTreeSet<u64> = body_analysis
        .rejected_closing_refs
        .iter()
        .map(|r| r.issue)
        .collect();
    for (_, _, ba) in &commit_analyses {
        for r in &ba.rejected_closing_refs {
            rejected_bt.insert(r.issue);
        }
    }

    IssueTokenReport {
        fork_repo,
        title: inputs.title.clone(),
        title_errors,
        close_set: close_set_bt.into_iter().collect(),
        tracked_set: tracked_set_bt.into_iter().collect(),
        tracked_only,
        follow_up_body_set: follow_up_body_bt.into_iter().collect(),
        plain_issues,
        rejected_closing_issues: rejected_bt.into_iter().collect(),
        closing_errors,
        errors,
        warnings,
        commit_count: commit_analyses.len(),
        body_source_length: inputs.body.len(),
    }
}

pub fn format_issue_token_report(report: &IssueTokenReport) -> String {
    let f = &report.fork_repo;
    let fmt_list = |label: &str, issues: &[u64]| -> String {
        if issues.is_empty() {
            format!("  {label}: (none)")
        } else {
            let joined = issues
                .iter()
                .map(|n| format!("{f}#{n}"))
                .collect::<Vec<_>>()
                .join(", ");
            format!("  {label}: {joined}")
        }
    };
    let mut out = Vec::new();
    let title_part = if report.title.is_empty() {
        String::new()
    } else {
        format!("title=\"{}\" ", report.title)
    };
    out.push(format!(
        "PR issue-token guard ({f}): {title_part}commits={} bodyChars={}",
        report.commit_count, report.body_source_length
    ));
    out.push(fmt_list(
        "Close set (land closes only these)",
        &report.close_set,
    ));
    out.push(fmt_list(
        "Tracked in (never auto-closed)",
        &report.tracked_set,
    ));
    out.push(fmt_list("Tracked-only (not closed)", &report.tracked_only));
    let unclassified_follow: Vec<u64> = report
        .follow_up_body_set
        .iter()
        .copied()
        .filter(|n| !report.tracked_set.contains(n))
        .collect();
    out.push(fmt_list(
        "Unclassified follow-up mentions",
        &unclassified_follow,
    ));
    if !report.rejected_closing_issues.is_empty() {
        out.push(fmt_list(
            "Rejected closing tokens (not in close set)",
            &report.rejected_closing_issues,
        ));
    }
    for w in &report.warnings {
        out.push(format!("  WARN: {w}"));
    }
    for e in &report.errors {
        out.push(format!("  FAIL: {e}"));
    }
    if report.errors.is_empty() {
        let closed = if report.close_set.is_empty() {
            "none".to_string()
        } else {
            report
                .close_set
                .iter()
                .map(|n| format!("{f}#{n}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        out.push(format!(
            "RESULT: PASS (all fork issue tokens classified; close set: {closed})"
        ));
    } else {
        out.push(format!(
            "RESULT: FAIL ({} error(s))",
            report.errors.len()
        ));
    }
    out.join("\n")
}

struct SelftestCase {
    name: &'static str,
    expect_pass: bool,
    expect_close: Option<Vec<u64>>,
    title: String,
    body: String,
    commits: Value,
}

pub fn run_issue_token_selftest() -> Result<usize, String> {
    let f = DEFAULT_FORK_REPO;
    let commit = |sha: &str, subject: &str, body: &str| {
        serde_json::json!([{"sha": sha, "subject": subject, "body": body}])
    };
    let cases = vec![
        SelftestCase {
            name: "good: Closes tracking issue in PR body + Tracked in commits + Tracked in follow-ups",
            expect_pass: true,
            expect_close: Some(vec![382]),
            title: "Close C4 reference statuses and harden CI".to_string(),
            body: format!(
                "## Summary\n\nReference and CI hygiene update.\n\nCloses {f}#382\n\n## Follow-ups\n\n- Clean-core runtime handoff: Tracked in {f}#291.\n- Conversation refresh: Tracked in {f}#383."
            ),
            commits: serde_json::json!([
                {"sha": "aaaaaaaaa", "subject": "Update reference statuses", "body": format!("Tracked in {f}#382\n\nDetail.")},
                {"sha": "bbbbbbbbb", "subject": "Add CI guard", "body": format!("Tracked in {f}#382, {f}#383.")}
            ]),
        },
        SelftestCase {
            name: "good: ordinary closing token at line/bullet start with prose after",
            expect_pass: true,
            expect_close: Some(vec![382, 383]),
            title: "Clean title".to_string(),
            body: format!("## Summary\n\n- Fixes {f}#382\n- Closes {f}#383"),
            commits: commit("ababababa", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: negated closing \"does not fix\"",
            expect_pass: false,
            expect_close: Some(vec![]),
            title: "Clean title".to_string(),
            body: format!("This PR does not fix {f}#291."),
            commits: commit("bbbbbbbbb", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: future closing \"will fix ... later\"",
            expect_pass: false,
            expect_close: Some(vec![]),
            title: "Clean title".to_string(),
            body: format!("We will fix {f}#291 later."),
            commits: commit("ccccccccc", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: \"cannot close\"",
            expect_pass: false,
            expect_close: Some(vec![]),
            title: "Clean title".to_string(),
            body: format!("We cannot close {f}#291 in this change."),
            commits: commit("cccccccc1", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: \"not closing\"",
            expect_pass: false,
            expect_close: Some(vec![]),
            title: "Clean title".to_string(),
            body: format!("We are not closing {f}#291 here."),
            commits: commit("cccccccc2", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: closing keyword mid-sentence (non-imperative)",
            expect_pass: false,
            expect_close: Some(vec![]),
            title: "Clean title".to_string(),
            body: format!("This PR closes {f}#291."),
            commits: commit("cccccccc3", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "good: fenced code block/blockquote/inline code refs are ignored",
            expect_pass: true,
            expect_close: Some(vec![382]),
            title: "Clean title".to_string(),
            body: format!(
                "## Summary\n\nExample commands:\n\n```text\nCloses {f}#291\n#291\n```\n\n> Closes {f}#292\n\nInline example `Closes {f}#293` and `#294`.\n\nCloses {f}#382"
            ),
            commits: commit("ddddddddd", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "good: tilde fenced block with bare ref is ignored",
            expect_pass: true,
            expect_close: Some(vec![382]),
            title: "Clean title".to_string(),
            body: format!("~~~\nSee {f}#291 and #291\n~~~\n\nCloses {f}#382"),
            commits: commit("dddddddd1", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "good: completed issue closed only in commit and tracked in another",
            expect_pass: true,
            expect_close: Some(vec![400]),
            title: "Clean title".to_string(),
            body: format!("Closes {f}#400.\n\nFollow-ups: Tracked in {f}#401."),
            commits: commit(
                "eeeeeeeee",
                "Fix thing",
                &format!("Closes {f}#400\nTracked in {f}#401"),
            ),
        },
        SelftestCase {
            name: "bad: closing token near follow-up wording",
            expect_pass: false,
            expect_close: Some(vec![]),
            title: "Clean title".to_string(),
            body: format!("Closes {f}#382 (clean-core follow-up)."),
            commits: commit("fffffffff", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: closing token inside Follow-ups section is excluded from close set",
            expect_pass: false,
            expect_close: Some(vec![]),
            title: "Clean title".to_string(),
            body: format!("## Follow-ups\n\n- Closes {f}#291 (remaining runtime handoff)."),
            commits: commit("111111111", "Work", &format!("Tracked in {f}#291")),
        },
        SelftestCase {
            name: "agreement: valid Closes #382 + follow-up-section Closes #291 => close set only #382, error flagged",
            expect_pass: false,
            expect_close: Some(vec![382]),
            title: "Clean title".to_string(),
            body: format!(
                "Closes {f}#382\n\n## Follow-ups\n\n- Closes {f}#291 (runtime handoff remains open)."
            ),
            commits: commit("121212121", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: bare #N",
            expect_pass: false,
            expect_close: Some(vec![382]),
            title: "Clean title".to_string(),
            body: format!("Closes {f}#382; see #291."),
            commits: commit("131313131", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: unqualified closing token Closes #N",
            expect_pass: false,
            expect_close: Some(vec![]),
            title: "Clean title".to_string(),
            body: "Closes #382".to_string(),
            commits: commit("141414141", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: same issue Closes + Tracked in inside PR body",
            expect_pass: false,
            expect_close: Some(vec![382]),
            title: "Clean title".to_string(),
            body: format!("Closes {f}#382\n\nTracked in {f}#382"),
            commits: commit("151515151", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: same issue closed in PR body and in follow-up section",
            expect_pass: false,
            expect_close: Some(vec![291]),
            title: "Clean title".to_string(),
            body: format!("Closes {f}#291\n\n## Follow-ups\n\n- Tracked in {f}#291"),
            commits: commit("161616161", "Work", &format!("Tracked in {f}#291")),
        },
        SelftestCase {
            name: "bad: non-fork closing ref",
            expect_pass: false,
            expect_close: Some(vec![]),
            title: "Clean title".to_string(),
            body: "Closes pmbstyle/L2Solo#382".to_string(),
            commits: commit("171717171", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: unclassified fork mention in PR body",
            expect_pass: false,
            expect_close: Some(vec![]),
            title: "Clean title".to_string(),
            body: format!("Runtime issue {f}#291 remains open."),
            commits: commit("181818181", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: follow-up bullet mentions issue without Tracked in",
            expect_pass: false,
            expect_close: Some(vec![382]),
            title: "Clean title".to_string(),
            body: format!(
                "Closes {f}#382\n\n## Follow-ups\n\n- Runtime follow-up remains in {f}#291."
            ),
            commits: commit("191919191", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: commit missing issue ref",
            expect_pass: false,
            expect_close: Some(vec![382]),
            title: "Clean title".to_string(),
            body: format!("Closes {f}#382"),
            commits: commit("202020202", "Work without ref", "Just a body."),
        },
        SelftestCase {
            name: "bad: commit subject contains issue tag",
            expect_pass: false,
            expect_close: Some(vec![382]),
            title: "Clean title".to_string(),
            body: format!("Closes {f}#382"),
            commits: commit(
                "212121212",
                &format!("Work {f}#382"),
                &format!("Tracked in {f}#382"),
            ),
        },
        SelftestCase {
            name: "bad: PR title contains bare #N",
            expect_pass: false,
            expect_close: Some(vec![382]),
            title: "Fix #291 handling".to_string(),
            body: format!("Closes {f}#382"),
            commits: commit("222222222", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: PR title contains fork issue tag",
            expect_pass: false,
            expect_close: Some(vec![382]),
            title: format!("Handle {f}#291 regression"),
            body: format!("Closes {f}#382"),
            commits: commit("232323232", "Work", &format!("Tracked in {f}#382")),
        },
        SelftestCase {
            name: "bad: negated closing token in commit body",
            expect_pass: false,
            expect_close: Some(vec![]),
            title: "Clean title".to_string(),
            body: format!("Tracked in {f}#382."),
            commits: commit(
                "242424242",
                "Work",
                &format!("We will not close {f}#291 here.\nTracked in {f}#382"),
            ),
        },
    ];

    let mut failures = Vec::new();
    for c in &cases {
        let analysis = analyze_pull_request(&IssueTokenInputs {
            title: c.title.clone(),
            body: c.body.clone(),
            commits_raw: c.commits.clone(),
            fork_repo: f.to_string(),
        });
        let passed = analysis.errors.is_empty();
        let close_ok = c
            .expect_close
            .as_ref()
            .is_none_or(|exp| &analysis.close_set == exp);
        if passed != c.expect_pass || !close_ok {
            failures.push(format!(
                "FAIL [{}] passed={passed} expected={} close={:?} expected_close={:?} errors={:?}",
                c.name, c.expect_pass, analysis.close_set, c.expect_close, analysis.errors
            ));
        }
    }
    if !failures.is_empty() {
        return Err(failures.join("\n"));
    }
    Ok(cases.len())
}

pub fn load_issue_token_inputs(
    event_file: Option<&Path>,
    body_file: Option<&Path>,
    body_arg: Option<&str>,
    commits_file: Option<&Path>,
    title_arg: Option<&str>,
    repo_arg: Option<&str>,
) -> Result<IssueTokenInputs, String> {
    let mut body = body_arg.unwrap_or("").to_string();
    let mut title = title_arg.map(str::to_string);
    let mut commits_raw = Value::Array(Vec::new());

    if let Some(path) = event_file {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("cannot read --event-file {}: {e}", path.display()))?;
        let event: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid JSON in --event-file {}: {e}", path.display()))?;
        let pr = event.get("pull_request").unwrap_or(&event);
        if let Some(b) = pr.get("body") {
            body = b.as_str().unwrap_or("").to_string();
        }
        if title.is_none() {
            if let Some(t) = pr.get("title").and_then(Value::as_str) {
                title = Some(t.to_string());
            }
        }
    }
    if let Some(path) = body_file {
        body = fs::read_to_string(path)
            .map_err(|e| format!("cannot read --body-file {}: {e}", path.display()))?;
    }
    if let Some(path) = commits_file {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("cannot read --commits-file {}: {e}", path.display()))?;
        commits_raw = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid JSON in --commits-file {}: {e}", path.display()))?;
    }
    let fork_repo = repo_arg
        .map(str::to_string)
        .or_else(|| std::env::var("PR_ISSUE_FORK_REPO").ok())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_FORK_REPO.to_string());

    Ok(IssueTokenInputs {
        title: title.unwrap_or_default(),
        body,
        commits_raw,
        fork_repo,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "l2_repo_checks_{prefix}_{}_{}",
            std::process::id(),
            nanos
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn write_file(root: &Path, rel: &str, content: &str) {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, content).expect("write file");
    }

    #[test]
    fn issue_token_selftest_all_25_cases_pass() {
        let count = run_issue_token_selftest().expect("all 25 issue-token cases pass");
        assert_eq!(count, 25);
    }

    #[test]
    fn tables_positive_and_negative_controls() {
        let dir = make_temp_dir("tables");
        let non_strict = check_tables(&dir, false);
        assert!(non_strict.ok);
        assert_eq!(non_strict.warnings.len(), 2);
        let strict_missing = check_tables(&dir, true);
        assert!(!strict_missing.ok);
        assert_eq!(strict_missing.errors.len(), 2);

        write_file(
            &dir,
            "data/Bots/spot-reward-npcs.json",
            r#"{"schema":1,"rows":[["spot_a",[[20001,1.0,[[1,0]]]],10,20,5]]}"#,
        );
        write_file(
            &dir,
            "data/Bots/town-ways.json",
            r#"{"header":{"schema":1,"generator":"scripts/generate-town-ways.js"},"towns":{"giran":{"spurs":[{"points":[1,2,3],"toNpc":[4,5,6],"at":[7,8,9]}]}},"ways":{"spot_a":{"town":"giran","out":[1,2,3,4,5,6],"back":[6,5,4,3,2,1],"spurs":[{"points":[1,2,3]}]}}}"#,
        );
        write_file(
            &dir,
            "data/Bots/spot-table.json",
            r#"{"header":{"schema":1,"generator":"scripts/generate-spot-table.js","inputs":{"bandLevels":5,"maxLevel":80}},"roles":["fighter"],"shots":["none"],"gaps":[0],"rowFields":["minGap","refGap","kph","busy","deaths","exp","sp","adena","loot","shots","potions"],"curveFields":["kph"],"spots":[["spot_a",10]],"rows":[[[0,0,12,0,0,100,10,5,1,0,0]]],"curves":{"fighter":{"1-5":{"kph":[12]}}}}"#,
        );
        write_file(
            &dir,
            "data/Bots/hunt/spots.json",
            r#"{"header":{"schema":1,"generator":"scripts/hunt-tables/build.js"}}"#,
        );
        let ok = check_tables(&dir, true);
        assert!(ok.ok, "unexpected table errors: {:?}", ok.errors);
        assert_eq!(ok.fresh.len(), 4);

        write_file(
            &dir,
            "data/Bots/town-ways.json",
            r#"{"header":{"schema":1,"generator":"scripts/generate-town-ways.js"},"towns":{"giran":{}},"ways":{"spot_a":{"town":"dion","out":[1,2,3,4,5,6]}}}"#,
        );
        let bad_town = check_tables(&dir, true);
        assert!(!bad_town.ok);
        assert!(bad_town.errors.iter().any(|e| e.contains("malformed way")));

        write_file(
            &dir,
            "data/Bots/spot-reward-npcs.json",
            r#"{"schema":1,"rows":[["spot_a",[[20001.5,1.0]],10,20]]}"#,
        );
        let bad_npc = check_tables(&dir, true);
        assert!(!bad_npc.ok);
        assert!(bad_npc
            .errors
            .iter()
            .any(|e| e.contains("malformed NPC entry")));

        write_file(
            &dir,
            "data/Bots/spot-table.json",
            r#"{"header":{"schema":1,"generator":"scripts/generate-spot-table.js","inputs":{"bandLevels":5,"maxLevel":80}},"roles":["fighter"],"shots":["none"],"gaps":[0],"rowFields":["minGap","refGap","kph","busy","deaths","exp","sp","adena","loot","shots","potions"],"curveFields":["kph"],"spots":[["spot_a",10]],"rows":[[null]],"curves":{"fighter":{"1-5":{"kph":[12]}}}}"#,
        );
        let bad_spot = check_tables(&dir, true);
        assert!(!bad_spot.ok);
        assert!(bad_spot
            .errors
            .iter()
            .any(|e| e.contains("zero huntable rows")));

        write_file(
            &dir,
            "data/Bots/hunt/spots.json",
            r#"{"header":{"schema":1,"generator":"scripts/other.js"}}"#,
        );
        let bad_hunt = check_tables(&dir, true);
        assert!(!bad_hunt.ok);
        assert!(bad_hunt
            .errors
            .iter()
            .any(|e| e.contains("invalid header")));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn syntax_check_positive_and_negative_controls() {
        let dir = make_temp_dir("syntax");
        write_file(&dir, "scripts/ok.js", "const x = 1 + 2;\nconsole.log(x);\n");
        write_file(&dir, "launcher/ok.cjs", "module.exports = { ok: true };\n");
        write_file(&dir, "scripts/node_modules/bad.js", "function ( {");

        let ok = check_syntax(&dir);
        assert!(ok.ok, "unexpected syntax error: {:?}", ok.error);
        assert_eq!(ok.checked_files, 2);

        write_file(&dir, "scripts/broken.js", "const = ;\n");
        let bad = check_syntax(&dir);
        assert!(!bad.ok);
        assert_eq!(bad.failed_file.as_deref(), Some("scripts/broken.js"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn syntax_failed_file_normalizes_backslashes() {
        let root = Path::new("/repo");
        assert_eq!(
            format_syntax_rel_path(root, Path::new("/repo/scripts/ok.js")),
            "scripts/ok.js"
        );
        assert_eq!(
            format_syntax_rel_path(root, &root.join(r"scripts\broken.js")),
            "scripts/broken.js"
        );
        assert_eq!(
            format_syntax_rel_path(root, &root.join(r"scripts\nested\broken.js")),
            "scripts/nested/broken.js"
        );
        assert_eq!(
            format_syntax_rel_path(
                Path::new(r"C:\repo"),
                Path::new(r"C:\other\scripts\broken.js")
            ),
            "C:/other/scripts/broken.js"
        );
    }

    #[test]
    fn ci_workflows_negative_controls() {
        let dir = make_temp_dir("workflows");
        write_file(&dir, ".node-version", "20.0.0\n");
        write_file(
            &dir,
            "package.json",
            r#"{"l2soloRelease":{"runtimeVersion":"22.23.0"}}"#,
        );
        write_file(
            &dir,
            "launcher/package.json",
            r#"{"serverRuntimeVersion":"22.23.0"}"#,
        );
        write_file(
            &dir,
            ".github/workflows/bad.yml",
            "on:\n  pull_request:\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@main\n      - uses: actions/setup-node@v4\n        node-version: '22'\n",
        );
        let report = check_ci_workflows(&dir);
        assert!(!report.ok);
        assert!(report.errors.iter().any(|e| e.contains("expected 22.23.0")));
        assert!(report.errors.iter().any(|e| e.contains("@main")));
        assert!(report.errors.iter().any(|e| e.contains("setup-node composite")));
        assert!(report.errors.iter().any(|e| e.contains("floating Node 22")));
        assert!(report.errors.iter().any(|e| e.contains("missing timeout-minutes")));
        assert!(report.errors.iter().any(|e| e.contains("missing concurrency")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn issue_token_utf8_and_smart_apostrophe_safety() {
        let report = analyze_pull_request(&IssueTokenInputs {
            title: "Clean title".to_string(),
            body: format!(
                "We can\u{2019}t close {DEFAULT_FORK_REPO}#100 — tracked separately.\n\nCloses {DEFAULT_FORK_REPO}#200"
            ),
            commits_raw: serde_json::json!([
                {"oid": "123456789abcdef", "message": format!("Subject line\n\nTracked in {DEFAULT_FORK_REPO}#200\n")}
            ]),
            fork_repo: DEFAULT_FORK_REPO.to_string(),
        });
        assert!(!report.errors.is_empty());
        assert_eq!(report.rejected_closing_issues, vec![100]);
        assert_eq!(report.close_set, vec![200]);

        let utf8 = analyze_pull_request(&IssueTokenInputs {
            title: "Fix İnteraction".to_string(),
            body: format!("Closes {DEFAULT_FORK_REPO}#501\n\nNote: café — résumé."),
            commits_raw: serde_json::json!([
                {"sha": "abcdef123456", "subject": "Handle café", "body": format!("Tracked in {DEFAULT_FORK_REPO}#501")}
            ]),
            fork_repo: DEFAULT_FORK_REPO.to_string(),
        });
        assert!(utf8.errors.is_empty(), "unexpected errors: {:?}", utf8.errors);
        assert_eq!(utf8.close_set, vec![501]);
    }
}
