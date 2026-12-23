//! Pure-safe domain kernels for bot equipment upgrades, gear plan selection,
//! and healing potion stock/combat decisions.

use std::collections::{HashMap, HashSet};

use crate::{f64_cmp_asc, f64_cmp_desc, js_max, js_min};

// ===========================================================================
// Shared helpers
// ===========================================================================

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
fn sanitize_nonneg(v: f64) -> f64 {
    if v.is_nan() || v <= 0.0 {
        0.0
    } else {
        v
    }
}

// ===========================================================================
// Part 1: BotEquipmentUpgrade (`bot_equip_upgrade_*`)
// ===========================================================================

pub const SLOT_EARRING_RIGHT: i32 = 1;
pub const SLOT_EARRING_LEFT: i32 = 2;
pub const SLOT_NECKLACE: i32 = 3;
pub const SLOT_RING_RIGHT: i32 = 4;
pub const SLOT_RING_LEFT: i32 = 5;
pub const SLOT_HEAD: i32 = 6;
pub const SLOT_WEAPON: i32 = 7;
pub const SLOT_SHIELD: i32 = 8;
pub const SLOT_HANDS: i32 = 9;
pub const SLOT_CHEST: i32 = 10;
pub const SLOT_PANTS: i32 = 11;
pub const SLOT_FEET: i32 = 12;
pub const SLOT_DUAL: i32 = 14;
pub const SLOT_FULL_ARMOR: i32 = 15;

pub const UPGRADE_COOLDOWN_MS: f64 = 5000.0;
pub const RANK_ORDER: [&str; 6] = ["none", "d", "c", "b", "a", "s"];

#[inline]
pub fn is_armor_set_slot(slot: i32) -> bool {
    matches!(
        slot,
        SLOT_HEAD | SLOT_HANDS | SLOT_CHEST | SLOT_PANTS | SLOT_FEET | SLOT_FULL_ARMOR
    )
}

#[inline]
pub fn is_torso_slot(slot: i32) -> bool {
    matches!(slot, SLOT_CHEST | SLOT_PANTS | SLOT_FULL_ARMOR)
}

pub fn grade_for_level(level: f64) -> &'static str {
    let value = if level.is_nan() || level == 0.0 {
        1.0
    } else {
        level
    };
    if value >= 76.0 {
        "s"
    } else if value >= 61.0 {
        "a"
    } else if value >= 52.0 {
        "b"
    } else if value >= 40.0 {
        "c"
    } else if value >= 20.0 {
        "d"
    } else {
        "none"
    }
}

pub fn rank_index(rank: &str) -> Option<usize> {
    RANK_ORDER.iter().position(|&r| r == rank)
}

pub fn rank_allowed(item_rank: &str, actor_level: f64) -> bool {
    let Some(item_idx) = rank_index(item_rank) else {
        return false;
    };
    let Some(actor_idx) = rank_index(grade_for_level(actor_level)) else {
        return false;
    };
    item_idx <= actor_idx
}

pub fn armor_kinds_for(armor_style: &str, slot: i32) -> &'static [&'static str] {
    match slot {
        SLOT_CHEST | SLOT_PANTS | SLOT_FULL_ARMOR => match armor_style {
            "robe" => &["Armor.Fabric"],
            "light" => &["Armor.Leather"],
            _ => &["Armor.Chain"],
        },
        SLOT_HEAD | SLOT_HANDS | SLOT_FEET => &["Armor.Wear"],
        SLOT_EARRING_RIGHT | SLOT_EARRING_LEFT | SLOT_NECKLACE | SLOT_RING_RIGHT
        | SLOT_RING_LEFT => &["Armor.Jewel"],
        SLOT_SHIELD => &["Armor.Shield"],
        _ => &[],
    }
}

#[inline]
pub fn is_unsafe_full_body_robe(armor_style: &str, kind: &str, rank: &str, slot: i32) -> bool {
    armor_style == "robe"
        && slot == SLOT_FULL_ARMOR
        && kind == "Armor.Fabric"
        && rank == "none"
}

pub fn candidate_slots(slot: i32) -> &'static [i32] {
    match slot {
        SLOT_EARRING_RIGHT | SLOT_EARRING_LEFT => &[SLOT_EARRING_RIGHT, SLOT_EARRING_LEFT],
        SLOT_RING_RIGHT | SLOT_RING_LEFT => &[SLOT_RING_RIGHT, SLOT_RING_LEFT],
        SLOT_NECKLACE => &[SLOT_NECKLACE],
        SLOT_HEAD => &[SLOT_HEAD],
        SLOT_WEAPON => &[SLOT_WEAPON],
        SLOT_SHIELD => &[SLOT_SHIELD],
        SLOT_HANDS => &[SLOT_HANDS],
        SLOT_CHEST => &[SLOT_CHEST],
        SLOT_PANTS => &[SLOT_PANTS],
        SLOT_FEET => &[SLOT_FEET],
        SLOT_DUAL => &[SLOT_DUAL],
        SLOT_FULL_ARMOR => &[SLOT_FULL_ARMOR],
        _ => &[],
    }
}

fn candidate_slots_vec(slot: i32) -> Vec<i32> {
    let fixed = candidate_slots(slot);
    if !fixed.is_empty() {
        fixed.to_vec()
    } else {
        vec![slot]
    }
}

#[derive(Debug, Clone)]
pub struct CanApplyInput {
    pub has_session: bool,
    pub player_autopilot: bool,
    pub can_change_equipment: bool,
    pub character_leaving: bool,
    pub force: bool,
    pub constructor_name: String,
    pub account_id: String,
    pub has_backpack: bool,
    pub is_dead: bool,
    pub has_hits: bool,
    pub has_casts: bool,
    pub last_check_at: f64,
    pub now_ms: f64,
}

pub fn is_bot_session(has_session: bool, constructor_name: &str, account_id: &str) -> bool {
    has_session && (constructor_name == "BotSession" || account_id.starts_with("bot_"))
}

pub fn can_apply_now(input: &CanApplyInput) -> bool {
    if !input.has_session {
        return false;
    }
    if input.player_autopilot && (!input.can_change_equipment || input.character_leaving) {
        return false;
    }
    if !input.force
        && !is_bot_session(input.has_session, &input.constructor_name, &input.account_id)
    {
        return false;
    }
    if !input.has_backpack || input.is_dead {
        return false;
    }
    if input.has_hits || input.has_casts {
        return false;
    }
    if !input.force
        && input.last_check_at.is_finite()
        && input.last_check_at != 0.0
        && (input.now_ms - input.last_check_at) < UPGRADE_COOLDOWN_MS
    {
        return false;
    }
    true
}

#[derive(Debug, Clone)]
pub struct StopgapCandidate {
    pub kind: String,
    pub p_atk: f64,
    pub m_atk: f64,
    pub price: f64,
    pub id: f64,
}

#[derive(Debug, Clone)]
pub struct ArmorCandidate {
    pub id: f64,
    pub slot: i32,
    pub p_def: f64,
    pub mp: f64,
    pub price: f64,
}

#[diagnostic::on_unimplemented(
    message = "`{Self}` does not implement `EquipPolicy`",
    label = "expected an equipment policy implementing `EquipPolicy`",
    note = "Implement `EquipPolicy` to supply weapon/armor suitability and scoring rules for bot gear selection."
)]
pub trait EquipPolicy {
    fn armor_style_for(&self, role: &str, class_id: Option<i64>) -> &'static str;
    fn allows_two_handed_weapon(&self, kind: &str, role: &str, class_id: Option<i64>) -> bool;
    fn uses_shield(&self, role: &str, class_id: Option<i64>) -> bool;
    fn is_weapon_slot(&self, slot: i32) -> bool;
    fn equipment_slot_key(&self, slot: i32) -> String;
    fn equipment_replacement_conflict(&self, slot: i32, worn_slot: i32) -> bool;
    fn is_suitable_weapon(
        &self,
        kind: &str,
        name: &str,
        p_atk: f64,
        m_atk: f64,
        role: &str,
        class_id: Option<i64>,
    ) -> bool;
    fn score_weapon(&self, p_atk: f64, m_atk: f64, role: &str, class_id: Option<i64>) -> f64;
    fn stopgap_weapon_index(
        &self,
        candidates: &[StopgapCandidate],
        role: &str,
        class_id: Option<i64>,
    ) -> Option<usize>;
    fn has_complete_armor_set(&self, item_self_ids: &[f64]) -> bool;
    fn score_armor(&self, items: &[ArmorCandidate], role: &str, class_id: Option<i64>) -> f64;
    fn optimize_armor(
        &self,
        baseline: &[ArmorCandidate],
        available: &[ArmorCandidate],
        role: &str,
        class_id: Option<i64>,
    ) -> Vec<(bool, usize)>;
}

#[derive(Debug, Clone)]
pub struct EquipItem {
    pub id: f64,
    pub self_id: f64,
    pub name: String,
    pub kind: String,
    pub rank: String,
    pub slot: i32,
    pub p_atk: f64,
    pub m_atk: f64,
    pub p_def: f64,
    pub m_def: f64,
    pub bonus_mp: f64,
    pub price: Option<f64>,
    pub wearable: bool,
    pub equipped: bool,
    pub is_weapon: bool,
    pub is_armor: bool,
    pub reserved_exchange: bool,
}

