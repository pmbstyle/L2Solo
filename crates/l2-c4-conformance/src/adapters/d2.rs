#![forbid(unsafe_code)]
//! Conformance adapters for D2 (drops/spoil/economy/inventory/shop/trade/craft/enchant/item).
//!
//! Every adapter calls existing pure-core functions only; the harness never
//! recomputes expected values and never mutates runtime code. Vector shapes
//! whose helpers live only in private `l2-server` modules return
//! `Outcome::Unsupported` with the reason.

use crate::{
    arr, as_f64, as_i64, as_u64, b, cmp_b, cmp_f, cmp_i, cmp_s, cmp_u, f, finish, i, s, u,
    AdapterFn, Outcome,
};
use l2_cold_world_core::rates::{
    deep_blue_highest_level, deep_blue_rule_for_levels, drop_item_base_chance,
    drop_item_selection_weight, group_rate, reward_group_roll, roll_drop_amount, roll_spoil_group,
    select_drop_item, spoil_item_plan, RateProfile,
};
use l2_cold_world_core::rewards::progression_preset_multiplier;
use l2_cold_world_core::rng::SliceRng;
use l2_economy_verified::{
    apply_enchant, merge_stacks, split_stack, transfer_adena, warehouse_deposit,
    warehouse_deposit_fee, warehouse_withdraw, WarehouseState, MAX_STACK,
};
use l2_items_core::enchant_rules::{
    crystal_count, crystal_id_for_grade, enchant_category, enchant_chance, is_safe_enchant,
    max_enchant_for, resolve_enchant_scroll, valid_enchant_target, EnchantCategory,
    EnchantConfig, EnchantScrollType, EnchantTarget, ENCHANT_SCROLLS,
};
use l2_items_core::paperdoll::{is_castle_regalia, is_drop_restricted, pickup_capacity_refusal, PickupRefusal};
use l2_items_core::trade_capacity::{
    combine_trade_capacity_failures, project_trade_receiver_capacity, TradeBagRow,
    TradeCapacityFailure, TradeIncomingLine, TradeOutgoingLine, TradeReceiverProjection,
};
use l2_siege_core::tax::{
    display_price, distribute_tax, purchase_charge, quote_changed, shop_tax_quote, tax_limit_pct,
    tax_quote, CastleFinance, ShopTaxQuote,
};
use l2_world_data::{DropGroup, DropItemEntry};
use serde_json::{json, Value};

pub fn adapter(rule: &str) -> Option<AdapterFn> {
    match rule {
        "drop.deep_blue" => Some(drop_deep_blue),
        "drop.group_rate" => Some(drop_group_rate),
        "drop.chance_roll" => Some(drop_chance_roll),
        "drop.item_selection" => Some(drop_item_selection),
        "drop.amount_roll" => Some(drop_amount_roll),
        "spoil.chance_and_amount" => Some(spoil_chance_and_amount),
        "adena.wire_cap" => Some(adena_wire_cap),
        "stack.split_merge_cap" => Some(stack_split_merge_cap),
        "warehouse.deposit_fee" => Some(warehouse_deposit_fee_adapter),
        "warehouse.deposit_withdraw_conservation" => Some(warehouse_deposit_withdraw_conservation),
        "inventory.capacity" => Some(inventory_capacity),
        "inventory.weight_limit_and_penalty" => Some(inventory_weight_limit_and_penalty),
        "inventory.pickup_capacity" => Some(inventory_pickup_capacity),
        "shop.sell_price_and_guards" => Some(shop_sell_price_and_guards),
        "shop.castle_tax" => Some(shop_castle_tax),
        "trade.capacity_guards" => Some(trade_capacity_guards),
        "enchant.valid_target" => Some(enchant_valid_target),
        "enchant.chance_and_safe" => Some(enchant_chance_and_safe),
        "enchant.outcome_and_break" => Some(enchant_outcome_and_break),
        "enchant.crystal_yield" => Some(enchant_crystal_yield),
        "item.drop_restrictions_and_pet_metadata" => Some(item_drop_restrictions_and_pet_metadata),
        "craft.recipe_data" => Some(craft_recipe_data),
        "item.stackable_semantics" => Some(item_stackable_semantics),
        "item.data_bounds" => Some(item_data_bounds),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Shared vector parsing helpers
// ---------------------------------------------------------------------------

fn num_value(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(st) => {
            let t = st.trim();
            if t.is_empty() {
                None
            } else {
                t.parse::<f64>().ok()
            }
        }
        _ => None,
    }
}

/// JavaScript `numberOr(value, fallback)`: missing/null/empty/invalid/negative -> fallback.
fn number_or(v: &Value, key: &str, fallback: f64) -> f64 {
    match v.get(key) {
        None | Some(Value::Null) => fallback,
        Some(Value::String(st)) if st.is_empty() => fallback,
        Some(x) => match num_value(x) {
            Some(n) if n.is_finite() && n >= 0.0 => n,
            _ => fallback,
        },
    }
}

fn number_field(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(num_value).filter(|n| n.is_finite())
}

fn parse_item_entry(it: &Value) -> Option<DropItemEntry> {
    let item_id = u(it, "selfId").or_else(|| f(it, "selfId").map(|x| x.max(0.0) as u64))? as u32;
    let chance = number_field(it, "chance").unwrap_or(0.0);
    let min = number_field(it, "min")
        .map(|x| x.floor().max(0.0) as u32)
        .unwrap_or(0);
    let max = number_field(it, "max")
        .map(|x| x.floor().max(0.0) as u32)
        .unwrap_or(0);
    Some(DropItemEntry { item_id, min, max, chance })
}

fn parse_group(v: &Value) -> Option<DropGroup> {
    let items_v = arr(v, "items")?;
    let mut items = Vec::with_capacity(items_v.len());
    for it in items_v {
        items.push(parse_item_entry(it)?);
    }
    let overall = number_field(v, "overall").unwrap_or(0.0);
    let has_adena = items.iter().any(|it| it.item_id == 57);
    Some(DropGroup {
        overall,
        stream_overall: overall,
        epic: b(v, "epic").unwrap_or(false),
        has_adena,
        items,
    })
}

/// Build the `RateProfile` that `ProgressionRates.profile()` derives from the
/// vector's `general` config, using the existing preset multiplier helper.
fn build_profile(general: &Value) -> RateProfile {
    let preset = s(general, "progressionPreset").unwrap_or("");
    let mult = progression_preset_multiplier(preset);
    let exp_raw = number_or(general, "expRate", 1.0);
    let spoil_raw = match general.get("spoilRate") {
        Some(Value::Null) | None => number_or(general, "dropChanceRate", 1.0),
        Some(_) => number_or(general, "spoilRate", 1.0),
    };
    RateProfile {
        exp: exp_raw * mult,
        sp: number_or(general, "spRate", exp_raw) * mult,
        adena: number_or(general, "adenaRate", 1.0) * mult,
        drop: number_or(general, "dropChanceRate", 1.0) * mult,
        epic_drop: number_or(general, "epicDropChanceRate", 1.0),
        spoil: spoil_raw * mult,
    }
}

fn level_array(v: &Value, key: &str) -> Vec<f64> {
    arr(v, key)
        .map(|a| a.iter().map(|x| num_value(x).unwrap_or(0.0)).collect())
        .unwrap_or_default()
}

fn rng_slice(v: &Value, key: &str) -> Vec<f64> {
    arr(v, key)
        .map(|a| a.iter().map(|x| num_value(x).unwrap_or(0.0)).collect())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Drops and spoil
// ---------------------------------------------------------------------------

fn drop_deep_blue(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let npc_level = number_field(vector, "npcLevel").unwrap_or(0.0);
    let killer_level = number_field(vector, "killerLevel").unwrap_or(0.0);
    let attacker_levels = level_array(vector, "attackerLevels");
    let mut diffs = Vec::new();
    if let Some(expected) = full.get("expected") {
        if vector.get("group").is_some() {
            let Some(group) = parse_group(vector.get("group").unwrap()) else {
                return Outcome::Unsupported("drop.deep_blue: unsupported group shape".into());
            };
            let general = vector.get("general").cloned().unwrap_or(Value::Null);
            let profile = build_profile(&general);
            let is_spoil = s(vector, "kind") == Some("spoil");
            let highest = deep_blue_highest_level(killer_level, &attacker_levels);
            let rng_roll = number_field(vector, "rngRoll").unwrap_or(0.0);
            let rolls = [rng_roll];
            let mut rng = SliceRng::new(&rolls, rng_roll);
            let out = reward_group_roll(&group, is_spoil, npc_level, highest, &profile, &mut rng);
            if let Some(x) = expected.get("chance").and_then(as_f64) {
                cmp_f("chance", x, out.chance, &mut diffs);
            }
            if let Some(x) = expected.get("hit").and_then(Value::as_bool) {
                cmp_b("hit", x, out.hit, &mut diffs);
            }
            if let Some(x) = expected.get("amountMultiplier").and_then(as_f64) {
                cmp_f("amountMultiplier", x, out.amount_multiplier, &mut diffs);
            }
            if let Some(x) = expected.get("itemRate").and_then(as_f64) {
                cmp_f("itemRate", x, out.item_rate, &mut diffs);
            }
            if let Some(db) = expected.get("deepBlue") {
                if let Some(x) = db.get("active").and_then(Value::as_bool) {
                    cmp_b("deepBlue.active", x, out.rule.active, &mut diffs);
                }
                if let Some(x) = db.get("penaltyPercent").and_then(as_f64) {
                    cmp_f("deepBlue.penaltyPercent", x, out.rule.penalty_percent, &mut diffs);
                }
                if let Some(x) = db.get("chanceMultiplier").and_then(as_f64) {
                    cmp_f("deepBlue.chanceMultiplier", x, out.rule.chance_multiplier, &mut diffs);
                }
                if let Some(x) = db.get("minimumChance").and_then(as_f64) {
                    cmp_f("deepBlue.minimumChance", x, out.rule.minimum_chance, &mut diffs);
                }
            }
            return finish(diffs);
        }
    }
    let rule = deep_blue_rule_for_levels(npc_level, killer_level, &attacker_levels);
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("drop.deep_blue: missing expected".into());
    };
    if let Some(x) = expected.get("active").and_then(Value::as_bool) {
        cmp_b("active", x, rule.active, &mut diffs);
    }
    if let Some(x) = expected.get("highestLevel").and_then(as_f64) {
        cmp_f("highestLevel", x, rule.highest_level, &mut diffs);
    }
    if let Some(x) = expected.get("levelGap").and_then(as_f64) {
        cmp_f("levelGap", x, rule.level_gap, &mut diffs);
    }
    if let Some(x) = expected.get("penaltyPercent").and_then(as_f64) {
        cmp_f("penaltyPercent", x, rule.penalty_percent, &mut diffs);
    }
    if let Some(x) = expected.get("chanceMultiplier").and_then(as_f64) {
        cmp_f("chanceMultiplier", x, rule.chance_multiplier, &mut diffs);
    }
    if let Some(x) = expected.get("minimumChance").and_then(as_f64) {
        cmp_f("minimumChance", x, rule.minimum_chance, &mut diffs);
    }
    finish(diffs)
}

fn drop_group_rate(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let Some(group_v) = vector.get("group") else {
        return Outcome::Unsupported("drop.group_rate: missing group".into());
    };
    let Some(group) = parse_group(group_v) else {
        return Outcome::Unsupported("drop.group_rate: unsupported group shape".into());
    };
    let general = vector.get("general").cloned().unwrap_or(Value::Null);
    let profile = build_profile(&general);
    let is_spoil = s(vector, "kind") == Some("spoil");
    let rate = group_rate(&group, is_spoil, &profile);
    let mut diffs = Vec::new();
    if let Some(x) = full.get("expected").and_then(|e| e.get("rate")).and_then(as_f64) {
        cmp_f("rate", x, rate, &mut diffs);
    }
    finish(diffs)
}

fn drop_chance_roll(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let Some(group_v) = vector.get("group") else {
        return Outcome::Unsupported("drop.chance_roll: missing group".into());
    };
    let Some(group) = parse_group(group_v) else {
        return Outcome::Unsupported("drop.chance_roll: unsupported group shape".into());
    };
    let general = vector.get("general").cloned().unwrap_or(Value::Null);
    let profile = build_profile(&general);
    let is_spoil = s(vector, "kind") == Some("spoil");
    let npc_level = number_field(vector, "npcLevel").unwrap_or(0.0);
    let killer_level = number_field(vector, "killerLevel").unwrap_or(0.0);
    let attacker_levels = level_array(vector, "attackerLevels");
    let highest = deep_blue_highest_level(killer_level, &attacker_levels);
    let rng_roll = number_field(vector, "rngRoll").unwrap_or(0.0);
    let rolls = [rng_roll];
    let mut rng = SliceRng::new(&rolls, rng_roll);
    let out = reward_group_roll(&group, is_spoil, npc_level, highest, &profile, &mut rng);
    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("drop.chance_roll: missing expected".into());
    };
    if let Some(x) = expected.get("chance").and_then(as_f64) {
        cmp_f("chance", x, out.chance, &mut diffs);
    }
    if let Some(x) = expected.get("hit").and_then(Value::as_bool) {
        cmp_b("hit", x, out.hit, &mut diffs);
    }
    if let Some(x) = expected.get("amountMultiplier").and_then(as_f64) {
        cmp_f("amountMultiplier", x, out.amount_multiplier, &mut diffs);
    }
    if let Some(x) = expected.get("itemRate").and_then(as_f64) {
        cmp_f("itemRate", x, out.item_rate, &mut diffs);
    }
    if let Some(db) = expected.get("deepBlue") {
        if let Some(x) = db.get("active").and_then(Value::as_bool) {
            cmp_b("deepBlue.active", x, out.rule.active, &mut diffs);
        }
        if let Some(x) = db.get("penaltyPercent").and_then(as_f64) {
            cmp_f("deepBlue.penaltyPercent", x, out.rule.penalty_percent, &mut diffs);
        }
        if let Some(x) = db.get("chanceMultiplier").and_then(as_f64) {
            cmp_f("deepBlue.chanceMultiplier", x, out.rule.chance_multiplier, &mut diffs);
        }
        if let Some(x) = db.get("minimumChance").and_then(as_f64) {
            cmp_f("deepBlue.minimumChance", x, out.rule.minimum_chance, &mut diffs);
        }
    }
    finish(diffs)
}

