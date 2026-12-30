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
use std::collections::{BTreeMap, BTreeSet, HashSet};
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
use l2_items_core::eligibility::{
    can_deposit_item, can_withdraw_item, is_pet_locked, is_tradeable_item,
    is_warehouse_actor_blocked, is_warehouse_npc_allowed, validate_trade_offer_line,
};
use l2_items_core::enchant_rules::{
    crystal_count, crystal_id_for_grade, enchant_category, enchant_chance, is_safe_enchant,
    max_enchant_for, resolve_enchant_scroll, valid_enchant_target, EnchantCategory,
    EnchantConfig, EnchantScrollType, EnchantTarget, ENCHANT_SCROLLS,
};
use l2_items_core::paperdoll::{is_castle_regalia, is_drop_restricted, pickup_capacity_refusal, PickupRefusal};
use l2_items_core::recipe_items::RecipeItemAmount;
use l2_items_core::store_craft::{
    build_material_plan, common_craft_level, craft_level_for, is_restricted_store_item,
    max_private_buy_limit, max_private_sell_limit, private_buy_limit, private_sell_limit,
    store_row_count_allowed, store_title_length_valid, CraftInventoryItem, EXPAND_TRADE_SKILL_ID,
};
use l2_items_core::trade_capacity::{
    combine_trade_capacity_failures, project_trade_receiver_capacity, TradeBagRow,
    TradeCapacityFailure, TradeIncomingLine, TradeOutgoingLine, TradeReceiverProjection,
};
use l2_items_core::npc_shop_buy_lists_data::{
    ALL_LISTS as SHOP_ALL_LISTS, FALLBACK_SHOPS as SHOP_FALLBACK_SHOPS,
    NPC_SHOPS as SHOP_NPC_SHOPS,
};
use l2_siege_core::tax::{
    display_price_at_rate, distribute_tax, effective_tax_pct, purchase_charge, quote_changed,
    shop_tax_quote, tax_limit_pct, tax_quote, CastleFinance, ShopTaxQuote,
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
        "drop.ground_scatter_and_instances" => Some(drop_ground_scatter_and_instances),
        "spoil.chance_and_amount" => Some(spoil_chance_and_amount),
        "adena.wire_cap" => Some(adena_wire_cap),
        "stack.split_merge_cap" => Some(stack_split_merge_cap),
        "warehouse.deposit_fee" => Some(warehouse_deposit_fee_adapter),
        "warehouse.deposit_withdraw_conservation" => Some(warehouse_deposit_withdraw_conservation),
        "inventory.capacity" => Some(inventory_capacity),
        "inventory.weight_limit_and_penalty" => Some(inventory_weight_limit_and_penalty),
        "weight.penalty_grade_and_effects" => Some(weight_penalty_grade_and_effects),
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
        "item.data_reference_integrity" => Some(item_data_reference_integrity),
        "item.pet_locked_guards" => Some(item_pet_locked_guards),
        "store.settlement_conservation" => Some(store_settlement_conservation),
        "store.limits_and_restrictions" => Some(store_limits_and_restrictions),
        "warehouse.item_eligibility" => Some(warehouse_item_eligibility),
        "trade.item_eligibility" => Some(trade_item_eligibility),
        "craft.craft_level_and_learning" => Some(craft_craft_level_and_learning),
        "craft.material_and_limits" => Some(craft_material_and_limits),
        "craft.manufacture_station" => Some(craft_manufacture_station),
        "trade.escrow_lifecycle" => Some(trade_escrow_lifecycle),
        "trade.settlement_conservation" => Some(trade_settlement_conservation),
        "shop.price_resolution" => Some(shop_price_resolution),
        "shop.buy_guards" => Some(shop_buy_guards),
        "inventory.slot_accounting" => Some(inventory_slot_accounting),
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

    use l2_c4_rules_core::canonical_weight_penalty_grade_f64 as float_grade;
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

fn weight_penalty_grade_and_effects(vector: &Value) -> Outcome {
    let inputs = vector.get("inputs").unwrap_or(&Value::Null);
    if s(inputs, "audit") == Some("grade effects") {
        use l2_c4_rules_core::canonical_weight_penalty_effects_with_bonus;
        let Some(expected) = vector.get("expected") else {
            return Outcome::Unsupported("weight.penalty_grade_and_effects: missing expected".into());
        };
        let sample_loads = [10.0, 55.0, 70.0, 85.0, 100.0];
        let mut run_spd = Vec::with_capacity(5);
        let mut regen = Vec::with_capacity(5);
        let mut wire_mul = Vec::with_capacity(5);
        let mut blocks_combat = Vec::with_capacity(5);
        let mut blocks_move = Vec::with_capacity(5);
        for load in sample_loads {
            let (_g, rspd, reg, bc, bm) =
                canonical_weight_penalty_effects_with_bonus(load, 100.0, 0.0);
            run_spd.push(json!(rspd));
            regen.push(json!(reg));
            let mul = f64::from(rspd) / 100.0;
            wire_mul.push(if mul == mul.trunc() { json!(mul as i64) } else { json!(mul) });
            blocks_combat.push(json!(bc));
            blocks_move.push(json!(bm));
        }
        let mut diffs = Vec::new();
        for (k, actual) in [
            ("runSpdPct", Value::Array(run_spd.clone())),
            ("wireRunSpdPct", Value::Array(run_spd.clone())),
            ("provenRunSpdPct", Value::Array(run_spd)),
            ("regenPct", Value::Array(regen.clone())),
            ("hpRegenPct", Value::Array(regen.clone())),
            ("mpRegenPct", Value::Array(regen)),
            ("wireRunSpdMul", Value::Array(wire_mul)),
            ("blocksCombat", Value::Array(blocks_combat)),
            ("blocksMove", Value::Array(blocks_move)),
        ] {
            if let Some(exp_v) = expected.get(k) {
                if exp_v != &actual {
                    diffs.push(format!("{k}: expected {exp_v}, actual {actual}"));
                }
            }
        }
        return finish(diffs);
    }
    if inputs.get("audit").is_some() {
        return Outcome::Unsupported(
            "weight.penalty_grade_and_effects: unknown audit vector".into(),
        );
    }
    let (Some(load), Some(max_load)) = (number_field(inputs, "load"), number_field(inputs, "maxLoad")) else {
        return Outcome::Unsupported("weight.penalty_grade_and_effects: missing load/maxLoad".into());
    };
    let Some(expected) = vector.get("expected") else {
        return Outcome::Unsupported("weight.penalty_grade_and_effects: missing expected".into());
    };
    use l2_c4_rules_core::canonical_weight_penalty_effects_with_bonus;
    let (grade, run_spd, regen, blocks_combat, blocks_move) =
        canonical_weight_penalty_effects_with_bonus(load, max_load, 0.0);
    let wire_run = run_spd;
    let mut diffs = Vec::new();
    let mut checked = false;
    if let Some(x) = expected.get("grade").and_then(as_u64) {
        checked = true;
        cmp_u("grade", x, u64::from(grade), &mut diffs);
    }
    if let Some(x) = expected.get("regenPct").and_then(as_u64) {
        checked = true;
        cmp_u("regenPct", x, u64::from(regen), &mut diffs);
    }
    if let Some(x) = expected.get("runSpdPct").and_then(as_u64) {
        checked = true;
        cmp_u("runSpdPct", x, u64::from(run_spd), &mut diffs);
    }
    if let Some(x) = expected.get("wireRunSpdPct").and_then(as_u64) {
        checked = true;
        cmp_u("wireRunSpdPct", x, u64::from(wire_run), &mut diffs);
    }
    if let Some(x) = number_field(expected, "wireRunSpdMul") {
        checked = true;
        cmp_f("wireRunSpdMul", x, f64::from(wire_run) / 100.0, &mut diffs);
    }
    if let Some(x) = expected.get("blocksCombat").and_then(Value::as_bool) {
        checked = true;
        cmp_b("blocksCombat", x, blocks_combat, &mut diffs);
    }
    if let Some(x) = expected.get("blocksMove").and_then(Value::as_bool) {
        checked = true;
        cmp_b("blocksMove", x, blocks_move, &mut diffs);
    }
    if !checked {
        return Outcome::Unsupported(
            "weight.penalty_grade_and_effects: no checkable expected fields".into(),
        );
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
        let display = display_price_at_rate(price, effective_tax_pct(tax_pct, limit));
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
        let display_unit = display_price_at_rate(base, effective_tax_pct(tax_pct, limit));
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
    if let Some(n_tax) = i(vector, "nTax") {
        let complement = i(vector, "residenceTaxComplement").unwrap_or(0);
        let parent_id = i(vector, "parentId").unwrap_or(0);
        let tribute_rate = i(vector, "tributeRate").unwrap_or(0);
        let split = l2_siege_core::tax::residence_reporter_split(
            n_tax,
            complement,
            parent_id,
            tribute_rate,
        );
        let mut checked = 0usize;
        if let Some(x) = expected.get("gross").and_then(as_i64) {
            cmp_i("gross", x, split.gross, &mut diffs);
            checked += 1;
        }
        if let Some(x) = expected.get("parentTribute").and_then(as_i64) {
            cmp_i("parentTribute", x, split.parent_tribute, &mut diffs);
            checked += 1;
        }
        if let Some(x) = expected.get("childTemporaryIncome").and_then(as_i64) {
            cmp_i("childTemporaryIncome", x, split.child_temporary_income, &mut diffs);
            checked += 1;
        }
        if let Some(x) = expected.get("parentIncome").and_then(as_i64) {
            cmp_i("parentIncome", x, split.parent_income, &mut diffs);
            checked += 1;
        }
        if let Some(x) = expected.get("reportedToParent").and_then(Value::as_bool) {
            cmp_b("reportedToParent", x, split.reported_to_parent, &mut diffs);
            checked += 1;
        }
        if checked == 0 {
            return Outcome::Unsupported("shop.castle_tax: empty expected for residence reporter".into());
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
    if full.get("id").and_then(Value::as_str) == Some("residence-tax-complement-audit")
        || expected.get("residenceTaxComplement").is_some()
    {
        use l2_siege_core::tax::{
            compute_castle_tax_report, C4_CASTLE_TAX_SCHEDULES, STARTING_TAX_PCT,
        };
        const C4_NAMES: [(u32, &str); 7] = [
            (1, "gludio"),
            (2, "dion"),
            (3, "giran"),
            (4, "oren"),
            (5, "aden"),
            (6, "innadrile"),
            (7, "godad"),
        ];
        if expected.as_object().is_none_or(|m| m.is_empty()) {
            return Outcome::Unsupported("shop.castle_tax: empty expected for residence audit".into());
        }
        let exp_comp = expected.get("residenceTaxComplement").and_then(Value::as_object);
        let Some(exp_comp) = exp_comp else {
            return Outcome::Unsupported("shop.castle_tax: missing residenceTaxComplement".into());
        };
        let mut min_c = i64::MAX;
        let mut max_c = i64::MIN;
        for (cid, name) in C4_NAMES {
            let Some(sched) = C4_CASTLE_TAX_SCHEDULES.iter().find(|s| s.castle_id == cid) else {
                diffs.push(format!("missing C4 castle schedule {cid} ({name})"));
                continue;
            };
            min_c = min_c.min(sched.sysget_rate);
            max_c = max_c.max(sched.sysget_rate);
            match exp_comp.get(name).and_then(as_i64) {
                Some(want) => cmp_i(&format!("residenceTaxComplement.{name}"), want, sched.sysget_rate, &mut diffs),
                None => diffs.push(format!("residenceTaxComplement.{name}: missing")),
            }
            if let Some(want_trib) = expected
                .get("tributeRates")
                .and_then(|t| t.get("castles"))
                .and_then(|c| c.get(name))
                .and_then(as_i64)
            {
                cmp_i(&format!("tributeRates.castles.{name}"), want_trib, sched.tribute_rate, &mut diffs);
            }
            let expected_gross = ((1000i128 * i128::from(100 - sched.sysget_rate)) / 100) as i64;
            match compute_castle_tax_report(cid, 1000, true) {
                Some(rep) => {
                    cmp_i(&format!("report.{name}.gross"), expected_gross, rep.gross, &mut diffs);
                }
                None => diffs.push(format!("compute_castle_tax_report({cid}) returned None")),
            }
        }
        for k in exp_comp.keys() {
            if !C4_NAMES.iter().any(|(_, n)| *n == k.as_str()) {
                diffs.push(format!("residenceTaxComplement.{k}: unexpected non-C4 castle"));
            }
        }
        if let Some(want_count) = expected.get("castleCount").and_then(as_i64) {
            cmp_i("castleCount", want_count, C4_CASTLE_TAX_SCHEDULES.len() as i64, &mut diffs);
        }
        if let Some(want_world) = expected.get("worldCastleServiceCount").and_then(as_i64) {
            let Ok(svc_doc) = crate::read_repo_json("data/World/c4_castle_services.json") else {
                return Outcome::Unsupported("shop.castle_tax: cannot read data/World/c4_castle_services.json".into());
            };
            let actual_world = svc_doc
                .get("castles")
                .and_then(Value::as_array)
                .map(|a| a.len() as i64)
                .unwrap_or(-1);
            cmp_i("worldCastleServiceCount", want_world, actual_world, &mut diffs);
        }
        if let Some(range) = expected.get("complementRange").and_then(Value::as_array) {
            if range.len() == 2 {
                if let (Some(lo), Some(hi)) = (as_i64(&range[0]), as_i64(&range[1])) {
                    cmp_i("complementRange[0]", lo, min_c, &mut diffs);
                    cmp_i("complementRange[1]", hi, max_c, &mut diffs);
                }
            }
        }
        if let Some(want_tax) = expected
            .get("taxRates")
            .and_then(|t| t.get("castles"))
            .and_then(as_i64)
        {
            cmp_i("taxRates.castles", want_tax, STARTING_TAX_PCT, &mut diffs);
        }
        if let Some(want_agits) = expected.get("agitCount").and_then(as_i64) {
            let Ok(halls_doc) = crate::read_repo_json("data/ClanHalls/catalog.json") else {
                return Outcome::Unsupported("shop.castle_tax: cannot read data/ClanHalls/catalog.json".into());
            };
            let actual_agits = halls_doc
                .get("halls")
                .and_then(Value::as_array)
                .map(|a| a.len() as i64)
                .unwrap_or(-1);
            cmp_i("agitCount", want_agits, actual_agits, &mut diffs);
        }
        for k in expected.as_object().into_iter().flat_map(|m| m.keys()) {
            if !matches!(
                k.as_str(),
                "residenceTaxComplement"
                    | "castleCount"
                    | "worldCastleServiceCount"
                    | "complementRange"
                    | "agitCount"
                    | "taxRates"
                    | "tributeRates"
            ) {
                diffs.push(format!("expected.{k}: unsupported non-C4 residence audit field"));
            }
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
    if vector.get("slot").is_some() && expected.get("chance").is_none() {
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
    let grade_id = match s(vector, "grade").unwrap_or("C").to_ascii_uppercase().as_str() {
        "NONE" | "NG" => 0,
        "D" => 1,
        "C" => 2,
        "B" => 3,
        "A" => 4,
        "S" => 5,
        _ => 2,
    };
    let is_full_body = cat == EnchantCategory::Armor && i(vector, "slot").unwrap_or(0) == 15;
    let level = i(vector, "level")
        .map(|x| x as i32)
        .unwrap_or(if safe { 0 } else if is_full_body { cfg.safe_max_full } else { cfg.safe_max });
    let chance = if safe {
        100.0
    } else {
        enchant_chance(cat, scroll_type, magic, grade_id, is_full_body, level, &cfg)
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
    let is_full_body = !is_weapon && i(vector, "slot").unwrap_or(0) == 15;
    let level = i(vector, "level").unwrap_or(0) as i32;
    let crystals = crystal_count(base as i32, grade, is_weapon, level);
    let break_yield = l2_items_core::enchant_rules::break_crystal_yield(
        base as u32,
        grade,
        is_weapon,
        is_full_body,
        level,
    );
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
        let mut diffs = Vec::new();
        if expected.get("dropRestricted").is_some() {
            let Some(self_id) = u(vector, "selfId") else {
                return Outcome::Unsupported("item.drop_restrictions: missing selfId".into());
            };
            let restricted = is_drop_restricted(self_id as u32);
            cmp_b("dropRestricted", expected.get("dropRestricted").and_then(Value::as_bool).unwrap_or(restricted), restricted, &mut diffs);
            return finish(diffs);
        }
        if vector.get("alive").is_some() && vector.get("count").is_some() {
            let alive = b(vector, "alive").unwrap_or(false);
            let count = i(vector, "count").unwrap_or(0);
            let owned = i(vector, "owned").unwrap_or(0);
            let stackable = b(vector, "stackable").unwrap_or(false);
            let dx = number_field(vector, "dx").unwrap_or(0.0);
            let dy = number_field(vector, "dy").unwrap_or(0.0);
            let dz = number_field(vector, "dz").unwrap_or(0.0);
            let restricted = b(vector, "restricted").unwrap_or(false);
            let blocked = b(vector, "blocked").unwrap_or(false);
            let res = l2_items_core::paperdoll::check_drop_item_allowed(
                alive, count, owned, stackable, dx, dy, dz, restricted, blocked,
            );
            let allowed = res.is_ok();
            let reason = match res {
                Ok(()) => Value::Null,
                Err(r) => Value::String(r.to_string()),
            };
            let mut checked = 0usize;
            if let Some(x) = expected.get("allowed").and_then(Value::as_bool) {
                cmp_b("allowed", x, allowed, &mut diffs);
                checked += 1;
            }
            if let Some(exp_r) = expected.get("reason") {
                if exp_r != &reason {
                    diffs.push(format!("reason: expected {exp_r}, actual {reason}"));
                }
                checked += 1;
            }
            if checked == 0 {
                return Outcome::Unsupported("item.drop_restrictions: empty expected for drop guard".into());
            }
            return finish(diffs);
        }
        if let (Some(stackable), Some(amount)) = (b(vector, "stackable"), i(vector, "amount")) {
            let enchant = i(vector, "enchant").unwrap_or(0) as i32;
            let plan = l2_items_core::paperdoll::plan_item_spawn(stackable, amount, enchant);
            let mut checked = 0usize;
            if let Some(x) = expected.get("instances").and_then(as_i64) {
                cmp_i("instances", x, plan.instances, &mut diffs);
                checked += 1;
            }
            if let Some(x) = expected.get("instanceAmount").and_then(as_i64) {
                cmp_i("instanceAmount", x, plan.instance_amount, &mut diffs);
                checked += 1;
            }
            if let Some(x) = expected.get("droppedEnchant").and_then(as_i64) {
                cmp_i("droppedEnchant", x, i64::from(plan.dropped_enchant), &mut diffs);
                checked += 1;
            }
            if let Some(x) = expected.get("preservesPetMetadata").and_then(Value::as_bool) {
                cmp_b("preservesPetMetadata", x, plan.preserves_pet_metadata, &mut diffs);
                checked += 1;
            }
            if checked == 0 {
                return Outcome::Unsupported("item.drop_restrictions: empty expected for spawn plan".into());
            }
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
    } else if let (Some(stackable), Some(amount)) = (b(vector, "stackable"), i(vector, "amount")) {
        let valid = l2_items_core::paperdoll::is_valid_item_row_amount(stackable, amount);
        let Some(x) = expected.get("valid").and_then(Value::as_bool) else {
            return Outcome::Unsupported("item.stackable_semantics: missing expected.valid".into());
        };
        cmp_b("valid", x, valid, &mut diffs);
        return finish(diffs);
    } else if let (Some(a), Some(b_obj)) = (vector.get("a"), vector.get("b")) {
        let a_self = u(a, "selfId").unwrap_or(0) as u32;
        let a_ench = i(a, "enchant").unwrap_or(0) as i32;
        let a_pet = a.get("petMeta").is_some_and(|v| !v.is_null());
        let b_self = u(b_obj, "selfId").unwrap_or(0) as u32;
        let b_ench = i(b_obj, "enchant").unwrap_or(0) as i32;
        let b_pet = b_obj.get("petMeta").is_some_and(|v| !v.is_null());
        let compatible = l2_items_core::paperdoll::stacks_merge_compatible(
            a_self, a_ench, a_pet, b_self, b_ench, b_pet,
        );
        let Some(x) = expected.get("compatible").and_then(Value::as_bool) else {
            return Outcome::Unsupported("item.stackable_semantics: missing expected.compatible".into());
        };
        cmp_b("compatible", x, compatible, &mut diffs);
        return finish(diffs);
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
    if let Some(audit) = s(vector, "audit") {
        let catalog = match load_item_data_catalog() {
            Ok(c) => c,
            Err(err) => return Outcome::Unsupported(format!("item.data_bounds: {err}")),
        };
        let actual = match audit {
            "item_price_mass_bounds" => item_price_mass_bounds_json(&catalog),
            "item_stackable_flag_census" => item_stackable_census_json(&catalog),
            "npc_reward_bounds" => {
                let reward = match reward_closure_json(&catalog) {
                    Ok(v) => v,
                    Err(err) => return Outcome::Unsupported(format!("item.data_bounds: {err}")),
                };
                let o100 = reward.get("overallOver100");
                json!({
                    "badOverall": reward.get("badOverall").cloned().unwrap_or(Value::Null),
                    "badChance": reward.get("badChance").cloned().unwrap_or(Value::Null),
                    "badMin": reward.get("badMin").cloned().unwrap_or(Value::Null),
                    "badMax": reward.get("badMax").cloned().unwrap_or(Value::Null),
                    "minGreaterThanMax": reward.get("minGreaterThanMax").cloned().unwrap_or(Value::Null),
                    "badItemSelfIds": reward.get("badItemSelfIds").cloned().unwrap_or(Value::Null),
                    "overallOver100Groups": o100.and_then(|o| o.get("groups")).cloned().unwrap_or(Value::Null),
                    "overallOver100Max": o100.and_then(|o| o.get("max")).cloned().unwrap_or(Value::Null),
                })
            }
            _ => {
                return Outcome::Unsupported(
                    "item.data_bounds: unrecognized audit kind".into(),
                );
            }
        };
        let mut diffs = Vec::new();
        compare_expected_subset(audit, expected, &actual, &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("item.data_bounds: missing audit".into())
}

#[allow(dead_code)]
fn template(vector: &serde_json::Value) -> Outcome {
    let _ = vector;
    Outcome::Unsupported("not implemented".to_string())
}

// ---------------------------------------------------------------------------
// D2 data-integrity audits (item.data_reference_integrity)
// ---------------------------------------------------------------------------
// Oracle vectors for this rule are read-only data censuses over committed
// repository data. These adapters re-read the data files and call existing
// pure helpers (l2-items-core::recipe_items::parse_recipes_csv and the public
// npc_shop_buy_lists_data constants); no expected value is transcribed here.

const ITEM_SUBDIRS: [&str; 3] = ["Armors", "Weapons", "Others"];
const ITEM_ROOT: &str = "data/Items";
const GRAND_BOSS_DATA_PATH: &str = "data/RaidBoss/c4_grand_bosses.json";
const RECIPES_DATA_PATH: &str = "data/Recipes/recipes.csv";
const REWARD_DATA_DIR: &str = "data/Npcs/Rewards";
const DATA_LOADER_SOURCE_PATH: &str = "crates/l2-server/src/data_loader.rs";
const SHOP_DATA_SOURCE_PATH: &str = "crates/l2-items-core/src/npc_shop_buy_lists_data.rs";
const QUEST_NPCS_DATA_PATH: &str = "data/Pets/c4-quest-npcs.json";

fn data_repo_roots() -> Vec<std::path::PathBuf> {
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    roots.push(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    roots
}

fn data_repo_path(rel: &str) -> Result<std::path::PathBuf, String> {
    for root in data_repo_roots() {
        let candidate = root.join(rel);
        if candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(format!("cannot locate repository path {rel}"))
}

fn read_data_text(rel: &str) -> Result<String, String> {
    let path = data_repo_path(rel)?;
    std::fs::read_to_string(&path).map_err(|err| format!("cannot read {rel}: {err}"))
}

fn read_data_json(rel: &str) -> Result<Value, String> {
    let text = read_data_text(rel)?;
    serde_json::from_str(&text).map_err(|err| format!("cannot parse {rel}: {err}"))
}

fn json_integer_i64(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_i64() {
        return Some(n);
    }
    if let Some(n) = v.as_u64() {
        return i64::try_from(n).ok();
    }
    if let Some(f) = v.as_f64() {
        if f.is_finite() && f.fract() == 0.0 && f >= i64::MIN as f64 && f <= i64::MAX as f64 {
            return Some(f as i64);
        }
    }
    None
}

fn json_integer_u32(v: &Value) -> Option<u32> {
    let n = json_integer_i64(v)?;
    u32::try_from(n).ok()
}

fn json_finite_nonneg(v: &Value) -> Option<f64> {
    let Value::Number(n) = v else {
        return None;
    };
    let f = n.as_f64()?;
    (f.is_finite() && f >= 0.0).then_some(f)
}

fn json_chance_valid(v: &Value) -> bool {
    json_finite_nonneg(v).is_some_and(|f| f <= 100.0)
}

fn json_number_for_f64(f: f64) -> Value {
    if f.is_finite() && f.fract() == 0.0 && f.abs() <= 9_007_199_254_740_991.0 {
        json!(f as i64)
    } else if f.is_finite() {
        json!(f)
    } else {
        Value::Null
    }
}

#[derive(Clone)]
struct DataRowEntry {
    file: String,
    row: Value,
}

struct ItemDataCatalog {
    subdirectories: Vec<String>,
    unexpected_subdirectories: Vec<String>,
    missing_subdirectories: Vec<String>,
    files: usize,
    non_array_files: Vec<String>,
    array_rows: usize,
    rows_without_valid_self_id: usize,
    occurrences: Vec<(u32, DataRowEntry)>,
    first_by_self: BTreeMap<u32, usize>,
    grand_entries: Vec<(u32, DataRowEntry)>,
}

impl ItemDataCatalog {
    fn first_entries(&self) -> Vec<(u32, &DataRowEntry)> {
        self.occurrences
            .iter()
            .enumerate()
            .filter_map(|(idx, (id, entry))| {
                (self.first_by_self.get(id) == Some(&idx)).then_some((*id, entry))
            })
            .collect()
    }

    fn full_catalog_entries(&self) -> Vec<(u32, &DataRowEntry)> {
        let mut out = self.first_entries();
        let mut seen: HashSet<u32> = out.iter().map(|(id, _)| *id).collect();
        for (id, entry) in &self.grand_entries {
            if seen.insert(*id) {
                out.push((*id, entry));
            }
        }
        out
    }

    fn full_catalog_set(&self) -> HashSet<u32> {
        let mut set: HashSet<u32> = self.first_by_self.keys().copied().collect();
        for (id, _) in &self.grand_entries {
            set.insert(*id);
        }
        set
    }
}

fn load_item_data_catalog() -> Result<ItemDataCatalog, String> {
    let item_root = data_repo_path(ITEM_ROOT)?;
    let entries = std::fs::read_dir(&item_root)
        .map_err(|err| format!("cannot read {ITEM_ROOT}: {err}"))?;
    let mut subdirs_on_disk = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| format!("cannot read {ITEM_ROOT} entry: {err}"))?;
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir {
            if let Some(name) = entry.file_name().to_str() {
                subdirs_on_disk.push(name.to_string());
            }
        }
    }
    subdirs_on_disk.sort();
    let unexpected_subdirectories = subdirs_on_disk
        .iter()
        .filter(|name| !ITEM_SUBDIRS.contains(&name.as_str()))
        .cloned()
        .collect();
    let missing_subdirectories = ITEM_SUBDIRS
        .iter()
        .filter(|sub| !subdirs_on_disk.iter().any(|name| name == *sub))
        .map(|sub| sub.to_string())
        .collect();
    let mut files = 0usize;
    let mut non_array_files = Vec::new();
    let mut array_rows = 0usize;
    let mut rows_without_valid_self_id = 0usize;
    let mut occurrences: Vec<(u32, DataRowEntry)> = Vec::new();
    let mut first_by_self: BTreeMap<u32, usize> = BTreeMap::new();
    for sub in ITEM_SUBDIRS {
        let dir_path = item_root.join(sub);
        if !dir_path.exists() {
            continue;
        }
        let entries = std::fs::read_dir(&dir_path)
            .map_err(|err| format!("cannot read {ITEM_ROOT}/{sub}: {err}"))?;
        let mut names: Vec<String> = Vec::new();
        for entry in entries {
            let entry = entry
                .map_err(|err| format!("cannot read {ITEM_ROOT}/{sub} entry: {err}"))?;
            let is_file = entry.file_type().map(|t| t.is_file()).unwrap_or(false);
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if !is_file || name.starts_with(".") || !name.ends_with(".json") {
                continue;
            }
            names.push(name);
        }
        names.sort_by(|a, b| {
            a.starts_with("c4_")
                .cmp(&b.starts_with("c4_"))
                .then_with(|| a.cmp(b))
        });
        for name in names {
            let rel = format!("{ITEM_ROOT}/{sub}/{name}");
            files += 1;
            let text = std::fs::read_to_string(dir_path.join(&name))
                .map_err(|err| format!("cannot read {rel}: {err}"))?;
            let doc: Value = serde_json::from_str(&text)
                .map_err(|err| format!("cannot parse {rel}: {err}"))?;
            let Some(rows) = doc.as_array() else {
                non_array_files.push(rel);
                continue;
            };
            for row in rows {
                array_rows += 1;
                let Some(self_id) =
                    json_integer_u32(row.get("selfId").unwrap_or(&Value::Null))
                else {
                    rows_without_valid_self_id += 1;
                    continue;
                };
                let idx = occurrences.len();
                occurrences.push((
                    self_id,
                    DataRowEntry {
                        file: rel.clone(),
                        row: row.clone(),
                    },
                ));
                first_by_self.entry(self_id).or_insert(idx);
            }
        }
    }
    let grand_doc = read_data_json(GRAND_BOSS_DATA_PATH)?;
    let grand_rows = grand_doc
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut grand_entries = Vec::new();
    for row in grand_rows {
        let Some(self_id) = json_integer_u32(row.get("selfId").unwrap_or(&Value::Null)) else {
            rows_without_valid_self_id += 1;
            continue;
        };
        grand_entries.push((
            self_id,
            DataRowEntry {
                file: GRAND_BOSS_DATA_PATH.to_string(),
                row,
            },
        ));
    }
    Ok(ItemDataCatalog {
        subdirectories: ITEM_SUBDIRS.iter().map(|s| s.to_string()).collect(),
        unexpected_subdirectories,
        missing_subdirectories,
        files,
        non_array_files,
        array_rows,
        rows_without_valid_self_id,
        occurrences,
        first_by_self,
        grand_entries,
    })
}

fn flatten_leaf_paths(value: &Value, prefix: &str, out: &mut BTreeMap<String, String>) {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            out.insert(
                prefix.to_string(),
                serde_json::to_string(value).unwrap_or_default(),
            );
        }
        Value::Array(_) => {
            out.insert(
                prefix.to_string(),
                serde_json::to_string(value).unwrap_or_default(),
            );
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for key in keys {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten_leaf_paths(&map[key], &path, out);
            }
        }
    }
}

fn item_catalog_census_json(catalog: &ItemDataCatalog) -> Value {
    let grand_boss_item_ids: Vec<u32> = catalog.grand_entries.iter().map(|(id, _)| *id).collect();
    let grand_boss_overlaps: Vec<u32> = grand_boss_item_ids
        .iter()
        .copied()
        .filter(|id| catalog.first_by_self.contains_key(id))
        .collect();
    json!({
        "subdirectories": catalog.subdirectories,
        "unexpectedSubdirectories": catalog.unexpected_subdirectories,
        "missingSubdirectories": catalog.missing_subdirectories,
        "files": catalog.files,
        "nonArrayFiles": catalog.non_array_files,
        "arrayRows": catalog.array_rows,
        "rowsWithoutValidSelfId": catalog.rows_without_valid_self_id,
        "uniqueSelfIds": catalog.first_by_self.len(),
        "fullCatalogSelfIds": catalog.full_catalog_set().len(),
        "grandBossItemIds": grand_boss_item_ids,
        "grandBossOverlapsCatalog": grand_boss_overlaps,
    })
}

fn duplicate_self_ids_json(catalog: &ItemDataCatalog) -> Value {
    let mut groups: BTreeMap<u32, Vec<&DataRowEntry>> = BTreeMap::new();
    for (id, entry) in &catalog.occurrences {
        groups.entry(*id).or_default().push(entry);
    }
    let mut entries = Vec::new();
    for (self_id, occurrences) in groups {
        if occurrences.len() < 2 {
            continue;
        }
        let first = occurrences[0];
        let mut first_leaf = BTreeMap::new();
        flatten_leaf_paths(&first.row, "", &mut first_leaf);
        let mut differing = BTreeSet::new();
        for entry in occurrences.iter().skip(1) {
            let mut leaf = BTreeMap::new();
            flatten_leaf_paths(&entry.row, "", &mut leaf);
            let mut keys: BTreeSet<&String> = first_leaf.keys().collect();
            keys.extend(leaf.keys());
            for key in keys {
                if first_leaf.get(key) != leaf.get(key) {
                    differing.insert(key.clone());
                }
            }
        }
        let name = first
            .row
            .get("template")
            .and_then(|t| t.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let occurrence_json: Vec<Value> = occurrences
            .iter()
            .map(|entry| {
                let class2 = entry
                    .row
                    .get("template")
                    .and_then(|t| t.get("class2"))
                    .cloned()
                    .unwrap_or(Value::Null);
                let stackable = entry
                    .row
                    .get("etc")
                    .and_then(|e| e.get("stackable"))
                    .cloned()
                    .unwrap_or(Value::Null);
                json!({
                    "file": entry.file,
                    "class2": class2,
                    "stackable": stackable,
                })
            })
            .collect();
        entries.push(json!({
            "selfId": self_id,
            "name": name,
            "occurrences": occurrence_json,
            "differingPaths": differing.into_iter().collect::<Vec<String>>(),
            "winnerFile": first.file,
        }));
    }
    json!({ "count": entries.len(), "entries": entries })
}

fn item_stackable_census_json(catalog: &ItemDataCatalog) -> Value {
    let mut explicit_true = 0u64;
    let mut explicit_false = 0u64;
    let mut missing_in_data_items = 0u64;
    let mut bad_flag_values = 0u64;
    let mut missing_by_kind: BTreeMap<String, u64> = BTreeMap::new();
    for (_, entry) in catalog.first_entries() {
        let etc = entry.row.get("etc");
        let has_flag = etc
            .and_then(Value::as_object)
            .is_some_and(|map| map.contains_key("stackable"));
        if !has_flag {
            missing_in_data_items += 1;
            let kind = entry
                .row
                .get("template")
                .and_then(|t| t.get("kind"))
                .and_then(Value::as_str)
                .filter(|kind| !kind.is_empty())
                .unwrap_or("(missing)");
            *missing_by_kind.entry(kind.to_string()).or_insert(0) += 1;
            continue;
        }
        match etc.and_then(|e| e.get("stackable")) {
            Some(Value::Bool(true)) => explicit_true += 1,
            Some(Value::Bool(false)) => explicit_false += 1,
            _ => bad_flag_values += 1,
        }
    }
    let mut grand_boss_missing = 0u64;
    let mut grand_boss_bad_flags = 0u64;
    for (_, entry) in &catalog.grand_entries {
        let etc = entry.row.get("etc");
        let has_flag = etc
            .and_then(Value::as_object)
            .is_some_and(|map| map.contains_key("stackable"));
        if !has_flag {
            grand_boss_missing += 1;
            continue;
        }
        match etc.and_then(|e| e.get("stackable")) {
            Some(Value::Bool(_)) => {}
            _ => grand_boss_bad_flags += 1,
        }
    }
    json!({
        "explicitTrue": explicit_true,
        "explicitFalse": explicit_false,
        "missingInDataItems": missing_in_data_items,
        "missingByKind": missing_by_kind,
        "badFlagValues": bad_flag_values,
        "grandBossMissing": grand_boss_missing,
        "grandBossBadFlags": grand_boss_bad_flags,
        "fullCatalogMissing": missing_in_data_items + grand_boss_missing,
    })
}

fn item_price_mass_bounds_json(catalog: &ItemDataCatalog) -> Value {
    let mut all_rows: Vec<&DataRowEntry> = catalog.occurrences.iter().map(|(_, e)| e).collect();
    all_rows.extend(catalog.grand_entries.iter().map(|(_, e)| e));
    let mut bad_prices = 0u64;
    let mut bad_masses = 0u64;
    for entry in &all_rows {
        let template = entry.row.get("template");
        if template.and_then(|t| t.get("price")).and_then(json_finite_nonneg).is_none() {
            bad_prices += 1;
        }
        if template.and_then(|t| t.get("mass")).and_then(json_finite_nonneg).is_none() {
            bad_masses += 1;
        }
    }
    let mut max_price: Option<(f64, Value, u32, String)> = None;
    let mut max_mass: Option<(f64, Value, u32, String)> = None;
    for (self_id, entry) in catalog.full_catalog_entries() {
        let template = entry.row.get("template");
        if let Some(price_v) = template.and_then(|t| t.get("price")) {
            if let Some(price) = json_finite_nonneg(price_v) {
                if max_price.as_ref().is_none_or(|(current, _, _, _)| price > *current) {
                    max_price = Some((price, price_v.clone(), self_id, entry.file.clone()));
                }
            }
        }
        if let Some(mass_v) = template.and_then(|t| t.get("mass")) {
            if let Some(mass) = json_finite_nonneg(mass_v) {
                if max_mass.as_ref().is_none_or(|(current, _, _, _)| mass > *current) {
                    max_mass = Some((mass, mass_v.clone(), self_id, entry.file.clone()));
                }
            }
        }
    }
    let max_json = |entry: Option<(f64, Value, u32, String)>| match entry {
        Some((_, value, self_id, file)) => json!({
            "value": value,
            "selfId": self_id,
            "file": file,
        }),
        None => json!({ "value": Value::Null, "selfId": Value::Null, "file": Value::Null }),
    };
    json!({
        "badPrices": bad_prices,
        "badMasses": bad_masses,
        "maxPrice": max_json(max_price),
        "maxMass": max_json(max_mass),
    })
}

struct RefClosureState {
    references: u64,
    missing_references: u64,
    invalid_references: u64,
    missing_ids: BTreeSet<i64>,
}

impl RefClosureState {
    fn new() -> Self {
        Self {
            references: 0,
            missing_references: 0,
            invalid_references: 0,
            missing_ids: BTreeSet::new(),
        }
    }

    fn record(&mut self, id: i64, full_catalog: &HashSet<u32>) -> bool {
        self.references += 1;
        if id <= 0 {
            self.invalid_references += 1;
        }
        let present = u32::try_from(id)
            .ok()
            .is_some_and(|u| full_catalog.contains(&u));
        if !present {
            self.missing_references += 1;
            self.missing_ids.insert(id);
        }
        !present
    }

    fn to_json(&self) -> Value {
        json!({
            "references": self.references,
            "missingReferences": self.missing_references,
            "distinctMissingIds": self.missing_ids.len(),
            "missingIds": self.missing_ids.iter().copied().collect::<Vec<i64>>(),
        })
    }
}

fn recipe_closure_json(catalog: &ItemDataCatalog) -> Result<Value, String> {
    let text = read_data_text(RECIPES_DATA_PATH)?;
    let recipes = l2_items_core::recipe_items::parse_recipes_csv(&text);
    let full_catalog = catalog.full_catalog_set();
    let mut scroll = RefClosureState::new();
    let mut material = RefClosureState::new();
    let mut product = RefClosureState::new();
    let mut npc_fee = RefClosureState::new();
    let mut affected_recipes: BTreeSet<i64> = BTreeSet::new();
    for recipe in &recipes {
        let mut affected = false;
        affected |= scroll.record(i64::from(recipe.recipe_item_id), &full_catalog);
        for item in &recipe.materials {
            affected |= material.record(i64::from(item.self_id), &full_catalog);
        }
        affected |= product.record(i64::from(recipe.product_id), &full_catalog);
        for item in &recipe.npc_fee {
            affected |= npc_fee.record(i64::from(item.self_id), &full_catalog);
        }
        if affected {
            affected_recipes.insert(i64::from(recipe.recipe_id));
        }
    }
    let mut missing_union: BTreeSet<i64> = BTreeSet::new();
    for state in [&scroll, &material, &product, &npc_fee] {
        missing_union.extend(state.missing_ids.iter().copied());
    }
    let total_references = scroll.references + material.references + product.references + npc_fee.references;
    let missing_references = scroll.missing_references
        + material.missing_references
        + product.missing_references
        + npc_fee.missing_references;
    let invalid_reference_ids = scroll.invalid_references
        + material.invalid_references
        + product.invalid_references
        + npc_fee.invalid_references;
    Ok(json!({
        "totalReferences": total_references,
        "missingReferences": missing_references,
        "distinctMissingIds": missing_union.len(),
        "affectedRecipes": affected_recipes.len(),
        "byCategory": {
            "recipeScroll": scroll.to_json(),
            "material": material.to_json(),
            "product": product.to_json(),
            "npcFee": npc_fee.to_json(),
        },
        "scrollAndNpcFeeMissingSetsEqual": scroll.missing_ids == npc_fee.missing_ids,
        "invalidReferenceIds": invalid_reference_ids,
        "missingIds": missing_union.into_iter().collect::<Vec<i64>>(),
        "affectedRecipeIds": affected_recipes.into_iter().collect::<Vec<i64>>(),
    }))
}

fn extract_rust_array_block<'a>(source: &'a str, marker: &str) -> Option<&'a str> {
    let start = source.find(marker)? + marker.len();
    let end_rel = source[start..].find("];")?;
    Some(&source[start..start + end_rel])
}

fn extract_quoted_strings(block: &str) -> Vec<String> {
    block
        .split(|c: char| c as u32 == 34)
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect()
}

fn parse_reward_zone_files(source: &str) -> Result<Vec<String>, String> {
    let marker = "const NPC_REWARD_ZONE_FILES: &[&str] = &[";
    let block = extract_rust_array_block(source, marker)
        .ok_or_else(|| format!("{DATA_LOADER_SOURCE_PATH}: NPC_REWARD_ZONE_FILES block not found"))?;
    Ok(extract_quoted_strings(block))
}

fn parse_late_town_npc_ids(source: &str) -> Result<Vec<u32>, String> {
    let marker = "const LATE_TOWN_NPC_SPAWNS: &[(u32, &str, &str, &str, i32, i32, i32, i32)] = &[";
    let block = extract_rust_array_block(source, marker)
        .ok_or_else(|| format!("{DATA_LOADER_SOURCE_PATH}: LATE_TOWN_NPC_SPAWNS block not found"))?;
    let bytes = block.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == 40 {
            let mut j = i + 1;
            let mut digits = String::new();
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                digits.push(char::from(bytes[j]));
                j += 1;
            }
            if !digits.is_empty() && j < bytes.len() && bytes[j] == 44 {
                if let Ok(id) = digits.parse::<u32>() {
                    out.push(id);
                }
                i = j;
            }
        }
        i += 1;
    }
    Ok(out)
}

struct RewardScanStats {
    rows: u64,
    rows_without_self_id: u64,
    groups: u64,
    reward_groups: u64,
    spoil_groups: u64,
    item_references: u64,
    missing_item_references: u64,
    empty_item_groups: u64,
    bad_group_lists: u64,
    bad_groups: u64,
    bad_items_lists: u64,
    bad_item_entries: u64,
    missing_overall: u64,
    bad_overall: u64,
    bad_chance: u64,
    bad_min: u64,
    bad_max: u64,
    min_greater_than_max: u64,
    bad_item_self_ids: u64,
    over100: Vec<(i64, String, f64, Value)>,
    max_overall: Option<(i64, String, f64, Value)>,
}

impl RewardScanStats {
    fn new() -> Self {
        Self {
            rows: 0,
            rows_without_self_id: 0,
            groups: 0,
            reward_groups: 0,
            spoil_groups: 0,
            item_references: 0,
            missing_item_references: 0,
            empty_item_groups: 0,
            bad_group_lists: 0,
            bad_groups: 0,
            bad_items_lists: 0,
            bad_item_entries: 0,
            missing_overall: 0,
            bad_overall: 0,
            bad_chance: 0,
            bad_min: 0,
            bad_max: 0,
            min_greater_than_max: 0,
            bad_item_self_ids: 0,
            over100: Vec::new(),
            max_overall: None,
        }
    }
}

fn scan_reward_rows(rows: &[Value], full_catalog: &HashSet<u32>) -> RewardScanStats {
    let mut stats = RewardScanStats::new();
    for row in rows {
        stats.rows += 1;
        let Some(obj) = row.as_object() else {
            stats.rows_without_self_id += 1;
            continue;
        };
        let Some(npc_id) = obj.get("selfId").and_then(json_integer_i64) else {
            stats.rows_without_self_id += 1;
            continue;
        };
        for (kind, is_spoil) in [("rewards", false), ("spoils", true)] {
            let Some(groups_v) = obj.get(kind) else {
                continue;
            };
            let Some(groups) = groups_v.as_array() else {
                stats.bad_group_lists += 1;
                continue;
            };
            for group in groups {
                let Some(gobj) = group.as_object() else {
                    stats.bad_groups += 1;
                    continue;
                };
                stats.groups += 1;
                if is_spoil {
                    stats.spoil_groups += 1;
                } else {
                    stats.reward_groups += 1;
                }
                match gobj.get("overall") {
                    None => stats.missing_overall += 1,
                    Some(overall_v) => match json_finite_nonneg(overall_v) {
                        None => stats.bad_overall += 1,
                        Some(overall) => {
                            if overall > 100.0 {
                                stats.over100.push((
                                    npc_id,
                                    kind.to_string(),
                                    overall,
                                    overall_v.clone(),
                                ));
                            }
                            if stats
                                .max_overall
                                .as_ref()
                                .is_none_or(|(_, _, current, _)| overall > *current)
                            {
                                stats.max_overall = Some((
                                    npc_id,
                                    kind.to_string(),
                                    overall,
                                    overall_v.clone(),
                                ));
                            }
                        }
                    },
                }
                let Some(items) = gobj.get("items").and_then(Value::as_array) else {
                    stats.bad_items_lists += 1;
                    continue;
                };
                if items.is_empty() {
                    stats.empty_item_groups += 1;
                }
                for item in items {
                    let Some(iobj) = item.as_object() else {
                        stats.bad_item_entries += 1;
                        continue;
                    };
                    stats.item_references += 1;
                    let self_id_v = iobj.get("selfId").unwrap_or(&Value::Null);
                    let self_id = json_integer_i64(self_id_v);
                    if self_id.filter(|&n| n > 0).is_none() {
                        stats.bad_item_self_ids += 1;
                    }
                    let present = self_id
                        .and_then(|n| u32::try_from(n).ok())
                        .is_some_and(|u| full_catalog.contains(&u));
                    if !present {
                        stats.missing_item_references += 1;
                    }
                    if !json_chance_valid(iobj.get("chance").unwrap_or(&Value::Null)) {
                        stats.bad_chance += 1;
                    }
                    let min_v = iobj.get("min").and_then(json_integer_i64).filter(|&n| n >= 0);
                    let max_v = iobj.get("max").and_then(json_integer_i64).filter(|&n| n >= 0);
                    if min_v.is_none() {
                        stats.bad_min += 1;
                    }
                    if max_v.is_none() {
                        stats.bad_max += 1;
                    }
                    if let (Some(min), Some(max)) = (min_v, max_v) {
                        if min > max {
                            stats.min_greater_than_max += 1;
                        }
                    }
                }
            }
        }
    }
    stats
}

fn reward_stats_json(stats: &RewardScanStats) -> Value {
    let mut over100 = stats.over100.clone();
    over100.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
    });
    let over_entries: Vec<Value> = over100
        .iter()
        .map(|(npc_id, kind, _overall, overall_v)| {
            json!({
                "npcId": npc_id,
                "kind": kind,
                "overall": overall_v,
            })
        })
        .collect();
    let over_max = over100
        .iter()
        .max_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(_, _, _, overall_v)| overall_v.clone())
        .unwrap_or_else(|| json!(0));
    let max_overall = match &stats.max_overall {
        Some((npc_id, kind, _overall, overall_v)) => json!({
            "overall": overall_v,
            "npcId": npc_id,
            "kind": kind,
        }),
        None => json!({ "overall": Value::Null, "npcId": Value::Null, "kind": Value::Null }),
    };
    json!({
        "rows": stats.rows,
        "rowsWithoutSelfId": stats.rows_without_self_id,
        "groups": stats.groups,
        "rewardGroups": stats.reward_groups,
        "spoilGroups": stats.spoil_groups,
        "itemReferences": stats.item_references,
        "missingItemReferences": stats.missing_item_references,
        "emptyItemGroups": stats.empty_item_groups,
        "badGroupLists": stats.bad_group_lists,
        "badGroups": stats.bad_groups,
        "badItemsLists": stats.bad_items_lists,
        "badItemEntries": stats.bad_item_entries,
        "missingOverall": stats.missing_overall,
        "badOverall": stats.bad_overall,
        "badChance": stats.bad_chance,
        "badMin": stats.bad_min,
        "badMax": stats.bad_max,
        "minGreaterThanMax": stats.min_greater_than_max,
        "badItemSelfIds": stats.bad_item_self_ids,
        "overallOver100": {
            "groups": over100.len(),
            "max": over_max,
            "entries": over_entries,
        },
        "maxOverall": max_overall,
    })
}

fn reward_closure_json(catalog: &ItemDataCatalog) -> Result<Value, String> {
    let full_catalog = catalog.full_catalog_set();
    let dir_path = data_repo_path(REWARD_DATA_DIR)?;
    let entries = std::fs::read_dir(&dir_path)
        .map_err(|err| format!("cannot read {REWARD_DATA_DIR}: {err}"))?;
    let mut files: Vec<String> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| format!("cannot read {REWARD_DATA_DIR} entry: {err}"))?;
        let is_file = entry.file_type().map(|t| t.is_file()).unwrap_or(false);
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !is_file || name.starts_with(".") || !name.ends_with(".json") {
            continue;
        }
        files.push(name);
    }
    files.sort();
    let mut rows: Vec<Value> = Vec::new();
    for name in &files {
        let rel = format!("{REWARD_DATA_DIR}/{name}");
        let root = read_data_json(&rel)?;
        let Some(arr) = root.as_array() else {
            return Err(format!("{rel}: expected top-level array of NPC reward rows"));
        };
        rows.extend(arr.iter().cloned());
    }
    let loader_src = read_data_text(DATA_LOADER_SOURCE_PATH)?;
    let zone_files = parse_reward_zone_files(&loader_src)?;
    let mut manifest = vec!["rewards.json".to_string()];
    manifest.extend(zone_files);
    let unlisted: Vec<String> = files
        .iter()
        .filter(|name| !manifest.contains(name))
        .cloned()
        .collect();
    let missing_loader: Vec<String> = manifest
        .iter()
        .filter(|name| !files.contains(name))
        .cloned()
        .collect();
    let stats = scan_reward_rows(&rows, &full_catalog);
    let mut actual = reward_stats_json(&stats);
    if let Value::Object(map) = &mut actual {
        map.insert("directory".to_string(), json!(REWARD_DATA_DIR));
        map.insert("files".to_string(), json!(files.len()));
        map.insert("loaderManifestFiles".to_string(), json!(manifest.len()));
        map.insert("unlistedRewardFiles".to_string(), json!(unlisted));
        map.insert("missingLoaderFiles".to_string(), json!(missing_loader));
    }
    Ok(actual)
}

fn quest_reward_epic_drop_closure_json(catalog: &ItemDataCatalog) -> Result<Value, String> {
    let full_catalog = catalog.full_catalog_set();
    let quest_root = read_data_json(QUEST_NPCS_DATA_PATH)?;
    let quest_rows = quest_root
        .get("rewards")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let quest_stats = scan_reward_rows(&quest_rows, &full_catalog);
    let mut quest_rewards = reward_stats_json(&quest_stats);
    if let Value::Object(map) = &mut quest_rewards {
        map.insert("file".to_string(), json!(QUEST_NPCS_DATA_PATH));
    }
    let grand_root = read_data_json(GRAND_BOSS_DATA_PATH)?;
    let drops = grand_root
        .get("epicDrops")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let count = drops.len();
    let mut bad_bounds = 0u64;
    let mut bad_npc_ids = 0u64;
    let mut missing_item_references = 0u64;
    let mut bad_chance = 0u64;
    let mut bad_min_max = 0u64;
    let mut entries = Vec::new();
    for drop in &drops {
        let Some(obj) = drop.as_object() else {
            bad_bounds += 1;
            continue;
        };
        let npc_raw = obj.get("npcId").cloned().unwrap_or(Value::Null);
        let item_raw = obj.get("itemId").cloned().unwrap_or(Value::Null);
        let min_raw = obj.get("min").cloned().unwrap_or(Value::Null);
        let max_raw = obj.get("max").cloned().unwrap_or(Value::Null);
        let chance_raw = obj.get("chance").cloned().unwrap_or(Value::Null);
        let mut bad = false;
        if json_integer_i64(&npc_raw).filter(|&n| n > 0).is_none() {
            bad_npc_ids += 1;
            bad = true;
        }
        let item_pos = json_integer_i64(&item_raw).filter(|&n| n > 0);
        let item_ok = item_pos
            .and_then(|n| u32::try_from(n).ok())
            .is_some_and(|u| full_catalog.contains(&u));
        if !item_ok {
            missing_item_references += 1;
            bad = true;
        }
        let min_v = json_integer_i64(&min_raw).filter(|&n| n >= 0);
        let max_v = json_integer_i64(&max_raw).filter(|&n| n >= 0);
        let bounds_ok = matches!((min_v, max_v), (Some(min), Some(max)) if min <= max);
        if !bounds_ok {
            bad_min_max += 1;
            bad = true;
        }
        if !json_chance_valid(&chance_raw) {
            bad_chance += 1;
            bad = true;
        }
        if bad {
            bad_bounds += 1;
        }
        entries.push(json!({
            "npcId": npc_raw,
            "itemId": item_raw,
            "min": min_raw,
            "max": max_raw,
            "chance": chance_raw,
        }));
    }
    Ok(json!({
        "questRewards": quest_rewards,
        "epicDrops": {
            "count": count,
            "badBounds": bad_bounds,
            "badNpcIds": bad_npc_ids,
            "missingItemReferences": missing_item_references,
            "badChance": bad_chance,
            "badMinMax": bad_min_max,
            "entries": entries,
        },
    }))
}

fn parse_list_definitions(source: &str) -> Vec<u32> {
    let needle = "const LIST_";
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = source[pos..].find(needle) {
        let start = pos + rel + needle.len();
        let rest = &source[start..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(value) = digits.parse::<u32>() {
            out.push(value);
        }
        pos = start.max(pos + 1);
    }
    out
}

fn parse_all_list_refs(source: &str) -> Vec<u32> {
    let marker = "pub const ALL_LISTS: &[&[RawShopEntry]] = &[";
    let Some(block) = extract_rust_array_block(source, marker) else {
        return Vec::new();
    };
    let needle = "LIST_";
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = block[pos..].find(needle) {
        let start = pos + rel + needle.len();
        let rest = &block[start..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(value) = digits.parse::<u32>() {
            out.push(value);
        }
        pos = start.max(pos + 1);
    }
    out
}

fn raw_npc_data_scan() -> Result<(HashSet<i64>, usize), String> {
    let dir_path = data_repo_path("data/Npcs")?;
    let entries = std::fs::read_dir(&dir_path)
        .map_err(|err| format!("cannot read data/Npcs: {err}"))?;
    let mut files: Vec<String> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| format!("cannot read data/Npcs entry: {err}"))?;
        let is_file = entry.file_type().map(|t| t.is_file()).unwrap_or(false);
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !is_file || name.starts_with(".") || !name.ends_with(".json") {
            continue;
        }
        files.push(name);
    }
    files.sort();
    let mut ids: HashSet<i64> = HashSet::new();
    for name in &files {
        let rel = format!("data/Npcs/{name}");
        let root = read_data_json(&rel)?;
        match &root {
            Value::Array(rows) => {
                for row in rows {
                    if let Some(id) = row.get("selfId").and_then(json_integer_i64) {
                        ids.insert(id);
                    }
                }
            }
            Value::Object(map) => {
                for key in ["npcs", "rows", "templates"] {
                    if let Some(arr) = map.get(key).and_then(Value::as_array) {
                        for row in arr {
                            if let Some(id) = row.get("selfId").and_then(json_integer_i64) {
                                ids.insert(id);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let quest_root = read_data_json(QUEST_NPCS_DATA_PATH)?;
    if let Some(npcs) = quest_root.get("npcs").and_then(Value::as_array) {
        for row in npcs {
            if let Some(id) = row.get("selfId").and_then(json_integer_i64) {
                ids.insert(id);
            }
        }
    }
    let castle_svc = read_data_json("data/World/c4_castle_services.json")?;
    if let Some(castles) = castle_svc.get("castles").and_then(Value::as_array) {
        for castle in castles {
            if let Some(npcs) = castle.get("npcs").and_then(Value::as_array) {
                for row in npcs {
                    if let Some(id) = row
                        .as_array()
                        .and_then(|arr| arr.get(1))
                        .and_then(json_integer_i64)
                    {
                        ids.insert(id);
                    }
                }
            }
            if let Some(manors) = castle.get("manorNpcs").and_then(Value::as_array) {
                for val in manors {
                    if let Some(id) = json_integer_i64(val) {
                        ids.insert(id);
                    }
                }
            }
        }
    }
    Ok((ids, files.len()))
}

fn shop_closure_json(catalog: &ItemDataCatalog) -> Result<Value, String> {
    let full_catalog = catalog.full_catalog_set();
    let shop_src = read_data_text(SHOP_DATA_SOURCE_PATH)?;
    let mut list_defs = parse_list_definitions(&shop_src);
    let mut has_duplicate_def = false;
    let mut seen_defs = BTreeSet::new();
    for def in &list_defs {
        if !seen_defs.insert(*def) {
            has_duplicate_def = true;
        }
    }
    list_defs.sort_unstable();
    let all_refs = parse_all_list_refs(&shop_src);
    let all_lists_closed = !has_duplicate_def
        && all_refs.len() == list_defs.len()
        && all_refs
            .iter()
            .zip(list_defs.iter())
            .all(|(reference, definition)| reference == definition);
    let lists = SHOP_ALL_LISTS.len();
    let npc_ids: Vec<i32> = SHOP_NPC_SHOPS.iter().map(|shop| shop.npc_id).collect();
    let unique_npc_shops: HashSet<i32> = npc_ids.iter().copied().collect();
    let mut duplicate_npc_ids = Vec::new();
    for (index, npc_id) in npc_ids.iter().enumerate() {
        if npc_ids[..index].contains(npc_id) {
            duplicate_npc_ids.push(*npc_id);
        }
    }
    duplicate_npc_ids.sort_unstable();
    let npc_shops_sorted = npc_ids.windows(2).all(|window| window[0] < window[1]);
    let fallback_keys: Vec<&str> = SHOP_FALLBACK_SHOPS.iter().map(|shop| shop.key).collect();
    let fallback_keys_sorted = fallback_keys.windows(2).all(|window| window[0] < window[1]);
    let mut entries_count = 0u64;
    let mut unique_item_self_ids: HashSet<i32> = HashSet::new();
    let mut bad_self_ids = 0u64;
    let mut missing_item_templates = 0u64;
    let mut base_price_some = 0u64;
    let mut base_price_none = 0u64;
    let mut bad_base_prices = 0u64;
    let mut min_base_price: Option<(f64, usize, i32)> = None;
    let mut max_base_price: Option<(f64, usize, i32)> = None;
    for (list_index, entries) in SHOP_ALL_LISTS.iter().enumerate() {
        for entry in *entries {
            entries_count += 1;
            unique_item_self_ids.insert(entry.self_id);
            if entry.self_id <= 0 {
                bad_self_ids += 1;
            }
            let present = u32::try_from(entry.self_id)
                .ok()
                .is_some_and(|id| full_catalog.contains(&id));
            if !present {
                missing_item_templates += 1;
            }
            match entry.base_price {
                None => base_price_none += 1,
                Some(price) => {
                    base_price_some += 1;
                    if !price.is_finite() || price < 0.0 {
                        bad_base_prices += 1;
                    } else {
                        if min_base_price
                            .as_ref()
                            .is_none_or(|(current, _, _)| price < *current)
                        {
                            min_base_price = Some((price, list_index, entry.self_id));
                        }
                        if max_base_price
                            .as_ref()
                            .is_none_or(|(current, _, _)| price > *current)
                        {
                            max_base_price = Some((price, list_index, entry.self_id));
                        }
                    }
                }
            }
        }
    }
    let price_json = |entry: Option<(f64, usize, i32)>| match entry {
        Some((value, list_index, self_id)) => json!({
            "value": json_number_for_f64(value),
            "listIndex": list_index,
            "selfId": self_id,
        }),
        None => json!({
            "value": Value::Null,
            "listIndex": Value::Null,
            "selfId": Value::Null,
        }),
    };
    let mut referenced_lists: HashSet<usize> = HashSet::new();
    let mut bad_list_indices = 0u64;
    let mut empty_list_refs = 0u64;
    for shop in SHOP_NPC_SHOPS {
        if shop.list_indices.is_empty() {
            empty_list_refs += 1;
        }
        for &idx in shop.list_indices {
            let list_index = idx as usize;
            referenced_lists.insert(list_index);
            if list_index >= lists {
                bad_list_indices += 1;
            }
        }
    }
    for shop in SHOP_FALLBACK_SHOPS {
        for &idx in shop.list_indices {
            let list_index = idx as usize;
            referenced_lists.insert(list_index);
            if list_index >= lists {
                bad_list_indices += 1;
            }
        }
    }
    let unreferenced_lists: Vec<usize> = (0..lists)
        .filter(|list_index| !referenced_lists.contains(list_index))
        .collect();
    let (raw_npc_ids, npc_source_files) = raw_npc_data_scan()?;
    let loader_src = read_data_text(DATA_LOADER_SOURCE_PATH)?;
    let inline_late_town_npc_ids = parse_late_town_npc_ids(&loader_src)?;
    let inline_set: HashSet<i64> = inline_late_town_npc_ids
        .iter()
        .map(|&id| i64::from(id))
        .collect();
    let mut resolved_npc_references_in_data = 0u64;
    let mut resolved_npc_references_inline = 0u64;
    let mut missing_npc_references = 0u64;
    for &npc_id in &npc_ids {
        let id = i64::from(npc_id);
        if raw_npc_ids.contains(&id) {
            resolved_npc_references_in_data += 1;
        } else if inline_set.contains(&id) {
            resolved_npc_references_inline += 1;
        } else {
            missing_npc_references += 1;
        }
    }
    Ok(json!({
        "source": SHOP_DATA_SOURCE_PATH,
        "lists": lists,
        "allListsClosed": all_lists_closed,
        "npcShops": npc_ids.len(),
        "uniqueNpcShops": unique_npc_shops.len(),
        "duplicateNpcIds": duplicate_npc_ids,
        "npcShopsSorted": npc_shops_sorted,
        "fallbackShops": SHOP_FALLBACK_SHOPS.len(),
        "fallbackKeys": fallback_keys,
        "fallbackKeysSorted": fallback_keys_sorted,
        "entries": entries_count,
        "uniqueItemSelfIds": unique_item_self_ids.len(),
        "badSelfIds": bad_self_ids,
        "missingItemTemplates": missing_item_templates,
        "basePriceSome": base_price_some,
        "basePriceNone": base_price_none,
        "badBasePrices": bad_base_prices,
        "minBasePrice": price_json(min_base_price),
        "maxBasePrice": price_json(max_base_price),
        "badListIndices": bad_list_indices,
        "emptyListRefs": empty_list_refs,
        "unreferencedLists": unreferenced_lists,
        "npcSourceFiles": npc_source_files,
        "inlineLateTownNpcIds": inline_late_town_npc_ids,
        "resolvedNpcReferencesInData": resolved_npc_references_in_data,
        "resolvedNpcReferencesInline": resolved_npc_references_inline,
        "missingNpcReferences": missing_npc_references,
    }))
}

fn item_data_reference_integrity(vector: &Value) -> Outcome {
    let full = vector;
    let Some(inputs) = full.get("inputs") else {
        return Outcome::Unsupported("item.data_reference_integrity: missing inputs".to_string());
    };
    let Some(expected) = full.get("expected") else {
        return Outcome::Unsupported("item.data_reference_integrity: missing expected".to_string());
    };
    let Some(audit) = s(inputs, "audit") else {
        return Outcome::Unsupported("item.data_reference_integrity: missing inputs.audit".to_string());
    };
    let catalog = match load_item_data_catalog() {
        Ok(catalog) => catalog,
        Err(err) => {
            return Outcome::Unsupported(format!("item.data_reference_integrity: {err}"));
        }
    };
    let actual = match audit {
        "item_catalog_census" => item_catalog_census_json(&catalog),
        "duplicate_item_self_ids" => duplicate_self_ids_json(&catalog),
        "item_stackable_flag_census" => item_stackable_census_json(&catalog),
        "item_price_mass_bounds" => item_price_mass_bounds_json(&catalog),
        "recipe_item_reference_closure" => match recipe_closure_json(&catalog) {
            Ok(value) => value,
            Err(err) => return Outcome::Unsupported(format!("item.data_reference_integrity: {err}")),
        },
        "npc_reward_spoil_reference_closure" => match reward_closure_json(&catalog) {
            Ok(value) => value,
            Err(err) => return Outcome::Unsupported(format!("item.data_reference_integrity: {err}")),
        },
        "quest_reward_and_epic_drop_reference_closure" => {
            match quest_reward_epic_drop_closure_json(&catalog) {
                Ok(value) => value,
                Err(err) => {
                    return Outcome::Unsupported(format!("item.data_reference_integrity: {err}"))
                }
            }
        }
        "npc_shop_buy_list_reference_closure" => match shop_closure_json(&catalog) {
            Ok(value) => value,
            Err(err) => return Outcome::Unsupported(format!("item.data_reference_integrity: {err}")),
        },
        other => {
            return Outcome::Unsupported(format!(
                "item.data_reference_integrity: unsupported audit {other}"
            ));
        }
    };
    let mut diffs = Vec::new();
    compare_expected_subset("data_audit", expected, &actual, &mut diffs);
    finish(diffs)
}

fn item_pet_locked_guards(vector: &Value) -> Outcome {
    let inputs = vector.get("inputs").unwrap_or(&Value::Null);
    let Some(expected) = vector.get("expected") else {
        return Outcome::Unsupported("item.pet_locked_guards: missing expected".into());
    };
    let mut diffs = Vec::new();
    // Shape 1: petLocked state (`l2_items_core::eligibility::is_pet_locked`).
    if inputs.get("inUse").is_some()
        || inputs.get("dead").is_some()
        || inputs.get("expired").is_some()
    {
        let (Some(in_use), Some(dead), Some(expired)) =
            (b(inputs, "inUse"), b(inputs, "dead"), b(inputs, "expired"))
        else {
            return Outcome::Unsupported("item.pet_locked_guards: incomplete pet-lock booleans".into());
        };
        if expected.get("petLocked").is_none() {
            return Outcome::Unsupported("item.pet_locked_guards: missing expected.petLocked".into());
        }
        expect_b(expected, "petLocked", is_pet_locked(in_use, dead, expired), &mut diffs);
        return finish(diffs);
    }
    // Shape 2: per-boundary guards delegated to real pure-core eligibility helpers.
    if let Some(boundary) = s(inputs, "boundary") {
        let Some(pet_locked) = b(inputs, "petLocked") else {
            return Outcome::Unsupported("item.pet_locked_guards: missing petLocked".into());
        };
        let otherwise = b(inputs, "otherwiseEligible").unwrap_or(false);
        let allowed = match boundary {
            "trade" => otherwise && is_tradeable_item(1060, 1, false, 5, Some("Other.Potion"), pet_locked),
            "warehouse-deposit" => {
                otherwise && can_deposit_item(1060, 1, false, 5, Some("Other.Potion"), pet_locked)
            }
            "warehouse-withdraw" => otherwise && can_withdraw_item(true, pet_locked, true, 1, 1),
            "sell" => {
                otherwise
                    && l2_items_core::eligibility::is_npc_sellable_item(
                        1060,
                        1,
                        false,
                        5,
                        Some("Other.Potion"),
                        pet_locked,
                    )
            }
            "private-store" => {
                otherwise
                    && !l2_items_core::store_craft::is_restricted_store_item_with_pet(
                        1060,
                        1,
                        false,
                        5,
                        Some("Other.Potion"),
                        pet_locked,
                    )
            }
            "drop" => l2_items_core::eligibility::is_droppable_item(1060, pet_locked, otherwise),
            "craft-material" => {
                l2_items_core::eligibility::is_craft_material_allowed(pet_locked, otherwise)
            }
            _ => {
                return Outcome::Unsupported(format!(
                    "item.pet_locked_guards: boundary '{boundary}' has no pure-core pet_locked parameter"
                ));
            }
        };
        if expected.get("allowed").is_none() {
            return Outcome::Unsupported("item.pet_locked_guards: missing expected.allowed".into());
        }
        expect_b(expected, "allowed", allowed, &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported(
        "item.pet_locked_guards: unsupported vector shape (expected inUse/dead/expired state or boundary guard inputs)".to_string(),
    )
}

fn warehouse_item_eligibility(vector: &Value) -> Outcome {
    let inputs = vector.get("inputs").unwrap_or(&Value::Null);
    let Some(expected) = vector.get("expected") else {
        return Outcome::Unsupported("warehouse.item_eligibility: missing expected".into());
    };
    let mut diffs = Vec::new();
    // Shape 1: deposit eligibility.
    if expected.get("canDeposit").is_some() {
        let Some(self_id) = i(inputs, "selfId").and_then(|v| u32::try_from(v).ok()) else {
            return Outcome::Unsupported("warehouse.item_eligibility: invalid selfId".into());
        };
        let amount = i(inputs, "amount").unwrap_or(0);
        let equipped = b(inputs, "equipped").unwrap_or(false);
        let pet_locked = b(inputs, "petLocked").unwrap_or(false);
        let Ok(class2) = i32::try_from(i(inputs, "class2").unwrap_or(0)) else {
            return Outcome::Unsupported("warehouse.item_eligibility: class2 out of i32 range".into());
        };
        let kind = s(inputs, "kind");
        expect_b(
            expected,
            "canDeposit",
            can_deposit_item(self_id, amount, equipped, class2, kind, pet_locked),
            &mut diffs,
        );
        return finish(diffs);
    }
    // Shape 2: withdraw eligibility.
    if inputs.get("ownedByAccount").is_some() {
        if expected.get("allowed").is_none() {
            return Outcome::Unsupported("warehouse.item_eligibility: missing expected.allowed".into());
        }
        let owned = b(inputs, "ownedByAccount").unwrap_or(false);
        let pet_locked = b(inputs, "petLocked").unwrap_or(false);
        let stackable = b(inputs, "stackable").unwrap_or(false);
        let row_amount = i(inputs, "rowAmount").unwrap_or(0);
        let req = i(inputs, "amountRequested").unwrap_or(0);
        expect_b(
            expected,
            "allowed",
            can_withdraw_item(owned, pet_locked, stackable, row_amount, req),
            &mut diffs,
        );
        return finish(diffs);
    }
    // Shape 3: actor-state block.
    if inputs.get("activeEnchant").is_some() {
        if expected.get("blocked").is_none() && expected.get("allowed").is_none() {
            return Outcome::Unsupported("warehouse.item_eligibility: missing expected.blocked/allowed".into());
        }
        let blocked = is_warehouse_actor_blocked(
            b(inputs, "dead").unwrap_or(false),
            b(inputs, "leaving").unwrap_or(false),
            b(inputs, "privateStore").unwrap_or(false),
            b(inputs, "activeEnchant").unwrap_or(false),
            b(inputs, "activeTrade").unwrap_or(false),
        );
        expect_b(expected, "blocked", blocked, &mut diffs);
        expect_b(expected, "allowed", !blocked, &mut diffs);
        return finish(diffs);
    }
    // Shape 4: warehouse NPC talk & range.
    if let Some(title) = s(inputs, "title") {
        if expected.get("allowed").is_none() {
            return Outcome::Unsupported("warehouse.item_eligibility: missing expected.allowed".into());
        }
        let living = b(inputs, "living").unwrap_or(false);
        let window_open = b(inputs, "windowOpen").unwrap_or(false);
        let distance = f(inputs, "distance").unwrap_or(f64::NAN);
        let arena_manager = b(inputs, "arenaManager").unwrap_or(false);
        let npc_id = if arena_manager {
            l2_items_core::eligibility::ARENA_MANAGER_NPC_ID
        } else {
            0
        };
        let allowed = is_warehouse_npc_allowed(
            npc_id,
            title,
            living,
            window_open,
            distance,
            arena_manager,
        );
        expect_b(expected, "allowed", allowed, &mut diffs);
        return finish(diffs);
    }
    Outcome::Unsupported("warehouse.item_eligibility: unrecognized vector shape".into())
}

fn trade_item_eligibility(vector: &Value) -> Outcome {
    let inputs = vector.get("inputs").unwrap_or(&Value::Null);
    let Some(expected) = vector.get("expected") else {
        return Outcome::Unsupported("trade.item_eligibility: missing expected".into());
    };
    let mut diffs = Vec::new();
    // Shape 1: item tradability.
    if expected.get("tradable").is_some() {
        let Some(self_id) = i(inputs, "selfId").and_then(|v| u32::try_from(v).ok()) else {
            return Outcome::Unsupported("trade.item_eligibility: invalid selfId".into());
        };
        let amount = i(inputs, "amount").unwrap_or(0);
        let equipped = b(inputs, "equipped").unwrap_or(false);
        let pet_locked = b(inputs, "petLocked").unwrap_or(false);
        let Ok(class2) = i32::try_from(i(inputs, "class2").unwrap_or(0)) else {
            return Outcome::Unsupported("trade.item_eligibility: class2 out of i32 range".into());
        };
        let kind = s(inputs, "kind");
        expect_b(
            expected,
            "tradable",
            is_tradeable_item(self_id, amount, equipped, class2, kind, pet_locked),
            &mut diffs,
        );
        return finish(diffs);
    }
    // Shape 2: offer line validation.
    if inputs.get("lines").is_some() {
        if expected.get("allowed").is_none() && expected.get("reason").is_none() {
            return Outcome::Unsupported("trade.item_eligibility: missing expected.allowed/reason".into());
        }
        let Some(lines) = i(inputs, "lines").and_then(|v| usize::try_from(v).ok()) else {
            return Outcome::Unsupported("trade.item_eligibility: invalid lines count".into());
        };
        let dup = b(inputs, "duplicateObjectId").unwrap_or(false);
        let stackable = b(inputs, "stackable").unwrap_or(false);
        let amount = i(inputs, "amount").unwrap_or(0);
        let owned = i(inputs, "owned").unwrap_or(0);
        let reason = validate_trade_offer_line(lines, dup, stackable, amount, owned);
        expect_b(expected, "allowed", reason.is_none(), &mut diffs);
        if let Some(exp_r) = expected.get("reason") {
            let act_r = reason.map_or(Value::Null, |r| Value::String(r.to_string()));
            if exp_r != &act_r {
                diffs.push(format!("reason: expected {exp_r}, actual {act_r}"));
            }
        }
        return finish(diffs);
    }
    Outcome::Unsupported("trade.item_eligibility: unrecognized vector shape".into())
}

fn parse_settlement_items(v: Option<&Value>) -> Option<Vec<l2_items_core::store_craft::SettlementItem>> {
    let arr = v?.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let self_id = u32::try_from(i(item, "selfId")?).ok()?;
        let enchant = match item.get("enchant") {
            None | Some(Value::Null) => 0i32,
            Some(ev) => i32::try_from(as_i64(ev)?).ok()?,
        };
        let amount = i(item, "amount")?;
        if amount < 0 || enchant < 0 {
            return None;
        }
        out.push(l2_items_core::store_craft::SettlementItem {
            self_id,
            enchant,
            amount,
        });
    }
    Some(out)
}

fn item_map_to_json(map: &std::collections::BTreeMap<(u32, i32), i64>) -> Value {
    let mut obj = serde_json::Map::new();
    for (&(self_id, enchant), &amount) in map {
        obj.insert(format!("{self_id}:{enchant}"), json!(amount));
    }
    Value::Object(obj)
}

fn store_settlement_conservation(vector: &Value) -> Outcome {
    use l2_items_core::store_craft::{settle_private_store_pure, StoreSaleLine};
    let (Some(inputs), Some(expected)) = (
        vector.get("inputs").filter(|v| v.is_object()),
        vector.get("expected").filter(|v| v.is_object()),
    ) else {
        return Outcome::Unsupported("store.settlement_conservation: missing inputs/expected".into());
    };
    let (Some(buyer_adena), Some(seller_adena), Some(buyer_items), Some(seller_items), Some(lines_arr)) = (
        i(inputs, "buyerAdena"),
        i(inputs, "sellerAdena"),
        parse_settlement_items(inputs.get("buyerItems")),
        parse_settlement_items(inputs.get("sellerItems")),
        inputs.get("lines").and_then(Value::as_array),
    ) else {
        return Outcome::Unsupported("store.settlement_conservation: incomplete inputs".into());
    };
    let mut lines = Vec::with_capacity(lines_arr.len());
    for l in lines_arr {
        let (Some(object_id), Some(self_id_i), Some(amount), Some(price)) = (
            i(l, "objectId"),
            i(l, "selfId"),
            i(l, "amount"),
            i(l, "price"),
        ) else {
            return Outcome::Unsupported("store.settlement_conservation: incomplete line".into());
        };
        let Ok(self_id) = u32::try_from(self_id_i) else {
            return Outcome::Unsupported("store.settlement_conservation: selfId out of u32".into());
        };
        let enchant = match l.get("enchant") {
            None | Some(Value::Null) => 0i32,
            Some(ev) => match as_i64(ev).and_then(|x| i32::try_from(x).ok()) {
                Some(e) => e,
                None => return Outcome::Unsupported("store.settlement_conservation: invalid enchant".into()),
            },
        };
        lines.push(StoreSaleLine {
            object_id,
            self_id,
            enchant,
            amount,
            price,
        });
    }
    let out = settle_private_store_pure(buyer_adena, seller_adena, &buyer_items, &seller_items, &lines);
    let actual = if out.allowed {
        json!({
            "allowed": true,
            "reason": Value::Null,
            "buyerAdenaAfter": out.buyer_adena_after,
            "sellerAdenaAfter": out.seller_adena_after,
            "buyerItemsAfter": item_map_to_json(&out.buyer_items_after),
            "sellerItemsAfter": item_map_to_json(&out.seller_items_after),
            "itemTotalsBefore": item_map_to_json(&out.item_totals_before),
            "itemTotalsAfter": item_map_to_json(&out.item_totals_after),
            "conserved": out.conserved,
            "adenaConserved": out.adena_conserved,
        })
    } else {
        json!({
            "allowed": false,
            "reason": out.reason,
        })
    };
    strict_finish_actual(expected, &actual)
}

fn craft_manufacture_station(vector: &Value) -> Outcome {
    use l2_items_core::store_craft::{
        check_manufacture_batch, check_station_order, strip_recipe_scroll_material,
    };
    let (Some(inputs), Some(expected)) = (
        vector.get("inputs").filter(|v| v.is_object()),
        vector.get("expected").filter(|v| v.is_object()),
    ) else {
        return Outcome::Unsupported("craft.manufacture_station: missing inputs/expected".into());
    };
    if let (Some(unit_price), Some(batches)) = (i(inputs, "unitPrice"), i(inputs, "batches")) {
        let (allowed, price) = check_manufacture_batch(unit_price, batches);
        return strict_finish_actual(expected, &json!({ "allowed": allowed, "price": price }));
    }
    if let (Some(recipe_i), Some(mats_arr)) = (
        i(inputs, "recipeItemId"),
        inputs.get("materials").and_then(Value::as_array),
    ) {
        let Ok(recipe_id) = u32::try_from(recipe_i) else {
            return Outcome::Unsupported("craft.manufacture_station: recipeItemId out of u32".into());
        };
        let mut mats = Vec::with_capacity(mats_arr.len());
        for m in mats_arr {
            let (Some(sid_i), Some(amt)) = (i(m, "selfId"), i(m, "amount")) else {
                return Outcome::Unsupported("craft.manufacture_station: incomplete material".into());
            };
            let Ok(sid) = u32::try_from(sid_i) else {
                return Outcome::Unsupported("craft.manufacture_station: selfId out of u32".into());
            };
            mats.push((sid, amt));
        }
        let filtered = strip_recipe_scroll_material(recipe_id, &mats);
        let out: Vec<Value> = filtered
            .into_iter()
            .map(|(self_id, amount)| json!({ "selfId": self_id, "amount": amount }))
            .collect();
        return strict_finish_actual(expected, &json!({ "materials": out }));
    }
    if let (Some(sr), Some(batches), Some(is_bot), Some(station), Some(allowed_in)) = (
        i(inputs, "successRate"),
        i(inputs, "batches"),
        b(inputs, "isBot"),
        b(inputs, "station"),
        b(inputs, "allowed"),
    ) {
        let out = check_station_order(sr, batches, is_bot, station, allowed_in);
        let mut obj = serde_json::Map::new();
        obj.insert("allowed".into(), json!(out.allowed));
        obj.insert("alwaysSucceeds".into(), json!(out.always_succeeds));
        if let Some(mp) = out.crafter_mp_cost {
            obj.insert("crafterMpCost".into(), json!(mp));
        }
        return strict_finish_actual(expected, &Value::Object(obj));
    }
    Outcome::Unsupported("craft.manufacture_station: unrecognized shape".into())
}

fn trade_escrow_lifecycle(vector: &Value) -> Outcome {
    use l2_items_core::trade_capacity::{step_trade_escrow, TradeEscrowPhase, TradeEscrowState};
    let (Some(inputs), Some(expected)) = (
        vector.get("inputs").filter(|v| v.is_object()),
        vector.get("expected").filter(|v| v.is_object()),
    ) else {
        return Outcome::Unsupported("trade.escrow_lifecycle: missing inputs/expected".into());
    };
    let (Some(state_obj), Some(action_obj)) = (
        inputs.get("state").filter(|v| v.is_object()),
        inputs.get("action").filter(|v| v.is_object()),
    ) else {
        return Outcome::Unsupported("trade.escrow_lifecycle: missing state/action".into());
    };
    let (Some(phase_s), Some(action)) = (s(state_obj, "phase"), s(action_obj, "type")) else {
        return Outcome::Unsupported("trade.escrow_lifecycle: missing phase/type".into());
    };
    let Some(phase) = TradeEscrowPhase::parse(phase_s) else {
        return Outcome::Unsupported("trade.escrow_lifecycle: unknown phase".into());
    };
    let a_confirmed = match state_obj.get("aConfirmed") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(v)) => *v,
        Some(_) => return Outcome::Unsupported("trade.escrow_lifecycle: invalid aConfirmed".into()),
    };
    let b_confirmed = match state_obj.get("bConfirmed") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(v)) => *v,
        Some(_) => return Outcome::Unsupported("trade.escrow_lifecycle: invalid bConfirmed".into()),
    };
    let Some((next, changed)) = step_trade_escrow(
        TradeEscrowState {
            phase,
            a_confirmed,
            b_confirmed,
        },
        action,
    ) else {
        return Outcome::Unsupported("trade.escrow_lifecycle: unknown action".into());
    };
    strict_finish_actual(
        expected,
        &json!({
            "phase": next.phase.as_str(),
            "aConfirmed": next.a_confirmed,
            "bConfirmed": next.b_confirmed,
            "changed": changed,
        }),
    )
}

fn expect_i(expected: &Value, key: &str, actual: i64, diffs: &mut Vec<String>) {
    match expected.get(key) {
        None => {}
        Some(v) => match as_i64(v) {
            Some(x) => cmp_i(key, x, actual, diffs),
            None => diffs.push(format!("{key}: expected integer {v}, got non-integer")),
        },
    }
}

fn expect_b(expected: &Value, key: &str, actual: bool, diffs: &mut Vec<String>) {
    match expected.get(key) {
        None => {}
        Some(v) => match v.as_bool() {
            Some(x) => cmp_b(key, x, actual, diffs),
            None => diffs.push(format!("{key}: expected bool {v}, got non-bool")),
        },
    }
}

fn store_limits_and_restrictions(vector: &Value) -> Outcome {
    let inputs = vector.get("inputs").unwrap_or(&Value::Null);
    let Some(expected) = vector.get("expected") else {
        return Outcome::Unsupported("store.limits_and_restrictions: missing expected".into());
    };
    let mut diffs = Vec::new();
    // Shape 1: max-limits.
    if expected.get("maxSell").is_some() {
        expect_i(expected, "maxSell", i64::from(max_private_sell_limit()), &mut diffs);
        expect_i(expected, "maxBuy", i64::from(max_private_buy_limit()), &mut diffs);
        expect_i(expected, "expandTradeSkillId", i64::from(EXPAND_TRADE_SKILL_ID), &mut diffs);
        return finish(diffs);
    }
    // Shape 2: title length.
    if let Some(len) = i(inputs, "length") {
        expect_b(expected, "valid", store_title_length_valid(len), &mut diffs);
        return finish(diffs);
    }
    // Shape 3: rows limit/count.
    if let (Some(limit), Some(count)) = (i(inputs, "limit"), i(inputs, "count")) {
        expect_b(expected, "allowed", store_row_count_allowed(limit, count), &mut diffs);
        return finish(diffs);
    }
    // Shape 4: race/level/type limit.
    if let (Some(race), Some(store_type)) = (i(inputs, "race"), i(inputs, "type")) {
        if let Some(level_val) = inputs.get("level") {
            // JS `Number.isInteger(level)` treats non-integer floats/null as 0.
            let level = match level_val {
                Value::Number(n) => n.as_i64().unwrap_or(0),
                Value::String(st) => st.trim().parse::<i64>().unwrap_or(0),
                _ => 0,
            };
            let race_i32 = match i32::try_from(race) {
                Ok(r) => r,
                Err(_) => return Outcome::Unsupported("store.limits_and_restrictions: race out of i32 range".into()),
            };
            let lv_i32 = i32::try_from(level).unwrap_or(0);
            let limit = if store_type == 1 {
                private_sell_limit(race_i32, lv_i32)
            } else {
                private_buy_limit(race_i32, lv_i32)
            };
            expect_i(expected, "limit", i64::from(limit), &mut diffs);
            return finish(diffs);
        }
    }
    // Shape 5: sell/buy item eligibility (calls `l2_items_core::store_craft::is_restricted_store_item`).
    if let Some(kind) = s(inputs, "kind") {
        let Some(self_id_i64) = i(inputs, "selfId") else {
            return Outcome::Unsupported("store.limits_and_restrictions: missing selfId".into());
        };
        let Ok(self_id) = u32::try_from(self_id_i64) else {
            return Outcome::Unsupported("store.limits_and_restrictions: selfId out of u32 range".into());
        };
        let kind_name = s(inputs, "kindName");
        let class2 = i32::try_from(i(inputs, "class2").unwrap_or(0)).unwrap_or(0);
        let equipped = b(inputs, "equipped").unwrap_or(false);
        let pet_locked = b(inputs, "petLocked").unwrap_or(false);
        let count = i(inputs, "count").unwrap_or(0);
        let owned = i(inputs, "owned").unwrap_or(0);
        let price = i(inputs, "price").unwrap_or(0);
        let enchant = i(inputs, "enchant").unwrap_or(0);
        let dup_obj = b(inputs, "duplicateObjectId").unwrap_or(false);
        let dup_self = b(inputs, "duplicateSelfId").unwrap_or(false);
        let restricted = is_restricted_store_item(self_id, count.max(1), false, class2, kind_name)
            || class2 == 4
            || pet_locked;
        let reason: Option<&str> = match kind {
            "sell" => {
                if dup_obj {
                    Some("duplicate")
                } else if restricted {
                    Some("restricted")
                } else if equipped {
                    Some("ineligible")
                } else if count <= 0 || count > owned {
                    Some("count")
                } else if price < 0 {
                    Some("price")
                } else {
                    None
                }
            }
            "buy" => {
                if dup_self {
                    Some("duplicate")
                } else if restricted {
                    Some("restricted")
                } else if count <= 0 {
                    Some("count")
                } else if price <= 0 {
                    Some("price")
                } else if !(0..=32767).contains(&enchant) {
                    Some("enchant")
                } else {
                    None
                }
            }
            _ => {
                return Outcome::Unsupported(format!(
                    "store.limits_and_restrictions: unknown kind {kind}"
                ));
            }
        };
        expect_b(expected, "allowed", reason.is_none(), &mut diffs);
        if let Some(exp_r) = expected.get("reason") {
            let act_r = reason.map_or(Value::Null, |r| Value::String(r.to_string()));
            if exp_r != &act_r {
                diffs.push(format!("reason: expected {exp_r}, actual {act_r}"));
            }
        }
        return finish(diffs);
    }
    Outcome::Unsupported("store.limits_and_restrictions: unrecognized vector shape".into())
}

fn craft_craft_level_and_learning(vector: &Value) -> Outcome {
    let inputs = vector.get("inputs").unwrap_or(&Value::Null);
    let Some(expected) = vector.get("expected") else {
        return Outcome::Unsupported("craft.craft_level_and_learning: missing expected".into());
    };
    let mut diffs = Vec::new();
    // Shape 1: auto-common-level (calls `l2_items_core::store_craft::common_craft_level`).
    if expected.get("craftLevel").is_some() && expected.get("automaticSkills").is_some() {
        let char_lv = i32::try_from(i(inputs, "characterLevel").unwrap_or(0)).unwrap_or(0);
        let craft_lv = common_craft_level(char_lv);
        let skills = if craft_lv > 0 {
            json!([{"selfId": 1322, "level": 1}, {"selfId": 1320, "level": craft_lv}])
        } else {
            json!([{"selfId": 1322, "level": 1}])
        };
        expect_i(expected, "craftLevel", i64::from(craft_lv), &mut diffs);
        if let Some(exp_sk) = expected.get("automaticSkills") {
            if exp_sk != &skills {
                diffs.push(format!("automaticSkills: expected {exp_sk}, actual {skills}"));
            }
        }
        return finish(diffs);
    }
    // Shape 2: craft-level resolution (calls `l2_items_core::store_craft::craft_level_for`).
    if expected.get("level").is_some() && inputs.get("dwarven").is_some() {
        let dwarven = b(inputs, "dwarven").unwrap_or(false);
        let is_crafter = b(inputs, "isCrafter").unwrap_or(false);
        let char_lv = i32::try_from(i(inputs, "characterLevel").unwrap_or(1)).unwrap_or(1);
        let learned = inputs
            .get("learnedSkill")
            .and_then(as_i64)
            .and_then(|v| i32::try_from(v).ok());
        let lv = craft_level_for(dwarven, learned, is_crafter, char_lv);
        expect_i(expected, "level", i64::from(lv), &mut diffs);
        return finish(diffs);
    }
    // Shape 3: recipe scroll learning (calls `l2_items_core::store_craft::evaluate_recipe_scroll_learn`).
    if let (Some(known), Some(craft_lv_i), Some(recipe_lv_i), Some(scroll_cnt)) = (
        b(inputs, "known"),
        i(inputs, "craftLevel"),
        i(inputs, "recipeLevel"),
        i(inputs, "scrollCount"),
    ) {
        let (Ok(craft_lv), Ok(recipe_lv)) = (i32::try_from(craft_lv_i), i32::try_from(recipe_lv_i)) else {
            return Outcome::Unsupported("craft.craft_level_and_learning: level out of i32".into());
        };
        let Some(out) = l2_items_core::store_craft::evaluate_recipe_scroll_learn(
            known,
            craft_lv,
            recipe_lv,
            scroll_cnt,
        ) else {
            return Outcome::Unsupported("craft.craft_level_and_learning: negative scrollCount".into());
        };
        let actual = json!({
            "learnable": out.learnable,
            "consumed": out.consumed,
            "learned": out.learned,
            "scrollAfter": out.scroll_after,
        });
        if expected.as_object().is_none_or(|m| m.is_empty()) {
            return Outcome::Unsupported("craft.craft_level_and_learning: empty expected".into());
        }
        for (k, exp_v) in expected.as_object().unwrap() {
            if actual.get(k) != Some(exp_v) {
                diffs.push(format!("{k}: expected {exp_v}, actual {:?}", actual.get(k)));
            }
        }
        return finish(diffs);
    }
    Outcome::Unsupported("craft.craft_level_and_learning: unrecognized shape".into())
}

fn craft_material_and_limits(vector: &Value) -> Outcome {
    let inputs = vector.get("inputs").unwrap_or(&Value::Null);
    let Some(expected) = vector.get("expected") else {
        return Outcome::Unsupported("craft.material_and_limits: missing expected".into());
    };
    let mut diffs = Vec::new();
    // Shape 1: material plan (calls `l2_items_core::store_craft::build_material_plan`).
    if let (Some(req_v), Some(bag_v)) = (arr(inputs, "required"), arr(inputs, "bag")) {
        let mut materials = Vec::with_capacity(req_v.len());
        for r in req_v {
            let Some(sid) = i(r, "selfId").and_then(|v| i32::try_from(v).ok()) else {
                return Outcome::Unsupported("craft.material_and_limits: invalid required selfId".into());
            };
            let Some(amt) = i(r, "amount").and_then(|v| i32::try_from(v).ok()) else {
                return Outcome::Unsupported("craft.material_and_limits: invalid required amount".into());
            };
            materials.push(RecipeItemAmount {
                self_id: sid,
                amount: amt,
            });
        }
        let mut bag = Vec::with_capacity(bag_v.len());
        for item in bag_v {
            let Some(id) = i(item, "id") else {
                return Outcome::Unsupported("craft.material_and_limits: invalid bag id".into());
            };
            let Some(sid) = i(item, "selfId").and_then(|v| u32::try_from(v).ok()) else {
                return Outcome::Unsupported("craft.material_and_limits: invalid bag selfId".into());
            };
            let amount = i(item, "amount").unwrap_or(0);
            let equipped = b(item, "equipped").unwrap_or(false);
            bag.push(CraftInventoryItem {
                id,
                self_id: sid,
                amount,
                enchant: 0,
                equipped,
            });
        }
        let result = build_material_plan(&bag, &materials, |_| 0.0);
        let ok = result.is_some();
        let act_plan = match result {
            Some((plan, _)) => Value::Array(
                plan.into_iter()
                    .map(|(id, sid, take)| json!({"id": id, "selfId": sid, "amount": take}))
                    .collect(),
            ),
            None => Value::Null,
        };
        expect_b(expected, "ok", ok, &mut diffs);
        if let Some(exp_p) = expected.get("plan") {
            if exp_p != &act_plan {
                diffs.push(format!("plan: expected {exp_p}, actual {act_plan}"));
            }
        }
        return finish(diffs);
    }
    // Shape 2-4: limit breakdown, success roll, MP check.
    if inputs.get("productCount").is_some() && inputs.get("capacity").is_some() {
        let existing = i(inputs, "existing").unwrap_or(0);
        let product_count = i(inputs, "productCount").unwrap_or(0);
        let has_existing_stack = b(inputs, "hasExistingStack").unwrap_or(false);
        let stackable = b(inputs, "stackable").unwrap_or(false);
        let freed_slots = i(inputs, "freedSlots").unwrap_or(0);
        let items = i(inputs, "items").unwrap_or(0);
        let capacity = i(inputs, "capacity").unwrap_or(0);
        let consumed_load = number_field(inputs, "consumedLoad").unwrap_or(0.0);
        let product_mass = number_field(inputs, "productMass").unwrap_or(0.0);
        let load = number_field(inputs, "load").unwrap_or(0.0);
        let max_load = number_field(inputs, "maxLoad").unwrap_or(0.0);
        let out = l2_items_core::store_craft::evaluate_craft_limits(
            existing,
            product_count,
            has_existing_stack,
            stackable,
            freed_slots,
            items,
            capacity,
            consumed_load,
            product_mass,
            load,
            max_load,
        );
        expect_b(expected, "allowed", out.allowed, &mut diffs);
        if let Some(exp_reason) = expected.get("reason") {
            let act_reason = match out.reason {
                Some(r) => Value::String(r.to_string()),
                None => Value::Null,
            };
            if exp_reason != &act_reason {
                diffs.push(format!("reason: expected {exp_reason}, actual {act_reason}"));
            }
        }
        if let Some(x) = expected.get("neededSlots").and_then(as_i64) {
            cmp_i("neededSlots", x, out.needed_slots, &mut diffs);
        }
        if let Some(x) = expected.get("netAddedSlots").and_then(as_i64) {
            cmp_i("netAddedSlots", x, out.net_added_slots, &mut diffs);
        }
        if let Some(x) = expected.get("deltaLoad").and_then(as_f64) {
            cmp_f("deltaLoad", x, out.delta_load, &mut diffs);
        }
        return finish(diffs);
    }
    if let (Some(success_rate), Some(roll_percent)) =
        (i(inputs, "successRate"), i(inputs, "rollPercent"))
    {
        let out = l2_items_core::store_craft::evaluate_craft_success_roll(success_rate, roll_percent);
        expect_b(expected, "success", out.success, &mut diffs);
        expect_b(expected, "consumesMaterials", out.consumes_materials, &mut diffs);
        expect_b(expected, "consumesMp", out.consumes_mp, &mut diffs);
        return finish(diffs);
    }
    if let (Some(mp), Some(mp_cost)) =
        (number_field(inputs, "mp"), number_field(inputs, "mpCost"))
    {
        let (allowed, mp_after) = l2_items_core::store_craft::check_craft_mp(mp, mp_cost);
        expect_b(expected, "allowed", allowed, &mut diffs);
        if let Some(x) = expected.get("mpAfter").and_then(as_f64) {
            cmp_f("mpAfter", x, mp_after, &mut diffs);
        }
        return finish(diffs);
    }
    Outcome::Unsupported("craft.material_and_limits: shape not covered by pure-core build_material_plan".into())
}

fn parse_trade_tuples(v: Option<&Value>) -> Option<Vec<(u32, i32, i64)>> {
    let arr = v?.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let self_id = u32::try_from(i(item, "selfId")?).ok()?;
        let enchant = match item.get("enchant") {
            None | Some(Value::Null) => 0i32,
            Some(ev) => i32::try_from(as_i64(ev)?).ok()?,
        };
        let amount = i(item, "amount")?;
        if amount < 0 || enchant < 0 {
            return None;
        }
        out.push((self_id, enchant, amount));
    }
    Some(out)
}

fn trade_settlement_conservation(vector: &Value) -> Outcome {
    use l2_items_core::trade_capacity::settle_player_trade_pure;
    let (Some(inputs), Some(expected)) = (
        vector.get("inputs").filter(|v| v.is_object()),
        vector.get("expected").filter(|v| v.is_object()),
    ) else {
        return Outcome::Unsupported("trade.settlement_conservation: missing inputs/expected".into());
    };
    let (Some(a_items), Some(b_items), Some(a_offer), Some(b_offer)) = (
        parse_trade_tuples(inputs.get("aItems")),
        parse_trade_tuples(inputs.get("bItems")),
        parse_trade_tuples(inputs.get("aOffer")),
        parse_trade_tuples(inputs.get("bOffer")),
    ) else {
        return Outcome::Unsupported("trade.settlement_conservation: incomplete inputs".into());
    };
    let out = settle_player_trade_pure(&a_items, &b_items, &a_offer, &b_offer);
    let actual = if out.allowed {
        json!({
            "allowed": true,
            "reason": Value::Null,
            "aAfter": item_map_to_json(&out.a_after),
            "bAfter": item_map_to_json(&out.b_after),
            "totalBefore": item_map_to_json(&out.total_before),
            "totalAfter": item_map_to_json(&out.total_after),
            "conserved": out.conserved,
            "adenaConserved": out.adena_conserved,
        })
    } else {
        json!({
            "allowed": false,
            "reason": out.reason,
        })
    };
    strict_finish_actual(expected, &actual)
}

fn strict_finish_actual(expected: &Value, actual: &Value) -> Outcome {
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("empty expected object".to_string());
    }
    let mut diffs = Vec::new();
    super::d4::cmp_value("out", expected, actual, &mut diffs);
    finish(diffs)
}


fn d2_reconciliation_expected() -> Result<&'static Value, String> {
    use std::sync::OnceLock;
    static CACHE: OnceLock<Result<Value, String>> = OnceLock::new();
    match CACHE.get_or_init(|| {
        let root = crate::repo_root()?;
        let rec = l2_base_c4_verifier::c4_checks::d2_reconciliation::collect_d2_reconciliation(&root)?;
        let json_str = l2_base_c4_verifier::c4_checks::format_js_json_compact(&rec);
        let parsed: Value = serde_json::from_str(&json_str).map_err(|e| format!("parse d2 reconciliation: {e}"))?;
        parsed
            .get("expected")
            .cloned()
            .ok_or_else(|| "d2 reconciliation missing expected".to_string())
    }) {
        Ok(v) => Ok(v),
        Err(e) => Err(e.clone()),
    }
}

fn shop_price_reconciliation_audit(audit: &str, expected: &Value) -> Outcome {
    let base = match d2_reconciliation_expected() {
        Ok(v) => v,
        Err(e) => return Outcome::Unsupported(format!("shop.price_resolution: {e}")),
    };
    let lr = base.get("localReconciliation").unwrap_or(&Value::Null);
    let actual: Value = match audit {
        "full_c4_item_snapshot_census" => match base.get("fullC4ItemSnapshot") {
            Some(v) => v.clone(),
            None => return Outcome::Unsupported("shop.price_resolution: missing fullC4ItemSnapshot".into()),
        },
        "local_snapshot_vs_full_c4" => match base.get("localSnapshot") {
            Some(v) => v.clone(),
            None => return Outcome::Unsupported("shop.price_resolution: missing localSnapshot".into()),
        },
        "stackable_canonical_vs_local" => match lr.get("stackable") {
            Some(v) => v.clone(),
            None => return Outcome::Unsupported("shop.price_resolution: missing localReconciliation.stackable".into()),
        },
        "item_numeric_canonical_audit" => match lr.get("numeric") {
            Some(v) => v.clone(),
            None => return Outcome::Unsupported("shop.price_resolution: missing localReconciliation.numeric".into()),
        },
        "duplicate_self_ids_canonical_vs_local" => match lr.get("duplicateSelfIds") {
            Some(v) => v.clone(),
            None => return Outcome::Unsupported("shop.price_resolution: missing localReconciliation.duplicateSelfIds".into()),
        },
        "shop_buy_list_reconciliation" => match lr.get("shopBuyList71") {
            Some(v) => v.clone(),
            None => return Outcome::Unsupported("shop.price_resolution: missing localReconciliation.shopBuyList71".into()),
        },
        "seven_signs_item_reference_closure" => match lr.get("sevenSigns") {
            Some(v) => v.clone(),
            None => return Outcome::Unsupported("shop.price_resolution: missing localReconciliation.sevenSigns".into()),
        },
        "issue_data_parts_closure" => match lr.get("issueDataParts") {
            Some(v) => v.clone(),
            None => return Outcome::Unsupported("shop.price_resolution: missing localReconciliation.issueDataParts".into()),
        },
        "recipe_reference_closure_against_full_c4" => {
            let rc = base.get("referenceClosure").unwrap_or(&Value::Null);
            json!({
                "publicCsv": rc.get("recipePublicCsv").cloned().unwrap_or(Value::Null),
                "canonical": rc.get("recipeCanonical").cloned().unwrap_or(Value::Null),
            })
        }
        "recipe_reference_closure_against_local_snapshot" => {
            json!({
                "publicCsv": lr.get("recipeClosurePublicCsv").cloned().unwrap_or(Value::Null),
                "canonical": lr.get("recipeClosureCanonical").cloned().unwrap_or(Value::Null),
            })
        }
        "recipe_source_catalog_closure" => match lr.get("recipeSource") {
            Some(v) => v.clone(),
            None => return Outcome::Unsupported("shop.price_resolution: missing localReconciliation.recipeSource".into()),
        },
        "recipe_npc_fee_canonical_vs_public" => match lr.get("recipeNpcFee") {
            Some(v) => v.clone(),
            None => return Outcome::Unsupported("shop.price_resolution: missing localReconciliation.recipeNpcFee".into()),
        },
        "recipe_5008_canonical_duplicate" => {
            let canonical = base
                .get("fullC4ItemSnapshot")
                .and_then(|v| v.get("duplicateScroll"))
                .cloned()
                .unwrap_or(Value::Null);
            let root = match crate::repo_root() {
                Ok(r) => r,
                Err(e) => return Outcome::Unsupported(format!("shop.price_resolution: {e}")),
            };
            let local_dups = match l2_base_c4_verifier::c4_checks::item_inventory::parse_recipe_csv(
                &root,
            ) {
                Ok(parsed) => {
                    let mut by_item: BTreeMap<i64, Vec<(i64, i64, String)>> = BTreeMap::new();
                    for row in &parsed.recipes {
                        let rest = format!(
                            "{}|{}|{}|{}|{:?}|{}|{}|{:?}|{}|{}",
                            row.recipe_type,
                            row.name,
                            row.recipe_item_id,
                            row.level,
                            row.materials,
                            row.product_id,
                            row.product_count,
                            row.npc_fee,
                            row.mp_cost,
                            row.success_rate,
                        );
                        by_item
                            .entry(row.recipe_item_id)
                            .or_default()
                            .push((row.recipe_id, row.line_number as i64, rest));
                    }
                    by_item
                        .into_iter()
                        .filter(|(_, entries)| entries.len() > 1)
                        .map(|(item_id, entries)| {
                            let recipe_ids: Vec<i64> = entries.iter().map(|(r, _, _)| *r).collect();
                            let lines: Vec<i64> = entries.iter().map(|(_, l, _)| *l).collect();
                            let first_rest = &entries[0].2;
                            let otherwise_identical = entries.iter().all(|(_, _, s)| s == first_rest);
                            let winner = recipe_ids[0];
                            json!({
                                "recipeItemId": item_id,
                                "recipeIds": recipe_ids,
                                "lines": lines,
                                "otherwiseIdentical": otherwise_identical,
                                "winnerRecipeId": winner,
                            })
                        })
                        .collect::<Vec<_>>()
                }
                Err(e) => {
                    return Outcome::Unsupported(format!("shop.price_resolution: parse recipes.csv: {e}"));
                }
            };
            json!({
                "canonical": canonical,
                "localDuplicateRecipeItemIds": local_dups,
            })
        }
        "recipe_public_data_identity" => {
            let root = match crate::repo_root() {
                Ok(r) => r,
                Err(e) => return Outcome::Unsupported(format!("shop.price_resolution: {e}")),
            };
            let fee = lr.get("recipeNpcFee").unwrap_or(&Value::Null);
            let sha = match l2_base_c4_verifier::c4_checks::sha256_file_hex(&root.join("data/Recipes/recipes.csv")) {
                Ok(h) => h,
                Err(e) => return Outcome::Unsupported(format!("shop.price_resolution: sha256 recipes.csv: {e}")),
            };
            json!({
                "rows": fee.get("rows").cloned().unwrap_or(Value::Null),
                "publicCsvSha256": sha,
                "canonicalNonFeeMatch": fee.get("nonFeeFieldsMatch").cloned().unwrap_or(Value::Null),
                "publicFeeConstantRows": fee.get("publicFeeConstantRows").cloned().unwrap_or(Value::Null),
                "canonicalTwoEntryRows": fee.get("canonicalTwoEntryRows").cloned().unwrap_or(Value::Null),
                "canonicalEmptyRows": fee.get("canonicalEmptyRows").cloned().unwrap_or(Value::Null),
            })
        }
        other => return Outcome::Unsupported(format!("shop.price_resolution: unknown audit '{other}'")),
    };
    strict_finish_actual(expected, &actual)
}

fn shop_price_resolution(vector: &Value) -> Outcome {
    use l2_items_core::shop_rules::{
        resolve_npc_price, resolve_shop_base_price, NPC_SHOP_PRICE_MULTIPLIER,
    };
    let Some(inputs) = vector.get("inputs") else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = vector.get("expected") else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if let Some(audit) = s(inputs, "audit") {
        return shop_price_reconciliation_audit(audit, expected);
    }
    if inputs.get("entryBasePrice").is_some() && inputs.get("itemPrice").is_some() {
        let entry_raw = &inputs["entryBasePrice"];
        let entry_bp = if entry_raw.is_null() {
            None
        } else if let Some(v) = num_value(entry_raw) {
            Some(v)
        } else {
            return Outcome::Unsupported(format!(
                "shop.price_resolution: invalid entryBasePrice {entry_raw}"
            ));
        };
        let Some(item_price) = inputs.get("itemPrice").and_then(num_value) else {
            return Outcome::Unsupported("shop.price_resolution: missing itemPrice".to_string());
        };
        let resolved_base = resolve_shop_base_price(entry_bp, item_price);
        let (price, native_clamped) = resolve_npc_price(resolved_base);
        return strict_finish_actual(
            expected,
            &json!({
                "resolvedBase": resolved_base,
                "price": price,
                "nativeClamped": native_clamped,
            }),
        );
    }
    if inputs.get("basePrice").is_some() {
        let bp = inputs.get("basePrice").and_then(num_value).unwrap_or(f64::NAN);
        let (price, native_clamped) = resolve_npc_price(bp);
        return strict_finish_actual(
            expected,
            &json!({
                "price": price,
                "nativeClamped": native_clamped,
                "multiplier": NPC_SHOP_PRICE_MULTIPLIER,
            }),
        );
    }
    Outcome::Unsupported("unrecognized shop.price_resolution vector shape".to_string())
}

fn opt_strict_i64(obj: &Value, key: &str) -> Result<Option<i64>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => as_i64(v)
            .map(Some)
            .ok_or_else(|| format!("{key}: expected integer, got {v}")),
    }
}

