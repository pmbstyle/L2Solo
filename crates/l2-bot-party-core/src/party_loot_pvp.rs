//! Pure-safe Rust domain kernels for L2Solo bot party loot, round loot,
//! survival floor, Seven Signs dungeon hunting, and cold PvP skirmishes.
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! platforms, and safe for `worker_threads`.

use crate::{clamp, f64_cmp_asc, f64_cmp_desc, js_max, js_min, js_round};
use std::collections::{HashMap, HashSet};

#[inline]
fn f64_key(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else if v.is_nan() {
        f64::NAN.to_bits()
    } else {
        v.to_bits()
    }
}

#[inline]
fn js_bool_num(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v
    }
}

// ============================================================================
// 1. RoundLoot kernels
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoundLootKeepDrop {
    pub self_id: f64,
    pub stackable: bool,
    pub amount: f64,
    pub mass: f64,
    pub initially_held: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundLootKeepResult {
    pub kept_indices: Vec<u32>,
    pub refused: u32,
}

/// C4 pickup refusal check (`PickupCapacity.refusal`).
#[inline]
pub fn pickup_refusal(
    slots: f64,
    load: f64,
    limit: f64,
    max_load: f64,
    held: bool,
    stackable: bool,
    mass: f64,
    amount: f64,
) -> Option<&'static str> {
    let slot_delta = if stackable {
        if held {
            0.0
        } else {
            1.0
        }
    } else {
        amount
    };
    if slots + slot_delta > limit {
        return Some("slots");
    }
    if mass > 0.0 && max_load.is_finite() && load + mass * amount > max_load {
        return Some("weight");
    }
    None
}

