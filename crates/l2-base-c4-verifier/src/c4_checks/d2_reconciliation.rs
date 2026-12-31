#![forbid(unsafe_code)]
//! Native Rust port of `verification/c4/data-audit/check_d2_reconciliation.mjs`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

use super::item_inventory::{collect_d2_audit, parse_recipe_csv, AuditMode};
use super::{
    format_js_json, format_js_json_compact, read_ordered_json, read_text, sha256_file_hex, OVal,
};

const ITEM_SNAPSHOT: &str = "verification/c4/data-audit/c4-full-item-snapshot.json";
const RECIPE_SNAPSHOT: &str = "verification/c4/data-audit/c4-full-recipe-snapshot.json";
const QUEST_CATALOG_PATH: &str = "data/Recipes/c4_high_grade_recipe_quests.json";
const SEVEN_SIGNS_PATH: &str = "data/World/c4_seven_signs.json";
const DDE_PATH: &str = "data/Items/dimensional_diamond_exchanges.json";
const GRAND_BOSS_PATH: &str = "data/RaidBoss/c4_grand_bosses.json";
const QUEST_RUNTIME_PATH: &str = "crates/l2-server/src/game_server/quests.rs";

const CONTRACT_IDS: [i64; 7] = [1007, 1008, 1009, 1010, 1011, 1012, 1013];
const CONTRACT_SOURCE_QUESTS: [i64; 7] = [358, 372, 375, 617, 619, 376, 377];
const FISHING_ROD_IDS: [i64; 7] = [6529, 6530, 6531, 6532, 6533, 6534, 7560];
const SP_SCROLL_IDS: [i64; 3] = [5593, 5594, 5595];
const DUP_SELF_IDS: [i64; 5] = [5550, 5551, 5552, 5553, 5554];
const SEVEN_SIGNS_CURRENCY_IDS: [i64; 3] = [57, 5575, 5965];
const PUBLIC_C4_SHOP_ID: i64 = 71;
const PUBLIC_C4_SHOP_NPC_ID: i64 = 7420;
const PUBLIC_C4_SHOP_ITEM_COUNT: i64 = 25;

fn as_int(v: &OVal) -> Option<i64> {
    match v {
        OVal::Int(n) => Some(*n),
        OVal::UInt(n) => i64::try_from(*n).ok(),
        OVal::Float(n) => super::f64_to_i64_exact(*n),
        _ => None,
    }
}

fn uniq_sorted(values: impl IntoIterator<Item = i64>) -> Vec<i64> {
    let mut s = BTreeSet::new();
    for v in values {
        s.insert(v);
    }
    s.into_iter().collect()
}

fn norm_name(s: &str) -> String {
    s.to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn inc_ord(order: &mut Vec<String>, map: &mut HashMap<String, i64>, k: &str) {
    if !map.contains_key(k) {
        order.push(k.to_string());
    }
    *map.entry(k.to_string()).or_insert(0) += 1;
}

fn map_to_oval(order: Vec<String>, map: HashMap<String, i64>) -> OVal {
    let mut o = OVal::obj();
    for k in order {
        o.set(&k, OVal::Int(map[&k]));
    }
    o
}

fn load_local_catalog(root: &Path) -> Result<Vec<OVal>, String> {
    let mut rows = Vec::new();
    for sub in ["Armors", "Weapons", "Others"] {
        let dir = root.join("data/Items").join(sub);
        if !dir.exists() {
            continue;
        }
        let mut names: Vec<String> = fs::read_dir(&dir)
            .map_err(|e| format!("failed to read {}: {e}", dir.display()))?
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.ends_with(".json") && !n.starts_with('.'))
            .collect();
        names.sort_by(|a, b| {
            u8::from(a.starts_with("c4_"))
                .cmp(&u8::from(b.starts_with("c4_")))
                .then_with(|| a.cmp(b))
        });
        for name in names {
            let doc = read_ordered_json(&dir.join(&name))?;
            if let Some(arr) = doc.as_arr() {
                rows.extend(arr.iter().cloned());
            }
        }
    }
    Ok(rows)
}

