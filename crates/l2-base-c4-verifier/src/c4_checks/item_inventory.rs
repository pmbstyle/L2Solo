#![forbid(unsafe_code)]
//! Native Rust port of `verification/c4/data-audit/check_item_inventory_integrity.mjs`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

use super::{
    format_js_f64, format_js_json, format_js_json_compact, oval_object_is, read_ordered_json,
    read_text, sha256_file_hex, split_crlf_lines, OVal,
};

pub const ISSUE_URL: &str = "https://github.com/TON14/L2Solo/issues/318";
const ITEM_SUBDIRS: [&str; 3] = ["Armors", "Weapons", "Others"];
const ITEM_ROOT: &str = "data/Items";
const RECIPES_PATH: &str = "data/Recipes/recipes.csv";
const REWARD_DIR: &str = "data/Npcs/Rewards";
const DATA_LOADER_PATH: &str = "crates/l2-server/src/data_loader.rs";
const SHOP_DATA_PATH: &str = "crates/l2-items-core/src/npc_shop_buy_lists_data.rs";
const QUEST_NPCS_PATH: &str = "data/Pets/c4-quest-npcs.json";
const GRAND_BOSS_PATH: &str = "data/RaidBoss/c4_grand_bosses.json";
const FULL_ITEM_SNAPSHOT_PATH: &str = "verification/c4/data-audit/c4-full-item-snapshot.json";
const FULL_RECIPE_SNAPSHOT_PATH: &str = "verification/c4/data-audit/c4-full-recipe-snapshot.json";

const SOURCE_SCOPE: [&str; 9] = [
    "data/Items/{Armors,Weapons,Others}/*.json (native load order: base files before c4_* files, then alphabetical)",
    "data/RaidBoss/c4_grand_bosses.json items[] overlay (appended after the item catalogs)",
    "data/Recipes/recipes.csv",
    "data/Npcs/Rewards/*.json (51 files: rewards.json plus the 50 zone reward files in the loader manifest)",
    "data/Pets/c4-quest-npcs.json rewards[]",
    "crates/l2-items-core/src/npc_shop_buy_lists_data.rs (embedded buy-list data table, parsed as data)",
    "data/Npcs/*.json (65 top-level files), data/Pets/c4-quest-npcs.json and crates/l2-server/src/data_loader.rs for shop NPC reference closure, loader manifest closure and inline late-town NPC ids (the loader source and all read NPC files are hashed in sourceFiles)",
    "verification/c4/data-audit/c4-full-item-snapshot.json (public-safe full C4 item snapshot: 7,849 four-build canonical items; 7,838 public C4 ids + 11 four-build-only)",
    "verification/c4/data-audit/c4-full-recipe-snapshot.json (public-safe full C4 recipe snapshot: 782 canonical rows with four-build NPC fees and public CSV fee divergence)",
];

fn as_js_int(v: &OVal) -> Option<i64> {
    match v {
        OVal::Int(n) => Some(*n),
        OVal::UInt(n) => i64::try_from(*n).ok(),
        OVal::Float(n) => super::f64_to_i64_exact(*n),
        _ => None,
    }
}

fn is_finite_non_neg(v: Option<&OVal>) -> Option<f64> {
    let f = v?.as_f64()?;
    if f.is_finite() && f >= 0.0 {
        Some(f)
    } else {
        None
    }
}

fn is_non_neg_int(v: Option<&OVal>) -> bool {
    v.and_then(as_js_int).is_some_and(|n| n >= 0)
}

fn is_pos_int(v: Option<&OVal>) -> bool {
    v.and_then(as_js_int).is_some_and(|n| n > 0)
}

fn is_valid_self_id(v: Option<&OVal>) -> Option<u32> {
    let n = as_js_int(v?)?;
    u32::try_from(n).ok()
}

fn sha_rel(root: &Path, rel: &str) -> Result<String, String> {
    sha256_file_hex(&root.join(rel))
}

fn read_rel_text(root: &Path, rel: &str) -> Result<String, String> {
    read_text(&root.join(rel))
}

fn read_rel_json(root: &Path, rel: &str) -> Result<OVal, String> {
    read_ordered_json(&root.join(rel))
}

fn flatten_leaf_paths(value: &OVal, prefix: &str, out: &mut BTreeMap<String, String>) {
    match value {
        OVal::Arr(_) => {
            out.insert(prefix.to_string(), format_js_json_compact(value));
        }
        OVal::Obj(entries) => {
            let mut sorted: Vec<(&str, &OVal)> =
                entries.iter().map(|(k, v)| (k.as_str(), v)).collect();
            sorted.sort_by(|a, b| a.0.cmp(b.0));
            for (k, v) in sorted {
                let child = if prefix.is_empty() {
                    k.to_string()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten_leaf_paths(v, &child, out);
            }
        }
        _ => {
            out.insert(prefix.to_string(), format_js_json_compact(value));
        }
    }
}

#[derive(Clone, Debug)]
pub struct CatalogEntry {
    pub file: String,
    pub row: OVal,
}

#[derive(Clone, Debug)]
pub struct ParsedRecipeItem {
    pub self_id: i64,
    pub amount: i64,
}

#[derive(Clone, Debug)]
pub struct ParsedRecipe {
    pub line_number: usize,
    pub recipe_type: &'static str,
    pub name: String,
    pub recipe_id: i64,
    pub recipe_item_id: i64,
    pub level: i64,
    pub materials: Vec<ParsedRecipeItem>,
    pub product_id: i64,
    pub product_count: i64,
    pub npc_fee: Vec<ParsedRecipeItem>,
    pub mp_cost: i64,
    pub success_rate: i64,
}

#[derive(Clone, Debug)]
pub struct ParsedRecipesResult {
    pub recipes: Vec<ParsedRecipe>,
    pub stats: OVal,
    pub line_count: usize,
}

#[derive(Clone, Debug)]
pub struct D2AuditData {
    pub source_files: OVal,
    pub reference_files: OVal,
    pub full_c4_reference: OVal,
    pub expected: OVal,
}

fn audit_item_catalog(root: &Path) -> Result<(BTreeMap<String, String>, HashMap<u32, CatalogEntry>, OVal, OVal, OVal), String> {
    let mut source_files: BTreeMap<String, String> = BTreeMap::new();
    let item_root_abs = root.join(ITEM_ROOT);
    let mut subdirs_on_disk: Vec<String> = Vec::new();
    for entry in fs::read_dir(&item_root_abs)
        .map_err(|e| format!("failed to read {}: {e}", item_root_abs.display()))?
        .filter_map(Result::ok)
    {
        if entry.path().is_dir() {
            subdirs_on_disk.push(entry.file_name().to_string_lossy().to_string());
        }
    }
    let mut unexpected_subdirs: Vec<String> = subdirs_on_disk
        .iter()
        .filter(|n| !ITEM_SUBDIRS.contains(&n.as_str()))
        .cloned()
        .collect();
    unexpected_subdirs.sort();
    let missing_subdirs: Vec<&str> = ITEM_SUBDIRS
        .iter()
        .copied()
        .filter(|n| !subdirs_on_disk.iter().any(|d| d == n))
        .collect();

    let mut occurrences: BTreeMap<u32, Vec<CatalogEntry>> = BTreeMap::new();
    let mut all_rows: Vec<CatalogEntry> = Vec::new();
    let mut full_order: Vec<u32> = Vec::new();
    let mut full_seen: HashSet<u32> = HashSet::new();
    let mut non_array_files: Vec<String> = Vec::new();
    let mut files = 0i64;
    let mut array_rows = 0i64;
    let mut rows_without_valid_self_id = 0i64;

    for sub in ITEM_SUBDIRS {
        let dir_rel = format!("{ITEM_ROOT}/{sub}");
        let dir_abs = root.join(&dir_rel);
        if !dir_abs.exists() {
            continue;
        }
        let mut names: Vec<String> = Vec::new();
        for entry in fs::read_dir(&dir_abs)
            .map_err(|e| format!("failed to read {}: {e}", dir_abs.display()))?
            .filter_map(Result::ok)
        {
            let fname = entry.file_name().to_string_lossy().to_string();
            if entry.path().is_file() && !fname.starts_with('.') && fname.ends_with(".json") {
                names.push(fname);
            }
        }
        names.sort_by(|a, b| {
            let ca = u8::from(a.starts_with("c4_"));
            let cb = u8::from(b.starts_with("c4_"));
            ca.cmp(&cb).then_with(|| a.cmp(b))
        });
        for name in names {
            let rel = format!("{dir_rel}/{name}");
            files += 1;
            source_files.insert(rel.clone(), sha_rel(root, &rel)?);
            let doc = read_rel_json(root, &rel)?;
            let Some(arr) = doc.as_arr() else {
                non_array_files.push(rel);
                continue;
            };
            for row in arr {
                array_rows += 1;
                let Some(self_id) = (if row.is_obj() {
                    is_valid_self_id(row.get("selfId"))
                } else {
                    None
                }) else {
                    rows_without_valid_self_id += 1;
                    continue;
                };
                let ce = CatalogEntry {
                    file: rel.clone(),
                    row: row.clone(),
                };
                occurrences.entry(self_id).or_default().push(ce.clone());
                if full_seen.insert(self_id) {
                    full_order.push(self_id);
                }
                all_rows.push(ce);
            }
        }
    }

    let grand_root = read_rel_json(root, GRAND_BOSS_PATH)?;
    source_files.insert(GRAND_BOSS_PATH.to_string(), sha_rel(root, GRAND_BOSS_PATH)?);
    let grand_rows = grand_root.get("items").and_then(OVal::as_arr).unwrap_or(&[]);
    let mut grand_boss_entries: Vec<CatalogEntry> = Vec::new();
    for row in grand_rows {
        let Some(self_id) = (if row.is_obj() {
            is_valid_self_id(row.get("selfId"))
        } else {
            None
        }) else {
            rows_without_valid_self_id += 1;
            continue;
        };
        if full_seen.insert(self_id) {
            full_order.push(self_id);
        }
        let ce = CatalogEntry {
            file: GRAND_BOSS_PATH.to_string(),
            row: row.clone(),
        };
        grand_boss_entries.push(ce.clone());
        all_rows.push(ce);
    }

    let mut catalog: HashMap<u32, CatalogEntry> = HashMap::new();
    for (&self_id, entries) in &occurrences {
        catalog.insert(self_id, entries[0].clone());
    }
    let grand_boss_item_ids: Vec<u32> = grand_boss_entries
        .iter()
        .filter_map(|e| is_valid_self_id(e.row.get("selfId")))
        .collect();
    let grand_boss_overlaps: Vec<u32> = grand_boss_item_ids
        .iter()
        .copied()
        .filter(|id| catalog.contains_key(id))
        .collect();
    let mut full_catalog = catalog.clone();
    for entry in &grand_boss_entries {
        if let Some(id) = is_valid_self_id(entry.row.get("selfId")) {
            full_catalog.entry(id).or_insert_with(|| entry.clone());
        }
    }

    let mut duplicates = Vec::new();
    for (&self_id, entries) in &occurrences {
        if entries.len() < 2 {
            continue;
        }
        let mut first_leaf = BTreeMap::new();
        flatten_leaf_paths(&entries[0].row, "", &mut first_leaf);
        let mut diff_paths: BTreeSet<String> = BTreeSet::new();
        for entry in &entries[1..] {
            let mut leaf = BTreeMap::new();
            flatten_leaf_paths(&entry.row, "", &mut leaf);
            for k in first_leaf.keys().chain(leaf.keys()) {
                if first_leaf.get(k) != leaf.get(k) {
                    diff_paths.insert(k.clone());
                }
            }
        }
        let name = entries[0]
            .row
            .get("template")
            .and_then(|t| t.get("name"))
            .filter(|v| v.js_truthy())
            .map(OVal::js_to_string)
            .unwrap_or_default();
        let occ_vals: Vec<OVal> = entries
            .iter()
            .map(|e| {
                OVal::obj_from(vec![
                    ("file", OVal::str(&e.file)),
                    (
                        "class2",
                        e.row
                            .get("template")
                            .and_then(|t| t.get("class2"))
                            .cloned()
                            .unwrap_or(OVal::Null),
                    ),
                    (
                        "stackable",
                        e.row
                            .get("etc")
                            .and_then(|t| t.get("stackable"))
                            .cloned()
                            .unwrap_or(OVal::Null),
                    ),
                ])
            })
            .collect();
        duplicates.push(OVal::obj_from(vec![
            ("selfId", OVal::UInt(u64::from(self_id))),
            ("name", OVal::str(name)),
            ("occurrences", OVal::Arr(occ_vals)),
            (
                "differingPaths",
                OVal::Arr(diff_paths.into_iter().map(OVal::str).collect()),
            ),
            ("winnerFile", OVal::str(&entries[0].file)),
        ]));
    }

    let mut explicit_true = 0i64;
    let mut explicit_false = 0i64;
    let mut missing_in_data_items = 0i64;
    let mut bad_flag_values = 0i64;
    let mut missing_by_kind: BTreeMap<String, i64> = BTreeMap::new();
    for entry in catalog.values() {
        let flag = entry
            .row
            .get("etc")
            .filter(|e| e.is_obj())
            .and_then(|e| e.get("stackable"));
        match flag {
            None => {
                missing_in_data_items += 1;
                let kind = entry
                    .row
                    .get("template")
                    .and_then(|t| t.get("kind"))
                    .filter(|v| v.js_truthy())
                    .map(OVal::js_to_string)
                    .unwrap_or_else(|| "(missing)".to_string());
                *missing_by_kind.entry(kind).or_insert(0) += 1;
            }
            Some(OVal::Bool(true)) => explicit_true += 1,
            Some(OVal::Bool(false)) => explicit_false += 1,
            Some(_) => bad_flag_values += 1,
        }
    }
    let mut grand_boss_missing = 0i64;
    let mut grand_boss_bad_flags = 0i64;
    for entry in &grand_boss_entries {
        let flag = entry
            .row
            .get("etc")
            .filter(|e| e.is_obj())
            .and_then(|e| e.get("stackable"));
        match flag {
            None => grand_boss_missing += 1,
            Some(OVal::Bool(_)) => {}
            Some(_) => grand_boss_bad_flags += 1,
        }
    }
    let mut missing_kind_obj = OVal::obj();
    for (k, v) in missing_by_kind {
        missing_kind_obj.set(k, OVal::Int(v));
    }

    let mut bad_prices = 0i64;
    let mut bad_masses = 0i64;
    for entry in &all_rows {
        let tpl = entry.row.get("template").filter(|t| t.is_obj());
        if is_finite_non_neg(tpl.and_then(|t| t.get("price"))).is_none() {
            bad_prices += 1;
        }
        if is_finite_non_neg(tpl.and_then(|t| t.get("mass"))).is_none() {
            bad_masses += 1;
        }
    }
    let mut max_price: Option<(f64, u32, String)> = None;
    let mut max_mass: Option<(f64, u32, String)> = None;
    // Iterate in JS Map insertion order (file load order, then grand-boss overlay) for exact tie-breaking.
    for &id in &full_order {
        let entry = &full_catalog[&id];
        let tpl = entry.row.get("template").filter(|t| t.is_obj());
        if let Some(p) = is_finite_non_neg(tpl.and_then(|t| t.get("price"))) {
            if max_price.as_ref().is_none_or(|(cur, _, _)| p > *cur) {
                max_price = Some((p, id, entry.file.clone()));
            }
        }
        if let Some(m) = is_finite_non_neg(tpl.and_then(|t| t.get("mass"))) {
            if max_mass.as_ref().is_none_or(|(cur, _, _)| m > *cur) {
                max_mass = Some((m, id, entry.file.clone()));
            }
        }
    }

    let max_to_oval = |v: Option<(f64, u32, String)>| match v {
        Some((val, id, file)) => OVal::obj_from(vec![
            ("value", OVal::Float(val)),
            ("selfId", OVal::UInt(u64::from(id))),
            ("file", OVal::str(file)),
        ]),
        None => OVal::obj_from(vec![
            ("value", OVal::Null),
            ("selfId", OVal::Null),
            ("file", OVal::Null),
        ]),
    };

    let item_catalog = OVal::obj_from(vec![
        (
            "subdirectories",
            OVal::Arr(ITEM_SUBDIRS.iter().map(|s| OVal::str(*s)).collect()),
        ),
        (
            "unexpectedSubdirectories",
            OVal::Arr(unexpected_subdirs.into_iter().map(OVal::str).collect()),
        ),
        (
            "missingSubdirectories",
            OVal::Arr(missing_subdirs.into_iter().map(OVal::str).collect()),
        ),
        ("files", OVal::Int(files)),
        (
            "nonArrayFiles",
            OVal::Arr(non_array_files.into_iter().map(OVal::str).collect()),
        ),
        ("arrayRows", OVal::Int(array_rows)),
        ("rowsWithoutValidSelfId", OVal::Int(rows_without_valid_self_id)),
        ("uniqueSelfIds", OVal::UInt(catalog.len() as u64)),
        ("fullCatalogSelfIds", OVal::UInt(full_catalog.len() as u64)),
        (
            "grandBossItemIds",
            OVal::Arr(grand_boss_item_ids.into_iter().map(|id| OVal::UInt(u64::from(id))).collect()),
        ),
        (
            "grandBossOverlapsCatalog",
            OVal::Arr(grand_boss_overlaps.into_iter().map(|id| OVal::UInt(u64::from(id))).collect()),
        ),
        ("duplicates", OVal::Arr(duplicates)),
    ]);

    let stackable_flags = OVal::obj_from(vec![
        ("explicitTrue", OVal::Int(explicit_true)),
        ("explicitFalse", OVal::Int(explicit_false)),
        ("missingInDataItems", OVal::Int(missing_in_data_items)),
        ("missingByKind", missing_kind_obj),
        ("badFlagValues", OVal::Int(bad_flag_values)),
        ("grandBossMissing", OVal::Int(grand_boss_missing)),
        ("grandBossBadFlags", OVal::Int(grand_boss_bad_flags)),
        (
            "fullCatalogMissing",
            OVal::Int(missing_in_data_items + grand_boss_missing),
        ),
    ]);

    let price_mass = OVal::obj_from(vec![
        ("badPrices", OVal::Int(bad_prices)),
        ("badMasses", OVal::Int(bad_masses)),
        ("maxPrice", max_to_oval(max_price)),
        ("maxMass", max_to_oval(max_mass)),
    ]);

    Ok((source_files, full_catalog, item_catalog, stackable_flags, price_mass))
}

fn is_gap_ws_or_comma(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_whitespace() || b == b',')
}

