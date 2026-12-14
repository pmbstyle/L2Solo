//! Pure clan operational member selection, level readiness, execution plan
//! candidate ordering, and goal/replan construction logic.

use std::collections::HashSet;

use crate::{f64_cmp_asc, f64_cmp_desc, f64_key, finite_or};

#[inline]
pub fn role_rank(role: &str) -> u8 {
    match role {
        "tank" => 0,
        "healer" => 1,
        "buffer" => 2,
        "dps" => 3,
        "mage" => 4,
        "crafter" => 5,
        "spoiler" => 6,
        _ => 9,
    }
}

#[derive(Clone, Debug)]
pub struct OperationMemberInput {
    pub id: f64,
    pub role: String,
    pub level: f64,
    pub available: bool,
}

/// Selects up to `clamp(limit, 1, 9)` available operation members, prioritizing
/// one tank, one healer, and one buffer before filling remaining slots by rank/level/id.
pub fn operation_members(members: &[OperationMemberInput], limit: f64, default_limit: f64) -> Vec<f64> {
    let mut ranked: Vec<&OperationMemberInput> = members.iter().filter(|m| m.available).collect();
    ranked.sort_by(|left, right| {
        role_rank(&left.role)
            .cmp(&role_rank(&right.role))
            .then_with(|| f64_cmp_desc(finite_or(left.level, 0.0), finite_or(right.level, 0.0)))
            .then_with(|| f64_cmp_asc(finite_or(left.id, 0.0), finite_or(right.id, 0.0)))
    });

    let max_members = finite_or(limit, default_limit).clamp(1.0, 9.0).ceil() as usize;
    let mut selected: Vec<f64> = Vec::with_capacity(max_members);
    let mut selected_ids: HashSet<u64> = HashSet::with_capacity(max_members);

    for role in ["tank", "healer", "buffer"] {
        if selected.len() >= max_members {
            break;
        }
        if let Some(entry) = ranked.iter().find(|c| {
            let id = finite_or(c.id, 0.0);
            c.role == role && !selected_ids.contains(&f64_key(id))
        }) {
            let id = finite_or(entry.id, 0.0);
            selected.push(id);
            selected_ids.insert(f64_key(id));
        }
    }

    for entry in ranked {
        if selected.len() >= max_members {
            break;
        }
        let id = finite_or(entry.id, 0.0);
        if selected_ids.insert(f64_key(id)) {
            selected.push(id);
        }
    }

    selected
}

/// Checks whether at least `min_members` available members cover tank, healer, and buffer roles.
pub fn has_ready_roles(members: &[OperationMemberInput], min_members: usize) -> bool {
    let mut avail = 0usize;
    let mut has_tank = false;
    let mut has_healer = false;
    let mut has_buffer = false;
    for m in members {
        if !m.available {
            continue;
        }
        avail += 1;
        match m.role.as_str() {
            "tank" => has_tank = true,
            "healer" => has_healer = true,
            "buffer" => has_buffer = true,
            _ => {}
        }
    }
    avail >= min_members && has_tank && has_healer && has_buffer
}

/// Minimum member level required for a target of `source_level` given `max_gap`.
#[inline]
pub fn operation_level_threshold(source_level: f64, max_gap: f64) -> f64 {
    let sl = finite_or(source_level, 1.0);
    let gap = finite_or(max_gap, 0.0).max(0.0);
    (sl - gap).floor().max(1.0)
}

/// Returns the reason code for an execution plan kind.
pub fn plan_reason(
    plan: &str,
    progress: f64,
    required: f64,
    market_offer: bool,
    leveling: bool,
) -> &'static str {
    match plan {
        "warehouse" => {
            if progress >= required {
                "goal_completed"
            } else {
                "warehouse_progress"
            }
        }
        "market" => {
            if market_offer {
                "market_offer_available"
            } else {
                "market_demand_open"
            }
        }
        "craft" => "craft_ready",
        "farm" => "party_ready",
        _ => {
            if leveling {
                "source_level_not_ready"
            } else {
                "party_not_ready"
            }
        }
    }
}