impl EquipItem {
    fn to_armor_candidate(&self) -> ArmorCandidate {
        ArmorCandidate {
            id: self.self_id,
            slot: self.slot,
            p_def: self.p_def,
            mp: self.bonus_mp,
            price: self.price.unwrap_or(0.0),
        }
    }
}

#[derive(Debug, Clone)]
pub struct EquipContext {
    pub role: String,
    pub class_id: Option<i64>,
    pub armor_class_id: Option<i64>,
    pub level: f64,
    pub has_backpack: bool,
    pub items: Vec<EquipItem>,
    pub equipped_weapon: Option<usize>,
    pub paperdoll_slots: Vec<(i32, usize)>,
    pub extra_items: Vec<EquipItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UpgradePick {
    pub index: usize,
    pub slot: i32,
    pub score: f64,
    pub stopgap: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SafeLoadoutEntry {
    pub item_id: f64,
    pub self_id: f64,
    pub name: String,
    pub slot: i32,
    pub score: f64,
    pub rank: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SafeCandidateResult {
    pub index: Option<usize>,
    pub slot: Option<i32>,
    pub score: Option<f64>,
    pub reason: Option<&'static str>,
}

/// Item slot references can point into `ctx.items` (index < `items.len()`)
/// or into `ctx.extra_items` (`items.len() + extra_idx`).
#[derive(Debug, Clone, Copy)]
enum ItemRef {
    Bag(usize),
    Extra(usize),
}

impl EquipContext {
    fn resolve(&self, r: ItemRef) -> &EquipItem {
        match r {
            ItemRef::Bag(i) => &self.items[i],
            ItemRef::Extra(i) => &self.extra_items[i],
        }
    }

    fn resolve_index(&self, combined_idx: usize) -> Option<ItemRef> {
        if combined_idx < self.items.len() {
            Some(ItemRef::Bag(combined_idx))
        } else {
            let extra = combined_idx - self.items.len();
            if extra < self.extra_items.len() {
                Some(ItemRef::Extra(extra))
            } else {
                None
            }
        }
    }

    fn current_item_for_slot(&self, slot: i32) -> Option<ItemRef> {
        if !self.has_backpack {
            return None;
        }
        if slot == SLOT_WEAPON || slot == SLOT_DUAL {
            return self.equipped_weapon.and_then(|idx| self.resolve_index(idx));
        }
        self.paperdoll_slots
            .iter()
            .find(|&&(s, _)| s == slot)
            .and_then(|&(_, idx)| self.resolve_index(idx))
    }

    fn current_item_for_exact_slot(&self, slot: i32) -> Option<ItemRef> {
        let item_ref = self.current_item_for_slot(slot)?;
        if self.resolve(item_ref).slot == slot {
            Some(item_ref)
        } else {
            None
        }
    }
}

pub fn is_suitable_item(
    policy: &dyn EquipPolicy,
    role: &str,
    class_id: Option<i64>,
    level: f64,
    item: &EquipItem,
    include_equipped: bool,
) -> bool {
    if !item.wearable || (!include_equipped && item.equipped) {
        return false;
    }
    if !rank_allowed(&item.rank, level) {
        return false;
    }
    if matches!(item.price, Some(p) if p <= 0.0) {
        return false;
    }
    if item.is_weapon {
        if !policy.is_suitable_weapon(&item.kind, &item.name, item.p_atk, item.m_atk, role, class_id)
        {
            return false;
        }
        if item.slot == SLOT_DUAL && !policy.allows_two_handed_weapon(&item.kind, role, class_id) {
            return false;
        }
        return true;
    }
    if item.is_armor {
        let style = policy.armor_style_for(role, class_id);
        if item.slot == SLOT_SHIELD && !policy.uses_shield(role, class_id) {
            return false;
        }
        if is_unsafe_full_body_robe(style, &item.kind, &item.rank, item.slot) {
            return false;
        }
        return armor_kinds_for(style, item.slot).contains(&item.kind.as_str());
    }
    false
}

pub fn score_item(policy: &dyn EquipPolicy, role: &str, class_id: Option<i64>, item: &EquipItem) -> f64 {
    if item.is_weapon {
        return policy.score_weapon(item.p_atk, item.m_atk, role, class_id);
    }
    if item.kind == "Armor.Jewel" {
        return item.m_def;
    }
    if item.slot == SLOT_SHIELD {
        return item.p_def;
    }
    item.p_def + item.bonus_mp
}

fn current_score_for_slot(policy: &dyn EquipPolicy, ctx: &EquipContext, slot: i32) -> f64 {
    if !ctx.has_backpack {
        return 0.0;
    }
    if slot == SLOT_FULL_ARMOR {
        if let Some(full) = ctx.current_item_for_slot(SLOT_FULL_ARMOR) {
            return score_item(policy, &ctx.role, ctx.class_id, ctx.resolve(full));
        }
        let chest = ctx
            .current_item_for_slot(SLOT_CHEST)
            .map(|r| score_item(policy, &ctx.role, ctx.class_id, ctx.resolve(r)))
            .unwrap_or(0.0);
        let pants = ctx
            .current_item_for_slot(SLOT_PANTS)
            .map(|r| score_item(policy, &ctx.role, ctx.class_id, ctx.resolve(r)))
            .unwrap_or(0.0);
        return chest + pants;
    }
    match ctx.current_item_for_slot(slot) {
        Some(cur) => {
            let item = ctx.resolve(cur);
            if is_suitable_item(policy, &ctx.role, ctx.class_id, ctx.level, item, true) {
                score_item(policy, &ctx.role, ctx.class_id, item)
            } else {
                0.0
            }
        }
        None => 0.0,
    }
}

fn same_item_ref(ctx: &EquipContext, left: Option<ItemRef>, right: Option<ItemRef>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(l), Some(r)) => ctx.resolve(l).id == ctx.resolve(r).id,
        _ => false,
    }
}

fn best_item_for_slot(
    policy: &dyn EquipPolicy,
    ctx: &EquipContext,
    current: Option<ItemRef>,
    candidates: &[usize],
    slot: i32,
) -> Option<ItemRef> {
    let mut best: Option<ItemRef> = current.filter(|&cur| {
        is_suitable_item(
            policy,
            &ctx.role,
            ctx.class_id,
            ctx.level,
            ctx.resolve(cur),
            true,
        )
    });
    for &idx in candidates {
        let item = &ctx.items[idx];
        if item.slot != slot {
            continue;
        }
        let item_score = score_item(policy, &ctx.role, ctx.class_id, item);
        let beats = match best {
            None => true,
            Some(b) => item_score > score_item(policy, &ctx.role, ctx.class_id, ctx.resolve(b)),
        };
        if beats {
            best = Some(ItemRef::Bag(idx));
        }
    }
    best
}

fn find_torso_upgrades(
    policy: &dyn EquipPolicy,
    ctx: &EquipContext,
    suitable_indices: &[usize],
) -> Vec<UpgradePick> {
    if !ctx.has_backpack {
        return Vec::new();
    }
    let candidates: Vec<usize> = suitable_indices
        .iter()
        .copied()
        .filter(|&idx| is_torso_slot(ctx.items[idx].slot))
        .collect();

    let current_full = ctx.current_item_for_exact_slot(SLOT_FULL_ARMOR);
    let current_chest = ctx.current_item_for_exact_slot(SLOT_CHEST);
    let current_pants = ctx.current_item_for_exact_slot(SLOT_PANTS);

    let best_full = best_item_for_slot(policy, ctx, current_full, &candidates, SLOT_FULL_ARMOR);
    let best_chest = best_item_for_slot(policy, ctx, current_chest, &candidates, SLOT_CHEST);
    let best_pants = best_item_for_slot(policy, ctx, current_pants, &candidates, SLOT_PANTS);

    let has_full_layout = best_full.is_some();
    let has_split_layout = best_chest.is_some() && best_pants.is_some();

    if current_full.is_some() && !has_full_layout && !has_split_layout {
        return Vec::new();
    }

    let push_if_bag = |out: &mut Vec<UpgradePick>, pick: Option<ItemRef>, cur: Option<ItemRef>, slot: i32| {
        if !same_item_ref(ctx, pick, cur) {
            if let Some(ItemRef::Bag(idx)) = pick {
                let score = score_item(policy, &ctx.role, ctx.class_id, &ctx.items[idx]);
                out.push(UpgradePick {
                    index: idx,
                    slot,
                    score,
                    stopgap: false,
                });
            }
        }
    };

    if !has_full_layout && !has_split_layout {
        let mut out = Vec::new();
        if best_chest.is_some() {
            push_if_bag(&mut out, best_chest, current_chest, SLOT_CHEST);
        }
        if best_pants.is_some() {
            push_if_bag(&mut out, best_pants, current_pants, SLOT_PANTS);
        }
        return out;
    }

    let full_score = best_full
        .map(|r| score_item(policy, &ctx.role, ctx.class_id, ctx.resolve(r)))
        .unwrap_or(0.0);
    let split_score = if has_split_layout {
        score_item(policy, &ctx.role, ctx.class_id, ctx.resolve(best_chest.unwrap()))
            + score_item(policy, &ctx.role, ctx.class_id, ctx.resolve(best_pants.unwrap()))
    } else {
        0.0
    };
    let partial_split_score = best_chest
        .map(|r| score_item(policy, &ctx.role, ctx.class_id, ctx.resolve(r)))
        .unwrap_or(0.0)
        + best_pants
            .map(|r| score_item(policy, &ctx.role, ctx.class_id, ctx.resolve(r)))
            .unwrap_or(0.0);

    let choose_full = has_full_layout
        && ((!has_split_layout && (current_full.is_some() || full_score > partial_split_score))
            || (has_split_layout
                && (full_score > split_score
                    || (full_score == split_score && current_full.is_some()))));

    let mut out = Vec::new();
    if choose_full {
        push_if_bag(&mut out, best_full, current_full, SLOT_FULL_ARMOR);
    } else {
        if best_chest.is_some() {
            push_if_bag(&mut out, best_chest, current_chest, SLOT_CHEST);
        }
        if best_pants.is_some() {
            push_if_bag(&mut out, best_pants, current_pants, SLOT_PANTS);
        }
    }
    out
}

fn best_upgrade_slot(
    policy: &dyn EquipPolicy,
    ctx: &EquipContext,
    item: &EquipItem,
    planned_scores: &HashMap<String, f64>,
) -> Option<i32> {
    let item_score = score_item(policy, &ctx.role, ctx.class_id, item);
    if !(item_score > 0.0) {
        return None;
    }
    let mut best: Option<(i32, f64)> = None;
    for slot in candidate_slots_vec(item.slot) {
        let key = policy.equipment_slot_key(slot);
        let current_score = planned_scores
            .get(&key)
            .copied()
            .unwrap_or_else(|| current_score_for_slot(policy, ctx, slot));
        if !(item_score > current_score) {
            continue;
        }
        match best {
            None => best = Some((slot, current_score)),
            Some((_, best_cur)) if current_score < best_cur => best = Some((slot, current_score)),
            _ => {}
        }
    }
    best.map(|(s, _)| s)
}

pub fn find_best_upgrades(policy: &dyn EquipPolicy, ctx: &EquipContext) -> Vec<UpgradePick> {
    let non_reserved_indices: Vec<usize> = ctx
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| !item.reserved_exchange)
        .map(|(idx, _)| idx)
        .collect();

