//! Pure clan equipment goal priority, slot matching, member selection with
//! hysteresis, and goal state progression.

mod roster;
pub use roster::equipment_roster;

use std::collections::HashSet;

use crate::{f64_cmp_asc, f64_cmp_desc, f64_key, finite_or};
use crate::raid_failure::format_js_number;

#[inline]
pub fn grade_rank(grade: &str) -> u32 {
    match grade.trim().to_ascii_lowercase().as_str() {
        "d" => 1,
        "c" => 2,
        "b" => 3,
        "a" => 4,
        "s" => 5,
        _ => 0,
    }
}

#[inline]
pub fn role_priority(role: &str) -> f64 {
    match role {
        "tank" => 45.0,
        "healer" => 40.0,
        "buffer" => 20.0,
        "dps" | "mage" => 8.0,
        "crafter" | "spoiler" => 4.0,
        _ => 0.0,
    }
}

#[inline]
pub fn slot_matches(left: i32, right: i32) -> bool {
    left == right
        || ((left == 7 || left == 14) && (right == 7 || right == 14))
        || (left == 15 && (right == 10 || right == 11))
}

#[inline]
pub fn is_acquisition_plan(status: &str, target_self_id: f64, target_slot: f64) -> bool {
    matches!(status, "active" | "component_ready" | "ready_to_craft")
        && finite_or(target_self_id, 0.0) > 0.0
        && finite_or(target_slot, 0.0) > 0.0
}

#[inline]
pub fn route_for(strategy: &str) -> &'static str {
    match strategy {
        "craft" => "craft",
        "market" => "market",
        "direct_drop" => "farm",
        _ => "prepare",
    }
}

/// Tie-breaking priority of an acquisition plan (status tier + cheaper effort bonus).
pub fn plan_priority(status: &str, effort: f64) -> f64 {
    let status_prio = match status {
        "ready_to_craft" => 500.0,
        "component_ready" => 450.0,
        "active" => 400.0,
        "blocked" => 300.0,
        _ => 0.0,
    };
    let clean_effort = finite_or(effort, 0.0).max(0.0);
    status_prio + (40.0 - (clean_effort / 25.0).min(40.0)).max(0.0)
}

/// Equipped item summary passed into `equipment_priority`.
#[derive(Clone, Debug)]
pub struct EquippedItemSummary {
    pub slots: Vec<i32>,
    pub rank: u32,
}

/// Computes equipment-debt priority score for a member + plan pair.
pub fn equipment_priority(
    equipped: &[EquippedItemSummary],
    target_slot: i32,
    target_grade: &str,
    plan_status: &str,
    role: &str,
) -> f64 {
    let target_rank = grade_rank(target_grade) as i64;
    let mut current_target_rank: i64 = 0;
    let mut overall_strength: i64 = 0;
    let mut has_matching_slot = false;

    for item in equipped {
        let rank = item.rank as i64;
        overall_strength += rank;
        let mut matched = false;
        for &slot in &item.slots {
            if slot_matches(slot, target_slot) {
                matched = true;
                if slot > 0 {
                    has_matching_slot = true;
                }
            }
        }
        if matched && rank > current_target_rank {
            current_target_rank = rank;
        }
    }

    let expected_strength = target_rank.max(1) * 8;
    let overall_debt = (expected_strength - overall_strength).max(0);
    let target_debt = (target_rank - current_target_rank).max(1);
    let readiness = match plan_status {
        "ready_to_craft" => 24.0,
        "component_ready" => 14.0,
        "active" => 8.0,
        "blocked" => -100.0,
        _ => 0.0,
    };
    (target_debt as f64) * 100.0
        + (overall_debt as f64) * 5.0
        + if has_matching_slot { 0.0 } else { 20.0 }
        + role_priority(role)
        + readiness
}

pub fn goal_key(clan_id: f64, member_id: f64, item_id: f64, slot: f64) -> String {
    format!(
        "clan-equipment:{}:{}:{}:{}",
        format_js_number(finite_or(clan_id, 0.0)),
        format_js_number(finite_or(member_id, 0.0)),
        format_js_number(finite_or(item_id, 0.0)),
        format_js_number(finite_or(slot, 0.0)),
    )
}