fn collect_local_refs_from_rewards(root: &Path, full_ids: &HashSet<i64>) -> Result<(usize, i64, i64), String> {
    let dir = root.join("data/Npcs/Rewards");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .map_err(|e| format!("failed to read {}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".json") && !n.starts_with('.'))
        .collect();
    names.sort();
    let mut refs = 0i64;
    let mut miss = 0i64;
    for name in &names {
        let doc = read_ordered_json(&dir.join(name))?;
        for row in doc.as_arr().unwrap_or(&[]) {
            for kind in ["rewards", "spoils"] {
                for group in row.get(kind).and_then(OVal::as_arr).unwrap_or(&[]) {
                    for item in group.get("items").and_then(OVal::as_arr).unwrap_or(&[]) {
                        refs += 1;
                        let sid = item.get("selfId").and_then(as_int).unwrap_or(-1);
                        if !full_ids.contains(&sid) {
                            miss += 1;
                        }
                    }
                }
            }
        }
    }
    Ok((names.len(), refs, miss))
}

fn collect_seven_signs_item_ids(root: &Path) -> Result<Vec<i64>, String> {
    let data = read_ordered_json(&root.join(SEVEN_SIGNS_PATH))?;
    let mut ids: BTreeSet<i64> = SEVEN_SIGNS_CURRENCY_IDS.into_iter().collect();
    for key in ["store", "merchant", "unseal", "upgrade"] {
        for row in data.get(key).and_then(OVal::as_arr).unwrap_or(&[]) {
            if let Some(arr) = row.as_arr() {
                if let Some(v) = arr.first().and_then(as_int) {
                    ids.insert(v);
                }
                if let Some(v) = arr.get(1).and_then(as_int) {
                    ids.insert(v);
                }
            }
        }
    }
    Ok(ids.into_iter().collect())
}

struct QuestRef {
    id: i64,
    quest: Option<i64>,
    path: String,
}

fn walk_quest_node(node: &OVal, quest: Option<i64>, path: &str, out: &mut Vec<QuestRef>) {
    match node {
        OVal::Arr(arr) => {
            for (i, v) in arr.iter().enumerate() {
                walk_quest_node(v, quest, &format!("{path}/{i}"), out);
            }
        }
        OVal::Obj(entries) => {
            let q = node.get("quest").and_then(as_int).or(quest);
            if let Some(sid) = node.get("selfId").and_then(as_int) {
                out.push(QuestRef {
                    id: sid,
                    quest: q,
                    path: path.to_string(),
                });
            }
            for (k, v) in entries {
                walk_quest_node(v, q, &format!("{path}/{k}"), out);
            }
        }
        _ => {}
    }
}

struct QuestCatalogSummary {
    source_quest_ids: Vec<i64>,
    self_ids_count: usize,
    referenced_id_list: Vec<i64>,
    requires_id_list: Vec<i64>,
    missing_local_ids: Vec<i64>,
    requires_missing_local_ids: Vec<i64>,
    contract_referenced_count: usize,
    contract_missing_local_count: usize,
}

fn collect_quest_catalog(root: &Path, local_ids: &HashSet<i64>) -> Result<QuestCatalogSummary, String> {
    let doc = read_ordered_json(&root.join(QUEST_CATALOG_PATH))?;
    let rows = doc.as_arr().unwrap_or(&[]);
    let mut refs = Vec::new();
    walk_quest_node(&doc, None, "", &mut refs);
    let all_ids = uniq_sorted(refs.iter().map(|r| r.id));
    let requires_id_list = uniq_sorted(
        refs.iter()
            .filter(|r| r.path.contains("/requires/"))
            .map(|r| r.id),
    );
    let referenced_id_list = uniq_sorted(
        refs.iter()
            .filter(|r| !r.path.contains("/requires/"))
            .map(|r| r.id),
    );
    let contract_referenced = uniq_sorted(
        refs.iter()
            .filter(|r| {
                r.quest.is_some_and(|q| CONTRACT_SOURCE_QUESTS.contains(&q))
                    && !r.path.contains("/requires/")
            })
            .map(|r| r.id),
    );
    let missing_local_ids: Vec<i64> = referenced_id_list
        .iter()
        .copied()
        .filter(|id| !local_ids.contains(id))
        .collect();
    let requires_missing_local_ids: Vec<i64> = requires_id_list
        .iter()
        .copied()
        .filter(|id| !local_ids.contains(id))
        .collect();
    let contract_missing_local_count = contract_referenced
        .iter()
        .filter(|id| !local_ids.contains(id))
        .count();
    let mut source_quest_ids: Vec<i64> = rows
        .iter()
        .filter_map(|r| r.get("quest").and_then(as_int))
        .collect();
    source_quest_ids.sort();
    Ok(QuestCatalogSummary {
        source_quest_ids,
        self_ids_count: all_ids.len(),
        referenced_id_list,
        requires_id_list,
        missing_local_ids,
        requires_missing_local_ids,
        contract_referenced_count: contract_referenced.len(),
        contract_missing_local_count,
    })
}

fn parse_csv_ints(raw: &str) -> Vec<i64> {
    raw.split(',')
        .filter_map(|part| part.trim().parse::<i64>().ok())
        .collect()
}

fn collect_shop_and_mappings(root: &Path) -> Result<OVal, String> {
    let text = read_text(&root.join("crates/l2-items-core/src/npc_shop_buy_lists_data.rs"))?;
    let mut lists: HashMap<i64, Vec<String>> = HashMap::new();
    let mut pos = 0usize;
    let prefix = "const LIST_";
    let mid = ": &[RawShopEntry] = &[";
    while let Some(rel) = text[pos..].find(prefix) {
        let start = pos + rel;
        let ds = start + prefix.len();
        let dl = text[ds..].bytes().take_while(|b| b.is_ascii_digit()).count();
        if dl == 0 {
            pos = ds;
            continue;
        }
        let after_d = ds + dl;
        if !text[after_d..].starts_with(mid) {
            pos = after_d;
            continue;
        }
        let list_id = text[ds..after_d].parse::<i64>().unwrap_or(-1);
        let bstart = after_d + mid.len();
        let Some(blen) = text[bstart..].find("];") else {
            break;
        };
        let body = &text[bstart..bstart + blen];
        if !body.contains(']') {
            let mut entries = Vec::new();
            let mut bp = 0usize;
            let m = "self_id: ";
            while let Some(r) = body[bp..].find(m) {
                let mut i = bp + r + m.len();
                bp = i;
                let id_s = i;
                while i < body.len() && body.as_bytes()[i].is_ascii_digit() {
                    i += 1;
                }
                if i == id_s {
                    continue;
                }
                let id_str = &body[id_s..i];
                let bp_m = ", base_price: ";
                if !body[i..].starts_with(bp_m) {
                    continue;
                }
                i += bp_m.len();
                let bp_str = if body[i..].starts_with("None") {
                    i += 4;
                    "None"
                } else if body[i..].starts_with("Some(") {
                    let s = i;
                    let Some(end) = body[i + 5..].find(')') else {
                        continue;
                    };
                    i = i + 5 + end + 1;
                    &body[s..i]
                } else {
                    continue;
                };
                entries.push(format!("{id_str}:{bp_str}"));
                bp = i;
            }
            lists.insert(list_id, entries);
        }
        pos = bstart + blen + 2;
    }

    let npc_start = text.find("NPC_SHOPS: &[NpcShopRef]").unwrap_or(0);
    let fb_start = text.find("FALLBACK_SHOPS").unwrap_or(text.len());
    let npc_section = if npc_start <= fb_start {
        &text[npc_start..fb_start]
    } else {
        ""
    };
    let mut npc_shops: Vec<(i64, Vec<i64>)> = Vec::new();
    let mut np = 0usize;
    let nm = "npc_id: ";
    while let Some(rel) = npc_section[np..].find(nm) {
        let mut i = np + rel + nm.len();
        np = i;
        let ds = i;
        while i < npc_section.len() && npc_section.as_bytes()[i].is_ascii_digit() {
            i += 1;
        }
        let Ok(npc_id) = npc_section[ds..i].parse::<i64>() else {
            continue;
        };
        let lm = ", list_indices: &[";
        if !npc_section[i..].starts_with(lm) {
            continue;
        }
        i += lm.len();
        let Some(end) = npc_section[i..].find(']') else {
            continue;
        };
        npc_shops.push((npc_id, parse_csv_ints(&npc_section[i..i + end])));
        np = i + end + 1;
    }

    let mut referenced: HashSet<i64> = npc_shops
        .iter()
        .flat_map(|(_, l)| l.iter().copied())
        .collect();
    let fb_section = &text[fb_start..];
    let mut fp = 0usize;
    let fm = "list_indices: &[";
    while let Some(rel) = fb_section[fp..].find(fm) {
        let s = fp + rel + fm.len();
        let Some(end) = fb_section[s..].find(']') else {
            break;
        };
        for id in parse_csv_ints(&fb_section[s..s + end]) {
            referenced.insert(id);
        }
        fp = s + end + 1;
    }
    let mut unreferenced: Vec<i64> = lists
        .keys()
        .copied()
        .filter(|id| !referenced.contains(id))
        .collect();
    unreferenced.sort();
    let list71 = lists.get(&71).map(Vec::as_slice).unwrap_or(&[]);
    let list72 = lists.get(&72).map(Vec::as_slice).unwrap_or(&[]);
    let mut list71_npcs: Vec<i64> = npc_shops
        .iter()
        .filter(|(_, l)| l.contains(&71))
        .map(|(n, _)| *n)
        .collect();
    list71_npcs.sort();
    let mut list72_npcs: Vec<i64> = npc_shops
        .iter()
        .filter(|(_, l)| l.contains(&72))
        .map(|(n, _)| *n)
        .collect();
    list72_npcs.sort();
    let npc7420_mapping = npc_shops.iter().any(|(n, _)| *n == PUBLIC_C4_SHOP_NPC_ID);

    let npcs_dir = root.join("data/Npcs");
    let mut npc_files: Vec<String> = fs::read_dir(&npcs_dir)
        .map_err(|e| format!("failed to read {}: {e}", npcs_dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".json") && !n.starts_with('.'))
        .collect();
    npc_files.sort();
    let mut npc7420_template = false;
    for name in &npc_files {
        if let Ok(doc) = read_ordered_json(&npcs_dir.join(name)) {
            if let Some(arr) = doc.as_arr() {
                if arr
                    .iter()
                    .any(|r| r.is_obj() && r.get("selfId").and_then(as_int) == Some(PUBLIC_C4_SHOP_NPC_ID))
                {
                    npc7420_template = true;
                    break;
                }
            }
        }
    }
    let needle = PUBLIC_C4_SHOP_NPC_ID.to_string();
    let mut npc7420_other_files = Vec::new();
    for name in &npc_files {
        if name == "npcs.json" || name == "ai.json" {
            continue;
        }
        let body = read_text(&npcs_dir.join(name))?;
        if body.contains(&needle) {
            npc7420_other_files.push(name.clone());
        }
    }

    Ok(OVal::obj_from(vec![
        ("lists", OVal::UInt(lists.len() as u64)),
        ("npcShops", OVal::UInt(npc_shops.len() as u64)),
        ("list71Entries", OVal::UInt(list71.len() as u64)),
        ("list72Entries", OVal::UInt(list72.len() as u64)),
        ("list71IdenticalToList72", OVal::Bool(list71 == list72)),
        (
            "list71ReferencedByNpcIds",
            OVal::Arr(list71_npcs.into_iter().map(OVal::Int).collect()),
        ),
        (
            "list72ReferencedByNpcIds",
            OVal::Arr(list72_npcs.into_iter().map(OVal::Int).collect()),
        ),
        (
            "unreferencedLists",
            OVal::Arr(unreferenced.into_iter().map(OVal::Int).collect()),
        ),
        (
            "publicC4ShopReference",
            OVal::obj_from(vec![
                ("shopId", OVal::Int(PUBLIC_C4_SHOP_ID)),
                ("npcId", OVal::Int(PUBLIC_C4_SHOP_NPC_ID)),
                ("itemCount", OVal::Int(PUBLIC_C4_SHOP_ITEM_COUNT)),
            ]),
        ),
        ("embeddedNpc7420ShopMapping", OVal::Bool(npc7420_mapping)),
        ("localNpc7420Template", OVal::Bool(npc7420_template)),
        (
            "localNpc7420OtherDataFiles",
            OVal::Arr(npc7420_other_files.into_iter().map(OVal::str).collect()),
        ),
        ("missingItemTemplates", OVal::Int(0)),
    ]))
}

#[derive(Clone)]
struct RecRow {
    recipe_id: i64,
    rec_type: String,
    name: String,
    scroll_id: i64,
    level: i64,
    materials: Vec<(i64, i64)>,
    product_id: i64,
    product_count: i64,
    npc_fee: Vec<(i64, i64)>,
    mp_cost: i64,
    success_rate: i64,
}

fn mats_to_json(mats: &[(i64, i64)]) -> String {
    let arr = OVal::Arr(
        mats.iter()
            .map(|(id, amt)| OVal::obj_from(vec![("id", OVal::Int(*id)), ("amount", OVal::Int(*amt))]))
            .collect(),
    );
    format_js_json_compact(&arr)
}

fn parse_snap_recipe_rows(snap_rows: &[OVal]) -> Vec<RecRow> {
    let mut out = Vec::new();
    for r in snap_rows {
        let read_pairs = |k: &str| -> Vec<(i64, i64)> {
            r.get(k)
                .and_then(OVal::as_arr)
                .unwrap_or(&[])
                .iter()
                .map(|m| {
                    (
                        m.get("id").and_then(as_int).unwrap_or(-1),
                        m.get("amount").and_then(as_int).unwrap_or(-1),
                    )
                })
                .collect()
        };
        out.push(RecRow {
            recipe_id: r.get("recipeId").and_then(as_int).unwrap_or(-1),
            rec_type: r.get("type").and_then(OVal::as_str).unwrap_or("").to_string(),
            name: r.get("name").and_then(OVal::as_str).unwrap_or("").to_string(),
            scroll_id: r.get("scrollId").and_then(as_int).unwrap_or(-1),
            level: r.get("level").and_then(as_int).unwrap_or(-1),
            materials: read_pairs("materials"),
            product_id: r.get("productId").and_then(as_int).unwrap_or(-1),
            product_count: r.get("productCount").and_then(as_int).unwrap_or(-1),
            npc_fee: read_pairs("npcFeeCanonical"),
            mp_cost: r.get("mpCost").and_then(as_int).unwrap_or(-1),
            success_rate: r.get("successRate").and_then(as_int).unwrap_or(-1),
        });
    }
    out
}

fn compute_closure(rows: &[RecRow], target_ids: &HashSet<i64>, include_ids: bool) -> OVal {
    let cats = ["recipeScroll", "material", "product", "npcFee"];
    let mut refs = [0i64; 4];
    let mut miss = [0i64; 4];
    let mut miss_sets: [BTreeSet<i64>; 4] = Default::default();
    let mut affected: HashSet<i64> = HashSet::new();
    let mut total = 0i64;
    let mut total_miss = 0i64;

    for r in rows {
        let groups: [Vec<i64>; 4] = [
            vec![r.scroll_id],
            r.materials.iter().map(|(id, _)| *id).collect(),
            vec![r.product_id],
            r.npc_fee.iter().map(|(id, _)| *id).collect(),
        ];
        for (ci, ids) in groups.iter().enumerate() {
            for &id in ids {
                refs[ci] += 1;
                total += 1;
                if !target_ids.contains(&id) {
                    miss[ci] += 1;
                    miss_sets[ci].insert(id);
                    total_miss += 1;
                    affected.insert(r.recipe_id);
                }
            }
        }
    }
    let mut union: BTreeSet<i64> = BTreeSet::new();
    let mut by_cat = OVal::obj();
    for (ci, c) in cats.iter().enumerate() {
        union.extend(miss_sets[ci].iter().copied());
        let mut obj = OVal::obj_from(vec![
            ("references", OVal::Int(refs[ci])),
            ("missingReferences", OVal::Int(miss[ci])),
            ("distinctMissingIds", OVal::UInt(miss_sets[ci].len() as u64)),
        ]);
        if include_ids {
            obj.set(
                "missingIds",
                OVal::Arr(miss_sets[ci].iter().copied().map(OVal::Int).collect()),
            );
        }
        by_cat.set(*c, obj);
    }
    OVal::obj_from(vec![
        ("totalReferences", OVal::Int(total)),
        ("missingReferences", OVal::Int(total_miss)),
        ("distinctMissingIds", OVal::UInt(union.len() as u64)),
        ("affectedRecipes", OVal::UInt(affected.len() as u64)),
        ("byCategory", by_cat),
    ])
}

fn canonical_stackable_for(snap_by_id: &HashMap<i64, &OVal>, id: i64) -> Option<bool> {
    snap_by_id.get(&id).map(|row| row.get("stackable").is_some_and(OVal::js_truthy))
}

fn canonical_max_count_for(snap_by_id: &HashMap<i64, &OVal>, id: i64) -> OVal {
    snap_by_id
        .get(&id)
        .and_then(|row| row.get("maxCount"))
        .cloned()
        .unwrap_or(OVal::Null)
}

pub fn collect_d2_reconciliation(root: &Path) -> Result<OVal, String> {
    let audit = collect_d2_audit(root)?;
    let e = &audit.expected;
    let parsed_local = parse_recipe_csv(root)?.recipes;
    let local_recipes: Vec<RecRow> = parsed_local
        .iter()
        .map(|r| RecRow {
            recipe_id: r.recipe_id,
            rec_type: r.recipe_type.to_string(),
            name: r.name.clone(),
            scroll_id: r.recipe_item_id,
            level: r.level,
            materials: r.materials.iter().map(|m| (m.self_id, m.amount)).collect(),
            product_id: r.product_id,
            product_count: r.product_count,
            npc_fee: r.npc_fee.iter().map(|m| (m.self_id, m.amount)).collect(),
            mp_cost: r.mp_cost,
            success_rate: r.success_rate,
        })
        .collect();

    let item_snap = read_ordered_json(&root.join(ITEM_SNAPSHOT))?;
    let recipe_snap = read_ordered_json(&root.join(RECIPE_SNAPSHOT))?;
    let snap_items = item_snap.get("items").and_then(OVal::as_arr).unwrap_or(&[]);
    let snap_rec_raw = recipe_snap.get("rows").and_then(OVal::as_arr).unwrap_or(&[]);
    let snap_recipes = parse_snap_recipe_rows(snap_rec_raw);

    let mut snap_by_id: HashMap<i64, &OVal> = HashMap::new();
    let mut full_ids: HashSet<i64> = HashSet::new();
    let mut full_public_ids: HashSet<i64> = HashSet::new();
    let mut full_four_build_only: Vec<i64> = Vec::new();
    let mut type_order = Vec::new();
    let mut type_counts = HashMap::new();
    let mut canon_true = 0i64;
    let mut canon_false = 0i64;
    let mut contiguous = true;
    let mut max_price: Option<(f64, i64)> = None;
    let mut max_weight: Option<(f64, i64)> = None;

    for (i, it) in snap_items.iter().enumerate() {
        let id = it.get("id").and_then(as_int).unwrap_or(-1);
        if id != (i as i64) + 1 {
            contiguous = false;
        }
        snap_by_id.insert(id, it);
        full_ids.insert(id);
        if it.get("public").is_some_and(OVal::js_truthy) {
            full_public_ids.insert(id);
        } else {
            full_four_build_only.push(id);
        }
        let t = it.get("type").and_then(OVal::as_str).unwrap_or("");
        inc_ord(&mut type_order, &mut type_counts, t);
        if it.get("stackable").is_some_and(OVal::js_truthy) {
            canon_true += 1;
        } else {
            canon_false += 1;
        }
        if let Some(p) = it.get("price").and_then(OVal::as_f64) {
            if max_price.is_none_or(|(cp, _)| p > cp) {
                max_price = Some((p, id));
            }
        }
        if let Some(w) = it.get("weight").and_then(OVal::as_f64) {
            if max_weight.is_none_or(|(cw, _)| w > cw) {
                max_weight = Some((w, id));
            }
        }
    }

    let local_rows = load_local_catalog(root)?;
    let mut local_order: Vec<i64> = Vec::new();
    let mut local_by_id: HashMap<i64, &OVal> = HashMap::new();
    for row in &local_rows {
        if let Some(id) = row.get("selfId").and_then(as_int) {
            if let std::collections::hash_map::Entry::Vacant(e) = local_by_id.entry(id) {
                local_order.push(id);
                e.insert(row);
            }
        }
    }
    let local_ids: HashSet<i64> = local_by_id.keys().copied().collect();
    let grand_boss_ids: Vec<i64> = e
        .get("itemCatalog")
        .and_then(|ic| ic.get("grandBossItemIds"))
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(as_int)
        .collect();
    let mut local_full_ids = local_ids.clone();
    for &id in &grand_boss_ids {
        local_full_ids.insert(id);
    }

    let reference_files = OVal::obj_from(vec![
        (ITEM_SNAPSHOT, OVal::str(sha256_file_hex(&root.join(ITEM_SNAPSHOT))?)),
        (RECIPE_SNAPSHOT, OVal::str(sha256_file_hex(&root.join(RECIPE_SNAPSHOT))?)),
    ]);

    let sc = item_snap.get("counts").unwrap_or(&OVal::Null);
    let get_sc = |k: &str| sc.get(k).cloned().unwrap_or(OVal::Null);
    let full_c4_item_snapshot = OVal::obj_from(vec![
        ("itemCount", OVal::UInt(snap_items.len() as u64)),
        ("idMin", snap_items.first().and_then(|x| x.get("id")).cloned().unwrap_or(OVal::Null)),
        ("idMax", snap_items.last().and_then(|x| x.get("id")).cloned().unwrap_or(OVal::Null)),
        ("idsContiguous", OVal::Bool(contiguous)),
        ("publicItems", OVal::UInt(full_public_ids.len() as u64)),
        ("fourBuildOnlyItems", OVal::UInt(full_four_build_only.len() as u64)),
        (
            "fourBuildOnlyIds",
            OVal::Arr(full_four_build_only.iter().copied().map(OVal::Int).collect()),
        ),
        ("typeCounts", map_to_oval(type_order, type_counts)),
        (
            "canonicalStackable",
            OVal::obj_from(vec![
                ("true", OVal::Int(canon_true)),
                ("false", OVal::Int(canon_false)),
            ]),
        ),
        (
            "publicStackable",
            OVal::obj_from(vec![
                ("true", get_sc("publicStackableTrue")),
                ("unspecified", get_sc("publicStackableUnspecified")),
            ]),
        ),
        ("publicTrueFourBuildNormalIds", get_sc("publicTrueFourBuildNormalIds")),
        ("publicWeightDivergences", get_sc("publicWeightDivergences")),
        ("publicPriceDivergenceCount", get_sc("publicPriceDivergenceCount")),
        ("publicPriceZeroCount", get_sc("publicPriceZeroCount")),
        (
            "maxPrice",
            OVal::obj_from(vec![
                ("id", OVal::Int(max_price.map_or(0, |(_, id)| id))),
                ("value", OVal::Float(max_price.map_or(0.0, |(v, _)| v))),
            ]),
        ),
        (
            "maxWeight",
            OVal::obj_from(vec![
                ("id", OVal::Int(max_weight.map_or(0, |(_, id)| id))),
                ("value", OVal::Float(max_weight.map_or(0.0, |(v, _)| v))),
            ]),
        ),
        ("recipeRows", OVal::UInt(snap_recipes.len() as u64)),
        (
            "duplicateScroll",
            recipe_snap.get("duplicateScroll").cloned().unwrap_or(OVal::Null),
        ),
    ]);

    let local_missing_ids = uniq_sorted(full_ids.iter().copied().filter(|id| !local_full_ids.contains(id)));
    let local_missing_public = local_missing_ids.iter().filter(|id| full_public_ids.contains(id)).count();
    let local_missing_fb: Vec<i64> = local_missing_ids
        .iter()
        .copied()
        .filter(|id| !full_public_ids.contains(id))
        .collect();
    let local_not_in_full = uniq_sorted(local_full_ids.iter().copied().filter(|id| !full_ids.contains(id)));
    let mut miss_type_order = Vec::new();
    let mut miss_type_map = HashMap::new();
    for &id in &local_missing_ids {
        let t = snap_by_id
            .get(&id)
            .and_then(|r| r.get("type"))
            .and_then(OVal::as_str)
            .unwrap_or("");
        inc_ord(&mut miss_type_order, &mut miss_type_map, t);
    }

    let recipe_pub_full = compute_closure(&local_recipes, &full_ids, false);
    let recipe_can_full = compute_closure(&snap_recipes, &full_ids, false);
    let (rew_files, rew_refs, rew_miss) = collect_local_refs_from_rewards(root, &full_ids)?;
    let quest = collect_quest_catalog(root, &local_ids)?;
    let seven_signs_ids = collect_seven_signs_item_ids(root)?;
    let seven_miss_local: Vec<i64> = seven_signs_ids.iter().copied().filter(|id| !local_full_ids.contains(id)).collect();
    let seven_miss_full = seven_signs_ids.iter().filter(|id| !full_ids.contains(id)).count();
    let dde = read_ordered_json(&root.join(DDE_PATH))?;
    let dde_ids: Vec<i64> = dde
        .get("recipes")
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(|r| r.get("itemId").and_then(as_int))
        .collect();
    let dde_miss_local: Vec<i64> = dde_ids.iter().copied().filter(|id| !local_full_ids.contains(id)).collect();
    let dde_miss_full = dde_ids.iter().filter(|id| !full_ids.contains(id)).count();
    let rod_miss_local: Vec<i64> = FISHING_ROD_IDS.iter().copied().filter(|id| !local_full_ids.contains(id)).collect();
    let rod_miss_full = FISHING_ROD_IDS.iter().filter(|id| !full_ids.contains(id)).count();
    let sp_miss_local: Vec<i64> = SP_SCROLL_IDS.iter().copied().filter(|id| !local_full_ids.contains(id)).collect();
    let sp_miss_full = SP_SCROLL_IDS.iter().filter(|id| !full_ids.contains(id)).count();
    let quest_miss_local: Vec<i64> = quest.missing_local_ids.iter().copied().filter(|id| !local_full_ids.contains(id)).collect();
    let quest_miss_full = quest.referenced_id_list.iter().filter(|id| !full_ids.contains(id)).count();
    let grand_boss = read_ordered_json(&root.join(GRAND_BOSS_PATH))?;

    let recipe_miss_set: HashSet<i64> = e
        .get("recipeReferenceClosure")
        .and_then(|rc| rc.get("missingIds"))
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(as_int)
        .collect();
    let mut quest_miss_all = quest_miss_local.clone();
    quest_miss_all.extend(quest.requires_missing_local_ids.iter().copied());
    let quest_miss_set: HashSet<i64> = quest_miss_all.iter().copied().collect();
    let seven_miss_set: HashSet<i64> = seven_miss_local.iter().copied().collect();
    let rod_set: HashSet<i64> = rod_miss_local.iter().copied().collect();
    let sp_set: HashSet<i64> = sp_miss_local.iter().copied().collect();
    let (mut p_rec, mut p_q, mut p_rod, mut p_sp, mut p_ss, mut p_oth) = (0i64, 0, 0, 0, 0, 0);
    for &id in &local_missing_ids {
        if recipe_miss_set.contains(&id) {
            p_rec += 1;
        } else if quest_miss_set.contains(&id) {
            p_q += 1;
        } else if rod_set.contains(&id) {
            p_rod += 1;
        } else if sp_set.contains(&id) {
            p_sp += 1;
        } else if seven_miss_set.contains(&id) {
            p_ss += 1;
        } else {
            p_oth += 1;
        }
    }

    let ic = e.get("itemCatalog").unwrap_or(&OVal::Null);
    let dup_ids: Vec<OVal> = ic
        .get("duplicates")
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .map(|d| d.get("selfId").cloned().unwrap_or(OVal::Null))
        .collect();
    let local_snapshot = OVal::obj_from(vec![
        ("itemFiles", ic.get("files").cloned().unwrap_or(OVal::Null)),
        ("dataRows", ic.get("arrayRows").cloned().unwrap_or(OVal::Null)),
        ("uniqueDataIds", ic.get("uniqueSelfIds").cloned().unwrap_or(OVal::Null)),
        ("overlayIds", OVal::UInt(grand_boss_ids.len() as u64)),
        ("fullCatalogIds", OVal::UInt(local_full_ids.len() as u64)),
        ("duplicateSelfIds", OVal::Arr(dup_ids)),
        (
            "missingIds",
            OVal::Arr(local_missing_ids.iter().copied().map(OVal::Int).collect()),
        ),
        ("missingCount", OVal::UInt(local_missing_ids.len() as u64)),
        ("missingPublicCount", OVal::UInt(local_missing_public as u64)),
        (
            "missingFourBuildOnlyIds",
            OVal::Arr(local_missing_fb.into_iter().map(OVal::Int).collect()),
        ),
        ("missingByType", map_to_oval(miss_type_order, miss_type_map)),
        (
            "missingByPrimaryReference",
            OVal::obj_from(vec![
                ("recipe", OVal::Int(p_rec)),
                ("quest", OVal::Int(p_q)),
                ("fishingRods", OVal::Int(p_rod)),
                ("spScrolls", OVal::Int(p_sp)),
                ("sevenSigns", OVal::Int(p_ss)),
                ("other", OVal::Int(p_oth)),
            ]),
        ),
        (
            "referenceSets",
            OVal::obj_from(vec![
                ("recipeIds", OVal::UInt(recipe_miss_set.len() as u64)),
                ("questIds", OVal::UInt(quest_miss_all.len() as u64)),
                ("questReferencedIds", OVal::UInt(quest_miss_local.len() as u64)),
                (
                    "questRequiresIds",
                    OVal::UInt(quest.requires_missing_local_ids.len() as u64),
                ),
                ("sevenSignsIds", OVal::UInt(seven_miss_local.len() as u64)),
                ("fishingRodIds", OVal::UInt(rod_miss_local.len() as u64)),
                ("spScrollIds", OVal::UInt(sp_miss_local.len() as u64)),
            ]),
        ),
        (
            "localIdsNotInFull",
            OVal::Arr(local_not_in_full.into_iter().map(OVal::Int).collect()),
        ),
    ]);

    let local_by_rid: HashMap<i64, &RecRow> = local_recipes.iter().map(|r| (r.recipe_id, r)).collect();
    let mut non_fee_match = 0i64;
    let mut non_fee_diffs = 0i64;
    for sr in &snap_recipes {
        match local_by_rid.get(&sr.recipe_id) {
            Some(lr)
                if lr.rec_type == sr.rec_type
                    && lr.name == sr.name
                    && lr.scroll_id == sr.scroll_id
                    && lr.level == sr.level
                    && lr.product_id == sr.product_id
                    && lr.product_count == sr.product_count
                    && lr.mp_cost == sr.mp_cost
                    && lr.success_rate == sr.success_rate
                    && mats_to_json(&lr.materials) == mats_to_json(&sr.materials) =>
            {
                non_fee_match += 1;
            }
            _ => non_fee_diffs += 1,
        }
    }
    let canon_two = snap_recipes.iter().filter(|r| r.npc_fee.len() == 2).count();
    let canon_empty = snap_recipes.iter().filter(|r| r.npc_fee.is_empty()).count();
    let canon_adena: Vec<i64> = snap_recipes
        .iter()
        .flat_map(|r| r.npc_fee.iter().filter(|(id, _)| *id == 57).map(|(_, a)| *a))
        .collect();
    let canon_adena_min = canon_adena.iter().copied().min().unwrap_or(0);
    let canon_adena_max = canon_adena.iter().copied().max().unwrap_or(0);
    let canon_adena_distinct = uniq_sorted(canon_adena.iter().copied()).len();
    let canon_adena_eq = canon_adena.iter().filter(|&&x| x == 5_400_000).count();
    let pub_const_rows = local_recipes
        .iter()
        .filter(|r| r.npc_fee == [(r.scroll_id, 1), (57, 5_400_000)])
        .count();
    let canon_fee_ids = uniq_sorted(
        snap_recipes
            .iter()
            .flat_map(|r| r.npc_fee.iter().map(|(id, _)| *id)),
    );
    let miss_scroll_with_fee = snap_recipes
        .iter()
        .filter(|r| !local_full_ids.contains(&r.scroll_id) && !r.npc_fee.is_empty())
        .count();
    let quest_rt = read_text(&root.join(QUEST_RUNTIME_PATH))?;
    let q_registered = quest_rt.contains("recipe_contract")
        || CONTRACT_IDS.iter().any(|id| quest_rt.contains(&id.to_string()));

    let recipe_source = OVal::obj_from(vec![
        (
            "sourceQuestIds",
            OVal::Arr(quest.source_quest_ids.into_iter().map(OVal::Int).collect()),
        ),
        (
            "contractIds",
            OVal::Arr(CONTRACT_IDS.into_iter().map(OVal::Int).collect()),
        ),
        (
            "contractSourceQuestIds",
            OVal::Arr(CONTRACT_SOURCE_QUESTS.into_iter().map(OVal::Int).collect()),
        ),
        ("selfIds", OVal::UInt(quest.self_ids_count as u64)),
        ("referencedIds", OVal::UInt(quest.referenced_id_list.len() as u64)),
        ("requiresIds", OVal::UInt(quest.requires_id_list.len() as u64)),
        (
            "requiresIdList",
            OVal::Arr(quest.requires_id_list.into_iter().map(OVal::Int).collect()),
        ),
        (
            "referencedIdList",
            OVal::Arr(quest.referenced_id_list.into_iter().map(OVal::Int).collect()),
        ),
        (
            "missingLocalIds",
            OVal::Arr(quest.missing_local_ids.iter().copied().map(OVal::Int).collect()),
        ),
        ("missingLocalCount", OVal::UInt(quest.missing_local_ids.len() as u64)),
        (
            "requiresMissingLocalIds",
            OVal::Arr(quest.requires_missing_local_ids.iter().copied().map(OVal::Int).collect()),
        ),
        (
            "requiresMissingLocalCount",
            OVal::UInt(quest.requires_missing_local_ids.len() as u64),
        ),
        ("contractReferencedIds", OVal::UInt(quest.contract_referenced_count as u64)),
        ("contractMissingLocalCount", OVal::UInt(quest.contract_missing_local_count as u64)),
        ("missingFullC4Count", OVal::UInt(quest_miss_full as u64)),
        ("q1007To1013NativeRegistered", OVal::Bool(q_registered)),
        ("catalogSha256", OVal::str(sha256_file_hex(&root.join(QUEST_CATALOG_PATH))?)),
    ]);

    let recipe_npc_fee = OVal::obj_from(vec![
        ("rows", OVal::UInt(snap_recipes.len() as u64)),
        ("nonFeeFieldsMatch", OVal::Int(non_fee_match)),
        ("nonFeeDiffCount", OVal::Int(non_fee_diffs)),
        ("canonicalTwoEntryRows", OVal::UInt(canon_two as u64)),
        ("canonicalEmptyRows", OVal::UInt(canon_empty as u64)),
        (
            "canonicalAdena",
            OVal::obj_from(vec![
                ("count", OVal::UInt(canon_adena.len() as u64)),
                ("min", OVal::Int(canon_adena_min)),
                ("max", OVal::Int(canon_adena_max)),
                ("distinct", OVal::UInt(canon_adena_distinct as u64)),
                ("equalsPublicConstant", OVal::UInt(canon_adena_eq as u64)),
            ]),
        ),
        ("publicFeeConstantRows", OVal::UInt(pub_const_rows as u64)),
        ("publicFeeConstantAdena", OVal::Int(5_400_000)),
        ("missingScrollRowsWithCanonicalFee", OVal::UInt(miss_scroll_with_fee as u64)),
        ("canonicalFeeItemIds", OVal::UInt(canon_fee_ids.len() as u64)),
        (
            "canonicalFeeItemIdsMissingLocal",
            OVal::UInt(canon_fee_ids.iter().filter(|id| !local_full_ids.contains(id)).count() as u64),
        ),
    ]);

    let recipe_closure_pub_local = compute_closure(&local_recipes, &local_full_ids, true);
    let recipe_closure_can_local = compute_closure(&snap_recipes, &local_full_ids, true);

    let (mut le_t, mut le_f, mut le_m, mut agree, mut miss_def_false) = (0i64, 0, 0, 0, 0);
    let mut f_to_t = Vec::new();
    let mut t_to_f = Vec::new();
    for &id in &local_order {
        let Some(row) = local_by_id.get(&id).copied() else {
            return Err(format!("missing local item entry for selfId {id}"));
        };
        let flag = row.get("etc").and_then(|etc| etc.get("stackable"));
        let Some(canonical) = canonical_stackable_for(&snap_by_id, id) else {
            return Err(format!("missing canonical snapshot entry for local selfId {id}"));
        };
        match flag {
            None => {
                le_m += 1;
                if !canonical {
                    miss_def_false += 1;
                }
            }
            Some(v) => {
                let b = v.as_bool() == Some(true);
                if b {
                    le_t += 1;
                } else {
                    le_f += 1;
                }
                if b == canonical {
                    agree += 1;
                } else if !b && canonical {
                    f_to_t.push(id);
                } else if b && !canonical {
                    t_to_f.push(id);
                }
            }
        }
    }
    let mut f_to_t_order = Vec::new();
    let mut f_to_t_kinds = HashMap::new();
    for &id in &f_to_t {
        let k = local_by_id
            .get(&id)
            .and_then(|r| r.get("template"))
            .and_then(|t| t.get("kind"))
            .and_then(OVal::as_str)
            .unwrap_or("?");
        inc_ord(&mut f_to_t_order, &mut f_to_t_kinds, k);
    }
    let overlay_miss_ids: Vec<i64> = grand_boss_ids
        .iter()
        .copied()
        .filter(|id| {
            local_by_id
                .get(id)
                .and_then(|r| r.get("etc"))
                .and_then(|etc| etc.get("stackable"))
                .is_none()
        })
        .collect();
    for id in &overlay_miss_ids {
        if let Some(it) = snap_by_id.get(id) {
            if !it.get("stackable").is_some_and(OVal::js_truthy) {
                miss_def_false += 1;
            }
        }
    }
    f_to_t.sort();
    t_to_f.sort();

    let stackable = OVal::obj_from(vec![
        (
            "canonical",
            OVal::obj_from(vec![
                ("true", OVal::Int(canon_true)),
                ("false", OVal::Int(canon_false)),
            ]),
        ),
        (
            "public",
            OVal::obj_from(vec![
                ("true", get_sc("publicStackableTrue")),
                ("unspecified", get_sc("publicStackableUnspecified")),
                ("trueFourBuildNormalIds", get_sc("publicTrueFourBuildNormalIds")),
            ]),
        ),
        (
            "localExplicit",
            OVal::obj_from(vec![
                ("true", OVal::Int(le_t)),
                ("false", OVal::Int(le_f)),
                ("missingInDataItems", OVal::Int(le_m)),
                ("grandBossMissing", OVal::UInt(overlay_miss_ids.len() as u64)),
                ("fullMissing", OVal::Int(le_m + overlay_miss_ids.len() as i64)),
            ]),
        ),
        (
            "deviations",
            OVal::obj_from(vec![
                ("agree", OVal::Int(agree)),
                ("falseToCanonicalTrue", OVal::UInt(f_to_t.len() as u64)),
                ("trueToCanonicalFalse", OVal::UInt(t_to_f.len() as u64)),
                ("missingDefaultFalse", OVal::Int(miss_def_false)),
                ("missingDefaultMismatch", OVal::Int(0)),
            ]),
        ),
        ("falseToCanonicalTrueByKind", map_to_oval(f_to_t_order, f_to_t_kinds)),
        ("falseToCanonicalTrueIds", OVal::Arr(f_to_t.into_iter().map(OVal::Int).collect())),
        ("trueToCanonicalFalseIds", OVal::Arr(t_to_f.into_iter().map(OVal::Int).collect())),
    ]);

    let mut price_devs: Vec<(i64, OVal)> = Vec::new();
    let mut weight_devs: Vec<(i64, OVal)> = Vec::new();
    let mut disp_diffs: Vec<(i64, OVal)> = Vec::new();
    let mut loc_vs_pub_price = 0i64;
    let mut loc_vs_pub_weight = 0i64;
    let same_num = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(x), Some(y)) => x == y,
        (None, None) => true,
        _ => false,
    };
    for &id in &local_order {
        let Some(&it) = snap_by_id.get(&id) else {
            continue;
        };
        let Some(row) = local_by_id.get(&id).copied() else {
            return Err(format!("missing local item entry for selfId {id}"));
        };
        let tpl = row.get("template");
        let p_v = tpl.and_then(|t| t.get("price"));
        let m_v = tpl.and_then(|t| t.get("mass"));
        let n_str = tpl.and_then(|t| t.get("name")).and_then(OVal::as_str).unwrap_or("");
        let it_p = it.get("price");
        let it_w = it.get("weight");
        let it_pp = it.get("publicPrice");
        let it_pw = it.get("publicWeight");
        let it_name = it.get("name").and_then(OVal::as_str).unwrap_or("");
        if !same_num(p_v.and_then(OVal::as_f64), it_p.and_then(OVal::as_f64)) {
            price_devs.push((
                id,
                OVal::obj_from(vec![
                    ("id", OVal::Int(id)),
                    ("local", p_v.cloned().unwrap_or(OVal::Null)),
                    ("canonical", it_p.cloned().unwrap_or(OVal::Null)),
                    ("public", it_pp.cloned().unwrap_or(OVal::Null)),
                ]),
            ));
        }
        if !same_num(m_v.and_then(OVal::as_f64), it_w.and_then(OVal::as_f64)) {
            weight_devs.push((
                id,
                OVal::obj_from(vec![
                    ("id", OVal::Int(id)),
                    ("local", m_v.cloned().unwrap_or(OVal::Null)),
                    ("canonical", it_w.cloned().unwrap_or(OVal::Null)),
                    ("public", it_pw.cloned().unwrap_or(OVal::Null)),
                ]),
            ));
        }
        if it_pp.is_some_and(|v| !v.is_null())
            && !same_num(p_v.and_then(OVal::as_f64), it_pp.and_then(OVal::as_f64))
        {
            loc_vs_pub_price += 1;
        }
        if it_pw.is_some_and(|v| !v.is_null())
            && !same_num(m_v.and_then(OVal::as_f64), it_pw.and_then(OVal::as_f64))
        {
            loc_vs_pub_weight += 1;
        }
        if norm_name(n_str) != norm_name(it_name) {
            disp_diffs.push((
                id,
                OVal::obj_from(vec![
                    ("id", OVal::Int(id)),
                    (
                        "local",
                        tpl.and_then(|t| t.get("name")).cloned().unwrap_or(OVal::Null),
                    ),
                    ("public", it.get("name").cloned().unwrap_or(OVal::Null)),
                ]),
            ));
        }
    }
    price_devs.sort_by_key(|(id, _)| *id);
    weight_devs.sort_by_key(|(id, _)| *id);
    disp_diffs.sort_by_key(|(id, _)| *id);

    let numeric = OVal::obj_from(vec![
        ("comparedUniqueLocalIds", OVal::UInt(local_by_id.len() as u64)),
        (
            "priceDeviations",
            OVal::obj_from(vec![
                ("count", OVal::UInt(price_devs.len() as u64)),
                ("ids", OVal::Arr(price_devs.iter().map(|(id, _)| OVal::Int(*id)).collect())),
                ("entries", OVal::Arr(price_devs.into_iter().map(|(_, v)| v).collect())),
            ]),
        ),
        (
            "weightDeviations",
            OVal::obj_from(vec![
                ("count", OVal::UInt(weight_devs.len() as u64)),
                ("ids", OVal::Arr(weight_devs.iter().map(|(id, _)| OVal::Int(*id)).collect())),
                ("entries", OVal::Arr(weight_devs.into_iter().map(|(_, v)| v).collect())),
            ]),
        ),
        ("localVsPublicPriceDiffCount", OVal::Int(loc_vs_pub_price)),
        ("localVsPublicWeightDiffCount", OVal::Int(loc_vs_pub_weight)),
        ("publicPriceDivergenceCount", get_sc("publicPriceDivergenceCount")),
        ("publicPriceZeroCount", get_sc("publicPriceZeroCount")),
        ("publicWeightDivergences", get_sc("publicWeightDivergences")),
        ("displayNameMismatchCount", OVal::UInt(disp_diffs.len() as u64)),
        ("displayNameMismatches", OVal::Arr(disp_diffs.into_iter().map(|(_, v)| v).collect())),
        ("localBounds", e.get("itemPriceMass").cloned().unwrap_or(OVal::Null)),
    ]);

    let dup_rec_refs: Vec<OVal> = DUP_SELF_IDS
        .iter()
        .map(|&id| {
            let refd = local_recipes.iter().any(|r| {
                r.materials.iter().any(|(mid, _)| *mid == id)
                    || r.npc_fee.iter().any(|(fid, _)| *fid == id)
                    || r.product_id == id
                    || r.scroll_id == id
            });
            OVal::obj_from(vec![
                ("id", OVal::Int(id)),
                ("referencedByRecipe", OVal::Bool(refd)),
                (
                    "canonicalMaxCount",
                    canonical_max_count_for(&snap_by_id, id),
                ),
            ])
        })
        .collect();
    let dup_entries: Vec<OVal> = ic
        .get("duplicates")
        .and_then(OVal::as_arr)
        .unwrap_or(&[])
        .iter()
        .map(|d| {
            OVal::obj_from(vec![
                ("selfId", d.get("selfId").cloned().unwrap_or(OVal::Null)),
                ("winnerFile", d.get("winnerFile").cloned().unwrap_or(OVal::Null)),
                ("differingPaths", d.get("differingPaths").cloned().unwrap_or(OVal::Null)),
            ])
        })
        .collect();
    let duplicate_self_ids = OVal::obj_from(vec![
        ("localCount", OVal::UInt(dup_entries.len() as u64)),
        ("canonicalCount", OVal::Int(0)),
        ("ids", OVal::Arr(DUP_SELF_IDS.into_iter().map(OVal::Int).collect())),
        ("localEntries", OVal::Arr(dup_entries)),
        ("winnerFile", OVal::str("data/Items/Others/others.json")),
        ("winnerClass2", OVal::Int(5)),
        ("shadowFile", OVal::str("data/Items/Others/c4_a_grade.json")),
        ("shadowClass2", OVal::Int(0)),
        ("recipeReferences", OVal::Arr(dup_rec_refs)),
    ]);

    let sh = e.get("shopBuyLists").unwrap_or(&OVal::Null);
    let mut shop_71 = collect_shop_and_mappings(root)?;
    shop_71.set(
        "census",
        OVal::obj_from(vec![
            ("lists", sh.get("lists").cloned().unwrap_or(OVal::Null)),
            ("npcShops", sh.get("npcShops").cloned().unwrap_or(OVal::Null)),
            ("entries", sh.get("entries").cloned().unwrap_or(OVal::Null)),
            ("uniqueItemSelfIds", sh.get("uniqueItemSelfIds").cloned().unwrap_or(OVal::Null)),
            ("missingItemTemplates", sh.get("missingItemTemplates").cloned().unwrap_or(OVal::Null)),
            ("missingNpcReferences", sh.get("missingNpcReferences").cloned().unwrap_or(OVal::Null)),
        ]),
    );
    let rw = e.get("rewards").unwrap_or(&OVal::Null);
    let ov100 = rw.get("overallOver100").unwrap_or(&OVal::Null);
    let rewards_over_100 = OVal::obj_from(vec![
        ("groups", ov100.get("groups").cloned().unwrap_or(OVal::Null)),
        ("max", ov100.get("max").cloned().unwrap_or(OVal::Null)),
        ("entries", ov100.get("entries").cloned().unwrap_or(OVal::Null)),
        ("validYieldException", OVal::Bool(true)),
        ("missingItemReferences", rw.get("missingItemReferences").cloned().unwrap_or(OVal::Null)),
    ]);
    let seven_signs = OVal::obj_from(vec![
        ("candidateIds", OVal::UInt(seven_signs_ids.len() as u64)),
        ("missingLocalIds", OVal::Arr(seven_miss_local.iter().copied().map(OVal::Int).collect())),
        ("missingLocalCount", OVal::UInt(seven_miss_local.len() as u64)),
        ("missingFullC4Count", OVal::UInt(seven_miss_full as u64)),
        (
            "overlapRecipeIds",
            OVal::Arr(
                seven_miss_local
                    .iter()
                    .copied()
                    .filter(|id| recipe_miss_set.contains(id))
                    .map(OVal::Int)
                    .collect(),
            ),
        ),
        (
            "overlapSpScrollIds",
            OVal::Arr(
                seven_miss_local
                    .iter()
                    .copied()
                    .filter(|id| sp_set.contains(id))
                    .map(OVal::Int)
                    .collect(),
            ),
        ),
        (
            "additionalIds",
            OVal::Arr(
                seven_miss_local
                    .iter()
                    .copied()
                    .filter(|id| !recipe_miss_set.contains(id) && !sp_set.contains(id))
                    .map(OVal::Int)
                    .collect(),
            ),
        ),
    ]);
    let len_of = |v: &OVal, k: &str| v.get(k).and_then(OVal::as_arr).map_or(0, |a| a.len() as u64);
    let issue_data_parts = OVal::obj_from(vec![
        (
            "fishingRods",
            OVal::obj_from(vec![
                ("ids", OVal::Arr(FISHING_ROD_IDS.into_iter().map(OVal::Int).collect())),
                ("missingLocal", OVal::Arr(rod_miss_local.iter().copied().map(OVal::Int).collect())),
                ("missingLocalCount", OVal::UInt(rod_miss_local.len() as u64)),
                ("missingFullC4Count", OVal::UInt(rod_miss_full as u64)),
            ]),
        ),
        (
            "spScrolls",
            OVal::obj_from(vec![
                ("ids", OVal::Arr(SP_SCROLL_IDS.into_iter().map(OVal::Int).collect())),
                ("missingLocal", OVal::Arr(sp_miss_local.iter().copied().map(OVal::Int).collect())),
                ("missingLocalCount", OVal::UInt(sp_miss_local.len() as u64)),
                ("missingFullC4Count", OVal::UInt(sp_miss_full as u64)),
            ]),
        ),
        (
            "dimensionalDiamondExchanges",
            OVal::obj_from(vec![
                ("recipes", OVal::UInt(dde_ids.len() as u64)),
                ("itemIds", OVal::Arr(dde_ids.iter().copied().map(OVal::Int).collect())),
                ("missingLocal", OVal::Arr(dde_miss_local.into_iter().map(OVal::Int).collect())),
                ("missingFullC4Count", OVal::UInt(dde_miss_full as u64)),
            ]),
        ),
        (
            "grandBossOverlay",
            OVal::obj_from(vec![
                ("npcs", OVal::UInt(len_of(&grand_boss, "npcs"))),
                ("items", OVal::UInt(len_of(&grand_boss, "items"))),
                ("epicDrops", OVal::UInt(len_of(&grand_boss, "epicDrops"))),
                ("skillRows", OVal::UInt(len_of(&grand_boss, "skillRows"))),
            ]),
        ),
        (
            "sevenSigns",
            OVal::obj_from(vec![
                ("candidateIds", OVal::UInt(seven_signs_ids.len() as u64)),
                ("missingLocalCount", OVal::UInt(seven_miss_local.len() as u64)),
                ("missingFullC4Count", OVal::UInt(seven_miss_full as u64)),
            ]),
        ),
    ]);
    let reference_closure = OVal::obj_from(vec![
        ("recipePublicCsv", recipe_pub_full),
        ("recipeCanonical", recipe_can_full),
        (
            "rewards",
            OVal::obj_from(vec![
                ("itemReferences", OVal::Int(rew_refs)),
                ("missingReferences", OVal::Int(rew_miss)),
                ("files", OVal::UInt(rew_files as u64)),
            ]),
        ),
        (
            "questRewards",
            OVal::obj_from(vec![
                (
                    "itemReferences",
                    e.get("questRewards").and_then(|q| q.get("itemReferences")).cloned().unwrap_or(OVal::Int(0)),
                ),
                ("missingReferences", OVal::Int(0)),
            ]),
        ),
        (
            "epicDrops",
            OVal::obj_from(vec![
                (
                    "count",
                    e.get("epicDrops").and_then(|q| q.get("count")).cloned().unwrap_or(OVal::Int(0)),
                ),
                ("missingItemReferences", OVal::Int(0)),
            ]),
        ),
        (
            "shopBuyLists",
            OVal::obj_from(vec![
                ("entries", sh.get("entries").cloned().unwrap_or(OVal::Int(0))),
                ("uniqueItemSelfIds", sh.get("uniqueItemSelfIds").cloned().unwrap_or(OVal::Int(0))),
                ("missingItemTemplates", OVal::Int(0)),
            ]),
        ),
        (
            "questCatalog",
            OVal::obj_from(vec![
                ("referencedIds", recipe_source.get("referencedIds").cloned().unwrap_or(OVal::Int(0))),
                ("missingFullC4Count", OVal::UInt(quest_miss_full as u64)),
                ("sevenSignsCandidateIds", OVal::UInt(seven_signs_ids.len() as u64)),
                ("sevenSignsMissingFullC4Count", OVal::UInt(seven_miss_full as u64)),
            ]),
        ),
        (
            "fishingRods",
            OVal::obj_from(vec![
                ("count", OVal::UInt(FISHING_ROD_IDS.len() as u64)),
                ("missingFullC4Count", OVal::UInt(rod_miss_full as u64)),
            ]),
        ),
        (
            "spScrolls",
            OVal::obj_from(vec![
                ("count", OVal::UInt(SP_SCROLL_IDS.len() as u64)),
                ("missingFullC4Count", OVal::UInt(sp_miss_full as u64)),
            ]),
        ),
        (
            "dimensionalDiamondExchanges",
            OVal::obj_from(vec![
                ("recipes", OVal::UInt(dde_ids.len() as u64)),
                ("missingFullC4Count", OVal::UInt(dde_miss_full as u64)),
            ]),
        ),
    ]);

    let expected = OVal::obj_from(vec![
        ("fullC4ItemSnapshot", full_c4_item_snapshot),
        ("localSnapshot", local_snapshot),
        ("referenceClosure", reference_closure),
        (
            "localReconciliation",
            OVal::obj_from(vec![
                ("recipeClosurePublicCsv", recipe_closure_pub_local),
                ("recipeClosureCanonical", recipe_closure_can_local),
                ("recipeSource", recipe_source),
                ("recipeNpcFee", recipe_npc_fee),
                ("duplicateSelfIds", duplicate_self_ids),
                ("stackable", stackable),
                ("numeric", numeric),
                ("shopBuyList71", shop_71),
                ("rewardsOver100", rewards_over_100),
                ("sevenSigns", seven_signs),
                ("issueDataParts", issue_data_parts),
            ]),
        ),
    ]);
    Ok(OVal::obj_from(vec![
        ("auditId", OVal::str("d2-c4-reconciliation-audit")),
        ("referenceFiles", reference_files),
        ("expected", expected),
    ]))
}