    let suitable_indices: Vec<usize> = non_reserved_indices
        .iter()
        .copied()
        .filter(|&idx| {
            is_suitable_item(
                policy,
                &ctx.role,
                ctx.class_id,
                ctx.level,
                &ctx.items[idx],
                false,
            )
        })
        .collect();

    let torso_upgrades = find_torso_upgrades(policy, ctx, &suitable_indices);

    let mut non_torso: Vec<(usize, f64, f64)> = suitable_indices
        .iter()
        .copied()
        .filter(|&idx| !is_torso_slot(ctx.items[idx].slot))
        .map(|idx| {
            let item = &ctx.items[idx];
            let s = score_item(policy, &ctx.role, ctx.class_id, item);
            let p = item.price.unwrap_or(f64::NAN);
            (idx, s, p)
        })
        .collect();

    non_torso.sort_by(|a, b| {
        f64_cmp_desc(a.1, b.1).then_with(|| f64_cmp_desc(a.2, b.2))
    });

    let mut planned_scores: HashMap<String, f64> = HashMap::new();
    let mut used_ids: HashSet<u64> = HashSet::new();
    let mut other_upgrades: Vec<UpgradePick> = Vec::new();

    for (idx, item_score, _) in non_torso {
        let item = &ctx.items[idx];
        let id_key = f64_key(item.id);
        if used_ids.contains(&id_key) {
            continue;
        }
        let Some(slot) = best_upgrade_slot(policy, ctx, item, &planned_scores) else {
            continue;
        };
        used_ids.insert(id_key);
        planned_scores.insert(policy.equipment_slot_key(slot), item_score);
        other_upgrades.push(UpgradePick {
            index: idx,
            slot,
            score: item_score,
            stopgap: false,
        });
    }

    let has_equipped_weapon = ctx
        .equipped_weapon
        .and_then(|idx| ctx.resolve_index(idx))
        .is_some();
    let has_planned_weapon = other_upgrades
        .iter()
        .any(|u| u.slot == SLOT_WEAPON || u.slot == SLOT_DUAL);

    if !has_equipped_weapon && !has_planned_weapon {
        let mut stopgap_bag_indices: Vec<usize> = Vec::new();
        let mut stopgap_rows: Vec<StopgapCandidate> = Vec::new();
        for &idx in &non_reserved_indices {
            let item = &ctx.items[idx];
            if item.is_weapon && rank_allowed(&item.rank, ctx.level) {
                stopgap_bag_indices.push(idx);
                stopgap_rows.push(StopgapCandidate {
                    kind: item.kind.clone(),
                    p_atk: item.p_atk,
                    m_atk: item.m_atk,
                    price: item.price.unwrap_or(f64::NAN),
                    id: item.self_id,
                });
            }
        }
        if let Some(pick_pos) = policy.stopgap_weapon_index(&stopgap_rows, &ctx.role, ctx.class_id)
        {
            let bag_idx = stopgap_bag_indices[pick_pos];
            let picked = &ctx.items[bag_idx];
            let s = score_item(policy, &ctx.role, ctx.class_id, picked);
            other_upgrades.push(UpgradePick {
                index: bag_idx,
                slot: picked.slot,
                score: s,
                stopgap: true,
            });
        }
    }

    let weapon_slot: Option<i32> = other_upgrades
        .iter()
        .find(|u| policy.is_weapon_slot(u.slot))
        .map(|u| u.slot)
        .or_else(|| {
            ctx.equipped_weapon
                .and_then(|idx| ctx.resolve_index(idx))
                .map(|r| ctx.resolve(r).slot)
        });

    let hand_upgrades: Vec<UpgradePick> = other_upgrades
        .into_iter()
        .filter(|u| {
            if u.slot != SLOT_SHIELD {
                return true;
            }
            match weapon_slot {
                Some(ws) => !policy.equipment_replacement_conflict(ws, SLOT_SHIELD),
                None => true,
            }
        })
        .collect();

    let mut ordinary: Vec<UpgradePick> = Vec::with_capacity(torso_upgrades.len() + hand_upgrades.len());
    ordinary.extend(torso_upgrades);
    ordinary.extend(hand_upgrades);

    let available_armor_indices: Vec<usize> = non_reserved_indices
        .iter()
        .copied()
        .filter(|&idx| {
            let item = &ctx.items[idx];
            is_suitable_item(policy, &ctx.role, ctx.class_id, ctx.level, item, true)
                && is_armor_set_slot(item.slot)
        })
        .collect();

    let available_self_ids: Vec<f64> = available_armor_indices
        .iter()
        .map(|&idx| ctx.items[idx].self_id)
        .collect();

    if !policy.has_complete_armor_set(&available_self_ids) {
        return ordinary;
    }

    let current_armor_indices: Vec<usize> = available_armor_indices
        .iter()
        .copied()
        .filter(|&idx| ctx.items[idx].equipped)
        .collect();

    // Preserve JS Map insertion order for `proposed` keyed by slot.
    let mut proposed_map: Vec<(i32, usize)> = Vec::new();
    let map_set = |map: &mut Vec<(i32, usize)>, slot: i32, idx: usize| {
        if let Some(entry) = map.iter_mut().find(|(s, _)| *s == slot) {
            entry.1 = idx;
        } else {
            map.push((slot, idx));
        }
    };
    let map_del = |map: &mut Vec<(i32, usize)>, slot: i32| {
        if let Some(pos) = map.iter().position(|(s, _)| *s == slot) {
            map.remove(pos);
        }
    };

    for &idx in &current_armor_indices {
        map_set(&mut proposed_map, ctx.items[idx].slot, idx);
    }
    for pick in &ordinary {
        if !is_armor_set_slot(pick.slot) {
            continue;
        }
        if pick.slot == SLOT_FULL_ARMOR {
            map_del(&mut proposed_map, SLOT_CHEST);
            map_del(&mut proposed_map, SLOT_PANTS);
        } else if pick.slot == SLOT_CHEST || pick.slot == SLOT_PANTS {
            map_del(&mut proposed_map, SLOT_FULL_ARMOR);
        }
        map_set(&mut proposed_map, pick.slot, pick.index);
    }

    let proposed_indices: Vec<usize> = proposed_map.iter().map(|&(_, idx)| idx).collect();
    let baseline_rows: Vec<ArmorCandidate> = proposed_indices
        .iter()
        .map(|&idx| ctx.items[idx].to_armor_candidate())
        .collect();
    let available_rows: Vec<ArmorCandidate> = available_armor_indices
        .iter()
        .map(|&idx| ctx.items[idx].to_armor_candidate())
        .collect();
    let current_rows: Vec<ArmorCandidate> = current_armor_indices
        .iter()
        .map(|&idx| ctx.items[idx].to_armor_candidate())
        .collect();