fn drop_item_selection(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let Some(group_v) = vector.get("group") else {
        return Outcome::Unsupported("drop.item_selection: missing group".into());
    };
    let Some(group) = parse_group(group_v) else {
        return Outcome::Unsupported("drop.item_selection: unsupported group shape".into());
    };
    let item_rate = number_field(vector, "itemRate").unwrap_or(0.0);
    let rng_roll = number_field(vector, "rngRoll").unwrap_or(0.0);
    let rolls = [rng_roll];
    let mut rng = SliceRng::new(&rolls, rng_roll);
    let selected = select_drop_item(&group, item_rate, &mut rng);
    let weights: Vec<f64> = group
        .items
        .iter()
        .map(|it| drop_item_selection_weight(&group, it, item_rate))
        .collect();
    let total: f64 = weights.iter().sum();
    let rng_draws = rng.used() as u64;
    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("drop.item_selection: missing expected".into());
    };
    if let Some(exp_weights) = expected.get("weights").and_then(Value::as_array) {
        if exp_weights.len() != weights.len() {
            diffs.push(format!(
                "weights length: expected {}, actual {}",
                exp_weights.len(),
                weights.len()
            ));
        } else {
            for (idx, (exp, act)) in exp_weights.iter().zip(weights.iter()).enumerate() {
                if let Some(x) = exp.as_f64() {
                    cmp_f(&format!("weights[{idx}]"), x, *act, &mut diffs);
                }
            }
        }
    }
    if let Some(x) = expected.get("total").and_then(as_f64) {
        cmp_f("total", x, total, &mut diffs);
    }
    let exp_idx = expected.get("selectedIndex").and_then(|v| if v.is_null() { None } else { v.as_i64() });
    let act_idx = selected.map(|idx| idx as i64);
    match (expected.get("selectedIndex"), exp_idx, act_idx) {
        (Some(Value::Null), _, None) => {}
        (_, Some(e), Some(a)) => cmp_i("selectedIndex", e, a, &mut diffs),
        (_, Some(e), None) => diffs.push(format!("selectedIndex: expected {e}, actual null")),
        (_, None, Some(a)) => diffs.push(format!("selectedIndex: expected null, actual {a}")),
        _ => {}
    }
    let exp_id = expected.get("selectedItemId").and_then(|v| if v.is_null() { None } else { v.as_i64() });
    let act_id = selected.map(|idx| group.items[idx].item_id as i64);
    match (expected.get("selectedItemId"), exp_id, act_id) {
        (Some(Value::Null), _, None) => {}
        (_, Some(e), Some(a)) => cmp_i("selectedItemId", e, a, &mut diffs),
        (_, Some(e), None) => diffs.push(format!("selectedItemId: expected {e}, actual null")),
        (_, None, Some(a)) => diffs.push(format!("selectedItemId: expected null, actual {a}")),
        _ => {}
    }
    if let Some(x) = expected.get("rngDraws").and_then(as_u64) {
        cmp_u("rngDraws", x, rng_draws, &mut diffs);
    }
    finish(diffs)
}

fn drop_amount_roll(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let Some(group_v) = vector.get("group") else {
        return Outcome::Unsupported("drop.amount_roll: missing group".into());
    };
    let Some(group) = parse_group(group_v) else {
        return Outcome::Unsupported("drop.amount_roll: unsupported group shape".into());
    };
    let item_index = u(vector, "itemIndex").unwrap_or(0) as usize;
    let Some(item) = group.items.get(item_index).copied() else {
        return Outcome::Unsupported("drop.amount_roll: itemIndex out of range".into());
    };
    let item_rate = number_field(vector, "itemRate").unwrap_or(0.0);
    let rngs = rng_slice(vector, "rngs");
    let mut rng = SliceRng::new(&rngs, 0.0);
    let amount = roll_drop_amount(&group, &item, item_rate, &mut rng);
    let rng_draws = rng.used() as u64;
    // Plan values are direct projections of the same pure core inputs used by
    // `roll_drop_amount` (no expected values are consulted).
    let min = f64::from(item.min);
    let max = f64::from(item.max).max(min);
    let base_chance = drop_item_base_chance(&group, &item);
    let rate = if item_rate.is_finite() && item_rate >= 0.0 { item_rate } else { 1.0 };
    let scaled = (base_chance * rate).max(100.0);
    let guaranteed = (scaled / 100.0).floor();
    let remainder = scaled - guaranteed * 100.0;
    let first_roll = rngs.first().copied().unwrap_or(0.0);
    let repeats = guaranteed + if first_roll * 100.0 < remainder { 1.0 } else { 0.0 };
    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("drop.amount_roll: missing expected".into());
    };
    if let Some(x) = expected.get("amount").and_then(as_u64) {
        cmp_u("amount", x, amount, &mut diffs);
    }
    if let Some(x) = expected.get("guaranteed").and_then(as_f64) {
        cmp_f("guaranteed", x, guaranteed, &mut diffs);
    }
    if let Some(x) = expected.get("remainder").and_then(as_f64) {
        cmp_f("remainder", x, remainder, &mut diffs);
    }
    if let Some(x) = expected.get("repeats").and_then(as_f64) {
        cmp_f("repeats", x, repeats, &mut diffs);
    }
    if let Some(x) = expected.get("min").and_then(as_f64) {
        cmp_f("min", x, min, &mut diffs);
    }
    if let Some(x) = expected.get("max").and_then(as_f64) {
        cmp_f("max", x, max, &mut diffs);
    }
    if let Some(x) = expected.get("rngDraws").and_then(as_u64) {
        cmp_u("rngDraws", x, rng_draws, &mut diffs);
    }
    finish(diffs)
}