fn parse_item_list_strict(value: &str) -> (Vec<ParsedRecipeItem>, bool) {
    let mut items = Vec::new();
    let mut malformed = false;
    let bytes = value.as_bytes();
    let mut last_index = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            let mut j = i + 1;
            let id_start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > id_start && j < bytes.len() && bytes[j] == b'(' {
                let c_start = j + 1;
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j > c_start && j + 1 < bytes.len() && bytes[j] == b')' && bytes[j + 1] == b']' {
                    if !is_gap_ws_or_comma(&value[last_index..i]) {
                        malformed = true;
                        break;
                    }
                    let id = value[id_start..c_start - 1].parse::<i64>().unwrap_or(0);
                    let amt = value[c_start..j].parse::<i64>().unwrap_or(0);
                    items.push(ParsedRecipeItem {
                        self_id: id,
                        amount: amt,
                    });
                    last_index = j + 2;
                    i = last_index;
                    continue;
                }
            }
        }
        i += 1;
    }
    if !malformed && !is_gap_ws_or_comma(&value[last_index..]) {
        malformed = true;
    }
    (items, malformed)
}

fn is_signed_int_str(s: &str) -> bool {
    let rest = s.strip_prefix('-').unwrap_or(s);
    !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
}

pub fn parse_recipe_csv(root: &Path) -> Result<ParsedRecipesResult, String> {
    let text = read_rel_text(root, RECIPES_PATH)?;
    let mut raw_lines = split_crlf_lines(&text);
    if raw_lines.last().copied() == Some("") {
        raw_lines.pop();
    }
    let mut recipes = Vec::new();
    let mut malformed_rows = 0i64;
    let mut invalid_types = 0i64;
    let mut extra_field_rows = 0i64;
    let mut bad_numeric_fields = 0i64;
    let mut malformed_item_lists = 0i64;
    let mut empty_materials = 0i64;
    let mut empty_npc_fees = 0i64;
    let mut non_pos_mat_amounts = 0i64;
    let mut neg_fee_amounts = 0i64;
    let mut invalid_levels = 0i64;
    let mut neg_mp_costs = 0i64;
    let mut non_pos_prod_counts = 0i64;
    let mut invalid_success_rates = 0i64;
    let mut non_pos_recipe_ids = 0i64;
    let mut non_pos_recipe_item_ids = 0i64;
    let mut non_pos_product_ids = 0i64;

    for (index, raw_line) in raw_lines.iter().enumerate() {
        let line_number = index + 1;
        let trimmed = raw_line.trim();
        let parts: Vec<&str> = trimmed.split(';').collect();
        if parts.len() < 11 || parts[0].is_empty() {
            malformed_rows += 1;
            continue;
        }
        if parts[0] != "dwarven" && parts[0] != "common" {
            invalid_types += 1;
        }
        if parts.len() > 11 && parts[11..].iter().any(|v| !v.trim().is_empty()) {
            extra_field_rows += 1;
        }
        let mut parse_col = |col: usize| -> i64 {
            let rv = parts.get(col).copied().unwrap_or("").trim();
            if !is_signed_int_str(rv) {
                bad_numeric_fields += 1;
                0
            } else {
                rv.parse::<i64>().unwrap_or(0)
            }
        };
        let recipe_id = parse_col(2);
        let recipe_item_id = parse_col(3);
        let level = parse_col(4);
        let product_id = parse_col(6);
        let product_count = parse_col(7);
        let mp_cost = parse_col(9);
        let success_rate = parse_col(10);

        let (materials, mat_bad) = parse_item_list_strict(parts.get(5).copied().unwrap_or(""));
        let (npc_fee, fee_bad) = parse_item_list_strict(parts.get(8).copied().unwrap_or(""));
        if mat_bad {
            malformed_item_lists += 1;
        }
        if fee_bad {
            malformed_item_lists += 1;
        }
        if materials.is_empty() {
            empty_materials += 1;
        }
        if npc_fee.is_empty() {
            empty_npc_fees += 1;
        }
        for item in &materials {
            if item.amount <= 0 {
                non_pos_mat_amounts += 1;
            }
        }
        for item in &npc_fee {
            if item.amount < 0 {
                neg_fee_amounts += 1;
            }
        }
        if !(1..=9).contains(&level) {
            invalid_levels += 1;
        }
        if mp_cost < 0 {
            neg_mp_costs += 1;
        }
        if product_count <= 0 {
            non_pos_prod_counts += 1;
        }
        if !(0..=100).contains(&success_rate) {
            invalid_success_rates += 1;
        }
        if recipe_id <= 0 {
            non_pos_recipe_ids += 1;
        }
        if recipe_item_id <= 0 {
            non_pos_recipe_item_ids += 1;
        }
        if product_id <= 0 {
            non_pos_product_ids += 1;
        }
        recipes.push(ParsedRecipe {
            line_number,
            recipe_type: if parts[0] == "dwarven" {
                "dwarven"
            } else {
                "common"
            },
            name: parts.get(1).copied().unwrap_or("").to_string(),
            recipe_id,
            recipe_item_id,
            level,
            materials,
            product_id,
            product_count,
            npc_fee,
            mp_cost,
            success_rate,
        });
    }

    let stats = OVal::obj_from(vec![
        ("rows", OVal::UInt(recipes.len() as u64)),
        ("malformedRows", OVal::Int(malformed_rows)),
        ("invalidTypes", OVal::Int(invalid_types)),
        ("extraFieldRows", OVal::Int(extra_field_rows)),
        ("badNumericFields", OVal::Int(bad_numeric_fields)),
        ("malformedItemLists", OVal::Int(malformed_item_lists)),
        ("emptyMaterials", OVal::Int(empty_materials)),
        ("emptyNpcFees", OVal::Int(empty_npc_fees)),
        ("nonPositiveMaterialAmounts", OVal::Int(non_pos_mat_amounts)),
        ("negativeNpcFeeAmounts", OVal::Int(neg_fee_amounts)),
        ("invalidLevels", OVal::Int(invalid_levels)),
        ("negativeMpCosts", OVal::Int(neg_mp_costs)),
        ("nonPositiveProductCounts", OVal::Int(non_pos_prod_counts)),
        ("invalidSuccessRates", OVal::Int(invalid_success_rates)),
        ("nonPositiveRecipeIds", OVal::Int(non_pos_recipe_ids)),
        ("nonPositiveRecipeItemIds", OVal::Int(non_pos_recipe_item_ids)),
        ("nonPositiveProductIds", OVal::Int(non_pos_product_ids)),
    ]);

    Ok(ParsedRecipesResult {
        recipes,
        stats,
        line_count: raw_lines.len(),
    })
}