    let armor_cid = ctx.armor_class_id;
    let optimized_picks = policy.optimize_armor(&baseline_rows, &available_rows, &ctx.role, armor_cid);
    let chosen_indices: Vec<usize> = optimized_picks
        .into_iter()
        .filter_map(|(from_avail, idx)| {
            if from_avail {
                available_armor_indices.get(idx).copied()
            } else {
                proposed_indices.get(idx).copied()
            }
        })
        .collect();
    let chosen_rows: Vec<ArmorCandidate> = chosen_indices
        .iter()
        .map(|&idx| ctx.items[idx].to_armor_candidate())
        .collect();

    let current_score = policy.score_armor(&current_rows, &ctx.role, armor_cid);
    let chosen_score = policy.score_armor(&chosen_rows, &ctx.role, armor_cid);
    let final_armor = if current_score >= chosen_score {
        current_armor_indices
    } else {
        chosen_indices
    };

    let mut result: Vec<UpgradePick> = ordinary
        .into_iter()
        .filter(|u| !is_armor_set_slot(u.slot))
        .collect();
    for idx in final_armor {
        let item = &ctx.items[idx];
        if !item.equipped {
            let s = score_item(policy, &ctx.role, ctx.class_id, item);
            result.push(UpgradePick {
                index: idx,
                slot: item.slot,
                score: s,
                stopgap: false,
            });
        }
    }
    result
}

pub fn list_safe_loadouts(policy: &dyn EquipPolicy, ctx: &EquipContext) -> Vec<SafeLoadoutEntry> {
    let upgrades = find_best_upgrades(policy, ctx);
    let torso_count = upgrades
        .iter()
        .filter(|u| is_torso_slot(ctx.items[u.index].slot))
        .count();

    upgrades
        .into_iter()
        .filter(|u| !is_torso_slot(ctx.items[u.index].slot) || torso_count == 1)
        .map(|u| {
            let item = &ctx.items[u.index];
            SafeLoadoutEntry {
                item_id: item.id,
                self_id: item.self_id,
                name: item.name.clone(),
                slot: u.slot,
                score: u.score,
                rank: if item.rank.is_empty() {
                    "none".to_string()
                } else {
                    item.rank.clone()
                },
                kind: item.kind.clone(),
            }
        })
        .collect()
}

pub fn safe_candidate(policy: &dyn EquipPolicy, ctx: &EquipContext, item_id: f64) -> SafeCandidateResult {
    let target_id = if item_id.is_nan() || item_id == 0.0 {
        0.0
    } else {
        item_id
    };
    let Some((idx, item)) = ctx
        .items
        .iter()
        .enumerate()
        .find(|(_, candidate)| candidate.id == target_id)
    else {
        return SafeCandidateResult {
            index: None,
            slot: None,
            score: None,
            reason: Some("item_not_found"),
        };
    };

    if item.reserved_exchange {
        return SafeCandidateResult {
            index: Some(idx),
            slot: None,
            score: None,
            reason: Some("reserved_exchange_material"),
        };
    }

    if !is_suitable_item(policy, &ctx.role, ctx.class_id, ctx.level, item, false) {
        return SafeCandidateResult {
            index: Some(idx),
            slot: None,
            score: None,
            reason: Some("incompatible_item"),
        };
    }

    if is_armor_set_slot(item.slot) {
        let suitable_all_self_ids: Vec<f64> = ctx
            .items
            .iter()
            .filter(|c| is_suitable_item(policy, &ctx.role, ctx.class_id, ctx.level, c, true))
            .map(|c| c.self_id)
            .collect();
        if policy.has_complete_armor_set(&suitable_all_self_ids) {
            let planned: Vec<UpgradePick> = find_best_upgrades(policy, ctx)
                .into_iter()
                .filter(|entry| is_armor_set_slot(entry.slot))
                .collect();
            let Some(selected) = planned
                .iter()
                .find(|entry| ctx.items[entry.index].id == target_id)
            else {
                return SafeCandidateResult {
                    index: Some(idx),
                    slot: None,
                    score: None,
                    reason: Some("not_an_upgrade"),
                };
            };
            if planned.len() > 1 {
                return SafeCandidateResult {
                    index: Some(idx),
                    slot: None,
                    score: None,
                    reason: Some("requires_equipment_optimization"),
                };
            }
            return SafeCandidateResult {
                index: Some(selected.index),
                slot: Some(selected.slot),
                score: Some(selected.score),
                reason: None,
            };
        }
    }

    if is_torso_slot(item.slot) {
        let suitable_indices: Vec<usize> = ctx
            .items
            .iter()
            .enumerate()
            .filter(|(_, c)| is_suitable_item(policy, &ctx.role, ctx.class_id, ctx.level, c, false))
            .map(|(i, _)| i)
            .collect();
        let torso_upgrades = find_torso_upgrades(policy, ctx, &suitable_indices);
        let Some(upgrade) = torso_upgrades
            .iter()
            .find(|u| ctx.items[u.index].id == target_id)
        else {
            return SafeCandidateResult {
                index: Some(idx),
                slot: None,
                score: None,
                reason: Some("not_an_upgrade"),
            };
        };
        if torso_upgrades.len() > 1 {
            return SafeCandidateResult {
                index: Some(idx),
                slot: None,
                score: None,
                reason: Some("requires_equipment_optimization"),
            };
        }
        return SafeCandidateResult {
            index: Some(upgrade.index),
            slot: Some(upgrade.slot),
            score: Some(upgrade.score),
            reason: None,
        };
    }

    let empty = HashMap::new();
    let Some(slot) = best_upgrade_slot(policy, ctx, item, &empty) else {
        return SafeCandidateResult {
            index: Some(idx),
            slot: None,
            score: None,
            reason: Some("not_an_upgrade"),
        };
    };
    let s = score_item(policy, &ctx.role, ctx.class_id, item);
    SafeCandidateResult {
        index: Some(idx),
        slot: Some(slot),
        score: Some(s),
        reason: None,
    }
}

// ===========================================================================
// Part 2: GearPlanSelection (`bot_gear_select_*`)
// ===========================================================================

pub const GEAR_PREP_HOLD_MS: f64 = 30.0 * 60.0 * 1000.0;
pub const RESUMABLE_STAGE_KINDS: [&str; 4] =
    ["craft", "luxury_exchange", "crystallize", "mammon_unseal"];

#[inline]
pub fn has_input_project(
    has_recipe_id: bool,
    exchange_kind: Option<&str>,
    has_combine: bool,
) -> bool {
    has_recipe_id || exchange_kind == Some("luxury_exchange") || has_combine
}

pub fn same_target(a_self_id: f64, a_slot: f64, b_self_id: f64, b_slot: f64) -> bool {
    if !(a_self_id > 0.0) || a_self_id != b_self_id {
        return false;
    }
    !(a_slot > 0.0 && b_slot > 0.0) || a_slot == b_slot
}