/// Returns ordered execution plan candidates honoring `avoid_plans`.
#[allow(clippy::too_many_arguments)]
pub fn plan_candidates(
    goal_type: &str,
    progress: f64,
    required: f64,
    warehouse: f64,
    market_offer: bool,
    market_demand_fresh: bool,
    craft_ready: bool,
    party_ready: bool,
    leveling: bool,
    avoid_plans: &[String],
) -> Vec<&'static str> {
    let avoided = |name: &str| avoid_plans.iter().any(|p| p == name);
    if progress >= required {
        return vec!["warehouse"];
    }
    if goal_type == "level" {
        if leveling {
            return vec!["prepare"];
        }
        return if avoided("warehouse") {
            vec!["prepare"]
        } else {
            vec!["warehouse", "prepare"]
        };
    }
    let mut ordered = Vec::with_capacity(5);
    if warehouse >= required && !avoided("warehouse") {
        ordered.push("warehouse");
    }
    if (market_offer || market_demand_fresh) && !avoided("market") {
        ordered.push("market");
    }
    if craft_ready && !avoided("craft") {
        ordered.push("craft");
    }
    if party_ready && !avoided("farm") {
        ordered.push("farm");
    }
    if !avoided("prepare") {
        ordered.push("prepare");
    }
    if ordered.is_empty() {
        ordered.push("prepare");
    }
    ordered
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExecutionPlan {
    pub kind: &'static str,
    pub source_id: Option<f64>,
    pub beneficiary_id: Option<f64>,
    pub selected_at: f64,
    pub reason_code: &'static str,
}

