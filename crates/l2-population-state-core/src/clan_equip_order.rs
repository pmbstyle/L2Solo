//! Pure-safe domain kernels for `ClanEquipmentService` and `ClanOrderService`.
//! Zero external dependencies, zero `napi` dependencies, zero unsafe code.

use std::collections::{HashMap, HashSet};

use crate::{f64_cmp_asc, f64_cmp_desc, finite_or, js_max, num_or};

const MAX_SAFE_INT: f64 = 9_007_199_254_740_991.0;

#[inline]
fn f64_key(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

#[inline]
fn is_safe_integer(v: f64) -> bool {
    v.is_finite() && v.fract() == 0.0 && v.abs() <= MAX_SAFE_INT
}

// ===========================================================================
// ClanEquipmentService kernels
// ===========================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct PlanningMemberInput {
    pub index: u32,
    pub id: f64,
    pub is_cold: bool,
    pub has_party: bool,
}

/// Filters cold members eligible for equipment planning, sorts by ID ascending,
/// and rotates around `previous_member_id` according to `previous_fulfilled`.
pub fn planning_member_order(
    members: &[PlanningMemberInput],
    previous_member_id: f64,
    previous_fulfilled: bool,
) -> Vec<u32> {
    let prev_id = finite_or(previous_member_id, 0.0);
    let mut eligible: Vec<&PlanningMemberInput> = members
        .iter()
        .filter(|m| m.is_cold && (!m.has_party || finite_or(m.id, 0.0) == prev_id))
        .collect();
    eligible.sort_by(|a, b| f64_cmp_asc(finite_or(a.id, 0.0), finite_or(b.id, 0.0)));

    let prev_idx = eligible
        .iter()
        .position(|m| finite_or(m.id, 0.0) == prev_id);
    let Some(idx) = prev_idx else {
        return eligible.into_iter().map(|m| m.index).collect();
    };

    let mut out = Vec::with_capacity(eligible.len());
    if !previous_fulfilled {
        out.push(eligible[idx].index);
        for (i, m) in eligible.iter().enumerate() {
            if i != idx {
                out.push(m.index);
            }
        }
    } else {
        for m in &eligible[idx + 1..] {
            out.push(m.index);
        }
        for m in &eligible[..=idx] {
            out.push(m.index);
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct EquipmentRosterInput {
    pub beneficiary_id: f64,
    pub previous_beneficiary_id: f64,
    pub min_members: usize,
    pub max_members: usize,
    pub requires_spoiler: bool,
    pub eligible_ids: Vec<f64>,
    pub spoiler_ids: Vec<f64>,
    pub retained_ids: Vec<f64>,
    pub operation_selected_ids: Vec<f64>,
    pub free_spoiler_id: f64,
}

/// Resolves the non-raid clan equipment party roster: preserves a valid retained
/// roster for the same beneficiary or promotes beneficiary + required spoiler.
pub fn equipment_roster(input: &EquipmentRosterInput) -> Vec<f64> {
    let beneficiary_id = finite_or(input.beneficiary_id, 0.0);
    let prev_beneficiary_id = finite_or(input.previous_beneficiary_id, 0.0);
    let min_members = input.min_members.max(2);
    let max_members = input.max_members.clamp(2, 9);

    let mut eligible_set = HashSet::new();
    for &id in &input.eligible_ids {
        let v = finite_or(id, 0.0);
        if v != 0.0 {
            eligible_set.insert(f64_key(v));
        }
    }

    let mut spoiler_set = HashSet::new();
    for &id in &input.spoiler_ids {
        let v = finite_or(id, 0.0);
        if v != 0.0 {
            spoiler_set.insert(f64_key(v));
        }
    }

    let retained: Vec<f64> = input
        .retained_ids
        .iter()
        .copied()
        .map(|v| finite_or(v, 0.0))
        .filter(|v| *v != 0.0 && eligible_set.contains(&f64_key(*v)))
        .collect();
    let retained_has_spoiler = retained
        .iter()
        .any(|id| spoiler_set.contains(&f64_key(*id)));

    if beneficiary_id != 0.0
        && beneficiary_id == prev_beneficiary_id
        && retained.len() >= min_members
        && (!input.requires_spoiler || retained_has_spoiler)
    {
        return retained;
    }

    let mut selected: Vec<f64> = input
        .operation_selected_ids
        .iter()
        .copied()
        .map(|v| finite_or(v, 0.0))
        .collect();

    if beneficiary_id != 0.0
        && eligible_set.contains(&f64_key(beneficiary_id))
        && !selected
            .iter()
            .any(|id| f64_key(*id) == f64_key(beneficiary_id))
    {
        if selected.len() >= max_members {
            selected.pop();
        }
        selected.insert(0, beneficiary_id);
    }

    if input.requires_spoiler
        && !selected
            .iter()
            .any(|id| spoiler_set.contains(&f64_key(*id)))
    {
        let spoiler_id = finite_or(input.free_spoiler_id, 0.0);
        if spoiler_id != 0.0 {
            if selected.len() >= max_members {
                selected.pop();
            }
            selected.push(spoiler_id);
        }
    }

    if input.requires_spoiler
        && !selected
            .iter()
            .any(|id| spoiler_set.contains(&f64_key(*id)))
    {
        return Vec::new();
    }

    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(selected.len());
    for id in selected {
        if id != 0.0 && seen.insert(f64_key(id)) {
            out.push(id);
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct PartyObjectiveInput {
    pub plan_status: String,
    pub goal_plan_kind: String,
    pub plan_strategy: String,
    pub next_spot_id: String,
    pub next_npc_id: f64,
    pub next_item_id: f64,
    pub next_kind: String,
    pub next_source_kind: String,
    pub next_raid_boss: bool,
    pub next_raid_boss_template_id: f64,
    pub target_self_id: f64,
    pub target_name: String,
    pub assigned_count: u32,
    pub full_roster_len: Option<u32>,
    pub raid_min_members: u32,
    pub config_min_members: u32,
    pub beneficiary_id: f64,
    pub clan_id: f64,
    pub goal_key: String,
    pub priority: String,
    pub now_ms: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PartyObjectiveOutput {
    pub status: String,
    pub priority: String,
    pub objective_key: String,
    pub reason: String,
    pub party_need_reason: String,
    pub strategy: String,
    pub source_kind: String,
    pub reward_kind: String,
    pub raid_boss: bool,
    pub shared_encounter: bool,
    pub raid_boss_template_id: Option<f64>,
    pub spot_id: String,
    pub npc_id: Option<f64>,
    pub item_id: Option<f64>,
    pub target_id: Option<f64>,
    pub beneficiary_id: f64,
    pub target_name: Option<String>,
    pub clan_id: Option<f64>,
    pub clan_goal_key: Option<String>,
    pub party_preference: String,
    pub clan_operation: String,
    pub max_party_size: u32,
    pub min_party_size: u32,
    pub level_range: u32,
    pub requested_at: f64,
    pub review_at: f64,
    pub attempts: f64,
    pub last_matched_at: Option<f64>,
}

/// Builds the clan party objective for an equipment goal, returning `None` when
/// the plan has no farm/craft route requiring a party.
pub fn clan_party_objective(input: &PartyObjectiveInput) -> Option<PartyObjectiveOutput> {
    if matches!(
        input.plan_status.as_str(),
        "ready_to_craft" | "component_ready"
    ) || !matches!(input.goal_plan_kind.as_str(), "farm" | "craft")
        || input.next_spot_id.is_empty()
    {
        return None;
    }

    let strategy = if input.plan_strategy.is_empty() {
        "direct_drop".to_string()
    } else {
        input.plan_strategy.clone()
    };
    let target_self_id = finite_or(input.target_self_id, 0.0);
    let target_item_id = num_or(finite_or(input.next_item_id, 0.0), target_self_id);
    let npc_id = finite_or(input.next_npc_id, 0.0);
    let objective_key = if npc_id > 0.0 {
        format!("{}:{}:{}", strategy, input.next_spot_id, npc_id)
    } else {
        format!(
            "{}:{}:{}:{}",
            strategy, input.next_spot_id, npc_id, target_item_id
        )
    };

    let roster_size = input.assigned_count.max(1);
    let max_party_size = roster_size.clamp(2, 9);
    let raid = input.next_source_kind == "raid" || input.next_raid_boss;
    let min_party_size = if let Some(full_len) = input.full_roster_len {
        full_len
    } else if raid {
        2.max(max_party_size.min(input.raid_min_members))
    } else {
        2.max(max_party_size.min(input.config_min_members))
    };

    let next_kind = if input.next_kind.is_empty() {
        "drop".to_string()
    } else {
        input.next_kind.clone()
    };
    let source_kind = if raid {
        "raid".to_string()
    } else {
        next_kind.clone()
    };

    let raid_template = if raid {
        let tpl = num_or(finite_or(input.next_raid_boss_template_id, 0.0), npc_id);
        if tpl != 0.0 { Some(tpl) } else { None }
    } else {
        None
    };

    let clan_id_val = finite_or(input.clan_id, 0.0);
    Some(PartyObjectiveOutput {
        status: "open".to_string(),
        priority: input.priority.clone(),
        objective_key,
        reason: "clan_equipment".to_string(),
        party_need_reason: "clan_equipment".to_string(),
        strategy,
        source_kind,
        reward_kind: next_kind,
        raid_boss: raid,
        shared_encounter: raid,
        raid_boss_template_id: raid_template,
        spot_id: input.next_spot_id.clone(),
        npc_id: if npc_id != 0.0 { Some(npc_id) } else { None },
        item_id: if target_item_id != 0.0 {
            Some(target_item_id)
        } else {
            None
        },
        target_id: if target_self_id != 0.0 {
            Some(target_self_id)
        } else {
            None
        },
        beneficiary_id: finite_or(input.beneficiary_id, 0.0),
        target_name: if input.target_name.is_empty() {
            None
        } else {
            Some(input.target_name.clone())
        },
        clan_id: if clan_id_val != 0.0 {
            Some(clan_id_val)
        } else {
            None
        },
        clan_goal_key: if input.goal_key.is_empty() {
            None
        } else {
            Some(input.goal_key.clone())
        },
        party_preference: "clan_first".to_string(),
        clan_operation: "equipment".to_string(),
        max_party_size: input.full_roster_len.unwrap_or(max_party_size),
        min_party_size,
        level_range: 99,
        requested_at: input.now_ms,
        review_at: input.now_ms + 300_000.0,
        attempts: 0.0,
        last_matched_at: None,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct StateObjectiveCheck {
    pub state_cpo_goal_key: String,
    pub state_cpo_obj_key: String,
    pub state_cpo_status: String,
    pub state_cpo_min_party_size: f64,
    pub state_cpo_max_party_size: f64,
    pub state_cpo_roster_identity_json: String,
    pub state_req_status: String,
    pub state_req_priority: String,
    pub state_req_min_party_size: f64,
    pub state_req_max_party_size: f64,
    pub state_req_roster_identity_json: String,
    pub obj_goal_key: String,
    pub obj_obj_key: String,
    pub obj_status: String,
    pub obj_priority: String,
    pub obj_min_party_size: f64,
    pub obj_max_party_size: f64,
    pub obj_roster_identity_json: String,
}

#[inline]
fn same_roster_req(
    min_a: f64,
    max_a: f64,
    id_a: &str,
    min_b: f64,
    max_b: f64,
    id_b: &str,
) -> bool {
    finite_or(min_a, 0.0) == finite_or(min_b, 0.0)
        && finite_or(max_a, 0.0) == finite_or(max_b, 0.0)
        && id_a == id_b
}

/// Checks whether a member state already holds the identical open clan party
/// objective and matching party request.
pub fn state_has_same_clan_objective(c: &StateObjectiveCheck) -> bool {
    c.state_cpo_goal_key == c.obj_goal_key
        && c.state_cpo_obj_key == c.obj_obj_key
        && same_roster_req(
            c.state_cpo_min_party_size,
            c.state_cpo_max_party_size,
            &c.state_cpo_roster_identity_json,
            c.obj_min_party_size,
            c.obj_max_party_size,
            &c.obj_roster_identity_json,
        )
        && same_roster_req(
            c.state_req_min_party_size,
            c.state_req_max_party_size,
            &c.state_req_roster_identity_json,
            c.obj_min_party_size,
            c.obj_max_party_size,
            &c.obj_roster_identity_json,
        )
        && c.state_req_status == c.obj_status
        && c.state_cpo_status == "open"
        && c.state_req_priority == c.obj_priority
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExpectedPartyObjective {
    pub spot_id: String,
    pub objective_key: String,
    pub npc_id: f64,
    pub min_party_size: f64,
    pub max_party_size: f64,
    pub roster_identity_json: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PartyConflictCandidate {
    pub index: u32,
    pub started_raid: bool,
    pub member_ids: Vec<f64>,
    pub spot_id: String,
    pub objective_key: String,
    pub npc_id: f64,
    pub goal_key: String,
    pub min_party_size: f64,
    pub max_party_size: f64,
    pub roster_identity_json: String,
}

/// Selects candidate party indices that conflict with `roster_ids`, `goal_key`,
/// and optional `expected` route/roster requirements.
pub fn conflicting_party_indices(
    roster_ids: &[f64],
    goal_key: &str,
    expected: Option<&ExpectedPartyObjective>,
    candidates: &[PartyConflictCandidate],
) -> Vec<u32> {
    let mut roster = HashSet::new();
    for &id in roster_ids {
        let v = finite_or(id, 0.0);
        if v != 0.0 {
            roster.insert(f64_key(v));
        }
    }
    if roster.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for party in candidates {
        if party.started_raid {
            continue;
        }
        let members: Vec<f64> = party
            .member_ids
            .iter()
            .copied()
            .map(|v| finite_or(v, 0.0))
            .filter(|v| *v != 0.0)
            .collect();
        if !members.iter().any(|id| roster.contains(&f64_key(*id))) {
            continue;
        }
        let same_route = match expected {
            Some(exp) => {
                party.spot_id == exp.spot_id
                    && party.objective_key == exp.objective_key
                    && finite_or(party.npc_id, 0.0) == finite_or(exp.npc_id, 0.0)
                    && same_roster_req(
                        party.min_party_size,
                        party.max_party_size,
                        &party.roster_identity_json,
                        exp.min_party_size,
                        exp.max_party_size,
                        &exp.roster_identity_json,
                    )
            }
            None => false,
        };
        if party.goal_key != goal_key
            || !same_route
            || members.iter().any(|id| !roster.contains(&f64_key(*id)))
        {
            out.push(party.index);
        }
    }
    out
}

// ===========================================================================
// ClanOrderService kernels
// ===========================================================================

/// Deduplicates and sorts ascending all positive safe integer IDs.
pub fn order_unique_ids(values: &[f64]) -> Vec<f64> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for &v in values {
        if is_safe_integer(v) && v > 0.0 && seen.insert(f64_key(v)) {
            out.push(v);
        }
    }
    out.sort_by(|a, b| f64_cmp_asc(*a, *b));
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct MarketMemberInput {
    pub index: u32,
    pub character_id: f64,
    pub is_cold: bool,
    pub adena: f64,
}

/// Filters cold clan members allowed for an order and ranks richest first
/// (tie-breaking by `character_id` ascending).
pub fn order_market_member_indices(
    members: &[MarketMemberInput],
    allowed_ids: Option<&[f64]>,
) -> Vec<u32> {
    let allowed: Option<HashSet<u64>> = allowed_ids.filter(|s| !s.is_empty()).map(|ids| {
        ids.iter()
            .copied()
            .map(f64_key)
            .collect::<HashSet<u64>>()
    });

    let mut filtered: Vec<&MarketMemberInput> = members
        .iter()
        .filter(|m| {
            let cid = finite_or(m.character_id, 0.0);
            m.is_cold
                && cid > 0.0
                && allowed
                    .as_ref()
                    .map_or(true, |set| set.contains(&f64_key(cid)))
        })
        .collect();

    filtered.sort_by(|a, b| {
        f64_cmp_desc(finite_or(a.adena, 0.0), finite_or(b.adena, 0.0))
            .then_with(|| f64_cmp_asc(finite_or(a.character_id, 0.0), finite_or(b.character_id, 0.0)))
    });
    filtered.into_iter().map(|m| m.index).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct OfferBudgetOutput {
    pub budget: f64,
    pub remaining_budget: f64,
}

/// Computes effective per-unit market budget cap and remaining order budget.
pub fn order_offer_budget(
    order_max_unit_price: f64,
    order_budget: f64,
    order_spent: f64,
) -> OfferBudgetOutput {
    let max_unit = finite_or(order_max_unit_price, 0.0);
    let total_budget = finite_or(order_budget, 0.0);
    let spent = finite_or(order_spent, 0.0);
    let remaining_budget = if total_budget > 0.0 {
        (total_budget - spent).max(0.0)
    } else {
        f64::INFINITY
    };
    let unit_budget = if max_unit > 0.0 {
        max_unit
    } else {
        remaining_budget
    };
    let lhs = if unit_budget == 0.0 {
        f64::INFINITY
    } else {
        unit_budget
    };
    let budget = lhs.min(remaining_budget);
    OfferBudgetOutput {
        budget,
        remaining_budget,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderCreateInput {
    pub has_item: bool,
    pub item_id: f64,
    pub item_name: String,
    pub item_price: f64,
    pub amount_raw: f64,
    pub strategy: String,
    pub has_craft_recipe: bool,
    pub available_member_ids: Vec<f64>,
    pub payload_member_ids: Vec<f64>,
    pub max_unit_price_raw: f64,
    pub budget_raw: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderCreateResult {
    pub ok: bool,
    pub code: Option<String>,
    pub item_id: f64,
    pub item_name: String,
    pub amount: f64,
    pub strategy: String,
    pub max_unit_price: f64,
    pub budget: f64,
    pub member_ids: Vec<f64>,
}

fn create_err(code: &str) -> OrderCreateResult {
    OrderCreateResult {
        ok: false,
        code: Some(code.to_string()),
        item_id: 0.0,
        item_name: String::new(),
        amount: 0.0,
        strategy: String::new(),
        max_unit_price: 0.0,
        budget: 0.0,
        member_ids: Vec::new(),
    }
}

/// Validates and normalizes `ClanOrderService.create` payload parameters.
pub fn validate_order_create(input: &OrderCreateInput) -> OrderCreateResult {
    if !input.has_item || !(input.item_id > 0.0) || input.item_id == 57.0 {
        return create_err("invalid_clan_order_item");
    }
    let amount = finite_or(input.amount_raw, 0.0).floor();
    if amount <= 0.0 || amount > 1_000_000.0 {
        return create_err("invalid_clan_order_amount");
    }
    if !matches!(input.strategy.as_str(), "auto" | "farm" | "market" | "craft") {
        return create_err("invalid_clan_order_strategy");
    }
    if input.strategy == "craft" && !input.has_craft_recipe {
        return create_err("clan_craft_recipe_unavailable");
    }
    let available: HashSet<u64> = order_unique_ids(&input.available_member_ids)
        .into_iter()
        .map(f64_key)
        .collect();
    let member_ids = order_unique_ids(&input.payload_member_ids);
    if member_ids
        .iter()
        .any(|id| !available.contains(&f64_key(*id)))
    {
        return create_err("invalid_clan_order_members");
    }
    let base_price = finite_or(input.item_price, 0.0).max(1.0);
    let max_unit_price = finite_or(input.max_unit_price_raw, base_price * 2.0)
        .floor()
        .min(MAX_SAFE_INT)
        .max(1.0);
    let budget = finite_or(input.budget_raw, 0.0)
        .floor()
        .min(MAX_SAFE_INT)
        .max(0.0);

    OrderCreateResult {
        ok: true,
        code: None,
        item_id: input.item_id,
        item_name: input.item_name.clone(),
        amount,
        strategy: input.strategy.clone(),
        max_unit_price,
        budget,
        member_ids,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderSettingsInput {
    pub item_id: f64,
    pub amount: f64,
    pub strategy: String,
    pub max_unit_price: f64,
    pub budget: f64,
    pub member_ids: Vec<f64>,
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderEditInput {
    pub order_revision: f64,
    pub order_item_id: f64,
    pub order_amount: f64,
    pub order_strategy: String,
    pub order_max_unit_price: f64,
    pub order_budget: f64,
    pub order_spent: f64,
    pub order_member_ids: Vec<f64>,
    pub order_paused: bool,
    pub item_price: f64,
    pub payload_revision: f64,
    pub expected_settings: Option<OrderSettingsInput>,
    pub payload_item_id: Option<f64>,
    pub payload_amount: f64,
    pub payload_strategy: String,
    pub has_craft_recipe: bool,
    pub payload_max_unit_price_is_null: bool,
    pub payload_max_unit_price: f64,
    pub payload_budget: f64,
    pub has_payload_member_ids: bool,
    pub payload_member_ids_valid_array: bool,
    pub payload_member_ids: Vec<f64>,
    pub available_member_ids: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderEditResult {
    pub ok: bool,
    pub code: Option<String>,
    pub amount: f64,
    pub strategy: String,
    pub max_unit_price: f64,
    pub budget: f64,
    pub member_ids: Vec<f64>,
}

fn edit_err(code: &str) -> OrderEditResult {
    OrderEditResult {
        ok: false,
        code: Some(code.to_string()),
        amount: 0.0,
        strategy: String::new(),
        max_unit_price: 0.0,
        budget: 0.0,
        member_ids: Vec::new(),
    }
}

/// Validates and normalizes `ClanOrderService.edit` payload against the active
/// order and optional `expected_settings`.
pub fn validate_order_edit(input: &OrderEditInput) -> OrderEditResult {
    let settings_match = match &input.expected_settings {
        Some(exp) => {
            finite_or(exp.item_id, 0.0) == finite_or(input.order_item_id, 0.0)
                && finite_or(exp.amount, 0.0) == finite_or(input.order_amount, 0.0)
                && exp.strategy == input.order_strategy
                && finite_or(exp.max_unit_price, 0.0) == finite_or(input.order_max_unit_price, 0.0)
                && finite_or(exp.budget, 0.0) == finite_or(input.order_budget, 0.0)
                && order_unique_ids(&exp.member_ids) == order_unique_ids(&input.order_member_ids)
                && exp.paused == input.order_paused
        }
        None => false,
    };

    if !is_safe_integer(input.payload_revision)
        || (input.payload_revision != finite_or(input.order_revision, 0.0) && !settings_match)
    {
        return edit_err("clan_order_revision_conflict");
    }

    if let Some(pid) = input.payload_item_id {
        if pid != finite_or(input.order_item_id, 0.0) {
            return edit_err("invalid_clan_order_edit");
        }
    }

    let amount = input.payload_amount;
    if !is_safe_integer(amount) || amount < 1.0 || amount > 1_000_000.0 {
        return edit_err("invalid_clan_order_amount");
    }
    if !matches!(
        input.payload_strategy.as_str(),
        "auto" | "farm" | "market" | "craft"
    ) {
        return edit_err("invalid_clan_order_strategy");
    }
    if input.payload_strategy == "craft" && !input.has_craft_recipe {
        return edit_err("clan_craft_recipe_unavailable");
    }

    let max_unit_price = if input.payload_max_unit_price_is_null {
        (finite_or(input.item_price, 0.0) * 2.0).max(1.0)
    } else {
        input.payload_max_unit_price
    };
    let budget = input.payload_budget;
    if !is_safe_integer(max_unit_price)
        || max_unit_price < 1.0
        || !is_safe_integer(budget)
        || budget < 0.0
    {
        return edit_err("invalid_clan_order_price");
    }
    if budget > 0.0 && budget < finite_or(input.order_spent, 0.0) {
        return edit_err("clan_order_budget_below_spent");
    }
    if input.has_payload_member_ids && !input.payload_member_ids_valid_array {
        return edit_err("invalid_clan_order_members");
    }

    let available = order_unique_ids(&input.available_member_ids);
    let avail_set: HashSet<u64> = available.iter().copied().map(f64_key).collect();
    let member_ids = if input.has_payload_member_ids {
        order_unique_ids(&input.payload_member_ids)
    } else if !input.order_member_ids.is_empty() {
        order_unique_ids(&input.order_member_ids)
    } else {
        available
    };

    if member_ids.is_empty()
        || member_ids
            .iter()
            .any(|id| !avail_set.contains(&f64_key(*id)))
    {
        return edit_err("invalid_clan_order_members");
    }

    OrderEditResult {
        ok: true,
        code: None,
        amount,
        strategy: input.payload_strategy.clone(),
        max_unit_price,
        budget,
        member_ids,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryEntryInput {
    pub character_id: f64,
    pub character_name: String,
    pub amount: f64,
    pub created_at: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryCandidateInput {
    pub character_id: f64,
    pub name: String,
    pub role: String,
    pub level: f64,
    pub phase: String,
    pub party_id: String,
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryContextInput {
    pub is_equipment: bool,
    pub order_amount: f64,
    pub warehouse_amount: f64,
    pub deliveries: Vec<DeliveryEntryInput>,
    pub candidates: Vec<DeliveryCandidateInput>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryRecipientOutput {
    pub member_id: Option<f64>,
    pub member_name: String,
    pub role: String,
    pub level: Option<f64>,
    pub amount: f64,
    pub delivered_at: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryNextRecipient {
    pub member_id: Option<f64>,
    pub member_name: String,
    pub role: String,
    pub level: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryContextOutput {
    pub kind: String,
    pub status: String,
    pub warehouse_amount: f64,
    pub delivered_amount: f64,
    pub recipients: Vec<DeliveryRecipientOutput>,
    pub next_recipient: Option<DeliveryNextRecipient>,
}

/// Aggregates delivery progress, scores equipment beneficiaries, and derives
/// the order delivery state (`clan_warehouse` vs `best_upgrade`).
pub fn order_delivery_summary(input: &DeliveryContextInput) -> DeliveryContextOutput {
    let order_amount = finite_or(input.order_amount, 0.0);
    let warehouse_amount = finite_or(input.warehouse_amount, 0.0);
    if !input.is_equipment {
        return DeliveryContextOutput {
            kind: "clan_warehouse".to_string(),
            status: if warehouse_amount >= order_amount {
                "delivered"
            } else {
                "collecting"
            }
            .to_string(),
            warehouse_amount,
            delivered_amount: order_amount.min(warehouse_amount),
            recipients: Vec::new(),
            next_recipient: None,
        };
    }

    let delivered_raw: f64 = input
        .deliveries
        .iter()
        .map(|d| finite_or(d.amount, 0.0).max(0.0))
        .sum();

    let mut scored: Vec<&DeliveryCandidateInput> = input
        .candidates
        .iter()
        .filter(|c| c.score.is_finite())
        .collect();
    scored.sort_by(|a, b| {
        f64_cmp_desc(a.score, b.score)
            .then_with(|| f64_cmp_asc(finite_or(a.character_id, 0.0), finite_or(b.character_id, 0.0)))
    });
    let next = scored.first().copied();

    let by_id: HashMap<u64, &DeliveryCandidateInput> = input
        .candidates
        .iter()
        .map(|c| (f64_key(finite_or(c.character_id, 0.0)), c))
        .collect();

    let recipients: Vec<DeliveryRecipientOutput> = input
        .deliveries
        .iter()
        .map(|entry| {
            let cid = finite_or(entry.character_id, 0.0);
            let created_at = finite_or(entry.created_at, 0.0);
            let delivered_at = if created_at != 0.0 {
                Some(created_at)
            } else {
                None
            };
            let amount = finite_or(entry.amount, 0.0).max(0.0);
            if let Some(state) = by_id.get(&f64_key(cid)) {
                let scid = finite_or(state.character_id, 0.0);
                DeliveryRecipientOutput {
                    member_id: if scid != 0.0 { Some(scid) } else { None },
                    member_name: if state.name.is_empty() {
                        "Clan member".to_string()
                    } else {
                        state.name.clone()
                    },
                    role: if state.role.is_empty() {
                        "member".to_string()
                    } else {
                        state.role.clone()
                    },
                    level: Some(finite_or(state.level, 1.0).max(1.0)),
                    amount,
                    delivered_at,
                }
            } else {
                DeliveryRecipientOutput {
                    member_id: Some(cid),
                    member_name: if entry.character_name.is_empty() {
                        "Clan member".to_string()
                    } else {
                        entry.character_name.clone()
                    },
                    role: "member".to_string(),
                    level: None,
                    amount,
                    delivered_at,
                }
            }
        })
        .collect();

    let next_recipient = next.map(|state| {
        let scid = finite_or(state.character_id, 0.0);
        DeliveryNextRecipient {
            member_id: if scid != 0.0 { Some(scid) } else { None },
            member_name: if state.name.is_empty() {
                "Clan member".to_string()
            } else {
                state.name.clone()
            },
            role: if state.role.is_empty() {
                "member".to_string()
            } else {
                state.role.clone()
            },
            level: finite_or(state.level, 1.0).max(1.0),
        }
    });

    let remaining = (order_amount - delivered_raw).max(0.0);
    let busy = next.map_or(false, |c| c.phase != "cold" || !c.party_id.is_empty());
    let status = if remaining <= 0.0 {
        "delivered"
    } else if next_recipient.is_none() {
        "blocked"
    } else if warehouse_amount > 0.0 && busy {
        "waiting_member"
    } else if warehouse_amount > 0.0 {
        "ready"
    } else {
        "collecting"
    };

    DeliveryContextOutput {
        kind: "best_upgrade".to_string(),
        status: status.to_string(),
        warehouse_amount,
        delivered_amount: order_amount.min(delivered_raw),
        recipients,
        next_recipient,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderSourceInput {
    pub npc_id: f64,
    pub npc_name: String,
    pub spot_id: Option<String>,
    pub npc_level: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderPlanInput {
    pub order_amount: f64,
    pub progress: f64,
    pub strategy: String,
    pub avoid_plan: String,
    pub order_max_unit_price: f64,
    pub order_budget: f64,
    pub order_spent: f64,
    pub offer_explicit_null: bool,
    pub offer_price: Option<f64>,
    pub source_explicit_null: bool,
    pub sources: Vec<OrderSourceInput>,
    pub selected_levels: Vec<f64>,
    pub fallback_level: f64,
    pub now_ms: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderPlanOutput {
    pub kind: String,
    pub reason_code: String,
    pub selected_at: f64,
    pub max_unit_price: Option<f64>,
    pub budget: Option<f64>,
    pub source_id: Option<f64>,
    pub source_name: Option<String>,
    pub source_spot_id: Option<String>,
    pub source_level: Option<f64>,
}

/// Resolves the acquisition plan (`warehouse` / `market` / `farm` / `prepare`)
/// for a player-managed clan order.
pub fn order_plan_for(input: &OrderPlanInput) -> OrderPlanOutput {
    let order_amount = finite_or(input.order_amount, 0.0);
    let progress = finite_or(input.progress, 0.0);
    let remaining = (order_amount - progress).max(0.0);
    if remaining <= 0.0 {
        return OrderPlanOutput {
            kind: "warehouse".to_string(),
            reason_code: "goal_completed".to_string(),
            selected_at: input.now_ms,
            max_unit_price: None,
            budget: None,
            source_id: None,
            source_name: None,
            source_spot_id: None,
            source_level: None,
        };
    }

    let requested = match input.strategy.as_str() {
        "auto" | "farm" | "market" | "craft" => input.strategy.as_str(),
        _ => "auto",
    };

    let max_unit_price = finite_or(input.order_max_unit_price, 0.0);
    let total_budget = finite_or(input.order_budget, 0.0);
    let budget_caps = order_offer_budget(max_unit_price, total_budget, input.order_spent);
    let offer_ok = requested != "farm"
        && input.avoid_plan != "market"
        && !input.offer_explicit_null
        && budget_caps.budget > 0.0
        && input.offer_price.map_or(false, |raw_price| {
            let price = finite_or(raw_price, 0.0);
            !(max_unit_price > 0.0 && price > max_unit_price)
                && !(total_budget > 0.0 && price > budget_caps.remaining_budget)
        });

    if requested == "market" || (requested == "auto" && offer_ok) {
        return OrderPlanOutput {
            kind: "market".to_string(),
            reason_code: if offer_ok {
                "market_offer_available"
            } else {
                "market_demand_open"
            }
            .to_string(),
            selected_at: input.now_ms,
            max_unit_price: Some(max_unit_price),
            budget: Some(total_budget),
            source_id: None,
            source_name: None,
            source_spot_id: None,
            source_level: None,
        };
    }

    if requested != "market" && !input.source_explicit_null && !input.sources.is_empty() {
        let max_lvl = if input.selected_levels.is_empty() {
            finite_or(input.fallback_level, 1.0)
        } else {
            input
                .selected_levels
                .iter()
                .copied()
                .map(|l| finite_or(l, 0.0))
                .fold(f64::NEG_INFINITY, js_max)
        };
        let ceiling = max_lvl.max(1.0) + 5.0;
        let chosen = input
            .sources
            .iter()
            .find(|s| finite_or(s.npc_level, 0.0) <= ceiling)
            .unwrap_or(&input.sources[0]);
        let npc_id = finite_or(chosen.npc_id, 0.0);
        let source_name = if chosen.npc_name.is_empty() {
            format!("NPC {}", npc_id)
        } else {
            chosen.npc_name.clone()
        };
        return OrderPlanOutput {
            kind: "farm".to_string(),
            reason_code: "farm_source_selected".to_string(),
            selected_at: input.now_ms,
            max_unit_price: None,
            budget: None,
            source_id: Some(npc_id),
            source_name: Some(source_name),
            source_spot_id: chosen.spot_id.clone(),
            source_level: Some(finite_or(chosen.npc_level, 0.0)),
        };
    }

    OrderPlanOutput {
        kind: "prepare".to_string(),
        reason_code: if requested == "market" {
            "market_offer_unavailable"
        } else {
            "item_source_unavailable"
        }
        .to_string(),
        selected_at: input.now_ms,
        max_unit_price: None,
        budget: None,
        source_id: None,
        source_name: None,
        source_spot_id: None,
        source_level: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planning_member_order_rotates_and_preserves_unfulfilled() {
        let members = vec![
            PlanningMemberInput { index: 0, id: 30.0, is_cold: true, has_party: false },
            PlanningMemberInput { index: 1, id: 10.0, is_cold: true, has_party: false },
            PlanningMemberInput { index: 2, id: 20.0, is_cold: true, has_party: true },
            PlanningMemberInput { index: 3, id: 40.0, is_cold: false, has_party: false },
        ];
        // Negative control: member 20 has a party so excluded unless prev_id == 20.
        assert_eq!(planning_member_order(&members, 0.0, false), vec![1, 0]);
        // Positive control: prev_id == 20 unfulfilled puts 20 first, then sorted others.
        assert_eq!(planning_member_order(&members, 20.0, false), vec![2, 1, 0]);
        // Fulfilled rotates 20 to the end.
        assert_eq!(planning_member_order(&members, 20.0, true), vec![0, 1, 2]);
    }

    #[test]
    fn equipment_roster_retains_or_promotes_beneficiary_and_spoiler() {
        let retained = equipment_roster(&EquipmentRosterInput {
            beneficiary_id: 10.0,
            previous_beneficiary_id: 10.0,
            min_members: 2,
            max_members: 5,
            requires_spoiler: true,
            eligible_ids: vec![10.0, 20.0, 30.0],
            spoiler_ids: vec![20.0],
            retained_ids: vec![10.0, 20.0],
            operation_selected_ids: vec![30.0],
            free_spoiler_id: 0.0,
        });
        assert_eq!(retained, vec![10.0, 20.0]);

        // Negative control: requires_spoiler with no spoiler returns empty.
        let empty = equipment_roster(&EquipmentRosterInput {
            beneficiary_id: 10.0,
            previous_beneficiary_id: 99.0,
            min_members: 2,
            max_members: 2,
            requires_spoiler: true,
            eligible_ids: vec![10.0, 30.0],
            spoiler_ids: vec![],
            retained_ids: vec![],
            operation_selected_ids: vec![30.0],
            free_spoiler_id: 0.0,
        });
        assert!(empty.is_empty());

        // Positive control: promotes beneficiary & appends free spoiler, clamping max_members.
        let promoted = equipment_roster(&EquipmentRosterInput {
            beneficiary_id: 10.0,
            previous_beneficiary_id: 99.0,
            min_members: 2,
            max_members: 2,
            requires_spoiler: true,
            eligible_ids: vec![10.0, 20.0, 30.0],
            spoiler_ids: vec![20.0],
            retained_ids: vec![],
            operation_selected_ids: vec![30.0, 40.0],
            free_spoiler_id: 20.0,
        });
        assert_eq!(promoted, vec![10.0, 20.0]);
    }

    #[test]
    fn party_objective_and_conflict_matching() {
        let obj = clan_party_objective(&PartyObjectiveInput {
            plan_status: "active".into(),
            goal_plan_kind: "farm".into(),
            plan_strategy: "direct_drop".into(),
            next_spot_id: "spot_a".into(),
            next_npc_id: 123.0,
            next_item_id: 999.0,
            next_kind: "drop".into(),
            next_source_kind: "".into(),
            next_raid_boss: false,
            next_raid_boss_template_id: 0.0,
            target_self_id: 999.0,
            target_name: "Sword".into(),
            assigned_count: 5,
            full_roster_len: None,
            raid_min_members: 7,
            config_min_members: 5,
            beneficiary_id: 10.0,
            clan_id: 77.0,
            goal_key: "gk:1".into(),
            priority: "required".into(),
            now_ms: 1000.0,
        })
        .expect("farm objective must be created");
        assert_eq!(obj.objective_key, "direct_drop:spot_a:123");
        assert_eq!(obj.min_party_size, 5);
        assert_eq!(obj.max_party_size, 5);

        // Negative control: ready_to_craft returns None.
        assert!(clan_party_objective(&PartyObjectiveInput {
            plan_status: "ready_to_craft".into(),
            goal_plan_kind: "craft".into(),
            plan_strategy: "craft".into(),
            next_spot_id: "spot_a".into(),
            next_npc_id: 0.0,
            next_item_id: 0.0,
            next_kind: "".into(),
            next_source_kind: "".into(),
            next_raid_boss: false,
            next_raid_boss_template_id: 0.0,
            target_self_id: 1.0,
            target_name: "A".into(),
            assigned_count: 1,
            full_roster_len: None,
            raid_min_members: 7,
            config_min_members: 5,
            beneficiary_id: 10.0,
            clan_id: 77.0,
            goal_key: "gk:1".into(),
            priority: "required".into(),
            now_ms: 1000.0,
        })
        .is_none());

        let conflicts = conflicting_party_indices(
            &[1.0, 2.0],
            "gk:1",
            Some(&ExpectedPartyObjective {
                spot_id: "spot_a".into(),
                objective_key: "direct_drop:spot_a:123".into(),
                npc_id: 123.0,
                min_party_size: 2.0,
                max_party_size: 5.0,
                roster_identity_json: "null".into(),
            }),
            &[
                PartyConflictCandidate {
                    index: 0,
                    started_raid: false,
                    member_ids: vec![1.0, 2.0],
                    spot_id: "spot_a".into(),
                    objective_key: "direct_drop:spot_a:123".into(),
                    npc_id: 123.0,
                    goal_key: "gk:1".into(),
                    min_party_size: 2.0,
                    max_party_size: 5.0,
                    roster_identity_json: "null".into(),
                },
                PartyConflictCandidate {
                    index: 1,
                    started_raid: false,
                    member_ids: vec![1.0, 3.0],
                    spot_id: "spot_a".into(),
                    objective_key: "direct_drop:spot_a:123".into(),
                    npc_id: 123.0,
                    goal_key: "gk:1".into(),
                    min_party_size: 2.0,
                    max_party_size: 5.0,
                    roster_identity_json: "null".into(),
                },
            ],
        );
        assert_eq!(conflicts, vec![1]);
    }

    #[test]
    fn order_validation_and_signed_zero_nan_safety() {
        assert_eq!(
            order_unique_ids(&[f64::NAN, -0.0, 0.0, -5.0, 1.5, 3.0, 1.0, 3.0]),
            vec![1.0, 3.0]
        );

        let market = order_market_member_indices(
            &[
                MarketMemberInput { index: 0, character_id: 10.0, is_cold: true, adena: f64::NAN },
                MarketMemberInput { index: 1, character_id: 20.0, is_cold: true, adena: 500.0 },
                MarketMemberInput { index: 2, character_id: 5.0, is_cold: true, adena: 500.0 },
                MarketMemberInput { index: 3, character_id: 1.0, is_cold: false, adena: 9999.0 },
            ],
            None,
        );
        assert_eq!(market, vec![2, 1, 0]);

        let bad_create = validate_order_create(&OrderCreateInput {
            has_item: true,
            item_id: 57.0,
            item_name: "Adena".into(),
            item_price: 1.0,
            amount_raw: 10.0,
            strategy: "auto".into(),
            has_craft_recipe: false,
            available_member_ids: vec![1.0],
            payload_member_ids: vec![],
            max_unit_price_raw: f64::NAN,
            budget_raw: f64::NAN,
        });
        assert!(!bad_create.ok);
        assert_eq!(bad_create.code.as_deref(), Some("invalid_clan_order_item"));

        let ok_create = validate_order_create(&OrderCreateInput {
            has_item: true,
            item_id: 1419.0,
            item_name: "Blood Mark".into(),
            item_price: 100.0,
            amount_raw: 3.9,
            strategy: "auto".into(),
            has_craft_recipe: false,
            available_member_ids: vec![1.0, 2.0],
            payload_member_ids: vec![2.0],
            max_unit_price_raw: f64::NAN,
            budget_raw: f64::NAN,
        });
        assert!(ok_create.ok);
        assert_eq!(ok_create.amount, 3.0);
        assert_eq!(ok_create.max_unit_price, 200.0);
        assert_eq!(ok_create.budget, 0.0);

        let edit_conflict = validate_order_edit(&OrderEditInput {
            order_revision: 5.0,
            order_item_id: 1419.0,
            order_amount: 3.0,
            order_strategy: "auto".into(),
            order_max_unit_price: 200.0,
            order_budget: 500.0,
            order_spent: 100.0,
            order_member_ids: vec![1.0],
            order_paused: false,
            item_price: 100.0,
            payload_revision: 4.0,
            expected_settings: None,
            payload_item_id: None,
            payload_amount: 4.0,
            payload_strategy: "auto".into(),
            has_craft_recipe: false,
            payload_max_unit_price_is_null: true,
            payload_max_unit_price: 0.0,
            payload_budget: 500.0,
            has_payload_member_ids: false,
            payload_member_ids_valid_array: false,
            payload_member_ids: vec![],
            available_member_ids: vec![1.0, 2.0],
        });
        assert!(!edit_conflict.ok);
        assert_eq!(edit_conflict.code.as_deref(), Some("clan_order_revision_conflict"));

        let edit_ok = validate_order_edit(&OrderEditInput {
            order_revision: 5.0,
            order_item_id: 1419.0,
            order_amount: 3.0,
            order_strategy: "auto".into(),
            order_max_unit_price: 200.0,
            order_budget: 500.0,
            order_spent: 100.0,
            order_member_ids: vec![1.0],
            order_paused: false,
            item_price: 100.0,
            payload_revision: 4.0,
            expected_settings: Some(OrderSettingsInput {
                item_id: 1419.0,
                amount: 3.0,
                strategy: "auto".into(),
                max_unit_price: 200.0,
                budget: 500.0,
                member_ids: vec![1.0],
                paused: false,
            }),
            payload_item_id: None,
            payload_amount: 4.0,
            payload_strategy: "market".into(),
            has_craft_recipe: false,
            payload_max_unit_price_is_null: true,
            payload_max_unit_price: 0.0,
            payload_budget: 500.0,
            has_payload_member_ids: false,
            payload_member_ids_valid_array: false,
            payload_member_ids: vec![],
            available_member_ids: vec![1.0, 2.0],
        });
        assert!(edit_ok.ok);
        assert_eq!(edit_ok.max_unit_price, 200.0);
        assert_eq!(edit_ok.member_ids, vec![1.0]);
    }

    #[test]
    fn order_delivery_and_plan_selection() {
        let delivery = order_delivery_summary(&DeliveryContextInput {
            is_equipment: true,
            order_amount: 2.0,
            warehouse_amount: 1.0,
            deliveries: vec![DeliveryEntryInput {
                character_id: 10.0,
                character_name: "Alice".into(),
                amount: 1.0,
                created_at: 555.0,
            }],
            candidates: vec![
                DeliveryCandidateInput {
                    character_id: 10.0,
                    name: "Alice".into(),
                    role: "tank".into(),
                    level: 40.0,
                    phase: "cold".into(),
                    party_id: String::new(),
                    score: f64::NAN,
                },
                DeliveryCandidateInput {
                    character_id: 20.0,
                    name: "Bob".into(),
                    role: "dps".into(),
                    level: 42.0,
                    phase: "cold".into(),
                    party_id: "p1".into(),
                    score: 10.0,
                },
            ],
        });
        assert_eq!(delivery.kind, "best_upgrade");
        assert_eq!(delivery.status, "waiting_member");
        assert_eq!(delivery.delivered_amount, 1.0);
        assert_eq!(delivery.next_recipient.as_ref().unwrap().member_id, Some(20.0));

        let plan = order_plan_for(&OrderPlanInput {
            order_amount: 2.0,
            progress: 1.0,
            strategy: "auto".into(),
            avoid_plan: String::new(),
            order_max_unit_price: 100.0,
            order_budget: 500.0,
            order_spent: 450.0,
            offer_explicit_null: false,
            offer_price: Some(80.0), // exceeds remainingBudget (50)
            source_explicit_null: false,
            sources: vec![
                OrderSourceInput { npc_id: 1.0, npc_name: "HighMob".into(), spot_id: Some("s1".into()), npc_level: 80.0 },
                OrderSourceInput { npc_id: 2.0, npc_name: "OkMob".into(), spot_id: Some("s2".into()), npc_level: 44.0 },
            ],
            selected_levels: vec![40.0],
            fallback_level: 40.0,
            now_ms: 9000.0,
        });
        assert_eq!(plan.kind, "farm");
        assert_eq!(plan.source_id, Some(2.0));
    }
}