fn build_baseline_doc(rec: &OVal) -> OVal {
    OVal::obj_from(vec![
        ("schemaVersion", OVal::Int(1)),
        ("baselineId", OVal::str("d2-c4-reconciliation-audit")),
        (
            "description",
            OVal::str("Read-only D2-11 full C4 reference snapshot and local snapshot reconciliation baseline: 7,849 four-build canonical items (7,838 public C4 ids + 11 four-build-only), 782 canonical recipes, closure, stackable/numeric/npcFee audit, duplicate and shop reconciliation. Reference closure is complete; local snapshot import/loading is a Goal v15 one-pass clean-core runtime-equivalence obligation (issue 318/359)."),
        ),
        ("issue", OVal::str("https://github.com/TON14/L2Solo/issues/318")),
        ("auditedBy", OVal::str("crates/l2-base-c4-verifier/src/c4_checks/d2_reconciliation.rs")),
        (
            "updateCommand",
            OVal::str("./target/release/l2-base-c4-verifier --c4-d2-reconciliation --emit-baseline > verification/c4/data-audit/d2-reconciliation-baseline.json"),
        ),
        ("referenceFiles", rec.get("referenceFiles").cloned().unwrap_or(OVal::Null)),
        ("expected", rec.get("expected").cloned().unwrap_or(OVal::Null)),
    ])
}