fn recipe_signature(r: &ParsedRecipe) -> String {
    let items_to_arr = |items: &[ParsedRecipeItem]| {
        OVal::Arr(
            items
                .iter()
                .map(|i| {
                    OVal::obj_from(vec![
                        ("selfId", OVal::Int(i.self_id)),
                        ("amount", OVal::Int(i.amount)),
                    ])
                })
                .collect(),
        )
    };
    let obj = OVal::obj_from(vec![
        ("type", OVal::str(r.recipe_type)),
        ("name", OVal::str(&r.name)),
        ("recipeItemId", OVal::Int(r.recipe_item_id)),
        ("level", OVal::Int(r.level)),
        ("materials", items_to_arr(&r.materials)),
        ("productId", OVal::Int(r.product_id)),
        ("productCount", OVal::Int(r.product_count)),
        ("npcFee", items_to_arr(&r.npc_fee)),
        ("mpCost", OVal::Int(r.mp_cost)),
        ("successRate", OVal::Int(r.success_rate)),
    ]);
    format_js_json_compact(&obj)
}

fn audit_recipes(
    root: &Path,
    full_catalog: &HashMap<u32, CatalogEntry>,
) -> Result<(BTreeMap<String, String>, OVal, OVal), String> {
    let parsed = parse_recipe_csv(root)?;
    let recipes = &parsed.recipes;
    let mut dwarven = 0i64;
    let mut common = 0i64;
    let mut sr_map: BTreeMap<i64, i64> = BTreeMap::new();
    let mut level_min: Option<i64> = None;
    let mut level_max: Option<i64> = None;
    let mut mp_min: Option<i64> = None;
    let mut mp_max: Option<i64> = None;
    let mut pc_min: Option<i64> = None;
    let mut pc_max: Option<i64> = None;
    let mut by_recipe_id: BTreeMap<i64, Vec<&ParsedRecipe>> = BTreeMap::new();
    let mut by_recipe_item_id: BTreeMap<i64, Vec<&ParsedRecipe>> = BTreeMap::new();

    for r in recipes {
        if r.recipe_type == "dwarven" {
            dwarven += 1;
        } else {
            common += 1;
        }
        *sr_map.entry(r.success_rate).or_insert(0) += 1;
        level_min = Some(level_min.map_or(r.level, |m| m.min(r.level)));
        level_max = Some(level_max.map_or(r.level, |m| m.max(r.level)));
        mp_min = Some(mp_min.map_or(r.mp_cost, |m| m.min(r.mp_cost)));
        mp_max = Some(mp_max.map_or(r.mp_cost, |m| m.max(r.mp_cost)));
        pc_min = Some(pc_min.map_or(r.product_count, |m| m.min(r.product_count)));
        pc_max = Some(pc_max.map_or(r.product_count, |m| m.max(r.product_count)));
        by_recipe_id.entry(r.recipe_id).or_default().push(r);
        by_recipe_item_id.entry(r.recipe_item_id).or_default().push(r);
    }

    let mut sr_obj = OVal::obj();
    for (rate, cnt) in sr_map {
        sr_obj.set(rate.to_string(), OVal::Int(cnt));
    }
    let mut dup_recipe_ids = Vec::new();
    for (&rid, rows) in &by_recipe_id {
        if rows.len() > 1 {
            dup_recipe_ids.push(OVal::obj_from(vec![
                ("recipeId", OVal::Int(rid)),
                (
                    "lines",
                    OVal::Arr(rows.iter().map(|r| OVal::UInt(r.line_number as u64)).collect()),
                ),
            ]));
        }
    }
    let mut dup_recipe_item_ids = Vec::new();
    for (&riid, rows) in &by_recipe_item_id {
        if rows.len() < 2 {
            continue;
        }
        let sigs: HashSet<String> = rows.iter().map(|r| recipe_signature(r)).collect();
        let mut rids: Vec<i64> = rows.iter().map(|r| r.recipe_id).collect();
        rids.sort();
        let mut lns: Vec<usize> = rows.iter().map(|r| r.line_number).collect();
        lns.sort();
        dup_recipe_item_ids.push(OVal::obj_from(vec![
            ("recipeItemId", OVal::Int(riid)),
            ("recipeIds", OVal::Arr(rids.into_iter().map(OVal::Int).collect())),
            ("lines", OVal::Arr(lns.into_iter().map(|l| OVal::UInt(l as u64)).collect())),
            ("otherwiseIdentical", OVal::Bool(sigs.len() == 1)),
            ("winnerRecipeId", OVal::Int(rows[0].recipe_id)),
        ]));
    }

    let mut recipe_stats = parsed.stats;
    let malformed = recipe_stats.get("malformedRows").and_then(OVal::as_i64).unwrap_or(0);
    recipe_stats.set("lineCount", OVal::Int(recipes.len() as i64 + malformed));
    recipe_stats.set("dwarven", OVal::Int(dwarven));
    recipe_stats.set("common", OVal::Int(common));
    recipe_stats.set(
        "levels",
        OVal::obj_from(vec![
            ("min", level_min.map(OVal::Int).unwrap_or(OVal::Null)),
            ("max", level_max.map(OVal::Int).unwrap_or(OVal::Null)),
        ]),
    );
    recipe_stats.set(
        "mpCost",
        OVal::obj_from(vec![
            ("min", mp_min.map(OVal::Int).unwrap_or(OVal::Null)),
            ("max", mp_max.map(OVal::Int).unwrap_or(OVal::Null)),
        ]),
    );
    recipe_stats.set(
        "productCount",
        OVal::obj_from(vec![
            ("min", pc_min.map(OVal::Int).unwrap_or(OVal::Null)),
            ("max", pc_max.map(OVal::Int).unwrap_or(OVal::Null)),
        ]),
    );
    recipe_stats.set("successRates", sr_obj);
    recipe_stats.set("uniqueRecipeIds", OVal::UInt(by_recipe_id.len() as u64));
    recipe_stats.set(
        "uniqueRecipeItemIds",
        OVal::UInt(by_recipe_item_id.len() as u64),
    );
    recipe_stats.set("duplicateRecipeIds", OVal::Arr(dup_recipe_ids));
    recipe_stats.set("duplicateRecipeItemIds", OVal::Arr(dup_recipe_item_ids));

    let categories = ["recipeScroll", "material", "product", "npcFee"];
    let mut refs_count = [0i64; 4];
    let mut miss_count = [0i64; 4];
    let mut miss_sets: [BTreeSet<i64>; 4] = Default::default();
    let mut affected: BTreeSet<i64> = BTreeSet::new();
    let mut missing_union: BTreeSet<i64> = BTreeSet::new();
    let mut invalid_ref_ids = 0i64;

    for r in recipes {
        let groups: [Vec<i64>; 4] = [
            vec![r.recipe_item_id],
            r.materials.iter().map(|i| i.self_id).collect(),
            vec![r.product_id],
            r.npc_fee.iter().map(|i| i.self_id).collect(),
        ];
        for (ci, ids) in groups.iter().enumerate() {
            for &sid in ids {
                refs_count[ci] += 1;
                if sid <= 0 {
                    invalid_ref_ids += 1;
                }
                let in_cat = u32::try_from(sid).ok().is_some_and(|u| full_catalog.contains_key(&u));
                if !in_cat {
                    miss_count[ci] += 1;
                    miss_sets[ci].insert(sid);
                    missing_union.insert(sid);
                    affected.insert(r.recipe_id);
                }
            }
        }
    }

    let mut by_cat = OVal::obj();
    let mut total_refs = 0i64;
    let mut total_miss = 0i64;
    for (ci, name) in categories.iter().enumerate() {
        total_refs += refs_count[ci];
        total_miss += miss_count[ci];
        by_cat.set(
            *name,
            OVal::obj_from(vec![
                ("references", OVal::Int(refs_count[ci])),
                ("missingReferences", OVal::Int(miss_count[ci])),
                ("distinctMissingIds", OVal::UInt(miss_sets[ci].len() as u64)),
                (
                    "missingIds",
                    OVal::Arr(miss_sets[ci].iter().copied().map(OVal::Int).collect()),
                ),
            ]),
        );
    }
    let scroll_eq_fee = miss_sets[0] == miss_sets[3];
    let closure = OVal::obj_from(vec![
        ("totalReferences", OVal::Int(total_refs)),
        ("missingReferences", OVal::Int(total_miss)),
        ("distinctMissingIds", OVal::UInt(missing_union.len() as u64)),
        ("affectedRecipes", OVal::UInt(affected.len() as u64)),
        ("byCategory", by_cat),
        ("scrollAndNpcFeeMissingSetsEqual", OVal::Bool(scroll_eq_fee)),
        ("invalidReferenceIds", OVal::Int(invalid_ref_ids)),
        (
            "missingIds",
            OVal::Arr(missing_union.into_iter().map(OVal::Int).collect()),
        ),
        (
            "affectedRecipeIds",
            OVal::Arr(affected.into_iter().map(OVal::Int).collect()),
        ),
    ]);

    let mut src_files = BTreeMap::new();
    src_files.insert(RECIPES_PATH.to_string(), sha_rel(root, RECIPES_PATH)?);
    Ok((src_files, recipe_stats, closure))
}

#[derive(Clone)]
struct Over100Entry {
    npc_id: i64,
    kind: &'static str,
    overall: f64,
}