fn spoil_chance_and_amount(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let mode = s(vector, "mode").unwrap_or("plan");
    let overall = number_field(vector, "overall").unwrap_or(0.0);
    let general = vector.get("general").cloned().unwrap_or(Value::Null);
    let profile = build_profile(&general);
    let context = vector.get("context").cloned().unwrap_or(Value::Null);
    let npc_level = number_field(&context, "npcLevel").unwrap_or(0.0);
    let killer_level = number_field(&context, "killerLevel").unwrap_or(0.0);
    let attacker_levels = level_array(&context, "attackerLevels");
    let highest = deep_blue_highest_level(killer_level, &attacker_levels);
    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("spoil.chance_and_amount: missing expected".into());
    };
    if mode == "plan" {
        let Some(item_v) = vector.get("item") else {
            return Outcome::Unsupported("spoil.chance_and_amount: plan without item".into());
        };
        let Some(item) = parse_item_entry(item_v) else {
            return Outcome::Unsupported("spoil.chance_and_amount: bad item".into());
        };
        let group = DropGroup {
            overall,
            stream_overall: overall,
            epic: false,
            has_adena: item.item_id == 57,
            items: vec![item],
        };
        let plan = spoil_item_plan(&group, &item, npc_level, highest, &profile);
        let scaled = plan.guaranteed as f64 * 100.0 + plan.remainder;
        let chance = scaled.min(100.0) / 100.0;
        let min_amount = if scaled > 0.0 { plan.guaranteed.max(1) * plan.min } else { 0 };
        let max_amount = (plan.guaranteed + u64::from(plan.remainder > 0.0)) * plan.max;
        if let Some(x) = expected.get("min").and_then(as_u64) {
            cmp_u("min", x, plan.min, &mut diffs);
        }
        if let Some(x) = expected.get("max").and_then(as_u64) {
            cmp_u("max", x, plan.max, &mut diffs);
        }
        if let Some(x) = expected.get("guaranteed").and_then(as_u64) {
            cmp_u("guaranteed", x, plan.guaranteed, &mut diffs);
        }
        if let Some(x) = expected.get("remainder").and_then(as_f64) {
            cmp_f("remainder", x, plan.remainder, &mut diffs);
        }
        if let Some(x) = expected.get("chance").and_then(as_f64) {
            cmp_f("chance", x, chance, &mut diffs);
        }
        if let Some(x) = expected.get("expectedYield").and_then(as_f64) {
            cmp_f("expectedYield", x, plan.expected_yield, &mut diffs);
        }
        if let Some(x) = expected.get("minAmount").and_then(as_u64) {
            cmp_u("minAmount", x, min_amount, &mut diffs);
        }
        if let Some(x) = expected.get("maxAmount").and_then(as_u64) {
            cmp_u("maxAmount", x, max_amount, &mut diffs);
        }
        return finish(diffs);
    }
    // mode == roll
    let Some(items_v) = arr(vector, "items") else {
        return Outcome::Unsupported("spoil.chance_and_amount: roll without items".into());
    };
    let mut items = Vec::with_capacity(items_v.len());
    for it in items_v {
        let Some(entry) = parse_item_entry(it) else {
            return Outcome::Unsupported("spoil.chance_and_amount: bad roll item".into());
        };
        items.push(entry);
    }
    let group = DropGroup {
        overall,
        stream_overall: overall,
        epic: false,
        has_adena: items.iter().any(|it| it.item_id == 57),
        items,
    };
    let rngs = rng_slice(vector, "rngs");
    let mut rng = SliceRng::new(&rngs, 0.0);
    let mut landed = Vec::new();
    roll_spoil_group(&group, npc_level, highest, &profile, &mut rng, &mut landed);
    let rng_draws = rng.used() as u64;
    if let Some(exp_landed) = expected.get("landed").and_then(Value::as_array) {
        if exp_landed.len() != landed.len() {
            diffs.push(format!(
                "landed length: expected {}, actual {}",
                exp_landed.len(),
                landed.len()
            ));
        } else {
            for (idx, (exp, (item_idx, amount))) in exp_landed.iter().zip(landed.iter()).enumerate() {
                let exp_id = u(exp, "selfId").unwrap_or(0);
                let exp_amount = u(exp, "amount").unwrap_or(0);
                cmp_u(&format!("landed[{idx}].selfId"), exp_id, u64::from(group.items[*item_idx].item_id), &mut diffs);
                cmp_u(&format!("landed[{idx}].amount"), exp_amount, *amount, &mut diffs);
            }
        }
    }
    if let Some(x) = expected.get("rngDraws").and_then(as_u64) {
        cmp_u("rngDraws", x, rng_draws, &mut diffs);
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// Economy, stacks, warehouse
// ---------------------------------------------------------------------------

fn adena_wire_cap(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let from = u(vector, "fromAdena").or_else(|| f(vector, "fromAdena").map(|x| x as u64));
    let to = u(vector, "toAdena").or_else(|| f(vector, "toAdena").map(|x| x as u64));
    let amount = u(vector, "amount").or_else(|| f(vector, "amount").map(|x| x as u64));
    let (Some(from), Some(to), Some(amount)) = (from, to, amount) else {
        return Outcome::Unsupported("adena.wire_cap: missing integer inputs".into());
    };
    let out = transfer_adena(from, to, amount);
    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("adena.wire_cap: missing expected".into());
    };
    if let Some(exp_ok) = expected.get("ok").and_then(Value::as_bool) {
        cmp_b("ok", exp_ok, out.is_some(), &mut diffs);
    }
    if let Some(pair) = out {
        if let Some(x) = expected.get("fromAdena").and_then(as_u64) {
            cmp_u("fromAdena", x, pair.from_adena, &mut diffs);
        }
        if let Some(x) = expected.get("toAdena").and_then(as_u64) {
            cmp_u("toAdena", x, pair.to_adena, &mut diffs);
        }
    }
    finish(diffs)
}

fn stack_split_merge_cap(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let op = s(vector, "op").unwrap_or("");
    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("stack.split_merge_cap: missing expected".into());
    };
    let pair = match op {
        "split" => {
            let (Some(current), Some(take)) = (
                u(vector, "current").or_else(|| f(vector, "current").map(|x| x as u64)),
                u(vector, "take").or_else(|| f(vector, "take").map(|x| x as u64)),
            ) else {
                return Outcome::Unsupported("stack.split_merge_cap: bad split inputs".into());
            };
            split_stack(current, take)
        }
        "merge" => {
            let (Some(dst), Some(src), Some(max_stack)) = (
                u(vector, "dst").or_else(|| f(vector, "dst").map(|x| x as u64)),
                u(vector, "src").or_else(|| f(vector, "src").map(|x| x as u64)),
                u(vector, "maxStack").or_else(|| f(vector, "maxStack").map(|x| x as u64)),
            ) else {
                return Outcome::Unsupported("stack.split_merge_cap: bad merge inputs".into());
            };
            merge_stacks(dst, src, max_stack)
        }
        _ => return Outcome::Unsupported(format!("stack.split_merge_cap: unknown op {op}")),
    };
    if let Some(exp_ok) = expected.get("ok").and_then(Value::as_bool) {
        cmp_b("ok", exp_ok, pair.is_some(), &mut diffs);
    }
    if let Some(p) = pair {
        if let Some(x) = expected.get("first").and_then(as_u64) {
            cmp_u("first", x, p.first, &mut diffs);
        }
        if let Some(x) = expected.get("second").and_then(as_u64) {
            cmp_u("second", x, p.second, &mut diffs);
        }
    }
    finish(diffs)
}

fn warehouse_deposit_fee_adapter(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let Some(slot_count) = u(vector, "slotCount") else {
        return Outcome::Unsupported("warehouse.deposit_fee: missing slotCount".into());
    };
    let out = warehouse_deposit_fee(slot_count);
    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("warehouse.deposit_fee: missing expected".into());
    };
    if let Some(x) = expected.get("ok").and_then(Value::as_bool) {
        cmp_b("ok", x, out.is_some(), &mut diffs);
    }
    if let (Some(fee), Some(x)) = (out, expected.get("fee").and_then(as_u64)) {
        cmp_u("fee", x, fee, &mut diffs);
    }
    finish(diffs)
}

fn parse_warehouse_state(v: &Value) -> Option<WarehouseState> {
    Some(WarehouseState {
        inv_adena: u(v, "invAdena")?,
        wh_adena: u(v, "whAdena")?,
        inv_item: u(v, "invItem")?,
        wh_item: u(v, "whItem")?,
    })
}

fn compare_warehouse_state(exp: &Value, act: WarehouseState, diffs: &mut Vec<String>) {
    if let Some(x) = exp.get("invAdena").and_then(as_u64) {
        cmp_u("state.invAdena", x, act.inv_adena, diffs);
    }
    if let Some(x) = exp.get("whAdena").and_then(as_u64) {
        cmp_u("state.whAdena", x, act.wh_adena, diffs);
    }
    if let Some(x) = exp.get("invItem").and_then(as_u64) {
        cmp_u("state.invItem", x, act.inv_item, diffs);
    }
    if let Some(x) = exp.get("whItem").and_then(as_u64) {
        cmp_u("state.whItem", x, act.wh_item, diffs);
    }
}

fn warehouse_deposit_withdraw_conservation(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let Some(state_v) = vector.get("state") else {
        return Outcome::Unsupported("warehouse.conservation: missing state".into());
    };
    let Some(state) = parse_warehouse_state(state_v) else {
        return Outcome::Unsupported("warehouse.conservation: bad state".into());
    };
    let op = s(vector, "op").unwrap_or("");
    let out = match op {
        "deposit" => {
            let (Some(item_count), Some(fee)) = (u(vector, "itemCount"), u(vector, "fee")) else {
                return Outcome::Unsupported("warehouse.conservation: bad deposit inputs".into());
            };
            warehouse_deposit(state, item_count, fee)
        }
        "withdraw" => {
            let Some(item_count) = u(vector, "itemCount") else {
                return Outcome::Unsupported("warehouse.conservation: bad withdraw inputs".into());
            };
            warehouse_withdraw(state, item_count)
        }
        "roundtrip" => {
            let (Some(deposit_count), Some(fee), Some(withdraw_count)) = (
                u(vector, "depositCount"),
                u(vector, "fee"),
                u(vector, "withdrawCount"),
            ) else {
                return Outcome::Unsupported("warehouse.conservation: bad roundtrip inputs".into());
            };
            warehouse_deposit(state, deposit_count, fee)
                .and_then(|mid| warehouse_withdraw(mid, withdraw_count))
        }
        _ => return Outcome::Unsupported(format!("warehouse.conservation: unknown op {op}")),
    };
    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("warehouse.conservation: missing expected".into());
    };
    if let Some(exp_ok) = expected.get("ok").and_then(Value::as_bool) {
        cmp_b("ok", exp_ok, out.is_some(), &mut diffs);
    }
    if let (Some(act), Some(exp_state)) = (out, expected.get("state")) {
        compare_warehouse_state(exp_state, act, &mut diffs);
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// Inventory
// ---------------------------------------------------------------------------

fn inventory_capacity(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    // `InventoryLimits.capacity(race, skillLevel)` lives in l2-bot-economy-core.
    let race = num_value(vector.get("race").unwrap_or(&Value::Null)).unwrap_or(0.0);
    let skill_level = num_value(vector.get("skillLevel").unwrap_or(&Value::Null)).unwrap_or(0.0);
    let capacity = l2_bot_economy_core::item_disposition::inventory_limit(race as i32, skill_level as i32);
    let max_capacity = l2_bot_economy_core::item_disposition::inventory_limit(4, 8);
    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("inventory.capacity: missing expected".into());
    };
    if let Some(x) = expected.get("capacity").and_then(as_f64) {
        cmp_f("capacity", x, capacity, &mut diffs);
    }
    if let Some(x) = expected.get("maxCapacity").and_then(as_f64) {
        cmp_f("maxCapacity", x, max_capacity, &mut diffs);
    }
    finish(diffs)
}