fn diff_rec(expected: &OVal, actual: &OVal, where_path: &str, diffs: &mut Vec<String>) {
    if expected == actual {
        return;
    }
    if let (Some(ef), Some(af)) = (expected.as_f64(), actual.as_f64()) {
        if ef == af && !expected.is_bool_like() && !actual.is_bool_like() {
            return;
        }
    }
    match (expected, actual) {
        (OVal::Arr(ea), OVal::Arr(aa)) => {
            if ea.len() != aa.len() {
                diffs.push(format!("{where_path}: length baseline {} vs current {}", ea.len(), aa.len()));
            }
            for i in 0..ea.len().min(aa.len()) {
                diff_rec(&ea[i], &aa[i], &format!("{where_path}[{i}]"), diffs);
            }
        }
        (OVal::Obj(eo), OVal::Obj(ao)) => {
            let mut keys: BTreeSet<&str> = BTreeSet::new();
            for (k, _) in eo.iter().chain(ao.iter()) {
                keys.insert(k.as_str());
            }
            for k in keys {
                match (expected.get(k), actual.get(k)) {
                    (None, Some(_)) => diffs.push(format!("{where_path}.{k}: unexpected key")),
                    (Some(_), None) => diffs.push(format!("{where_path}.{k}: missing key")),
                    (Some(ev), Some(av)) => diff_rec(ev, av, &format!("{where_path}.{k}"), diffs),
                    (None, None) => {}
                }
            }
        }
        (OVal::Arr(_), OVal::Obj(_)) | (OVal::Obj(_), OVal::Arr(_)) => {
            diffs.push(format!("{where_path}: array/object mismatch"));
        }
        _ => {
            diffs.push(format!(
                "{where_path}: baseline {} vs current {}",
                format_js_json_compact(expected),
                format_js_json_compact(actual)
            ));
        }
    }
}