#[allow(clippy::too_many_arguments)]
pub fn select_execution_plan(
    goal_type: &str,
    progress: f64,
    required: f64,
    warehouse: f64,
    market_offer: bool,
    market_demand_fresh: bool,
    craft_ready: bool,
    party_ready: bool,
    leveling: bool,
    source_npc_id: f64,
    beneficiary_id: f64,
    timestamp: f64,
    avoid_plans: &[String],
) -> ExecutionPlan {
    let plan = plan_candidates(
        goal_type,
        progress,
        required,
        warehouse,
        market_offer,
        market_demand_fresh,
        craft_ready,
        party_ready,
        leveling,
        avoid_plans,
    )[0];
    let src = finite_or(source_npc_id, 0.0);
    let ben = finite_or(beneficiary_id, 0.0);
    ExecutionPlan {
        kind: plan,
        source_id: if plan == "farm" && src != 0.0 {
            Some(src)
        } else {
            None
        },
        beneficiary_id: if ben != 0.0 { Some(ben) } else { None },
        selected_at: timestamp,
        reason_code: plan_reason(plan, progress, required, market_offer, leveling),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GoalShape {
    pub goal_type: &'static str,
    pub target_level: Option<f64>,
    pub target_item_id: Option<f64>,
    pub target_item_name: Option<String>,
    pub target_source_level: Option<f64>,
    pub required: f64,
    pub progress: f64,
    pub warehouse: f64,
    pub market_offer: bool,
    pub market_demand_fresh: bool,
    pub craft_ready: bool,
    pub party_ready: bool,
    pub leveling: bool,
    pub source_npc_id: f64,
    pub beneficiary_id: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn build_goal_shape(
    clan_level: f64,
    leveling_target_level: f64,
    leveling_progress: f64,
    required_raw: f64,
    has_required: bool,
    progress_raw: f64,
    warehouse_raw: f64,
    item_id: f64,
    item_name: Option<&str>,
    source_level: f64,
    market_offer: bool,
    market_demand_fresh: bool,
    craft_ready: bool,
    party_ready: bool,
    source_npc_id: f64,
    beneficiary_id: f64,
) -> GoalShape {
    let level = finite_or(clan_level, 0.0);
    let ltl = finite_or(leveling_target_level, 0.0);
    if ltl > 0.0 {
        let required = ltl.max(1.0);
        let progress = finite_or(leveling_progress, 0.0).max(0.0).min(required);
        return GoalShape {
            goal_type: "level",
            target_level: Some(required),
            target_item_id: None,
            target_item_name: None,
            target_source_level: None,
            required,
            progress,
            warehouse: 0.0,
            market_offer: false,
            market_demand_fresh: false,
            craft_ready: false,
            party_ready: false,
            leveling: true,
            source_npc_id: finite_or(source_npc_id, 0.0),
            beneficiary_id: 0.0,
        };
    }
    if level <= 1.0 {
        let required = finite_or(required_raw, 0.0).max(1.0);
        let progress = finite_or(progress_raw, 0.0).max(0.0).min(required);
        return GoalShape {
            goal_type: "level",
            target_level: Some(level + 1.0),
            target_item_id: None,
            target_item_name: None,
            target_source_level: None,
            required,
            progress,
            warehouse: finite_or(warehouse_raw, 0.0),
            market_offer: false,
            market_demand_fresh: false,
            craft_ready: false,
            party_ready: false,
            leveling: false,
            source_npc_id: 0.0,
            beneficiary_id: 0.0,
        };
    }
    let req_val = if has_required {
        finite_or(required_raw, 1.0)
    } else {
        1.0
    };
    let required = req_val.max(1.0);
    let progress = finite_or(progress_raw, 0.0).max(0.0).min(required);
    let sl = finite_or(source_level, 0.0);
    let name = match item_name {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => "Blood Mark".to_string(),
    };
    GoalShape {
        goal_type: "item",
        target_level: None,
        target_item_id: Some(finite_or(item_id, 0.0)),
        target_item_name: Some(name),
        target_source_level: if sl > 0.0 { Some(sl) } else { None },
        required,
        progress,
        warehouse: finite_or(warehouse_raw, 0.0),
        market_offer,
        market_demand_fresh,
        craft_ready,
        party_ready,
        leveling: false,
        source_npc_id: finite_or(source_npc_id, 0.0),
        beneficiary_id: finite_or(beneficiary_id, 0.0),
    }
}

/// Deduplicates and retains up to the last 8 non-empty reason codes.
pub fn merge_replan_reasons(existing: &[String], added: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for code in existing {
        if !code.is_empty() && seen.insert(code.as_str()) {
            out.push(code.clone());
        }
    }
    if let Some(code) = added {
        if !code.is_empty() && seen.insert(code) {
            out.push(code.to_string());
        }
    }
    if out.len() > 8 {
        out.drain(0..(out.len() - 8));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operation_members_prioritizes_trinity_and_caps() {
        let members = vec![
            OperationMemberInput {
                id: 10.0,
                role: "dps".into(),
                level: 50.0,
                available: true,
            },
            OperationMemberInput {
                id: 11.0,
                role: "tank".into(),
                level: 40.0,
                available: true,
            },
            OperationMemberInput {
                id: 12.0,
                role: "healer".into(),
                level: 41.0,
                available: true,
            },
            OperationMemberInput {
                id: 13.0,
                role: "buffer".into(),
                level: 42.0,
                available: true,
            },
            OperationMemberInput {
                id: 14.0,
                role: "tank".into(),
                level: 45.0,
                available: false,
            },
        ];
        assert!(has_ready_roles(&members, 3));
        assert_eq!(operation_members(&members, 3.0, 9.0), vec![11.0, 12.0, 13.0]);
        assert_eq!(
            operation_members(&members, 9.0, 9.0),
            vec![11.0, 12.0, 13.0, 10.0]
        );
    }

    #[test]
    fn plan_candidate_priority_and_avoid() {
        assert_eq!(
            plan_candidates("item", 0.0, 1.0, 0.0, true, false, true, true, false, &[]),
            vec!["market", "craft", "farm", "prepare"]
        );
        assert_eq!(
            plan_candidates(
                "item",
                0.0,
                1.0,
                0.0,
                true,
                false,
                true,
                true,
                false,
                &["market".into()]
            ),
            vec!["craft", "farm", "prepare"]
        );
        assert_eq!(
            plan_candidates("item", 1.0, 1.0, 0.0, false, false, false, false, false, &[]),
            vec!["warehouse"]
        );
    }
}