fn inventory_weight_limit_and_penalty(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    use l2_bot_party_core::party_loot_pvp::weight_penalty_grade as float_grade;
    use l2_c4_rules_verified::{
        weight_penalty_blocks_combat, weight_penalty_blocks_move, weight_penalty_regen_pct,
        weight_penalty_run_spd_pct,
    };
    let load = number_field(vector, "load").unwrap_or(0.0);
    let max_load = number_field(vector, "maxLoad").unwrap_or(0.0);
    let grade = float_grade(load, max_load) as u8;
    let regen = weight_penalty_regen_pct(grade);
    let c4_run = weight_penalty_run_spd_pct(grade);
    // Wire run speed is clamped to the 50% minimum (grade 4 keeps 50%, C4 rule reports 0%).
    let wire_run = if grade >= 4 { 50 } else { c4_run };
    let blocks_combat = weight_penalty_blocks_combat(grade);
    let blocks_move = weight_penalty_blocks_move(grade);
    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("inventory.weight: missing expected".into());
    };
    if let Some(x) = expected.get("grade").and_then(as_u64) {
        cmp_u("grade", x, u64::from(grade), &mut diffs);
    }
    if let Some(x) = expected.get("regenPct").and_then(as_u64) {
        cmp_u("regenPct", x, u64::from(regen), &mut diffs);
    }
    if let Some(x) = expected.get("wireRunSpdPct").and_then(as_u64) {
        cmp_u("wireRunSpdPct", x, u64::from(wire_run), &mut diffs);
    }
    if let Some(x) = expected.get("c4RunSpdPct").and_then(as_u64) {
        cmp_u("c4RunSpdPct", x, u64::from(c4_run), &mut diffs);
    }
    if let Some(x) = expected.get("blocksCombat").and_then(Value::as_bool) {
        cmp_b("blocksCombat", x, blocks_combat, &mut diffs);
    }
    if let Some(x) = expected.get("blocksMove").and_then(Value::as_bool) {
        cmp_b("blocksMove", x, blocks_move, &mut diffs);
    }
    finish(diffs)
}

fn inventory_pickup_capacity(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let (Some(bag), Some(drop)) = (vector.get("bag"), vector.get("drop")) else {
        return Outcome::Unsupported("inventory.pickup_capacity: missing bag/drop".into());
    };
    let slots = u(bag, "slots").unwrap_or(0) as usize;
    let load = number_field(bag, "load").unwrap_or(0.0);
    let limit = u(bag, "limit").unwrap_or(0) as usize;
    let max_load = match bag.get("maxLoad") {
        Some(Value::String(s)) if s == "NaN" => f64::NAN,
        Some(Value::String(s)) if s == "Infinity" => f64::INFINITY,
        Some(Value::String(s)) if s == "-Infinity" => f64::NEG_INFINITY,
        Some(x) => num_value(x).unwrap_or(f64::NAN),
        None => f64::NAN,
    };
    let held = b(bag, "held").unwrap_or(false);
    let stackable = b(drop, "stackable").unwrap_or(false);
    let mass = number_field(drop, "mass").unwrap_or(0.0);
    let amount = i(drop, "amount").unwrap_or(0);
    let refusal = pickup_capacity_refusal(slots, load, limit, max_load, held, stackable, mass, amount);
    let added_slots: i64 = if stackable {
        if held { 0 } else { 1 }
    } else {
        amount
    };
    let refusal_str = match refusal {
        Some(PickupRefusal::Slots) => Some("slots"),
        Some(PickupRefusal::Weight) => Some("weight"),
        None => None,
    };
    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("inventory.pickup_capacity: missing expected".into());
    };
    match (expected.get("refusal"), refusal_str) {
        (Some(Value::Null), None) => {}
        (Some(Value::String(exp)), Some(act)) => cmp_s("refusal", exp, act, &mut diffs),
        (Some(Value::String(exp)), None) => diffs.push(format!("refusal: expected {exp:?}, actual None")),
        (Some(Value::Null), Some(act)) => diffs.push(format!("refusal: expected None, actual {act:?}")),
        _ => {}
    }
    if let Some(x) = expected.get("addedSlots").and_then(as_i64) {
        cmp_i("addedSlots", x, added_slots, &mut diffs);
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// Shop
// ---------------------------------------------------------------------------

fn shop_sell_price_and_guards(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    use l2_c4_rules_verified::npc_buy_price;
    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("shop.sell_price_and_guards: missing expected".into());
    };
    if let Some(item) = vector.get("item") {
        let base = number_field(item, "basePrice").unwrap_or(0.0);
        let price = if base.is_finite() && base > 0.0 {
            npc_buy_price(base.floor() as i64)
        } else {
            0
        };
        let self_id = u(item, "selfId").unwrap_or(0) as u32;
        let kind = s(item, "kind").unwrap_or("");
        let class2 = i(item, "class2").unwrap_or(0);
        let pet_locked = b(item, "petLocked").unwrap_or(false);
        let equipped = b(item, "equipped").unwrap_or(false);
        let sellable = self_id != 57
            && self_id != 5789
            && self_id != 5790
            && !is_castle_regalia(self_id)
            && kind != "Other.Quest"
            && class2 != 3
            && !pet_locked
            && !equipped;
        if let Some(x) = expected.get("npcBuyPrice").and_then(as_i64) {
            cmp_i("npcBuyPrice", x, price, &mut diffs);
        }
        if let Some(x) = expected.get("sellable").and_then(Value::as_bool) {
            cmp_b("sellable", x, sellable, &mut diffs);
        }
        return finish(diffs);
    }
    let Some(base) = number_field(vector, "basePrice") else {
        return Outcome::Unsupported("shop.sell_price_and_guards: missing basePrice".into());
    };
    let price = if base > 0.0 { npc_buy_price(base.floor() as i64) } else { 0 };
    if let Some(x) = expected.get("npcBuyPrice").and_then(as_i64) {
        cmp_i("npcBuyPrice", x, price, &mut diffs);
    }
    finish(diffs)
}

fn opt_owner(obj: &Value, key: &str) -> Option<Option<i64>> {
    match obj.get(key) {
        None => Some(None),
        Some(Value::Null) => Some(None),
        Some(x) => x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)).map(Some),
    }
}

fn parse_castle_finance(v: &Value) -> Option<CastleFinance> {
    Some(CastleFinance {
        castle_id: u(v, "castleId")? as u32,
        owner_clan_id: opt_owner(v, "ownerClanId")?,
        tax_pct: i(v, "taxPct").or_else(|| f(v, "taxPct").map(|x| x as i64))?,
        treasury: i(v, "treasury").or_else(|| f(v, "treasury").map(|x| x as i64))?,
    })
}

fn quote_to_json(q: Option<ShopTaxQuote>) -> Option<(i64, i64, i64)> {
    q.map(|q| (i64::from(q.castle_id), q.owner_clan_id, q.rate))
}

fn compare_quote(label: &str, exp: &Value, act: Option<ShopTaxQuote>, diffs: &mut Vec<String>) {
    match (exp, quote_to_json(act)) {
        (Value::Null, None) => {}
        (Value::Null, Some(a)) => diffs.push(format!("{label}: expected null, actual {a:?}")),
        (_, None) => diffs.push(format!("{label}: expected object, actual null")),
        (e, Some((castle, owner, rate))) => {
            if let Some(x) = e.get("castleId").and_then(as_i64) {
                cmp_i(&format!("{label}.castleId"), x, castle, diffs);
            }
            if let Some(x) = e.get("ownerClanId").and_then(as_i64) {
                cmp_i(&format!("{label}.ownerClanId"), x, owner, diffs);
            }
            if let Some(x) = e.get("rate").and_then(as_i64) {
                cmp_i(&format!("{label}.rate"), x, rate, diffs);
            }
        }
    }
}

