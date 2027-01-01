//! Pure-safe Rust domain kernels for bot population planning extensions:
//! 1. `PartyProgressComparison` (`bot_party_progress_*`)
//! 2. `PartyRequestPlanner` (`bot_party_req_*`)
//! 3. `ActivationPlacement` (`bot_activation_place_*`)
//! 4. `CraftMaterialParty` (`bot_craft_party_*`)
//! 5. `InventorySummary` (`bot_inv_summary_*`)

use std::collections::{HashMap, HashSet};

#[inline]
fn f64_key(x: f64) -> u64 {
    if x.is_nan() {
        f64::NAN.to_bits()
    } else if x == 0.0 {
        0.0_f64.to_bits()
    } else {
        x.to_bits()
    }
}

#[inline]
fn positive(v: f64) -> f64 {
    if v.is_nan() || v <= 0.0 {
        0.0
    } else {
        v
    }
}

#[inline]
fn num_or_zero(v: f64) -> f64 {
    if v.is_nan() || v == 0.0 {
        0.0
    } else {
        v
    }
}

#[inline]
fn js_num_to_string(x: f64) -> String {
    if x.is_nan() {
        "NaN".to_string()
    } else if x.is_infinite() {
        if x.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        }
    } else if x == 0.0 {
        "0".to_string()
    } else if x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0 {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}

#[inline]
fn fnv1a32_str(hash: &mut u32, text: &str) {
    for unit in text.encode_utf16() {
        *hash ^= u32::from(unit);
        *hash = hash.wrapping_mul(0x0100_0193);
    }
}

// ===========================================================================
// 1. PartyProgressComparison (`bot_party_progress_*`)
// ===========================================================================

#[inline]
pub fn progress_lean(sociability: f64) -> f64 {
    1.5 - if sociability.is_finite() {
        sociability
    } else {
        0.5
    }
}

#[inline]
pub fn progress_level_hours(
    has_route: bool,
    exp: f64,
    risk_hours: f64,
    remaining: f64,
) -> Option<f64> {
    if !(remaining > 0.0) {
        return Some(0.0);
    }
    if !has_route || !(exp > 0.0) {
        return None;
    }
    Some(remaining / exp * (1.0 + positive(risk_hours)))
}