trait BoolLike {
    fn is_bool_like(&self) -> bool;
}
impl BoolLike for OVal {
    fn is_bool_like(&self) -> bool {
        matches!(self, OVal::Bool(_))
    }
}

#[derive(Clone, Debug)]
pub struct D2ReconciliationResult {
    pub exit_code: u8,
    pub output_json: String,
    pub summary: String,
    pub errors: Vec<String>,
}

pub fn run_d2_reconciliation(root: &Path, mode: AuditMode) -> D2ReconciliationResult {
    let rec = match collect_d2_reconciliation(root) {
        Ok(r) => r,
        Err(e) => {
            return D2ReconciliationResult {
                exit_code: 2,
                output_json: String::new(),
                summary: String::new(),
                errors: vec![format!("ERROR: D2 reconciliation audit could not read repository data: {e}")],
            };
        }
    };
    if mode == AuditMode::Json {
        return D2ReconciliationResult {
            exit_code: 0,
            output_json: format_js_json(&rec),
            summary: String::new(),
            errors: Vec::new(),
        };
    }
    if mode == AuditMode::EmitBaseline {
        return D2ReconciliationResult {
            exit_code: 0,
            output_json: format_js_json(&build_baseline_doc(&rec)),
            summary: String::new(),
            errors: Vec::new(),
        };
    }

    let base_rel = "verification/c4/data-audit/d2-reconciliation-baseline.json";
    let baseline = match read_ordered_json(&root.join(base_rel)) {
        Ok(b) => b,
        Err(e) => {
            return D2ReconciliationResult {
                exit_code: 2,
                output_json: String::new(),
                summary: String::new(),
                errors: vec![format!("ERROR: cannot read {base_rel}: {e}")],
            };
        }
    };
    if !baseline.get("referenceFiles").is_some_and(OVal::is_obj)
        || !baseline.get("expected").is_some_and(OVal::is_obj)
    {
        return D2ReconciliationResult {
            exit_code: 2,
            output_json: String::new(),
            summary: String::new(),
            errors: vec!["ERROR: reconciliation baseline must contain referenceFiles and expected objects".into()],
        };
    }
    let mut diffs = Vec::new();
    diff_rec(
        baseline.get("referenceFiles").unwrap_or(&OVal::Null),
        rec.get("referenceFiles").unwrap_or(&OVal::Null),
        "referenceFiles",
        &mut diffs,
    );
    diff_rec(
        baseline.get("expected").unwrap_or(&OVal::Null),
        rec.get("expected").unwrap_or(&OVal::Null),
        "expected",
        &mut diffs,
    );
    if !diffs.is_empty() {
        let mut errors = vec![format!(
            "FAIL: D2 reconciliation baseline drift ({} difference(s)):",
            diffs.len()
        )];
        for line in diffs.iter().take(80) {
            errors.push(format!("  - {line}"));
        }
        if diffs.len() > 80 {
            errors.push(format!("  ... and {} more difference(s)", diffs.len() - 80));
        }
        return D2ReconciliationResult {
            exit_code: 1,
            output_json: String::new(),
            summary: String::new(),
            errors,
        };
    }
    let e = rec.get("expected").unwrap_or(&OVal::Null);
    let f = e.get("fullC4ItemSnapshot").unwrap_or(&OVal::Null);
    let l = e.get("localSnapshot").unwrap_or(&OVal::Null);
    let rc = e.get("referenceClosure").and_then(|v| v.get("recipeCanonical")).unwrap_or(&OVal::Null);
    let lr = e.get("localReconciliation").unwrap_or(&OVal::Null);
    let lrc = lr.get("recipeClosureCanonical").unwrap_or(&OVal::Null);
    let rs = lr.get("recipeSource").unwrap_or(&OVal::Null);
    let gi = |v: &OVal, k: &str| v.get(k).and_then(OVal::as_u64).unwrap_or(0);
    let rf_cnt = rec.get("referenceFiles").and_then(OVal::as_obj).map_or(0, |o| o.len());
    D2ReconciliationResult {
        exit_code: 0,
        output_json: String::new(),
        summary: format!(
            "OK: matches d2-reconciliation-baseline.json (full C4 {} items: {} public + {} four-build-only; local {} ids, {} missing; recipe closure full {}/{}, local canonical {} refs; quest {}/{}; snapshot files {})",
            gi(f, "itemCount"),
            gi(f, "publicItems"),
            gi(f, "fourBuildOnlyItems"),
            gi(l, "fullCatalogIds"),
            gi(l, "missingCount"),
            gi(rc, "totalReferences"),
            gi(rc, "missingReferences"),
            gi(lrc, "missingReferences"),
            gi(rs, "referencedIds"),
            gi(rs, "missingLocalCount"),
            rf_cnt
        ),
        errors: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn norm_name_and_diff_rec_controls() {
        assert_eq!(norm_name("Draconic Bow (Focus)!"), "draconicbowfocus");
        let a = OVal::obj_from(vec![("x", OVal::Int(1)), ("y", OVal::Arr(vec![OVal::Int(2)]))]);
        let b = OVal::obj_from(vec![("x", OVal::Int(1)), ("y", OVal::Arr(vec![OVal::Int(2)]))]);
        let mut diffs = Vec::new();
        diff_rec(&a, &b, "root", &mut diffs);
        assert!(diffs.is_empty());

        let c = OVal::obj_from(vec![("x", OVal::Int(2)), ("z", OVal::Bool(true))]);
        diff_rec(&a, &c, "root", &mut diffs);
        assert!(diffs.iter().any(|d| d.contains("root.x")));
        assert!(diffs.iter().any(|d| d.contains("root.y: missing key")));
        assert!(diffs.iter().any(|d| d.contains("root.z: unexpected key")));
    }

    #[test]
    fn missing_snapshot_helpers_do_not_panic() {
        let mut snap: HashMap<i64, &OVal> = HashMap::new();
        let row = OVal::obj_from(vec![("stackable", OVal::Bool(true)), ("maxCount", OVal::Int(99))]);
        snap.insert(57, &row);
        assert_eq!(canonical_stackable_for(&snap, 57), Some(true));
        assert_eq!(canonical_stackable_for(&snap, 999_999), None);
        assert_eq!(canonical_max_count_for(&snap, 57), OVal::Int(99));
        assert_eq!(canonical_max_count_for(&snap, 999_999), OVal::Null);
    }
}