fn scan_reward_rows(rows: &[OVal], full_catalog: &HashMap<u32, CatalogEntry>) -> Vec<(String, OVal)> {
    let mut rows_cnt = 0i64;
    let mut rows_no_self = 0i64;
    let mut groups_cnt = 0i64;
    let mut reward_groups = 0i64;
    let mut spoil_groups = 0i64;
    let mut item_refs = 0i64;
    let mut missing_item_refs = 0i64;
    let mut empty_item_groups = 0i64;
    let mut bad_group_lists = 0i64;
    let mut bad_groups = 0i64;
    let mut bad_items_lists = 0i64;
    let mut bad_item_entries = 0i64;
    let mut missing_overall = 0i64;
    let mut bad_overall = 0i64;
    let mut bad_chance = 0i64;
    let mut bad_min = 0i64;
    let mut bad_max = 0i64;
    let mut min_gt_max = 0i64;
    let mut bad_item_self_ids = 0i64;
    let mut over_100: Vec<Over100Entry> = Vec::new();
    let mut max_overall: Option<(f64, i64, &'static str)> = None;

    for row in rows {
        rows_cnt += 1;
        let Some(npc_id) = (if row.is_obj() {
            row.get("selfId").and_then(as_js_int)
        } else {
            None
        }) else {
            rows_no_self += 1;
            continue;
        };
        for kind in ["rewards", "spoils"] {
            let Some(groups_val) = row.get(kind) else {
                continue;
            };
            let Some(groups) = groups_val.as_arr() else {
                bad_group_lists += 1;
                continue;
            };
            for group in groups {
                if !group.is_obj() {
                    bad_groups += 1;
                    continue;
                }
                groups_cnt += 1;
                if kind == "spoils" {
                    spoil_groups += 1;
                } else {
                    reward_groups += 1;
                }
                match group.get("overall") {
                    None => missing_overall += 1,
                    Some(ov) => match is_finite_non_neg(Some(ov)) {
                        None => bad_overall += 1,
                        Some(f) => {
                            if f > 100.0 {
                                over_100.push(Over100Entry {
                                    npc_id,
                                    kind,
                                    overall: f,
                                });
                            }
                            if max_overall.is_none_or(|(cur, _, _)| f > cur) {
                                max_overall = Some((f, npc_id, kind));
                            }
                        }
                    },
                }
                let Some(items) = group.get("items").and_then(OVal::as_arr) else {
                    bad_items_lists += 1;
                    continue;
                };
                if items.is_empty() {
                    empty_item_groups += 1;
                }
                for item in items {
                    if !item.is_obj() {
                        bad_item_entries += 1;
                        continue;
                    }
                    item_refs += 1;
                    let sid_opt = item.get("selfId");
                    if !is_pos_int(sid_opt) {
                        bad_item_self_ids += 1;
                    }
                    let in_cat = sid_opt
                        .and_then(as_js_int)
                        .and_then(|n| u32::try_from(n).ok())
                        .is_some_and(|u| full_catalog.contains_key(&u));
                    if !in_cat {
                        missing_item_refs += 1;
                    }
                    let chance_ok = item
                        .get("chance")
                        .and_then(OVal::as_f64)
                        .is_some_and(|c| c.is_finite() && (0.0..=100.0).contains(&c));
                    if !chance_ok {
                        bad_chance += 1;
                    }
                    let min_v = item.get("min");
                    let max_v = item.get("max");
                    let min_ok = is_non_neg_int(min_v);
                    let max_ok = is_non_neg_int(max_v);
                    if !min_ok {
                        bad_min += 1;
                    }
                    if !max_ok {
                        bad_max += 1;
                    }
                    if min_ok && max_ok {
                        let mn = min_v.and_then(as_js_int).unwrap_or(0);
                        let mx = max_v.and_then(as_js_int).unwrap_or(0);
                        if mn > mx {
                            min_gt_max += 1;
                        }
                    }
                }
            }
        }
    }

    over_100.sort_by(|a, b| {
        a.npc_id
            .cmp(&b.npc_id)
            .then_with(|| a.kind.cmp(b.kind))
            .then_with(|| a.overall.total_cmp(&b.overall))
    });
    let over_max = over_100
        .iter()
        .map(|e| e.overall)
        .fold(0.0_f64, f64::max);
    let over_entries: Vec<OVal> = over_100
        .iter()
        .map(|e| {
            OVal::obj_from(vec![
                ("npcId", OVal::Int(e.npc_id)),
                ("kind", OVal::str(e.kind)),
                ("overall", OVal::Float(e.overall)),
            ])
        })
        .collect();
    let max_ov_oval = match max_overall {
        Some((ov, npc_id, kind)) => OVal::obj_from(vec![
            ("overall", OVal::Float(ov)),
            ("npcId", OVal::Int(npc_id)),
            ("kind", OVal::str(kind)),
        ]),
        None => OVal::obj_from(vec![
            ("overall", OVal::Null),
            ("npcId", OVal::Null),
            ("kind", OVal::Null),
        ]),
    };

    vec![
        ("rows".into(), OVal::Int(rows_cnt)),
        ("rowsWithoutSelfId".into(), OVal::Int(rows_no_self)),
        ("groups".into(), OVal::Int(groups_cnt)),
        ("rewardGroups".into(), OVal::Int(reward_groups)),
        ("spoilGroups".into(), OVal::Int(spoil_groups)),
        ("itemReferences".into(), OVal::Int(item_refs)),
        ("missingItemReferences".into(), OVal::Int(missing_item_refs)),
        ("emptyItemGroups".into(), OVal::Int(empty_item_groups)),
        ("badGroupLists".into(), OVal::Int(bad_group_lists)),
        ("badGroups".into(), OVal::Int(bad_groups)),
        ("badItemsLists".into(), OVal::Int(bad_items_lists)),
        ("badItemEntries".into(), OVal::Int(bad_item_entries)),
        ("missingOverall".into(), OVal::Int(missing_overall)),
        ("badOverall".into(), OVal::Int(bad_overall)),
        ("badChance".into(), OVal::Int(bad_chance)),
        ("badMin".into(), OVal::Int(bad_min)),
        ("badMax".into(), OVal::Int(bad_max)),
        ("minGreaterThanMax".into(), OVal::Int(min_gt_max)),
        ("badItemSelfIds".into(), OVal::Int(bad_item_self_ids)),
        (
            "overallOver100".into(),
            OVal::obj_from(vec![
                ("groups", OVal::UInt(over_100.len() as u64)),
                ("max", OVal::Float(over_max)),
                ("entries", OVal::Arr(over_entries)),
            ]),
        ),
        ("maxOverall".into(), max_ov_oval),
    ]
}

fn extract_block<'a>(src: &'a str, marker: &str, label: &str) -> Result<&'a str, String> {
    let start = src
        .find(marker)
        .ok_or_else(|| format!("{label} block not found"))?
        + marker.len();
    let end = src[start..]
        .find("];")
        .ok_or_else(|| format!("{label} closing '];' not found"))?;
    Ok(&src[start..start + end])
}

fn extract_quoted_strings(block: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = block.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i + 1;
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            if i < bytes.len() {
                out.push(block[start..i].to_string());
            }
        }
        i += 1;
    }
    out
}

fn parse_reward_manifest(root: &Path) -> Result<Vec<String>, String> {
    let src = read_rel_text(root, DATA_LOADER_PATH)?;
    let block = extract_block(
        &src,
        "const NPC_REWARD_ZONE_FILES: &[&str] = &[",
        &format!("{DATA_LOADER_PATH}: NPC_REWARD_ZONE_FILES"),
    )?;
    Ok(extract_quoted_strings(block))
}

fn audit_rewards(
    root: &Path,
    full_catalog: &HashMap<u32, CatalogEntry>,
) -> Result<(BTreeMap<String, String>, OVal, OVal, OVal), String> {
    let mut source_files = BTreeMap::new();
    let dir_abs = root.join(REWARD_DIR);
    let mut files: Vec<String> = Vec::new();
    for entry in fs::read_dir(&dir_abs)
        .map_err(|e| format!("failed to read {}: {e}", dir_abs.display()))?
        .filter_map(Result::ok)
    {
        let fname = entry.file_name().to_string_lossy().to_string();
        if entry.path().is_file() && !fname.starts_with('.') && fname.ends_with(".json") {
            files.push(fname);
        }
    }
    files.sort();
    let zone_files = parse_reward_manifest(root)?;
    let mut manifest_files = vec!["rewards.json".to_string()];
    manifest_files.extend(zone_files);
    let unlisted: Vec<String> = files
        .iter()
        .filter(|n| !manifest_files.contains(n))
        .cloned()
        .collect();
    let missing_loader: Vec<String> = manifest_files
        .iter()
        .filter(|n| !files.contains(n))
        .cloned()
        .collect();

    let mut rows: Vec<OVal> = Vec::new();
    for name in &files {
        let rel = format!("{REWARD_DIR}/{name}");
        source_files.insert(rel.clone(), sha_rel(root, &rel)?);
        let doc = read_rel_json(root, &rel)?;
        let Some(arr) = doc.as_arr() else {
            return Err(format!("{rel}: expected a top-level array of NPC reward rows"));
        };
        rows.extend(arr.iter().cloned());
    }
    let mut reward_fields = vec![
        ("directory".into(), OVal::str(REWARD_DIR)),
        ("files".into(), OVal::UInt(files.len() as u64)),
        (
            "loaderManifestFiles".into(),
            OVal::UInt(manifest_files.len() as u64),
        ),
        (
            "unlistedRewardFiles".into(),
            OVal::Arr(unlisted.into_iter().map(OVal::str).collect()),
        ),
        (
            "missingLoaderFiles".into(),
            OVal::Arr(missing_loader.into_iter().map(OVal::str).collect()),
        ),
    ];
    reward_fields.extend(scan_reward_rows(&rows, full_catalog));
    let reward_data = OVal::Obj(reward_fields);

    source_files.insert(QUEST_NPCS_PATH.to_string(), sha_rel(root, QUEST_NPCS_PATH)?);
    let quest_root = read_rel_json(root, QUEST_NPCS_PATH)?;
    let quest_rows = quest_root
        .get("rewards")
        .and_then(OVal::as_arr)
        .unwrap_or(&[]);
    let mut quest_fields = vec![("file".into(), OVal::str(QUEST_NPCS_PATH))];
    quest_fields.extend(scan_reward_rows(quest_rows, full_catalog));
    let quest_reward_data = OVal::Obj(quest_fields);

    source_files.insert(GRAND_BOSS_PATH.to_string(), sha_rel(root, GRAND_BOSS_PATH)?);
    let grand_root = read_rel_json(root, GRAND_BOSS_PATH)?;
    let epic_drops = grand_root
        .get("epicDrops")
        .and_then(OVal::as_arr)
        .unwrap_or(&[]);
    let mut bad_bounds = 0i64;
    let mut bad_npc_ids = 0i64;
    let mut miss_refs = 0i64;
    let mut bad_chance = 0i64;
    let mut bad_min_max = 0i64;
    let mut entries = Vec::new();
    for drop in epic_drops {
        if !drop.is_obj() {
            bad_bounds += 1;
            continue;
        }
        let mut bad = false;
        if !is_pos_int(drop.get("npcId")) {
            bad_npc_ids += 1;
            bad = true;
        }
        let item_ok = is_pos_int(drop.get("itemId"))
            && drop
                .get("itemId")
                .and_then(as_js_int)
                .and_then(|n| u32::try_from(n).ok())
                .is_some_and(|u| full_catalog.contains_key(&u));
        if !item_ok {
            miss_refs += 1;
            bad = true;
        }
        let min_v = drop.get("min");
        let max_v = drop.get("max");
        if !is_non_neg_int(min_v)
            || !is_non_neg_int(max_v)
            || min_v.and_then(as_js_int).unwrap_or(0) > max_v.and_then(as_js_int).unwrap_or(0)
        {
            bad_min_max += 1;
            bad = true;
        }
        let chance_ok = drop
            .get("chance")
            .and_then(OVal::as_f64)
            .is_some_and(|c| c.is_finite() && (0.0..=100.0).contains(&c));
        if !chance_ok {
            bad_chance += 1;
            bad = true;
        }
        if bad {
            bad_bounds += 1;
        }
        entries.push(OVal::obj_from(vec![
            ("npcId", drop.get("npcId").cloned().unwrap_or(OVal::Null)),
            ("itemId", drop.get("itemId").cloned().unwrap_or(OVal::Null)),
            ("min", drop.get("min").cloned().unwrap_or(OVal::Null)),
            ("max", drop.get("max").cloned().unwrap_or(OVal::Null)),
            ("chance", drop.get("chance").cloned().unwrap_or(OVal::Null)),
        ]));
    }
    let epic_data = OVal::obj_from(vec![
        ("count", OVal::UInt(epic_drops.len() as u64)),
        ("badBounds", OVal::Int(bad_bounds)),
        ("badNpcIds", OVal::Int(bad_npc_ids)),
        ("missingItemReferences", OVal::Int(miss_refs)),
        ("badChance", OVal::Int(bad_chance)),
        ("badMinMax", OVal::Int(bad_min_max)),
        ("entries", OVal::Arr(entries)),
    ]);

    Ok((source_files, reward_data, quest_reward_data, epic_data))
}