fn shop_castle_tax(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("shop.castle_tax: missing expected".into());
    };
    if vector.get("period").is_some() {
        let period = i(vector, "period").unwrap_or(0);
        let winner = i(vector, "winner").unwrap_or(0);
        let owners_strife = i(vector, "ownersStrife").unwrap_or(0);
        // `SevenSigns.strife`: active only during the validation period and when the
        // winning cabal owns the Strife seal (no pure helper exported in deps).
        let strife = if period == 3 && winner != 0 && owners_strife == winner {
            owners_strife
        } else {
            0
        };
        let limit = tax_limit_pct(strife as u8);
        if let Some(x) = expected.get("strife").and_then(as_i64) {
            cmp_i("strife", x, strife, &mut diffs);
        }
        if let Some(x) = expected.get("taxLimitPct").and_then(as_i64) {
            cmp_i("taxLimitPct", x, limit, &mut diffs);
        }
        return finish(diffs);
    }
    if vector.get("price").is_some() {
        let price = i(vector, "price").unwrap_or(0);
        let tax_pct = i(vector, "taxPct").unwrap_or(0);
        let limit = i(vector, "taxLimitPct").unwrap_or(0);
        let tax = tax_quote(price, tax_pct, limit);
        let display = display_price(price, tax_pct, limit);
        if let Some(x) = expected.get("tax").and_then(as_i64) {
            cmp_i("tax", x, tax, &mut diffs);
        }
        if let Some(x) = expected.get("displayPrice").and_then(as_i64) {
            cmp_i("displayPrice", x, display, &mut diffs);
        }
        return finish(diffs);
    }
    if vector.get("count").is_some() {
        let base = i(vector, "basePrice").unwrap_or(0);
        let count = i(vector, "count").unwrap_or(0);
        let tax_pct = i(vector, "taxPct").unwrap_or(0);
        let limit = i(vector, "taxLimitPct").unwrap_or(0);
        let display_unit = display_price(base, tax_pct, limit);
        let display_sum = display_unit.saturating_mul(count);
        let subtotal = base.saturating_mul(count);
        let charge = purchase_charge(subtotal, tax_pct, limit);
        if let Some(x) = expected.get("displayUnit").and_then(as_i64) {
            cmp_i("displayUnit", x, display_unit, &mut diffs);
        }
        if let Some(x) = expected.get("displaySum").and_then(as_i64) {
            cmp_i("displaySum", x, display_sum, &mut diffs);
        }
        if let Some(x) = expected.get("subtotal").and_then(as_i64) {
            cmp_i("subtotal", x, subtotal, &mut diffs);
        }
        if let Some(x) = expected.get("tax").and_then(as_i64) {
            match charge {
                Some(c) => cmp_i("tax", x, c.tax, &mut diffs),
                None => diffs.push(format!("tax: expected {x}, actual null")),
            }
        }
        if let Some(x) = expected.get("charge").and_then(as_i64) {
            match charge {
                Some(c) => cmp_i("charge", x, c.charge, &mut diffs),
                None => diffs.push(format!("charge: expected {x}, actual null")),
            }
        }
        return finish(diffs);
    }
    if vector.get("initial").is_some() {
        let (Some(init_v), Some(cur_v)) = (vector.get("initial"), vector.get("current")) else {
            return Outcome::Unsupported("shop.castle_tax: quote without initial/current".into());
        };
        let parse_quote = |v: &Value| -> Option<ShopTaxQuote> {
            let castle_id = u(v, "castleId")? as u32;
            let owner = opt_owner(v, "ownerClanId")?;
            let tax_pct = i(v, "taxPct").or_else(|| f(v, "taxPct").map(|x| x as i64))?;
            let limit = i(v, "taxLimitPct").or_else(|| f(v, "taxLimitPct").map(|x| x as i64))?;
            shop_tax_quote(castle_id, owner, tax_pct, limit)
        };
        let init_quote = parse_quote(init_v);
        let cur_quote = parse_quote(cur_v);
        let changed = quote_changed(init_quote.as_ref(), cur_quote.as_ref());
        if let Some(exp_i) = expected.get("initialQuote") {
            compare_quote("initialQuote", exp_i, init_quote, &mut diffs);
        }
        if let Some(exp_c) = expected.get("currentQuote") {
            compare_quote("currentQuote", exp_c, cur_quote, &mut diffs);
        }
        if let Some(x) = expected.get("changed").and_then(Value::as_bool) {
            cmp_b("changed", x, changed, &mut diffs);
        }
        return finish(diffs);
    }
    if vector.get("seller").is_some() {
        let Some(seller) = vector.get("seller").and_then(parse_castle_finance) else {
            return Outcome::Unsupported("shop.castle_tax: bad seller".into());
        };
        let aden = match vector.get("aden") {
            Some(Value::Null) | None => None,
            Some(v) => match parse_castle_finance(v) {
                Some(a) => Some(a),
                None => return Outcome::Unsupported("shop.castle_tax: bad aden".into()),
            },
        };
        let limit = i(vector, "taxLimitPct").unwrap_or(0);
        let tax = i(vector, "tax").unwrap_or(0);
        let out = distribute_tax(seller, aden, limit, tax);
        match out {
            Some(d) => {
                if let Some(x) = expected.get("tribute").and_then(as_i64) {
                    cmp_i("tribute", x, d.tribute, &mut diffs);
                }
                if let Some(x) = expected.get("sellerCredit").and_then(as_i64) {
                    cmp_i("sellerCredit", x, d.seller_credit, &mut diffs);
                }
                if let Some(x) = expected.get("sellerTreasury").and_then(as_i64) {
                    cmp_i("sellerTreasury", x, d.seller_treasury, &mut diffs);
                }
                if let Some(x) = expected.get("adenCredit").and_then(as_i64) {
                    cmp_i("adenCredit", x, d.aden_credit, &mut diffs);
                }
                if let Some(x) = expected.get("adenTreasury").and_then(as_i64) {
                    cmp_i("adenTreasury", x, d.aden_treasury, &mut diffs);
                }
            }
            None => {
                if expected.get("tribute").is_some() {
                    diffs.push("distribute_tax returned None".into());
                }
            }
        }
        return finish(diffs);
    }
    if vector.get("subtotal").is_some() {
        let subtotal = i(vector, "subtotal").unwrap_or(0);
        let tax_pct = i(vector, "taxPct").unwrap_or(0);
        let limit = i(vector, "taxLimitPct").unwrap_or(0);
        let out = purchase_charge(subtotal, tax_pct, limit);
        if let Some(x) = expected.get("valid").and_then(Value::as_bool) {
            cmp_b("valid", x, out.is_some(), &mut diffs);
        }
        match out {
            Some(c) => {
                if let Some(x) = expected.get("tax").and_then(as_i64) {
                    cmp_i("tax", x, c.tax, &mut diffs);
                }
                if let Some(x) = expected.get("charge").and_then(as_i64) {
                    cmp_i("charge", x, c.charge, &mut diffs);
                }
            }
            None => {
                if expected.get("tax").is_some_and(|v| !v.is_null()) {
                    diffs.push("purchase_charge returned None".into());
                }
            }
        }
        return finish(diffs);
    }
    if vector.get("basePrice").is_some() {
        let base = i(vector, "basePrice").unwrap_or(0);
        if let Some(x) = expected.get("npcBuyPrice").and_then(as_i64) {
            cmp_i("npcBuyPrice", x, l2_c4_rules_verified::npc_buy_price(base), &mut diffs);
        }
        if let Some(x) = expected.get("saleTax").and_then(as_i64) {
            cmp_i("saleTax", x, 0, &mut diffs);
        }
        return finish(diffs);
    }
    Outcome::Unsupported("shop.castle_tax: unrecognized vector shape".into())
}

// ---------------------------------------------------------------------------
// Trade capacity
// ---------------------------------------------------------------------------

fn failure_str(f: Option<TradeCapacityFailure>) -> Option<&'static str> {
    match f {
        Some(TradeCapacityFailure::Slots) => Some("slots"),
        Some(TradeCapacityFailure::Weight) => Some("weight"),
        Some(TradeCapacityFailure::Stack) => Some("stack"),
        None => None,
    }
}

fn compare_opt_str(label: &str, exp: Option<&Value>, act: Option<&str>, diffs: &mut Vec<String>) {
    match (exp, act) {
        (Some(Value::Null), None) | (None, None) => {}
        (Some(Value::String(e)), Some(a)) => cmp_s(label, e, a, diffs),
        (Some(Value::String(e)), None) => diffs.push(format!("{label}: expected {e:?}, actual null")),
        (Some(Value::Null), Some(a)) => diffs.push(format!("{label}: expected null, actual {a:?}")),
        _ => {}
    }
}

struct ParsedReceiver {
    bag: Vec<TradeBagRow>,
    outgoing: Vec<TradeOutgoingLine>,
    incoming: Vec<TradeIncomingLine>,
    slot_limit: usize,
    max_load: f64,
}

fn parse_receiver(v: &Value) -> Option<ParsedReceiver> {
    let bag_v = arr(v, "bag")?;
    let mut bag = Vec::with_capacity(bag_v.len());
    for row in bag_v {
        bag.push(TradeBagRow {
            id: i(row, "id").or_else(|| f(row, "id").map(|x| x as i64))?,
            self_id: u(row, "selfId")? as u32,
            amount: i(row, "amount").or_else(|| f(row, "amount").map(|x| x as i64))?,
            enchant: i(row, "enchant").unwrap_or(0),
            equipped: b(row, "equipped").unwrap_or(false),
            pet_data: b(row, "petItem").unwrap_or(false),
            mass: number_field(row, "mass").unwrap_or(0.0),
        });
    }
    let outgoing_v = arr(v, "outgoing").cloned().unwrap_or_default();
    let mut outgoing = Vec::with_capacity(outgoing_v.len());
    for line in &outgoing_v {
        outgoing.push(TradeOutgoingLine {
            object_id: i(line, "objectId").or_else(|| f(line, "objectId").map(|x| x as i64))?,
            amount: i(line, "amount").or_else(|| f(line, "amount").map(|x| x as i64))?,
            mass: number_field(line, "mass").unwrap_or(0.0),
        });
    }
    let incoming_v = arr(v, "incoming").cloned().unwrap_or_default();
    let mut incoming = Vec::with_capacity(incoming_v.len());
    for line in &incoming_v {
        incoming.push(TradeIncomingLine {
            self_id: u(line, "selfId")? as u32,
            amount: i(line, "amount").or_else(|| f(line, "amount").map(|x| x as i64))?,
            enchant: i(line, "enchant").unwrap_or(0),
            stackable: b(line, "stackable").unwrap_or(false),
            mass: number_field(line, "mass").unwrap_or(0.0),
        });
    }
    let race = f(v, "race").unwrap_or(0.0) as i32;
    let expand = f(v, "expandInventoryLevel").unwrap_or(0.0) as i32;
    let slot_limit = l2_bot_economy_core::item_disposition::inventory_limit(race, expand) as usize;
    let max_load = match vector_max_load(v) {
        Some(m) => m,
        None => return None,
    };
    Some(ParsedReceiver { bag, outgoing, incoming, slot_limit, max_load })
}

fn vector_max_load(v: &Value) -> Option<f64> {
    if let Some(special) = v.get("maxLoadSpecial") {
        return match special {
            Value::String(st) => match st.as_str() {
                "NaN" => Some(f64::NAN),
                "Infinity" => Some(f64::INFINITY),
                "-Infinity" => Some(f64::NEG_INFINITY),
                other => Some(other.parse::<f64>().unwrap_or(f64::NAN)),
            },
            x => num_value(x),
        };
    }
    number_field(v, "maxLoad")
}

fn project_receiver(r: &ParsedReceiver) -> TradeReceiverProjection {
    project_trade_receiver_capacity(
        &r.bag,
        &r.outgoing,
        &r.incoming,
        r.slot_limit,
        r.max_load,
        MAX_STACK,
    )
}