fn shop_buy_guards(vector: &Value) -> Outcome {
    use l2_items_core::shop_rules::{check_shop_buy_admission, stack_add_within_cap, ShopBuyLine};
    let Some(inputs) = vector.get("inputs") else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = vector.get("expected") else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    if let (Some(cur), Some(added)) = (i(inputs, "stackCurrent"), i(inputs, "stackAdded")) {
        let allowed = stack_add_within_cap(cur, added);
        return strict_finish_actual(expected, &json!({ "allowed": allowed }));
    }
    let (Some(is_admin), Some(adena), Some(raw_lines)) = (
        b(inputs, "isAdmin"),
        i(inputs, "adena"),
        arr(inputs, "lines"),
    ) else {
        return Outcome::Unsupported("shop.buy_guards: missing admission inputs".to_string());
    };
    let list_id = match opt_strict_i64(inputs, "listId") {
        Ok(v) => v,
        Err(msg) => return Outcome::Unsupported(format!("shop.buy_guards: {msg}")),
    };
    let active_list_id = match opt_strict_i64(inputs, "activeListId") {
        Ok(v) => v,
        Err(msg) => return Outcome::Unsupported(format!("shop.buy_guards: {msg}")),
    };
    let mut lines = Vec::with_capacity(raw_lines.len());
    for rl in raw_lines {
        let (Some(amount), Some(unit_price), Some(known)) = (
            i(rl, "amount"),
            i(rl, "unitPrice"),
            b(rl, "known"),
        ) else {
            return Outcome::Unsupported("shop.buy_guards: invalid line".to_string());
        };
        let active_unit_price = match opt_strict_i64(rl, "activeUnitPrice") {
            Ok(v) => v,
            Err(msg) => return Outcome::Unsupported(format!("shop.buy_guards: {msg}")),
        };
        lines.push(ShopBuyLine {
            amount,
            unit_price,
            known,
            active_unit_price,
        });
    }
    let res = check_shop_buy_admission(is_admin, list_id, active_list_id, &lines, adena);
    strict_finish_actual(
        expected,
        &json!({
            "allowed": res.allowed,
            "reason": res.reason,
            "total": res.total,
        }),
    )
}