fn collect_raw_npc_ids(root: &Path) -> Result<(HashSet<i64>, Vec<String>), String> {
    let mut ids = HashSet::new();
    let mut files = Vec::new();
    let dir_abs = root.join("data/Npcs");
    let mut names: Vec<String> = Vec::new();
    for entry in fs::read_dir(&dir_abs)
        .map_err(|e| format!("failed to read {}: {e}", dir_abs.display()))?
        .filter_map(Result::ok)
    {
        let fname = entry.file_name().to_string_lossy().to_string();
        if entry.path().is_file() && !fname.starts_with('.') && fname.ends_with(".json") {
            names.push(fname);
        }
    }
    names.sort();
    for name in names {
        let rel = format!("data/Npcs/{name}");
        files.push(rel.clone());
        let doc = read_rel_json(root, &rel)?;
        if let Some(arr) = doc.as_arr() {
            for row in arr {
                if row.is_obj() {
                    if let Some(id) = row.get("selfId").and_then(as_js_int) {
                        ids.insert(id);
                    }
                }
            }
        } else if doc.is_obj() {
            for k in ["npcs", "rows", "templates"] {
                if let Some(arr) = doc.get(k).and_then(OVal::as_arr) {
                    for row in arr {
                        if row.is_obj() {
                            if let Some(id) = row.get("selfId").and_then(as_js_int) {
                                ids.insert(id);
                            }
                        }
                    }
                }
            }
        }
    }
    let quest_root = read_rel_json(root, QUEST_NPCS_PATH)?;
    if let Some(arr) = quest_root.get("npcs").and_then(OVal::as_arr) {
        for row in arr {
            if row.is_obj() {
                if let Some(id) = row.get("selfId").and_then(as_js_int) {
                    ids.insert(id);
                }
            }
        }
    }
    let castle_svc = read_rel_json(root, "data/World/c4_castle_services.json")?;
    if let Some(castles) = castle_svc.get("castles").and_then(OVal::as_arr) {
        for castle in castles {
            if let Some(npcs) = castle.get("npcs").and_then(OVal::as_arr) {
                for row in npcs {
                    if let Some(id) = row.as_arr().and_then(|a| a.get(1)).and_then(as_js_int) {
                        ids.insert(id);
                    }
                }
            }
            if let Some(manors) = castle.get("manorNpcs").and_then(OVal::as_arr) {
                for val in manors {
                    if let Some(id) = as_js_int(val) {
                        ids.insert(id);
                    }
                }
            }
        }
    }
    Ok((ids, files))
}

fn parse_inline_late_town_npc_ids(root: &Path) -> Result<Vec<i64>, String> {
    let src = read_rel_text(root, DATA_LOADER_PATH)?;
    let block = extract_block(
        &src,
        "const LATE_TOWN_NPC_SPAWNS: &[(u32, &str, &str, &str, i32, i32, i32, i32)] = &[",
        &format!("{DATA_LOADER_PATH}: LATE_TOWN_NPC_SPAWNS"),
    )?;
    let mut ids = Vec::new();
    let mut quoted_rows = 0usize;
    let bytes = block.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'(' {
            let start = i + 1;
            let mut j = start;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > start && j < bytes.len() && bytes[j] == b',' {
                if let Ok(id) = block[start..j].parse::<i64>() {
                    ids.push(id);
                }
                if block[j..].starts_with(", \"") {
                    quoted_rows += 1;
                }
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    if ids.len() != quoted_rows {
        return Err(format!(
            "{DATA_LOADER_PATH}: unparsed row in LATE_TOWN_NPC_SPAWNS"
        ));
    }
    Ok(ids)
}

fn parse_usize_list(raw: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if let Ok(v) = raw[start..i].parse::<usize>() {
                out.push(v);
            }
        } else {
            i += 1;
        }
    }
    out
}