#[inline]
fn funding_delay(required_cash: f64, spendable_cash: f64, income_per_hour: f64) -> Option<f64> {
    let shortfall = positive(required_cash) - positive(spendable_cash);
    if !(shortfall > 0.0) {
        return Some(0.0);
    }
    if income_per_hour.is_finite() && income_per_hour > 0.0 && shortfall.is_finite() {
        Some(shortfall / income_per_hour)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProgressEvalRoute {
    pub exp: f64,
    pub income: f64,
    pub risk_hours: f64,
    pub travel_hours: f64,
    pub spot_id: Option<String>,
    pub buff_price: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProgressEvalInput {
    pub solo: Option<ProgressEvalRoute>,
    pub party: Option<ProgressEvalRoute>,
    pub remaining: f64,
    pub cash: Option<f64>,
    pub spendable: f64,
    pub fee: f64,
    pub reward_fee: f64,
    pub solo_item_hours: Option<f64>,
    pub party_item_hours: Option<f64>,
    pub delivery_hours: Option<f64>,
    pub assembly_hours: f64,
    pub lean: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProgressEvalOutput {
    pub accept: bool,
    pub reason: String,
    pub solo_income: Option<f64>,
    pub party_income: Option<f64>,
    pub solo_hours: Option<f64>,
    pub party_hours: Option<f64>,
    pub fee: f64,
    pub solo_spot_id: Option<String>,
    pub solo_buff_price: f64,
}

fn eval_ready(
    route: Option<&ProgressEvalRoute>,
    cash: Option<f64>,
    cash_now: f64,
    direct: Option<f64>,
) -> Option<f64> {
    let funding = cash.and_then(|c| {
        let inc = route.map_or(0.0, |r| num_or_zero(r.income));
        funding_delay(c, cash_now, inc)
    });
    let from_funding = funding.map(|f| {
        f + if f > 0.0 {
            positive(route.map_or(0.0, |r| r.travel_hours))
        } else {
            0.0
        }
    });
    let mut best: Option<f64> = None;
    for candidate in [from_funding, direct].into_iter().flatten() {
        if candidate.is_finite() && candidate >= 0.0 {
            best = Some(match best {
                None => candidate,
                Some(cur) => crate::js_min(cur, candidate),
            });
        }
    }
    best
}

pub fn progress_evaluate(input: &ProgressEvalInput) -> ProgressEvalOutput {
    let saving = input.cash.is_some()
        || input.solo_item_hours.is_some()
        || input.party_item_hours.is_some();

    let solo_piece = if saving {
        let solo_cash_now = crate::js_max(
            0.0,
            input.spendable - positive(input.solo.as_ref().map_or(0.0, |s| s.buff_price)),
        );
        eval_ready(input.solo.as_ref(), input.cash, solo_cash_now, input.solo_item_hours)
    } else {
        Some(0.0)
    };

    let mut party_piece = if saving {
        let party_cash_now = crate::js_max(0.0, input.spendable - positive(input.fee));
        eval_ready(
            input.party.as_ref(),
            input.cash,
            party_cash_now,
            input.party_item_hours,
        )
    } else {
        Some(0.0)
    };

    if saving {
        if let (Some(p), Some(cash), Some(deliv)) =
            (input.party.as_ref(), input.cash, input.delivery_hours)
        {
            if p.income > 0.0 && deliv.is_finite() && input.reward_fee > 0.0 {
                let after_fee =
                    funding_delay(cash, input.spendable + input.reward_fee, p.income).unwrap_or(0.0);
                let paid_ready = crate::js_max(deliv, after_fee) + positive(p.travel_hours);
                party_piece = Some(match party_piece {
                    None => paid_ready,
                    Some(cur) => crate::js_min(cur, paid_ready),
                });
            }
        }
    }

    let party_income = input.party.as_ref().map(|p| {
        let bonus = match input.delivery_hours {
            Some(d) if d > 0.0 => positive(input.reward_fee) / (d + positive(input.assembly_hours)),
            _ => 0.0,
        };
        p.income + bonus
    });

    let capped = !(input.remaining > 0.0) && !saving;
    let sum = if capped {
        crate::js_max(
            positive(input.solo.as_ref().map_or(0.0, |s| s.income)),
            positive(party_income.unwrap_or(0.0)),
        )
    } else {
        0.0
    };

    let eval_side = |route: &ProgressEvalRoute, piece: Option<f64>, income: f64| -> Option<f64> {
        if capped {
            if income > 0.0 {
                Some(sum / income * (1.0 + positive(route.risk_hours)))
            } else {
                None
            }
        } else {
            let lvl = progress_level_hours(true, route.exp, route.risk_hours, input.remaining)?;
            let p = piece?;
            Some(lvl + p)
        }
    };

    let solo_hours = input
        .solo
        .as_ref()
        .and_then(|s| eval_side(s, solo_piece, s.income));
    let party_route = input
        .party
        .as_ref()
        .and_then(|p| eval_side(p, party_piece, party_income.unwrap_or(f64::NAN)));
    let party_hours = party_route.map(|h| h + positive(input.assembly_hours));

    let fee_pos = positive(input.fee);
    let spendable_pos = positive(input.spendable);
    let mut reason = "solo_sooner";
    let mut accept = false;

    if fee_pos > spendable_pos {
        reason = "help_fee_unfunded";
    } else if input.party.is_none() || (party_hours.is_none() && solo_hours.is_none()) {
        reason = "progress_unknown";
    } else if party_income.map_or(false, |inc| inc < 0.0) {
        reason = "party_at_loss";
    } else if solo_hours.is_none() && party_hours.is_some() {
        accept = true;
        reason = "goal_requires_party";
    } else if let (Some(ph), Some(sh)) = (party_hours, solo_hours) {
        if ph * input.lean < sh {
            accept = true;
            reason = "party_sooner";
        }
    }

    ProgressEvalOutput {
        accept,
        reason: reason.to_string(),
        solo_income: input.solo.as_ref().map(|s| s.income),
        party_income,
        solo_hours,
        party_hours,
        fee: fee_pos,
        solo_spot_id: input
            .solo
            .as_ref()
            .and_then(|s| s.spot_id.as_deref())
            .filter(|id| !id.is_empty())
            .map(str::to_string),
        solo_buff_price: positive(input.solo.as_ref().map_or(0.0, |s| s.buff_price)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartyCycleInput {
    pub fight: f64,
    pub rest: f64,
    pub walk: f64,
    pub cap: f64,
}

pub fn progress_party_kills(cycles: &[PartyCycleInput]) -> f64 {
    let mut rate = 0.0;
    let mut walk = f64::INFINITY;
    let mut cap = 0.0;
    for c in cycles {
        rate += 1.0 / c.fight;
        walk = crate::js_min(walk, c.walk);
        cap = crate::js_max(cap, c.cap);
    }
    if !(rate > 0.0) {
        return 0.0;
    }
    let fight = 1.0 / rate;
    let mut rest = 0.0;
    for c in cycles {
        rest = crate::js_max(rest, c.rest * fight / c.fight);
    }
    let kills = 3600.0 / crate::js_max(1e-9, walk + fight + rest);
    if cap > 0.0 {
        crate::js_min(cap, kills)
    } else {
        kills
    }
}

pub fn progress_roster_key(ids: &[f64]) -> String {
    let mut sorted = ids.to_vec();
    sorted.sort_by(|&a, &b| crate::f64_cmp_asc(a, b));
    let parts: Vec<String> = sorted.into_iter().map(js_num_to_string).collect();
    parts.join(",")
}

pub fn progress_remaining_exp(
    level: f64,
    effective_cap: f64,
    table_exp_at_level: Option<f64>,
    current_exp: f64,
) -> f64 {
    let lvl = if level.is_nan() || level == 0.0 {
        1.0
    } else {
        level.floor()
    };
    if lvl >= effective_cap {
        return 0.0;
    }
    match table_exp_at_level {
        Some(t) => {
            let diff = t - positive(current_exp);
            if diff > 0.0 {
                diff
            } else {
                0.0
            }
        }
        None => 0.0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemHoursInput {
    pub kills: f64,
    pub expected_yield: f64,
    pub source_count: f64,
    pub total_count: f64,
    pub spoil: bool,
    pub is_spoiler: bool,
    pub allow_material_spoil: bool,
    pub own_need_amount: f64,
    pub total_need_amount: f64,
    pub reserved: bool,
    pub member_count: f64,
    pub amount: f64,
}

pub fn progress_item_hours(input: &ItemHoursInput) -> Option<f64> {
    if !(input.kills > 0.0) {
        return None;
    }
    if input.spoil && !input.is_spoiler && !input.allow_material_spoil {
        return None;
    }
    let owner_share = if input.own_need_amount > 0.0 && input.total_need_amount > 0.0 {
        input.own_need_amount / input.total_need_amount
    } else if input.spoil || input.reserved {
        1.0
    } else {
        1.0 / input.member_count
    };
    let weight = if input.total_count > 0.0 {
        input.source_count / input.total_count
    } else {
        0.0
    };
    let per_hour = input.kills * input.expected_yield * weight * owner_share;
    if per_hour > 0.0 {
        Some(crate::js_max(1.0, positive(input.amount)) / per_hour)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompareParamsInput {
    pub adena: f64,
    pub refill_reserve: f64,
    pub has_material_goal: bool,
    pub material_cash: Option<f64>,
    pub afford_kind: Option<String>,
    pub afford_at: f64,
    pub help_status: Option<String>,
    pub help_payer_id: f64,
    pub state_id: f64,
    pub help_fee: f64,
    pub help_remaining: Option<f64>,
    pub has_helpers: bool,
    pub helpers_count: f64,
    pub state_is_helper: bool,
    pub peers_len: f64,
    pub has_party: bool,
    pub party_travel_hours: f64,
    pub first_step_hours: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompareParamsOutput {
    pub spendable: f64,
    pub cash: Option<f64>,
    pub payer: bool,
    pub fee: f64,
    pub reward_fee: f64,
    pub assembly_hours: f64,
}

pub fn progress_compare_params(input: &CompareParamsInput) -> CompareParamsOutput {
    let spendable = crate::js_max(0.0, positive(input.adena) - positive(input.refill_reserve));
    let cash = if input.has_material_goal {
        input.material_cash
    } else if input.afford_kind.as_deref() == Some("focus") && positive(input.afford_at) > spendable
    {
        Some(positive(input.afford_at))
    } else {
        None
    };
    let payer = input.help_payer_id == input.state_id;
    let fee = if input.help_status.as_deref() == Some("funded") {
        0.0
    } else if payer {
        positive(input.help_fee)
    } else {
        0.0
    };
    let reward_fee = if !payer && (!input.has_helpers || input.state_is_helper) {
        let base = if input.has_helpers {
            input.help_remaining.unwrap_or(input.help_fee)
        } else {
            input.help_fee
        };
        let denom = crate::js_max(
            1.0,
            if input.has_helpers {
                input.helpers_count
            } else {
                input.peers_len
            },
        );
        positive(base) / denom
    } else {
        0.0
    };
    let assembly_hours = if input.has_party {
        0.0
    } else {
        positive(input.party_travel_hours) + input.first_step_hours
    };
    CompareParamsOutput {
        spendable,
        cash,
        payer,
        fee,
        reward_fee,
        assembly_hours,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProgressCompareEvalInput {
    pub solo: Option<ProgressEvalRoute>,
    pub party: Option<ProgressEvalRoute>,
    pub remaining: f64,
    pub solo_item_hours: Option<f64>,
    pub party_item_hours: Option<f64>,
    pub delivery_hours: Option<f64>,
    pub lean: f64,
    pub params: CompareParamsInput,
}

pub fn progress_compare_evaluate(input: &ProgressCompareEvalInput) -> ProgressEvalOutput {
    let p = progress_compare_params(&input.params);
    progress_evaluate(&ProgressEvalInput {
        solo: input.solo.clone(),
        party: input.party.clone(),
        remaining: input.remaining,
        cash: p.cash,
        spendable: p.spendable,
        fee: p.fee,
        reward_fee: p.reward_fee,
        solo_item_hours: input.solo_item_hours,
        party_item_hours: input.party_item_hours,
        delivery_hours: input.delivery_hours,
        assembly_hours: p.assembly_hours,
        lean: input.lean,
    })
}

// ===========================================================================
// 2. PartyRequestPlanner (`bot_party_req_*`)
// ===========================================================================

pub const NO_SOLO_GROUND: &str = "no_solo_ground";
pub const PARTY_PROGRESS: &str = "party_progress";

/// JS PartyWaitFallback.waiting. A paused material quest belongs to a
/// supply trip. Closed requests retain the plan's requirement until review.
#[inline]
pub fn req_waiting(
    joined: bool,
    material: bool,
    suspended: bool,
    priority: Option<&str>,
    status: Option<&str>,
    need: Option<&str>,
    requires_party: bool,
) -> bool {
    !joined
        && !(material && suspended)
        && (priority == Some("required")
            || (status == Some("closed") && (requires_party || need == Some("required"))))
}

#[inline]
pub fn req_seeks_party(status: Option<&str>, reason: Option<&str>) -> bool {
    status == Some("open") && reason == Some(NO_SOLO_GROUND)
}

#[inline]
pub fn req_seeks_progress(
    status: Option<&str>,
    reason: Option<&str>,
    dungeon_leveling: &str,
) -> bool {
    status == Some("open")
        && (reason == Some(PARTY_PROGRESS) || reason == Some(dungeon_leveling))
}

#[inline]
pub fn req_meets_at_spot(
    reason: Option<&str>,
    kind: Option<&str>,
    dungeon_leveling: &str,
) -> bool {
    matches!(
        reason,
        Some("shared_target") | Some("no_solo_ground") | Some("party_progress")
    ) || reason == Some(dungeon_leveling)
        || kind == Some("shared_target")
}

pub fn req_meeting_key(
    status: Option<&str>,
    reason: Option<&str>,
    region: Option<&str>,
    level: f64,
    range: f64,
) -> Option<String> {
    if status != Some("open")
        || !matches!(reason, Some("no_solo_ground") | Some("party_progress"))
    {
        return None;
    }
    let reg = region.filter(|s| !s.is_empty())?;
    let lvl = crate::js_max(
        1.0,
        if level.is_nan() || level == 0.0 {
            1.0
        } else {
            level.floor()
        },
    );
    let band = (lvl / (range + 1.0)).floor();
    Some(format!("{reg}:{}", js_num_to_string(band)))
}

#[inline]
pub fn req_is_closed(status: Option<&str>) -> bool {
    status == Some("closed")
}

#[inline]
pub fn req_forming_skips(strategy: Option<&str>, is_static_service: bool) -> bool {
    strategy == Some("market") || is_static_service
}

#[derive(Debug, Clone, PartialEq)]
pub struct LimitsInput {
    pub opportunistic_raid: bool,
    pub full_roster_capacity: Option<f64>,
    pub clan_operation: Option<String>,
    pub clan_id: f64,
    pub obj_max_party_size: f64,
    pub obj_min_party_size: f64,
    pub obj_level_range: f64,
    pub default_max_size: Option<f64>,
    pub default_min_size: Option<f64>,
    pub default_level_range: Option<f64>,
    pub config_max_size: f64,
    pub config_min_size: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LimitsOutput {
    pub max_size: f64,
    pub min_size: f64,
    pub level_range: Option<f64>,
}

pub fn req_limits_for_objective(input: &LimitsInput) -> LimitsOutput {
    if input.opportunistic_raid {
        return LimitsOutput {
            min_size: 9.0,
            max_size: 9.0,
            level_range: Some(7.0),
        };
    }
    let max_size = input.default_max_size.unwrap_or(input.config_max_size);
    let min_size = input.default_min_size.unwrap_or(input.config_min_size);
    if let Some(full_size) = input.full_roster_capacity {
        return LimitsOutput {
            max_size: full_size,
            min_size: full_size,
            level_range: Some(input.default_level_range.unwrap_or(99.0)),
        };
    }
    let clan_equipment = input.clan_operation.as_deref() == Some("equipment") && input.clan_id > 0.0;
    if !clan_equipment {
        return LimitsOutput {
            max_size,
            min_size,
            level_range: input.default_level_range,
        };
    }
    let raw_clan_max = if input.obj_max_party_size.is_nan() || input.obj_max_party_size == 0.0 {
        max_size
    } else {
        input.obj_max_party_size
    };
    let clan_max = crate::clamp(raw_clan_max, 2.0, 9.0);
    let raw_clan_min = if input.obj_min_party_size.is_nan() || input.obj_min_party_size == 0.0 {
        min_size
    } else {
        input.obj_min_party_size
    };
    let clan_min = crate::js_max(2.0, crate::js_min(clan_max, raw_clan_min));
    let raw_range = if input.obj_level_range.is_nan() || input.obj_level_range == 0.0 {
        99.0
    } else {
        input.obj_level_range
    };
    let level_range = crate::js_max(4.0, raw_range);
    LimitsOutput {
        max_size: clan_max,
        min_size: clan_min,
        level_range: Some(level_range),
    }
}

pub fn req_objective_spot(
    obj_spot_id: Option<&str>,
    plan_status: Option<&str>,
    plan_next_spot_id: Option<&str>,
    state_spot_id: Option<&str>,
) -> Option<String> {
    obj_spot_id
        .filter(|s| !s.is_empty())
        .or_else(|| {
            if plan_status == Some("active") {
                plan_next_spot_id.filter(|s| !s.is_empty())
            } else {
                None
            }
        })
        .or_else(|| state_spot_id.filter(|s| !s.is_empty()))
        .map(str::to_string)
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanObjectiveInput {
    pub status: Option<String>,
    pub next_spot_id: Option<String>,
    pub clan_party_need: Option<String>,
    pub plan_party_need: Option<String>,
    pub requires_party: bool,
    pub strategy: Option<String>,
    pub next_item_id: f64,
    pub target_self_id: f64,
    pub next_npc_id: f64,
    pub party_need_reason: Option<String>,
    pub clan_id: f64,
    pub clan_goal_key: Option<String>,
    pub party_preference: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanObjectiveOutput {
    pub status: String,
    pub priority: String,
    pub objective_key: String,
    pub reason: String,
    pub party_need_reason: Option<String>,
    pub strategy: String,
    pub spot_id: String,
    pub npc_id: Option<f64>,
    pub item_id: Option<f64>,
    pub target_id: Option<f64>,
    pub clan_id: Option<f64>,
    pub clan_goal_key: Option<String>,
    pub party_preference: Option<String>,
}

pub fn req_objective_for_plan(input: &PlanObjectiveInput) -> Option<PlanObjectiveOutput> {
    if !matches!(input.status.as_deref(), Some("active") | Some("blocked")) {
        return None;
    }
    let spot_id = input.next_spot_id.as_deref().filter(|s| !s.is_empty())?;
    let party_need = input
        .clan_party_need
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| input.plan_party_need.as_deref().filter(|s| !s.is_empty()))
        .unwrap_or(if input.requires_party {
            "required"
        } else {
            "solo_ok"
        });
    if !matches!(party_need, "required" | "preferred") {
        return None;
    }
    let strategy = input
        .strategy
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("acquisition");
    let target_item_id = if !input.next_item_id.is_nan() && input.next_item_id != 0.0 {
        input.next_item_id
    } else if !input.target_self_id.is_nan() && input.target_self_id != 0.0 {
        input.target_self_id
    } else {
        0.0
    };
    let npc_id = num_or_zero(input.next_npc_id);
    let objective_key = if npc_id > 0.0 {
        format!("{strategy}:{spot_id}:{}", js_num_to_string(npc_id))
    } else {
        format!(
            "{strategy}:{spot_id}:{}:{}",
            js_num_to_string(npc_id),
            js_num_to_string(target_item_id)
        )
    };
    let target_id_raw = num_or_zero(input.target_self_id);
    let clan_id_raw = num_or_zero(input.clan_id);
    Some(PlanObjectiveOutput {
        status: "open".to_string(),
        priority: party_need.to_string(),
        objective_key,
        reason: if strategy == "craft" {
            "craft_material"
        } else {
            "gear_acquisition"
        }
        .to_string(),
        party_need_reason: input
            .party_need_reason
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        strategy: strategy.to_string(),
        spot_id: spot_id.to_string(),
        npc_id: if npc_id != 0.0 { Some(npc_id) } else { None },
        item_id: if target_item_id != 0.0 {
            Some(target_item_id)
        } else {
            None
        },
        target_id: if target_id_raw != 0.0 {
            Some(target_id_raw)
        } else {
            None
        },
        clan_id: if clan_id_raw != 0.0 {
            Some(clan_id_raw)
        } else {
            None
        },
        clan_goal_key: input
            .clan_goal_key
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        party_preference: input
            .party_preference
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct AskGoalKeyPart {
    pub spot_id: Option<String>,
    pub npc_id: Option<f64>,
    pub item_id: Option<f64>,
    pub strat_or_kind: Option<String>,
    pub amount: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProgressAskKeyInput {
    pub class_id: Option<f64>,
    pub level: f64,
    pub earning_at: Option<f64>,
    pub earning_spot_id: Option<String>,
    pub sociability: Option<f64>,
    pub caution: Option<f64>,
    pub resilience: Option<f64>,
    pub understanding: Option<f64>,
    pub afford_at: Option<f64>,
    pub afford_kind: Option<String>,
    pub wish_focus: Option<String>,
    pub plan_next: Option<AskGoalKeyPart>,
    pub req_goal: Option<AskGoalKeyPart>,
}

fn push_opt_num(out: &mut String, val: Option<f64>) {
    match val {
        Some(n) if n.is_finite() => out.push_str(&js_num_to_string(n)),
        _ => out.push_str("null"),
    }
}

fn push_opt_str(out: &mut String, val: Option<&str>) {
    match val {
        Some(s) => {
            out.push('"');
            for ch in s.chars() {
                match ch {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    c => out.push(c),
                }
            }
            out.push('"');
        }
        None => out.push_str("null"),
    }
}

fn push_goal_part(out: &mut String, g: Option<&AskGoalKeyPart>) {
    match g {
        None => out.push_str("null"),
        Some(p) => {
            out.push('[');
            push_opt_str(out, p.spot_id.as_deref());
            out.push(',');
            push_opt_num(out, p.npc_id);
            out.push(',');
            push_opt_num(out, p.item_id);
            out.push(',');
            push_opt_str(out, p.strat_or_kind.as_deref());
            out.push(',');
            push_opt_num(out, p.amount);
            out.push(']');
        }
    }
}

pub fn req_progress_ask_key(input: &ProgressAskKeyInput) -> String {
    let mut out = String::with_capacity(128);
    out.push('[');
    push_opt_num(&mut out, input.class_id);
    out.push(',');
    push_opt_num(&mut out, Some(num_or_zero(input.level)));
    out.push(',');
    push_opt_num(&mut out, input.earning_at);
    out.push(',');
    push_opt_str(&mut out, input.earning_spot_id.as_deref());
    out.push(',');
    push_opt_num(&mut out, input.sociability);
    out.push(',');
    push_opt_num(&mut out, input.caution);
    out.push(',');
    push_opt_num(&mut out, input.resilience);
    out.push(',');
    push_opt_num(&mut out, input.understanding);
    out.push(',');
    push_opt_num(&mut out, input.afford_at);
    out.push(',');
    push_opt_str(&mut out, input.afford_kind.as_deref());
    out.push(',');
    push_opt_str(&mut out, input.wish_focus.as_deref());
    out.push(',');
    push_goal_part(&mut out, input.plan_next.as_ref());
    out.push(',');
    push_goal_part(&mut out, input.req_goal.as_ref());
    out.push(']');
    out
}

#[inline]
pub fn req_eligible(raid_held: bool, has_party_id: bool, activity: Option<&str>) -> bool {
    !raid_held
        && !has_party_id
        && matches!(
            activity,
            Some("hunting") | Some("resting") | Some("party_wait")
        )
}

#[derive(Debug, Clone, PartialEq)]
pub struct FinalizeRequestInput {
    pub obj_priority: Option<String>,
    pub obj_item_id: f64,
    pub has_clan_goal_key: bool,
    pub has_help_deal: bool,
    pub raw_amount: f64,
    pub spendable: f64,
    pub item_worth: f64,
    pub obj_objective_key: String,
    pub obj_target_id: f64,
    pub obj_reason: Option<String>,
    pub obj_is_material: bool,
    pub prev_status: Option<String>,
    pub prev_objective_key: Option<String>,
    pub prev_item_id: f64,
    pub prev_target_id: f64,
    pub prev_is_material: bool,
    pub prev_attempts: f64,
    pub prev_requested_at: f64,
    pub prev_last_matched_at: Option<f64>,
    pub timestamp: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FinalizeRequestOutput {
    pub add_help_deal: bool,
    pub help_count: f64,
    pub help_fee: f64,
    pub requested_at: f64,
    pub attempts: f64,
    pub last_matched_at: Option<f64>,
    pub count_seek_metric: bool,
}

pub fn req_finalize_request(input: &FinalizeRequestInput) -> FinalizeRequestOutput {
    let mut add_help_deal = false;
    let mut help_count = 0.0;
    let mut help_fee = 0.0;
    if input.obj_priority.as_deref() == Some("required")
        && input.obj_item_id > 0.0
        && !input.has_clan_goal_key
        && !input.has_help_deal
    {
        let amt = crate::js_max(
            1.0,
            if input.raw_amount.is_nan() || input.raw_amount == 0.0 {
                1.0
            } else {
                input.raw_amount
            }
            .floor(),
        );
        let worth = crate::js_max(0.0, num_or_zero(input.item_worth));
        let fee = crate::js_min(input.spendable, worth * amt).floor();
        if fee > 0.0 {
            add_help_deal = true;
            help_count = amt;
            help_fee = fee;
        }
    }

    let prev_item = num_or_zero(input.prev_item_id);
    let obj_item = num_or_zero(input.obj_item_id);
    let prev_target = num_or_zero(input.prev_target_id);
    let obj_target = num_or_zero(input.obj_target_id);

    let same_request = matches!(input.prev_status.as_deref(), Some("open") | Some("closed"))
        && input.prev_objective_key.as_deref() == Some(input.obj_objective_key.as_str())
        && prev_item == obj_item
        && prev_target == obj_target;
    let same_material_need = input.prev_is_material
        && input.obj_is_material
        && input.prev_item_id == input.obj_item_id
        && input.prev_target_id == input.obj_target_id;
    let kept = same_request && input.prev_status.as_deref() == Some("open");
    let attempts = if same_request || same_material_need {
        num_or_zero(input.prev_attempts)
    } else {
        0.0
    };
    let requested_at = if kept {
        if input.prev_requested_at.is_nan() || input.prev_requested_at == 0.0 {
            input.timestamp
        } else {
            input.prev_requested_at
        }
    } else {
        input.timestamp
    };
    let last_matched_at = if same_request {
        input.prev_last_matched_at.filter(|&v| v != 0.0 && !v.is_nan())
    } else {
        None
    };
    let count_seek_metric = input.obj_reason.as_deref() == Some(NO_SOLO_GROUND) && !kept;

    FinalizeRequestOutput {
        add_help_deal,
        help_count,
        help_fee,
        requested_at,
        attempts,
        last_matched_at,
        count_seek_metric,
    }
}

/// Tag returned to JS for `partyObjectiveForState`:
/// `"none"`, `"merged"`, `"clan"`, `"request"`.
pub fn req_select_state_objective(
    is_closed: bool,
    leveling_recovery: bool,
    clan_status: Option<&str>,
    clan_goal_key: Option<&str>,
    req_status: Option<&str>,
    req_clan_goal_key: Option<&str>,
) -> &'static str {
    if is_closed || leveling_recovery {
        return "none";
    }
    if clan_status == Some("open") {
        if req_status == Some("open")
            && req_clan_goal_key.unwrap_or("") == clan_goal_key.unwrap_or("")
        {
            return "merged";
        }
        return "clan";
    }
    if req_status == Some("open") {
        "request"
    } else {
        "none"
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReqTraceCommitInput {
    pub prev_status: Option<String>,
    pub prev_objective_key: Option<String>,
    pub prev_requested_at: f64,
    pub now_status: Option<String>,
    pub now_objective_key: Option<String>,
    pub now_requested_at: f64,
    pub now_suspended_for: Option<String>,
    pub now_last_reason: Option<String>,
    pub now_reason: Option<String>,
    pub has_party_id: bool,
    pub has_bg_party_id: bool,
    pub next_activity: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReqTraceCommitOutput {
    pub changed: bool,
    pub close_reason: Option<String>,
    pub open_reason: Option<String>,
}

fn open_key(status: Option<&str>, objective_key: Option<&str>, requested_at: f64) -> Option<String> {
    if status == Some("open") {
        Some(format!(
            "{}@{}",
            objective_key.unwrap_or(""),
            js_num_to_string(num_or_zero(requested_at))
        ))
    } else {
        None
    }
}

pub fn req_trace_commit(input: &ReqTraceCommitInput) -> ReqTraceCommitOutput {
    let from = open_key(
        input.prev_status.as_deref(),
        input.prev_objective_key.as_deref(),
        input.prev_requested_at,
    );
    let to = open_key(
        input.now_status.as_deref(),
        input.now_objective_key.as_deref(),
        input.now_requested_at,
    );
    if from == to {
        return ReqTraceCommitOutput {
            changed: false,
            close_reason: None,
            open_reason: None,
        };
    }
    let close_reason = from.as_ref().map(|_| {
        if to.is_some() {
            "replaced".to_string()
        } else if input
            .now_suspended_for
            .as_deref()
            .map_or(false, |s| !s.is_empty())
        {
            "supply_pause".to_string()
        } else if let Some(st) = input.now_status.as_deref().filter(|s| !s.is_empty()) {
            input
                .now_last_reason
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(st)
                .to_string()
        } else if input.has_party_id || input.has_bg_party_id {
            "joined".to_string()
        } else if input.next_activity.as_deref() == Some("dead") {
            "dead".to_string()
        } else {
            "not_needed".to_string()
        }
    });
    let open_reason = to
        .as_ref()
        .map(|_| input.now_reason.as_deref().unwrap_or("").to_string());
    ReqTraceCommitOutput {
        changed: true,
        close_reason,
        open_reason,
    }
}

// ===========================================================================
// 3. ActivationPlacement (`bot_activation_place_*`)
// ===========================================================================

pub const ROAD_RADIUS: f64 = 300.0;
pub const ROAD_STEPS: u32 = 12;
pub const MOB_NEAR: f64 = 150.0;
pub const MOB_FAR: f64 = 400.0;
pub const BODY_GAP: f64 = 100.0;
pub const MOB_SCAN: f64 = 6000.0;
pub const MOB_FLOOR: f64 = 500.0;
pub const MOB_ANCHORS: usize = 4;
pub const HUNTER_RADIUS: f64 = 600.0;
pub const LEAD_RADIUS: f64 = 240.0;
pub const GROUP_RADIUS: f64 = 420.0;
pub const GROUP_FLOOR: f64 = 500.0;
pub const FLOOR_BELOW: f64 = 500.0;
pub const PLACE_ABOVE: f64 = 64.0;
pub const ROAD_ABOVE: f64 = 500.0;
pub const CELL_STEP: f64 = 64.0;
pub const SPOT_RALLIES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeoLoc {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloorStepDecision {
    pub loc_x: f64,
    pub loc_y: f64,
    pub needs_under: bool,
    pub under_z: f64,
    pub fallback_z: f64,
}

pub fn activation_place_floor_step(
    loc_x: f64,
    loc_y: f64,
    loc_z: f64,
    above: f64,
    below: f64,
    cell_z: f64,
) -> FloorStepDecision {
    let rx = crate::js_round(loc_x);
    let ry = crate::js_round(loc_y);
    let needs_under = cell_z > loc_z + above;
    FloorStepDecision {
        loc_x: rx,
        loc_y: ry,
        needs_under,
        under_z: 2.0 * loc_z - cell_z,
        fallback_z: loc_z - below / 2.0,
    }
}

#[inline]
pub fn activation_place_floor_accept(
    loc_z: f64,
    above: f64,
    below: f64,
    cell_z: f64,
    cell_nswe: f64,
) -> bool {
    cell_nswe != 0.0
        && !cell_nswe.is_nan()
        && cell_z.is_finite()
        && cell_z <= loc_z + above
        && cell_z >= loc_z - below
}

pub fn activation_place_road_steps(loc: GeoLoc, from: GeoLoc) -> Vec<GeoLoc> {
    let mut out = Vec::with_capacity(ROAD_STEPS as usize);
    for i in 1..=ROAD_STEPS {
        let t = f64::from(i) / f64::from(ROAD_STEPS);
        out.push(GeoLoc {
            loc_x: loc.loc_x + (from.loc_x - loc.loc_x) * t,
            loc_y: loc.loc_y + (from.loc_y - loc.loc_y) * t,
            loc_z: loc.loc_z + (from.loc_z - loc.loc_z) * t,
        });
    }
    out
}

pub fn activation_place_rally_indices(points: &[GeoLoc], loc: GeoLoc) -> Vec<u32> {
    let mut entries: Vec<(u32, f64)> = points
        .iter()
        .enumerate()
        .filter(|(_, p)| p.loc_x.is_finite() && p.loc_y.is_finite() && p.loc_z.is_finite())
        .map(|(i, p)| (i as u32, (p.loc_x - loc.loc_x).hypot(p.loc_y - loc.loc_y)))
        .collect();
    entries.sort_by(|a, b| crate::f64_cmp_asc(a.1, b.1));
    entries.into_iter().take(SPOT_RALLIES).map(|(i, _)| i).collect()
}

pub fn activation_place_mob_anchors(mobs: &[GeoLoc], from: GeoLoc) -> Vec<GeoLoc> {
    let mut filtered: Vec<(GeoLoc, f64)> = mobs
        .iter()
        .copied()
        .filter(|m| (m.loc_z - from.loc_z).abs() <= MOB_FLOOR)
        .map(|m| (m, (m.loc_x - from.loc_x).hypot(m.loc_y - from.loc_y)))
        .collect();
    filtered.sort_by(|a, b| crate::f64_cmp_asc(a.1, b.1));
    filtered
        .into_iter()
        .take(MOB_ANCHORS)
        .map(|(m, _)| m)
        .collect()
}

pub fn activation_place_ring_candidates(
    center: GeoLoc,
    radii: &[f64],
    directions: u32,
    round_xy: bool,
) -> Vec<GeoLoc> {
    if directions == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(radii.len() * (directions as usize));
    let step = std::f64::consts::TAU / f64::from(directions);
    for &radius in radii {
        for i in 0..directions {
            let angle = f64::from(i) * step;
            let raw_x = center.loc_x + angle.cos() * radius;
            let raw_y = center.loc_y + angle.sin() * radius;
            out.push(GeoLoc {
                loc_x: if round_xy {
                    crate::js_round(raw_x)
                } else {
                    raw_x
                },
                loc_y: if round_xy {
                    crate::js_round(raw_y)
                } else {
                    raw_y
                },
                loc_z: center.loc_z,
            });
        }
    }
    out
}

#[inline]
pub fn activation_place_sample_point(
    anchor: GeoLoc,
    r_angle: f64,
    r_radius: f64,
    min_radius: f64,
    max_radius: f64,
) -> GeoLoc {
    let angle = r_angle * std::f64::consts::TAU;
    let radius = min_radius + r_radius * (max_radius - min_radius);
    GeoLoc {
        loc_x: crate::js_round(anchor.loc_x + angle.cos() * radius),
        loc_y: crate::js_round(anchor.loc_y + angle.sin() * radius),
        loc_z: anchor.loc_z,
    }
}

#[inline]
pub fn activation_place_player_in_range(
    point: GeoLoc,
    player: GeoLoc,
    nearest: f64,
    max_radius: f64,
) -> bool {
    let dist = (point.loc_x - player.loc_x).hypot(point.loc_y - player.loc_y);
    !(dist < nearest || dist > max_radius)
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvePlanInput {
    pub fixed: bool,
    pub summoned: bool,
    pub has_road_from: bool,
    pub road_from_landing: bool,
    pub in_start_town: bool,
    pub road_dist_from_start: f64,
    pub raid: bool,
    pub on_held_spot: bool,
    pub group: bool,
    pub around_lead: bool,
    pub finite_source: bool,
    pub finite_road_from: bool,
    pub has_placement_radius_opt: bool,
    pub placement_radius_opt: f64,
    pub min_player_distance: f64,
    pub config_placement_radius: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvePlanOutput {
    pub hunter: bool,
    pub landing: bool,
    pub nearest: f64,
    pub placement_radius: f64,
    pub anchor_above: f64,
    pub recovery_kind: Option<String>,
}

pub fn activation_place_resolve_plan(input: &ResolvePlanInput) -> ResolvePlanOutput {
    let road = !input.fixed && !input.summoned && input.has_road_from;
    let raid = !input.fixed && !input.summoned && input.raid;
    let on_spot = !input.summoned && !raid && !road && input.on_held_spot;
    let hunter = on_spot && !input.group;
    let landing = road
        && input.road_from_landing
        && (input.in_start_town || input.road_dist_from_start <= ROAD_RADIUS);
    let nearest = if input.summoned || landing {
        0.0
    } else {
        input.min_player_distance
    };
    let default_radius = if road {
        ROAD_RADIUS
    } else if hunter {
        HUNTER_RADIUS
    } else {
        input.config_placement_radius
    };
    let raw_radius = if input.has_placement_radius_opt {
        input.placement_radius_opt
    } else {
        default_radius
    };
    let placement_radius = positive(raw_radius);
    let anchor_above = if road { ROAD_ABOVE } else { PLACE_ABOVE };
    let recovery_kind = if road {
        if input.finite_road_from {
            Some("road".to_string())
        } else {
            None
        }
    } else if raid || (on_spot && !input.around_lead) {
        if input.finite_source {
            Some("spot".to_string())
        } else {
            None
        }
    } else {
        None
    };
    ResolvePlanOutput {
        hunter,
        landing,
        nearest,
        placement_radius,
        anchor_above,
        recovery_kind,
    }
}

pub fn activation_place_group_valid(
    lead: GeoLoc,
    members: &[Option<GeoLoc>],
    spread: f64,
) -> bool {
    members.iter().all(|m| match m {
        Some(p) => {
            (p.loc_x - lead.loc_x).hypot(p.loc_y - lead.loc_y) <= spread
                && (p.loc_z - lead.loc_z).abs() <= GROUP_FLOOR
        }
        None => false,
    })
}

// ===========================================================================
// 4. CraftMaterialParty (`bot_craft_party_*`)
// ===========================================================================

pub const MAX_SOURCE_CHECKS: u32 = 32;
pub const MAX_CAMPS: u32 = 4;
pub const MAX_CORE: u32 = 3;
pub const MAX_MEMBERS: u32 = 5;

#[inline]
pub fn craft_party_is_objective(material_party: bool, has_clan_goal_key: bool) -> bool {
    material_party && !has_clan_goal_key
}

#[derive(Debug, Clone, PartialEq)]
pub struct CampRow {
    pub spot_id: String,
    pub npc_id: f64,
    pub item_id: f64,
    pub source_kind: String,
    pub rate: f64,
    pub npc_level: f64,
    pub forecast_known: bool,
}

fn ascii_locale_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ia = a.chars();
    let mut ib = b.chars();
    loop {
        match (ia.next(), ib.next()) {
            (Some(ca), Some(cb)) => {
                let la = ca.to_ascii_lowercase();
                let lb = cb.to_ascii_lowercase();
                if la != lb {
                    return la.cmp(&lb);
                }
            }
            (None, None) => break,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
        }
    }
    for (ca, cb) in a.chars().zip(b.chars()) {
        if ca != cb {
            return cb.cmp(&ca);
        }
    }
    std::cmp::Ordering::Equal
}

pub fn craft_party_merge_sort_camps(
    existing: &[CampRow],
    incoming: &[CampRow],
    max_camps: u32,
) -> Vec<CampRow> {
    let mut map: HashMap<String, CampRow> = HashMap::new();
    for row in existing {
        map.insert(row.spot_id.clone(), row.clone());
    }
    for row in incoming {
        let cur_rate = map.get(&row.spot_id).map_or(0.0, |c| c.rate);
        if row.rate > cur_rate {
            map.insert(row.spot_id.clone(), row.clone());
        }
    }
    let mut list: Vec<CampRow> = map.into_values().collect();
    list.sort_by(|a, b| {
        b.forecast_known
            .cmp(&a.forecast_known)
            .then_with(|| crate::f64_cmp_desc(a.rate, b.rate))
            .then_with(|| ascii_locale_cmp(&a.spot_id, &b.spot_id))
    });
    list.truncate(max_camps as usize);
    list
}

#[derive(Debug, Clone, PartialEq)]
pub struct CraftReviewKeyInput {
    pub level: f64,
    pub class_id: Option<f64>,
    pub spoil_skill_level: f64,
    pub build_fact: Option<f64>,
    pub excluded_spot_ids: Vec<String>,
    pub economic_hunt: bool,
    pub max_target_level: Option<f64>,
    pub is_party_ground: bool,
    pub spots_len: u32,
    pub attempts: f64,
}

pub fn craft_party_review_key(input: &CraftReviewKeyInput) -> u32 {
    let mut excluded = input.excluded_spot_ids.clone();
    excluded.sort();

    let mut json = String::with_capacity(128);
    json.push('[');
    push_opt_num(&mut json, Some(input.level));
    json.push(',');
    push_opt_num(&mut json, input.class_id);
    json.push(',');
    push_opt_num(&mut json, Some(input.spoil_skill_level));
    json.push(',');
    push_opt_num(&mut json, input.build_fact);
    json.push_str(",[");
    for (idx, id) in excluded.iter().enumerate() {
        if idx > 0 {
            json.push(',');
        }
        push_opt_str(&mut json, Some(id.as_str()));
    }
    json.push_str("],");
    json.push_str(if input.economic_hunt { "true" } else { "false" });
    json.push(',');
    push_opt_num(&mut json, input.max_target_level);
    json.push(',');
    json.push_str(if input.is_party_ground { "true" } else { "false" });
    json.push(',');
    json.push_str(&input.spots_len.to_string());
    json.push(',');
    push_opt_num(&mut json, Some(positive(input.attempts)));
    json.push(']');

    let mut h: u32 = 0x811c_9dc5;
    fnv1a32_str(&mut h, &json);
    h
}

#[derive(Debug, Clone, PartialEq)]
pub struct CraftEvalMaterialInput {
    pub material_amount: f64,
    pub output_amount: f64,
    pub owned: f64,
    pub incoming: f64,
    pub has_activity: bool,
    pub activity_funding: bool,
    pub activity_root_key: Option<String>,
    pub focus: String,
    pub activity_kind: Option<String>,
    pub activity_item_id: f64,
    pub material_id: f64,
    pub quote_kind: Option<String>,
    pub quote_quoted: bool,
    pub quote_available_units: f64,
    pub quote_base_price: f64,
    pub quote_trip_fees: f64,
    pub quote_executable: bool,
    pub quote_ready_hours: f64,
    pub quote_trip_hours: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CraftEvalMaterialOutput {
    pub eligible: bool,
    pub required_total: f64,
    pub amount: f64,
    pub material_cash: Option<f64>,
    pub material_solo_hours: Option<f64>,
}

pub fn craft_party_eval_material(input: &CraftEvalMaterialInput) -> CraftEvalMaterialOutput {
    let required_total = (input.material_amount * positive(input.output_amount)).ceil();
    let amount = crate::js_max(0.0, required_total - positive(input.owned) - positive(input.incoming));
    if amount == 0.0 || amount.is_nan() {
        return CraftEvalMaterialOutput {
            eligible: false,
            required_total,
            amount,
            material_cash: None,
            material_solo_hours: None,
        };
    }
    if input.has_activity
        && !input.activity_funding
        && input.activity_root_key.as_deref() == Some(input.focus.as_str())
    {
        let busy = match input.activity_kind.as_deref() {
            Some("shopping") | Some("crafting") | Some("improving") => true,
            Some("hunting") => input.activity_item_id == input.material_id,
            _ => false,
        };
        if busy {
            return CraftEvalMaterialOutput {
                eligible: false,
                required_total,
                amount,
                material_cash: None,
                material_solo_hours: None,
            };
        }
    }
    let material_cash = if input.quote_kind.as_deref() == Some("buy")
        && input.quote_quoted
        && input.quote_available_units >= amount
    {
        Some(positive(input.quote_base_price) * amount + positive(input.quote_trip_fees))
    } else {
        None
    };
    let material_solo_hours = if matches!(input.quote_kind.as_deref(), Some("drop") | Some("spoil"))
        && input.quote_executable
        && input.quote_ready_hours >= 0.0
    {
        Some(input.quote_ready_hours * amount + positive(input.quote_trip_hours))
    } else {
        None
    };
    CraftEvalMaterialOutput {
        eligible: true,
        required_total,
        amount,
        material_cash,
        material_solo_hours,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CraftRemainingInput {
    pub has_goal: bool,
    pub plan_target_id: f64,
    pub goal_target_id: f64,
    pub plan_status: Option<String>,
    pub goal_target_owned: f64,
    pub unseal_source_owned: f64,
    pub required_total: f64,
    pub item_owned: f64,
    pub stored: f64,
    pub has_quota: bool,
    pub quota: f64,
    pub collected: f64,
}

pub fn craft_party_remaining(input: &CraftRemainingInput) -> f64 {
    if !input.has_goal
        || input.plan_target_id != input.goal_target_id
        || input.plan_status.as_deref() == Some("complete")
        || positive(input.goal_target_owned) > 0.0
        || positive(input.unseal_source_owned) > 0.0
    {
        return 0.0;
    }
    let physical = crate::js_max(
        0.0,
        positive(input.required_total) - positive(input.item_owned) - positive(input.stored),
    );
    if !input.has_quota {
        physical
    } else {
        crate::js_min(
            physical,
            crate::js_max(0.0, input.quota - positive(input.collected)),
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SupplyPauseCheckInput {
    pub held_status: Option<String>,
    pub step_root_key: Option<String>,
    pub has_party: bool,
    pub activity: Option<String>,
    pub has_recipe: bool,
    pub has_clan_goal: bool,
    pub leveling_recovery: bool,
    pub plan_status: Option<String>,
    pub remaining: f64,
    pub incoming: f64,
    pub required_total: f64,
    pub owned: f64,
}

pub fn craft_party_supply_pause_eligible(input: &SupplyPauseCheckInput) -> bool {
    let status_ok = matches!(input.held_status.as_deref(), Some("open") | Some("closed"));
    let stock_step = input
        .step_root_key
        .as_deref()
        .map_or(false, |s| s.starts_with("stock:"));
    let plan_ok = matches!(
        input.plan_status.as_deref(),
        Some("active") | Some("deferred") | Some("blocked")
    );
    status_ok
        && stock_step
        && !input.has_party
        && input.activity.as_deref() != Some("dead")
        && input.has_recipe
        && !input.has_clan_goal
        && !input.leveling_recovery
        && plan_ok
        && input.remaining > 0.0
        && input.incoming < positive(input.required_total) - positive(input.owned)
}

pub fn craft_party_target_npc(
    pve_encounter: bool,
    material_target_npc_id: f64,
    objective_npc_id: f64,
    row_npc_ids: &[f64],
    fights_won: f64,
) -> f64 {
    if pve_encounter {
        let m = num_or_zero(material_target_npc_id);
        if m != 0.0 {
            return m;
        }
        return num_or_zero(objective_npc_id);
    }
    let mut seen: HashSet<u64> = HashSet::new();
    let mut npcs: Vec<f64> = Vec::new();
    for &id in row_npc_ids {
        if id != 0.0 && !id.is_nan() && seen.insert(f64_key(id)) {
            npcs.push(id);
        }
    }
    if npcs.is_empty() {
        return 0.0;
    }
    let fw = num_or_zero(fights_won);
    if !fw.is_finite() {
        return 0.0;
    }
    let idx = (fw.trunc() as i64) % (npcs.len() as i64);
    if idx >= 0 {
        npcs[idx as usize]
    } else {
        0.0
    }
}

#[inline]
pub fn craft_party_departure_attempts(attempts: f64) -> f64 {
    positive(attempts) + 1.0
}

#[inline]
pub fn craft_party_joint_status(needs_count: u32) -> &'static str {
    if needs_count > 0 {
        "open"
    } else {
        "completed"
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SelectCoreCandidate {
    pub character_id: f64,
    pub eligible: bool,
    pub is_open_material: bool,
    pub spot_id: Option<String>,
    pub level: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectCoreOutput {
    pub core_indices: Vec<u32>,
    pub deduped_indices: Vec<u32>,
}

pub fn craft_party_select_core_indices(
    candidates: &[SelectCoreCandidate],
    level_range: f64,
    max_size: f64,
) -> SelectCoreOutput {
    // Deduplicate eligible candidates preserving first-seen Map insertion order
    // while overwriting with latest matching state (exact JS Map semantics).
    let mut deduped: Vec<(usize, &SelectCoreCandidate)> = Vec::new();
    let mut pos_by_id: HashMap<u64, usize> = HashMap::new();
    for (idx, cand) in candidates.iter().enumerate() {
        if !cand.eligible {
            continue;
        }
        let k = f64_key(cand.character_id);
        if let Some(&slot) = pos_by_id.get(&k) {
            deduped[slot] = (idx, cand);
        } else {
            let slot = deduped.len();
            pos_by_id.insert(k, slot);
            deduped.push((idx, cand));
        }
    }
    let anchor = match deduped.iter().find(|(_, c)| c.is_open_material) {
        Some((_, c)) => *c,
        None => {
            return SelectCoreOutput {
                core_indices: Vec::new(),
                deduped_indices: Vec::new(),
            }
        }
    };
    let cap = crate::js_min(f64::from(MAX_CORE), max_size);
    let cap_n = if cap.is_nan() || cap <= 0.0 {
        0
    } else {
        cap.floor() as usize
    };
    let deduped_indices: Vec<u32> = deduped.iter().map(|(idx, _)| *idx as u32).collect();
    let core_indices: Vec<u32> = deduped
        .into_iter()
        .filter(|(_, c)| {
            c.is_open_material
                && c.spot_id == anchor.spot_id
                && (c.level - anchor.level).abs() <= level_range
        })
        .take(cap_n)
        .map(|(idx, _)| idx as u32)
        .collect();
    SelectCoreOutput {
        core_indices,
        deduped_indices,
    }
}

// ===========================================================================
// 5. InventorySummary (`bot_inv_summary_*`)
// ===========================================================================

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompleteInstanceInput {
    pub equipped: bool,
    pub slot: f64,
    pub enchant: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompleteInstancesInput {
    pub amount: f64,
    pub has_equipped_slots: bool,
    pub equipped_slots: Vec<f64>,
    pub instances: Vec<CompleteInstanceInput>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompleteInstanceRow {
    pub source_index: i32,
    pub enchant: f64,
    pub equipped: bool,
    pub slot: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompleteInstancesOutput {
    pub enchant: Option<f64>,
    pub rows: Vec<CompleteInstanceRow>,
}

pub fn inv_summary_complete_plan(input: &CompleteInstancesInput) -> CompleteInstancesOutput {
    let amt_floor = num_or_zero(input.amount).floor();
    let amount = if amt_floor <= 0.0 {
        0usize
    } else if amt_floor >= (usize::MAX as f64) {
        usize::MAX
    } else {
        amt_floor as usize
    };

    let slots: Vec<f64> = if input.has_equipped_slots {
        let mut seen = HashSet::new();
        input
            .equipped_slots
            .iter()
            .copied()
            .filter(|&s| s > 0.0 && seen.insert(f64_key(s)))
            .take(amount)
            .collect()
    } else {
        input
            .instances
            .iter()
            .filter(|inst| inst.equipped && inst.slot > 0.0)
            .map(|inst| inst.slot)
            .take(amount)
            .collect()
    };

    let mut working: Vec<(bool, CompleteInstanceRow)> = input
        .instances
        .iter()
        .enumerate()
        .map(|(idx, inst)| {
            let kept = inst.equipped && slots.iter().any(|&s| s == inst.slot);
            (
                kept,
                CompleteInstanceRow {
                    source_index: idx as i32,
                    enchant: positive(inst.enchant),
                    equipped: inst.equipped,
                    slot: inst.slot,
                },
            )
        })
        .collect();

    working.sort_by(|a, b| b.0.cmp(&a.0));
    working.truncate(amount);

    let mut rows: Vec<CompleteInstanceRow> = working.into_iter().map(|(_, row)| row).collect();
    while rows.len() < amount {
        rows.push(CompleteInstanceRow {
            source_index: -1,
            enchant: 0.0,
            equipped: false,
            slot: 0.0,
        });
    }

    let mut remaining: Vec<f64> = Vec::new();
    let mut rem_seen: HashSet<u64> = HashSet::new();
    for &s in &slots {
        if rem_seen.insert(f64_key(s)) {
            remaining.push(s);
        }
    }

    for row in &mut rows {
        let slot = row.slot;
        let deleted = if row.equipped {
            if let Some(pos) = remaining.iter().position(|&s| f64_key(s) == f64_key(slot)) {
                remaining.remove(pos);
                true
            } else {
                false
            }
        } else {
            false
        };
        row.equipped = row.equipped && deleted;
        row.slot = if row.equipped { slot } else { 0.0 };
    }

    for row in &mut rows {
        if !row.equipped && !remaining.is_empty() {
            row.slot = remaining.remove(0);
            row.equipped = true;
        }
    }

    let mut enchant_vals: Vec<f64> = Vec::new();
    let mut enchant_seen: HashSet<u64> = HashSet::new();
    for row in &rows {
        let e = num_or_zero(row.enchant);
        if enchant_seen.insert(f64_key(e)) {
            enchant_vals.push(e);
        }
    }

    let uniform_enchant = if enchant_vals.len() == 1 {
        Some(enchant_vals[0])
    } else {
        None
    };

    CompleteInstancesOutput {
        enchant: uniform_enchant,
        rows,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BagChangeInput {
    pub bag_changed: bool,
    pub has_changed_ids: bool,
    pub changed_item_ids: Vec<f64>,
    pub removed_item_ids: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BagChangeOutput {
    pub bag_changed: bool,
    pub include_changed: bool,
    pub changed_item_ids: Vec<f64>,
    pub removed_item_ids: Vec<f64>,
}

fn dedup_f64_ordered(a: &[f64], b: &[f64]) -> Vec<f64> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for &v in a.iter().chain(b.iter()) {
        if seen.insert(f64_key(v)) {
            out.push(v);
        }
    }
    out
}

pub fn inv_summary_merge_bag_change(
    first: &BagChangeInput,
    second: &BagChangeInput,
) -> BagChangeOutput {
    if !first.bag_changed && !second.bag_changed {
        return BagChangeOutput {
            bag_changed: false,
            include_changed: false,
            changed_item_ids: Vec::new(),
            removed_item_ids: Vec::new(),
        };
    }
    let named_first = !first.bag_changed || first.has_changed_ids;
    let named_second = !second.bag_changed || second.has_changed_ids;
    let include_changed = named_first && named_second;
    let changed_item_ids = if include_changed {
        dedup_f64_ordered(&first.changed_item_ids, &second.changed_item_ids)
    } else {
        Vec::new()
    };
    let removed_item_ids = dedup_f64_ordered(&first.removed_item_ids, &second.removed_item_ids);
    BagChangeOutput {
        bag_changed: true,
        include_changed,
        changed_item_ids,
        removed_item_ids,
    }
}

#[inline]
pub fn inv_summary_can_pack(
    has_t: bool,
    item_name: Option<&str>,
    item_kind: Option<&str>,
    item_rank: Option<&str>,
    tpl_name: Option<&str>,
    tpl_kind: Option<&str>,
    tpl_rank: Option<&str>,
) -> bool {
    !has_t && tpl_name.is_some() && item_name == tpl_name && item_kind == tpl_kind && item_rank == tpl_rank
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnpackedItemMeta {
    pub name: String,
    pub kind: String,
    pub rank: String,
}

pub fn inv_summary_unpack_meta(
    self_id: f64,
    tpl_name: Option<&str>,
    tpl_kind: Option<&str>,
    tpl_rank: Option<&str>,
) -> UnpackedItemMeta {
    match tpl_name {
        Some(name) => UnpackedItemMeta {
            name: name.to_string(),
            kind: tpl_kind.unwrap_or("").to_string(),
            rank: tpl_rank.unwrap_or("none").to_string(),
        },
        None => UnpackedItemMeta {
            name: format!("Item {}", js_num_to_string(self_id)),
            kind: String::new(),
            rank: "none".to_string(),
        },
    }
}

// ===========================================================================
// Unit tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn route(exp: f64, income: f64, risk: f64) -> ProgressEvalRoute {
        ProgressEvalRoute {
            exp,
            income,
            risk_hours: risk,
            travel_hours: 0.0,
            spot_id: None,
            buff_price: 0.0,
        }
    }

    #[test]
    fn progress_evaluate_parity_cases() {
        let base = ProgressEvalInput {
            solo: Some(route(100.0, 1000.0, 0.0)),
            party: Some(route(150.0, 200.0, 0.0)),
            remaining: 1000.0,
            cash: None,
            spendable: 0.0,
            fee: 0.0,
            reward_fee: 0.0,
            solo_item_hours: None,
            party_item_hours: None,
            delivery_hours: None,
            assembly_hours: 0.0,
            lean: 1.0,
        };
        let out = progress_evaluate(&base);
        assert!(out.accept);
        assert_eq!(out.reason, "party_sooner");

        let mut at_loss = base.clone();
        at_loss.solo = None;
        at_loss.party = Some(route(500.0, -10.0, 0.0));
        let loss_out = progress_evaluate(&at_loss);
        assert!(!loss_out.accept);
        assert_eq!(loss_out.reason, "party_at_loss");

        let mut capped = base.clone();
        capped.remaining = 0.0;
        capped.solo = Some(route(0.0, 1000.0, 0.0));
        capped.party = Some(route(0.0, 1500.0, 0.0));
        let cap_out = progress_evaluate(&capped);
        assert!(cap_out.accept);
        assert_eq!(cap_out.reason, "party_sooner");

        let mut helper_pay = base;
        helper_pay.cash = Some(5000.0);
        helper_pay.solo = Some(route(100.0, 1000.0, 0.0));
        helper_pay.party = Some(route(100.0, 1000.0, 0.0));
        helper_pay.reward_fee = 4000.0;
        helper_pay.delivery_hours = Some(2.0);
        let pay_out = progress_evaluate(&helper_pay);
        assert_eq!(pay_out.party_hours, Some(12.0));

        let combined = progress_compare_evaluate(&ProgressCompareEvalInput {
            solo: Some(route(100.0, 1000.0, 0.0)),
            party: Some(route(200.0, 1200.0, 0.0)),
            remaining: 1000.0,
            solo_item_hours: None,
            party_item_hours: None,
            delivery_hours: None,
            lean: 1.0,
            params: CompareParamsInput {
                adena: 1000.0,
                refill_reserve: 200.0,
                has_material_goal: false,
                material_cash: None,
                afford_kind: None,
                afford_at: 0.0,
                help_status: None,
                help_payer_id: 0.0,
                state_id: 1.0,
                help_fee: 0.0,
                help_remaining: None,
                has_helpers: false,
                helpers_count: 0.0,
                state_is_helper: false,
                peers_len: 1.0,
                has_party: true,
                party_travel_hours: 0.0,
                first_step_hours: 0.25,
            },
        });
        assert!(combined.accept);
        assert_eq!(combined.reason, "party_sooner");
    }

    #[test]
    fn progress_kills_and_roster_key_nan_safe() {
        let cycles = vec![
            PartyCycleInput {
                fight: 12.0,
                rest: 12.0,
                walk: 12.0,
                cap: 1000.0,
            },
            PartyCycleInput {
                fight: 12.0,
                rest: 12.0,
                walk: 12.0,
                cap: 1000.0,
            },
        ];
        assert_eq!(progress_party_kills(&cycles), 150.0);
        assert_eq!(progress_roster_key(&[20.0, f64::NAN, 3.0]), "3,20,NaN");
    }

    #[test]
    fn req_meeting_key_and_trace_commit() {
        assert_eq!(
            req_meeting_key(Some("open"), Some("no_solo_ground"), Some("de_village"), 76.0, 4.0),
            Some("de_village:15".to_string())
        );
        assert_eq!(
            req_meeting_key(Some("closed"), Some("no_solo_ground"), Some("de_village"), 76.0, 4.0),
            None
        );
        let trace = req_trace_commit(&ReqTraceCommitInput {
            prev_status: Some("open".to_string()),
            prev_objective_key: Some("spot:a".to_string()),
            prev_requested_at: 100.0,
            now_status: Some("closed".to_string()),
            now_objective_key: Some("spot:a".to_string()),
            now_requested_at: 100.0,
            now_suspended_for: Some("stock:shots".to_string()),
            now_last_reason: None,
            now_reason: None,
            has_party_id: false,
            has_bg_party_id: false,
            next_activity: None,
        });
        assert!(trace.changed);
        assert_eq!(trace.close_reason.as_deref(), Some("supply_pause"));
        assert_eq!(trace.open_reason, None);
    }

    #[test]
    fn activation_placement_geometry_and_nan_safety() {
        let loc = GeoLoc {
            loc_x: 0.0,
            loc_y: 0.0,
            loc_z: 0.0,
        };
        let from = GeoLoc {
            loc_x: 120.0,
            loc_y: 0.0,
            loc_z: 0.0,
        };
        let steps = activation_place_road_steps(loc, from);
        assert_eq!(steps.len(), 12);
        assert_eq!(steps[0].loc_x, 10.0);
        assert_eq!(steps[11].loc_x, 120.0);

        let rallies = vec![
            GeoLoc {
                loc_x: 500.0,
                loc_y: 0.0,
                loc_z: 0.0,
            },
            GeoLoc {
                loc_x: 100.0,
                loc_y: 0.0,
                loc_z: 0.0,
            },
            GeoLoc {
                loc_x: f64::NAN,
                loc_y: 0.0,
                loc_z: 0.0,
            },
        ];
        assert_eq!(activation_place_rally_indices(&rallies, loc), vec![1, 0]);
        assert!(activation_place_group_valid(
            loc,
            &[Some(from)],
            200.0
        ));
        assert!(!activation_place_group_valid(
            loc,
            &[Some(from)],
            50.0
        ));

        // Raid placement without a finite source must not recover to "spot".
        let raid_plan_base = ResolvePlanInput {
            fixed: false,
            summoned: false,
            has_road_from: false,
            road_from_landing: false,
            in_start_town: false,
            road_dist_from_start: 0.0,
            raid: true,
            on_held_spot: false,
            group: false,
            around_lead: false,
            finite_source: false,
            finite_road_from: false,
            has_placement_radius_opt: false,
            placement_radius_opt: 0.0,
            min_player_distance: 200.0,
            config_placement_radius: 600.0,
        };
        assert_eq!(
            activation_place_resolve_plan(&raid_plan_base).recovery_kind,
            None
        );
        assert_eq!(
            activation_place_resolve_plan(&ResolvePlanInput {
                finite_source: true,
                ..raid_plan_base
            })
            .recovery_kind
            .as_deref(),
            Some("spot")
        );
    }

    #[test]
    fn craft_material_camps_and_review_key() {
        let existing = vec![CampRow {
            spot_id: "b".to_string(),
            npc_id: 1.0,
            item_id: 10.0,
            source_kind: "drop".to_string(),
            rate: 0.5,
            npc_level: 60.0,
            forecast_known: false,
        }];
        let incoming = vec![
            CampRow {
                spot_id: "a".to_string(),
                npc_id: 2.0,
                item_id: 10.0,
                source_kind: "drop".to_string(),
                rate: 0.2,
                npc_level: 60.0,
                forecast_known: true,
            },
            CampRow {
                spot_id: "b".to_string(),
                npc_id: 1.0,
                item_id: 10.0,
                source_kind: "drop".to_string(),
                rate: 0.8,
                npc_level: 60.0,
                forecast_known: false,
            },
        ];
        let merged = craft_party_merge_sort_camps(&existing, &incoming, MAX_CAMPS);
        assert_eq!(merged[0].spot_id, "a");
        assert_eq!(merged[1].spot_id, "b");
        assert_eq!(merged[1].rate, 0.8);

        let key = craft_party_review_key(&CraftReviewKeyInput {
            level: 65.0,
            class_id: Some(8.0),
            spoil_skill_level: 0.0,
            build_fact: None,
            excluded_spot_ids: vec!["z".to_string(), "a".to_string()],
            economic_hunt: false,
            max_target_level: Some(69.0),
            is_party_ground: false,
            spots_len: 40,
            attempts: 0.0,
        });
        assert!(key > 0);

        // ASCII case-insensitive primary + lowercase-before-uppercase secondary spot sort.
        let tie_rows: Vec<CampRow> = ["Ab", "aB", "Spot_b", "spot_a", "A", "a"]
            .into_iter()
            .map(|spot_id| CampRow {
                spot_id: spot_id.to_string(),
                npc_id: 1.0,
                item_id: 10.0,
                source_kind: "drop".to_string(),
                rate: 0.5,
                npc_level: 60.0,
                forecast_known: true,
            })
            .collect();
        let sorted = craft_party_merge_sort_camps(&tie_rows, &[], 10);
        let spot_ids: Vec<&str> = sorted.iter().map(|r| r.spot_id.as_str()).collect();
        assert_eq!(spot_ids, vec!["a", "A", "aB", "Ab", "spot_a", "Spot_b"]);

        let sel = craft_party_select_core_indices(
            &[
                SelectCoreCandidate {
                    character_id: 1.0,
                    eligible: true,
                    is_open_material: true,
                    spot_id: Some("s1".to_string()),
                    level: 55.0,
                },
                SelectCoreCandidate {
                    character_id: 2.0,
                    eligible: true,
                    is_open_material: false,
                    spot_id: None,
                    level: 56.0,
                },
                SelectCoreCandidate {
                    character_id: 1.0,
                    eligible: true,
                    is_open_material: true,
                    spot_id: Some("s1".to_string()),
                    level: 57.0,
                },
            ],
            4.0,
            5.0,
        );
        assert_eq!(sel.core_indices, vec![2]);
        assert_eq!(sel.deduped_indices, vec![2, 1]);
    }

    #[test]
    fn inv_summary_complete_and_merge() {
        let plan = inv_summary_complete_plan(&CompleteInstancesInput {
            amount: 2.0,
            has_equipped_slots: true,
            equipped_slots: vec![4.0, 5.0],
            instances: vec![CompleteInstanceInput {
                equipped: true,
                slot: 4.0,
                enchant: 6.0,
            }],
        });
        assert_eq!(plan.enchant, None);
        assert_eq!(plan.rows.len(), 2);
        assert_eq!(plan.rows[0].source_index, 0);
        assert_eq!(plan.rows[0].slot, 4.0);
        assert_eq!(plan.rows[0].enchant, 6.0);
        assert_eq!(plan.rows[1].source_index, -1);
        assert!(plan.rows[1].equipped);
        assert_eq!(plan.rows[1].slot, 5.0);
        assert_eq!(plan.rows[1].enchant, 0.0);

        let merged = inv_summary_merge_bag_change(
            &BagChangeInput {
                bag_changed: true,
                has_changed_ids: true,
                changed_item_ids: vec![57.0, -0.0],
                removed_item_ids: vec![10.0],
            },
            &BagChangeInput {
                bag_changed: true,
                has_changed_ids: true,
                changed_item_ids: vec![0.0, 99.0],
                removed_item_ids: vec![10.0, 20.0],
            },
        );
        assert!(merged.bag_changed);
        assert!(merged.include_changed);
        assert_eq!(merged.changed_item_ids.len(), 3);
        assert_eq!(merged.removed_item_ids, vec![10.0, 20.0]);
    }
}