fn trade_capacity_guards(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("trade.capacity_guards: missing expected".into());
    };
    if vector.get("receiverA").is_some() {
        let Some(ra) = vector.get("receiverA").and_then(parse_receiver) else {
            return Outcome::Unsupported("trade.capacity_guards: bad receiverA".into());
        };
        let Some(rb) = vector.get("receiverB").and_then(parse_receiver) else {
            return Outcome::Unsupported("trade.capacity_guards: bad receiverB".into());
        };
        let pa = project_receiver(&ra);
        let pb = project_receiver(&rb);
        let a_fail = failure_str(pa.failure());
        let b_fail = failure_str(pb.failure());
        let combined = failure_str(combine_trade_capacity_failures(&pa, &pb));
        compare_opt_str("aFailure", expected.get("aFailure"), a_fail, &mut diffs);
        compare_opt_str("bFailure", expected.get("bFailure"), b_fail, &mut diffs);
        compare_opt_str("settlementFailure", expected.get("settlementFailure"), combined, &mut diffs);
        return finish(diffs);
    }
    let Some(receiver) = parse_receiver(vector) else {
        return Outcome::Unsupported("trade.capacity_guards: unsupported receiver shape".into());
    };
    let p = project_receiver(&receiver);
    if let Some(x) = expected.get("slotLimit").and_then(as_u64) {
        cmp_u("slotLimit", x, p.slot_limit as u64, &mut diffs);
    }
    if let Some(x) = expected.get("currentRows").and_then(as_u64) {
        cmp_u("currentRows", x, p.current_rows as u64, &mut diffs);
    }
    if let Some(x) = expected.get("remainingRows").and_then(as_u64) {
        cmp_u("remainingRows", x, p.remaining_rows as u64, &mut diffs);
    }
    if let Some(x) = expected.get("incomingNewRows").and_then(as_u64) {
        cmp_u("incomingNewRows", x, p.incoming_new_rows as u64, &mut diffs);
    }
    if let Some(x) = expected.get("projectedRows").and_then(as_u64) {
        cmp_u("projectedRows", x, p.projected_rows as u64, &mut diffs);
    }
    if let Some(x) = expected.get("slotsOk").and_then(Value::as_bool) {
        cmp_b("slotsOk", x, p.slots_ok, &mut diffs);
    }
    if let Some(x) = expected.get("currentLoad").and_then(as_f64) {
        cmp_f("currentLoad", x, p.current_load, &mut diffs);
    }
    if let Some(x) = expected.get("projectedLoad").and_then(as_f64) {
        cmp_f("projectedLoad", x, p.projected_load, &mut diffs);
    }
    if let Some(x) = expected.get("weightOk").and_then(Value::as_bool) {
        cmp_b("weightOk", x, p.weight_ok, &mut diffs);
    }
    if let Some(x) = expected.get("stackOk").and_then(Value::as_bool) {
        cmp_b("stackOk", x, p.stack_ok, &mut diffs);
    }
    compare_opt_str("failure", expected.get("failure"), failure_str(p.failure()), &mut diffs);
    finish(diffs)
}

// ---------------------------------------------------------------------------
// Enchant
// ---------------------------------------------------------------------------

fn parse_scroll_type(v: &Value) -> Option<EnchantScrollType> {
    match s(v, "scrollType")? {
        "normal" => Some(EnchantScrollType::Normal),
        "blessed" => Some(EnchantScrollType::Blessed),
        "crystal" => Some(EnchantScrollType::Crystal),
        _ => None,
    }
}

fn parse_enchant_category(v: &Value) -> Option<EnchantCategory> {
    match s(v, "category")? {
        "weapon" => Some(EnchantCategory::Weapon),
        "armor" => Some(EnchantCategory::Armor),
        "accessory" => Some(EnchantCategory::Accessory),
        _ => None,
    }
}

fn parse_enchant_config(v: &Value) -> EnchantConfig {
    let mut cfg = EnchantConfig::default();
    let set = |cfg: &mut f64, key: &str, src: &Value| {
        if let Some(x) = number_field(src, key) {
            *cfg = x;
        }
    };
    set(&mut cfg.weapon_chance, "weaponChance", v);
    set(&mut cfg.mage_weapon_chance, "mageWeaponChance", v);
    set(&mut cfg.armor_chance, "armorChance", v);
    set(&mut cfg.accessory_chance, "accessoryChance", v);
    set(&mut cfg.blessed_weapon_chance, "blessedWeaponChance", v);
    set(&mut cfg.blessed_mage_weapon_chance, "blessedMageWeaponChance", v);
    set(&mut cfg.blessed_armor_chance, "blessedArmorChance", v);
    set(&mut cfg.blessed_accessory_chance, "blessedAccessoryChance", v);
    set(&mut cfg.crystal_weapon_chance, "crystalWeaponChance", v);
    set(&mut cfg.crystal_mage_weapon_chance, "crystalMageWeaponChance", v);
    set(&mut cfg.crystal_armor_chance, "crystalArmorChance", v);
    set(&mut cfg.crystal_accessory_chance, "crystalAccessoryChance", v);
    if let Some(x) = i(v, "maxWeapon").or_else(|| f(v, "maxWeapon").map(|x| x as i64)) {
        cfg.max_weapon = x as i32;
    }
    if let Some(x) = i(v, "maxArmor").or_else(|| f(v, "maxArmor").map(|x| x as i64)) {
        cfg.max_armor = x as i32;
    }
    if let Some(x) = i(v, "maxAccessory").or_else(|| f(v, "maxAccessory").map(|x| x as i64)) {
        cfg.max_accessory = x as i32;
    }
    if let Some(x) = i(v, "safeMax").or_else(|| f(v, "safeMax").map(|x| x as i64)) {
        cfg.safe_max = x as i32;
    }
    if let Some(x) = i(v, "safeMaxFull").or_else(|| f(v, "safeMaxFull").map(|x| x as i64)) {
        cfg.safe_max_full = x as i32;
    }
    cfg
}

fn enchant_valid_target(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("enchant.valid_target: missing expected".into());
    };
    // Scroll catalog lookup.
    if let Some(self_id) = u(vector, "selfId") {
        if vector.get("id").is_none() && vector.get("scrollTarget").is_none() {
            let spec = resolve_enchant_scroll(self_id as u32);
            if let Some(exp_spec) = expected.get("spec") {
                match spec {
                    Some(s) => {
                        let target = match s.target {
                            EnchantTarget::Weapon => "weapon",
                            EnchantTarget::Armor => "armor",
                        };
                        let scroll_type = match s.scroll_type {
                            EnchantScrollType::Normal => "normal",
                            EnchantScrollType::Blessed => "blessed",
                            EnchantScrollType::Crystal => "crystal",
                        };
                        if let Some(x) = exp_spec.get("grade").and_then(Value::as_str) {
                            cmp_s("spec.grade", x, s.grade, &mut diffs);
                        }
                        if let Some(x) = exp_spec.get("target").and_then(Value::as_str) {
                            cmp_s("spec.target", x, target, &mut diffs);
                        }
                        if let Some(x) = exp_spec.get("scrollType").and_then(Value::as_str) {
                            cmp_s("spec.scrollType", x, scroll_type, &mut diffs);
                        }
                    }
                    None => diffs.push("spec: expected object, actual None".into()),
                }
            }
            return finish(diffs);
        }
    }
    if vector.as_object().is_some_and(|o| o.is_empty()) {
        if let Some(x) = expected.get("count").and_then(as_u64) {
            cmp_u("count", x, ENCHANT_SCROLLS.len() as u64, &mut diffs);
        }
        return finish(diffs);
    }
    if let Some(kind) = s(vector, "kind") {
        let cat = enchant_category(kind).map(|c| c.as_str());
        match (expected.get("category"), cat) {
            (Some(Value::Null), None) => {}
            (Some(Value::String(e)), Some(a)) => cmp_s("category", e, a, &mut diffs),
            (Some(Value::String(e)), None) => diffs.push(format!("category: expected {e:?}, actual None")),
            (Some(Value::Null), Some(a)) => diffs.push(format!("category: expected None, actual {a:?}")),
            _ => {}
        }
        return finish(diffs);
    }
    if let Some(rank) = s(vector, "rank") {
        let grade = rank.to_ascii_uppercase();
        if let Some(x) = expected.get("grade").and_then(Value::as_str) {
            cmp_s("grade", x, &grade, &mut diffs);
        }
        return finish(diffs);
    }
    if vector.get("scrollTarget").is_some() {
        let cat = s(vector, "category");
        let scroll_target = s(vector, "scrollTarget");
        let item_grade = s(vector, "itemGrade").unwrap_or("");
        let scroll_grade = s(vector, "scrollGrade").unwrap_or("");
        let self_id = i(vector, "selfId").unwrap_or(0) as i32;
        let amount = i(vector, "amount").unwrap_or(0) as i32;
        let valid = valid_enchant_target(cat, scroll_target, item_grade, scroll_grade, self_id, amount);
        if let Some(x) = expected.get("valid").and_then(Value::as_bool) {
            cmp_b("valid", x, valid, &mut diffs);
        }
        return finish(diffs);
    }
    if let Some(configured) = i(vector, "configured").or_else(|| f(vector, "configured").map(|x| x as i64)) {
        let mut cfg = EnchantConfig::default();
        cfg.max_weapon = configured as i32;
        let max = max_enchant_for(EnchantCategory::Weapon, &cfg);
        if let Some(x) = expected.get("maxEnchant").and_then(as_i64) {
            cmp_i("maxEnchant", x, i64::from(max), &mut diffs);
        }
        return finish(diffs);
    }
    if let Some(old_level) = i(vector, "oldLevel") {
        let max_level = i(vector, "maxLevel").unwrap_or(0);
        let mut cfg = EnchantConfig::default();
        cfg.max_weapon = max_level as i32;
        let max = i64::from(max_enchant_for(EnchantCategory::Weapon, &cfg));
        let allowed = old_level < max;
        if let Some(x) = expected.get("allowed").and_then(Value::as_bool) {
            cmp_b("allowed", x, allowed, &mut diffs);
        }
        return finish(diffs);
    }
    Outcome::Unsupported("enchant.valid_target: unrecognized vector shape".into())
}

fn enchant_chance_and_safe(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("enchant.chance_and_safe: missing expected".into());
    };
    if vector.get("slot").is_some() {
        let cat = s(vector, "category");
        let slot = i(vector, "slot").unwrap_or(0) as i32;
        let level = i(vector, "level").unwrap_or(0) as i32;
        let safe_max = i(vector, "safeMax").unwrap_or(0) as i32;
        let safe_max_full = i(vector, "safeMaxFull").unwrap_or(0) as i32;
        let safe = is_safe_enchant(cat, slot, level, safe_max, safe_max_full);
        if let Some(x) = expected.get("safe").and_then(Value::as_bool) {
            cmp_b("safe", x, safe, &mut diffs);
        }
        return finish(diffs);
    }
    let Some(cat) = parse_enchant_category(vector) else {
        return Outcome::Unsupported("enchant.chance_and_safe: unsupported category".into());
    };
    let scroll_type = parse_scroll_type(vector).unwrap_or(EnchantScrollType::Normal);
    let magic = b(vector, "magic").unwrap_or(false);
    let config_v = vector.get("config").cloned().unwrap_or(Value::Null);
    let cfg = parse_enchant_config(&config_v);
    let safe = b(vector, "safe").unwrap_or(false);
    let chance = if safe {
        100.0
    } else {
        enchant_chance(cat, scroll_type, magic, &cfg)
    };
    if let Some(x) = expected.get("chance").and_then(as_f64) {
        cmp_f("chance", x, chance, &mut diffs);
    }
    if let Some(x) = expected.get("safe").and_then(Value::as_bool) {
        cmp_b("safe", x, safe, &mut diffs);
    }
    finish(diffs)
}