fn audit_shop_buy_lists(
    root: &Path,
    full_catalog: &HashMap<u32, CatalogEntry>,
) -> Result<(BTreeMap<String, String>, OVal), String> {
    let src = read_rel_text(root, SHOP_DATA_PATH)?;
    let mut lists: BTreeMap<usize, Vec<(i64, Option<f64>)>> = BTreeMap::new();
    let mut pos = 0usize;
    let prefix = "const LIST_";
    let mid = ": &[RawShopEntry] = &[";
    while let Some(rel) = src[pos..].find(prefix) {
        let start = pos + rel;
        let d_start = start + prefix.len();
        let d_len = src[d_start..]
            .bytes()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if d_len == 0 {
            pos = d_start;
            continue;
        }
        let after_d = d_start + d_len;
        if !src[after_d..].starts_with(mid) {
            pos = after_d;
            continue;
        }
        let list_idx = src[d_start..after_d]
            .parse::<usize>()
            .map_err(|e| format!("{SHOP_DATA_PATH}: bad list index: {e}"))?;
        if lists.contains_key(&list_idx) {
            return Err(format!("{SHOP_DATA_PATH}: duplicate LIST_{list_idx}"));
        }
        let body_start = after_d + mid.len();
        let Some(body_len) = src[body_start..].find("];") else {
            break;
        };
        let body = &src[body_start..body_start + body_len];
        let raw_entry_count = body.matches("RawShopEntry").count();
        let mut entries = Vec::new();
        let mut bpos = 0usize;
        let marker = "RawShopEntry { self_id: ";
        while let Some(erel) = body[bpos..].find(marker) {
            let mut i = bpos + erel + marker.len();
            bpos = i;
            let id_start = i;
            if body[i..].starts_with('-') {
                i += 1;
            }
            while i < body.len() && body.as_bytes()[i].is_ascii_digit() {
                i += 1;
            }
            let Ok(self_id) = body[id_start..i].parse::<i64>() else {
                continue;
            };
            let bp_marker = ", base_price: ";
            if !body[i..].starts_with(bp_marker) {
                continue;
            }
            i += bp_marker.len();
            let base_price = if body[i..].starts_with("None }") {
                i += 6;
                None
            } else if body[i..].starts_with("Some(") {
                let s_start = i + 5;
                let Some(end_paren) = body[s_start..].find(')') else {
                    continue;
                };
                let num_str = &body[s_start..s_start + end_paren];
                let after = s_start + end_paren + 1;
                if !body[after..].starts_with(" }") {
                    continue;
                }
                let Ok(bp) = num_str.parse::<f64>() else {
                    return Err(format!(
                        "{SHOP_DATA_PATH}: non-finite base_price in LIST_{list_idx} for self_id {self_id}"
                    ));
                };
                if !bp.is_finite() {
                    return Err(format!(
                        "{SHOP_DATA_PATH}: non-finite base_price in LIST_{list_idx} for self_id {self_id}"
                    ));
                }
                i = after + 2;
                Some(bp)
            } else {
                continue;
            };
            entries.push((self_id, base_price));
            bpos = i;
        }
        if entries.len() != raw_entry_count {
            return Err(format!(
                "{SHOP_DATA_PATH}: parsed {} of {raw_entry_count} entries in LIST_{list_idx}",
                entries.len()
            ));
        }
        lists.insert(list_idx, entries);
        pos = body_start + body_len + 2;
    }

    let list_indices: Vec<usize> = lists.keys().copied().collect();
    let all_lists_closed = if let Some(s) = src.find("pub const ALL_LISTS: &[&[RawShopEntry]] = &[") {
        let b_start = s + "pub const ALL_LISTS: &[&[RawShopEntry]] = &[".len();
        if let Some(b_end) = src[b_start..].find("];") {
            let block = &src[b_start..b_start + b_end];
            let mut refs = Vec::new();
            let mut rpos = 0;
            while let Some(rrel) = block[rpos..].find("LIST_") {
                let ds = rpos + rrel + 5;
                let dl = block[ds..].bytes().take_while(|b| b.is_ascii_digit()).count();
                if dl > 0 {
                    if let Ok(v) = block[ds..ds + dl].parse::<usize>() {
                        refs.push(v);
                    }
                }
                rpos = ds + dl;
            }
            refs == list_indices
        } else {
            false
        }
    } else {
        false
    };

    let npc_block = extract_block(
        &src,
        "pub const NPC_SHOPS: &[NpcShopRef] = &[",
        &format!("{SHOP_DATA_PATH}: NPC_SHOPS"),
    )?;
    let mut npc_shops: Vec<(i64, Vec<usize>)> = Vec::new();
    let mut npos = 0usize;
    let nmarker = "NpcShopRef { npc_id: ";
    while let Some(rel) = npc_block[npos..].find(nmarker) {
        let mut i = npos + rel + nmarker.len();
        npos = i;
        let ds = i;
        while i < npc_block.len() && npc_block.as_bytes()[i].is_ascii_digit() {
            i += 1;
        }
        let Ok(npc_id) = npc_block[ds..i].parse::<i64>() else {
            continue;
        };
        let lm = ", list_indices: &[";
        if !npc_block[i..].starts_with(lm) {
            continue;
        }
        i += lm.len();
        let Some(end_br) = npc_block[i..].find("] }") else {
            continue;
        };
        let idxs = parse_usize_list(&npc_block[i..i + end_br]);
        npc_shops.push((npc_id, idxs));
        npos = i + end_br + 3;
    }
    if npc_shops.len() != npc_block.matches("NpcShopRef").count() {
        return Err(format!(
            "{SHOP_DATA_PATH}: unparsed NpcShopRef rows in NPC_SHOPS"
        ));
    }

    let fb_block = extract_block(
        &src,
        "pub const FALLBACK_SHOPS: &[FallbackShopRef] = &[",
        &format!("{SHOP_DATA_PATH}: FALLBACK_SHOPS"),
    )?;
    let mut fb_shops: Vec<(String, Vec<usize>)> = Vec::new();
    let mut fpos = 0usize;
    let fmarker = "FallbackShopRef { key: \"";
    while let Some(rel) = fb_block[fpos..].find(fmarker) {
        let ks = fpos + rel + fmarker.len();
        fpos = ks;
        let Some(ke_rel) = fb_block[ks..].find('"') else {
            continue;
        };
        let key = fb_block[ks..ks + ke_rel].to_string();
        let after_k = ks + ke_rel + 1;
        let lm = ", list_indices: &[";
        if !fb_block[after_k..].starts_with(lm) {
            continue;
        }
        let ls = after_k + lm.len();
        let Some(end_br) = fb_block[ls..].find("] }") else {
            continue;
        };
        let idxs = parse_usize_list(&fb_block[ls..ls + end_br]);
        fb_shops.push((key, idxs));
        fpos = ls + end_br + 3;
    }
    if fb_shops.len() != fb_block.matches("FallbackShopRef").count() {
        return Err(format!(
            "{SHOP_DATA_PATH}: unparsed FallbackShopRef rows in FALLBACK_SHOPS"
        ));
    }

    let mut entries_cnt = 0i64;
    let mut bad_self_ids = 0i64;
    let mut missing_item_templates = 0i64;
    let mut base_price_some = 0i64;
    let mut base_price_none = 0i64;
    let mut bad_base_prices = 0i64;
    let mut min_bp: Option<(f64, usize, i64)> = None;
    let mut max_bp: Option<(f64, usize, i64)> = None;
    let mut unique_item_ids: HashSet<i64> = HashSet::new();

    for &li in &list_indices {
        for &(sid, bp) in &lists[&li] {
            entries_cnt += 1;
            unique_item_ids.insert(sid);
            if sid <= 0 {
                bad_self_ids += 1;
            }
            let in_cat = u32::try_from(sid).ok().is_some_and(|u| full_catalog.contains_key(&u));
            if !in_cat {
                missing_item_templates += 1;
            }
            match bp {
                None => base_price_none += 1,
                Some(v) => {
                    base_price_some += 1;
                    if !v.is_finite() || v < 0.0 {
                        bad_base_prices += 1;
                    } else {
                        if min_bp.is_none_or(|(cur, _, _)| v < cur) {
                            min_bp = Some((v, li, sid));
                        }
                        if max_bp.is_none_or(|(cur, _, _)| v > cur) {
                            max_bp = Some((v, li, sid));
                        }
                    }
                }
            }
        }
    }

    let mut referenced_lists: HashSet<usize> = HashSet::new();
    let mut bad_list_indices = 0i64;
    let mut empty_list_refs = 0i64;
    for (_, idxs) in &npc_shops {
        if idxs.is_empty() {
            empty_list_refs += 1;
        }
        for &li in idxs {
            referenced_lists.insert(li);
            if !lists.contains_key(&li) {
                bad_list_indices += 1;
            }
        }
    }
    for (_, idxs) in &fb_shops {
        for &li in idxs {
            referenced_lists.insert(li);
            if !lists.contains_key(&li) {
                bad_list_indices += 1;
            }
        }
    }
    let unreferenced_lists: Vec<usize> = list_indices
        .iter()
        .copied()
        .filter(|li| !referenced_lists.contains(li))
        .collect();
    let npc_ids: Vec<i64> = npc_shops.iter().map(|(id, _)| *id).collect();
    let mut seen_npc = HashSet::new();
    let mut dup_npc_ids = Vec::new();
    for &id in &npc_ids {
        if !seen_npc.insert(id) {
            dup_npc_ids.push(id);
        }
    }
    dup_npc_ids.sort();
    let npc_shops_sorted = npc_ids.windows(2).all(|w| w[0] < w[1]);
    let fb_keys: Vec<String> = fb_shops.iter().map(|(k, _)| k.clone()).collect();
    let fb_keys_sorted = fb_keys.windows(2).all(|w| w[0] < w[1]);

    let (raw_npc_ids, raw_npc_files) = collect_raw_npc_ids(root)?;
    let inline_late = parse_inline_late_town_npc_ids(root)?;
    let inline_set: HashSet<i64> = inline_late.iter().copied().collect();
    let mut res_data = 0i64;
    let mut res_inline = 0i64;
    let mut miss_npc = 0i64;
    for &id in &npc_ids {
        if raw_npc_ids.contains(&id) {
            res_data += 1;
        } else if inline_set.contains(&id) {
            res_inline += 1;
        } else {
            miss_npc += 1;
        }
    }

    let mut source_files = BTreeMap::new();
    source_files.insert(SHOP_DATA_PATH.to_string(), sha_rel(root, SHOP_DATA_PATH)?);
    source_files.insert(DATA_LOADER_PATH.to_string(), sha_rel(root, DATA_LOADER_PATH)?);
    for rel in &raw_npc_files {
        source_files.insert(rel.clone(), sha_rel(root, rel)?);
    }

    let bp_to_oval = |v: Option<(f64, usize, i64)>| match v {
        Some((val, li, sid)) => OVal::obj_from(vec![
            ("value", OVal::Float(val)),
            ("listIndex", OVal::UInt(li as u64)),
            ("selfId", OVal::Int(sid)),
        ]),
        None => OVal::obj_from(vec![
            ("value", OVal::Null),
            ("listIndex", OVal::Null),
            ("selfId", OVal::Null),
        ]),
    };

    let expected = OVal::obj_from(vec![
        ("source", OVal::str(SHOP_DATA_PATH)),
        ("lists", OVal::UInt(list_indices.len() as u64)),
        ("allListsClosed", OVal::Bool(all_lists_closed)),
        ("npcShops", OVal::UInt(npc_shops.len() as u64)),
        ("uniqueNpcShops", OVal::UInt(seen_npc.len() as u64)),
        (
            "duplicateNpcIds",
            OVal::Arr(dup_npc_ids.into_iter().map(OVal::Int).collect()),
        ),
        ("npcShopsSorted", OVal::Bool(npc_shops_sorted)),
        ("fallbackShops", OVal::UInt(fb_shops.len() as u64)),
        (
            "fallbackKeys",
            OVal::Arr(fb_keys.into_iter().map(OVal::str).collect()),
        ),
        ("fallbackKeysSorted", OVal::Bool(fb_keys_sorted)),
        ("entries", OVal::Int(entries_cnt)),
        ("uniqueItemSelfIds", OVal::UInt(unique_item_ids.len() as u64)),
        ("badSelfIds", OVal::Int(bad_self_ids)),
        ("missingItemTemplates", OVal::Int(missing_item_templates)),
        ("basePriceSome", OVal::Int(base_price_some)),
        ("basePriceNone", OVal::Int(base_price_none)),
        ("badBasePrices", OVal::Int(bad_base_prices)),
        ("minBasePrice", bp_to_oval(min_bp)),
        ("maxBasePrice", bp_to_oval(max_bp)),
        ("badListIndices", OVal::Int(bad_list_indices)),
        ("emptyListRefs", OVal::Int(empty_list_refs)),
        (
            "unreferencedLists",
            OVal::Arr(
                unreferenced_lists
                    .into_iter()
                    .map(|li| OVal::UInt(li as u64))
                    .collect(),
            ),
        ),
        ("npcSourceFiles", OVal::UInt(raw_npc_files.len() as u64)),
        (
            "inlineLateTownNpcIds",
            OVal::Arr(inline_late.into_iter().map(OVal::Int).collect()),
        ),
        ("resolvedNpcReferencesInData", OVal::Int(res_data)),
        ("resolvedNpcReferencesInline", OVal::Int(res_inline)),
        ("missingNpcReferences", OVal::Int(miss_npc)),
    ]);
    Ok((source_files, expected))
}

fn audit_full_snapshot_reference(
    root: &Path,
    full_catalog: &HashMap<u32, CatalogEntry>,
    local_expected: &OVal,
) -> Result<(OVal, OVal), String> {
    let item_doc = read_rel_json(root, FULL_ITEM_SNAPSHOT_PATH)?;
    let recipe_doc = read_rel_json(root, FULL_RECIPE_SNAPSHOT_PATH)?;
    let (Some(items), Some(rec_rows)) = (
        item_doc.get("items").and_then(OVal::as_arr),
        recipe_doc.get("rows").and_then(OVal::as_arr),
    ) else {
        return Err("full C4 reference snapshots are malformed".to_string());
    };
    let mut full_ids: HashSet<i64> = HashSet::new();
    let mut public_ids: HashSet<i64> = HashSet::new();
    let mut four_build_only: Vec<i64> = Vec::new();
    let mut canon_stack_true = 0i64;
    let mut canon_stack_false = 0i64;
    let mut contiguous = true;

    for (idx, it) in items.iter().enumerate() {
        let id = it.get("id").and_then(as_js_int).unwrap_or(-1);
        if id != (idx as i64) + 1 {
            contiguous = false;
        }
        full_ids.insert(id);
        if it.get("public").is_some_and(OVal::js_truthy) {
            public_ids.insert(id);
        } else {
            four_build_only.push(id);
        }
        if it.get("stackable").is_some_and(OVal::js_truthy) {
            canon_stack_true += 1;
        } else {
            canon_stack_false += 1;
        }
    }

    let local_missing_ids: Vec<i64> = full_ids
        .iter()
        .copied()
        .filter(|id| !u32::try_from(*id).ok().is_some_and(|u| full_catalog.contains_key(&u)))
        .collect();
    let local_not_in_full = full_catalog
        .keys()
        .filter(|u| !full_ids.contains(&i64::from(**u)))
        .count();

    let local_rows = parse_recipe_csv(root)?.recipes;
    let mut csv_refs = 0i64;
    let mut csv_miss = 0i64;
    for r in &local_rows {
        let mut check = |id: i64| {
            csv_refs += 1;
            if !full_ids.contains(&id) {
                csv_miss += 1;
            }
        };
        check(r.recipe_item_id);
        for m in &r.materials {
            check(m.self_id);
        }
        check(r.product_id);
        for f in &r.npc_fee {
            check(f.self_id);
        }
    }
    let mut can_refs = 0i64;
    let mut can_miss = 0i64;
    for r in rec_rows {
        let mut check = |id: i64| {
            can_refs += 1;
            if !full_ids.contains(&id) {
                can_miss += 1;
            }
        };
        check(r.get("scrollId").and_then(as_js_int).unwrap_or(-1));
        for m in r.get("materials").and_then(OVal::as_arr).unwrap_or(&[]) {
            check(m.get("id").and_then(as_js_int).unwrap_or(-1));
        }
        check(r.get("productId").and_then(as_js_int).unwrap_or(-1));
        for f in r.get("npcFeeCanonical").and_then(OVal::as_arr).unwrap_or(&[]) {
            check(f.get("id").and_then(as_js_int).unwrap_or(-1));
        }
    }

    let get_i = |sec: &str, k: &str| {
        local_expected
            .get(sec)
            .and_then(|s| s.get(k))
            .cloned()
            .unwrap_or(OVal::Int(0))
    };
    let counts = item_doc.get("counts").unwrap_or(&OVal::Null);
    let ref_files = OVal::obj_from(vec![
        (
            FULL_ITEM_SNAPSHOT_PATH,
            OVal::str(sha_rel(root, FULL_ITEM_SNAPSHOT_PATH)?),
        ),
        (
            FULL_RECIPE_SNAPSHOT_PATH,
            OVal::str(sha_rel(root, FULL_RECIPE_SNAPSHOT_PATH)?),
        ),
    ]);
    let expected = OVal::obj_from(vec![
        ("itemCount", OVal::UInt(items.len() as u64)),
        (
            "idMin",
            items.first().and_then(|i| i.get("id")).cloned().unwrap_or(OVal::Null),
        ),
        (
            "idMax",
            items.last().and_then(|i| i.get("id")).cloned().unwrap_or(OVal::Null),
        ),
        ("idsContiguous", OVal::Bool(contiguous)),
        ("publicItemCount", OVal::UInt(public_ids.len() as u64)),
        (
            "fourBuildOnlyItemCount",
            OVal::UInt(four_build_only.len() as u64),
        ),
        (
            "fourBuildOnlyIds",
            OVal::Arr(four_build_only.into_iter().map(OVal::Int).collect()),
        ),
        (
            "canonicalStackable",
            OVal::obj_from(vec![
                ("true", OVal::Int(canon_stack_true)),
                ("false", OVal::Int(canon_stack_false)),
            ]),
        ),
        (
            "publicStackableTrue",
            counts.get("publicStackableTrue").cloned().unwrap_or(OVal::Null),
        ),
        (
            "publicStackableUnspecified",
            counts
                .get("publicStackableUnspecified")
                .cloned()
                .unwrap_or(OVal::Null),
        ),
        (
            "publicTrueFourBuildNormalIds",
            counts
                .get("publicTrueFourBuildNormalIds")
                .cloned()
                .unwrap_or(OVal::Null),
        ),
        (
            "localSnapshot",
            OVal::obj_from(vec![
                ("fullCatalogIds", OVal::UInt(full_catalog.len() as u64)),
                ("missingIds", OVal::UInt(local_missing_ids.len() as u64)),
                (
                    "missingPublicIds",
                    OVal::UInt(
                        local_missing_ids
                            .iter()
                            .filter(|id| public_ids.contains(id))
                            .count() as u64,
                    ),
                ),
                (
                    "missingFourBuildOnlyIds",
                    OVal::UInt(
                        local_missing_ids
                            .iter()
                            .filter(|id| !public_ids.contains(id))
                            .count() as u64,
                    ),
                ),
                ("localIdsNotInFull", OVal::UInt(local_not_in_full as u64)),
            ]),
        ),
        (
            "closureAgainstFullC4",
            OVal::obj_from(vec![
                (
                    "recipePublicCsv",
                    OVal::obj_from(vec![
                        ("references", OVal::Int(csv_refs)),
                        ("missingReferences", OVal::Int(csv_miss)),
                    ]),
                ),
                (
                    "recipeCanonical",
                    OVal::obj_from(vec![
                        ("references", OVal::Int(can_refs)),
                        ("missingReferences", OVal::Int(can_miss)),
                    ]),
                ),
                (
                    "rewards",
                    OVal::obj_from(vec![
                        ("itemReferences", get_i("rewards", "itemReferences")),
                        (
                            "missingReferences",
                            get_i("rewards", "missingItemReferences"),
                        ),
                    ]),
                ),
                (
                    "questRewards",
                    OVal::obj_from(vec![
                        ("itemReferences", get_i("questRewards", "itemReferences")),
                        (
                            "missingReferences",
                            get_i("questRewards", "missingItemReferences"),
                        ),
                    ]),
                ),
                (
                    "epicDrops",
                    OVal::obj_from(vec![
                        ("count", get_i("epicDrops", "count")),
                        (
                            "missingItemReferences",
                            get_i("epicDrops", "missingItemReferences"),
                        ),
                    ]),
                ),
                (
                    "shopBuyLists",
                    OVal::obj_from(vec![
                        ("entries", get_i("shopBuyLists", "entries")),
                        (
                            "missingItemTemplates",
                            get_i("shopBuyLists", "missingItemTemplates"),
                        ),
                    ]),
                ),
            ]),
        ),
        ("recipeSnapshotRows", OVal::UInt(rec_rows.len() as u64)),
        (
            "duplicateScroll5008",
            recipe_doc
                .get("duplicateScroll")
                .cloned()
                .unwrap_or(OVal::Null),
        ),
    ]);

    Ok((ref_files, expected))
}