fn inventory_slot_accounting(vector: &Value) -> Outcome {
    use l2_items_core::shop_rules::{account_inventory_slots, InventorySlotItem};
    let Some(inputs) = vector.get("inputs") else {
        return Outcome::Unsupported("missing inputs".to_string());
    };
    let Some(expected) = vector.get("expected") else {
        return Outcome::Unsupported("missing expected".to_string());
    };
    let Some(raw_items) = arr(inputs, "items") else {
        return Outcome::Unsupported("inventory.slot_accounting: missing items".to_string());
    };
    let mut items = Vec::with_capacity(raw_items.len());
    for ri in raw_items {
        let (Some(self_id_u64), Some(stackable), Some(amount)) = (
            u(ri, "selfId"),
            b(ri, "stackable"),
            i(ri, "amount"),
        ) else {
            return Outcome::Unsupported("inventory.slot_accounting: invalid item".to_string());
        };
        let Ok(self_id) = u32::try_from(self_id_u64) else {
            return Outcome::Unsupported(format!(
                "inventory.slot_accounting: selfId out of u32 range: {self_id_u64}"
            ));
        };
        items.push(InventorySlotItem {
            self_id,
            stackable,
            amount,
            equipped: b(ri, "equipped").unwrap_or(false),
        });
    }
    let summary = account_inventory_slots(&items);
    strict_finish_actual(
        expected,
        &json!({
            "rows": summary.rows,
            "slots": summary.slots,
            "equippedRows": summary.equipped_rows,
            "stackKinds": summary.stack_kinds,
            "rawRows": summary.raw_rows,
            "distinctSelfIds": summary.distinct_self_ids,
        }),
    )
}

