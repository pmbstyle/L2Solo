#![forbid(unsafe_code)]
//! Pure-safe domain kernels for `BotLifeState` (`src/GameServer/Bot/Population/BotLifeState.js`).
//! Zero external dependencies, zero `napi` dependencies, zero global mutable state.

use std::collections::{HashMap, HashSet};

use crate::{f64_cmp_asc, f64_cmp_desc, finite_or, num_or};

#[inline]
pub fn f64_key(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else if v.is_nan() {
        f64::NAN.to_bits()
    } else {
        v.to_bits()
    }
}

#[inline]
pub fn is_safe_int(v: f64) -> bool {
    v.is_finite() && v.fract() == 0.0 && v.abs() <= 9_007_199_254_740_991.0
}

// ===========================================================================
// 1. Inventory Summary & Equipment Audit
// ===========================================================================

#[derive(Clone, Debug, PartialEq)]
pub struct RawItemInput {
    pub self_id: f64,
    pub amount: f64,
    pub stackable: bool,
    pub equipped: bool,
    pub slot: f64,
    pub enchant: f64,
    pub instance_id: Option<f64>,
    pub name: String,
    pub rank: String,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InventoryInstanceOutput {
    pub id: Option<f64>,
    pub amount: f64,
    pub enchant: f64,
    pub equipped: bool,
    pub slot: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InventoryItemOutput {
    pub self_id: f64,
    pub name: String,
    pub amount: f64,
    pub equipped: bool,
    pub equipped_count: usize,
    pub equipped_slots: Vec<f64>,
    pub stackable: bool,
    pub slot: f64,
    pub rank: String,
    pub kind: String,
    pub enchant: Option<f64>,
    pub instances: Option<Vec<InventoryInstanceOutput>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InventorySummaryOutput {
    pub items: Vec<InventoryItemOutput>,
    pub adena: f64,
}

fn dedup_sorted_positive_slots(slots: Vec<f64>) -> Vec<f64> {
    let mut seen = HashSet::new();
    let mut out: Vec<f64> = slots
        .into_iter()
        .filter(|s| s.is_finite() && *s > 0.0 && seen.insert(f64_key(*s)))
        .collect();
    out.sort_by(|a, b| f64_cmp_asc(*a, *b));
    out
}

pub fn inventory_summary(items: &[RawItemInput]) -> InventorySummaryOutput {
    let mut index_by_id: HashMap<u64, usize> = HashMap::new();
    let mut entries: Vec<InventoryItemOutput> = Vec::new();

    for item in items {
        if !item.self_id.is_finite()
            || item.self_id == 0.0
            || !item.amount.is_finite()
            || item.amount <= 0.0
        {
            continue;
        }
        let key = f64_key(item.self_id);
        let slot = finite_or(item.slot, 0.0);
        let cur_enchant = if item.enchant.is_finite() && item.enchant != 0.0 {
            item.enchant
        } else {
            0.0
        };
        let inst_id = match item.instance_id {
            Some(id) if id.is_finite() && id != 0.0 => Some(id),
            _ => None,
        };

        if !item.stackable {
            let inst = InventoryInstanceOutput {
                id: inst_id,
                amount: item.amount,
                enchant: cur_enchant,
                equipped: item.equipped,
                slot,
            };
            if let Some(&idx) = index_by_id.get(&key) {
                let entry = &mut entries[idx];
                let instances = entry.instances.get_or_insert_with(Vec::new);
                instances.push(inst);
                let raw_slots: Vec<f64> = instances
                    .iter()
                    .filter(|i| i.equipped && i.slot > 0.0)
                    .map(|i| i.slot)
                    .collect();
                let equipped_slots = dedup_sorted_positive_slots(raw_slots);
                let mut enchant_set = HashSet::new();
                let mut first_enchant = 0.0;
                for (i, instance) in instances.iter().enumerate() {
                    if i == 0 {
                        first_enchant = instance.enchant;
                    }
                    enchant_set.insert(f64_key(instance.enchant));
                }
                entry.name = item.name.clone();
                entry.amount = instances.iter().map(|i| i.amount).sum();
                entry.equipped = !equipped_slots.is_empty();
                entry.equipped_count = equipped_slots.len();
                entry.equipped_slots = equipped_slots;
                entry.stackable = false;
                entry.slot = num_or(entry.slot, slot);
                entry.rank = item.rank.clone();
                entry.kind = item.kind.clone();
                entry.enchant = if enchant_set.len() == 1 {
                    Some(first_enchant)
                } else {
                    None
                };
            } else {
                let equipped_slots = if inst.equipped && inst.slot > 0.0 {
                    vec![inst.slot]
                } else {
                    Vec::new()
                };
                let idx = entries.len();
                index_by_id.insert(key, idx);
                entries.push(InventoryItemOutput {
                    self_id: item.self_id,
                    name: item.name.clone(),
                    amount: inst.amount,
                    equipped: !equipped_slots.is_empty(),
                    equipped_count: equipped_slots.len(),
                    equipped_slots,
                    stackable: false,
                    slot,
                    rank: item.rank.clone(),
                    kind: item.kind.clone(),
                    enchant: Some(cur_enchant),
                    instances: Some(vec![inst]),
                });
            }
        } else if let Some(&idx) = index_by_id.get(&key) {
            let entry = &mut entries[idx];
            let mut raw_slots = entry.equipped_slots.clone();
            if item.equipped && slot > 0.0 {
                raw_slots.push(slot);
            }
            let equipped_slots = dedup_sorted_positive_slots(raw_slots);
            let next_enchant = match entry.enchant {
                Some(prev) if f64_key(prev) == f64_key(cur_enchant) => Some(cur_enchant),
                _ => None,
            };
            entry.name = item.name.clone();
            entry.amount += item.amount;
            entry.equipped = !equipped_slots.is_empty();
            entry.equipped_count = equipped_slots.len();
            entry.equipped_slots = equipped_slots;
            entry.stackable = true;
            entry.slot = num_or(entry.slot, slot);
            entry.rank = item.rank.clone();
            entry.kind = item.kind.clone();
            entry.enchant = next_enchant;
            entry.instances = None;
        } else {
            let equipped_slots = if item.equipped && slot > 0.0 {
                vec![slot]
            } else {
                Vec::new()
            };
            let idx = entries.len();
            index_by_id.insert(key, idx);
            entries.push(InventoryItemOutput {
                self_id: item.self_id,
                name: item.name.clone(),
                amount: item.amount,
                equipped: !equipped_slots.is_empty(),
                equipped_count: equipped_slots.len(),
                equipped_slots,
                stackable: true,
                slot,
                rank: item.rank.clone(),
                kind: item.kind.clone(),
                enchant: Some(cur_enchant),
                instances: None,
            });
        }
    }

    entries.sort_by(|a, b| f64_cmp_asc(a.self_id, b.self_id));
    let adena = entries
        .iter()
        .find(|e| f64_key(e.self_id) == f64_key(57.0))
        .map(|e| e.amount)
        .unwrap_or(0.0);

    InventorySummaryOutput {
        items: entries,
        adena,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EquipmentAuditInstanceInput {
    pub equipped: bool,
    pub slot: f64,
    pub enchant: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EquipmentAuditItemInput {
    pub self_id: f64,
    pub name: String,
    pub rank: String,
    pub kind: String,
    pub template_kind: String,
    pub template_slot: f64,
    pub item_slot: f64,
    pub enchant: f64,
    pub equipped_slots: Vec<f64>,
    pub weapon_equipped_slots: Vec<f64>,
    pub instances: Vec<EquipmentAuditInstanceInput>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EquipmentSlotEntry {
    pub self_id: f64,
    pub name: String,
    pub slot: f64,
    pub rank: String,
    pub kind: String,
    pub enchant: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EquipmentAuditOutput {
    pub equipment: Vec<EquipmentSlotEntry>,
    pub has_two_handed_weapon: bool,
    pub has_incompatible_shield: bool,
    pub has_conflicting_weapons: bool,
}

pub fn equipment_audit(
    items: &[EquipmentAuditItemInput],
    uses_shield: bool,
    plan_target_slot: f64,
) -> EquipmentAuditOutput {
    let mut equipment = Vec::new();
    let mut has_two_handed_weapon = false;

    for item in items {
        let effective_slot = num_or(finite_or(item.template_slot, 0.0), finite_or(item.item_slot, 0.0));
        let effective_kind = if !item.template_kind.is_empty() {
            item.template_kind.as_str()
        } else {
            item.kind.as_str()
        };
        if effective_slot == 14.0
            && effective_kind.starts_with("Weapon.")
            && item.equipped_slots.iter().any(|s| *s == 14.0)
        {
            has_two_handed_weapon = true;
        }
        for &slot in &item.equipped_slots {
            let slot_key = f64_key(slot);
            let inst_enchant = item
                .instances
                .iter()
                .find(|inst| inst.equipped && f64_key(inst.slot) == slot_key)
                .map(|inst| inst.enchant);
            let raw_enchant = inst_enchant.unwrap_or(item.enchant);
            let enchant = if raw_enchant.is_finite() && raw_enchant != 0.0 {
                raw_enchant
            } else {
                0.0
            };
            equipment.push(EquipmentSlotEntry {
                self_id: item.self_id,
                name: item.name.clone(),
                slot,
                rank: if item.rank.is_empty() {
                    "none".to_string()
                } else {
                    item.rank.clone()
                },
                kind: item.kind.clone(),
                enchant,
            });
        }
    }

    equipment.sort_by(|a, b| {
        f64_cmp_asc(a.slot, b.slot).then_with(|| f64_cmp_asc(a.self_id, b.self_id))
    });

    let mut has_incompatible_shield = plan_target_slot == 8.0 && has_two_handed_weapon;
    let mut weapon_count: usize = 0;

    for item in items {
        let effective_slot = num_or(finite_or(item.template_slot, 0.0), finite_or(item.item_slot, 0.0));
        let effective_kind = if !item.template_kind.is_empty() {
            item.template_kind.as_str()
        } else {
            item.kind.as_str()
        };
        if !has_incompatible_shield
            && effective_slot == 8.0
            && item.equipped_slots.iter().any(|s| *s == 8.0)
            && (!uses_shield || has_two_handed_weapon)
        {
            has_incompatible_shield = true;
        }
        if effective_kind.starts_with("Weapon.") {
            weapon_count += item
                .weapon_equipped_slots
                .iter()
                .filter(|s| **s == 7.0 || **s == 14.0)
                .count();
        }
    }

    EquipmentAuditOutput {
        equipment,
        has_two_handed_weapon,
        has_incompatible_shield,
        has_conflicting_weapons: weapon_count > 1,
    }
}

// ===========================================================================
// 2. Market Purchase & NPC Liquidation
// ===========================================================================

#[derive(Clone, Debug, PartialEq)]
pub struct MarketPurchaseInvItem {
    pub key: String,
    pub self_id: f64,
    pub equipped_slots: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MarketPurchaseInput {
    pub plan_only: bool,
    pub commanded: bool,
    pub has_state: bool,
    pub state_adena: f64,
    pub self_id: f64,
    pub price: f64,
    pub qty: f64,
    pub template_exists: bool,
    pub slot: f64,
    pub wearable: bool,
    pub crystal_input: f64,
    pub crystal_worn: f64,
    pub arrow_admitted_ok: bool,
    pub combination_amount: f64,
    pub has_two_handed_on_loadout: bool,
    pub requested_equip_slot: f64,
    pub existing_amount: f64,
    pub existing_stackable: bool,
    pub existing_slots: Vec<f64>,
    pub inventory_items: Vec<MarketPurchaseInvItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MarketPurchaseClearedItem {
    pub key: String,
    pub remaining_slots: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MarketPurchaseOutput {
    pub blocker: Option<String>,
    pub valid: bool,
    pub total_price: f64,
    pub new_adena: f64,
    pub new_amount: f64,
    pub stackable: bool,
    pub equipped: bool,
    pub equipped_count: usize,
    pub equipped_slots: Vec<f64>,
    pub cleared_items: Vec<MarketPurchaseClearedItem>,
}

fn pair_slots_for(slot: f64) -> &'static [f64] {
    if slot == 1.0 || slot == 2.0 {
        &[1.0, 2.0]
    } else if slot == 4.0 || slot == 5.0 {
        &[4.0, 5.0]
    } else {
        &[]
    }
}

fn evaluate_market_blocker(input: &MarketPurchaseInput) -> Option<String> {
    if !input.template_exists || !is_safe_int(input.qty) || input.qty <= 0.0 {
        return None;
    }
    if !input.arrow_admitted_ok {
        return Some("arrow_stock_limit".to_string());
    }
    if input.commanded {
        return None;
    }
    let slot = finite_or(input.slot, 0.0);
    if slot <= 0.0 {
        return None;
    }
    let pair_cap: f64 = if pair_slots_for(slot).is_empty() { 1.0 } else { 2.0 };
    let crystal_input = finite_or(input.crystal_input, 0.0);
    let crystal_worn = finite_or(input.crystal_worn, 0.0);
    let combo = finite_or(input.combination_amount, 0.0);
    let capacity = pair_cap.max(combo).max(crystal_input + crystal_worn);
    let owned = finite_or(input.existing_amount, 0.0).max(0.0);
    if owned + input.qty > capacity {
        return Some("already_owned".to_string());
    }
    if crystal_input == 0.0 && slot == 8.0 && input.has_two_handed_on_loadout {
        return Some("incompatible_loadout".to_string());
    }
    None
}

pub fn plan_market_purchase(input: &MarketPurchaseInput) -> MarketPurchaseOutput {
    let empty = MarketPurchaseOutput {
        blocker: None,
        valid: false,
        total_price: 0.0,
        new_adena: 0.0,
        new_amount: 0.0,
        stackable: false,
        equipped: false,
        equipped_count: 0,
        equipped_slots: Vec::new(),
        cleared_items: Vec::new(),
    };

    let blocker = evaluate_market_blocker(input);
    if input.plan_only {
        return MarketPurchaseOutput { blocker, ..empty };
    }

    if !is_safe_int(input.qty) || input.qty <= 0.0 {
        return empty;
    }
    let self_id = finite_or(input.self_id, 0.0);
    let price = finite_or(input.price, 0.0);
    let total_price = price * input.qty;
    let state_adena = finite_or(input.state_adena, 0.0);
    if !input.has_state || self_id == 0.0 || price <= 0.0 || state_adena < total_price {
        return empty;
    }
    if !input.template_exists {
        return empty;
    }

    let slot = finite_or(input.slot, 0.0);
    let crystal_input = finite_or(input.crystal_input, 0.0);
    let pair_slots = pair_slots_for(slot);
    if crystal_input == 0.0
        && slot > 0.0
        && input.qty > 1.0
        && (pair_slots.is_empty() || input.qty > 2.0)
    {
        return empty;
    }
    if blocker.is_some() {
        return MarketPurchaseOutput { blocker, ..empty };
    }

    let mut purchase_slots = if crystal_input != 0.0 {
        input.existing_slots.clone()
    } else {
        Vec::new()
    };
    let mut cleared_items = Vec::new();

    if input.wearable && !pair_slots.is_empty() {
        let mut occupied: HashSet<u64> = HashSet::new();
        for item in &input.inventory_items {
            for &s in &item.equipped_slots {
                occupied.insert(f64_key(s));
            }
        }
        let req_slot = finite_or(input.requested_equip_slot, 0.0);
        let count_usize = input.qty as usize;
        for _ in 0..count_usize {
            let desired = if pair_slots.contains(&req_slot) && !purchase_slots.contains(&req_slot) {
                Some(req_slot)
            } else {
                pair_slots
                    .iter()
                    .copied()
                    .find(|c| !occupied.contains(&f64_key(*c)) && !purchase_slots.contains(c))
                    .or_else(|| {
                        pair_slots
                            .iter()
                            .copied()
                            .find(|c| !input.existing_slots.contains(c) && !purchase_slots.contains(c))
                    })
            };
            if let Some(d) = desired {
                purchase_slots.push(d);
            }
        }
        let desired_keys: HashSet<u64> = purchase_slots.iter().map(|s| f64_key(*s)).collect();
        let self_key = f64_key(self_id);
        for item in &input.inventory_items {
            if f64_key(item.self_id) == self_key {
                continue;
            }
            if item
                .equipped_slots
                .iter()
                .any(|s| desired_keys.contains(&f64_key(*s)))
            {
                let remaining: Vec<f64> = item
                    .equipped_slots
                    .iter()
                    .copied()
                    .filter(|s| !desired_keys.contains(&f64_key(*s)))
                    .collect();
                cleared_items.push(MarketPurchaseClearedItem {
                    key: item.key.clone(),
                    remaining_slots: remaining,
                });
            }
        }
        let mut merged = input.existing_slots.clone();
        merged.extend(purchase_slots.iter().copied());
        let mut seen = HashSet::new();
        merged.retain(|s| seen.insert(f64_key(*s)));
        merged.truncate(pair_slots.len());
        merged.sort_by(|a, b| f64_cmp_asc(*a, *b));
        purchase_slots = merged;
    } else if input.wearable && slot > 0.0 {
        let slot_key = f64_key(slot);
        for item in &input.inventory_items {
            if item.equipped_slots.iter().any(|s| f64_key(*s) == slot_key) {
                cleared_items.push(MarketPurchaseClearedItem {
                    key: item.key.clone(),
                    remaining_slots: Vec::new(),
                });
            }
        }
    }

    let equipped_slots = if crystal_input != 0.0 {
        purchase_slots
    } else if input.wearable {
        if !pair_slots.is_empty() {
            purchase_slots
        } else if slot > 0.0 {
            vec![slot]
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    let equipped = !equipped_slots.is_empty();
    let equipped_count = equipped_slots.len();
    let stackable = slot == 0.0 || input.existing_stackable;
    let new_amount = finite_or(input.existing_amount, 0.0) + input.qty;

    MarketPurchaseOutput {
        blocker: None,
        valid: true,
        total_price,
        new_adena: state_adena - total_price,
        new_amount,
        stackable,
        equipped,
        equipped_count,
        equipped_slots,
        cleared_items,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NpcLiqInstance {
    pub id: f64,
    pub equipped: bool,
    pub enchant: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NpcLiqInvItem {
    pub self_id: f64,
    pub amount: f64,
    pub equipped_count: f64,
    pub sale_free_amount: f64,
    pub is_arrow: bool,
    pub arrow_sale_amount: f64,
    pub instances: Vec<NpcLiqInstance>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NpcLiqCandidate {
    pub self_id: f64,
    pub count: f64,
    pub npc_price: f64,
    pub enchant: f64,
    pub has_object_ids: bool,
    pub object_ids: Vec<f64>,
    pub blocked: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NpcLiqRemoval {
    pub self_id: f64,
    pub enchant: f64,
    pub count: f64,
    pub has_object_ids: bool,
    pub object_ids: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NpcLiqSold {
    pub self_id: f64,
    pub amount: f64,
    pub price: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NpcLiquidationOutput {
    pub removals: Vec<NpcLiqRemoval>,
    pub sold: Vec<NpcLiqSold>,
    pub payout: f64,
    pub rounded_payout: f64,
    pub new_adena: f64,
}

pub fn plan_npc_liquidation(
    state_adena: f64,
    inventory_items: &[NpcLiqInvItem],
    candidates: &[NpcLiqCandidate],
) -> NpcLiquidationOutput {
    let mut inv_by_id: HashMap<u64, NpcLiqInvItem> = HashMap::new();
    for item in inventory_items {
        if item.self_id.is_finite() && item.self_id != 0.0 {
            inv_by_id.insert(f64_key(item.self_id), item.clone());
        }
    }

    let mut payout = 0.0;
    let mut removals = Vec::new();
    let mut sold = Vec::new();

    for cand in candidates {
        let self_id = finite_or(cand.self_id, 0.0);
        if self_id == 0.0 || self_id == 57.0 || cand.blocked {
            continue;
        }
        let key = f64_key(self_id);
        let Some(existing) = inv_by_id.get_mut(&key) else {
            continue;
        };
        let free = if cand.self_id.is_finite() && existing.is_arrow {
            existing.sale_free_amount.min(existing.arrow_sale_amount)
        } else {
            existing.sale_free_amount
        };
        let equipped_count = existing.equipped_count.max(0.0);
        let selected_set: Option<HashSet<u64>> = if cand.has_object_ids {
            Some(cand.object_ids.iter().map(|id| f64_key(*id)).collect())
        } else {
            None
        };
        let cand_enchant = finite_or(cand.enchant, 0.0);
        let matched_indices: Option<Vec<usize>> = if !existing.instances.is_empty() {
            Some(
                existing
                    .instances
                    .iter()
                    .enumerate()
                    .filter(|(_, inst)| {
                        !inst.equipped
                            && f64_key(finite_or(inst.enchant, 0.0)) == f64_key(cand_enchant)
                            && selected_set
                                .as_ref()
                                .map(|s| s.contains(&f64_key(inst.id)))
                                .unwrap_or(true)
                    })
                    .map(|(i, _)| i)
                    .collect(),
            )
        } else {
            None
        };
        let instance_cap = matched_indices
            .as_ref()
            .map(|v| v.len() as f64)
            .unwrap_or(existing.amount);
        let amount = (existing.amount - equipped_count)
            .max(0.0)
            .min(finite_or(cand.count, 0.0).max(0.0))
            .min(free)
            .min(instance_cap);
        let price = finite_or(cand.npc_price, 0.0).max(0.0);
        if !amount.is_finite() || !price.is_finite() || amount <= 0.0 || price <= 0.0 {
            continue;
        }

        existing.amount = (existing.amount - amount).max(0.0);
        existing.sale_free_amount = (existing.sale_free_amount - amount).max(0.0);
        if existing.is_arrow {
            existing.arrow_sale_amount = (existing.arrow_sale_amount - amount).max(0.0);
        }
        if let Some(indices) = matched_indices {
            let remove_count = (amount.floor() as usize).min(indices.len());
            let to_remove: HashSet<usize> = indices.into_iter().take(remove_count).collect();
            let mut next_instances = Vec::with_capacity(existing.instances.len() - to_remove.len());
            for (idx, inst) in existing.instances.drain(..).enumerate() {
                if !to_remove.contains(&idx) {
                    next_instances.push(inst);
                }
            }
            existing.instances = next_instances;
        }

        let unique_obj_ids = if let Some(ref set) = selected_set {
            let mut seen = HashSet::new();
            cand.object_ids
                .iter()
                .copied()
                .filter(|id| set.contains(&f64_key(*id)) && seen.insert(f64_key(*id)))
                .collect()
        } else {
            Vec::new()
        };

        payout += amount * price;
        removals.push(NpcLiqRemoval {
            self_id,
            enchant: cand.enchant,
            count: amount,
            has_object_ids: cand.has_object_ids,
            object_ids: unique_obj_ids,
        });
        sold.push(NpcLiqSold {
            self_id,
            amount,
            price,
        });
    }

    let base_adena = finite_or(state_adena, 0.0);
    NpcLiquidationOutput {
        removals,
        sold,
        payout,
        rounded_payout: payout.round(),
        new_adena: base_adena + payout,
    }
}

// ===========================================================================
// 3. Target Combat Telemetry & Cold Resolve Plan
// ===========================================================================

#[derive(Clone, Debug, PartialEq)]
pub struct TargetCombatEntry {
    pub key: String,
    pub resolves: f64,
    pub defeated: f64,
    pub target_kills: f64,
    pub interruptions: f64,
    pub last_resolved_at: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TargetCombatInput {
    pub target_on_spot: f64,
    pub target_npc_id: f64,
    pub fought_npc_ids: Vec<f64>,
    pub aggregate: bool,
    pub population_telemetry_owner: bool,
    pub timestamp: f64,
    pub prev_target_npc_id: f64,
    pub prev_resolves: f64,
    pub prev_defeated: f64,
    pub prev_target_kills: f64,
    pub prev_interruptions: f64,
    pub prev_last_resolved_at: f64,
    pub population_targets: Vec<TargetCombatEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TargetCombatOutput {
    pub target_npc_id: f64,
    pub resolves: f64,
    pub defeated: f64,
    pub target_kills: f64,
    pub interruptions: f64,
    pub last_resolved_at: f64,
    pub last_defeated_npc_ids: Vec<f64>,
    pub population_targets: Vec<TargetCombatEntry>,
}

fn fmt_js_int_key(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < (i64::MAX as f64) {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

pub fn target_combat_telemetry(input: &TargetCombatInput) -> Option<TargetCombatOutput> {
    if input.target_on_spot != 1.0 {
        return None;
    }
    let target_npc_id = finite_or(input.target_npc_id, 0.0);
    if target_npc_id <= 0.0 {
        return None;
    }
    let target_key = fmt_js_int_key(target_npc_id);
    let defeated_npc_ids: Vec<f64> = input
        .fought_npc_ids
        .iter()
        .copied()
        .filter(|id| id.is_finite() && *id > 0.0)
        .collect();
    let target_kills = defeated_npc_ids
        .iter()
        .filter(|id| f64_key(**id) == f64_key(target_npc_id))
        .count() as f64;
    let defeated_len = defeated_npc_ids.len() as f64;
    let interruptions = defeated_len - target_kills;

    let mut pop_map: HashMap<String, usize> = HashMap::new();
    let mut pop_entries: Vec<TargetCombatEntry> = Vec::with_capacity(input.population_targets.len() + 1);
    for entry in &input.population_targets {
        let idx = pop_entries.len();
        pop_map.insert(entry.key.clone(), idx);
        pop_entries.push(entry.clone());
    }

    let prev_pop = pop_map
        .get(&target_key)
        .map(|&idx| &pop_entries[idx]);

    let (base_resolves, base_defeated, base_kills, base_interruptions) =
        if input.prev_target_npc_id.is_finite()
            && f64_key(input.prev_target_npc_id) == f64_key(target_npc_id)
        {
            (
                finite_or(input.prev_resolves, 0.0),
                finite_or(input.prev_defeated, 0.0),
                finite_or(input.prev_target_kills, 0.0),
                finite_or(input.prev_interruptions, 0.0),
            )
        } else if let Some(prev) = prev_pop {
            (
                finite_or(prev.resolves, 0.0),
                finite_or(prev.defeated, 0.0),
                finite_or(prev.target_kills, 0.0),
                finite_or(prev.interruptions, 0.0),
            )
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };

    let resolves = base_resolves + 1.0;
    let defeated = base_defeated + defeated_len;
    let cur_target_kills = base_kills + target_kills;
    let cur_interruptions = base_interruptions + interruptions;

    if !input.aggregate || input.population_telemetry_owner {
        if let Some(&idx) = pop_map.get(&target_key) {
            let entry = &mut pop_entries[idx];
            entry.resolves = finite_or(entry.resolves, 0.0) + 1.0;
            entry.defeated = finite_or(entry.defeated, 0.0) + defeated_len;
            entry.target_kills = finite_or(entry.target_kills, 0.0) + target_kills;
            entry.interruptions = finite_or(entry.interruptions, 0.0) + interruptions;
            entry.last_resolved_at = input.timestamp;
        } else {
            pop_entries.push(TargetCombatEntry {
                key: target_key,
                resolves: 1.0,
                defeated: defeated_len,
                target_kills,
                interruptions,
                last_resolved_at: input.timestamp,
            });
        }
    }

    pop_entries.sort_by(|a, b| {
        f64_cmp_desc(
            finite_or(a.last_resolved_at, 0.0),
            finite_or(b.last_resolved_at, 0.0),
        )
    });
    pop_entries.truncate(24);

    Some(TargetCombatOutput {
        target_npc_id,
        resolves,
        defeated,
        target_kills: cur_target_kills,
        interruptions: cur_interruptions,
        last_resolved_at: input.timestamp,
        last_defeated_npc_ids: defeated_npc_ids,
        population_targets: pop_entries,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct MaterializedItemQty {
    pub self_id: f64,
    pub amount: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SummonMatInput {
    pub key: String,
    pub stock_amount: f64,
    pub patch_remaining: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShotStockInput {
    pub self_id: f64,
    pub state_amount: f64,
    pub patch_remaining: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrepareResolveInput {
    pub now_ms: f64,
    pub opt_timestamp: Option<f64>,
    pub opt_written_at: Option<f64>,
    pub prev_level: f64,
    pub progression_level: f64,
    pub exp_accepted: f64,
    pub prev_sp: f64,
    pub mat_sp: f64,
    pub prev_adena: f64,
    pub mat_adena: f64,
    pub mat_items: Vec<MaterializedItemQty>,
    pub prev_deaths: f64,
    pub patch_death_count: Option<f64>,
    pub patch_activity: Option<String>,
    pub state_activity: String,
    pub debug_died: bool,
    pub has_restore_exp_percent: bool,
    pub has_clear_death_exp: bool,
    pub prev_fights_won: f64,
    pub debug_wins: f64,
    pub prev_fights_resolved: f64,
    pub debug_fights: f64,
    pub prev_exp_earned: f64,
    pub prev_sp_earned: f64,
    pub prev_adena_earned: f64,
    pub has_patched_travel: bool,
    pub target_combat: TargetCombatInput,
    pub summon_materials: Vec<SummonMatInput>,
    pub shot_actions: f64,
    pub shot_primary_id: f64,
    pub shot_per_action: f64,
    pub shot_stocks: Vec<ShotStockInput>,
    pub prev_last_hot_at: Option<f64>,
    pub prev_activity_started_at: Option<f64>,
    pub done_at: Option<f64>,
    pub result_next_resolve_at: Option<f64>,
    pub known_profile_level: f64,
    pub known_profile_class_id: Option<f64>,
    pub current_class_id: f64,
    pub has_planted_tree: bool,
    pub events_len: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SummonMatUpdate {
    pub key: String,
    pub amount: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemCountUpdate {
    pub self_id: f64,
    pub count: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrepareResolveOutput {
    pub timestamp: f64,
    pub written_at: f64,
    pub new_death: bool,
    /// 0 = none, 1 = apply, 2 = restore, 3 = clear
    pub death_action: u8,
    pub death_delta: f64,
    pub next_deaths: f64,
    pub sp: f64,
    pub materialized_adena_items: f64,
    pub adena: f64,
    pub fights_won: f64,
    pub fights_resolved: f64,
    pub exp_earned: f64,
    pub sp_earned: f64,
    pub adena_earned: f64,
    pub clear_travel: bool,
    pub next_activity: String,
    pub needs_level_up_vitals: bool,
    pub clear_party_request: bool,
    pub last_hot_at: Option<f64>,
    pub activity_started_at: Option<f64>,
    pub last_resolved_at: f64,
    pub next_resolve_at: f64,
    pub target_combat: Option<TargetCombatOutput>,
    pub summon_material_updates: Vec<SummonMatUpdate>,
    pub shot_spent: Vec<ItemCountUpdate>,
    pub base_needs_class_progression: bool,
    pub critical_base: bool,
}

pub fn prepare_resolve_plan(input: &PrepareResolveInput) -> PrepareResolveOutput {
    let raw_ts = match input.opt_timestamp {
        Some(t) if t != 0.0 => t,
        _ => input.now_ms,
    };
    let timestamp = raw_ts.ceil();
    let raw_written = match input.opt_written_at {
        Some(w) if w != 0.0 => w,
        _ => timestamp,
    };
    let written_at = raw_written.ceil();

    let prev_deaths = finite_or(input.prev_deaths, 0.0);
    let next_deaths = finite_or(input.patch_death_count.unwrap_or(prev_deaths), prev_deaths);
    let new_death = (input.patch_activity.as_deref() == Some("dead") || input.debug_died)
        && next_deaths > prev_deaths;
    let death_action = if new_death {
        1
    } else if input.has_restore_exp_percent {
        2
    } else if input.has_clear_death_exp {
        3
    } else {
        0
    };
    let death_delta = (next_deaths - prev_deaths).max(0.0);

    let mat_sp = finite_or(input.mat_sp, 0.0);
    let sp = finite_or(input.prev_sp, 0.0) + mat_sp;
    let materialized_adena_items: f64 = input
        .mat_items
        .iter()
        .filter(|i| f64_key(i.self_id) == f64_key(57.0))
        .map(|i| finite_or(i.amount, 0.0))
        .sum();
    let mat_adena = finite_or(input.mat_adena, 0.0);
    let adena = finite_or(input.prev_adena, 0.0) + mat_adena + materialized_adena_items;

    let mut tc_in = input.target_combat.clone();
    tc_in.timestamp = timestamp;
    let target_combat = target_combat_telemetry(&tc_in);

    let next_activity = match &input.patch_activity {
        Some(act) if !act.is_empty() => act.clone(),
        _ => input.state_activity.clone(),
    };
    let clear_travel = input.has_patched_travel
        && input.state_activity != "traveling"
        && next_activity != "traveling";

    let fights_won = finite_or(input.prev_fights_won, 0.0) + finite_or(input.debug_wins, 0.0);
    let fights_resolved =
        finite_or(input.prev_fights_resolved, 0.0) + finite_or(input.debug_fights, 0.0);
    let exp_earned = finite_or(input.prev_exp_earned, 0.0) + finite_or(input.exp_accepted, 0.0);
    let sp_earned = finite_or(input.prev_sp_earned, 0.0) + mat_sp;
    let adena_earned =
        finite_or(input.prev_adena_earned, 0.0) + mat_adena + materialized_adena_items;

    let summon_material_updates: Vec<SummonMatUpdate> = input
        .summon_materials
        .iter()
        .filter_map(|m| {
            let rem = m.patch_remaining?;
            if rem.is_finite() && rem >= 0.0 && rem < m.stock_amount {
                Some(SummonMatUpdate {
                    key: m.key.clone(),
                    amount: rem,
                })
            } else {
                None
            }
        })
        .collect();

    let shot_actions = finite_or(input.shot_actions, 0.0).max(0.0);
    let shot_spent: Vec<ItemCountUpdate> = if shot_actions > 0.0 {
        input
            .shot_stocks
            .iter()
            .map(|s| {
                let count = match s.patch_remaining {
                    Some(rem) if rem.is_finite() => (s.state_amount - rem).max(0.0),
                    _ if f64_key(s.self_id) == f64_key(input.shot_primary_id) => {
                        shot_actions * input.shot_per_action
                    }
                    _ => 0.0,
                };
                ItemCountUpdate {
                    self_id: s.self_id,
                    count,
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    let prev_level = num_or(finite_or(input.prev_level, 1.0), 1.0);
    let needs_level_up_vitals = input.progression_level > prev_level && next_activity != "dead";
    let clear_party_request = next_activity == "dead";

    let last_hot_at = input.prev_last_hot_at.map(|v| v.ceil());
    let activity_started_at = if next_activity == input.state_activity {
        input.prev_activity_started_at.map(|v| v.ceil())
    } else {
        Some(timestamp)
    };
    let last_resolved_at = input.done_at.unwrap_or(timestamp);
    let raw_next_resolve = match input.result_next_resolve_at {
        Some(n) if n != 0.0 && n.is_finite() => n,
        _ => timestamp + 60_000.0,
    };
    let next_resolve_at = raw_next_resolve.ceil();

    let known_level = finite_or(input.known_profile_level, 0.0);
    let cur_class = finite_or(input.current_class_id, 0.0);
    let class_mismatch = match input.known_profile_class_id {
        Some(kc) if kc.is_finite() => f64_key(kc) != f64_key(cur_class),
        _ => true,
    };
    let base_needs_class_progression = known_level < input.progression_level || class_mismatch;

    let critical_base = next_activity == "dead"
        || input.has_planted_tree
        || !input.mat_items.is_empty()
        || mat_adena > 0.0
        || input.events_len > 0;

    PrepareResolveOutput {
        timestamp,
        written_at,
        new_death,
        death_action,
        death_delta,
        next_deaths,
        sp,
        materialized_adena_items,
        adena,
        fights_won,
        fights_resolved,
        exp_earned,
        sp_earned,
        adena_earned,
        clear_travel,
        next_activity,
        needs_level_up_vitals,
        clear_party_request,
        last_hot_at,
        activity_started_at,
        last_resolved_at,
        next_resolve_at,
        target_combat,
        summon_material_updates,
        shot_spent,
        base_needs_class_progression,
        critical_base,
    }
}

// ===========================================================================
// 5. Area Canonicalization & Location Helpers
// ===========================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec3Loc {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub fn same_location(left: Option<Vec3Loc>, right: Option<Vec3Loc>, tolerance: f64) -> bool {
    let (Some(l), Some(r)) = (left, right) else {
        return false;
    };
    if !tolerance.is_finite() {
        return false;
    }
    [(l.x, r.x), (l.y, r.y), (l.z, r.z)]
        .iter()
        .all(|(a, b)| a.is_finite() && b.is_finite() && (*a - *b).abs() <= tolerance)
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanonicalizeAreaInput {
    pub character_id: f64,
    pub activity: String,
    pub has_party: bool,
    pub current_region: String,
    pub canonical_area_id: String,
    pub loc: Option<Vec3Loc>,
    pub current_spot_center: Option<Vec3Loc>,
    pub area_id: Option<String>,
    pub area_name: Option<String>,
    pub has_market_return: bool,
    pub market_return_region: String,
    pub market_return_loc: Option<Vec3Loc>,
    pub return_spot_center: Option<Vec3Loc>,
    pub return_area_name: Option<String>,
    pub has_travel: bool,
    pub travel_region: String,
    pub travel_to: Option<Vec3Loc>,
    pub travel_from: Option<Vec3Loc>,
    pub travel_spot_center: Option<Vec3Loc>,
    pub travel_area_name: Option<String>,
    pub prev_next_resolve_at: f64,
    pub timestamp: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CanonicalizeAreaOutput {
    pub changed: bool,
    pub set_canonical_area_id: Option<String>,
    pub next_current_region: Option<String>,
    pub update_current_loc: bool,
    pub update_travel_from: bool,
    pub update_market_return: bool,
    pub market_return_region: Option<String>,
    pub update_market_return_loc: bool,
    pub update_travel: bool,
    pub travel_region: Option<String>,
    pub update_travel_to_loc: bool,
    pub prompt_solo_replan: bool,
    pub next_resolve_at: Option<f64>,
}

pub fn canonicalize_area(input: &CanonicalizeAreaInput) -> CanonicalizeAreaOutput {
    let none = CanonicalizeAreaOutput {
        changed: false,
        set_canonical_area_id: None,
        next_current_region: None,
        update_current_loc: false,
        update_travel_from: false,
        update_market_return: false,
        market_return_region: None,
        update_market_return_loc: false,
        update_travel: false,
        travel_region: None,
        update_travel_to_loc: false,
        prompt_solo_replan: false,
        next_resolve_at: None,
    };

    if input.area_name.is_none()
        && input.return_area_name.is_none()
        && input.travel_area_name.is_none()
    {
        return none;
    }

    let region_changed = input
        .area_name
        .as_ref()
        .map(|name| name != &input.current_region)
        .unwrap_or(false);
    let area_id_changed = input
        .area_id
        .as_ref()
        .map(|id| id != &input.canonical_area_id)
        .unwrap_or(false);
    let return_changed = input.has_market_return
        && input
            .return_area_name
            .as_ref()
            .map(|name| name != &input.market_return_region)
            .unwrap_or(false);
    let travel_changed = input.has_travel
        && input
            .travel_area_name
            .as_ref()
            .map(|name| name != &input.travel_region)
            .unwrap_or(false);
    let is_hunt_or_rest = matches!(input.activity.as_str(), "hunting" | "resting");
    let current_at_center = input.area_name.is_some()
        && is_hunt_or_rest
        && same_location(input.loc, input.current_spot_center, 8.0);
    let return_at_center = input.return_area_name.is_some()
        && same_location(input.market_return_loc, input.return_spot_center, 8.0);
    let travel_at_center = input.travel_area_name.is_some()
        && same_location(input.travel_to, input.travel_spot_center, 8.0);

    if !region_changed
        && !area_id_changed
        && !return_changed
        && !travel_changed
        && !current_at_center
        && !return_at_center
        && !travel_at_center
    {
        return none;
    }

    let update_travel_from = current_at_center
        && input.has_travel
        && same_location(input.travel_from, input.loc, 8.0);
    let prompt_solo_replan =
        (region_changed || current_at_center) && !input.has_party && is_hunt_or_rest;
    let next_resolve_at = if prompt_solo_replan {
        let prev = if input.prev_next_resolve_at.is_finite() && input.prev_next_resolve_at != 0.0 {
            input.prev_next_resolve_at
        } else {
            input.timestamp + 120_000.0
        };
        let offset = finite_or(input.character_id, 0.0) % 115_000.0;
        Some(prev.min(input.timestamp + 5_000.0 + offset))
    } else {
        None
    };

    CanonicalizeAreaOutput {
        changed: true,
        set_canonical_area_id: input.area_id.clone(),
        next_current_region: input.area_name.clone(),
        update_current_loc: current_at_center,
        update_travel_from,
        update_market_return: return_changed || return_at_center,
        market_return_region: input.return_area_name.clone(),
        update_market_return_loc: return_at_center,
        update_travel: travel_changed || travel_at_center,
        travel_region: input.travel_area_name.clone(),
        update_travel_to_loc: travel_at_center,
        prompt_solo_replan,
        next_resolve_at,
    }
}

// ===========================================================================
// Comprehensive Pure Unit Tests (positive, negative, NaN / Infinity / -0.0)
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_item(self_id: f64, amount: f64, stackable: bool) -> RawItemInput {
        RawItemInput {
            self_id,
            amount,
            stackable,
            equipped: false,
            slot: 0.0,
            enchant: 0.0,
            instance_id: None,
            name: format!("Item {self_id}"),
            rank: "none".to_string(),
            kind: "".to_string(),
        }
    }

    #[test]
    fn inventory_summary_positive_and_edge_cases() {
        let mut s1 = raw_item(100.0, 1.0, false);
        s1.equipped = true;
        s1.slot = 7.0;
        s1.enchant = 3.0;
        s1.instance_id = Some(10.0);

        let mut s2 = raw_item(100.0, 1.0, false);
        s2.equipped = false;
        s2.slot = 7.0;
        s2.enchant = 5.0;
        s2.instance_id = Some(11.0);

        let adena = raw_item(57.0, 2500.0, true);
        let neg_zero_skip = raw_item(-0.0, 10.0, true);
        let nan_skip = raw_item(f64::NAN, 10.0, true);
        let inf_skip = raw_item(200.0, f64::INFINITY, true);

        let out = inventory_summary(&[s1, s2, adena, neg_zero_skip, nan_skip, inf_skip]);
        assert_eq!(out.adena, 2500.0);
        assert_eq!(out.items.len(), 2);
        assert_eq!(out.items[0].self_id, 57.0);
        assert_eq!(out.items[1].self_id, 100.0);
        assert_eq!(out.items[1].amount, 2.0);
        assert!(out.items[1].equipped);
        assert_eq!(out.items[1].equipped_count, 1);
        assert_eq!(out.items[1].enchant, None); // mixed enchants 3 & 5 -> None
        assert_eq!(out.items[1].instances.as_ref().unwrap().len(), 2);
    }

    #[test]
    fn inventory_summary_stackable_enchant_and_signed_zero() {
        let mut a = raw_item(500.0, 2.0, true);
        a.enchant = -0.0;
        let mut b = raw_item(500.0, 3.0, true);
        b.enchant = 0.0;
        let out = inventory_summary(&[a, b]);
        assert_eq!(out.items.len(), 1);
        assert_eq!(out.items[0].amount, 5.0);
        assert_eq!(out.items[0].enchant, Some(0.0));
    }

    #[test]
    fn equipment_audit_conflicts_and_sorting() {
        let two_hand = EquipmentAuditItemInput {
            self_id: 200.0,
            name: "Pole".to_string(),
            rank: "d".to_string(),
            kind: "Weapon.Pole".to_string(),
            template_kind: "Weapon.Pole".to_string(),
            template_slot: 14.0,
            item_slot: 14.0,
            enchant: 2.0,
            equipped_slots: vec![14.0],
            weapon_equipped_slots: vec![14.0],
            instances: vec![EquipmentAuditInstanceInput {
                equipped: true,
                slot: 14.0,
                enchant: 4.0,
            }],
        };
        let shield = EquipmentAuditItemInput {
            self_id: 100.0,
            name: "Shield".to_string(),
            rank: "d".to_string(),
            kind: "Armor.Shield".to_string(),
            template_kind: "Armor.Shield".to_string(),
            template_slot: 8.0,
            item_slot: 8.0,
            enchant: 0.0,
            equipped_slots: vec![8.0],
            weapon_equipped_slots: vec![],
            instances: vec![],
        };
        let audit = equipment_audit(&[two_hand, shield], true, 8.0);
        assert!(audit.has_two_handed_weapon);
        assert!(audit.has_incompatible_shield);
        assert!(!audit.has_conflicting_weapons);
        assert_eq!(audit.equipment[0].slot, 8.0);
        assert_eq!(audit.equipment[1].slot, 14.0);
        assert_eq!(audit.equipment[1].enchant, 4.0);
    }

    #[test]
    fn market_purchase_blocker_and_pair_slot_allocation() {
        let input = MarketPurchaseInput {
            plan_only: false,
            commanded: false,
            has_state: true,
            state_adena: 1000.0,
            self_id: 900.0,
            price: 200.0,
            qty: 2.0,
            template_exists: true,
            slot: 4.0,
            wearable: true,
            crystal_input: 0.0,
            crystal_worn: 0.0,
            arrow_admitted_ok: true,
            combination_amount: 0.0,
            has_two_handed_on_loadout: false,
            requested_equip_slot: 5.0,
            existing_amount: 0.0,
            existing_stackable: false,
            existing_slots: vec![],
            inventory_items: vec![MarketPurchaseInvItem {
                key: "899".to_string(),
                self_id: 899.0,
                equipped_slots: vec![4.0, 5.0],
            }],
        };
        let out = plan_market_purchase(&input);
        assert!(out.valid);
        assert_eq!(out.blocker, None);
        assert_eq!(out.new_adena, 600.0);
        assert_eq!(out.equipped_slots, vec![4.0, 5.0]);
        assert_eq!(out.cleared_items.len(), 1);
        assert!(out.cleared_items[0].remaining_slots.is_empty());

        // Negative control: shield with two-handed weapon
        let blocked = plan_market_purchase(&MarketPurchaseInput {
            plan_only: true,
            slot: 8.0,
            qty: 1.0,
            has_two_handed_on_loadout: true,
            ..input
        });
        assert_eq!(blocked.blocker.as_deref(), Some("incompatible_loadout"));
        assert!(!blocked.valid);
    }

    #[test]
    fn npc_liquidation_sequential_instances_and_nan_guards() {
        let inv = vec![NpcLiqInvItem {
            self_id: 300.0,
            amount: 2.0,
            equipped_count: 1.0,
            sale_free_amount: 2.0,
            is_arrow: false,
            arrow_sale_amount: 0.0,
            instances: vec![
                NpcLiqInstance { id: 1.0, equipped: true, enchant: 0.0 },
                NpcLiqInstance { id: 2.0, equipped: false, enchant: 0.0 },
            ],
        }];
        let cands = vec![
            NpcLiqCandidate {
                self_id: 300.0,
                count: 2.0,
                npc_price: 500.0,
                enchant: 0.0,
                has_object_ids: false,
                object_ids: vec![],
                blocked: false,
            },
            NpcLiqCandidate {
                self_id: 300.0,
                count: 1.0,
                npc_price: f64::NAN,
                enchant: 0.0,
                has_object_ids: false,
                object_ids: vec![],
                blocked: false,
            },
        ];
        let out = plan_npc_liquidation(100.0, &inv, &cands);
        assert_eq!(out.removals.len(), 1);
        assert_eq!(out.removals[0].count, 1.0);
        assert_eq!(out.payout, 500.0);
        assert_eq!(out.new_adena, 600.0);
    }

    #[test]
    fn target_combat_telemetry_nan_safe_sorting_and_cap() {
        let mut entries = Vec::new();
        for i in 1..=26 {
            entries.push(TargetCombatEntry {
                key: format!("{i}"),
                resolves: 1.0,
                defeated: 1.0,
                target_kills: 1.0,
                interruptions: 0.0,
                last_resolved_at: if i == 1 { f64::NAN } else { (i as f64) * 10.0 },
            });
        }
        let res = target_combat_telemetry(&TargetCombatInput {
            target_on_spot: 1.0,
            target_npc_id: 20001.0,
            fought_npc_ids: vec![20001.0, 20002.0, -5.0, f64::NAN],
            aggregate: false,
            population_telemetry_owner: false,
            timestamp: 9999.0,
            prev_target_npc_id: 20001.0,
            prev_resolves: 3.0,
            prev_defeated: 5.0,
            prev_target_kills: 4.0,
            prev_interruptions: 1.0,
            prev_last_resolved_at: 100.0,
            population_targets: entries,
        })
        .unwrap();
        assert_eq!(res.resolves, 4.0);
        assert_eq!(res.defeated, 7.0);
        assert_eq!(res.target_kills, 5.0);
        assert_eq!(res.interruptions, 2.0);
        assert_eq!(res.population_targets.len(), 24);
        assert_eq!(res.population_targets[0].key, "20001");

        // Negative control: targetOnSpot != 1
        assert!(target_combat_telemetry(&TargetCombatInput {
            target_on_spot: 0.0,
            target_npc_id: 20001.0,
            fought_npc_ids: vec![],
            aggregate: false,
            population_telemetry_owner: false,
            timestamp: 1.0,
            prev_target_npc_id: 0.0,
            prev_resolves: 0.0,
            prev_defeated: 0.0,
            prev_target_kills: 0.0,
            prev_interruptions: 0.0,
            prev_last_resolved_at: 0.0,
            population_targets: vec![],
        })
        .is_none());
    }

    #[test]
    fn canonicalize_area_and_same_location_nan_infinity() {
        assert!(!same_location(
            Some(Vec3Loc { x: f64::NAN, y: 0.0, z: 0.0 }),
            Some(Vec3Loc { x: 0.0, y: 0.0, z: 0.0 }),
            8.0
        ));
        assert!(!same_location(
            Some(Vec3Loc { x: f64::INFINITY, y: 0.0, z: 0.0 }),
            Some(Vec3Loc { x: f64::INFINITY, y: 0.0, z: 0.0 }),
            8.0
        ));
        assert!(same_location(
            Some(Vec3Loc { x: -0.0, y: 10.0, z: -5.0 }),
            Some(Vec3Loc { x: 0.0, y: 15.0, z: 2.0 }),
            8.0
        ));

        let out = canonicalize_area(&CanonicalizeAreaInput {
            character_id: 42.0,
            activity: "hunting".to_string(),
            has_party: false,
            current_region: "OldRegion".to_string(),
            canonical_area_id: "".to_string(),
            loc: Some(Vec3Loc { x: 100.0, y: 200.0, z: 0.0 }),
            current_spot_center: Some(Vec3Loc { x: 105.0, y: 198.0, z: 3.0 }),
            area_id: Some("area_gludio".to_string()),
            area_name: Some("Gludio".to_string()),
            has_market_return: false,
            market_return_region: "".to_string(),
            market_return_loc: None,
            return_spot_center: None,
            return_area_name: None,
            has_travel: true,
            travel_region: "OldRegion".to_string(),
            travel_to: None,
            travel_from: Some(Vec3Loc { x: 100.0, y: 200.0, z: 0.0 }),
            travel_spot_center: None,
            travel_area_name: None,
            prev_next_resolve_at: 0.0,
            timestamp: 10_000.0,
        });
        assert!(out.changed);
        assert!(out.update_current_loc);
        assert!(out.update_travel_from);
        assert!(out.prompt_solo_replan);
        assert_eq!(out.next_resolve_at, Some(15_042.0));

        // Negative control: no areas resolved
        let noop = canonicalize_area(&CanonicalizeAreaInput {
            character_id: 42.0,
            activity: "hunting".to_string(),
            has_party: false,
            current_region: "Gludio".to_string(),
            canonical_area_id: "area_gludio".to_string(),
            loc: None,
            current_spot_center: None,
            area_id: None,
            area_name: None,
            has_market_return: false,
            market_return_region: "".to_string(),
            market_return_loc: None,
            return_spot_center: None,
            return_area_name: None,
            has_travel: false,
            travel_region: "".to_string(),
            travel_to: None,
            travel_from: None,
            travel_spot_center: None,
            travel_area_name: None,
            prev_next_resolve_at: 0.0,
            timestamp: 10_000.0,
        });
        assert!(!noop.changed);
    }

    #[test]
    fn prepare_resolve_edge_cases_and_shots() {
        let resolve = prepare_resolve_plan(&PrepareResolveInput {
            now_ms: 1000.0,
            opt_timestamp: None,
            opt_written_at: None,
            prev_level: 10.0,
            progression_level: 11.0,
            exp_accepted: 500.0,
            prev_sp: 100.0,
            mat_sp: 25.0,
            prev_adena: 1000.0,
            mat_adena: 50.0,
            mat_items: vec![MaterializedItemQty { self_id: 57.0, amount: 150.0 }],
            prev_deaths: 1.0,
            patch_death_count: Some(2.0),
            patch_activity: Some("dead".to_string()),
            state_activity: "hunting".to_string(),
            debug_died: true,
            has_restore_exp_percent: false,
            has_clear_death_exp: false,
            prev_fights_won: 3.0,
            debug_wins: 1.0,
            prev_fights_resolved: 4.0,
            debug_fights: 2.0,
            prev_exp_earned: 10.0,
            prev_sp_earned: 2.0,
            prev_adena_earned: 5.0,
            has_patched_travel: true,
            target_combat: TargetCombatInput {
                target_on_spot: 0.0,
                target_npc_id: 0.0,
                fought_npc_ids: vec![],
                aggregate: false,
                population_telemetry_owner: false,
                timestamp: 1000.0,
                prev_target_npc_id: 0.0,
                prev_resolves: 0.0,
                prev_defeated: 0.0,
                prev_target_kills: 0.0,
                prev_interruptions: 0.0,
                prev_last_resolved_at: 0.0,
                population_targets: vec![],
            },
            summon_materials: vec![SummonMatInput {
                key: "1458".to_string(),
                stock_amount: 10.0,
                patch_remaining: Some(6.0),
            }],
            shot_actions: 3.0,
            shot_primary_id: 1463.0,
            shot_per_action: 2.0,
            shot_stocks: vec![ShotStockInput {
                self_id: 1463.0,
                state_amount: 50.0,
                patch_remaining: None,
            }],
            prev_last_hot_at: Some(900.1),
            prev_activity_started_at: Some(800.0),
            done_at: None,
            result_next_resolve_at: None,
            known_profile_level: 10.0,
            known_profile_class_id: None,
            current_class_id: 0.0,
            has_planted_tree: false,
            events_len: 0,
        });
        assert!(resolve.new_death);
        assert_eq!(resolve.death_action, 1);
        assert_eq!(resolve.adena, 1200.0);
        assert!(!resolve.needs_level_up_vitals); // dead!
        assert!(resolve.clear_travel);
        assert!(resolve.clear_party_request);
        assert_eq!(resolve.last_hot_at, Some(901.0));
        assert_eq!(resolve.summon_material_updates.len(), 1);
        assert_eq!(resolve.summon_material_updates[0].amount, 6.0);
        assert_eq!(resolve.shot_spent.len(), 1);
        assert_eq!(resolve.shot_spent[0].count, 6.0);
        assert!(resolve.base_needs_class_progression);
        assert!(resolve.critical_base);
    }
}