pub fn collect_d2_audit(root: &Path) -> Result<D2AuditData, String> {
    let (item_src, full_catalog, item_catalog, stackable_flags, price_mass) =
        audit_item_catalog(root)?;
    let (rec_src, rec_stats, rec_closure) = audit_recipes(root, &full_catalog)?;
    let (rew_src, rew_data, qrew_data, epic_data) = audit_rewards(root, &full_catalog)?;
    let (shop_src, shop_data) = audit_shop_buy_lists(root, &full_catalog)?;

    let mut merged = BTreeMap::new();
    for map in [item_src, rec_src, rew_src, shop_src] {
        for (k, v) in map {
            merged.insert(k, v);
        }
    }
    let mut source_files = OVal::obj();
    for (k, v) in merged {
        source_files.set(k, OVal::str(v));
    }

    let expected = OVal::obj_from(vec![
        ("itemCatalog", item_catalog),
        ("itemStackableFlags", stackable_flags),
        ("itemPriceMass", price_mass),
        ("recipes", rec_stats),
        ("recipeReferenceClosure", rec_closure),
        ("rewards", rew_data),
        ("questRewards", qrew_data),
        ("epicDrops", epic_data),
        ("shopBuyLists", shop_data),
    ]);
    let (reference_files, full_c4_reference) =
        audit_full_snapshot_reference(root, &full_catalog, &expected)?;
    Ok(D2AuditData {
        source_files,
        reference_files,
        full_c4_reference,
        expected,
    })
}

fn baseline_document(audit: &D2AuditData) -> OVal {
    OVal::obj_from(vec![
        ("schemaVersion", OVal::Int(2)),
        ("baselineId", OVal::str("d2-item-inventory-data-audit")),
        (
            "description",
            OVal::str("Read-only D2 item, recipe, reward and shop data-invariant and C4 reference-closure baseline; local snapshot reconciliation/loading is a Goal v15 one-pass clean-core runtime-equivalence obligation (issue 318/359). Counts and known-gap sets come from repository data, and sourceFiles pins the audited data snapshot with SHA-256; referenceFiles pins the public-safe full C4 item/recipe snapshots."),
        ),
        ("issue", OVal::str(ISSUE_URL)),
        (
            "auditedBy",
            OVal::str("verification/c4/data-audit/check_item_inventory_integrity.mjs"),
        ),
        (
            "updateCommand",
            OVal::str("node verification/c4/data-audit/check_item_inventory_integrity.mjs --emit-baseline > verification/c4/data-audit/d2-baseline.json"),
        ),
        (
            "sourceScope",
            OVal::Arr(SOURCE_SCOPE.iter().map(|s| OVal::str(*s)).collect()),
        ),
        ("sourceFiles", audit.source_files.clone()),
        ("referenceFiles", audit.reference_files.clone()),
        ("fullC4Reference", audit.full_c4_reference.clone()),
        ("expected", audit.expected.clone()),
    ])
}

fn format_trunc(v: &OVal) -> String {
    let text = format_js_json_compact(v);
    if text.chars().count() > 180 {
        let head: String = text.chars().take(177).collect();
        format!("{head}...")
    } else {
        text
    }
}