/// Filters `drops` sequentially against running bag `slots`/`load` and C4 limits.
pub fn round_loot_keep(
    initial_slots: f64,
    initial_load: f64,
    limit: f64,
    max_load: f64,
    drops: &[RoundLootKeepDrop],
) -> RoundLootKeepResult {
    let mut slots = initial_slots;
    let mut load = initial_load;
    let mut kept_indices = Vec::new();
    let mut kept_ids: HashSet<u64> = HashSet::new();
    let mut refused: u32 = 0;

    for (idx, drop) in drops.iter().enumerate() {
        let held = drop.initially_held
            || (!drop.self_id.is_nan() && kept_ids.contains(&f64_key(drop.self_id)));
        if pickup_refusal(
            slots,
            load,
            limit,
            max_load,
            held,
            drop.stackable,
            drop.mass,
            drop.amount,
        )
        .is_some()
        {
            refused += 1;
            continue;
        }
        slots += if drop.stackable {
            if held {
                0.0
            } else {
                1.0
            }
        } else {
            drop.amount
        };
        load += drop.mass * drop.amount;
        if !drop.self_id.is_nan() {
            kept_ids.insert(f64_key(drop.self_id));
        }
        kept_indices.push(idx as u32);
    }

    RoundLootKeepResult {
        kept_indices,
        refused,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundLootExistingAddRow {
    pub key: String,
    pub amount: f64,
    pub starter_mob_loot_amount: f64,
    pub kind: String,
    pub rank: String,
    pub slot: f64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundLootIncomingAddItem {
    pub key: String,
    pub self_id: f64,
    pub amount: f64,
    pub source_mob_level: f64,
    pub kind: String,
    pub fallback_kind: String,
    pub rank: String,
    pub fallback_rank: String,
    pub stackable: bool,
    pub slot: f64,
    pub name: String,
    pub fallback_name: String,
    pub orig_index: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundLootAddPlanEntry {
    pub key: String,
    pub item_index: u32,
    pub amount: f64,
    pub starter_mob_loot_amount: f64,
    pub kind: String,
    pub rank: String,
    pub stackable: bool,
    pub slot: f64,
    pub name: String,
}

/// Computes sequential bag-merge updates for `RoundLoot.addTo`, skipping Adena (`57`).
pub fn round_loot_add_plan(
    existing: &[RoundLootExistingAddRow],
    items: &[RoundLootIncomingAddItem],
) -> Vec<RoundLootAddPlanEntry> {
    let mut state_by_key: HashMap<String, RoundLootExistingAddRow> = existing
        .iter()
        .map(|row| (row.key.clone(), row.clone()))
        .collect();
    let mut out_order: Vec<String> = Vec::new();
    let mut out_map: HashMap<String, RoundLootAddPlanEntry> = HashMap::new();

    for item in items {
        if item.self_id == 57.0 {
            continue;
        }
        let prev = state_by_key
            .get(&item.key)
            .cloned()
            .unwrap_or_else(|| RoundLootExistingAddRow {
                key: item.key.clone(),
                amount: 0.0,
                starter_mob_loot_amount: 0.0,
                kind: String::new(),
                rank: String::new(),
                slot: 0.0,
                name: String::new(),
            });
        let kind = if !item.kind.is_empty() {
            item.kind.clone()
        } else if !prev.kind.is_empty() {
            prev.kind.clone()
        } else {
            item.fallback_kind.clone()
        };
        let protected_starter_loot = if item.source_mob_level > 0.0
            && item.source_mob_level <= 5.0
            && !kind.starts_with("Other.Material")
        {
            item.amount
        } else {
            0.0
        };
        let next_amount = js_bool_num(prev.amount) + item.amount;
        let starter_mob_loot_amount = js_min(
            next_amount,
            js_bool_num(prev.starter_mob_loot_amount) + protected_starter_loot,
        );
        let rank = if !item.rank.is_empty() {
            item.rank.clone()
        } else if !prev.rank.is_empty() {
            prev.rank.clone()
        } else if !item.fallback_rank.is_empty() {
            item.fallback_rank.clone()
        } else {
            "none".to_string()
        };
        let name = if !item.name.is_empty() {
            item.name.clone()
        } else if !prev.name.is_empty() {
            prev.name.clone()
        } else {
            item.fallback_name.clone()
        };
        let slot = if prev.slot != 0.0 && !prev.slot.is_nan() {
            prev.slot
        } else {
            item.slot
        };

        let updated = RoundLootExistingAddRow {
            key: item.key.clone(),
            amount: next_amount,
            starter_mob_loot_amount,
            kind: kind.clone(),
            rank: rank.clone(),
            slot,
            name: name.clone(),
        };
        state_by_key.insert(item.key.clone(), updated);

        if !out_map.contains_key(&item.key) {
            out_order.push(item.key.clone());
        }
        out_map.insert(
            item.key.clone(),
            RoundLootAddPlanEntry {
                key: item.key.clone(),
                item_index: item.orig_index,
                amount: next_amount,
                starter_mob_loot_amount,
                kind,
                rank,
                stackable: item.stackable,
                slot,
                name,
            },
        );
    }

    out_order
        .into_iter()
        .filter_map(|k| out_map.remove(&k))
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundLootInstanceIn {
    pub id: f64,
    pub equipped: bool,
    pub enchant: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundLootRemoveRowIn {
    pub key: String,
    pub amount: f64,
    pub equipped_count: f64,
    pub instances: Vec<RoundLootInstanceIn>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundLootRemoveItemIn {
    pub key: String,
    pub count: f64,
    pub enchant: f64,
    pub object_ids: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundLootRemoveUpdateOut {
    pub key: String,
    pub amount: f64,
    pub kept_instance_indices: Option<Vec<u32>>,
}

struct MutableRemoveRow {
    amount: f64,
    equipped_count: f64,
    has_instances: bool,
    instances: Vec<(u32, RoundLootInstanceIn)>,
}

/// Computes sequential bag removals for `RoundLoot.removeFrom`.
pub fn round_loot_remove_from(
    existing: &[RoundLootRemoveRowIn],
    items: &[RoundLootRemoveItemIn],
) -> Vec<RoundLootRemoveUpdateOut> {
    let mut rows: HashMap<String, MutableRemoveRow> = HashMap::new();
    for row in existing {
        let has_instances = !row.instances.is_empty();
        let instances = row
            .instances
            .iter()
            .enumerate()
            .map(|(i, inst)| (i as u32, inst.clone()))
            .collect();
        rows.insert(
            row.key.clone(),
            MutableRemoveRow {
                amount: row.amount,
                equipped_count: row.equipped_count,
                has_instances,
                instances,
            },
        );
    }

    let mut touched_order: Vec<String> = Vec::new();
    let mut touched_set: HashSet<String> = HashSet::new();

    for item in items {
        let Some(row) = rows.get_mut(&item.key) else {
            continue;
        };
        if touched_set.insert(item.key.clone()) {
            touched_order.push(item.key.clone());
        }
        let mut count = js_max(0.0, js_bool_num(item.count));
        if row.has_instances && !row.instances.is_empty() {
            let named: Option<HashSet<u64>> = if item.object_ids.is_empty() {
                None
            } else {
                Some(item.object_ids.iter().map(|&id| f64_key(id)).collect())
            };
            let before_len = row.instances.len();
            let mut next_instances = Vec::with_capacity(before_len);
            for (orig_idx, inst) in row.instances.drain(..) {
                let enchant_matches = js_bool_num(inst.enchant) == js_bool_num(item.enchant);
                let id_matches = match &named {
                    None => true,
                    Some(set) => !inst.id.is_nan() && set.contains(&f64_key(inst.id)),
                };
                if count <= 0.0 || inst.equipped || !enchant_matches || !id_matches {
                    next_instances.push((orig_idx, inst));
                } else {
                    count -= 1.0;
                }
            }
            let removed = (before_len - next_instances.len()) as f64;
            row.instances = next_instances;
            row.amount = js_bool_num(row.amount) - removed;
            continue;
        }
        let cur_amount = js_bool_num(row.amount);
        let available = js_max(0.0, cur_amount - js_bool_num(row.equipped_count));
        row.amount = cur_amount - js_min(count, available);
    }

    touched_order
        .into_iter()
        .filter_map(|key| {
            rows.remove(&key).map(|row| RoundLootRemoveUpdateOut {
                key,
                amount: row.amount,
                kept_instance_indices: if row.has_instances {
                    Some(row.instances.into_iter().map(|(idx, _)| idx).collect())
                } else {
                    None
                },
            })
        })
        .collect()
}

// ============================================================================
// 2. SurvivalFloor kernels
// ============================================================================

pub const FIRST_WEIGHT_STEP: f64 = 0.5;
pub const SOLO_BAG_SLOTS: u32 = 40;

#[inline]
pub fn weight_penalty_grade_u64(load: u64, max_load: u64) -> u32 {
    if max_load == 0 || load == 0 {
        return 0;
    }
    let l = load as u128;
    let m = max_load as u128;
    if l >= m {
        4
    } else if l * 5 >= m * 4 {
        3
    } else if l * 3 >= m * 2 {
        2
    } else if l * 2 >= m {
        1
    } else {
        0
    }
}

/// Exact parity with `C4RulesNative.weightPenaltyGrade`.
pub fn weight_penalty_grade(load: f64, max_load: f64) -> u32 {
    if load.is_nan() || max_load.is_nan() || load <= 0.0 || max_load <= 0.0 {
        return 0;
    }
    if max_load.is_infinite() {
        return 0;
    }
    if load.is_infinite() {
        return 4;
    }
    const MAX_EXACT_INT: f64 = 9_007_199_254_740_991.0;
    if load.fract() == 0.0
        && max_load.fract() == 0.0
        && load <= MAX_EXACT_INT
        && max_load <= MAX_EXACT_INT
    {
        return weight_penalty_grade_u64(load as u64, max_load as u64);
    }
    let ratio = load / max_load;
    if !ratio.is_finite() || ratio >= 1.0 {
        return 4;
    }
    const SCALE: u64 = 3_000_000_000_000_000;
    let scaled_load = (js_max(0.0, js_round(ratio * (SCALE as f64))) as u64).min(SCALE - 1);
    weight_penalty_grade_u64(scaled_load, SCALE)
}

/// Canonical C4 v2.1 weight penalty effects:
/// `(grade, run_spd_pct, regen_pct, blocks_combat, blocks_move)`.
/// Thresholds: `>= 1.0` -> 4, `>= 0.8` -> 3, `>= 0.666` -> 2, `>= 0.5` -> 1.
#[inline]
pub fn c4_weight_penalty_effects(load: f64, max_load: f64) -> (u8, u32, u32, bool, bool) {
    if !load.is_finite() || !max_load.is_finite() || load <= 0.0 || max_load <= 0.0 {
        return if load.is_infinite() && load > 0.0 && max_load.is_finite() && max_load > 0.0 {
            (4, 0, 10, false, true)
        } else {
            (0, 100, 100, false, false)
        };
    }
    let ratio = load / max_load;
    if ratio >= 1.0 {
        (4, 0, 10, false, true)
    } else if ratio >= 0.8 {
        (3, 50, 50, false, false)
    } else if ratio >= 0.666 {
        (2, 50, 50, false, false)
    } else if ratio >= 0.5 {
        (1, 100, 50, false, false)
    } else {
        (0, 100, 100, false, false)
    }
}

#[inline]
pub fn load_limit(maximum: f64) -> f64 {
    if maximum > 0.0 {
        (maximum * FIRST_WEIGHT_STEP).ceil() - 1.0
    } else {
        0.0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SurvivalFloorEvalInput {
    pub dead: bool,
    pub hp: f64,
    pub mp: f64,
    pub mana_required: bool,
    pub cast_costs: Vec<f64>,
    pub slots: f64,
    pub slot_limit: f64,
    pub load: f64,
    pub max_load: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SurvivalFloorEvalResult {
    pub reason: &'static str,
    pub action: &'static str,
    pub slots: Option<f64>,
    pub limit: Option<f64>,
    pub load: Option<f64>,
    pub max_load: Option<f64>,
    pub weight_penalty: Option<u32>,
}

pub fn survival_floor_evaluate(input: &SurvivalFloorEvalInput) -> Option<SurvivalFloorEvalResult> {
    if input.dead || (input.hp.is_finite() && input.hp <= 0.0) {
        return Some(SurvivalFloorEvalResult {
            reason: "dead",
            action: "revive",
            slots: None,
            limit: None,
            load: None,
            max_load: None,
            weight_penalty: None,
        });
    }
    if input.mana_required
        && !input.cast_costs.is_empty()
        && !input.cast_costs.iter().any(|&cost| cost <= input.mp)
    {
        return Some(SurvivalFloorEvalResult {
            reason: "no_mp",
            action: "rest",
            slots: None,
            limit: None,
            load: None,
            max_load: None,
            weight_penalty: None,
        });
    }
    let penalty = weight_penalty_grade(input.load, input.max_load);
    if input.slots >= input.slot_limit {
        return Some(SurvivalFloorEvalResult {
            reason: "no_slot",
            action: "unload",
            slots: Some(input.slots),
            limit: Some(input.slot_limit),
            load: None,
            max_load: None,
            weight_penalty: Some(penalty),
        });
    }
    if penalty != 0 {
        return Some(SurvivalFloorEvalResult {
            reason: "overweight",
            action: "unload",
            slots: None,
            limit: None,
            load: Some(input.load),
            max_load: Some(input.max_load),
            weight_penalty: Some(penalty),
        });
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StateInventoryEntry {
    pub amount: f64,
    pub stackable_false: bool,
    pub instances_len: Option<f64>,
    pub mass: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StateInventoryCounts {
    pub slots: f64,
    pub load: f64,
}

pub fn state_inventory_counts(entries: &[StateInventoryEntry]) -> StateInventoryCounts {
    let mut slots = 0.0;
    let mut load = 0.0;
    for entry in entries {
        let amount = js_max(0.0, js_bool_num(entry.amount));
        if amount == 0.0 || amount.is_nan() {
            continue;
        }
        let entry_slots = if let Some(len) = entry.instances_len {
            len
        } else if entry.stackable_false {
            amount
        } else {
            1.0
        };
        slots += entry_slots;
        load += amount * js_max(0.0, js_bool_num(entry.mass));
    }
    StateInventoryCounts { slots, load }
}

#[inline]
pub fn cast_cost(mp: f64, stat_mul: f64, equip_mul: f64) -> f64 {
    js_max(
        0.0,
        (js_bool_num(mp) * stat_mul * equip_mul + 1e-9).floor(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BagMarks {
    pub weight: u32,
    pub full: u32,
}

#[inline]
pub fn bag_marks(slots: f64, load: f64, slot_limit: f64, max_load: f64) -> BagMarks {
    BagMarks {
        weight: weight_penalty_grade(load, max_load),
        full: if slots >= slot_limit { 1 } else { 0 },
    }
}

// ============================================================================
// 3. PartyLootAllocator kernels
// ============================================================================

#[inline]
pub fn is_equipment_drop(kind: &str) -> bool {
    kind.starts_with("Weapon.") || kind.starts_with("Armor.")
}

#[inline]
pub fn is_weapon_slot(slot: f64) -> bool {
    slot == 7.0 || slot == 14.0
}

#[inline]
pub fn slot_priority(slot: f64) -> u32 {
    if is_weapon_slot(slot) {
        8
    } else if matches!(
        slot,
        6.0 | 8.0 | 9.0 | 10.0 | 11.0 | 12.0 | 15.0
    ) {
        4
    } else if matches!(slot, 1.0 | 2.0 | 3.0 | 4.0 | 5.0) {
        1
    } else {
        0
    }
}

#[inline]
fn normalized_slot_key(slot: f64) -> (bool, u64) {
    if is_weapon_slot(slot) {
        (true, 0)
    } else {
        (false, f64_key(slot))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwnedItemScoreEntry {
    pub slot: f64,
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PartyLootScoreInput {
    pub target_self_id: f64,
    pub item_self_id: f64,
    pub item_slot: f64,
    pub item_score: f64,
    pub party_gear_received: f64,
    pub owned: Vec<OwnedItemScoreEntry>,
}

pub fn party_loot_recipient_score(input: &PartyLootScoreInput) -> f64 {
    let target_bonus = if !input.item_self_id.is_nan()
        && !input.target_self_id.is_nan()
        && input.item_self_id == input.target_self_id
    {
        100_000.0
    } else {
        0.0
    };
    let item_key = normalized_slot_key(input.item_slot);
    let mut current = 0.0_f64;
    for owned in &input.owned {
        if normalized_slot_key(owned.slot) == item_key {
            current = js_max(current, owned.score);
        }
    }
    let improvement = js_max(1.0, input.item_score - current + 2.0);
    let fairness = -js_bool_num(input.party_gear_received) * 0.01;
    target_bonus + (slot_priority(input.item_slot) as f64) * improvement + fairness
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartyLootCandidate {
    pub member_index: u32,
    pub character_id: f64,
    pub score: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartyLootDropAction {
    Transfer,
    KeepSource,
    Refuse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartyLootDropDecision {
    pub action: PartyLootDropAction,
    pub recipient_index: u32,
}

pub fn party_loot_decide_drop(
    candidates: &[PartyLootCandidate],
    source_index: u32,
    source_fits: bool,
) -> PartyLootDropDecision {
    let mut best: Option<&PartyLootCandidate> = None;
    for cand in candidates {
        if !cand.score.is_finite() {
            continue;
        }
        best = match best {
            None => Some(cand),
            Some(cur) => {
                let ord = f64_cmp_desc(cand.score, cur.score)
                    .then_with(|| f64_cmp_asc(cand.character_id, cur.character_id));
                if ord.is_lt() {
                    Some(cand)
                } else {
                    Some(cur)
                }
            }
        };
    }
    if let Some(winner) = best {
        return PartyLootDropDecision {
            action: PartyLootDropAction::Transfer,
            recipient_index: winner.member_index,
        };
    }
    if source_fits {
        PartyLootDropDecision {
            action: PartyLootDropAction::KeepSource,
            recipient_index: source_index,
        }
    } else {
        PartyLootDropDecision {
            action: PartyLootDropAction::Refuse,
            recipient_index: source_index,
        }
    }
}

// ============================================================================
// 4. SevenSignsHunt kernels
// ============================================================================

pub fn seven_signs_objective_key(level: f64, default_level_range: f64) -> String {
    let width = default_level_range + 1.0;
    let band = (level / width).floor();
    if band.is_nan() {
        "dungeon:NaN".to_string()
    } else if band == 0.0 {
        "dungeon:0".to_string()
    } else if band.is_infinite() {
        if band.is_sign_positive() {
            "dungeon:Infinity".to_string()
        } else {
            "dungeon:-Infinity".to_string()
        }
    } else {
        format!("dungeon:{}", band)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SevenSignsOwnerRefill {
    pub max_hp: f64,
    pub regen_hp: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SevenSignsPullTrial {
    pub size: f64,
    pub part: f64,
    pub fight_seconds: f64,
    pub seconds: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SevenSignsHuntRow {
    pub count: f64,
    pub pulls: Vec<SevenSignsPullTrial>,
    pub exp_reward: f64,
    pub adena: f64,
    pub drop_value: f64,
    pub stone_sale: f64,
    pub stones: f64,
    pub spoil_value: f64,
    pub spoil_chance: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SevenSignsShotIn {
    pub character_id: f64,
    pub per_action: f64,
    pub normal_attack_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SevenSignsShotOut {
    pub character_id: f64,
    pub per_hour: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SevenSignsForecastInput {
    pub owners: Vec<SevenSignsOwnerRefill>,
    pub rows: Vec<SevenSignsHuntRow>,
    pub shots: Vec<SevenSignsShotIn>,
    pub tick_seconds: f64,
    pub price_exchange: f64,
    pub walk_seconds: f64,
    pub cap: Option<f64>,
    /// `0` = healer present (rest=0), `1` = healing buffer (rest=recovery/2), `2` = full recovery.
    pub healer_mode: u32,
    pub rate_exp: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SevenSignsForecastOutput {
    pub kills: f64,
    pub worst_pull: f64,
    pub exp: f64,
    pub adena: f64,
    pub loot: f64,
    pub spoil: f64,
    pub stones: f64,
    pub shots: Vec<SevenSignsShotOut>,
}

pub fn seven_signs_forecast(input: &SevenSignsForecastInput) -> Option<SevenSignsForecastOutput> {
    if input.owners.is_empty() {
        return None;
    }
    let refill_sum: f64 = input
        .owners
        .iter()
        .map(|o| {
            if o.regen_hp > 0.0 {
                o.max_hp * input.tick_seconds / o.regen_hp
            } else {
                0.0
            }
        })
        .sum();
    let refill = refill_sum / (input.owners.len() as f64);

    let mut worst_pull = 0.0_f64;
    let mut total = 0.0_f64;
    let mut pulls = 0.0_f64;
    let mut fight = 0.0_f64;
    let mut recovery = 0.0_f64;
    let mut exp = 0.0_f64;
    let mut adena = 0.0_f64;
    let mut loot = 0.0_f64;
    let mut stones = 0.0_f64;
    let mut spoil = 0.0_f64;

    for row in &input.rows {
        let mut weight = 0.0_f64;
        for trial in &row.pulls {
            if !(trial.fight_seconds > 0.0) {
                continue;
            }
            worst_pull = js_max(worst_pull, trial.fight_seconds / trial.seconds);
            let frequency = row.count * trial.part;
            pulls += frequency;
            weight += frequency * trial.size;
            fight += frequency * trial.fight_seconds;
            recovery += frequency * refill * trial.fight_seconds / trial.seconds;
        }
        if weight == 0.0 || weight.is_nan() {
            continue;
        }
        exp += weight * row.exp_reward;
        total += weight;
        adena += weight * row.adena;
        loot += weight * (row.drop_value - row.stone_sale + row.stones * input.price_exchange);
        stones += weight * row.stones;
        spoil += weight * row.spoil_value * row.spoil_chance;
    }

    if total == 0.0 || total.is_nan() {
        return None;
    }

    let rest = match input.healer_mode {
        0 => 0.0,
        1 => recovery / 2.0,
        _ => recovery,
    };
    let cap = input.cap.unwrap_or(f64::INFINITY);
    let raw_kills = 3600.0 * total / js_max(input.walk_seconds * pulls + fight, rest);
    let kills = js_min(cap, raw_kills);
    if !(kills > 0.0) {
        return None;
    }
    let per_hour = kills / total;
    let shots = input
        .shots
        .iter()
        .map(|s| SevenSignsShotOut {
            character_id: s.character_id,
            per_hour: fight * per_hour * s.per_action * 1000.0 / js_max(1.0, s.normal_attack_ms),
        })
        .collect();

    Some(SevenSignsForecastOutput {
        kills,
        worst_pull,
        exp: exp * input.rate_exp * per_hour,
        adena: adena * per_hour,
        loot: loot * per_hour,
        spoil: spoil * per_hour,
        stones: stones * per_hour,
        shots,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SevenSignsSummaryRow {
    pub exp: f64,
    pub adena: f64,
    pub loot: f64,
    pub spoil: f64,
    pub stones: f64,
    pub worst_pull: f64,
}

#[inline]
pub fn seven_signs_gain(
    candidate: &SevenSignsSummaryRow,
    field: &SevenSignsSummaryRow,
    price_interest: f64,
) -> f64 {
    let delta = |a: f64, b: f64| (a - b) / js_max(1.0, a + b);
    let cand_income = candidate.adena + candidate.loot + candidate.spoil;
    let field_income = field.adena + field.loot + field.spoil;
    let bonus = if candidate.stones > 0.0 {
        0.05 * price_interest
    } else {
        0.0
    };
    0.6 * delta(candidate.exp, field.exp) + 0.4 * delta(cand_income, field_income) + bonus
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SevenSignsMeasuredSample {
    pub exp: f64,
    pub adena: f64,
    pub loot: f64,
    pub cycle_ms: f64,
}

pub fn seven_signs_measured(
    samples: &[SevenSignsMeasuredSample],
    party_bonus: f64,
) -> SevenSignsSummaryRow {
    let mut exp = 0.0;
    let mut adena = 0.0;
    let mut loot = 0.0;
    for s in samples {
        let scale = 3_600_000.0 / s.cycle_ms;
        exp += js_bool_num(s.exp) * scale;
        adena += js_bool_num(s.adena) * scale;
        loot += js_bool_num(s.loot) * scale;
    }
    SevenSignsSummaryRow {
        exp: exp / party_bonus,
        adena,
        loot,
        spoil: 0.0,
        stones: 0.0,
        worst_pull: 0.0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SevenSignsCandidateRow {
    pub index: u32,
    pub is_gnosis: bool,
    pub forecast: SevenSignsSummaryRow,
}

pub fn seven_signs_choose(
    baseline: Option<SevenSignsSummaryRow>,
    lived: Option<SevenSignsSummaryRow>,
    candidates: &[SevenSignsCandidateRow],
    training: bool,
    has_caster_support: bool,
    price_interest: f64,
) -> Option<u32> {
    let blended = match (baseline, lived) {
        (Some(b), Some(l)) => Some(SevenSignsSummaryRow {
            exp: (b.exp + l.exp) / 2.0,
            adena: (b.adena + l.adena) / 2.0,
            loot: (b.loot + l.loot) / 2.0,
            spoil: b.spoil / 2.0,
            stones: b.stones,
            worst_pull: b.worst_pull,
        }),
        (Some(b), None) => Some(b),
        (None, Some(_)) | (None, None) => None,
    };

    let mut best: Option<u32> = None;
    let mut score = 0.0_f64;
    let mut catacomb: Option<u32> = None;
    let mut catacomb_exp = 0.0_f64;

    for cand in candidates {
        if training && cand.forecast.worst_pull > 0.75 && !has_caster_support {
            continue;
        }
        let value = match &blended {
            Some(base) => seven_signs_gain(&cand.forecast, base, price_interest),
            None => cand.forecast.exp,
        };
        if training && cand.is_gnosis && cand.forecast.exp > catacomb_exp {
            catacomb = Some(cand.index);
            catacomb_exp = cand.forecast.exp;
        }
        if value > score {
            best = Some(cand.index);
            score = value;
        }
    }

    if let Some(cata) = catacomb {
        if catacomb_exp >= score * 0.9 {
            return Some(cata);
        }
    }
    best
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SevenSignsFormationMember {
    pub is_party_caster_support: bool,
    pub is_tank: bool,
    pub is_mage: bool,
    pub is_archer: bool,
    pub is_healer: bool,
}

pub fn seven_signs_formation_gate(
    priority: &str,
    reason: &str,
    members: &[SevenSignsFormationMember],
) -> bool {
    let training = reason == "dungeon_leveling";
    if priority != "preferred"
        || (!training && reason != "party_progress" && reason != "no_solo_ground")
    {
        return false;
    }
    if training {
        let attackers = members
            .iter()
            .filter(|m| !m.is_party_caster_support && !m.is_tank)
            .count();
        let front = members.iter().any(|m| {
            m.is_tank || (!m.is_party_caster_support && !m.is_mage && !m.is_archer)
        });
        let has_healer = members.iter().any(|m| m.is_healer);
        if !front && !has_healer {
            return false;
        }
        let min_attackers = 2usize.min(members.len().saturating_sub(1));
        if attackers < min_attackers || (members.len() < 4 && !has_healer) {
            return false;
        }
    }
    true
}

// ============================================================================
// 5. ColdPvpResolver kernels
// ============================================================================

pub const COLD_PVP_CLEAR_GAP: f64 = 0.5;
pub const COLD_PVP_MAX_ACTIONS: u32 = 256;
pub const COLD_PVP_MAX_DURATION_MS: f64 = 30_000.0;
pub const COLD_PVP_RECOVERY_MS: f64 = 90_000.0;
pub const COLD_PVP_FLAG_MS: f64 = 15_000.0;

#[derive(Debug, Clone, PartialEq)]
pub struct PvpAllowedMember {
    pub phase_cold: bool,
    pub hp: f64,
    pub loc_x: f64,
    pub loc_y: f64,
    pub in_peace_zone: bool,
    pub clan_id: f64,
}

pub fn cold_pvp_allowed(
    side0: &[PvpAllowedMember],
    side1: &[PvpAllowedMember],
    war: bool,
) -> bool {
    for member in side0.iter().chain(side1.iter()) {
        if !member.phase_cold
            || (!war && !(member.hp > 0.0))
            || !member.loc_x.is_finite()
            || !member.loc_y.is_finite()
            || member.in_peace_zone
        {
            return false;
        }
    }
    for a in side0 {
        if !(a.clan_id > 0.0) {
            continue;
        }
        for b in side1 {
            if a.clan_id == b.clan_id {
                return false;
            }
        }
    }
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisibleLook {
    pub weapon: i32,
    pub glow: i32,
    pub body: i32,
}

impl VisibleLook {
    #[inline]
    pub fn rank(self) -> i32 {
        (self.weapon * 4 + self.glow) * 6 + self.body
    }
}

#[inline]
pub fn visible_compare(a: VisibleLook, b: VisibleLook) -> i32 {
    let w = (a.weapon - b.weapon).signum();
    let weapon = if w != 0 {
        w
    } else {
        (a.glow - b.glow).signum()
    };
    let body = (a.body - b.body).signum();
    if weapon * body < 0 {
        0
    } else {
        (weapon + body).signum()
    }
}

pub fn visible_best(looks: &[VisibleLook]) -> VisibleLook {
    let mut top = VisibleLook {
        weapon: 0,
        glow: 0,
        body: 0,
    };
    for &x in looks {
        if x.rank() > top.rank() {
            top = x;
        }
    }
    top
}

#[inline]
pub fn visible_resources(hp_ratio: f64, cp_ratio: f64, mp_ratio: f64, mana_dependent: bool) -> f64 {
    let base = js_max(0.03, hp_ratio + 0.25 * cp_ratio);
    let mp_term = if mana_dependent {
        0.2 + 0.8 * mp_ratio
    } else {
        0.9 + 0.1 * mp_ratio
    };
    base * mp_term
}

#[inline]
pub fn visible_condition(
    hp_ratio: f64,
    cp_ratio: f64,
    mp_ratio: f64,
    mana_dependent: bool,
    has_cp: bool,
) -> f64 {
    visible_resources(hp_ratio, cp_ratio, mp_ratio, mana_dependent)
        / visible_resources(1.0, if has_cp { 1.0 } else { 0.0 }, 1.0, mana_dependent)
}

#[inline]
pub fn visible_seen(hp_ratio: f64, cue: bool) -> f64 {
    if cue {
        let clamped = clamp(js_bool_num(hp_ratio), 0.0, 1.0);
        js_max(0.25, (clamped * 4.0).ceil() / 4.0)
    } else {
        1.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PvpOwnSideMember {
    pub hp: f64,
    pub max_hp: f64,
    pub cp: f64,
    pub max_cp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub mana_dependent: bool,
    pub look: VisibleLook,
    pub people: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PvpSideView {
    pub look: VisibleLook,
    pub people: f64,
    pub strength: f64,
}

pub fn cold_pvp_own_side(members: &[PvpOwnSideMember], coarse: bool) -> PvpSideView {
    let mut top = VisibleLook {
        weapon: 0,
        glow: 0,
        body: 0,
    };
    let mut people = 0.0;
    let mut strength = 0.0;

    for m in members {
        if m.look.rank() > top.rank() {
            top = m.look;
        }
        let hp_ratio = clamp(js_bool_num(m.hp), 0.0, m.max_hp) / m.max_hp;
        let cp_ratio = if m.max_cp > 0.0 {
            m.cp / m.max_cp
        } else {
            0.0
        };
        let mp_ratio = clamp(js_bool_num(m.mp), 0.0, m.max_mp) / m.max_mp;
        let exact = visible_condition(hp_ratio, cp_ratio, mp_ratio, m.mana_dependent, m.max_cp > 0.0);
        let cond = if coarse {
            visible_seen(exact, true)
        } else {
            exact
        };
        people += m.people;
        strength += cond + m.people - 1.0;
    }

    PvpSideView {
        look: top,
        people,
        strength,
    }
}

#[inline]
pub fn cold_pvp_clearly_weaker(mine: PvpSideView, theirs: PvpSideView) -> bool {
    visible_compare(mine.look, theirs.look) < 0
        || mine.people < theirs.people
        || mine.strength / mine.people <= theirs.strength / theirs.people - COLD_PVP_CLEAR_GAP
}

#[inline]
pub fn aggression_normalize(value: f64) -> f64 {
    if value.is_finite() {
        clamp(value, 0.0, 1.0)
    } else {
        0.5
    }
}

#[inline]
pub fn aggression_retreat_multiplier(aggression: f64) -> f64 {
    let level = aggression_normalize(aggression);
    if level <= 0.5 {
        2.0 / (1.0 + level * 2.0)
    } else {
        1.0 - (level - 0.5) * 0.8
    }
}

#[inline]
pub fn aggression_retreat_hp(threshold: f64, aggression: f64) -> f64 {
    clamp(threshold * aggression_retreat_multiplier(aggression), 0.1, 0.6)
}

#[inline]
pub fn tendency_chance(p: f64) -> f64 {
    clamp(js_bool_num(p), 0.02, 0.98)
}

pub fn cold_pvp_open_gate(
    resuming: bool,
    weaker: bool,
    gate_roll: f64,
    aggression: f64,
) -> Option<&'static str> {
    if !resuming && aggression_normalize(aggression) == 0.0 {
        return Some("pvp_passive");
    }
    if !resuming && gate_roll >= tendency_chance(if weaker { 0.0 } else { 1.0 }) {
        return Some("pvp_outmatched");
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PvpWindowBudget {
    pub window_ms: f64,
    pub action_budget: u32,
}

pub fn cold_pvp_window_budget(
    has_step: bool,
    step_until: f64,
    step_expires_at: f64,
    timestamp: f64,
    step_max_actions: Option<f64>,
) -> PvpWindowBudget {
    if !has_step {
        return PvpWindowBudget {
            window_ms: COLD_PVP_MAX_DURATION_MS,
            action_budget: COLD_PVP_MAX_ACTIONS,
        };
    }
    let window_ms = js_max(0.0, js_min(1000.0, js_min(step_until, step_expires_at) - timestamp));
    let action_budget = match step_max_actions {
        Some(v) if v.is_finite() => {
            (COLD_PVP_MAX_ACTIONS as f64).min(v.max(0.0)).trunc() as u32
        }
        Some(v) if v.is_nan() => 0,
        _ => COLD_PVP_MAX_ACTIONS,
    };
    PvpWindowBudget {
        window_ms,
        action_budget,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PvpTurnFighter {
    pub id: f64,
    pub side: u32,
    pub hp: f64,
    pub max_hp: f64,
    pub ready_at: f64,
    pub caution: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PvpTurnOutcome {
    Stop {
        outcome: &'static str,
        losing_side: Option<u32>,
        stop_time: Option<f64>,
    },
    Act {
        attacker_idx: u32,
        target_idx: u32,
        opponent_indices: Vec<u32>,
    },
}

pub fn cold_pvp_pick_turn(
    fighters: &[PvpTurnFighter],
    actions: u32,
    action_budget: u32,
    window_ms: f64,
    timestamp: f64,
    has_step: bool,
    step_resuming: bool,
    step_expires_at: f64,
    side0_principal_id: f64,
    side1_principal_id: f64,
    mutual_war_matrix: Option<&[bool]>,
    aggression: f64,
) -> PvpTurnOutcome {
    if actions >= action_budget {
        return PvpTurnOutcome::Stop {
            outcome: "disengaged",
            losing_side: None,
            stop_time: None,
        };
    }
    let mut next_idx: Option<usize> = None;
    for (idx, f) in fighters.iter().enumerate() {
        if !(f.hp > 0.0) {
            continue;
        }
        next_idx = match next_idx {
            None => Some(idx),
            Some(cur) => {
                let cf = &fighters[cur];
                let ord = f64_cmp_asc(f.ready_at, cf.ready_at)
                    .then_with(|| f64_cmp_asc(f.id, cf.id));
                if ord.is_lt() {
                    Some(idx)
                } else {
                    Some(cur)
                }
            }
        };
    }
    let Some(attacker_idx) = next_idx else {
        return PvpTurnOutcome::Stop {
            outcome: "disengaged",
            losing_side: None,
            stop_time: None,
        };
    };
    let next = &fighters[attacker_idx];
    if next.ready_at > window_ms || (has_step && timestamp + next.ready_at >= step_expires_at) {
        return PvpTurnOutcome::Stop {
            outcome: "disengaged",
            losing_side: None,
            stop_time: None,
        };
    }

    let n = fighters.len();
    let enemy_principal = if next.side == 0 {
        side1_principal_id
    } else {
        side0_principal_id
    };
    let mut opponent_indices = Vec::new();
    let mut target_idx: Option<usize> = None;

    for (idx, f) in fighters.iter().enumerate() {
        if f.side == next.side || !(f.hp > 0.0) {
            continue;
        }
        let mutual = mutual_war_matrix
            .and_then(|m| m.get(attacker_idx * n + idx).copied())
            .unwrap_or(true);
        if !mutual {
            continue;
        }
        if target_idx.is_none() || (!f.id.is_nan() && f.id == enemy_principal) {
            let currently_principal = target_idx
                .map(|ti| fighters[ti].id == enemy_principal)
                .unwrap_or(false);
            if !currently_principal {
                target_idx = Some(idx);
            }
        }
        opponent_indices.push(idx as u32);
    }

    let Some(target) = target_idx else {
        return PvpTurnOutcome::Stop {
            outcome: "defeated",
            losing_side: Some(1 - next.side),
            stop_time: Some(next.ready_at),
        };
    };

    let caution = clamp(next.caution, 0.0, 1.0);
    if (actions > 0 || step_resuming)
        && next.hp / next.max_hp < aggression_retreat_hp(0.15 + caution * 0.2, aggression)
    {
        return PvpTurnOutcome::Stop {
            outcome: "retreated",
            losing_side: Some(next.side),
            stop_time: Some(next.ready_at),
        };
    }

    PvpTurnOutcome::Act {
        attacker_idx: attacker_idx as u32,
        target_idx: target as u32,
        opponent_indices,
    }
}

#[inline]
pub fn pvp_flags_attacker(target_karma: f64) -> bool {
    !(target_karma > 0.0)
}

#[inline]
pub fn pvp_kill_outcome(
    killer_karma: f64,
    victim_karma: f64,
    victim_flagged: bool,
    mutual_war: bool,
) -> &'static str {
    let killer_white = !(killer_karma > 0.0);
    let victim_white = !(victim_karma > 0.0);
    if killer_white && victim_white && victim_flagged {
        "pvp"
    } else if mutual_war {
        "pvp"
    } else if !victim_white {
        "pvp"
    } else if !victim_flagged {
        "pk"
    } else {
        "none"
    }
}

#[inline]
pub fn pvp_shield_damage(cp: f64, damage: f64) -> (f64, f64) {
    let current = js_max(0.0, js_bool_num(cp));
    let incoming = js_max(0.0, js_bool_num(damage));
    let absorbed = js_min(current, incoming);
    (current - absorbed, incoming - absorbed)
}

#[inline]
pub fn melee_reflection(damage: f64, percent: f64, max_hp: f64, bow: bool) -> (f64, f64) {
    let redirected = if bow || !(percent > 0.0) || !(damage > 0.0) {
        0.0
    } else {
        js_min(damage, (damage * percent / 100.0).floor())
    };
    (
        damage - redirected,
        js_min(redirected, js_max(0.0, js_bool_num(max_hp))),
    )
}

#[inline]
pub fn combat_help_injured(hp: f64, max_hp: f64) -> bool {
    hp > 0.0 && max_hp > 0.0 && hp < max_hp * 0.4
}

#[derive(Debug, Clone, PartialEq)]
pub struct PvpApplyHitInput {
    pub timestamp: f64,
    pub time: f64,
    pub delay: f64,
    pub raw_damage: f64,
    pub has_skill: bool,
    pub target_reflect_dam: f64,
    pub attacker_bow: bool,
    pub war: bool,
    pub has_step: bool,
    pub attacker_idx: u32,
    pub attacker_side: u32,
    pub attacker_hp: f64,
    pub attacker_cp: f64,
    pub attacker_karma: f64,
    pub attacker_flagged: bool,
    pub attacker_flag_until: f64,
    pub attacker_last_victim_id: f64,
    pub attacker_last_victim_at: f64,
    pub target_idx: u32,
    pub target_id: f64,
    pub target_side: u32,
    pub target_hp: f64,
    pub target_max_hp: f64,
    pub target_cp: f64,
    pub target_karma: f64,
    pub target_flagged: bool,
    pub target_last_victim_id: f64,
    pub target_last_victim_at: f64,
    pub mutual_war: bool,
    pub target_side_other_alive: bool,
    pub attacker_side_other_alive: bool,
    pub target_rescued_id: Option<f64>,
    pub target_rescued_hp: f64,
    pub target_rescued_max_hp: f64,
    pub attacker_rescued_id: Option<f64>,
    pub attacker_rescued_hp: f64,
    pub attacker_rescued_max_hp: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PvpRecordedKill {
    pub killer_idx: u32,
    pub victim_idx: u32,
    pub outcome: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PvpHelpEvent {
    pub source_id: f64,
    pub target_idx: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PvpApplyHitOutput {
    pub attacker_hp: f64,
    pub attacker_cp: f64,
    pub attacker_flagged: bool,
    pub attacker_flag_until: f64,
    pub attacker_last_victim_id: f64,
    pub attacker_last_victim_at: f64,
    pub target_hp: f64,
    pub target_cp: f64,
    pub recoil_incident: bool,
    pub help_events: Vec<PvpHelpEvent>,
    pub kills: Vec<PvpRecordedKill>,
    pub losing_side: Option<u32>,
    pub outcome: Option<&'static str>,
    pub time: f64,
    pub break_loop: bool,
}

pub fn cold_pvp_apply_hit(input: &PvpApplyHitInput) -> PvpApplyHitOutput {
    let at = input.timestamp + input.time;
    let mut attacker_flagged = input.attacker_flagged;
    let mut attacker_flag_until = input.attacker_flag_until;
    if pvp_flags_attacker(input.target_karma) {
        attacker_flagged = true;
        attacker_flag_until = (at + COLD_PVP_FLAG_MS).ceil();
    }
    let rounded_dmg = js_max(0.0, js_round(input.raw_damage));
    let (hit_damage, reflected) = if input.has_skill {
        (rounded_dmg, 0.0)
    } else {
        melee_reflection(
            rounded_dmg,
            input.target_reflect_dam,
            input.target_max_hp,
            input.attacker_bow,
        )
    };
    let (target_cp, target_hp_dmg) = pvp_shield_damage(input.target_cp, hit_damage);
    let target_hp = js_max(0.0, input.target_hp - target_hp_dmg);

    let target_damaged = target_hp < input.target_hp;
    let mut attacker_last_victim_id = input.attacker_last_victim_id;
    let mut attacker_last_victim_at = input.attacker_last_victim_at;
    if target_damaged {
        attacker_last_victim_id = input.target_id;
        attacker_last_victim_at = at;
    }

    let mut attacker_cp = input.attacker_cp;
    let mut attacker_hp = input.attacker_hp;
    let mut recoil_incident = false;
    if reflected != 0.0 && !reflected.is_nan() {
        let (recoil_cp, recoil_hp_dmg) = pvp_shield_damage(attacker_cp, reflected);
        attacker_cp = recoil_cp;
        attacker_hp = js_max(0.0, attacker_hp - recoil_hp_dmg);
        recoil_incident = true;
    }

    let mut help_events = Vec::new();
    let mut kills = Vec::new();
    let mut losing_side: Option<u32> = None;

    let effective_attacker_rescued_id = if target_hp_dmg > 0.0 && target_damaged {
        None
    } else {
        input.attacker_rescued_id
    };

    let checks = [
        (
            input.target_idx,
            input.target_side,
            target_hp,
            input.target_karma,
            input.target_flagged,
            input.target_last_victim_at,
            input.target_side_other_alive,
            input.target_rescued_id,
            input.target_rescued_hp,
            input.target_rescued_max_hp,
            input.attacker_idx,
            input.attacker_karma,
        ),
        (
            input.attacker_idx,
            input.attacker_side,
            attacker_hp,
            input.attacker_karma,
            attacker_flagged,
            attacker_last_victim_at,
            input.attacker_side_other_alive,
            effective_attacker_rescued_id,
            input.attacker_rescued_hp,
            input.attacker_rescued_max_hp,
            input.target_idx,
            input.target_karma,
        ),
    ];

    for (
        victim_idx,
        victim_side,
        victim_hp,
        victim_karma,
        victim_flagged,
        victim_last_victim_at,
        victim_side_other_alive,
        rescued_id,
        rescued_hp,
        rescued_max_hp,
        killer_idx,
        killer_karma,
    ) in checks
    {
        if victim_hp > 0.0 {
            continue;
        }
        if let Some(rid) = rescued_id {
            if at >= victim_last_victim_at
                && at - victim_last_victim_at < 15_000.0
                && combat_help_injured(rescued_hp, rescued_max_hp)
            {
                help_events.push(PvpHelpEvent {
                    source_id: rid,
                    target_idx: killer_idx,
                });
            }
        }
        kills.push(PvpRecordedKill {
            killer_idx,
            victim_idx,
            outcome: pvp_kill_outcome(killer_karma, victim_karma, victim_flagged, input.mutual_war),
        });
        if (!input.war || input.has_step || !victim_side_other_alive) && losing_side.is_none() {
            losing_side = Some(victim_side);
        }
    }

    let (outcome, time, break_loop) = if losing_side.is_some() {
        (Some("killed"), input.time + input.delay, true)
    } else {
        (None, input.time, false)
    };

    PvpApplyHitOutput {
        attacker_hp,
        attacker_cp,
        attacker_flagged,
        attacker_flag_until,
        attacker_last_victim_id,
        attacker_last_victim_at,
        target_hp,
        target_cp,
        recoil_incident,
        help_events,
        kills,
        losing_side,
        outcome,
        time,
        break_loop,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PvpEnemyEntry {
    pub id: f64,
    pub name: String,
    pub attacks: f64,
    pub kills: f64,
    pub last_attack_at: Option<f64>,
    pub last_seen_at: f64,
    pub last_kill_at: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PvpIncidentIn {
    pub source_id: f64,
    pub target_id: f64,
    pub target_name: String,
    pub killed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PvpFinalizeFighterIn {
    pub id: f64,
    pub hp: f64,
    pub cp: f64,
    pub ready_at: f64,
    pub flagged: bool,
    pub flag_until: f64,
    pub last_victim_id: f64,
    pub last_victim_at: f64,
    pub charges: f64,
    pub charge_expires_at: Option<f64>,
    pub prior_deaths: f64,
    pub prior_enemies: Vec<PvpEnemyEntry>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PvpFinalizeInput {
    pub timestamp: f64,
    pub time: f64,
    pub has_step: bool,
    pub step_until: f64,
    pub step_expires_at: f64,
    pub actions: u32,
    pub action_budget: u32,
    pub losing_side: Option<u32>,
    pub outcome: String,
    pub step_seen: Vec<String>,
    pub incidents: Vec<PvpIncidentIn>,
    pub fighters: Vec<PvpFinalizeFighterIn>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PvpFinalizeFighterOut {
    pub dead: bool,
    pub activity: &'static str,
    pub deaths: f64,
    pub rest_until: f64,
    pub pvp_enemies: Vec<PvpEnemyEntry>,
    pub cold_pvp_at: f64,
    pub cold_pvp_until: f64,
    pub cold_pvp_outcome: String,
    pub last_victim_id: f64,
    pub last_victim_at: f64,
    pub ready_at: f64,
    pub flag_until: f64,
    pub recover_until: Option<f64>,
    pub cp: f64,
    pub cp_at: f64,
    pub charges: f64,
    pub charge_expires_at: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PvpFinalizeOutput {
    pub ongoing: bool,
    pub outcome: String,
    pub duration_ms: f64,
    pub until: f64,
    pub fighters: Vec<PvpFinalizeFighterOut>,
}

pub fn cold_pvp_finalize(input: &PvpFinalizeInput) -> PvpFinalizeOutput {
    let ongoing = input.has_step
        && input.losing_side.is_none()
        && input.step_until < input.step_expires_at
        && input.actions < input.action_budget;
    let duration_ms = js_min(COLD_PVP_MAX_DURATION_MS, js_max(1000.0, input.time));
    let until = (input.timestamp + duration_ms + COLD_PVP_FLAG_MS).ceil();
    let effective_until = if input.has_step {
        input.step_until
    } else {
        until
    };
    let effective_outcome = if ongoing {
        "fighting".to_string()
    } else {
        input.outcome.clone()
    };
    let seen_set: HashSet<&str> = input.step_seen.iter().map(String::as_str).collect();

    let mut fighters_out = Vec::with_capacity(input.fighters.len());
    for f in &input.fighters {
        let dead = f.hp <= 0.0;
        let mut enemies = f.prior_enemies.clone();
        for event in &input.incidents {
            if event.source_id != f.id {
                continue;
            }
            let atk_key = format!("{}:{}:attacked", event.source_id, event.target_id);
            let kill_key = format!("{}:{}:killed", event.source_id, event.target_id);
            let new_attack = !seen_set.contains(atk_key.as_str());
            let new_kill = event.killed && !seen_set.contains(kill_key.as_str());
            if !new_attack && !new_kill {
                continue;
            }
            let existing_pos = enemies.iter().position(|e| e.id == event.target_id);
            let old = existing_pos
                .map(|idx| enemies.remove(idx))
                .unwrap_or_else(|| PvpEnemyEntry {
                    id: event.target_id,
                    name: String::new(),
                    attacks: 0.0,
                    kills: 0.0,
                    last_attack_at: None,
                    last_seen_at: 0.0,
                    last_kill_at: None,
                });
            let updated = PvpEnemyEntry {
                id: event.target_id,
                name: event.target_name.clone(),
                attacks: js_bool_num(old.attacks) + if new_attack { 1.0 } else { 0.0 },
                kills: js_bool_num(old.kills) + if new_kill { 1.0 } else { 0.0 },
                last_attack_at: if new_attack {
                    Some(input.timestamp)
                } else {
                    old.last_attack_at
                },
                last_seen_at: input.timestamp,
                last_kill_at: if event.killed {
                    Some(input.timestamp)
                } else {
                    old.last_kill_at
                },
            };
            enemies.push(updated);
        }
        enemies.sort_by(|a, b| {
            f64_cmp_desc(js_bool_num(a.kills), js_bool_num(b.kills))
                .then_with(|| f64_cmp_desc(js_bool_num(a.last_seen_at), js_bool_num(b.last_seen_at)))
        });
        enemies.truncate(3);

        let flag_until = if dead {
            0.0
        } else if input.has_step {
            f.flag_until
        } else if f.flagged {
            until
        } else {
            0.0
        };

        fighters_out.push(PvpFinalizeFighterOut {
            dead,
            activity: if dead { "dead" } else { "resting" },
            deaths: js_bool_num(f.prior_deaths) + if dead { 1.0 } else { 0.0 },
            rest_until: until,
            pvp_enemies: enemies,
            cold_pvp_at: input.timestamp,
            cold_pvp_until: effective_until,
            cold_pvp_outcome: effective_outcome.clone(),
            last_victim_id: f.last_victim_id,
            last_victim_at: f.last_victim_at,
            ready_at: (input.timestamp + f.ready_at).ceil(),
            flag_until,
            recover_until: if dead {
                Some(until + COLD_PVP_RECOVERY_MS)
            } else {
                None
            },
            cp: if dead { 0.0 } else { f.cp },
            cp_at: effective_until,
            charges: if dead { 0.0 } else { f.charges },
            charge_expires_at: if dead { None } else { f.charge_expires_at },
        });
    }

    PvpFinalizeOutput {
        ongoing,
        outcome: effective_outcome,
        duration_ms,
        until: effective_until,
        fighters: fighters_out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_loot_keep_respects_slots_weight_and_held_stacks() {
        let drops = vec![
            RoundLootKeepDrop {
                self_id: 57.0,
                stackable: true,
                amount: 500.0,
                mass: 0.0,
                initially_held: false,
            },
            RoundLootKeepDrop {
                self_id: 1864.0,
                stackable: true,
                amount: 2.0,
                mass: 10.0,
                initially_held: false,
            },
            RoundLootKeepDrop {
                self_id: 1864.0,
                stackable: true,
                amount: 1.0,
                mass: 10.0,
                initially_held: false,
            },
            RoundLootKeepDrop {
                self_id: 1.0,
                stackable: false,
                amount: 2.0,
                mass: 5.0,
                initially_held: false,
            },
        ];
        // Initial slots 78, limit 80, maxLoad 100:
        // drop 0 (adena, weight 0, +1 slot -> 79) kept
        // drop 1 (stem x2, +1 slot -> 80, load 20) kept
        // drop 2 (stem x1, held! +0 slot -> 80, load 30) kept
        // drop 3 (sword x2, +2 slots -> 82 > 80) refused
        let res = round_loot_keep(78.0, 0.0, 80.0, 100.0, &drops);
        assert_eq!(res.kept_indices, vec![0, 1, 2]);
        assert_eq!(res.refused, 1);

        // Weightless drop still allowed when overloaded, heavy drop refused.
        let overload = round_loot_keep(10.0, 150.0, 80.0, 100.0, &drops[..2]);
        assert_eq!(overload.kept_indices, vec![0]);
        assert_eq!(overload.refused, 1);
    }

    #[test]
    fn round_loot_add_and_remove_preserve_starter_loot_and_equipped_instances() {
        let added = round_loot_add_plan(
            &[],
            &[
                RoundLootIncomingAddItem {
                    key: "57".to_string(),
                    self_id: 57.0,
                    amount: 100.0,
                    source_mob_level: 3.0,
                    kind: "Other.Adena".to_string(),
                    fallback_kind: String::new(),
                    rank: "none".to_string(),
                    fallback_rank: String::new(),
                    stackable: true,
                    slot: 0.0,
                    name: "Adena".to_string(),
                    fallback_name: "Adena".to_string(),
                    orig_index: 0,
                },
                RoundLootIncomingAddItem {
                    key: "1".to_string(),
                    self_id: 1.0,
                    amount: 2.0,
                    source_mob_level: 3.0,
                    kind: "Weapon.Sword".to_string(),
                    fallback_kind: String::new(),
                    rank: "none".to_string(),
                    fallback_rank: String::new(),
                    stackable: false,
                    slot: 7.0,
                    name: "Short Sword".to_string(),
                    fallback_name: "Short Sword".to_string(),
                    orig_index: 1,
                },
                RoundLootIncomingAddItem {
                    key: "1864".to_string(),
                    self_id: 1864.0,
                    amount: 5.0,
                    source_mob_level: 3.0,
                    kind: String::new(),
                    fallback_kind: "Other.Material".to_string(),
                    rank: String::new(),
                    fallback_rank: "none".to_string(),
                    stackable: true,
                    slot: 0.0,
                    name: String::new(),
                    fallback_name: "Stem".to_string(),
                    orig_index: 2,
                },
            ],
        );
        assert_eq!(added.len(), 2);
        assert_eq!(added[0].key, "1");
        assert_eq!(added[0].starter_mob_loot_amount, 2.0);
        assert_eq!(added[1].key, "1864");
        assert_eq!(added[1].kind, "Other.Material");
        assert_eq!(added[1].name, "Stem");
        assert_eq!(added[1].starter_mob_loot_amount, 0.0);

        // Same-batch duplicate selfId preserves first item's custom name/kind/rank when second omits them.
        let batch_dup = round_loot_add_plan(
            &[],
            &[
                RoundLootIncomingAddItem {
                    key: "10".to_string(),
                    self_id: 10.0,
                    amount: 1.0,
                    source_mob_level: 0.0,
                    kind: "Weapon.Dagger".to_string(),
                    fallback_kind: "Weapon.Sword".to_string(),
                    rank: "d".to_string(),
                    fallback_rank: "none".to_string(),
                    stackable: false,
                    slot: 7.0,
                    name: "Custom Dagger".to_string(),
                    fallback_name: "Dagger".to_string(),
                    orig_index: 0,
                },
                RoundLootIncomingAddItem {
                    key: "10".to_string(),
                    self_id: 10.0,
                    amount: 1.0,
                    source_mob_level: 0.0,
                    kind: String::new(),
                    fallback_kind: "Weapon.Sword".to_string(),
                    rank: String::new(),
                    fallback_rank: "none".to_string(),
                    stackable: false,
                    slot: 7.0,
                    name: String::new(),
                    fallback_name: "Dagger".to_string(),
                    orig_index: 1,
                },
            ],
        );
        assert_eq!(batch_dup.len(), 1);
        assert_eq!(batch_dup[0].amount, 2.0);
        assert_eq!(batch_dup[0].name, "Custom Dagger");
        assert_eq!(batch_dup[0].kind, "Weapon.Dagger");
        assert_eq!(batch_dup[0].rank, "d");

        let removed = round_loot_remove_from(
            &[RoundLootRemoveRowIn {
                key: "1".to_string(),
                amount: 3.0,
                equipped_count: 1.0,
                instances: vec![
                    RoundLootInstanceIn {
                        id: 10.0,
                        equipped: true,
                        enchant: 0.0,
                    },
                    RoundLootInstanceIn {
                        id: 11.0,
                        equipped: false,
                        enchant: 3.0,
                    },
                    RoundLootInstanceIn {
                        id: 12.0,
                        equipped: false,
                        enchant: 0.0,
                    },
                ],
            }],
            &[RoundLootRemoveItemIn {
                key: "1".to_string(),
                count: 5.0,
                enchant: 0.0,
                object_ids: vec![],
            }],
        );
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].amount, 2.0);
        assert_eq!(removed[0].kept_instance_indices, Some(vec![0, 1]));
    }

    #[test]
    fn survival_floor_thresholds_and_nan_guards() {
        assert_eq!(weight_penalty_grade(500.0, 1000.0), 1);
        assert_eq!(weight_penalty_grade(499.0, 1000.0), 0);
        assert_eq!(load_limit(1000.0), 499.0);
        assert_eq!(load_limit(1001.0), 500.0);
        assert_eq!(load_limit(2840.0), 1419.0);
        assert_eq!(load_limit(0.0), 0.0);
        assert_eq!(load_limit(f64::NAN), 0.0);

        // NaN HP must NOT trigger dead (matches Number.isFinite(Number(undefined)))
        let healthy_nan_hp = survival_floor_evaluate(&SurvivalFloorEvalInput {
            dead: false,
            hp: f64::NAN,
            mp: 100.0,
            mana_required: false,
            cast_costs: vec![],
            slots: 10.0,
            slot_limit: 80.0,
            load: 0.0,
            max_load: 1000.0,
        });
        assert!(healthy_nan_hp.is_none());

        // 0 HP triggers dead
        let zero_hp = survival_floor_evaluate(&SurvivalFloorEvalInput {
            dead: false,
            hp: 0.0,
            mp: 100.0,
            mana_required: false,
            cast_costs: vec![],
            slots: 10.0,
            slot_limit: 80.0,
            load: 0.0,
            max_load: 1000.0,
        })
        .unwrap();
        assert_eq!(zero_hp.reason, "dead");
        assert_eq!(zero_hp.action, "revive");
    }

    #[test]
    fn party_loot_scoring_and_tie_breaking() {
        let score_target = party_loot_recipient_score(&PartyLootScoreInput {
            target_self_id: 2.0,
            item_self_id: 2.0,
            item_slot: 7.0,
            item_score: 50.0,
            party_gear_received: 1.0,
            owned: vec![OwnedItemScoreEntry {
                slot: 14.0, // weapon slot shares group with 7
                score: 30.0,
            }],
        });
        // targetBonus(100000) + slotPriority(8) * max(1, 50 - 30 + 2) - 0.01 = 100175.99
        assert!((score_target - 100175.99).abs() < 1e-9);

        let decision = party_loot_decide_drop(
            &[
                PartyLootCandidate {
                    member_index: 1,
                    character_id: 200.0,
                    score: 50.0,
                },
                PartyLootCandidate {
                    member_index: 2,
                    character_id: 100.0,
                    score: 50.0,
                },
                PartyLootCandidate {
                    member_index: 0,
                    character_id: 50.0,
                    score: f64::NAN,
                },
            ],
            0,
            true,
        );
        assert_eq!(
            decision,
            PartyLootDropDecision {
                action: PartyLootDropAction::Transfer,
                recipient_index: 2
            }
        );
    }

    #[test]
    fn seven_signs_choose_prefers_catacomb_within_90_pct_and_checks_formation() {
        let cand0 = SevenSignsCandidateRow {
            index: 0,
            is_gnosis: false,
            forecast: SevenSignsSummaryRow {
                exp: 1000.0,
                adena: 100.0,
                loot: 100.0,
                spoil: 0.0,
                stones: 10.0,
                worst_pull: 0.3,
            },
        };
        let cand1 = SevenSignsCandidateRow {
            index: 1,
            is_gnosis: true,
            forecast: SevenSignsSummaryRow {
                exp: 920.0,
                adena: 50.0,
                loot: 50.0,
                spoil: 0.0,
                stones: 10.0,
                worst_pull: 0.3,
            },
        };
        assert_eq!(
            seven_signs_choose(None, None, &[cand0, cand1], true, false, 1.0),
            Some(1)
        );
        assert!(seven_signs_formation_gate(
            "preferred",
            "dungeon_leveling",
            &[
                SevenSignsFormationMember {
                    is_party_caster_support: false,
                    is_tank: true,
                    is_mage: false,
                    is_archer: false,
                    is_healer: false,
                },
                SevenSignsFormationMember {
                    is_party_caster_support: false,
                    is_tank: false,
                    is_mage: true,
                    is_archer: false,
                    is_healer: false,
                },
                SevenSignsFormationMember {
                    is_party_caster_support: false,
                    is_tank: false,
                    is_mage: false,
                    is_archer: true,
                    is_healer: false,
                },
                SevenSignsFormationMember {
                    is_party_caster_support: true,
                    is_tank: false,
                    is_mage: false,
                    is_archer: false,
                    is_healer: true,
                },
            ]
        ));
    }

    #[test]
    fn cold_pvp_turn_scheduler_hit_reflection_and_finalize() {
        let turn = cold_pvp_pick_turn(
            &[
                PvpTurnFighter {
                    id: 10.0,
                    side: 0,
                    hp: 1000.0,
                    max_hp: 1000.0,
                    ready_at: 100.0,
                    caution: 0.0,
                },
                PvpTurnFighter {
                    id: 20.0,
                    side: 1,
                    hp: 1000.0,
                    max_hp: 1000.0,
                    ready_at: 0.0,
                    caution: 0.0,
                },
            ],
            0,
            256,
            30_000.0,
            1_000_000.0,
            false,
            false,
            0.0,
            10.0,
            20.0,
            Some(&[true, true, true, true]),
            0.5,
        );
        assert_eq!(
            turn,
            PvpTurnOutcome::Act {
                attacker_idx: 1,
                target_idx: 0,
                opponent_indices: vec![0]
            }
        );

        let turn_none_matrix = cold_pvp_pick_turn(
            &[
                PvpTurnFighter {
                    id: 10.0,
                    side: 0,
                    hp: 100.0,
                    max_hp: 1000.0,
                    ready_at: 250.0,
                    caution: 0.5,
                },
                PvpTurnFighter {
                    id: 20.0,
                    side: 1,
                    hp: 1000.0,
                    max_hp: 1000.0,
                    ready_at: 500.0,
                    caution: 0.0,
                },
            ],
            1,
            256,
            30_000.0,
            1_000_000.0,
            false,
            false,
            0.0,
            10.0,
            20.0,
            None,
            0.5,
        );
        assert_eq!(
            turn_none_matrix,
            PvpTurnOutcome::Stop {
                outcome: "retreated",
                losing_side: Some(0),
                stop_time: Some(250.0),
            }
        );

        // Reflect-death suppresses attacker_rescued when target took HP damage.
        let reflect_kill = cold_pvp_apply_hit(&PvpApplyHitInput {
            timestamp: 1_000_000.0,
            time: 0.0,
            delay: 500.0,
            raw_damage: 100.0,
            has_skill: false,
            target_reflect_dam: 50.0,
            attacker_bow: false,
            war: false,
            has_step: false,
            attacker_idx: 1,
            attacker_side: 1,
            attacker_hp: 40.0,
            attacker_cp: 0.0,
            attacker_karma: 0.0,
            attacker_flagged: false,
            attacker_flag_until: 0.0,
            attacker_last_victim_id: 99.0,
            attacker_last_victim_at: 999_000.0,
            target_idx: 0,
            target_id: 10.0,
            target_side: 0,
            target_hp: 500.0,
            target_max_hp: 1000.0,
            target_cp: 0.0,
            target_karma: 0.0,
            target_flagged: false,
            target_last_victim_id: 0.0,
            target_last_victim_at: 0.0,
            mutual_war: false,
            target_side_other_alive: false,
            attacker_side_other_alive: false,
            target_rescued_id: None,
            target_rescued_hp: 0.0,
            target_rescued_max_hp: 0.0,
            attacker_rescued_id: Some(99.0),
            attacker_rescued_hp: 100.0,
            attacker_rescued_max_hp: 1000.0,
        });
        assert_eq!(reflect_kill.attacker_hp, 0.0);
        assert!(reflect_kill.help_events.is_empty());

        // -0.0 normalization in seven_signs_objective_key
        assert_eq!(seven_signs_objective_key(-0.0, 4.0), "dungeon:0");
        assert_eq!(seven_signs_objective_key(10.0, -1.0), "dungeon:Infinity");

        let hit = cold_pvp_apply_hit(&PvpApplyHitInput {
            timestamp: 1_000_000.0,
            time: 0.0,
            delay: 500.0,
            raw_damage: 100.0,
            has_skill: false,
            target_reflect_dam: 5.0,
            attacker_bow: false,
            war: false,
            has_step: false,
            attacker_idx: 1,
            attacker_side: 1,
            attacker_hp: 1000.0,
            attacker_cp: 0.0,
            attacker_karma: 0.0,
            attacker_flagged: false,
            attacker_flag_until: 0.0,
            attacker_last_victim_id: 0.0,
            attacker_last_victim_at: 0.0,
            target_idx: 0,
            target_id: 10.0,
            target_side: 0,
            target_hp: 90.0,
            target_max_hp: 1000.0,
            target_cp: 0.0,
            target_karma: 0.0,
            target_flagged: false,
            target_last_victim_id: 0.0,
            target_last_victim_at: 0.0,
            mutual_war: false,
            target_side_other_alive: false,
            attacker_side_other_alive: false,
            target_rescued_id: None,
            target_rescued_hp: 0.0,
            target_rescued_max_hp: 0.0,
            attacker_rescued_id: None,
            attacker_rescued_hp: 0.0,
            attacker_rescued_max_hp: 0.0,
        });
        assert_eq!(hit.target_hp, 0.0);
        assert_eq!(hit.attacker_hp, 995.0);
        assert!(hit.recoil_incident);
        assert_eq!(hit.kills.len(), 1);
        assert_eq!(hit.kills[0].outcome, "pk");
        assert_eq!(hit.losing_side, Some(0));
        assert!(hit.break_loop);
    }
}