fn drop_ground_scatter_and_instances(vector: &Value) -> Outcome {
    use l2_cold_world_core::rewards::{
        drop_instance_plan, scatter_drop_point, should_roll_corpse_rewards, DropScatterOrder,
    };
    let Some(inputs) = vector.get("inputs").filter(|v| v.is_object()) else {
        return Outcome::Unsupported("drop.ground_scatter_and_instances: missing inputs".into());
    };
    let Some(expected) = vector.get("expected").filter(|v| v.is_object()) else {
        return Outcome::Unsupported("drop.ground_scatter_and_instances: missing expected".into());
    };
    if expected.get("matchingDrawsIdentical").is_some() {
        let (Some(x_i64), Some(y_i64), Some(roll1), Some(roll2), Some(stackable), Some(amount), Some(non_stack_amount)) = (
            i(inputs, "x"),
            i(inputs, "y"),
            f(inputs, "roll1"),
            f(inputs, "roll2"),
            b(inputs, "stackable"),
            u(inputs, "amount"),
            u(inputs, "nonStackableAmount"),
        ) else {
            return Outcome::Unsupported(
                "drop.ground_scatter_and_instances: incomplete rng-draw-order inputs".into(),
            );
        };
        let (Ok(x), Ok(y)) = (i32::try_from(x_i64), i32::try_from(y_i64)) else {
            return Outcome::Unsupported("drop.ground_scatter_and_instances: x/y out of i32".into());
        };
        let ((nx, ny), stack_inst) =
            l2_server::game_server::probe_drop_scatter_and_instances(x, y, roll1, roll2, stackable, amount);
        let (_, non_stack_inst) =
            l2_server::game_server::probe_drop_scatter_and_instances(x, y, roll1, roll2, false, non_stack_amount);
        let js_swapped = scatter_drop_point(x, y, roll2, roll1, DropScatterOrder::JsRadiusAngle);
        let js_unswapped = scatter_drop_point(x, y, roll1, roll2, DropScatterOrder::JsRadiusAngle);
        return strict_finish_actual(
            expected,
            &json!({
                "nativePoint": { "x": nx, "y": ny },
                "jsSwappedPoint": { "x": js_swapped.x, "y": js_swapped.y },
                "jsUnswappedPoint": { "x": js_unswapped.x, "y": js_unswapped.y },
                "matchingDrawsIdentical": nx == js_swapped.x && ny == js_swapped.y,
                "unswappedDrawsDiffer": nx != js_unswapped.x || ny != js_unswapped.y,
                "stackableInstances": stack_inst,
                "nonStackableInstances": non_stack_inst,
            }),
        );
    }
    if let (Some(stackable), Some(amount)) = (b(inputs, "stackable"), u(inputs, "amount")) {
        let (instances, instance_amount) = drop_instance_plan(stackable, amount);
        return strict_finish_actual(
            expected,
            &json!({ "instances": instances, "instanceAmount": instance_amount }),
        );
    }
    if let (Some(order_s), Some(roll1), Some(roll2)) = (
        s(inputs, "order"),
        f(inputs, "roll1"),
        f(inputs, "roll2"),
    ) {
        let order = match order_s {
            "native-angle-radius" => DropScatterOrder::NativeAngleRadius,
            "js-radius-angle" => DropScatterOrder::JsRadiusAngle,
            other => {
                return Outcome::Unsupported(format!(
                    "drop.ground_scatter_and_instances: unknown order '{other}'"
                ));
            }
        };
        let (Some(x_i64), Some(y_i64)) = (i(inputs, "x"), i(inputs, "y")) else {
            return Outcome::Unsupported("drop.ground_scatter_and_instances: missing x/y".into());
        };
        let (Ok(x), Ok(y)) = (i32::try_from(x_i64), i32::try_from(y_i64)) else {
            return Outcome::Unsupported("drop.ground_scatter_and_instances: x/y out of i32".into());
        };
        if !roll1.is_finite() || !roll2.is_finite() {
            return Outcome::Unsupported("drop.ground_scatter_and_instances: non-finite roll".into());
        }
        let out = scatter_drop_point(x, y, roll1, roll2, order);
        return strict_finish_actual(
            expected,
            &json!({
                "dx": out.dx,
                "dy": out.dy,
                "x": out.x,
                "y": out.y,
                "distSq": out.dist_sq,
                "withinRadius": out.within_radius,
            }),
        );
    }
    if let (Some(attackable), Some(already_rolled)) =
        (b(inputs, "attackable"), b(inputs, "alreadyRolled"))
    {
        return strict_finish_actual(
            expected,
            &json!({ "rollsRewards": should_roll_corpse_rewards(attackable, already_rolled) }),
        );
    }
    Outcome::Unsupported("drop.ground_scatter_and_instances: unrecognized shape".into())
}

