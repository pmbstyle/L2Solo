#![forbid(unsafe_code)]
//! Native Rust port of `verification/c4/data-audit/check_economy_no_arbitrage.mjs`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;

use super::{
    format_js_json, format_js_json_compact, read_ordered_json, read_text, split_crlf_lines, OVal,
};

const EXCLUDED_ITEM_FILES: [&str; 5] = [
    "dimensional_diamond_exchanges.json",
    "soul_crystals.json",
    "weapon_sa.json",
    "weapon_sa_exchanges.json",
    "c4_unseal.json",
];

#[derive(Clone, Debug)]
pub struct ItemPriceInfo {
    pub price: f64,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct ShopEntry {
    pub list_name: String,
    pub item_id: i64,
    pub base_price: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct MaterialReq {
    pub item_id: i64,
    pub count: f64,
}

#[derive(Clone, Debug)]
pub struct EconomyRecipe {
    pub recipe_id: i64,
    pub name: String,
    pub materials: Vec<MaterialReq>,
    pub product_item_id: i64,
    pub product_count: f64,
    pub success_rate: f64,
}

#[derive(Clone, Debug)]
pub struct ShopArbWitness {
    pub list: String,
    pub item_id: i64,
    pub name: String,
    pub buy_from_player: f64,
    pub sell_to_player: f64,
    pub profit: f64,
}

#[derive(Clone, Debug)]
pub struct RecipeArbWitness {
    pub recipe_id: i64,
    pub name: String,
    pub product_item_id: i64,
    pub product_count: f64,
    pub success_rate: f64,
    pub expected_revenue: f64,
    pub total_cost: f64,
    pub profit: f64,
}

#[derive(Clone, Debug)]
pub struct EvalResult {
    pub tax_pct: f64,
    pub shop_arbitrage: Vec<ShopArbWitness>,
    pub recipe_arbitrage: Vec<RecipeArbWitness>,
    pub fully_vendorable_recipes: usize,
}

#[derive(Clone, Debug)]
pub struct EconomyCheckResult {
    pub ok: bool,
    pub snapshot_json: String,
    pub summary: String,
    pub error: Option<String>,
}

fn npc_buy_price(item_price: f64) -> f64 {
    if !item_price.is_finite() || item_price <= 0.0 {
        return 0.0;
    }
    (item_price / 2.0).floor().max(1.0)
}

fn shop_sell_price(base_price: f64, tax_pct: f64) -> f64 {
    if !base_price.is_finite() || base_price <= 0.0 {
        return 0.0;
    }
    let base = base_price.floor();
    let tax = ((base * tax_pct) / 100.0).floor();
    base + tax
}

fn walk_items(
    dir: &Path,
    prices: &mut HashMap<i64, ItemPriceInfo>,
    files: &mut usize,
) -> Result<(), String> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("failed to read {}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by(|a, b| {
        let an = a.file_name().to_string_lossy().to_string();
        let bn = b.file_name().to_string_lossy().to_string();
        an.to_ascii_lowercase()
            .cmp(&bn.to_ascii_lowercase())
            .then_with(|| an.cmp(&bn))
    });
    let excluded: HashSet<&str> = EXCLUDED_ITEM_FILES.into_iter().collect();
    for entry in entries {
        let full = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if full.is_dir() {
            walk_items(&full, prices, files)?;
        } else if name.ends_with(".json") && !excluded.contains(name.as_str()) {
            let parsed = read_ordered_json(&full)?;
            let Some(arr) = parsed.as_arr() else {
                continue;
            };
            *files += 1;
            for row in arr {
                let id_opt = row.get("selfId").and_then(OVal::as_f64);
                let price_opt = row
                    .get("template")
                    .and_then(|t| t.get("price"))
                    .and_then(OVal::as_f64);
                let item_name = row
                    .get("template")
                    .and_then(|t| t.get("name"))
                    .and_then(OVal::as_str)
                    .unwrap_or("")
                    .to_string();
                if let (Some(id), Some(price)) = (id_opt.and_then(super::f64_to_i64_exact), price_opt) {
                    prices.entry(id).or_insert(ItemPriceInfo {
                        price,
                        name: item_name,
                    });
                }
            }
        }
    }
    Ok(())
}