fn diff_arrays(expected: &[OVal], actual: &[OVal], where_path: &str, out: &mut Vec<String>) {
    let primitive = expected
        .iter()
        .all(|v| !v.is_obj() && !v.is_arr())
        && actual.iter().all(|v| !v.is_obj() && !v.is_arr());
    let exp_keys: Vec<String> = expected.iter().map(format_js_json_compact).collect();
    let act_keys: Vec<String> = actual.iter().map(format_js_json_compact).collect();
    if exp_keys == act_keys {
        return;
    }
    let exp_set: HashSet<&str> = exp_keys.iter().map(String::as_str).collect();
    let act_set: HashSet<&str> = act_keys.iter().map(String::as_str).collect();
    let limit = if primitive { 20 } else { 8 };
    let added: Vec<String> = actual
        .iter()
        .enumerate()
        .filter(|(i, _)| !exp_set.contains(act_keys[*i].as_str()))
        .map(|(_, v)| format_trunc(v))
        .collect();
    let removed: Vec<String> = expected
        .iter()
        .enumerate()
        .filter(|(i, _)| !act_set.contains(exp_keys[*i].as_str()))
        .map(|(_, v)| format_trunc(v))
        .collect();
    let mut parts = Vec::new();
    if !added.is_empty() {
        let tail = if added.len() > limit { ", ..." } else { "" };
        parts.push(format!(
            "new: [{}{tail}]",
            added.iter().take(limit).cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    if !removed.is_empty() {
        let tail = if removed.len() > limit { ", ..." } else { "" };
        parts.push(format!(
            "no longer present: [{}{tail}]",
            removed.iter().take(limit).cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    if parts.is_empty() {
        parts.push(if primitive {
            "order or duplicate count changed".to_string()
        } else {
            "order changed".to_string()
        });
    }
    out.push(format!(
        "{where_path}: count {} -> {} ({})",
        expected.len(),
        actual.len(),
        parts.join("; ")
    ));
}

fn diff_value(expected: &OVal, actual: &OVal, where_path: &str, out: &mut Vec<String>) {
    if expected.is_arr() || actual.is_arr() {
        match (expected.as_arr(), actual.as_arr()) {
            (Some(ea), Some(aa)) => diff_arrays(ea, aa, where_path, out),
            _ => out.push(format!(
                "{where_path}: baseline {}, current {}",
                format_trunc(expected),
                format_trunc(actual)
            )),
        }
        return;
    }
    if expected.is_obj() || actual.is_obj() {
        match (expected.as_obj(), actual.as_obj()) {
            (Some(eo), Some(ao)) => {
                let mut keys: BTreeSet<&str> = BTreeSet::new();
                for (k, _) in eo.iter().chain(ao.iter()) {
                    keys.insert(k.as_str());
                }
                for k in keys {
                    let child = if where_path.is_empty() {
                        k.to_string()
                    } else {
                        format!("{where_path}.{k}")
                    };
                    match (expected.get(k), actual.get(k)) {
                        (None, Some(av)) => out.push(format!(
                            "{child}: new field with value {}",
                            format_trunc(av)
                        )),
                        (Some(ev), None) => out.push(format!(
                            "{child}: field removed (baseline {})",
                            format_trunc(ev)
                        )),
                        (Some(ev), Some(av)) => diff_value(ev, av, &child, out),
                        (None, None) => {}
                    }
                }
            }
            _ => out.push(format!(
                "{where_path}: baseline {}, current {}",
                format_trunc(expected),
                format_trunc(actual)
            )),
        }
        return;
    }
    if !oval_object_is(expected, actual) {
        out.push(format!(
            "{where_path}: baseline {}, current {}",
            format_trunc(expected),
            format_trunc(actual)
        ));
    }
}

fn diff_source_files(expected: &OVal, actual: &OVal, out: &mut Vec<String>) {
    let mut keys: BTreeSet<&str> = BTreeSet::new();
    for (k, _) in expected
        .as_obj()
        .unwrap_or(&[])
        .iter()
        .chain(actual.as_obj().unwrap_or(&[]).iter())
    {
        keys.insert(k.as_str());
    }
    for rel in keys {
        match (expected.get(rel), actual.get(rel)) {
            (None, Some(_)) => out.push(format!("sourceFiles: added {rel}")),
            (Some(_), None) => out.push(format!("sourceFiles: removed {rel}")),
            (Some(ev), Some(av)) if ev != av => out.push(format!("sourceFiles: changed {rel}")),
            _ => {}
        }
    }
}

fn format_summary_lines(expected: &OVal, full_ref: &OVal) -> Vec<String> {
    let g = |obj: &OVal, k: &str| obj.get(k).and_then(OVal::as_i64).unwrap_or(0);
    let gf = |obj: &OVal, k: &str| {
        obj.get(k)
            .and_then(OVal::as_f64)
            .map(format_js_f64)
            .unwrap_or_else(|| "null".to_string())
    };
    let ic = expected.get("itemCatalog").unwrap_or(&OVal::Null);
    let sf = expected.get("itemStackableFlags").unwrap_or(&OVal::Null);
    let pm = expected.get("itemPriceMass").unwrap_or(&OVal::Null);
    let rc = expected.get("recipeReferenceClosure").unwrap_or(&OVal::Null);
    let r = expected.get("recipes").unwrap_or(&OVal::Null);
    let rw = expected.get("rewards").unwrap_or(&OVal::Null);
    let qr = expected.get("questRewards").unwrap_or(&OVal::Null);
    let ed = expected.get("epicDrops").unwrap_or(&OVal::Null);
    let sh = expected.get("shopBuyLists").unwrap_or(&OVal::Null);
    let fr = full_ref;
    let rw_issues = [
        "badOverall",
        "badChance",
        "badMin",
        "badMax",
        "minGreaterThanMax",
        "missingOverall",
        "badGroupLists",
        "badGroups",
        "badItemsLists",
        "badItemEntries",
        "badItemSelfIds",
    ]
    .iter()
    .map(|k| g(rw, k))
    .sum::<i64>();
    let mp = pm.get("maxPrice").unwrap_or(&OVal::Null);
    let mm = pm.get("maxMass").unwrap_or(&OVal::Null);
    let ov100 = rw.get("overallOver100").unwrap_or(&OVal::Null);
    let cs = fr.get("canonicalStackable").unwrap_or(&OVal::Null);
    let ls = fr.get("localSnapshot").unwrap_or(&OVal::Null);
    let cl = fr.get("closureAgainstFullC4").unwrap_or(&OVal::Null);
    vec![
        "D2 item/recipe/reward/shop data-invariant audit (read-only; open gaps tracked by issue 318)".into(),
        format!(
            "  item catalog: {} files, {} data rows, {} duplicate selfIds -> {} unique ids (+{} grand-boss = {}); {} bad prices, {} bad masses; max price {} (item {}), max mass {} (item {})",
            g(ic, "files"),
            g(ic, "arrayRows"),
            ic.get("duplicates").and_then(OVal::as_arr).map_or(0, |a| a.len()),
            g(ic, "uniqueSelfIds"),
            ic.get("grandBossItemIds").and_then(OVal::as_arr).map_or(0, |a| a.len()),
            g(ic, "fullCatalogSelfIds"),
            g(pm, "badPrices"),
            g(pm, "badMasses"),
            gf(mp, "value"),
            g(mp, "selfId"),
            gf(mm, "value"),
            g(mm, "selfId")
        ),
        format!(
            "  stackable flags: {} true, {} false, {} missing in data/Items, {} bad values (+{} grand-boss missing = {} full catalog)",
            g(sf, "explicitTrue"),
            g(sf, "explicitFalse"),
            g(sf, "missingInDataItems"),
            g(sf, "badFlagValues"),
            g(sf, "grandBossMissing"),
            g(sf, "fullCatalogMissing")
        ),
        format!(
            "  recipes: {} rows ({} dwarven, {} common); {} recipes reference {} distinct missing ids in {} references; {} duplicate scroll mapping(s), {} duplicate recipe ids",
            g(r, "rows"),
            g(r, "dwarven"),
            g(r, "common"),
            g(rc, "affectedRecipes"),
            g(rc, "distinctMissingIds"),
            g(rc, "missingReferences"),
            r.get("duplicateRecipeItemIds").and_then(OVal::as_arr).map_or(0, |a| a.len()),
            r.get("duplicateRecipeIds").and_then(OVal::as_arr).map_or(0, |a| a.len())
        ),
        format!(
            "  rewards: {} files, {} rows, {} groups ({} spoil), {} item refs, {} missing refs, {} bound/structure issues, {} overall>100 (max {})",
            g(rw, "files"),
            g(rw, "rows"),
            g(rw, "groups"),
            g(rw, "spoilGroups"),
            g(rw, "itemReferences"),
            g(rw, "missingItemReferences"),
            rw_issues,
            g(ov100, "groups"),
            gf(ov100, "max")
        ),
        format!(
            "  quest rewards: {} rows, {} groups ({} spoil), {} refs, {} missing refs; epic drops: {} rows, {} missing item refs, {} bound issues",
            g(qr, "rows"),
            g(qr, "groups"),
            g(qr, "spoilGroups"),
            g(qr, "itemReferences"),
            g(qr, "missingItemReferences"),
            g(ed, "count"),
            g(ed, "missingItemReferences"),
            g(ed, "badBounds")
        ),
        format!(
            "  shops: {} lists, {} NPCs, {} fallback keys, {} entries, {} unique items, {} missing templates, {} fallback prices, {} bad prices, {} bad list indices; NPC refs {} data + {} inline, {} missing ({} NPC data files hashed)",
            g(sh, "lists"),
            g(sh, "npcShops"),
            g(sh, "fallbackShops"),
            g(sh, "entries"),
            g(sh, "uniqueItemSelfIds"),
            g(sh, "missingItemTemplates"),
            g(sh, "basePriceNone"),
            g(sh, "badBasePrices"),
            g(sh, "badListIndices"),
            g(sh, "resolvedNpcReferencesInData"),
            g(sh, "resolvedNpcReferencesInline"),
            g(sh, "missingNpcReferences"),
            g(sh, "npcSourceFiles")
        ),
        format!(
            "  full C4 reference: {} items ({} public + {} four-build-only), canonical stackable {}/{}; local {} ids, {} missing ({} public + {} four-build-only); closure missing: recipes {}/{}, rewards {}, shops {}",
            g(fr, "itemCount"),
            g(fr, "publicItemCount"),
            g(fr, "fourBuildOnlyItemCount"),
            g(cs, "true"),
            g(cs, "false"),
            g(ls, "fullCatalogIds"),
            g(ls, "missingIds"),
            g(ls, "missingPublicIds"),
            g(ls, "missingFourBuildOnlyIds"),
            g(cl.get("recipePublicCsv").unwrap_or(&OVal::Null), "missingReferences"),
            g(cl.get("recipeCanonical").unwrap_or(&OVal::Null), "missingReferences"),
            g(cl.get("rewards").unwrap_or(&OVal::Null), "missingReferences"),
            g(cl.get("shopBuyLists").unwrap_or(&OVal::Null), "missingItemTemplates")
        ),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditMode {
    Check,
    Json,
    EmitBaseline,
}

#[derive(Clone, Debug)]
pub struct ItemIntegrityResult {
    pub exit_code: u8,
    pub output_json: String,
    pub lines: Vec<String>,
    pub errors: Vec<String>,
}

pub fn run_item_inventory_integrity(root: &Path, mode: AuditMode) -> ItemIntegrityResult {
    let audit = match collect_d2_audit(root) {
        Ok(a) => a,
        Err(e) => {
            return ItemIntegrityResult {
                exit_code: 2,
                output_json: String::new(),
                lines: Vec::new(),
                errors: vec![format!(
                    "ERROR: D2 data audit could not read repository data: {e}"
                )],
            };
        }
    };
    if mode == AuditMode::Json {
        let obj = OVal::obj_from(vec![
            ("sourceFiles", audit.source_files),
            ("referenceFiles", audit.reference_files),
            ("fullC4Reference", audit.full_c4_reference),
            ("expected", audit.expected),
        ]);
        return ItemIntegrityResult {
            exit_code: 0,
            output_json: format_js_json(&obj),
            lines: Vec::new(),
            errors: Vec::new(),
        };
    }
    if mode == AuditMode::EmitBaseline {
        return ItemIntegrityResult {
            exit_code: 0,
            output_json: format_js_json(&baseline_document(&audit)),
            lines: Vec::new(),
            errors: Vec::new(),
        };
    }

    let baseline_rel = "verification/c4/data-audit/d2-baseline.json";
    let baseline = match read_rel_json(root, baseline_rel) {
        Ok(b) => b,
        Err(e) => {
            return ItemIntegrityResult {
                exit_code: 2,
                output_json: String::new(),
                lines: Vec::new(),
                errors: vec![format!("ERROR: cannot read {baseline_rel}: {e}")],
            };
        }
    };
    for key in ["sourceFiles", "referenceFiles", "fullC4Reference", "expected"] {
        if !baseline.get(key).is_some_and(OVal::is_obj) {
            return ItemIntegrityResult {
                exit_code: 2,
                output_json: String::new(),
                lines: Vec::new(),
                errors: vec![format!(
                    "ERROR: {baseline_rel} must contain sourceFiles, referenceFiles, fullC4Reference and expected objects"
                )],
            };
        }
    }

    let mut lines = format_summary_lines(&audit.expected, &audit.full_c4_reference);
    let mut diffs = Vec::new();
    diff_source_files(
        baseline.get("sourceFiles").unwrap_or(&OVal::Null),
        &audit.source_files,
        &mut diffs,
    );
    diff_source_files(
        baseline.get("referenceFiles").unwrap_or(&OVal::Null),
        &audit.reference_files,
        &mut diffs,
    );
    diff_value(
        baseline.get("fullC4Reference").unwrap_or(&OVal::Null),
        &audit.full_c4_reference,
        "fullC4Reference",
        &mut diffs,
    );
    diff_value(
        baseline.get("expected").unwrap_or(&OVal::Null),
        &audit.expected,
        "expected",
        &mut diffs,
    );
    if !diffs.is_empty() {
        let mut errors = vec![format!(
            "FAIL: D2 data-invariant baseline drift ({} difference(s)):",
            diffs.len()
        )];
        for d in diffs.iter().take(80) {
            errors.push(format!("  - {d}"));
        }
        if diffs.len() > 80 {
            errors.push(format!("  ... and {} more difference(s)", diffs.len() - 80));
        }
        return ItemIntegrityResult {
            exit_code: 1,
            output_json: String::new(),
            lines,
            errors,
        };
    }
    let src_count = audit.source_files.as_obj().map_or(0, |o| o.len());
    let sec_count = audit.expected.as_obj().map_or(0, |o| o.len());
    let baseline_id = baseline
        .get("baselineId")
        .map(OVal::js_to_string)
        .unwrap_or_else(|| "undefined".to_string());
    lines.push(format!(
        "OK: matches d2-baseline.json ({src_count} source files, {sec_count} audit sections; baselineId {baseline_id})"
    ));
    ItemIntegrityResult {
        exit_code: 0,
        output_json: String::new(),
        lines,
        errors: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_item_list_parser_positive_and_negative() {
        let (items, bad) = parse_item_list_strict("[1864(2)],[1865(10)]");
        assert!(!bad && items.len() == 2 && items[1].amount == 10);
        let (_, bad_gap) = parse_item_list_strict("[1864(2)] junk [1865(1)]");
        assert!(bad_gap);
        let (_, bad_tail) = parse_item_list_strict("[1864(2)]x");
        assert!(bad_tail);
    }

    #[test]
    fn diff_value_detects_array_and_scalar_drift() {
        let mut out = Vec::new();
        diff_value(
            &OVal::obj_from(vec![("a", OVal::Int(1)), ("b", OVal::Arr(vec![OVal::Int(2)]))]),
            &OVal::obj_from(vec![("a", OVal::Int(2)), ("b", OVal::Arr(vec![OVal::Int(2), OVal::Int(3)]))]),
            "root",
            &mut out,
        );
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("root.a"));
        assert!(out[1].contains("root.b"));
    }
}