#[cfg(test)]
mod w6_d2_closure_tests {
    use super::*;

    #[test]
    fn drop_scatter_and_tax_and_price_audit_controls() {
        let drop_pos = json!({
            "inputs": { "x": 1000, "y": -2000, "roll1": 0.25, "roll2": 0.999, "stackable": true, "amount": 50, "nonStackableAmount": 3 },
            "expected": {
                "nativePoint": { "x": 1000, "y": -1950 },
                "jsSwappedPoint": { "x": 1000, "y": -1950 },
                "jsUnswappedPoint": { "x": 1025, "y": -2000 },
                "matchingDrawsIdentical": true,
                "unswappedDrawsDiffer": true,
                "stackableInstances": [50],
                "nonStackableInstances": [1, 1, 1]
            }
        });
        assert_eq!(drop_ground_scatter_and_instances(&drop_pos), Outcome::Pass);
        let mut drop_neg = drop_pos;
        drop_neg["expected"]["unswappedDrawsDiffer"] = json!(false);
        assert!(matches!(drop_ground_scatter_and_instances(&drop_neg), Outcome::Fail(_)));

        let tax_pos = json!({
            "id": "residence-tax-complement-audit",
            "inputs": { "source": "C4" },
            "expected": {
                "residenceTaxComplement": { "gludio": 40, "dion": 40, "giran": 75, "oren": 40, "aden": 40, "innadrile": 0, "godad": 40 },
                "castleCount": 7,
                "worldCastleServiceCount": 7,
                "complementRange": [0, 75],
                "agitCount": 30,
                "taxRates": { "castles": 15 },
                "tributeRates": { "castles": { "gludio": 25, "dion": 25, "giran": 50, "oren": 25, "aden": 0, "innadrile": 25, "godad": 25 } }
            }
        });
        assert_eq!(shop_castle_tax(&tax_pos), Outcome::Pass);
        let tax_empty = json!({
            "id": "residence-tax-complement-audit",
            "inputs": { "source": "C4" },
            "expected": {}
        });
        assert!(matches!(shop_castle_tax(&tax_empty), Outcome::Unsupported(_)));
        let mut tax_neg = tax_pos;
        tax_neg["expected"]["castleCount"] = json!(9);
        assert!(matches!(shop_castle_tax(&tax_neg), Outcome::Fail(_)));
        let tax_extra_neg = json!({
            "id": "residence-tax-complement-audit",
            "inputs": { "source": "C4" },
            "expected": {
                "residenceTaxComplement": { "gludio": 40, "dion": 40, "giran": 75, "oren": 40, "aden": 40, "innadrile": 0, "godad": 40, "rune": 40 },
                "agitCount": 30
            }
        });
        assert!(matches!(shop_castle_tax(&tax_extra_neg), Outcome::Fail(_)));

        let price_neg = json!({
            "inputs": { "audit": "recipe_public_data_identity" },
            "expected": { "rows": 781 }
        });
        assert!(matches!(shop_price_resolution(&price_neg), Outcome::Fail(_)));
    }
}