fn load_shop_entries(buy_lists_path: &Path) -> Result<(usize, Vec<ShopEntry>, BTreeMap<i64, f64>), String> {
    let src = read_text(buy_lists_path)?;
    let prefix = "const LIST_";
    let suffix = ": &[RawShopEntry] = &[";
    let mut list_count = 0usize;
    let mut entries = Vec::new();
    let mut cheapest: BTreeMap<i64, f64> = BTreeMap::new();
    let mut pos = 0usize;
    while let Some(rel) = src[pos..].find(prefix) {
        let start = pos + rel;
        let after_prefix = start + prefix.len();
        let digits_len = src[after_prefix..]
            .bytes()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits_len == 0 {
            pos = after_prefix;
            continue;
        }
        let after_digits = after_prefix + digits_len;
        if !src[after_digits..].starts_with(suffix) {
            pos = after_digits;
            continue;
        }
        let list_name = src[start + "const ".len()..after_digits].to_string();
        let body_start = after_digits + suffix.len();
        let Some(body_rel) = src[body_start..].find("];") else {
            break;
        };
        let body = &src[body_start..body_start + body_rel];
        if body.contains(']') {
            pos = body_start + body_rel + 2;
            continue;
        }
        list_count += 1;
        parse_shop_body(&list_name, body, &mut entries, &mut cheapest);
        pos = body_start + body_rel + 2;
    }
    Ok((list_count, entries, cheapest))
}