#[derive(Clone, Debug)]
pub struct EquipmentCandidate {
    pub index: u32,
    pub member_id: f64,
    pub level: f64,
    pub eligible_pool: bool,
    pub target_self_id: f64,
    pub target_slot_raw: f64,
    pub plan_status: String,
    pub plan_effort: f64,
    pub target_slot: i32,
    pub target_grade: String,
    pub role: String,
    pub equipped: Vec<EquippedItemSummary>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TargetMemberSelection {
    pub index: u32,
    pub priority: f64,
    pub preserved: bool,
    pub rotated: bool,
    pub previous_member_id: Option<f64>,
}

/// Selects the highest-priority clan equipment beneficiary with +30 hysteresis
/// preservation for an active, unfulfilled previous beneficiary.
pub fn select_target_member(
    candidates: &[EquipmentCandidate],
    previous_member_id: f64,
    previous_goal_completed: bool,
    previous_fulfilled: bool,
) -> Option<TargetMemberSelection> {
    let prev_id = finite_or(previous_member_id, 0.0);

    let mut ranked: Vec<(usize, f64, f64)> = Vec::new();
    for (idx, c) in candidates.iter().enumerate() {
        let valid_plan = is_acquisition_plan(&c.plan_status, c.target_self_id, c.target_slot_raw);
        if !c.eligible_pool || !valid_plan {
            continue;
        }
        let prio = equipment_priority(
            &c.equipped,
            c.target_slot,
            &c.target_grade,
            &c.plan_status,
            &c.role,
        );
        let plan_prio = plan_priority(&c.plan_status, c.plan_effort);
        ranked.push((idx, prio, plan_prio));
    }
    if ranked.is_empty() {
        return None;
    }

    ranked.sort_by(|a, b| {
        let ca = &candidates[a.0];
        let cb = &candidates[b.0];
        f64_cmp_desc(a.1, b.1)
            .then_with(|| f64_cmp_desc(a.2, b.2))
            .then_with(|| f64_cmp_asc(finite_or(ca.level, 0.0), finite_or(cb.level, 0.0)))
            .then_with(|| f64_cmp_asc(finite_or(ca.member_id, 0.0), finite_or(cb.member_id, 0.0)))
    });

    let (best_idx, best_prio, _) = ranked[0];
    let best = &candidates[best_idx];

    if let Some(prev) = candidates
        .iter()
        .find(|c| finite_or(c.member_id, 0.0) == prev_id)
    {
        let prev_valid =
            is_acquisition_plan(&prev.plan_status, prev.target_self_id, prev.target_slot_raw);
        if prev_valid
            && prev.plan_status != "blocked"
            && !previous_goal_completed
            && !previous_fulfilled
        {
            let prev_prio = equipment_priority(
                &prev.equipped,
                prev.target_slot,
                &prev.target_grade,
                &prev.plan_status,
                &prev.role,
            );
            if finite_or(best.member_id, 0.0) == prev_id || prev_prio + 30.0 >= best_prio {
                return Some(TargetMemberSelection {
                    index: prev.index,
                    priority: prev_prio,
                    preserved: true,
                    rotated: false,
                    previous_member_id: None,
                });
            }
        }
    }

    let best_id = finite_or(best.member_id, 0.0);
    Some(TargetMemberSelection {
        index: best.index,
        priority: best_prio,
        preserved: false,
        rotated: prev_id > 0.0 && prev_id != best_id,
        previous_member_id: if prev_id != 0.0 { Some(prev_id) } else { None },
    })
}

/// Checks whether any equipped item already satisfies `target_slot` with strictly higher rank.
pub fn has_higher_rank_in_slot(
    equipped: &[EquippedItemSummary],
    target_slot: i32,
    target_rank: u32,
) -> bool {
    if target_rank == 0 {
        return false;
    }
    equipped.iter().any(|item| {
        item.rank > target_rank && item.slots.iter().any(|&s| slot_matches(s, target_slot))
    })
}

/// Deduplicates positive assigned member IDs preserving first-seen order,
/// falling back to `[member_id]`.
pub fn normalize_assigned_member_ids(raw: &[f64], member_id: f64) -> Vec<f64> {
    if raw.is_empty() {
        return vec![member_id];
    }
    let mut out = Vec::with_capacity(raw.len());
    let mut seen: HashSet<u64> = HashSet::with_capacity(raw.len());
    for &v in raw {
        let n = finite_or(v, 0.0);
        if n != 0.0 && seen.insert(f64_key(n)) {
            out.push(n);
        }
    }
    out
}

#[inline]
pub fn goal_status_for_plan(plan_status: &str) -> &'static str {
    match plan_status {
        "blocked" => "blocked",
        "active" | "ready_to_craft" | "component_ready" => "executing",
        _ => "preparing",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_matching_and_priority() {
        assert!(slot_matches(7, 14));
        assert!(slot_matches(14, 7));
        assert!(slot_matches(15, 10));
        assert!(slot_matches(15, 11));
        assert!(!slot_matches(10, 15));

        assert!(plan_priority("ready_to_craft", 5000.0) > plan_priority("active", 0.0));
        assert!(plan_priority("active", 10.0) > plan_priority("active", 500.0));

        let prio_tank = equipment_priority(&[], 7, "c", "active", "tank");
        let prio_dps = equipment_priority(&[], 7, "c", "active", "dps");
        assert_eq!(prio_tank - prio_dps, 37.0);
    }

    #[test]
    fn selection_hysteresis_preserves_within_30() {
        let c1 = EquipmentCandidate {
            index: 0,
            member_id: 1.0,
            level: 35.0,
            eligible_pool: true,
            target_self_id: 100.0,
            target_slot_raw: 7.0,
            plan_status: "active".into(),
            plan_effort: 100.0,
            target_slot: 7,
            target_grade: "d".into(),
            role: "healer".into(), // role_priority 40
            equipped: vec![],
        };
        let c2 = EquipmentCandidate {
            index: 1,
            member_id: 2.0,
            level: 35.0,
            eligible_pool: true,
            target_self_id: 100.0,
            target_slot_raw: 7.0,
            plan_status: "active".into(),
            plan_effort: 100.0,
            target_slot: 7,
            target_grade: "d".into(),
            role: "tank".into(), // role_priority 45 (+5 over healer)
            equipped: vec![],
        };
        let sel = select_target_member(&[c1, c2], 1.0, false, false).unwrap();
        assert_eq!(sel.index, 0);
        assert!(sel.preserved);
    }
}