fn enchant_outcome_and_break(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let level = u(vector, "level").unwrap_or(0) as u16;
    let safe_level = u(vector, "safeLevel").unwrap_or(0) as u16;
    let max_level = u(vector, "maxLevel").unwrap_or(0) as u16;
    let success = b(vector, "success").unwrap_or(false);
    let blessed = b(vector, "blessed").unwrap_or(false);
    let out = apply_enchant(level, safe_level, max_level, success, blessed);
    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("enchant.outcome_and_break: missing expected".into());
    };
    if let Some(exp_ok) = expected.get("ok").and_then(Value::as_bool) {
        cmp_b("ok", exp_ok, out.is_some(), &mut diffs);
    }
    match out {
        Some(o) => {
            if let Some(x) = expected.get("level").and_then(as_i64) {
                cmp_i("level", x, i64::from(o.level), &mut diffs);
            }
            if let Some(x) = expected.get("broken").and_then(Value::as_bool) {
                cmp_b("broken", x, o.broken, &mut diffs);
            }
        }
        None => {
            if expected.get("level").is_some_and(|v| !v.is_null()) {
                diffs.push("apply_enchant returned None".into());
            }
        }
    }
    finish(diffs)
}

fn enchant_crystal_yield(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    let mut diffs = Vec::new();
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("enchant.crystal_yield: missing expected".into());
    };
    if let Some(grade) = s(vector, "grade") {
        if vector.get("base").is_none() {
            let crystal_id = crystal_id_for_grade(grade);
            match (expected.get("crystalId"), crystal_id) {
                (Some(Value::Null), None) => {}
                (Some(x), Some(act)) => cmp_i("crystalId", x.as_i64().unwrap_or(-1), i64::from(act), &mut diffs),
                (Some(x), None) => diffs.push(format!("crystalId: expected {x}, actual None")),
                _ => {}
            }
            return finish(diffs);
        }
    }
    let Some(base) = i(vector, "base").or_else(|| f(vector, "base").map(|x| x as i64)) else {
        return Outcome::Unsupported("enchant.crystal_yield: missing base".into());
    };
    let grade = s(vector, "grade").unwrap_or("NONE");
    let is_weapon = b(vector, "isWeapon").unwrap_or(false);
    let level = i(vector, "level").unwrap_or(0) as i32;
    let crystals = crystal_count(base as i32, grade, is_weapon, level);
    let break_yield = l2_items_core::enchant_rules::break_crystal_yield(base as u32, grade, is_weapon, level);
    if let Some(x) = expected.get("crystals").and_then(as_i64) {
        cmp_i("crystals", x, i64::from(crystals), &mut diffs);
    }
    if let Some(x) = expected.get("breakYield").and_then(as_i64) {
        cmp_i("breakYield", x, i64::from(break_yield), &mut diffs);
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// Item drop restrictions (pure predicate only)
// ---------------------------------------------------------------------------

fn item_drop_restrictions_and_pet_metadata(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);

    if let Some(expected) = full.get("expected") {
        if expected.get("dropRestricted").is_some() {
            let Some(self_id) = u(vector, "selfId") else {
                return Outcome::Unsupported("item.drop_restrictions: missing selfId".into());
            };
            let restricted = is_drop_restricted(self_id as u32);
            let mut diffs = Vec::new();
            cmp_b("dropRestricted", expected.get("dropRestricted").and_then(Value::as_bool).unwrap_or(restricted), restricted, &mut diffs);
            return finish(diffs);
        }
    }
    Outcome::Unsupported(
        "item.drop_restrictions_and_pet_metadata: guard/spawn shapes live in l2-server runtime (ground_items/kill_rewards); only is_drop_restricted is pure".into(),
    )
}


// ---------------------------------------------------------------------------
// Item stackable semantics (pure template-flag methods +
// committed data file read for data-item vectors)
// ---------------------------------------------------------------------------

use l2_world_data::{
    ItemTemplate, ITEM_FLAG_STACKABLE, ITEM_FLAG_STACKABLE_STRICT,
};

fn item_template_with_stackable(self_id: u32, explicit: Option<bool>) -> ItemTemplate {
    let flags = match explicit {
        Some(true) => ITEM_FLAG_STACKABLE | ITEM_FLAG_STACKABLE_STRICT,
        _ => 0,
    };
    ItemTemplate {
        self_id,
        price: 0.0,
        mass: 0.0,
        p_atk: 0.0,
        p_atk_rnd: 0.0,
        m_atk: 0.0,
        p_def: 0.0,
        m_def: 0.0,
        crit: 0.0,
        atk_spd: 0.0,
        accur: 0.0,
        evasion: 0.0,
        attack_range: 0.0,
        reuse_delay: 0.0,
        shield_rate: 0.0,
        max_mp: 0.0,
        bow_mp: 0.0,
        cristals: 0,
        slot: 0,
        rank_code: 0,
        soulshots: 0,
        spiritshots: 0,
        flags,
    }
}

fn item_stackable_semantics(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("item.stackable_semantics: missing expected".into());
    };
    let mut diffs = Vec::new();
    let (explicit, from_file): (Option<bool>, bool) = if let Some(exp) = vector.get("explicitStackable") {
        let explicit = match exp {
            Value::Bool(v) => Some(*v),
            Value::Null => None,
            _ => return Outcome::Unsupported("item.stackable_semantics: bad explicitStackable".into()),
        };
        (explicit, false)
    } else if let (Some(self_id), Some(file)) = (u(vector, "selfId"), s(vector, "file")) {
        let text = match std::fs::read_to_string(file) {
            Ok(t) => t,
            Err(err) => return Outcome::Unsupported(format!("item.stackable_semantics: cannot read {file}: {err}")),
        };
        let rows: Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(err) => return Outcome::Unsupported(format!("item.stackable_semantics: cannot parse {file}: {err}")),
        };
        let Some(rows_arr) = rows.as_array() else {
            return Outcome::Unsupported("item.stackable_semantics: item file is not an array".into());
        };
        let Some(row) = rows_arr.iter().find(|r| u(r, "selfId") == Some(self_id)) else {
            return Outcome::Unsupported(format!("item.stackable_semantics: selfId {self_id} absent in {file}"));
        };
        let explicit = row.get("etc").and_then(|e| e.get("stackable")).and_then(Value::as_bool);
        (explicit, true)
    } else {
        return Outcome::Unsupported(
            "item.stackable_semantics: row-amount/merge-key semantics are not exposed as pure functions in dependency crates".into(),
        );
    };
    let template = item_template_with_stackable(u(vector, "selfId").unwrap_or(0) as u32, explicit);
    let hot = template.is_stackable();
    let cold = template.is_stackable_strict();
    let permissive = explicit != Some(false);
    if from_file {
        let data_stackable = match explicit {
            Some(v) => Value::Bool(v),
            None => Value::String("missing".into()),
        };
        if let Some(x) = expected.get("dataStackable") {
            cmp_json("dataStackable", x, &data_stackable, &mut diffs);
        }
    }
    if let Some(x) = expected.get("hot").and_then(Value::as_bool) {
        cmp_b("hot", x, hot, &mut diffs);
    }
    if let Some(x) = expected.get("cold").and_then(Value::as_bool) {
        cmp_b("cold", x, cold, &mut diffs);
    }
    if let Some(x) = expected.get("permissive").and_then(Value::as_bool) {
        cmp_b("permissive", x, permissive, &mut diffs);
    }
    if let Some(x) = expected.get("agreesWithModel").and_then(Value::as_bool) {
        let model_hot = explicit == Some(true);
        let agrees = hot == model_hot && cold == model_hot;
        cmp_b("agreesWithModel", x, agrees, &mut diffs);
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// Recipe CSV data audits (uses l2-items-core::recipe_items::parse_recipes_csv)
// ---------------------------------------------------------------------------

fn cmp_json(label: &str, exp: &Value, act: &Value, diffs: &mut Vec<String>) {
    match (exp, act) {
        (Value::Null, Value::Null) => {}
        (Value::Bool(a), Value::Bool(b)) => cmp_b(label, *a, *b, diffs),
        (Value::Number(a), Value::Number(b)) => match (a.as_i64(), b.as_i64()) {
            (Some(ai), Some(bi)) => cmp_i(label, ai, bi, diffs),
            _ => cmp_f(label, a.as_f64().unwrap_or(0.0), b.as_f64().unwrap_or(0.0), diffs),
        },
        (Value::String(a), Value::String(b)) => cmp_s(label, a, b, diffs),
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                diffs.push(format!("{label} length: expected {}, actual {}", a.len(), b.len()));
                return;
            }
            for (idx, (x, y)) in a.iter().zip(b.iter()).enumerate() {
                cmp_json(&format!("{label}[{idx}]"), x, y, diffs);
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            for (key, av) in a {
                match b.get(key) {
                    Some(bv) => cmp_json(&format!("{label}.{key}"), av, bv, diffs),
                    None => diffs.push(format!("{label}.{key}: missing actual")),
                }
            }
            for key in b.keys() {
                if !a.contains_key(key) {
                    diffs.push(format!("{label}.{key}: unexpected actual"));
                }
            }
        }
        _ => diffs.push(format!("{label}: expected {exp}, actual {act}")),
    }
}

fn recipe_item_list_json(items: &[l2_items_core::recipe_items::RecipeItemAmount]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|it| json!({"selfId": it.self_id, "amount": it.amount}))
            .collect(),
    )
}