fn skip_ws(s: &str, mut i: usize) -> usize {
    let b = s.as_bytes();
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

fn parse_shop_body(
    list_name: &str,
    body: &str,
    entries: &mut Vec<ShopEntry>,
    cheapest: &mut BTreeMap<i64, f64>,
) {
    let mut pos = 0usize;
    while let Some(rel) = body[pos..].find("RawShopEntry") {
        let mut i = pos + rel + "RawShopEntry".len();
        pos = i;
        i = skip_ws(body, i);
        if !body[i..].starts_with('{') {
            continue;
        }
        i = skip_ws(body, i + 1);
        if !body[i..].starts_with("self_id:") {
            continue;
        }
        i = skip_ws(body, i + "self_id:".len());
        let id_start = i;
        if body[i..].starts_with('-') {
            i += 1;
        }
        let d_start = i;
        while i < body.len() && body.as_bytes()[i].is_ascii_digit() {
            i += 1;
        }
        if i == d_start {
            continue;
        }
        let Ok(item_id) = body[id_start..i].parse::<i64>() else {
            continue;
        };
        i = skip_ws(body, i);
        if !body[i..].starts_with(',') {
            continue;
        }
        i = skip_ws(body, i + 1);
        if !body[i..].starts_with("base_price:") {
            continue;
        }
        i = skip_ws(body, i + "base_price:".len());
        let base_price = if body[i..].starts_with("None") {
            i += 4;
            None
        } else if body[i..].starts_with("Some(") {
            i += 5;
            let n_start = i;
            while i < body.len() && (body.as_bytes()[i].is_ascii_digit() || body.as_bytes()[i] == b'.') {
                i += 1;
            }
            if i == n_start || !body[i..].starts_with(')') {
                continue;
            }
            let Ok(num) = body[n_start..i].parse::<f64>() else {
                continue;
            };
            i += 1;
            Some(num)
        } else {
            continue;
        };
        i = skip_ws(body, i);
        if !body[i..].starts_with('}') {
            continue;
        }
        entries.push(ShopEntry {
            list_name: list_name.to_string(),
            item_id,
            base_price,
        });
        if let Some(bp) = base_price.filter(|v| *v > 0.0) {
            cheapest
                .entry(item_id)
                .and_modify(|prev| {
                    if bp < *prev {
                        *prev = bp;
                    }
                })
                .or_insert(bp);
        }
        pos = i + 1;
    }
}

fn parse_material_list(raw: &str) -> Vec<MaterialReq> {
    let mut out = Vec::new();
    let bytes = raw.as_bytes();
    let mut i = 0;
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
                    if let (Ok(item_id), Ok(count)) = (
                        raw[id_start..c_start - 1].parse::<i64>(),
                        raw[c_start..j].parse::<f64>(),
                    ) {
                        out.push(MaterialReq { item_id, count });
                    }
                    i = j + 2;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn load_recipes(recipes_csv_path: &Path) -> Result<Vec<EconomyRecipe>, String> {
    let text = read_text(recipes_csv_path)?;
    let mut recipes = Vec::new();
    for line in split_crlf_lines(&text) {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split(';').collect();
        // recipes.csv rows have 11 fields (0..=10, often with a trailing ';');
        // parts[10] is success_rate.
        if parts.len() < 11 {
            continue;
        }
        let Ok(recipe_id) = parts[2].trim().parse::<i64>() else {
            continue;
        };
        let Ok(product_item_id) = parts[6].trim().parse::<i64>() else {
            continue;
        };
        let Ok(product_count) = parts[7].trim().parse::<f64>() else {
            continue;
        };
        if !product_count.is_finite() {
            continue;
        }
        let Ok(success_rate) = parts[10].trim().parse::<f64>() else {
            continue;
        };
        if !success_rate.is_finite() {
            continue;
        }
        recipes.push(EconomyRecipe {
            recipe_id,
            name: parts[1].to_string(),
            materials: parse_material_list(parts[5]),
            product_item_id,
            product_count,
            success_rate,
        });
    }
    Ok(recipes)
}

pub fn evaluate_economy(
    item_prices: &HashMap<i64, ItemPriceInfo>,
    shop_entries: &[ShopEntry],
    cheapest_shop_price: &BTreeMap<i64, f64>,
    recipes: &[EconomyRecipe],
    tax_pct: f64,
) -> EvalResult {
    let mut shop_arbitrage = Vec::new();
    let mut effective_prices = cheapest_shop_price.clone();
    for entry in shop_entries {
        let Some(item) = item_prices.get(&entry.item_id) else {
            continue;
        };
        if item.price <= 0.0 {
            continue;
        }
        let effective_base = match entry.base_price {
            Some(bp) if bp > 0.0 => bp,
            _ => item.price,
        };
        effective_prices
            .entry(entry.item_id)
            .and_modify(|prev| {
                if effective_base < *prev {
                    *prev = effective_base;
                }
            })
            .or_insert(effective_base);
        let buy_from_player = npc_buy_price(item.price);
        let sell_to_player = shop_sell_price(effective_base, tax_pct);
        if buy_from_player > sell_to_player {
            shop_arbitrage.push(ShopArbWitness {
                list: entry.list_name.clone(),
                item_id: entry.item_id,
                name: item.name.clone(),
                buy_from_player,
                sell_to_player,
                profit: buy_from_player - sell_to_player,
            });
        }
    }
    shop_arbitrage.sort_by(|a, b| a.item_id.cmp(&b.item_id).then_with(|| a.list.cmp(&b.list)));

    let mut recipe_arbitrage = Vec::new();
    let mut fully_vendorable_recipes = 0usize;
    for rec in recipes {
        if rec.materials.is_empty() || rec.product_count <= 0.0 {
            continue;
        }
        let Some(prod) = item_prices.get(&rec.product_item_id) else {
            continue;
        };
        if prod.price <= 0.0 {
            continue;
        }
        let mut total_cost = 0.0;
        let mut all_sold = true;
        for mat in &rec.materials {
            let Some(&unit_base) = effective_prices.get(&mat.item_id) else {
                all_sold = false;
                break;
            };
            total_cost += shop_sell_price(unit_base, tax_pct) * mat.count;
        }
        if !all_sold {
            continue;
        }
        fully_vendorable_recipes += 1;
        let expected_revenue = npc_buy_price(prod.price) * rec.product_count * (rec.success_rate / 100.0);
        if expected_revenue > total_cost {
            recipe_arbitrage.push(RecipeArbWitness {
                recipe_id: rec.recipe_id,
                name: rec.name.clone(),
                product_item_id: rec.product_item_id,
                product_count: rec.product_count,
                success_rate: rec.success_rate,
                expected_revenue,
                total_cost,
                profit: expected_revenue - total_cost,
            });
        }
    }
    recipe_arbitrage.sort_by_key(|a| a.recipe_id);

    EvalResult {
        tax_pct,
        shop_arbitrage,
        recipe_arbitrage,
        fully_vendorable_recipes,
    }
}

pub fn run_economy_selftest() -> Result<usize, String> {
    let prices: HashMap<i64, ItemPriceInfo> = [
        (1, ItemPriceInfo { price: 100.0, name: "Normal Sword".into() }),
        (2, ItemPriceInfo { price: 100.0, name: "Bad Arbitrage Sword".into() }),
        (3, ItemPriceInfo { price: 10.0, name: "Cheap Ore".into() }),
        (4, ItemPriceInfo { price: 500.0, name: "Overpriced Crafted".into() }),
    ]
    .into_iter()
    .collect();
    let shops = vec![
        ShopEntry { list_name: "LIST_0".into(), item_id: 1, base_price: Some(100.0) },
        ShopEntry { list_name: "LIST_0".into(), item_id: 2, base_price: Some(10.0) },
        ShopEntry { list_name: "LIST_0".into(), item_id: 3, base_price: Some(10.0) },
    ];
    let cheapest: BTreeMap<i64, f64> = [(1, 100.0), (2, 10.0), (3, 10.0)].into_iter().collect();
    let recipes = vec![EconomyRecipe {
        recipe_id: 1,
        name: "arb_recipe".into(),
        materials: vec![MaterialReq { item_id: 3, count: 2.0 }],
        product_item_id: 4,
        product_count: 1.0,
        success_rate: 100.0,
    }];

    // 1. 0% tax detects both shop and recipe arbitrage witnesses.
    let res = evaluate_economy(&prices, &shops, &cheapest, &recipes, 0.0);
    if res.shop_arbitrage.len() != 1 || res.shop_arbitrage[0].item_id != 2 {
        return Err(format!("expected shop arbitrage witness item 2, got {:?}", res.shop_arbitrage));
    }
    if res.recipe_arbitrage.len() != 1 || res.recipe_arbitrage[0].recipe_id != 1 {
        return Err(format!("expected recipe arbitrage witness 1, got {:?}", res.recipe_arbitrage));
    }

    // 2. Clean control.
    let clean = evaluate_economy(
        &prices,
        &[shops[0].clone(), shops[2].clone()],
        &[(1, 100.0), (3, 10.0)].into_iter().collect(),
        &[],
        0.0,
    );
    if !clean.shop_arbitrage.is_empty() || !clean.recipe_arbitrage.is_empty() {
        return Err("expected clean economy control".to_string());
    }

    // 3. 15% tax raises shop price 10 -> 11 (still arbitrage vs buyback 50).
    let taxed = evaluate_economy(&prices, &shops, &cheapest, &recipes, 15.0);
    if taxed.shop_arbitrage.len() != 1 || taxed.shop_arbitrage[0].sell_to_player != 11.0 {
        return Err(format!("expected taxed sellPrice 11, got {:?}", taxed.shop_arbitrage));
    }

    // 4. Null base_price falls back to item.price; partial-vendorable recipe skipped.
    let fallback_shops = vec![ShopEntry { list_name: "LIST_1".into(), item_id: 1, base_price: None }];
    let partial_recipes = vec![EconomyRecipe {
        recipe_id: 2,
        name: "partial_recipe".into(),
        materials: vec![
            MaterialReq { item_id: 3, count: 1.0 },
            MaterialReq { item_id: 999, count: 1.0 },
        ],
        product_item_id: 4,
        product_count: 1.0,
        success_rate: 100.0,
    }];
    let fb_res = evaluate_economy(
        &prices,
        &fallback_shops,
        &[(1, 100.0), (3, 10.0)].into_iter().collect(),
        &partial_recipes,
        0.0,
    );
    if !fb_res.shop_arbitrage.is_empty() || fb_res.fully_vendorable_recipes != 0 {
        return Err("expected fallback clean + partial recipe skipped".to_string());
    }

    // 5. Fractional success rate (<100%) flags profit 130.
    let frac_recipes = vec![EconomyRecipe {
        recipe_id: 3,
        name: "frac_recipe".into(),
        materials: vec![MaterialReq { item_id: 3, count: 2.0 }],
        product_item_id: 4,
        product_count: 1.0,
        success_rate: 60.0,
    }];
    let frac_res = evaluate_economy(
        &prices,
        &[shops[2].clone()],
        &[(3, 10.0)].into_iter().collect(),
        &frac_recipes,
        0.0,
    );
    if frac_res.recipe_arbitrage.len() != 1 || frac_res.recipe_arbitrage[0].profit != 130.0 {
        return Err(format!("expected frac profit 130, got {:?}", frac_res.recipe_arbitrage));
    }

    Ok(5)
}

fn shop_witness_to_oval(w: &ShopArbWitness) -> OVal {
    OVal::obj_from(vec![
        ("list", OVal::str(&w.list)),
        ("itemId", OVal::Int(w.item_id)),
        ("name", OVal::str(&w.name)),
        ("buyFromPlayer", OVal::Float(w.buy_from_player)),
        ("sellToPlayer", OVal::Float(w.sell_to_player)),
        ("profit", OVal::Float(w.profit)),
    ])
}

fn recipe_witness_to_oval(w: &RecipeArbWitness) -> OVal {
    OVal::obj_from(vec![
        ("recipeId", OVal::Int(w.recipe_id)),
        ("name", OVal::str(&w.name)),
        ("productItemId", OVal::Int(w.product_item_id)),
        ("productCount", OVal::Float(w.product_count)),
        ("successRate", OVal::Float(w.success_rate)),
        ("expectedRevenue", OVal::Float(w.expected_revenue)),
        ("totalCost", OVal::Float(w.total_cost)),
        ("profit", OVal::Float(w.profit)),
    ])
}

fn build_snapshot(root: &Path) -> Result<OVal, String> {
    let mut prices = HashMap::new();
    let mut files = 0usize;
    walk_items(&root.join("data/Items"), &mut prices, &mut files)?;
    let (list_count, entries, cheapest) = load_shop_entries(
        &root.join("crates/l2-items-core/src/npc_shop_buy_lists_data.rs"),
    )?;
    let recipes = load_recipes(&root.join("data/Recipes/recipes.csv"))?;
    let zero_tax = evaluate_economy(&prices, &entries, &cheapest, &recipes, 0.0);
    let max_tax = evaluate_economy(&prices, &entries, &cheapest, &recipes, 15.0);
    Ok(OVal::obj_from(vec![
        ("auditId", OVal::str("c4-economy-no-arbitrage")),
        (
            "counts",
            OVal::obj_from(vec![
                ("itemFiles", OVal::UInt(files as u64)),
                ("uniqueItems", OVal::UInt(prices.len() as u64)),
                ("shopLists", OVal::UInt(list_count as u64)),
                ("shopEntries", OVal::UInt(entries.len() as u64)),
                ("recipes", OVal::UInt(recipes.len() as u64)),
                (
                    "fullyVendorableRecipes",
                    OVal::UInt(zero_tax.fully_vendorable_recipes as u64),
                ),
                (
                    "shopArbitrageAt0Tax",
                    OVal::UInt(zero_tax.shop_arbitrage.len() as u64),
                ),
                (
                    "shopArbitrageAt15Tax",
                    OVal::UInt(max_tax.shop_arbitrage.len() as u64),
                ),
                (
                    "recipeArbitrageAt0Tax",
                    OVal::UInt(zero_tax.recipe_arbitrage.len() as u64),
                ),
            ]),
        ),
        (
            "witnesses",
            OVal::obj_from(vec![
                (
                    "shopArbitrage",
                    OVal::Arr(
                        zero_tax
                            .shop_arbitrage
                            .iter()
                            .map(shop_witness_to_oval)
                            .collect(),
                    ),
                ),
                (
                    "recipeArbitrage",
                    OVal::Arr(
                        zero_tax
                            .recipe_arbitrage
                            .iter()
                            .map(recipe_witness_to_oval)
                            .collect(),
                    ),
                ),
            ]),
        ),
    ]))
}

pub fn run_economy_no_arbitrage(root: &Path, emit_json: bool) -> EconomyCheckResult {
    let snapshot = match build_snapshot(root) {
        Ok(s) => s,
        Err(e) => {
            return EconomyCheckResult {
                ok: false,
                snapshot_json: String::new(),
                summary: String::new(),
                error: Some(e),
            };
        }
    };
    let snapshot_json = format_js_json(&snapshot);
    if emit_json {
        return EconomyCheckResult {
            ok: true,
            snapshot_json,
            summary: String::new(),
            error: None,
        };
    }
    let baseline_path = root.join("verification/c4/data-audit/economy-arbitrage-baseline.json");
    if !baseline_path.exists() {
        return EconomyCheckResult {
            ok: false,
            snapshot_json,
            summary: String::new(),
            error: Some(format!("Missing baseline: {}", baseline_path.display())),
        };
    }
    let baseline = match read_ordered_json(&baseline_path) {
        Ok(b) => b,
        Err(e) => {
            return EconomyCheckResult {
                ok: false,
                snapshot_json,
                summary: String::new(),
                error: Some(e),
            };
        }
    };
    if format_js_json_compact(&snapshot) != format_js_json_compact(&baseline) {
        let base_counts = baseline
            .get("counts")
            .map(format_js_json_compact)
            .unwrap_or_default();
        let cur_counts = snapshot
            .get("counts")
            .map(format_js_json_compact)
            .unwrap_or_default();
        return EconomyCheckResult {
            ok: false,
            snapshot_json,
            summary: String::new(),
            error: Some(format!(
                "FAIL: economy no-arbitrage snapshot drifted from baseline\n  baseline counts: {base_counts}\n  current  counts: {cur_counts}"
            )),
        };
    }
    let c = snapshot.get("counts").unwrap_or(&OVal::Null);
    let get = |k: &str| c.get(k).and_then(OVal::as_u64).unwrap_or(0);
    EconomyCheckResult {
        ok: true,
        snapshot_json,
        summary: format!(
            "OK: economy no-arbitrage matches baseline ({} items, {} shop entries, {} vendorable recipes; shopArb={}, recipeArb={})",
            get("uniqueItems"),
            get("shopEntries"),
            get("fullyVendorableRecipes"),
            get("shopArbitrageAt0Tax"),
            get("recipeArbitrageAt0Tax")
        ),
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn economy_selftest_passes() {
        assert_eq!(run_economy_selftest().unwrap(), 5);
    }

    #[test]
    fn parses_shop_entries_and_materials() {
        let mut entries = Vec::new();
        let mut cheapest = BTreeMap::new();
        parse_shop_body(
            "LIST_42",
            "RawShopEntry { self_id: 17, base_price: Some(12.5) }, RawShopEntry { self_id: 18, base_price: None }",
            &mut entries,
            &mut cheapest,
        );
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].item_id, 17);
        assert_eq!(entries[0].base_price, Some(12.5));
        assert_eq!(entries[1].base_price, None);
        assert_eq!(cheapest.get(&17), Some(&12.5));

        let mats = parse_material_list("[1864(2)],[1865(1)]");
        assert_eq!(mats.len(), 2);
        assert_eq!(mats[0].item_id, 1864);
        assert_eq!(mats[0].count, 2.0);
    }

    #[test]
    fn load_recipes_parses_11_col_csv_and_detects_arbitrage() {
        let dir = crate::c4_checks::create_temp_dir("econ-csv").expect("temp dir");
        let csv_path = dir.join("recipes.csv");
        // Both 11-column rows (no trailing ';') and trailing-';' rows parse success_rate from parts[10].
        let csv = "\
dwarven;cheap_craft;1;9001;1;[100(1)];200;1;[9001(1)],[57(0)];10;100;\n\
common;no_trail;2;9002;1;[100(2)];200;1;[9002(1)],[57(0)];10;50\n\
dwarven;bad_rate;3;9003;1;[100(1)];200;1;[9003(1)],[57(0)];10;NaN;\n";
        std::fs::write(&csv_path, csv).expect("write csv");
        let recipes = load_recipes(&csv_path).expect("load recipes");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(recipes.len(), 2);
        assert_eq!(recipes[0].success_rate, 100.0);
        assert_eq!(recipes[1].success_rate, 50.0);

        let mut prices = HashMap::new();
        prices.insert(100, ItemPriceInfo { price: 10.0, name: "Mat".into() });
        prices.insert(200, ItemPriceInfo { price: 100.0, name: "Prod".into() });
        let mut cheapest = BTreeMap::new();
        cheapest.insert(100, 10.0);
        let res = evaluate_economy(&prices, &[], &cheapest, &recipes, 0.0);
        assert_eq!(res.fully_vendorable_recipes, 2);
        assert_eq!(res.recipe_arbitrage.len(), 2);
        assert_eq!(res.recipe_arbitrage[0].recipe_id, 1);
        assert!((res.recipe_arbitrage[0].profit - 40.0).abs() < 1e-9);
    }
}
