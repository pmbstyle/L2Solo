//! Pure-safe Rust domain logic for clan equipment planning and strategic policy.
//!
//! Covers warehouse availability/overlay math, planned town retention,
//! equipment route/recipe selection, strategy labels/reasons tables,
//! summary/equipmentTargets/snapshot/progress/shouldReview/fallback/
//! spendingAllowed/selection, and canonical SHA-256 fingerprinting.

use std::collections::HashSet;

use crate::equipment::{is_acquisition_plan, route_for};
use crate::raid_failure::format_js_number;
use crate::rules::member_limit;
use crate::simulation::role_counts;
use crate::{f64_cmp_asc, f64_cmp_desc, f64_key, finite_or, js_max, js_min};

// ===========================================================================
// Shared Helpers (SHA-256 + JS-compatible JSON formatting & rounding)
// ===========================================================================

const SHA256_K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4, 0xab1c_5ed5,
    0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174,
    0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
    0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7, 0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967,
    0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85,
    0xa2bf_e8a1, 0xa81a_664b, 0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
    0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
];

/// Pure-safe FIPS 180-4 SHA-256 returning the first 24 lowercase hex chars
/// (matching Node `crypto.createHash('sha256').update(s).digest('hex').slice(0, 24)`).
pub fn sha256_hex24(bytes: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = (bytes.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(bytes.len() + 72);
    msg.extend_from_slice(bytes);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            let j = i * 4;
            w[i] = u32::from_be_bytes([chunk[j], chunk[j + 1], chunk[j + 2], chunk[j + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(24);
    for &word in &h[..3] {
        for b in word.to_be_bytes() {
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

#[inline]
fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[inline]
fn push_json_f64(out: &mut String, v: f64) {
    if !v.is_finite() {
        out.push_str("null");
    } else {
        out.push_str(&format_js_number(v));
    }
}

#[inline]
fn js_nonneg(v: f64) -> f64 {
    finite_or(v, 0.0).max(0.0)
}

#[inline]
fn js_round_nonneg(v: f64) -> f64 {
    if !v.is_finite() {
        return v;
    }
    let f = v.floor();
    if v - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

// ===========================================================================
// ClanEquipmentPlanner Pure Logic
// ===========================================================================

#[derive(Clone, Debug)]
pub struct WarehouseRow {
    pub self_id: f64,
    pub name: Option<String>,
    pub amount: f64,
    pub reserved_amount: f64,
}

#[derive(Clone, Debug)]
pub struct InventoryEntry {
    pub self_id: f64,
    pub name: Option<String>,
    pub amount: f64,
}

#[derive(Clone, Debug)]
pub struct PlanMaterialInput {
    pub self_id: f64,
    pub missing: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OverlayMaterial {
    pub self_id: f64,
    pub amount: f64,
    pub new_inventory_amount: f64,
    pub resolved_name: String,
}

#[inline]
pub fn clan_budget(spendable: f64, clan_share: f64) -> f64 {
    finite_or(spendable, 0.0) + finite_or(clan_share, 0.0).max(0.0)
}

pub fn warehouse_available(rows: &[WarehouseRow], self_id: f64) -> f64 {
    let target = finite_or(self_id, 0.0);
    rows.iter()
        .filter(|row| finite_or(row.self_id, 0.0) == target)
        .map(|row| (finite_or(row.amount, 0.0) - finite_or(row.reserved_amount, 0.0)).max(0.0))
        .sum()
}

pub fn overlay_warehouse_materials(
    inventory: &[InventoryEntry],
    plan_strategy: Option<&str>,
    plan_recipe_id: f64,
    materials: &[PlanMaterialInput],
    warehouse_rows: &[WarehouseRow],
) -> Vec<OverlayMaterial> {
    if plan_strategy != Some("craft") || finite_or(plan_recipe_id, 0.0) == 0.0 {
        return Vec::new();
    }

    let mut inv_state: Vec<(String, Option<String>, f64)> = inventory
        .iter()
        .map(|e| {
            (
                format_js_number(finite_or(e.self_id, 0.0)),
                e.name.clone(),
                finite_or(e.amount, 0.0),
            )
        })
        .collect();

    let mut out = Vec::new();
    for mat in materials {
        let self_id = finite_or(mat.self_id, 0.0);
        let missing = finite_or(mat.missing, 0.0).max(0.0);
        if self_id == 0.0 || missing <= 0.0 {
            continue;
        }
        let available = warehouse_available(warehouse_rows, self_id);
        let amount = js_min(missing, available);
        if amount <= 0.0 {
            continue;
        }
        let key = format_js_number(self_id);
        let existing_idx = inv_state.iter().position(|e| e.0 == key);
        let (cur_name, cur_amount) = match existing_idx {
            Some(idx) => (inv_state[idx].1.clone(), inv_state[idx].2),
            None => (None, 0.0),
        };
        let resolved_name = cur_name
            .filter(|s| !s.is_empty())
            .or_else(|| {
                warehouse_rows
                    .iter()
                    .find(|row| finite_or(row.self_id, 0.0) == self_id)
                    .and_then(|row| row.name.clone())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| format!("Item {}", key));
        let new_amount = cur_amount + amount;
        if let Some(idx) = existing_idx {
            inv_state[idx].1 = Some(resolved_name.clone());
            inv_state[idx].2 = new_amount;
        } else {
            inv_state.push((key, Some(resolved_name.clone()), new_amount));
        }
        out.push(OverlayMaterial {
            self_id,
            amount,
            new_inventory_amount: new_amount,
            resolved_name,
        });
    }
    out
}

pub fn keep_planned_town(
    planned_town: Option<&str>,
    planned_source_type: Option<&str>,
    planned_price: f64,
    current_source_type: Option<&str>,
    current_price: f64,
) -> Option<String> {
    let town = planned_town.filter(|s| !s.is_empty())?;
    if planned_source_type == Some("npc")
        && current_source_type == Some("npc")
        && planned_price == current_price
    {
        Some(town.to_string())
    } else {
        None
    }
}

pub fn merge_excluded_target_ids(
    existing: &[f64],
    target_id: f64,
    filter_zero_target: bool,
) -> Vec<f64> {
    let mut out = Vec::with_capacity(existing.len() + 1);
    let mut seen: HashSet<u64> = HashSet::with_capacity(existing.len() + 1);
    for &raw in existing {
        let v = finite_or(raw, 0.0);
        if v != 0.0 && seen.insert(f64_key(v)) {
            out.push(v);
        }
    }
    let tid = finite_or(target_id, 0.0);
    if (!filter_zero_target || tid != 0.0) && seen.insert(f64_key(tid)) {
        out.push(tid);
    }
    out
}

#[derive(Clone, Debug)]
pub struct CraftRecipeRef {
    pub recipe_id: f64,
    pub product_id: f64,
}

#[derive(Clone, Debug)]
pub struct CraftProviderRef {
    pub recipe_id: f64,
    pub known: bool,
    pub public_station: bool,
}

#[derive(Clone, Debug)]
pub struct RetainedRecipeInput {
    pub previous_strategy: Option<String>,
    pub previous_status: Option<String>,
    pub previous_recipe_id: f64,
    pub previous_target_self_id: f64,
    pub previous_target_slot: f64,
    pub ignore_existing_plan: bool,
    pub has_strategic_target: bool,
    pub strategic_item_id: f64,
    pub strategic_slot: f64,
    pub allowed_recipe_ids: Option<Vec<f64>>,
    pub craft_recipes: Option<Vec<CraftRecipeRef>>,
    pub craft_providers: Vec<CraftProviderRef>,
    pub old_recipe_product_id: Option<f64>,
    pub acquisition_target_allowed: bool,
    pub excluded_target_ids: Vec<f64>,
}

pub fn retained_recipe(input: &RetainedRecipeInput) -> Option<f64> {
    if input.previous_strategy.as_deref() != Some("craft")
        || input.previous_status.as_deref() == Some("blocked")
        || input.ignore_existing_plan
    {
        return None;
    }

    let matches_target = !input.has_strategic_target
        || (input.previous_target_self_id == input.strategic_item_id
            && input.previous_target_slot == input.strategic_slot);
    if !matches_target {
        return None;
    }

    let old_recipe_id = input.previous_recipe_id;
    let recipe_available = if let Some(ref allowed) = input.allowed_recipe_ids {
        allowed
            .iter()
            .any(|&id| f64_key(id) == f64_key(old_recipe_id))
    } else if let Some(ref recipes) = input.craft_recipes {
        recipes.iter().any(|r| r.recipe_id == old_recipe_id)
    } else {
        true
    };
    if !recipe_available {
        return None;
    }

    let old_provider = input
        .craft_providers
        .iter()
        .find(|p| p.recipe_id == old_recipe_id);
    let public_alternative = match (old_provider, input.old_recipe_product_id, &input.craft_recipes)
    {
        (Some(prov), Some(prod_id), Some(recipes)) if !prov.known => recipes.iter().any(|r| {
            r.product_id == prod_id
                && r.recipe_id != old_recipe_id
                && input
                    .craft_providers
                    .iter()
                    .find(|p| p.recipe_id == r.recipe_id)
                    .map_or(true, |p| p.public_station)
        }),
        _ => false,
    };
    if public_alternative || !input.acquisition_target_allowed {
        return None;
    }

    if input
        .excluded_target_ids
        .iter()
        .any(|&id| f64_key(id) == f64_key(input.previous_target_self_id))
    {
        return None;
    }

    if old_recipe_id != 0.0 && old_recipe_id.is_finite() {
        Some(old_recipe_id)
    } else {
        None
    }
}

#[derive(Clone, Debug)]
pub struct RouteContextInput {
    pub member_level: f64,
    pub level_gap: f64,
    pub spendable: f64,
    pub clan_share: f64,
    pub opt_max_expected_kills: f64,
    pub default_max_expected_kills: f64,
    pub has_existing: bool,
    pub existing_strategy: Option<String>,
    pub existing_status: Option<String>,
    pub existing_grade: Option<String>,
    pub existing_target_self_id: f64,
    pub existing_rate_model_version: f64,
    pub existing_rate_profile_signature: Option<String>,
    pub current_rate_model_version: f64,
    pub current_rate_profile_signature: String,
    pub excluded_target_ids: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RouteContext {
    pub max_expected_kills: f64,
    pub max_source_level: f64,
    pub max_market_price: f64,
    pub rate_profile_current: bool,
    pub should_try_craft_upgrade: bool,
    pub should_replan_stale_direct_drop: bool,
    pub is_blocked: bool,
    pub is_active_routable: bool,
    pub target_excluded: bool,
    pub excluded_with_target: Vec<f64>,
    pub excluded_with_target_non_zero: Vec<f64>,
}

pub fn route_context(input: &RouteContextInput) -> RouteContext {
    let max_expected_kills = finite_or(
        input.opt_max_expected_kills,
        finite_or(input.default_max_expected_kills, 1500.0),
    );
    let max_source_level =
        finite_or(input.member_level, 0.0) + finite_or(input.level_gap, 0.0);
    let max_market_price = clan_budget(input.spendable, input.clan_share);

    let sig = input
        .existing_rate_profile_signature
        .as_deref()
        .unwrap_or("");
    let rate_profile_current = !input.has_existing
        || (finite_or(input.existing_rate_model_version, 0.0)
            >= input.current_rate_model_version
            && sig == input.current_rate_profile_signature);

    let strat = input.existing_strategy.as_deref().unwrap_or("");
    let status = input.existing_status.as_deref().unwrap_or("");
    let grade = input.existing_grade.as_deref().unwrap_or("");

    let should_try_craft_upgrade =
        input.has_existing && strat == "direct_drop" && matches!(grade, "b" | "a" | "s");
    let should_replan_stale_direct_drop =
        input.has_existing && strat == "direct_drop" && !rate_profile_current;
    let is_blocked = input.has_existing && status == "blocked";
    let is_active_routable =
        input.has_existing && status == "active" && matches!(strat, "direct_drop" | "craft");

    let existing_tid = finite_or(input.existing_target_self_id, 0.0);
    let target_excluded = existing_tid != 0.0
        && input
            .excluded_target_ids
            .iter()
            .any(|&raw| finite_or(raw, 0.0) == existing_tid);

    let excluded_with_target =
        merge_excluded_target_ids(&input.excluded_target_ids, existing_tid, false);
    let excluded_with_target_non_zero =
        merge_excluded_target_ids(&input.excluded_target_ids, existing_tid, true);

    RouteContext {
        max_expected_kills,
        max_source_level,
        max_market_price,
        rate_profile_current,
        should_try_craft_upgrade,
        should_replan_stale_direct_drop,
        is_blocked,
        is_active_routable,
        target_excluded,
        excluded_with_target,
        excluded_with_target_non_zero,
    }
}

#[inline]
pub fn market_affordable(
    plan_strategy: Option<&str>,
    bridge_cost: Option<f64>,
    market_price: Option<f64>,
    budget: f64,
) -> bool {
    if plan_strategy != Some("market") {
        return true;
    }
    let cost = finite_or(bridge_cost.or(market_price).unwrap_or(0.0), 0.0);
    !(cost > budget)
}

#[inline]
pub fn target_matches(
    has_target: bool,
    target_item_id: f64,
    target_slot: f64,
    plan_target_self_id: f64,
    plan_target_slot: f64,
) -> bool {
    !has_target || (plan_target_self_id == target_item_id && plan_target_slot == target_slot)
}

// ===========================================================================
// ClanStrategyPolicy Pure Logic
// ===========================================================================

pub const TRAITS: [&str; 7] = [
    "sociability",
    "commitment",
    "caution",
    "ambition",
    "assertiveness",
    "empathy",
    "resilience",
];

pub const REASONS: [&str; 7] = [
    "progression",
    "readiness",
    "leader_preference",
    "member_welfare",
    "opportunity",
    "recovery",
    "keep_course",
];

pub const OBJECTIVE_LABELS: [(&str, &str); 7] = [
    ("advance_clan", "Develop the clan"),
    ("equip_roster", "Strengthen member equipment"),
    ("raid_preparation", "Prepare a raid upgrade"),
    ("recruit", "Strengthen the roster"),
    ("treasury", "Build the treasury"),
    ("clan_hall", "Secure a clan hall"),
    ("maintain", "Consolidate the clan"),
];

pub fn label_for(objective: &str) -> Option<&'static str> {
    OBJECTIVE_LABELS
        .iter()
        .find(|&&(k, _)| k == objective)
        .map(|&(_, v)| v)
}

#[inline]
pub fn upgrade_key(member_id: f64, item_id: f64, slot: f64) -> String {
    format!(
        "{}:{}:{}",
        format_js_number(member_id),
        format_js_number(item_id),
        format_js_number(slot)
    )
}

#[derive(Clone, Debug)]
pub struct UpgradeTargetRef {
    pub member_id: f64,
    pub item_id: f64,
    pub slot: f64,
}

#[derive(Clone, Debug)]
pub struct TargetKeyInput {
    pub objective: Option<String>,
    pub upgrades: Option<Vec<UpgradeTargetRef>>,
    pub raw_target_json: Option<String>,
    pub target_is_null: bool,
    pub target_level: Option<f64>,
    pub target_roles: Option<Vec<String>>,
    pub target_members: Option<f64>,
    pub target_adena: Option<f64>,
    pub target_hall_id: Option<f64>,
}

pub fn target_key(input: &TargetKeyInput) -> String {
    let mut json = String::with_capacity(128);
    json.push('[');
    match &input.objective {
        Some(obj) => push_json_str(&mut json, obj),
        None => json.push_str("null"),
    }
    json.push(',');
    if let Some(ref upgrades) = input.upgrades {
        let mut keys: Vec<String> = upgrades
            .iter()
            .map(|u| upgrade_key(u.member_id, u.item_id, u.slot))
            .collect();
        keys.sort();
        json.push('[');
        for (i, k) in keys.iter().enumerate() {
            if i > 0 {
                json.push(',');
            }
            push_json_str(&mut json, k);
        }
        json.push(']');
    } else if let Some(ref raw) = input.raw_target_json {
        json.push_str(if raw.is_empty() { "null" } else { raw });
    } else if input.target_is_null {
        json.push_str("null");
    } else {
        json.push('{');
        let mut first = true;
        let mut sep = |buf: &mut String| {
            if !first {
                buf.push(',');
            }
            first = false;
        };
        if let Some(lvl) = input.target_level {
            sep(&mut json);
            json.push_str("\"level\":");
            push_json_f64(&mut json, lvl);
        }
        if let Some(ref roles) = input.target_roles {
            sep(&mut json);
            json.push_str("\"roles\":[");
            for (i, r) in roles.iter().enumerate() {
                if i > 0 {
                    json.push(',');
                }
                push_json_str(&mut json, r);
            }
            json.push(']');
        }
        if let Some(members) = input.target_members {
            sep(&mut json);
            json.push_str("\"members\":");
            push_json_f64(&mut json, members);
        }
        if let Some(hall_id) = input.target_hall_id {
            sep(&mut json);
            json.push_str("\"hallId\":");
            push_json_f64(&mut json, hall_id);
        }
        if let Some(adena) = input.target_adena {
            sep(&mut json);
            json.push_str("\"adena\":");
            push_json_f64(&mut json, adena);
        }
        json.push('}');
    }
    json.push(']');
    sha256_hex24(json.as_bytes())
}

pub fn trial_ready(
    leader_id: f64,
    member_ids: &[f64],
    member_levels: &[f64],
    bot_level: f64,
) -> bool {
    let has_leader = member_ids
        .iter()
        .zip(member_levels.iter())
        .any(|(&mid, &lvl)| mid == leader_id && lvl >= bot_level);
    let count = member_levels.iter().filter(|&&lvl| lvl >= bot_level).count();
    has_leader && count >= 4
}

#[inline]
pub fn is_active(
    strategic_management_enabled: bool,
    mode: Option<&str>,
    strategy_version: Option<f64>,
) -> bool {
    strategic_management_enabled && mode == Some("autonomous") && strategy_version == Some(1.0)
}

#[derive(Clone, Debug, PartialEq)]
pub struct LeaderSummary {
    pub id: f64,
    pub drive: String,
    pub traits: [u32; 7],
}

pub fn leader_summary(
    leader_id: f64,
    primary_drive: Option<&str>,
    trait_values: [Option<f64>; 7],
) -> LeaderSummary {
    let drive = match primary_drive {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => "progression".to_string(),
    };
    let mut traits = [0u32; 7];
    for (i, val) in trait_values.iter().enumerate() {
        let raw = val.unwrap_or(0.5);
        let clamped = js_min(1.0, js_nonneg(raw));
        let rounded = js_round_nonneg(clamped * 10.0);
        traits[i] = rounded.clamp(0.0, 10.0) as u32;
    }
    LeaderSummary {
        id: leader_id,
        drive,
        traits,
    }
}

#[derive(Clone, Debug)]
pub struct SummaryMemberInput {
    pub id: f64,
    pub class_id: f64,
    pub level: f64,
    pub role: String,
    pub is_available: bool,
    pub cap_tank: bool,
    pub cap_healer: bool,
    pub cap_buffer: bool,
    pub equipped: Vec<(f64, f64)>,
    pub plan_target_self_id: f64,
}

#[derive(Clone, Debug)]
pub struct SummaryInput {
    pub clan_level_raw: f64,
    pub clan_capacity_level: f64,
    pub leader_id: f64,
    pub leader_drive: Option<String>,
    pub leader_traits: [Option<f64>; 7],
    pub members: Vec<SummaryMemberInput>,
    pub warehouse: Vec<WarehouseRow>,
    pub hall_id: Option<f64>,
    pub maintenance: f64,
    pub income: f64,
    pub failure_counts: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RoleTriplet {
    pub tank: u32,
    pub healer: u32,
    pub buffer: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RosterEntry {
    pub id: f64,
    pub class_id: f64,
    pub level_band: f64,
    pub equipped: Vec<(f64, f64)>,
    pub plan_target_self_id: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClanSummary {
    pub leader: LeaderSummary,
    pub level: f64,
    pub members: u32,
    pub capacity: u32,
    pub available: u32,
    pub levels: [f64; 3],
    pub roles: Vec<(String, u32)>,
    pub ready: RoleTriplet,
    pub capable: RoleTriplet,
    pub wallet: f64,
    pub maintenance: f64,
    pub income: f64,
    pub hall_id: Option<f64>,
    pub failures: f64,
    pub roster: Vec<RosterEntry>,
}

pub fn summary(input: &SummaryInput) -> ClanSummary {
    let leader = leader_summary(
        input.leader_id,
        input.leader_drive.as_deref(),
        input.leader_traits,
    );
    let level = js_nonneg(input.clan_level_raw);
    let capacity = member_limit(input.clan_capacity_level);
    let members_count = input.members.len() as u32;

    let mut available: u32 = 0;
    let mut ready = RoleTriplet {
        tank: 0,
        healer: 0,
        buffer: 0,
    };
    let mut capable = RoleTriplet {
        tank: 0,
        healer: 0,
        buffer: 0,
    };
    let mut member_roles = Vec::with_capacity(input.members.len());
    let mut min_lvl = f64::INFINITY;
    let mut max_lvl = f64::NEG_INFINITY;
    let mut sum_lvl = 0.0_f64;
    let mut roster = Vec::with_capacity(input.members.len());

    for m in &input.members {
        let lvl = js_nonneg(m.level);
        if lvl < min_lvl {
            min_lvl = lvl;
        }
        if lvl > max_lvl {
            max_lvl = lvl;
        }
        sum_lvl += lvl;

        if m.is_available {
            available += 1;
            if m.cap_tank {
                ready.tank += 1;
            }
            if m.cap_healer {
                ready.healer += 1;
            }
            if m.cap_buffer {
                ready.buffer += 1;
            }
        }
        if m.cap_tank {
            capable.tank += 1;
        }
        if m.cap_healer {
            capable.healer += 1;
        }
        if m.cap_buffer {
            capable.buffer += 1;
        }

        member_roles.push(m.role.clone());

        let mut equipped_sorted = m.equipped.clone();
        equipped_sorted.sort_by(|a, b| {
            let ka = format!("{},{}", format_js_number(a.0), format_js_number(a.1));
            let kb = format!("{},{}", format_js_number(b.0), format_js_number(b.1));
            ka.cmp(&kb)
        });
        roster.push(RosterEntry {
            id: m.id,
            class_id: m.class_id,
            level_band: (lvl / 5.0).floor(),
            equipped: equipped_sorted,
            plan_target_self_id: finite_or(m.plan_target_self_id, 0.0),
        });
    }

    roster.sort_by(|a, b| f64_cmp_asc(a.id, b.id));
    let levels = if input.members.is_empty() {
        [0.0, 0.0, 0.0]
    } else {
        let avg = js_round_nonneg(sum_lvl / (input.members.len() as f64));
        [min_lvl, avg, max_lvl]
    };

    let roles = role_counts(&member_roles);
    let wallet = warehouse_available(&input.warehouse, 57.0);
    let hall_id = input.hall_id.filter(|&id| id.is_finite() && id != 0.0);
    let failures: f64 = input.failure_counts.iter().map(|&c| js_nonneg(c)).sum();

    ClanSummary {
        leader,
        level,
        members: members_count,
        capacity,
        available,
        levels,
        roles,
        ready,
        capable,
        wallet,
        maintenance: finite_or(input.maintenance, 0.0),
        income: js_nonneg(input.income),
        hall_id,
        failures,
        roster,
    }
}

#[derive(Clone, Debug)]
pub struct EquipmentTargetCandidateInput {
    pub member_id: f64,
    pub item_id: f64,
    pub slot: f64,
    pub role: String,
    pub plan_status: String,
    pub plan_strategy: String,
    pub cost_raw: f64,
    pub effort_raw: f64,
    pub source_id: Option<String>,
    pub raid: bool,
    pub already_equipped: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EquipmentUpgradeTarget {
    pub member_id: f64,
    pub item_id: f64,
    pub slot: f64,
    pub role: String,
    pub route: String,
    pub cost: f64,
    pub effort: f64,
    pub source_id: Option<String>,
    pub raid: bool,
}

#[inline]
fn equip_role_rank(role: &str) -> u8 {
    match role {
        "healer" => 0,
        "tank" => 1,
        "buffer" => 2,
        _ => 3,
    }
}

pub fn equipment_targets(
    candidates: &[EquipmentTargetCandidateInput],
) -> Vec<EquipmentUpgradeTarget> {
    let mut out = Vec::new();
    for c in candidates {
        if !is_acquisition_plan(&c.plan_status, c.item_id, c.slot) || c.already_equipped {
            continue;
        }
        out.push(EquipmentUpgradeTarget {
            member_id: c.member_id,
            item_id: c.item_id,
            slot: c.slot,
            role: c.role.clone(),
            route: route_for(&c.plan_strategy).to_string(),
            cost: js_nonneg(c.cost_raw).ceil(),
            effort: js_nonneg(c.effort_raw).ceil(),
            source_id: c.source_id.clone().filter(|s| !s.is_empty()),
            raid: c.raid,
        });
    }
    out.sort_by(|a, b| {
        equip_role_rank(&a.role)
            .cmp(&equip_role_rank(&b.role))
            .then_with(|| f64_cmp_asc(a.effort, b.effort))
            .then_with(|| f64_cmp_asc(a.member_id, b.member_id))
    });
    out
}

#[derive(Clone, Debug)]
pub struct OpenHallInput {
    pub hall_id: f64,
    pub grade: f64,
    pub town: String,
    pub price: f64,
    pub tie_break: f64,
}

#[derive(Clone, Debug)]
pub struct SnapshotInput {
    pub summary_input: SummaryInput,
    pub bot_level: f64,
    pub advance_adena_cost: f64,
    pub equip_candidates: Vec<EquipmentTargetCandidateInput>,
    pub open_halls: Vec<OpenHallInput>,
    pub member_towns: Vec<String>,
    pub preferred_hall_id: f64,
    pub has_active_strategy: bool,
    pub active_target_adena: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StrategyTarget {
    AdvanceClan { level: f64 },
    EquipRoster { upgrades: Vec<EquipmentUpgradeTarget> },
    RaidPreparation { upgrades: Vec<EquipmentUpgradeTarget>, source_id: Option<String> },
    Recruit { roles: Vec<String>, members: f64 },
    Treasury { adena: f64 },
    ClanHall { hall_id: f64, adena: f64 },
    Maintain,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StrategyCandidate {
    pub id: String,
    pub objective: String,
    pub target: StrategyTarget,
    pub benefit: String,
    pub cost: f64,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotOutput {
    pub state: ClanSummary,
    pub candidates: Vec<StrategyCandidate>,
    pub key: String,
    pub leader_key: String,
    pub wallet_rounded: f64,
}

fn push_leader_json(out: &mut String, leader: &LeaderSummary) {
    out.push_str("{\"id\":");
    push_json_f64(out, leader.id);
    out.push_str(",\"drive\":");
    push_json_str(out, &leader.drive);
    out.push_str(",\"traits\":{");
    for (i, name) in TRAITS.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_str(out, name);
        out.push(':');
        push_json_f64(out, leader.traits[i] as f64);
    }
    out.push_str("}}");
}

fn hash_leader(leader: &LeaderSummary) -> String {
    let mut json = String::with_capacity(200);
    push_leader_json(&mut json, leader);
    sha256_hex24(json.as_bytes())
}

fn hash_snapshot_key(
    state: &ClanSummary,
    money_target: f64,
    open_hall_ids: &[f64],
    hall_target: Option<f64>,
) -> String {
    let mut json = String::with_capacity(512);
    json.push_str("{\"leader\":");
    push_leader_json(&mut json, &state.leader);

    json.push_str(",\"level\":");
    push_json_f64(&mut json, state.level);

    json.push_str(",\"roster\":[");
    for (i, r) in state.roster.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        json.push('[');
        push_json_f64(&mut json, r.id);
        json.push(',');
        push_json_f64(&mut json, r.class_id);
        json.push(',');
        push_json_f64(&mut json, r.level_band);
        json.push_str(",[");
        for (j, &(sid, slot)) in r.equipped.iter().enumerate() {
            if j > 0 {
                json.push(',');
            }
            json.push('[');
            push_json_f64(&mut json, sid);
            json.push(',');
            push_json_f64(&mut json, slot);
            json.push(']');
        }
        json.push_str("],");
        push_json_f64(&mut json, r.plan_target_self_id);
        json.push(']');
    }
    json.push(']');

    json.push_str(",\"roles\":{");
    for (i, (k, v)) in state.roles.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        push_json_str(&mut json, k);
        json.push(':');
        push_json_f64(&mut json, *v as f64);
    }
    json.push('}');

    json.push_str(",\"ready\":{\"tank\":");
    push_json_f64(&mut json, state.ready.tank.min(2) as f64);
    json.push_str(",\"healer\":");
    push_json_f64(&mut json, state.ready.healer.min(2) as f64);
    json.push_str(",\"buffer\":");
    push_json_f64(&mut json, state.ready.buffer.min(2) as f64);
    json.push('}');

    let denom = js_max(1.0, money_target);
    let funds = js_min(4.0, ((state.wallet / denom) * 4.0).floor());
    json.push_str(",\"funds\":");
    push_json_f64(&mut json, funds);

    json.push_str(",\"hall\":");
    match state.hall_id {
        Some(hid) => push_json_f64(&mut json, hid),
        None => json.push_str("null"),
    }

    json.push_str(",\"lots\":[");
    for (i, &hid) in open_hall_ids.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        push_json_f64(&mut json, hid);
    }
    json.push(']');

    json.push_str(",\"hallTarget\":");
    match hall_target.filter(|&h| h != 0.0) {
        Some(ht) => push_json_f64(&mut json, ht),
        None => json.push_str("null"),
    }

    json.push_str(",\"failures\":");
    push_json_f64(&mut json, state.failures);
    json.push('}');

    sha256_hex24(json.as_bytes())
}

pub fn snapshot(input: &SnapshotInput) -> SnapshotOutput {
    let state = summary(&input.summary_input);
    let mut candidates = Vec::new();
    let mut push_cand =
        |objective: &str, target: StrategyTarget, benefit: String, cost: f64| {
            candidates.push(StrategyCandidate {
                id: objective.to_string(),
                objective: objective.to_string(),
                target,
                benefit,
                cost: js_nonneg(cost).ceil(),
                label: label_for(objective).unwrap_or("Consolidate the clan").to_string(),
            });
        };

    let member_ids: Vec<f64> = input.summary_input.members.iter().map(|m| m.id).collect();
    let member_levels: Vec<f64> = input.summary_input.members.iter().map(|m| m.level).collect();
    if state.level < 3.0
        || (state.level == 3.0
            && trial_ready(
                input.summary_input.leader_id,
                &member_ids,
                &member_levels,
                input.bot_level,
            ))
    {
        let adv_cost = if state.level < 2.0 {
            input.advance_adena_cost
        } else {
            0.0
        };
        push_cand(
            "advance_clan",
            StrategyTarget::AdvanceClan {
                level: state.level + 1.0,
            },
            "More member capacity and clan progression".to_string(),
            adv_cost,
        );
    }

    let targets = equipment_targets(&input.equip_candidates);
    if !targets.is_empty() {
        let top3: Vec<EquipmentUpgradeTarget> = targets.iter().take(3).cloned().collect();
        let cost: f64 = top3.iter().map(|r| r.cost).sum();
        push_cand(
            "equip_roster",
            StrategyTarget::EquipRoster { upgrades: top3 },
            "Improve the weakest equipped members".to_string(),
            cost,
        );
    }

    if let Some(raid) = targets.iter().find(|r| r.raid) {
        push_cand(
            "raid_preparation",
            StrategyTarget::RaidPreparation {
                upgrades: vec![raid.clone()],
                source_id: raid.source_id.clone(),
            },
            "Prepare a native raid route for a useful upgrade".to_string(),
            raid.cost,
        );
    }

    let mut missing = Vec::new();
    if state.capable.tank == 0 {
        missing.push("tank".to_string());
    }
    if state.capable.healer == 0 {
        missing.push("healer".to_string());
    }
    if state.capable.buffer == 0 {
        missing.push("buffer".to_string());
    }
    if (state.members as f64) < (state.capacity as f64) {
        let benefit = if missing.is_empty() {
            "Build a larger stable core".to_string()
        } else {
            format!("Recruit capable {}", missing.join(", "))
        };
        push_cand(
            "recruit",
            StrategyTarget::Recruit {
                roles: missing,
                members: state.capacity as f64,
            },
            benefit,
            0.0,
        );
    }

    let caution = state.leader.traits[2] as f64;
    let base_reserve = 100_000.0 * js_max(1.0, state.level);
    let maint_reserve = state.maintenance * 1.5;
    let inc_reserve = state.income * (2.0 + caution / 5.0);
    let reserve = (js_max(js_max(base_reserve, maint_reserve), inc_reserve) / 10_000.0).ceil()
        * 10_000.0;
    if state.wallet < reserve {
        push_cand(
            "treasury",
            StrategyTarget::Treasury { adena: reserve },
            "Fund a reserve before discretionary spending".to_string(),
            reserve - state.wallet,
        );
    }

    let open_halls: &[OpenHallInput] = if state.hall_id.is_none() && state.level >= 2.0 {
        &input.open_halls
    } else {
        &[]
    };

    let ambition = (state.leader.traits[3] as f64) / 10.0;
    let preferred = finite_or(input.preferred_hall_id, 0.0);

    #[derive(Clone)]
    struct ScoredLot {
        hall_id: f64,
        price: f64,
        score: f64,
        tie_break: f64,
    }

    let lots: Vec<ScoredLot> = open_halls
        .iter()
        .map(|h| {
            let town_lc = h.town.to_ascii_lowercase();
            let local = if town_lc.is_empty() || input.member_towns.is_empty() {
                0.0
            } else {
                let matches = input
                    .member_towns
                    .iter()
                    .filter(|t| t.as_str() == town_lc)
                    .count();
                (matches as f64) / (input.member_towns.len() as f64)
            };
            let price = finite_or(h.price, 0.0);
            let grade = js_nonneg(h.grade);
            let score = (ambition * grade / 3.0 + local * 0.25) / js_max(1.0, price);
            ScoredLot {
                hall_id: h.hall_id,
                price,
                score,
                tie_break: finite_or(h.tie_break, 0.0),
            }
        })
        .collect();

    let best_lot = if preferred != 0.0 {
        lots.iter().find(|l| l.hall_id == preferred)
    } else {
        None
    }
    .or_else(|| {
        let max_score = lots
            .iter()
            .map(|l| l.score)
            .max_by(|&a, &b| f64_cmp_asc(a, b))?;
        lots.iter()
            .filter(|l| (max_score - l.score).abs() <= 1e-12 * js_max(max_score, l.score))
            .min_by(|a, b| {
                f64_cmp_asc(a.price, b.price)
                    .then_with(|| f64_cmp_asc(a.tie_break, b.tie_break))
                    .then_with(|| f64_cmp_asc(a.hall_id, b.hall_id))
            })
            .or_else(|| lots.first())
    });

    if let Some(best_lot) = best_lot {
        push_cand(
            "clan_hall",
            StrategyTarget::ClanHall {
                hall_id: best_lot.hall_id,
                adena: best_lot.price,
            },
            "Acquire a residence with its maintenance reserve".to_string(),
            best_lot.price,
        );
    }

    drop(push_cand);
    if candidates.is_empty() {
        candidates.push(StrategyCandidate {
            id: "maintain".to_string(),
            objective: "maintain".to_string(),
            target: StrategyTarget::Maintain,
            benefit: "Continue personal progress while preserving clan resources".to_string(),
            cost: 0.0,
            label: label_for("maintain")
                .unwrap_or("Consolidate the clan")
                .to_string(),
        });
    }

    let money_target = if input.has_active_strategy {
        match input.active_target_adena {
            Some(a) if a.is_finite() && a != 0.0 => a,
            _ => reserve,
        }
    } else {
        reserve
    };

    let mut open_ids: Vec<f64> = open_halls.iter().map(|h| h.hall_id).collect();
    open_ids.sort_by(|&a, &b| f64_cmp_asc(a, b));
    let hall_target = best_lot.map(|l| l.hall_id);

    let key = hash_snapshot_key(&state, money_target, &open_ids, hall_target);
    let leader_key = hash_leader(&state.leader);
    let wallet_rounded = js_round_nonneg(state.wallet);

    SnapshotOutput {
        state,
        candidates,
        key,
        leader_key,
        wallet_rounded,
    }
}

#[derive(Clone, Debug)]
pub struct ProgressUpgradeCheck {
    pub member_present: bool,
    pub equipped: bool,
}

#[derive(Clone, Debug)]
pub struct ProgressInput {
    pub objective: String,
    pub summary_input: SummaryInput,
    pub bot_level: f64,
    pub target_level: Option<f64>,
    pub target_adena: f64,
    pub target_members: f64,
    pub target_roles: Vec<String>,
    pub target_hall_id: f64,
    pub target_source_id: Option<String>,
    pub upgrades: Vec<ProgressUpgradeCheck>,
    pub contributed: f64,
    pub scaled_adena_req: f64,
    pub goal_is_alliance_trial: bool,
    pub goal_progress: f64,
    pub goal_required: f64,
    pub blocked_spot_ids: Vec<String>,
    pub open_hall_ids: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProgressOutput {
    pub progress: f64,
    pub required: f64,
    pub unit: String,
    pub percent: u32,
    pub status: String,
}

pub fn progress(input: &ProgressInput) -> ProgressOutput {
    let s = summary(&input.summary_input);
    let clan_level = js_nonneg(input.summary_input.clan_level_raw);
    let mut done = 0.0_f64;
    let mut required = 1.0_f64;
    let mut unit = "milestone";

    match input.objective.as_str() {
        "advance_clan" => {
            done = match input.target_level {
                Some(tl) if clan_level >= tl => 1.0,
                _ => 0.0,
            };
            if done == 0.0 && clan_level < 2.0 {
                required = finite_or(input.scaled_adena_req, 1.0);
                done = js_min(required - 1.0, js_nonneg(input.contributed));
                unit = "Adena contributed";
            } else if done == 0.0 && input.goal_is_alliance_trial {
                let ratio = js_nonneg(input.goal_progress)
                    / js_max(1.0, js_nonneg(input.goal_required))
                    * 0.95;
                done = js_min(0.95, ratio);
            }
        }
        "equip_roster" | "raid_preparation" => {
            required = if input.upgrades.is_empty() {
                1.0
            } else {
                input.upgrades.len() as f64
            };
            unit = "upgrades";
            done = input.upgrades.iter().filter(|u| u.equipped).count() as f64;
        }
        "recruit" => {
            required = js_nonneg(input.target_members);
            done = s.members as f64;
            unit = "members";
            let missing_cap = input.target_roles.iter().any(|r| match r.as_str() {
                "tank" => s.capable.tank == 0,
                "healer" => s.capable.healer == 0,
                "buffer" => s.capable.buffer == 0,
                _ => true,
            });
            if missing_cap {
                done = js_min(done, js_max(0.0, required - 1.0));
            }
        }
        "treasury" => {
            done = s.wallet;
            required = js_nonneg(input.target_adena);
            unit = "Adena";
        }
        "clan_hall" => {
            done = if s.hall_id.is_some() {
                1.0
            } else {
                js_min(0.95, s.wallet / js_max(1.0, js_nonneg(input.target_adena)))
            };
        }
        _ => {}
    }

    let complete = input.objective != "maintain" && done >= required;
    let member_missing = input.upgrades.iter().any(|u| !u.member_present);
    let member_ids: Vec<f64> = input.summary_input.members.iter().map(|m| m.id).collect();
    let member_levels: Vec<f64> = input.summary_input.members.iter().map(|m| m.level).collect();
    let trial_blocked = input.objective == "advance_clan"
        && input.target_level == Some(4.0)
        && clan_level == 3.0
        && !trial_ready(
            input.summary_input.leader_id,
            &member_ids,
            &member_levels,
            input.bot_level,
        );
    let raid_blocked = input.objective == "raid_preparation"
        && match input.target_source_id.as_deref() {
            Some(src) => input.blocked_spot_ids.iter().any(|b| b == src),
            None => false,
        };
    let hall_blocked = input.objective == "clan_hall"
        && s.hall_id.is_none()
        && !input
            .open_hall_ids
            .iter()
            .any(|&hid| hid == input.target_hall_id);

    let unavailable = member_missing || trial_blocked || raid_blocked || hall_blocked;
    let status = if complete {
        "completed"
    } else if unavailable {
        "blocked"
    } else {
        "active"
    };

    let pct_raw = (done / js_max(1.0, required) * 100.0).floor();
    let percent = if pct_raw.is_finite() {
        pct_raw.clamp(0.0, 100.0) as u32
    } else {
        0
    };

    ProgressOutput {
        progress: js_min(done, required),
        required,
        unit: unit.to_string(),
        percent,
        status: status.to_string(),
    }
}

#[derive(Clone, Debug)]
pub struct ShouldReviewInput {
    pub has_strategy: bool,
    pub strategy_leader_key: Option<String>,
    pub snap_leader_key: Option<String>,
    pub status_status: Option<String>,
    pub retry_at: f64,
    pub last_decision_failed: bool,
    pub strategy_status: Option<String>,
    pub execution_blocked_at: f64,
    pub selected_at: f64,
    pub progress_at: f64,
    pub last_stall_review_at: f64,
    pub timestamp: f64,
    pub strategy_retry_ms: f64,
    pub strategy_stall_ms: f64,
    pub strategy_min_hold_ms: f64,
}

pub fn should_review(input: &ShouldReviewInput) -> bool {
    if !input.has_strategy {
        return true;
    }
    if input.strategy_leader_key != input.snap_leader_key {
        return true;
    }
    if input.status_status.as_deref() != Some("active") {
        return true;
    }
    if input.retry_at > input.timestamp {
        return false;
    }
    if input.last_decision_failed {
        return true;
    }
    if input.strategy_status.as_deref() == Some("blocked") {
        return true;
    }
    if input.execution_blocked_at.is_finite()
        && input.execution_blocked_at != 0.0
        && input.timestamp - input.execution_blocked_at >= input.strategy_retry_ms
    {
        return true;
    }
    let selected = js_nonneg(input.selected_at);
    let progress_ref = if input.progress_at.is_finite() && input.progress_at != 0.0 {
        js_nonneg(input.progress_at)
    } else {
        selected
    };
    let age = input.timestamp - selected;
    let stalled = input.timestamp - progress_ref >= input.strategy_stall_ms;
    if age < input.strategy_min_hold_ms {
        return false;
    }
    stalled && js_nonneg(input.last_stall_review_at) < progress_ref + input.strategy_stall_ms
}

#[derive(Clone, Debug)]
pub struct FallbackCandidate {
    pub id: String,
    pub objective: String,
}

pub fn fallback_index(
    leader_drive: &str,
    traits: [f64; 7],
    candidates: &[FallbackCandidate],
) -> Option<usize> {
    if candidates.is_empty() {
        return None;
    }
    // TRAITS = [sociability(0), commitment(1), caution(2), ambition(3), assertiveness(4), empathy(5), resilience(6)]
    let sociability = traits[0];
    let caution = traits[2];
    let ambition = traits[3];
    let empathy = traits[5];
    let score_for = |objective: &str| -> f64 {
        match objective {
            "advance_clan" => 3.0 + ambition / 3.0,
            "equip_roster" => 3.0 + empathy / 3.0,
            "raid_preparation" => 2.0 + ambition / 3.0 - caution / 4.0,
            "recruit" => 2.0 + sociability / 3.0,
            "treasury" => {
                1.0 + caution / 3.0 + if leader_drive == "wealth" { 3.0 } else { 0.0 }
            }
            "clan_hall" => ambition / 3.0,
            "maintain" => 0.0,
            _ => f64::NAN,
        }
    };

    let mut indices: Vec<usize> = (0..candidates.len()).collect();
    indices.sort_by(|&a, &b| {
        let sa = score_for(&candidates[a].objective);
        let sb = score_for(&candidates[b].objective);
        f64_cmp_desc(sa, sb).then_with(|| candidates[a].id.cmp(&candidates[b].id))
    });
    indices.first().copied()
}

pub fn spending_allowed(
    strategic_management_enabled: bool,
    mode: Option<&str>,
    version: Option<f64>,
    status: Option<&str>,
    objective: Option<&str>,
    kind: &str,
) -> bool {
    if !is_active(strategic_management_enabled, mode, version) || status != Some("active") {
        return true;
    }
    match objective {
        Some("treasury") => false,
        Some("clan_hall") => matches!(kind, "hall" | "hall_upgrade"),
        Some("equip_roster") | Some("raid_preparation") => kind == "equipment",
        Some("advance_clan") => kind == "level",
        _ => false,
    }
}

#[derive(Clone, Debug)]
pub struct SelectionUpgradeCandidate {
    pub member_id: f64,
    pub target_item_id: f64,
    pub member_found: bool,
    pub plan_is_acquisition: bool,
    pub plan_target_self_id: f64,
    pub plan_spot_id: Option<String>,
    pub plan_spot_is_null: bool,
    pub already_equipped: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SelectionDecision {
    pub use_original: bool,
    pub selected_member_id: Option<f64>,
}

pub fn selection_decision(
    strategic_management_enabled: bool,
    mode: Option<&str>,
    version: Option<f64>,
    objective: Option<&str>,
    target_source_id: Option<&str>,
    target_source_is_null: bool,
    candidates: &[SelectionUpgradeCandidate],
) -> SelectionDecision {
    if !is_active(strategic_management_enabled, mode, version)
        || !matches!(objective, Some("equip_roster") | Some("raid_preparation"))
    {
        return SelectionDecision {
            use_original: true,
            selected_member_id: None,
        };
    }

    let is_raid = objective == Some("raid_preparation");
    for c in candidates {
        let spot_matches = match (c.plan_spot_id.as_deref(), target_source_id) {
            (Some(a), Some(b)) => a == b,
            (None, None) => c.plan_spot_is_null == target_source_is_null,
            _ => false,
        };
        if c.member_found
            && c.plan_is_acquisition
            && c.plan_target_self_id == c.target_item_id
            && (!is_raid || spot_matches)
            && !c.already_equipped
        {
            return SelectionDecision {
                use_original: false,
                selected_member_id: Some(c.member_id),
            };
        }
    }

    SelectionDecision {
        use_original: false,
        selected_member_id: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            sha256_hex24(b""),
            "e3b0c44298fc1c149afbf4c8"
        );
        assert_eq!(
            sha256_hex24(b"abc"),
            "ba7816bf8f01cfea414140de"
        );
        assert_eq!(
            sha256_hex24(b"[\"advance_clan\",{\"level\":4}]"),
            "d2ec8da5df74452817807f57"
        );
    }

    #[test]
    fn warehouse_available_and_overlay_math() {
        let wh = vec![
            WarehouseRow {
                self_id: 1864.0,
                name: Some("Stem".to_string()),
                amount: 10.0,
                reserved_amount: 3.0,
            },
            WarehouseRow {
                self_id: 1864.0,
                name: None,
                amount: 5.0,
                reserved_amount: 8.0,
            },
            WarehouseRow {
                self_id: 1865.0,
                name: None,
                amount: 4.0,
                reserved_amount: 1.0,
            },
        ];
        assert_eq!(warehouse_available(&wh, 1864.0), 7.0);
        assert_eq!(warehouse_available(&wh, 1865.0), 3.0);

        let inv = vec![InventoryEntry {
            self_id: 1864.0,
            name: None,
            amount: 2.0,
        }];
        let mats = vec![
            PlanMaterialInput {
                self_id: 1864.0,
                missing: 5.0,
            },
            PlanMaterialInput {
                self_id: 1865.0,
                missing: 10.0,
            },
        ];
        let overlaid = overlay_warehouse_materials(&inv, Some("craft"), 123.0, &mats, &wh);
        assert_eq!(overlaid.len(), 2);
        assert_eq!(overlaid[0].amount, 5.0);
        assert_eq!(overlaid[0].new_inventory_amount, 7.0);
        assert_eq!(overlaid[0].resolved_name, "Stem");
        assert_eq!(overlaid[1].amount, 3.0);
        assert_eq!(overlaid[1].new_inventory_amount, 3.0);
        assert_eq!(overlaid[1].resolved_name, "Item 1865");

        assert!(overlay_warehouse_materials(&inv, Some("market"), 123.0, &mats, &wh).is_empty());
        assert!(overlay_warehouse_materials(&inv, Some("craft"), 0.0, &mats, &wh).is_empty());
    }

    #[test]
    fn keep_planned_town_and_retained_recipe() {
        assert_eq!(
            keep_planned_town(Some("Giran"), Some("npc"), 100.0, Some("npc"), 100.0),
            Some("Giran".to_string())
        );
        assert_eq!(
            keep_planned_town(Some("Giran"), Some("npc"), 100.0, Some("npc"), 200.0),
            None
        );
        assert_eq!(
            keep_planned_town(
                Some("Giran"),
                Some("afk_player_store"),
                100.0,
                Some("npc"),
                100.0
            ),
            None
        );

        let ret = retained_recipe(&RetainedRecipeInput {
            previous_strategy: Some("craft".to_string()),
            previous_status: Some("active".to_string()),
            previous_recipe_id: 366.0,
            previous_target_self_id: 2390.0,
            previous_target_slot: 15.0,
            ignore_existing_plan: false,
            has_strategic_target: true,
            strategic_item_id: 2390.0,
            strategic_slot: 15.0,
            allowed_recipe_ids: Some(vec![366.0]),
            craft_recipes: Some(vec![CraftRecipeRef {
                recipe_id: 366.0,
                product_id: 2390.0,
            }]),
            craft_providers: vec![],
            old_recipe_product_id: None,
            acquisition_target_allowed: true,
            excluded_target_ids: vec![],
        });
        assert_eq!(ret, Some(366.0));
    }

    #[test]
    fn strategy_target_key_ignores_economics() {
        let a = TargetKeyInput {
            objective: Some("equip_roster".to_string()),
            upgrades: Some(vec![
                UpgradeTargetRef {
                    member_id: 2.0,
                    item_id: 192.0,
                    slot: 7.0,
                },
                UpgradeTargetRef {
                    member_id: 1.0,
                    item_id: 100.0,
                    slot: 15.0,
                },
            ]),
            raw_target_json: None,
            target_is_null: false,
            target_level: None,
            target_roles: None,
            target_members: None,
            target_adena: None,
            target_hall_id: None,
        };
        let mut b = a.clone();
        b.upgrades.as_mut().unwrap().reverse();
        assert_eq!(target_key(&a), target_key(&b));
    }

    #[test]
    fn snapshot_progress_should_review_fallback_and_spending() {
        let members = vec![
            SummaryMemberInput {
                id: 1.0,
                class_id: 4.0,
                level: 55.0,
                role: "tank".to_string(),
                is_available: true,
                cap_tank: true,
                cap_healer: false,
                cap_buffer: false,
                equipped: vec![],
                plan_target_self_id: 1001.0,
            },
            SummaryMemberInput {
                id: 2.0,
                class_id: 16.0,
                level: 55.0,
                role: "healer".to_string(),
                is_available: true,
                cap_tank: false,
                cap_healer: true,
                cap_buffer: false,
                equipped: vec![],
                plan_target_self_id: 1002.0,
            },
            SummaryMemberInput {
                id: 3.0,
                class_id: 17.0,
                level: 55.0,
                role: "buffer".to_string(),
                is_available: true,
                cap_tank: false,
                cap_healer: false,
                cap_buffer: true,
                equipped: vec![],
                plan_target_self_id: 0.0,
            },
        ];

        let snap = snapshot(&SnapshotInput {
            summary_input: SummaryInput {
                clan_level_raw: 3.0,
                clan_capacity_level: 3.0,
                leader_id: 1.0,
                leader_drive: Some("wealth".to_string()),
                leader_traits: [
                    Some(0.0),
                    Some(0.5),
                    Some(1.0),
                    Some(0.0),
                    Some(0.5),
                    Some(0.0),
                    Some(0.5),
                ],
                members,
                warehouse: vec![WarehouseRow {
                    self_id: 57.0,
                    name: None,
                    amount: 10_000.0,
                    reserved_amount: 0.0,
                }],
                hall_id: None,
                maintenance: 0.0,
                income: 10_000.0,
                failure_counts: vec![],
            },
            bot_level: 60.0,
            advance_adena_cost: 0.0,
            equip_candidates: vec![EquipmentTargetCandidateInput {
                member_id: 2.0,
                item_id: 1002.0,
                slot: 7.0,
                role: "healer".to_string(),
                plan_status: "active".to_string(),
                plan_strategy: "direct_drop".to_string(),
                cost_raw: 0.0,
                effort_raw: 20.0,
                source_id: Some("raid:12001".to_string()),
                raid: true,
                already_equipped: false,
            }],
            open_halls: vec![],
            member_towns: vec![],
            preferred_hall_id: 0.0,
            has_active_strategy: false,
            active_target_adena: None,
        });

        let cands: Vec<FallbackCandidate> = snap
            .candidates
            .iter()
            .map(|c| FallbackCandidate {
                id: c.id.clone(),
                objective: c.objective.clone(),
            })
            .collect();
        let traits_f64: [f64; 7] = snap.state.leader.traits.map(|t| t as f64);
        let idx = fallback_index(&snap.state.leader.drive, traits_f64, &cands).unwrap();
        assert_eq!(snap.candidates[idx].objective, "treasury");

        assert!(!spending_allowed(
            true,
            Some("autonomous"),
            Some(1.0),
            Some("active"),
            Some("treasury"),
            "equipment"
        ));
        assert!(spending_allowed(
            true,
            Some("autonomous"),
            Some(1.0),
            Some("active"),
            Some("equip_roster"),
            "equipment"
        ));
        assert!(!spending_allowed(
            true,
            Some("autonomous"),
            Some(1.0),
            Some("active"),
            Some("equip_roster"),
            "level"
        ));
    }

    #[test]
    fn fallback_handles_nan_without_panicking() {
        let cands = vec![
            FallbackCandidate {
                id: "maintain".into(),
                objective: "maintain".into(),
            },
            FallbackCandidate {
                id: "unknown".into(),
                objective: "unknown".into(),
            },
        ];
        let idx = fallback_index("progression", [f64::NAN; 7], &cands);
        assert_eq!(idx, Some(0));
    }

    #[test]
    fn progress_should_review_and_selection_edge_cases() {
        let m1 = SummaryMemberInput {
            id: 1.0,
            class_id: 4.0,
            level: 60.0,
            role: "tank".to_string(),
            is_available: true,
            cap_tank: true,
            cap_healer: false,
            cap_buffer: false,
            equipped: vec![(192.0, 7.0), (20.0, 7.0)],
            plan_target_self_id: 0.0,
        };
        let mut members = vec![m1];
        for id in 2..=4 {
            members.push(SummaryMemberInput {
                id: id as f64,
                class_id: 2.0,
                level: 60.0,
                role: "dps".to_string(),
                is_available: true,
                cap_tank: false,
                cap_healer: false,
                cap_buffer: false,
                equipped: vec![],
                plan_target_self_id: 0.0,
            });
        }
        let s = summary(&SummaryInput {
            clan_level_raw: 3.0,
            clan_capacity_level: 3.0,
            leader_id: 1.0,
            leader_drive: None,
            leader_traits: [None; 7],
            members: members.clone(),
            warehouse: vec![],
            hall_id: None,
            maintenance: 0.0,
            income: 0.0,
            failure_counts: vec![],
        });
        assert_eq!(s.leader.drive, "progression");
        // "192,7" sorts before "20,7" lexicographically (matching JS Array.sort()).
        assert_eq!(s.roster[0].equipped, vec![(192.0, 7.0), (20.0, 7.0)]);
        assert_eq!(s.roles, vec![("tank".to_string(), 1), ("dps".to_string(), 3)]);

        let prog = progress(&ProgressInput {
            objective: "advance_clan".to_string(),
            summary_input: SummaryInput {
                clan_level_raw: 3.0,
                clan_capacity_level: 3.0,
                leader_id: 1.0,
                leader_drive: None,
                leader_traits: [None; 7],
                members,
                warehouse: vec![],
                hall_id: None,
                maintenance: 0.0,
                income: 0.0,
                failure_counts: vec![],
            },
            bot_level: 60.0,
            target_level: Some(4.0),
            target_adena: 0.0,
            target_members: 0.0,
            target_roles: vec![],
            target_hall_id: 0.0,
            target_source_id: None,
            upgrades: vec![],
            contributed: 0.0,
            scaled_adena_req: 0.0,
            goal_is_alliance_trial: true,
            goal_progress: 15.0,
            goal_required: 30.0,
            blocked_spot_ids: vec![],
            open_hall_ids: vec![],
        });
        assert_eq!(prog.percent, 47);
        assert_eq!(prog.status, "active");

        assert!(should_review(&ShouldReviewInput {
            has_strategy: true,
            strategy_leader_key: Some("a".into()),
            snap_leader_key: Some("a".into()),
            status_status: Some("active".into()),
            retry_at: 0.0,
            last_decision_failed: false,
            strategy_status: Some("active".into()),
            execution_blocked_at: 0.0,
            selected_at: 1000.0,
            progress_at: 1000.0,
            last_stall_review_at: 1000.0,
            timestamp: 1000.0 + 6.0 * 3600.0 * 1000.0,
            strategy_retry_ms: 300_000.0,
            strategy_stall_ms: 6.0 * 3600.0 * 1000.0,
            strategy_min_hold_ms: 1_800_000.0,
        }));

        // undefined spotId !== null target.sourceId
        let sel = selection_decision(
            true,
            Some("autonomous"),
            Some(1.0),
            Some("raid_preparation"),
            None,
            true,
            &[SelectionUpgradeCandidate {
                member_id: 1.0,
                target_item_id: 100.0,
                member_found: true,
                plan_is_acquisition: true,
                plan_target_self_id: 100.0,
                plan_spot_id: None,
                plan_spot_is_null: false,
                already_equipped: false,
            }],
        );
        assert_eq!(
            sel,
            SelectionDecision {
                use_original: false,
                selected_member_id: None
            }
        );

        assert!(market_affordable(Some("market"), None, Some(500.0), 500.0));
        assert!(!market_affordable(Some("market"), Some(600.0), Some(500.0), 500.0));
        assert!(target_matches(true, 10.0, 7.0, 10.0, 7.0));
        assert!(!target_matches(true, 10.0, 7.0, 11.0, 7.0));
    }
}