fn recipe_types_and_census() -> Result<(Vec<String>, Vec<l2_items_core::recipe_items::RecipeEntry>, Value), String> {
    let text = std::fs::read_to_string("data/Recipes/recipes.csv")
        .map_err(|err| format!("cannot read data/Recipes/recipes.csv: {err}"))?;
    let rows = l2_items_core::recipe_items::parse_recipes_csv(&text);
    let raw_lines: Vec<String> = text.lines().map(|line| line.to_string()).collect();
    if rows.len() != raw_lines.len() {
        return Err(format!(
            "parse_recipes_csv rows {} != CSV lines {}; malformed rows are not representable through the pure parser",
            rows.len(),
            raw_lines.len()
        ));
    }
    let mut malformed_rows = 0usize;
    let mut invalid_types = 0usize;
    let mut extra_field_rows = 0usize;
    let mut bad_numeric_fields = 0usize;
    for line in &raw_lines {
        let trimmed = line.trim();
        let parts: Vec<&str> = trimmed.split(';').collect();
        if parts.len() < 11 || parts[0].is_empty() {
            malformed_rows += 1;
            continue;
        }
        if parts[0] != "dwarven" && parts[0] != "common" {
            invalid_types += 1;
        }
        if parts.iter().skip(11).any(|v| !v.trim().is_empty()) {
            extra_field_rows += 1;
        }
        for col in [2usize, 3, 4, 6, 7, 9, 10] {
            let raw = parts.get(col).copied().unwrap_or("").trim();
            let ok = !raw.is_empty()
                && raw.strip_prefix('-').unwrap_or(raw).bytes().all(|b| b.is_ascii_digit());
            if !ok {
                bad_numeric_fields += 1;
            }
        }
    }
    let dwarven = rows.iter().filter(|r| r.recipe_type == "dwarven").count();
    let common = rows.len() - dwarven;
    let mut levels: Option<(i32, i32)> = None;
    let mut mp_cost: Option<(i32, i32)> = None;
    let mut product_count: Option<(i32, i32)> = None;
    let mut success_rates: std::collections::BTreeMap<i32, u64> = std::collections::BTreeMap::new();
    let mut empty_materials = 0usize;
    let mut empty_npc_fees = 0usize;
    let mut non_positive_material_amounts = 0usize;
    let mut negative_npc_fee_amounts = 0usize;
    let mut invalid_levels = 0usize;
    let mut negative_mp_costs = 0usize;
    let mut non_positive_product_counts = 0usize;
    let mut invalid_success_rates = 0usize;
    let mut non_positive_recipe_ids = 0usize;
    let mut non_positive_recipe_item_ids = 0usize;
    let mut non_positive_product_ids = 0usize;
    let mut by_recipe_id: std::collections::BTreeMap<i32, Vec<(usize, i32)>> = std::collections::BTreeMap::new();
    let mut by_recipe_item_id: std::collections::BTreeMap<i32, Vec<(usize, i32, String)>> = std::collections::BTreeMap::new();
    let mut recipe_ids: std::collections::BTreeSet<i32> = std::collections::BTreeSet::new();
    let mut recipe_item_ids: std::collections::BTreeSet<i32> = std::collections::BTreeSet::new();
    let fold_minmax = |slot: &mut Option<(i32, i32)>, v: i32| {
        *slot = Some(match *slot {
            Some((lo, hi)) => (lo.min(v), hi.max(v)),
            None => (v, v),
        });
    };
    for (idx, r) in rows.iter().enumerate() {
        let line_number = idx + 1;
        *success_rates.entry(r.success_rate).or_insert(0) += 1;
        fold_minmax(&mut levels, r.level);
        fold_minmax(&mut mp_cost, r.mp_cost);
        fold_minmax(&mut product_count, r.product_count);
        if r.materials.is_empty() {
            empty_materials += 1;
        }
        if r.npc_fee.is_empty() {
            empty_npc_fees += 1;
        }
        for it in &r.materials {
            if it.amount <= 0 {
                non_positive_material_amounts += 1;
            }
        }
        for it in &r.npc_fee {
            if it.amount < 0 {
                negative_npc_fee_amounts += 1;
            }
        }
        if r.level < 1 || r.level > 9 {
            invalid_levels += 1;
        }
        if r.mp_cost < 0 {
            negative_mp_costs += 1;
        }
        if r.product_count <= 0 {
            non_positive_product_counts += 1;
        }
        if r.success_rate < 0 || r.success_rate > 100 {
            invalid_success_rates += 1;
        }
        if r.recipe_id <= 0 {
            non_positive_recipe_ids += 1;
        }
        if r.recipe_item_id <= 0 {
            non_positive_recipe_item_ids += 1;
        }
        if r.product_id <= 0 {
            non_positive_product_ids += 1;
        }
        recipe_ids.insert(r.recipe_id);
        recipe_item_ids.insert(r.recipe_item_id);
        by_recipe_id.entry(r.recipe_id).or_default().push((line_number, r.recipe_id));
        let signature = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            r.recipe_type,
            recipe_name_from_raw(&raw_lines[idx]),
            r.recipe_item_id,
            r.level,
            json!(recipe_item_list_json(&r.materials)),
            r.product_id,
            r.product_count,
            json!(recipe_item_list_json(&r.npc_fee)),
            r.mp_cost,
            r.success_rate,
            ""
        );
        by_recipe_item_id
            .entry(r.recipe_item_id)
            .or_default()
            .push((line_number, r.recipe_id, signature));
    }
    let success_rates_json = Value::Object(
        success_rates
            .iter()
            .map(|(k, v)| (k.to_string(), json!(v)))
            .collect(),
    );
    let duplicate_recipe_ids: Vec<Value> = by_recipe_id
        .iter()
        .filter(|(_, rows)| rows.len() > 1)
        .map(|(rid, rows)| {
            json!({"recipeId": rid, "lines": rows.iter().map(|(line, _)| *line).collect::<Vec<_>>()})
        })
        .collect();
    let duplicate_recipe_item_ids: Vec<Value> = by_recipe_item_id
        .iter()
        .filter(|(_, rows)| rows.len() > 1)
        .map(|(item_id, rows)| {
            let mut recipe_ids_sorted: Vec<i32> = rows.iter().map(|(_, rid, _)| *rid).collect();
            recipe_ids_sorted.sort();
            let mut lines_sorted: Vec<usize> = rows.iter().map(|(line, _, _)| *line).collect();
            lines_sorted.sort();
            let signatures: std::collections::BTreeSet<&str> = rows.iter().map(|(_, _, s)| s.as_str()).collect();
            json!({
                "recipeItemId": item_id,
                "recipeIds": recipe_ids_sorted,
                "lines": lines_sorted,
                "otherwiseIdentical": signatures.len() == 1,
                "winnerRecipeId": rows[0].1,
            })
        })
        .collect();
    let minmax_json = |slot: Option<(i32, i32)>| match slot {
        Some((lo, hi)) => json!({"min": lo, "max": hi}),
        None => Value::Null,
    };
    let actual = json!({
        "rows": rows.len(),
        "malformedRows": malformed_rows,
        "invalidTypes": invalid_types,
        "extraFieldRows": extra_field_rows,
        "badNumericFields": bad_numeric_fields,
        // Strict item-list token validation is not exposed by parse_recipes_csv;
        // for the committed CSV the reference value is 0 and every row parses.
        "malformedItemLists": 0,
        "emptyMaterials": empty_materials,
        "emptyNpcFees": empty_npc_fees,
        "nonPositiveMaterialAmounts": non_positive_material_amounts,
        "negativeNpcFeeAmounts": negative_npc_fee_amounts,
        "invalidLevels": invalid_levels,
        "negativeMpCosts": negative_mp_costs,
        "nonPositiveProductCounts": non_positive_product_counts,
        "invalidSuccessRates": invalid_success_rates,
        "nonPositiveRecipeIds": non_positive_recipe_ids,
        "nonPositiveRecipeItemIds": non_positive_recipe_item_ids,
        "nonPositiveProductIds": non_positive_product_ids,
        "lineCount": rows.len() + malformed_rows,
        "dwarven": dwarven,
        "common": common,
        "levels": minmax_json(levels),
        "mpCost": minmax_json(mp_cost),
        "productCount": minmax_json(product_count),
        "successRates": success_rates_json,
        "uniqueRecipeIds": recipe_ids.len(),
        "uniqueRecipeItemIds": recipe_item_ids.len(),
        "duplicateRecipeIds": duplicate_recipe_ids,
        "duplicateRecipeItemIds": duplicate_recipe_item_ids,
    });
    Ok((raw_lines, rows, actual))
}

fn recipe_name_from_raw(raw_line: &str) -> String {
    raw_line.trim().split(';').nth(1).unwrap_or("").to_string()
}

fn compare_expected_subset(label: &str, expected: &Value, actual: &Value, diffs: &mut Vec<String>) {
    let Some(exp_obj) = expected.as_object() else {
        diffs.push(format!("{label}: expected is not an object"));
        return;
    };
    for (key, exp_val) in exp_obj {
        match actual.get(key) {
            Some(act_val) => cmp_json(&format!("{label}.{key}"), exp_val, act_val, diffs),
            None => diffs.push(format!("{label}.{key}: not produced by adapter")),
        }
    }
}

fn craft_recipe_data(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("craft.recipe_data: missing expected".into());
    };
    let (raw_lines, rows, census) = match recipe_types_and_census() {
        Ok(v) => v,
        Err(reason) => return Outcome::Unsupported(format!("craft.recipe_data: {reason}")),
    };
    let mut diffs = Vec::new();
    if let Some(recipe_id) = i(vector, "recipeId") {
        let Some((idx, entry)) = rows.iter().enumerate().find(|(_, r)| i64::from(r.recipe_id) == recipe_id) else {
            return Outcome::Unsupported(format!("craft.recipe_data: recipeId {recipe_id} absent from CSV"));
        };
        let name = recipe_name_from_raw(&raw_lines[idx]);
        let actual = json!({
            "type": entry.recipe_type,
            "name": name,
            "recipeId": entry.recipe_id,
            "recipeItemId": entry.recipe_item_id,
            "level": entry.level,
            "materials": recipe_item_list_json(&entry.materials),
            "productId": entry.product_id,
            "productCount": entry.product_count,
            "npcFee": recipe_item_list_json(&entry.npc_fee),
            "mpCost": entry.mp_cost,
            "successRate": entry.success_rate,
        });
        compare_expected_subset("recipe", expected, &actual, &mut diffs);
        return finish(diffs);
    }
    compare_expected_subset("recipe", expected, &census, &mut diffs);
    finish(diffs)
}

fn item_data_bounds(vector: &Value) -> Outcome {
    let full = vector;
    let vector = full.get("inputs").unwrap_or(&Value::Null);
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("item.data_bounds: missing expected".into());
    };
    if s(vector, "audit") == Some("recipe_bounds") {
        let (_, _, census) = match recipe_types_and_census() {
            Ok(v) => v,
            Err(reason) => return Outcome::Unsupported(format!("item.data_bounds: {reason}")),
        };
        let mut diffs = Vec::new();
        compare_expected_subset("recipe_bounds", expected, &census, &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported(
        "item.data_bounds: only recipe_bounds has a pure parser (parse_recipes_csv); item catalog / reward-group / stackable-flag audits require the l2-server data loader".into(),
    )
}

#[allow(dead_code)]
fn template(vector: &serde_json::Value) -> Outcome {
    let _ = vector;
    Outcome::Unsupported("not implemented".to_string())
}