#[derive(Debug, Clone)]
pub struct PlanNodeMeta {
    pub self_id: f64,
    pub slot: f64,
    pub has_recipe_id: bool,
    pub exchange_kind: Option<String>,
    pub has_combine: bool,
    pub strategy: String,
    pub status: String,
    pub reason: String,
    pub held_inputs: Option<Vec<(String, f64)>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UniqueKeptNode {
    pub orig_index: usize,
    pub merged_held: Option<Vec<(String, f64)>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UniqueCraftResult {
    pub changed: bool,
    pub kept: Vec<UniqueKeptNode>,
}

pub fn unique_craft_projects(nodes_in: &[PlanNodeMeta], had_cycle: bool) -> UniqueCraftResult {
    let mut kept_indices: Vec<usize> = Vec::with_capacity(nodes_in.len());
    let mut merged_held: Vec<Option<Vec<(String, f64)>>> = Vec::with_capacity(nodes_in.len());
    let mut identities: HashMap<(u64, u64), usize> = HashMap::new();
    let mut changed = had_cycle;

    for (orig_idx, row) in nodes_in.iter().enumerate() {
        let is_project = has_input_project(
            row.has_recipe_id,
            row.exchange_kind.as_deref(),
            row.has_combine,
        );
        let craft = is_project
            && (matches!(row.strategy.as_str(), "craft" | "luxury_exchange")
                || (row.status == "deferred" && row.reason == "wish_focus"));
        let key = if craft && row.self_id > 0.0 && row.slot > 0.0 {
            Some((f64_key(row.self_id), f64_key(row.slot)))
        } else {
            None
        };

        if let Some(k) = key {
            if let Some(&kept_pos) = identities.get(&k) {
                changed = true;
                if let Some(ref extra_held) = row.held_inputs {
                    let target_held = merged_held[kept_pos].get_or_insert_with(|| {
                        nodes_in[kept_indices[kept_pos]]
                            .held_inputs
                            .clone()
                            .unwrap_or_default()
                    });
                    for (item_key, amt) in extra_held {
                        let new_amt = if amt.is_nan() {
                            f64::NAN
                        } else if *amt == 0.0 {
                            0.0
                        } else {
                            *amt
                        };
                        if let Some(existing) = target_held.iter_mut().find(|(ik, _)| ik == item_key)
                        {
                            let cur = if existing.1.is_nan() {
                                f64::NAN
                            } else if existing.1 == 0.0 {
                                0.0
                            } else {
                                existing.1
                            };
                            existing.1 = js_max(cur, new_amt);
                        } else {
                            target_held.push((item_key.clone(), js_max(0.0, new_amt)));
                        }
                    }
                }
                continue;
            }
            identities.insert(k, kept_indices.len());
        }
        kept_indices.push(orig_idx);
        merged_held.push(None);
    }

    let kept = kept_indices
        .into_iter()
        .zip(merged_held)
        .map(|(orig_index, merged_held)| UniqueKeptNode {
            orig_index,
            merged_held,
        })
        .collect();

    UniqueCraftResult { changed, kept }
}

pub fn without_retained_target(
    nodes: &[(f64, f64)],
    target_self_id: f64,
    target_slot: f64,
) -> Vec<usize> {
    nodes
        .iter()
        .enumerate()
        .filter(|&(_, &(sid, slot))| !same_target(sid, slot, target_self_id, target_slot))
        .map(|(i, _)| i)
        .collect()
}

#[derive(Debug, Clone)]
pub struct ResumeStoredStageInput {
    pub has_network: bool,
    pub activity_is_null: bool,
    pub has_activity: bool,
    pub root_key_starts_with_stock: bool,
    pub activity_weapon_bridge: bool,
    pub has_focus_key: bool,
    pub focus_target: f64,
    pub usable_self_id: f64,
    pub focus_slot: f64,
    pub usable_slot: f64,
    pub has_focus_wish: bool,
    pub focus_wish_funded: bool,
    pub focus_cost: f64,
    pub awaiting_incoming: bool,
    pub executable: bool,
    pub stage_kind: Option<String>,
}

pub fn should_resume_stored_stage(input: &ResumeStoredStageInput) -> bool {
    if !input.has_network {
        return false;
    }
    if input.activity_is_null {
        return true;
    }
    if !input.has_activity
        || input.root_key_starts_with_stock
        || input.activity_weapon_bridge
    {
        return false;
    }
    if !input.has_focus_key {
        return false;
    }
    if !(input.focus_target > 0.0) || input.usable_self_id != input.focus_target {
        return false;
    }
    if input.focus_slot > 0.0
        && input.usable_slot > 0.0
        && input.usable_slot != input.focus_slot
    {
        return false;
    }
    let funded = if input.has_focus_wish {
        input.focus_wish_funded
    } else {
        !(input.focus_cost > 0.0)
    };
    if !funded {
        return false;
    }
    if !input.awaiting_incoming || input.executable {
        return false;
    }
    match input.stage_kind.as_deref() {
        Some(kind) => RESUMABLE_STAGE_KINDS.contains(&kind),
        None => false,
    }
}

#[derive(Debug, Clone)]
pub struct DeferredWishInput {
    pub prev_status: String,
    pub prev_reason: String,
    pub has_held_inputs: bool,
    pub has_state: bool,
    pub has_clan_goal_id: bool,
    pub plan_target_self_id: f64,
    pub plan_target_truthy: bool,
    pub preparing_gear_target: f64,
    pub has_preparing_gear_inputs: bool,
    pub preparing_at: f64,
    pub timestamp: f64,
    pub has_recipe_id: bool,
    pub exchange_kind: Option<String>,
    pub has_combine: bool,
    pub prev_has_recovery_targets: bool,
    pub replan_has_recovery_targets: bool,
    pub prev_has_leveling_recovery: bool,
    pub replan_has_leveling_recovery: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeferredWishDecision {
    pub has_production_inputs: bool,
    pub should_refresh_held: bool,
    pub should_pool_warehouse: bool,
    pub keep_recovery_targets: bool,
    pub delete_leveling_recovery: bool,
}

pub fn deferred_wish_decision(input: &DeferredWishInput) -> DeferredWishDecision {
    let paused_inputs = input.prev_status == "deferred"
        && input.prev_reason == "wish_focus"
        && input.has_held_inputs;
    let can_collect =
        input.has_state && !input.has_clan_goal_id && input.plan_target_truthy;
    let has_production_inputs = can_collect
        && input.preparing_gear_target == input.plan_target_self_id
        && input.has_preparing_gear_inputs
        && (input.preparing_at + GEAR_PREP_HOLD_MS) > input.timestamp;
    let should_refresh_held = can_collect && (!paused_inputs || has_production_inputs);
    let should_pool_warehouse = should_refresh_held
        && has_input_project(
            input.has_recipe_id,
            input.exchange_kind.as_deref(),
            input.has_combine,
        );
    DeferredWishDecision {
        has_production_inputs,
        should_refresh_held,
        should_pool_warehouse,
        keep_recovery_targets: input.prev_has_recovery_targets || input.replan_has_recovery_targets,
        delete_leveling_recovery: input.prev_has_leveling_recovery
            && !input.replan_has_leveling_recovery,
    }
}

#[inline]
fn rank_index_i32(rank: &str) -> i32 {
    RANK_ORDER
        .iter()
        .position(|&r| r == rank)
        .map(|i| i as i32)
        .unwrap_or(-1)
}

pub fn bridge_prep_eligible(
    next_weapon_bridge: bool,
    next_status: &str,
    retained_has_target_id: bool,
    retained_reason: &str,
    prev_reason: &str,
    retained_is_clan_owned: bool,
    target_rank: &str,
    bridge_rank: &str,
) -> bool {
    if !next_weapon_bridge || !matches!(next_status, "active" | "deferred") {
        return false;
    }
    if !retained_has_target_id
        || retained_reason == "cancelled"
        || prev_reason == "cancelled"
        || retained_is_clan_owned
    {
        return false;
    }
    let tr = rank_index_i32(target_rank);
    let br = rank_index_i32(bridge_rank);
    tr >= 2 && tr > br
}

pub fn market_prep_eligible(
    next_strategy: &str,
    next_status: &str,
    retained_has_input_project: bool,
    retained_reason: &str,
    prev_reason: &str,
    retained_is_clan_owned: bool,
    retained_self_id: f64,
    retained_slot: f64,
    next_self_id: f64,
    next_slot: f64,
) -> bool {
    next_strategy == "market"
        && next_status == "active"
        && retained_has_input_project
        && retained_reason != "cancelled"
        && prev_reason != "cancelled"
        && !retained_is_clan_owned
        && same_target(retained_self_id, retained_slot, next_self_id, next_slot)
}

#[derive(Debug, Clone)]
pub struct RetainedPrepInput {
    pub has_next: bool,
    pub next_status: String,
    pub next_has_input_preparation: bool,
    pub prev_self_id: f64,
    pub prev_slot: f64,
    pub next_self_id: f64,
    pub next_slot: f64,
    pub retained_has_input_project: bool,
    pub retained_is_clan_owned: bool,
    pub retained_self_id: f64,
    pub retained_slot: f64,
    pub retained_target_truthy: bool,
    pub retained_reason: String,
    pub prev_reason: String,
    pub retained_fulfilled: bool,
    pub retained_strategy: String,
    pub retained_status: String,
}

pub fn retained_prep_mode(input: &RetainedPrepInput) -> &'static str {
    if !input.has_next {
        return "passthrough";
    }
    if matches!(input.next_status.as_str(), "complete" | "blocked") {
        return "merge_terminal";
    }
    if !matches!(
        input.next_status.as_str(),
        "active" | "deferred" | "component_ready" | "ready_to_craft"
    ) {
        return "passthrough";
    }
    if input.next_has_input_preparation {
        return "dedup_next";
    }
    if same_target(
        input.prev_self_id,
        input.prev_slot,
        input.next_self_id,
        input.next_slot,
    ) {
        return "reuse_older";
    }
    let eligible_strategy = matches!(
        input.retained_strategy.as_str(),
        "craft" | "luxury_exchange" | "market"
    ) || (input.retained_status == "deferred" && input.retained_reason == "wish_focus");
    if input.retained_has_input_project
        && !input.retained_is_clan_owned
        && !same_target(
            input.retained_self_id,
            input.retained_slot,
            input.next_self_id,
            input.next_slot,
        )
        && input.retained_target_truthy
        && input.retained_reason != "cancelled"
        && input.prev_reason != "cancelled"
        && !input.retained_fulfilled
        && eligible_strategy
    {
        return "wrap_retained";
    }
    "passthrough"
}

pub fn fnv1a32(text: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for unit in text.encode_utf16() {
        hash = (hash ^ (unit as u32)).wrapping_mul(0x0100_0193);
    }
    hash
}

#[derive(Debug, Clone)]
pub struct PlanKeyInput {
    pub level: String,
    pub class_id: String,
    pub mut_bag_rows: Vec<String>,
    pub materials: Vec<(String, f64, f64)>,
    pub wish_target_id: String,
    pub chosen_funded: String,
    pub activity_key: String,
    pub prev_status: String,
    pub prev_failures: String,
    pub prev_target_self_id: String,
    pub party_request_status: String,
    pub clan_order_revision: String,
    pub replan_context_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanKeyOutput {
    pub key: String,
    pub plan_key: u32,
}

fn format_js_number(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n.is_infinite() {
        return if n.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if n == 0.0 {
        return "0".to_string();
    }
    // Whole numbers in JS format without `.0`
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        format!("{}", n as i64)
    } else {
        format!("{}", n)
    }
}

pub fn compute_plan_key(mut input: PlanKeyInput) -> PlanKeyOutput {
    input
        .mut_bag_rows
        .sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let bag = input.mut_bag_rows.join(",");
    let materials = input
        .materials
        .iter()
        .map(|(self_id, req_amount, inv_amount)| {
            let safe_inv = if inv_amount.is_nan() || *inv_amount == 0.0 {
                0.0
            } else {
                *inv_amount
            };
            let min_amt = js_min(*req_amount, safe_inv);
            format!("{}:{}", self_id, format_js_number(min_amt))
        })
        .collect::<Vec<_>>()
        .join(",");
    let key = [
        input.level.as_str(),
        input.class_id.as_str(),
        bag.as_str(),
        materials.as_str(),
        input.wish_target_id.as_str(),
        input.chosen_funded.as_str(),
        input.activity_key.as_str(),
        input.prev_status.as_str(),
        input.prev_failures.as_str(),
        input.prev_target_self_id.as_str(),
        input.party_request_status.as_str(),
        input.clan_order_revision.as_str(),
        input.replan_context_json.as_str(),
    ]
    .join("|");
    let plan_key = fnv1a32(&key);
    PlanKeyOutput { key, plan_key }
}

#[derive(Debug, Clone)]
pub struct SelectEvalPhaseInput {
    pub has_weapon_bridge: bool,
    pub clan_goal_locked: bool,
    pub has_finished_offer: bool,
    pub has_availability_source: bool,
    pub avail_spot_id: String,
    pub prev_next_spot_id: String,
    pub avail_npc_id: f64,
    pub prev_next_npc_id: f64,
    pub prev_status: String,
    pub prev_strategy: String,
    pub has_party: bool,
    pub prev_has_next: bool,
    pub route_current: bool,
    pub has_failure: bool,
    pub party_request_status: String,
    pub party_request_plan_key: f64,
    pub plan_key: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectEvalPhaseOutput {
    pub availability_route_changed: bool,
    pub availability_mode: &'static str,
    pub reusable_base: bool,
    pub need_market_check_for_reusable: bool,
}

pub fn select_eval_phase(input: &SelectEvalPhaseInput) -> SelectEvalPhaseOutput {
    let availability_route_changed = input.has_availability_source
        && (input.avail_spot_id != input.prev_next_spot_id
            || input.avail_npc_id != input.prev_next_npc_id);

    let availability_mode = if input.has_weapon_bridge {
        "bridge"
    } else if input.has_finished_offer {
        "finished_offer"
    } else if input.prev_status == "blocked" && !input.clan_goal_locked {
        "blocked_replacement"
    } else if availability_route_changed {
        "retarget"
    } else if input.prev_status == "active"
        && matches!(input.prev_strategy.as_str(), "direct_drop" | "craft")
        && !input.clan_goal_locked
    {
        "active_replacement"
    } else {
        "none"
    };

    let reusable_base = !input.has_weapon_bridge
        && !input.has_party
        && input.prev_has_next
        && input.has_availability_source
        && input.route_current
        && !input.has_failure
        && input.party_request_status == "open"
        && input.party_request_plan_key == (input.plan_key as f64)
        && !(input.prev_strategy == "craft" && input.has_finished_offer);

    let need_market_check_for_reusable = reusable_base && input.prev_strategy != "craft";

    SelectEvalPhaseOutput {
        availability_route_changed,
        availability_mode,
        reusable_base,
        need_market_check_for_reusable,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinalizeRouteDecision {
    pub can_finalize_locked_route: bool,
    pub allow_clan_goal_replan: bool,
    pub preserve_previous_plan: bool,
}

pub fn finalize_route_decision(
    has_weapon_bridge: bool,
    clan_goal_locked: bool,
    availability_route_changed: bool,
    reusable_party_request: bool,
) -> FinalizeRouteDecision {
    let can_finalize_locked_route = clan_goal_locked && availability_route_changed;
    let allow_clan_goal_replan = has_weapon_bridge || can_finalize_locked_route;
    let preserve_previous_plan =
        !has_weapon_bridge && (reusable_party_request || (clan_goal_locked && !can_finalize_locked_route));
    FinalizeRouteDecision {
        can_finalize_locked_route,
        allow_clan_goal_replan,
        preserve_previous_plan,
    }
}

// ===========================================================================
// Part 3: HealingPotionStock (`bot_healing_potion_*`)
// ===========================================================================

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PotionSpec {
    pub self_id: i32,
    pub name: &'static str,
    pub heal: f64,
    pub hot: bool,
    pub effect: Option<&'static str>,
}

pub const POTIONS: [PotionSpec; 5] = [
    PotionSpec {
        self_id: 1060,
        name: "Lesser Healing Potion",
        heal: 112.0,
        hot: true,
        effect: Some("lesser_healing_potion"),
    },
    PotionSpec {
        self_id: 727,
        name: "Healing Potion",
        heal: 336.0,
        hot: true,
        effect: Some("healing_potion"),
    },
    PotionSpec {
        self_id: 1061,
        name: "Healing Potion",
        heal: 336.0,
        hot: true,
        effect: Some("healing_potion"),
    },
    PotionSpec {
        self_id: 1539,
        name: "Greater Healing Potion",
        heal: 700.0,
        hot: true,
        effect: Some("greater_healing_potion"),
    },
    PotionSpec {
        self_id: 1540,
        name: "Quick Healing Potion",
        heal: 435.0,
        hot: false,
        effect: None,
    },
];

// HoT potions sorted by `heal` descending, preserving JS stable sort order:
// Greater (1539, 700), Healing (727, 336), Healing (1061, 336), Lesser (1060, 112).
const HOT_STRONGEST_FIRST: [usize; 4] = [3, 1, 2, 0];
const QUICK_POTION_INDEX: usize = 4;

pub const MELEE_USE_HP_RATIO: f64 = 0.35;
pub const RANGED_USE_HP_RATIO: f64 = 0.25;
pub const QUICK_USE_HP_RATIO: f64 = 0.12;
pub const DESIRED_HP_RATIO: f64 = 0.65;
pub const HOT_TICKS: u32 = 7;
pub const HOT_TICK_MS: f64 = 2000.0;
pub const HOT_MS: f64 = (HOT_TICKS as f64) * HOT_TICK_MS;

#[inline]
pub fn use_threshold(role: &str, should_rest_for_mana: bool) -> f64 {
    let is_ranged = role == "archer" || role == "mage";
    if is_ranged || role == "healer" || should_rest_for_mana {
        RANGED_USE_HP_RATIO
    } else {
        MELEE_USE_HP_RATIO
    }
}

#[inline]
pub fn purchase_potion_self_id(level: f64) -> i32 {
    let lv = if level.is_nan() || level == 0.0 {
        1.0
    } else {
        level
    };
    if lv <= 19.0 {
        1060
    } else {
        1061
    }
}

#[inline]
pub fn potion_index_by_self_id(self_id: i32) -> Option<usize> {
    POTIONS.iter().position(|p| p.self_id == self_id)
}

pub fn kept_amounts(
    purchase_self_id: i32,
    target_amount: f64,
    held_by_potion: [f64; 5],
    include_emergency: bool,
) -> Vec<(i32, f64)> {
    let minimum_heal = potion_index_by_self_id(purchase_self_id)
        .map(|idx| POTIONS[idx].heal)
        .unwrap_or(0.0);
    let mut left = sanitize_nonneg(target_amount);
    let mut out = Vec::new();
    for idx in HOT_STRONGEST_FIRST {
        let potion = POTIONS[idx];
        if potion.heal < minimum_heal {
            break;
        }
        if !(left > 0.0) {
            break;
        }
        let held = sanitize_nonneg(held_by_potion[idx]);
        let amount = js_min(left, held);
        if amount > 0.0 {
            out.push((potion.self_id, amount));
        }
        left -= amount;
    }
    if include_emergency {
        let held = sanitize_nonneg(held_by_potion[QUICK_POTION_INDEX]);
        if held > 0.0 {
            out.push((POTIONS[QUICK_POTION_INDEX].self_id, held));
        }
    }
    out
}

pub fn local_npc_cheapest_price(offers: &[(bool, f64)]) -> f64 {
    let mut price = 0.0;
    for &(available, offer_price) in offers {
        if !available || !(offer_price > 0.0) {
            continue;
        }
        if price == 0.0 || offer_price < price {
            price = offer_price;
        }
    }
    price
}

#[derive(Debug, Clone, PartialEq)]
pub struct RestockPlanOut {
    pub target_amount: f64,
    pub current_amount: f64,
    pub stock_amount: f64,
    pub amount: f64,
    pub unit_price: f64,
    pub cost: f64,
    pub adena: f64,
    pub reserve: f64,
    pub needed: bool,
    pub affordable: bool,
}

pub fn compute_restock_plan(
    target_amount: f64,
    current_amount: f64,
    stock_amount: f64,
    adena: f64,
    unit_price: f64,
    reserve: f64,
    allowance: f64,
) -> RestockPlanOut {
    let target_amount = sanitize_nonneg(target_amount);
    let current_amount = sanitize_nonneg(current_amount);
    let stock_amount = sanitize_nonneg(stock_amount);
    let adena = sanitize_nonneg(adena);
    let unit_price = sanitize_nonneg(unit_price);
    let reserve = sanitize_nonneg(reserve);

    let desired = js_max(0.0, target_amount - stock_amount);
    let affordable_units = if unit_price > 0.0 {
        (allowance / unit_price).floor()
    } else {
        0.0
    };
    let amount = js_min(desired, affordable_units);
    let cost = amount * unit_price;
    RestockPlanOut {
        target_amount,
        current_amount,
        stock_amount,
        amount,
        unit_price,
        cost,
        adena,
        reserve,
        needed: desired > 0.0,
        affordable: amount > 0.0,
    }
}

pub fn select_potion_index(
    held_by_potion: [f64; 5],
    hp: f64,
    max_hp: f64,
    role: &str,
    should_rest_for_mana: bool,
    danger_moment: bool,
    pvp: bool,
    active_hot: bool,
) -> Option<usize> {
    let raw_max = if !max_hp.is_nan() && max_hp != 0.0 {
        max_hp
    } else if !hp.is_nan() && hp != 0.0 {
        hp
    } else {
        1.0
    };
    let safe_max_hp = js_max(1.0, raw_max);
    let raw_hp = if !hp.is_nan() && hp != 0.0 { hp } else { 0.0 };
    let safe_hp = js_max(0.0, raw_hp);
    let hp_ratio = safe_hp / safe_max_hp;

    let gate = if pvp {
        DESIRED_HP_RATIO
    } else {
        use_threshold(role, should_rest_for_mana)
    };
    if !danger_moment && hp_ratio > gate {
        return None;
    }

    let quick_gate = if pvp { 0.25 } else { QUICK_USE_HP_RATIO };
    let mut available: Vec<usize> = Vec::with_capacity(5);
    for (idx, potion) in POTIONS.iter().enumerate() {
        if !(held_by_potion[idx] > 0.0) {
            continue;
        }
        if potion.self_id == 1540 && hp_ratio > quick_gate {
            continue;
        }
        if active_hot && potion.hot {
            continue;
        }
        available.push(idx);
    }

    if available.is_empty() {
        return None;
    }

    if hp_ratio <= quick_gate && available.contains(&QUICK_POTION_INDEX) {
        return Some(QUICK_POTION_INDEX);
    }

    let required = js_max(1.0, safe_max_hp * DESIRED_HP_RATIO - safe_hp);
    let mut gradual: Vec<usize> = available
        .iter()
        .copied()
        .filter(|&idx| POTIONS[idx].hot)
        .collect();
    gradual.sort_by(|&a, &b| f64_cmp_asc(POTIONS[a].heal, POTIONS[b].heal));

    if let Some(&picked) = gradual.iter().find(|&&idx| POTIONS[idx].heal >= required) {
        return Some(picked);
    }
    if let Some(&last) = gradual.last() {
        return Some(last);
    }
    available.sort_by(|&a, &b| f64_cmp_desc(POTIONS[a].heal, POTIONS[b].heal));
    available.first().copied()
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColdHotTick {
    pub heal: f64,
    pub remaining: u32,
    pub interval_ms: f64,
    pub next_at: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColdEffectOut {
    pub immediate_heal: f64,
    pub hot: Option<ColdHotTick>,
}

pub fn cold_effect_for(potion_idx: usize, used_at: f64) -> Option<ColdEffectOut> {
    let potion = POTIONS.get(potion_idx)?;
    if !potion.hot {
        return Some(ColdEffectOut {
            immediate_heal: potion.heal,
            hot: None,
        });
    }
    let ts = if used_at.is_nan() || used_at == 0.0 {
        0.0
    } else {
        used_at
    };
    Some(ColdEffectOut {
        immediate_heal: 0.0,
        hot: Some(ColdHotTick {
            heal: potion.heal / (HOT_TICKS as f64),
            remaining: HOT_TICKS,
            interval_ms: HOT_TICK_MS,
            next_at: ts + HOT_TICK_MS,
        }),
    })
}

// ===========================================================================
// Unit tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    struct MockPolicy;

    impl EquipPolicy for MockPolicy {
        fn armor_style_for(&self, role: &str, _class_id: Option<i64>) -> &'static str {
            match role {
                "mage" | "healer" | "buffer" => "robe",
                "archer" | "dagger" => "light",
                _ => "heavy",
            }
        }
        fn allows_two_handed_weapon(&self, kind: &str, role: &str, _class_id: Option<i64>) -> bool {
            !(role == "tank" && kind == "Weapon.Bow")
        }
        fn uses_shield(&self, role: &str, _class_id: Option<i64>) -> bool {
            !matches!(role, "mage" | "archer")
        }
        fn is_weapon_slot(&self, slot: i32) -> bool {
            slot == SLOT_WEAPON || slot == SLOT_DUAL
        }
        fn equipment_slot_key(&self, slot: i32) -> String {
            if slot == SLOT_WEAPON || slot == SLOT_DUAL {
                "weapon".to_string()
            } else {
                format!("slot:{slot}")
            }
        }
        fn equipment_replacement_conflict(&self, slot: i32, worn_slot: i32) -> bool {
            (slot == SLOT_DUAL && worn_slot == SLOT_SHIELD)
                || (slot == SLOT_SHIELD && worn_slot == SLOT_DUAL)
        }
        fn is_suitable_weapon(
            &self,
            kind: &str,
            _name: &str,
            _p_atk: f64,
            _m_atk: f64,
            role: &str,
            _class_id: Option<i64>,
        ) -> bool {
            match role {
                "mage" => kind == "Weapon.Blunt",
                "archer" => kind == "Weapon.Bow",
                _ => kind == "Weapon.Sword" || kind == "Weapon.Dual",
            }
        }
        fn score_weapon(&self, p_atk: f64, m_atk: f64, role: &str, _class_id: Option<i64>) -> f64 {
            if role == "mage" {
                m_atk
            } else {
                p_atk
            }
        }
        fn stopgap_weapon_index(
            &self,
            candidates: &[StopgapCandidate],
            _role: &str,
            _class_id: Option<i64>,
        ) -> Option<usize> {
            candidates
                .iter()
                .enumerate()
                .filter(|(_, c)| c.price > 0.0)
                .max_by(|(_, a), (_, b)| f64_cmp_asc(a.p_atk, b.p_atk))
                .map(|(i, _)| i)
        }
        fn has_complete_armor_set(&self, item_self_ids: &[f64]) -> bool {
            item_self_ids.contains(&1101.0)
                && item_self_ids.contains(&1104.0)
                && item_self_ids.contains(&44.0)
        }
        fn score_armor(&self, items: &[ArmorCandidate], _role: &str, _class_id: Option<i64>) -> f64 {
            let base: f64 = items.iter().map(|i| i.p_def).sum();
            let ids: Vec<f64> = items.iter().map(|i| i.id).collect();
            if self.has_complete_armor_set(&ids) {
                base + 100.0
            } else {
                base
            }
        }
        fn optimize_armor(
            &self,
            baseline: &[ArmorCandidate],
            available: &[ArmorCandidate],
            role: &str,
            class_id: Option<i64>,
        ) -> Vec<(bool, usize)> {
            let set_picks: Vec<(bool, usize)> = [1101.0, 1104.0, 44.0]
                .iter()
                .filter_map(|req| available.iter().position(|a| a.id == *req).map(|i| (true, i)))
                .collect();
            let set_rows: Vec<ArmorCandidate> =
                set_picks.iter().map(|&(_, i)| available[i].clone()).collect();
            if set_picks.len() == 3
                && self.score_armor(&set_rows, role, class_id)
                    > self.score_armor(baseline, role, class_id)
            {
                set_picks
            } else {
                (0..baseline.len()).map(|i| (false, i)).collect()
            }
        }
    }

    fn mk_item(id: f64, self_id: f64, kind: &str, slot: i32) -> EquipItem {
        EquipItem {
            id,
            self_id,
            name: format!("item_{id}"),
            kind: kind.to_string(),
            rank: "none".to_string(),
            slot,
            p_atk: 0.0,
            m_atk: 0.0,
            p_def: 0.0,
            m_def: 0.0,
            bonus_mp: 0.0,
            price: Some(100.0),
            wearable: true,
            equipped: false,
            is_weapon: kind.starts_with("Weapon."),
            is_armor: kind.starts_with("Armor."),
            reserved_exchange: false,
        }
    }

    #[test]
    fn grade_and_rank_rules_match_c4_levels() {
        assert_eq!(grade_for_level(1.0), "none");
        assert_eq!(grade_for_level(19.0), "none");
        assert_eq!(grade_for_level(20.0), "d");
        assert_eq!(grade_for_level(40.0), "c");
        assert_eq!(grade_for_level(52.0), "b");
        assert_eq!(grade_for_level(61.0), "a");
        assert_eq!(grade_for_level(76.0), "s");
        assert!(rank_allowed("d", 20.0));
        assert!(!rank_allowed("c", 20.0));
        assert!(!rank_allowed("unknown", 80.0));
    }

    #[test]
    fn torso_layout_protects_full_body_and_prefers_stronger_split() {
        let mut full = mk_item(1.0, 1.0, "Armor.Chain", SLOT_FULL_ARMOR);
        full.p_def = 100.0;
        full.equipped = true;
        let mut chest = mk_item(2.0, 2.0, "Armor.Chain", SLOT_CHEST);
        chest.p_def = 80.0;
        let mut pants = mk_item(3.0, 3.0, "Armor.Chain", SLOT_PANTS);
        pants.p_def = 70.0;

        // Lone chest must not unequip full-body armor.
        let ctx_lone = EquipContext {
            role: "tank".to_string(),
            class_id: Some(5),
            armor_class_id: Some(5),
            level: 50.0,
            has_backpack: true,
            items: vec![full.clone(), chest.clone()],
            equipped_weapon: None,
            paperdoll_slots: vec![(SLOT_CHEST, 0), (SLOT_FULL_ARMOR, 0)],
            extra_items: vec![],
        };
        assert!(find_best_upgrades(&MockPolicy, &ctx_lone).is_empty());

        // Complete stronger split replaces weaker full-body armor.
        let ctx_split = EquipContext {
            items: vec![full, chest, pants],
            ..ctx_lone
        };
        let picks = find_best_upgrades(&MockPolicy, &ctx_split);
        assert_eq!(picks.len(), 2);
        assert_eq!(picks[0].index, 1);
        assert_eq!(picks[0].slot, SLOT_CHEST);
        assert_eq!(picks[1].index, 2);
        assert_eq!(picks[1].slot, SLOT_PANTS);

        let cand = safe_candidate(&MockPolicy, &ctx_split, 2.0);
        assert_eq!(cand.reason, Some("requires_equipment_optimization"));
        assert!(list_safe_loadouts(&MockPolicy, &ctx_split).is_empty());
    }

    #[test]
    fn paired_slots_and_two_hand_shield_conflict_and_stopgap() {
        let mut e_old = mk_item(10.0, 10.0, "Armor.Jewel", SLOT_EARRING_RIGHT);
        e_old.m_def = 5.0;
        e_old.equipped = true;
        let mut e_new1 = mk_item(11.0, 11.0, "Armor.Jewel", SLOT_EARRING_RIGHT);
        e_new1.m_def = 20.0;
        let mut e_new2 = mk_item(12.0, 12.0, "Armor.Jewel", SLOT_EARRING_RIGHT);
        e_new2.m_def = 15.0;

        let mut dual = mk_item(20.0, 20.0, "Weapon.Dual", SLOT_DUAL);
        dual.p_atk = 50.0;
        let mut shield = mk_item(21.0, 21.0, "Armor.Shield", SLOT_SHIELD);
        shield.p_def = 40.0;

        let ctx = EquipContext {
            role: "dps".to_string(),
            class_id: Some(2),
            armor_class_id: Some(2),
            level: 30.0,
            has_backpack: true,
            items: vec![e_old, e_new1, e_new2, dual, shield],
            equipped_weapon: None,
            paperdoll_slots: vec![(SLOT_EARRING_RIGHT, 0)],
            extra_items: vec![],
        };
        let picks = find_best_upgrades(&MockPolicy, &ctx);
        // Should pick dual (slot 14), NOT shield (conflict!), e_new1 into empty left earring (2), e_new2 into right earring (1).
        assert!(!picks.iter().any(|p| p.slot == SLOT_SHIELD));
        assert!(picks.iter().any(|p| p.index == 3 && p.slot == SLOT_DUAL));
        assert!(picks.iter().any(|p| p.index == 1 && p.slot == SLOT_EARRING_LEFT));
        assert!(picks.iter().any(|p| p.index == 2 && p.slot == SLOT_EARRING_RIGHT));

        // Stopgap weapon when no suitable weapon exists
        let mut dagger = mk_item(30.0, 30.0, "Weapon.Knife", SLOT_WEAPON);
        dagger.p_atk = 12.0;
        let ctx_stopgap = EquipContext {
            role: "archer".to_string(),
            class_id: Some(9),
            armor_class_id: Some(9),
            level: 10.0,
            has_backpack: true,
            items: vec![dagger],
            equipped_weapon: None,
            paperdoll_slots: vec![],
            extra_items: vec![],
        };
        let stopgap = find_best_upgrades(&MockPolicy, &ctx_stopgap);
        assert_eq!(stopgap.len(), 1);
        assert!(stopgap[0].stopgap);
    }

    #[test]
    fn complete_armor_set_retention_blocks_single_piece_upgrade() {
        let mut tunic = mk_item(100.0, 1101.0, "Armor.Fabric", SLOT_CHEST);
        tunic.p_def = 20.0;
        tunic.equipped = true;
        let mut pants = mk_item(101.0, 1104.0, "Armor.Fabric", SLOT_PANTS);
        pants.p_def = 15.0;
        pants.equipped = true;
        let mut helm = mk_item(102.0, 44.0, "Armor.Wear", SLOT_HEAD);
        helm.p_def = 10.0;
        helm.equipped = true;
        let mut better_helm = mk_item(110.0, 45.0, "Armor.Wear", SLOT_HEAD);
        better_helm.p_def = 18.0;

        let ctx = EquipContext {
            role: "healer".to_string(),
            class_id: Some(15),
            armor_class_id: Some(15),
            level: 19.0,
            has_backpack: true,
            items: vec![tunic, pants, helm, better_helm],
            equipped_weapon: None,
            paperdoll_slots: vec![(SLOT_CHEST, 0), (SLOT_PANTS, 1), (SLOT_HEAD, 2)],
            extra_items: vec![],
        };
        assert!(find_best_upgrades(&MockPolicy, &ctx).is_empty());
        assert_eq!(
            safe_candidate(&MockPolicy, &ctx, 110.0).reason,
            Some("not_an_upgrade")
        );
    }

    #[test]
    fn gear_plan_unique_craft_projects_and_fnv1a() {
        let n0 = PlanNodeMeta {
            self_id: 76.0,
            slot: 7.0,
            has_recipe_id: true,
            exchange_kind: None,
            has_combine: false,
            strategy: "craft".to_string(),
            status: "active".to_string(),
            reason: String::new(),
            held_inputs: Some(vec![("1458".to_string(), 5.0), ("1865".to_string(), 2.0)]),
        };
        let n1 = PlanNodeMeta {
            self_id: 76.0,
            slot: 7.0,
            has_recipe_id: true,
            exchange_kind: None,
            has_combine: false,
            strategy: "craft".to_string(),
            status: "deferred".to_string(),
            reason: "wish_focus".to_string(),
            held_inputs: Some(vec![("1458".to_string(), 12.0), ("1866".to_string(), 3.0)]),
        };
        let res = unique_craft_projects(&[n0, n1], false);
        assert!(res.changed);
        assert_eq!(res.kept.len(), 1);
        assert_eq!(res.kept[0].orig_index, 0);
        assert_eq!(
            res.kept[0].merged_held.as_ref().unwrap(),
            &vec![
                ("1458".to_string(), 12.0),
                ("1865".to_string(), 2.0),
                ("1866".to_string(), 3.0)
            ]
        );

        assert_eq!(fnv1a32(""), 0x811c_9dc5);
        assert_eq!(fnv1a32("hello"), 0x4f9f_2cab);
    }

    #[test]
    fn healing_potion_selection_stock_and_cold_effect() {
        assert_eq!(use_threshold("dps", false), 0.35);
        assert_eq!(use_threshold("archer", false), 0.25);
        assert_eq!(use_threshold("healer", false), 0.25);
        assert_eq!(use_threshold("dps", true), 0.25);

        assert_eq!(purchase_potion_self_id(19.0), 1060);
        assert_eq!(purchase_potion_self_id(20.0), 1061);

        // Above melee threshold -> None
        assert_eq!(
            select_potion_index([2.0, 0.0, 0.0, 0.0, 0.0], 36.0, 100.0, "dps", false, false, false, false),
            None
        );
        // At melee threshold -> 1060 (idx 0)
        assert_eq!(
            select_potion_index([2.0, 0.0, 0.0, 0.0, 0.0], 35.0, 100.0, "dps", false, false, false, false),
            Some(0)
        );
        // Critical HP with Quick Healing Potion (idx 4) -> 1540
        assert_eq!(
            select_potion_index([0.0, 0.0, 1.0, 0.0, 1.0], 10.0, 100.0, "dps", false, false, false, false),
            Some(4)
        );
        // Large missing HP pool picks smallest sufficient HoT (1539, idx 3)
        assert_eq!(
            select_potion_index([1.0, 0.0, 1.0, 1.0, 0.0], 300.0, 2000.0, "tank", false, false, false, false),
            Some(3)
        );

        // Stock amounts with Infinity target keeps stronger/equal HoT + emergency
        let kept = kept_amounts(1061, f64::INFINITY, [5.0, 2.0, 3.0, 1.0, 4.0], true);
        assert_eq!(kept, vec![(1539, 1.0), (727, 2.0), (1061, 3.0), (1540, 4.0)]);

        // Cold effect 7-tick curve
        let eff = cold_effect_for(0, 1000.0).unwrap();
        assert_eq!(eff.immediate_heal, 0.0);
        assert_eq!(
            eff.hot.unwrap(),
            ColdHotTick {
                heal: 16.0,
                remaining: 7,
                interval_ms: 2000.0,
                next_at: 3000.0,
            }
        );

        let plan = compute_restock_plan(8.0, 2.0, 2.0, 10000.0, 330.0, 1000.0, 5000.0);
        assert_eq!(plan.amount, 6.0);
        assert_eq!(plan.cost, 1980.0);
        assert!(plan.needed && plan.affordable);
    }
}
