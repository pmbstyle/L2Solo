#![forbid(unsafe_code)]
//! Pure-safe domain kernels for `ClanPartyService`:
//! - operation roster composition and readiness evaluation
//! - support-party reclaim selection (autonomous role-reclaim and player-order reclaim)
//! - operation roster refresh diffing
//! - support clan-join and guest-slot planning
//! - clan farm-operation gate, fight parameter hydration, and completion outcomes.

use std::collections::{HashMap, HashSet};

use crate::{f64_cmp_asc, f64_cmp_desc, finite_or};

pub const SUPPORT_ROLES: [&str; 3] = ["tank", "healer", "buffer"];

#[inline]
fn f64_key(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

#[inline]
fn fmt_js_num(v: f64) -> String {
    let clean = finite_or(v, 0.0);
    let normalized = if clean == 0.0 { 0.0 } else { clean };
    if normalized.fract() == 0.0 && normalized.abs() < (i64::MAX as f64) {
        format!("{}", normalized as i64)
    } else {
        format!("{normalized}")
    }
}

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

#[derive(Clone, Debug, PartialEq)]
pub struct MemberInput {
    pub id: f64,
    pub role: String,
    pub level: f64,
    pub available: bool,
    pub phase: String,
    pub party_id: String,
    pub clan_id: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PartyStatusInput {
    pub party_id: String,
    pub active: bool,
    pub protected: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OperationRosterResult {
    pub selected: Vec<f64>,
    pub clan_member_ids: Vec<f64>,
    pub guest_member_ids: Vec<f64>,
    pub ready: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RefreshRosterResult {
    pub changed: bool,
    pub projected: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClanGateResult {
    pub skip_reason: Option<String>,
    pub mode_player_controlled: bool,
    pub goal_player_controlled: bool,
    pub needs_roster_prep: bool,
    pub operation_key: String,
    pub target_npc_id: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FightParamsResult {
    pub killer_level: f64,
    pub target_npc_id: f64,
    pub spot_avg_level: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompletionOutcomeResult {
    pub total_drops: f64,
    pub reward_amount: f64,
    pub should_advance_level_2: bool,
    pub demand_key: String,
    pub advanced: Option<bool>,
}

/// Minimum member level required for a target of `source_level` given `max_gap`.
#[inline]
pub fn operation_level_threshold(source_level: f64, max_gap: f64) -> f64 {
    let sl = finite_or(source_level, 1.0);
    let gap = finite_or(max_gap, 0.0).max(0.0);
    (sl - gap).floor().max(1.0)
}

/// Selects up to `clamp(limit, 1, 9)` available operation members, prioritizing
/// one tank, one healer, and one buffer before filling remaining slots by rank/level/id.
pub fn select_operation_members(members: &[&MemberInput], max_members: f64) -> Vec<f64> {
    let mut ranked: Vec<&MemberInput> = members.iter().copied().filter(|m| m.available).collect();
    ranked.sort_by(|left, right| {
        role_rank(&left.role)
            .cmp(&role_rank(&right.role))
            .then_with(|| f64_cmp_desc(finite_or(left.level, 0.0), finite_or(right.level, 0.0)))
            .then_with(|| f64_cmp_asc(finite_or(left.id, 0.0), finite_or(right.id, 0.0)))
    });

    let cap = finite_or(max_members, 9.0).clamp(1.0, 9.0).ceil() as usize;
    let mut selected: Vec<f64> = Vec::with_capacity(cap);
    let mut selected_ids: HashSet<u64> = HashSet::with_capacity(cap);

    for role in SUPPORT_ROLES {
        if selected.len() >= cap {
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
        if selected.len() >= cap {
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
pub fn has_ready_roles(members: &[&MemberInput], min_members: usize) -> bool {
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

fn missing_support_roles(members: &[&MemberInput]) -> Vec<&'static str> {
    let mut has_tank = false;
    let mut has_healer = false;
    let mut has_buffer = false;
    for m in members {
        match m.role.as_str() {
            "tank" => has_tank = true,
            "healer" => has_healer = true,
            "buffer" => has_buffer = true,
            _ => {}
        }
    }
    let mut missing = Vec::with_capacity(3);
    if !has_tank {
        missing.push("tank");
    }
    if !has_healer {
        missing.push("healer");
    }
    if !has_buffer {
        missing.push("buffer");
    }
    missing
}

fn eligible_clan_members<'a>(
    clan_members: &'a [MemberInput],
    player_controlled: bool,
    source_level: f64,
    max_target_level_gap: f64,
) -> Vec<&'a MemberInput> {
    if player_controlled {
        return clan_members.iter().collect();
    }
    let min_level = operation_level_threshold(source_level, max_target_level_gap);
    clan_members
        .iter()
        .filter(|m| finite_or(m.level, 0.0) >= min_level)
        .collect()
}

struct InternalRoster<'a> {
    result: OperationRosterResult,
    selected_members: Vec<&'a MemberInput>,
}

#[allow(clippy::too_many_arguments)]
fn compute_operation_roster<'a>(
    clan_members: &'a [MemberInput],
    assigned_ids: &[f64],
    guests: &[&'a MemberInput],
    player_controlled: bool,
    source_level: f64,
    max_target_level_gap: f64,
    max_members: f64,
    min_members: usize,
    allow_role_fallback: bool,
) -> InternalRoster<'a> {
    let mut member_by_id: HashMap<u64, &'a MemberInput> = HashMap::with_capacity(clan_members.len());
    for m in clan_members {
        member_by_id.entry(f64_key(finite_or(m.id, 0.0))).or_insert(m);
    }

    let mut guest_by_id: HashMap<u64, &'a MemberInput> = HashMap::with_capacity(guests.len());
    for g in guests {
        guest_by_id.insert(f64_key(finite_or(g.id, 0.0)), *g);
    }

    let candidates: Vec<&'a MemberInput> = if !assigned_ids.is_empty() {
        assigned_ids
            .iter()
            .filter_map(|id| member_by_id.get(&f64_key(finite_or(*id, 0.0))).copied())
            .collect()
    } else {
        eligible_clan_members(clan_members, player_controlled, source_level, max_target_level_gap)
    };

    let mut pool: Vec<&'a MemberInput> = Vec::with_capacity(candidates.len() + guests.len());
    pool.extend(candidates);
    pool.extend(guests.iter().copied());

    let selected = select_operation_members(&pool, max_members);

    let mut selected_members: Vec<&'a MemberInput> = Vec::with_capacity(selected.len());
    let mut clan_member_ids: Vec<f64> = Vec::with_capacity(selected.len());
    let mut guest_member_ids: Vec<f64> = Vec::with_capacity(selected.len());

    for &id in &selected {
        let key = f64_key(finite_or(id, 0.0));
        if let Some(&m) = member_by_id.get(&key) {
            selected_members.push(m);
            clan_member_ids.push(id);
        } else {
            if let Some(&g) = guest_by_id.get(&key) {
                selected_members.push(g);
            }
            guest_member_ids.push(id);
        }
    }

    let ready = selected.len() >= min_members
        && (player_controlled
            || allow_role_fallback
            || has_ready_roles(&selected_members, min_members));

    InternalRoster {
        result: OperationRosterResult {
            selected,
            clan_member_ids,
            guest_member_ids,
            ready,
        },
        selected_members,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn operation_roster(
    clan_members: &[MemberInput],
    assigned_ids: &[f64],
    guests: &[MemberInput],
    player_controlled: bool,
    source_level: f64,
    max_target_level_gap: f64,
    max_members: f64,
    min_members: usize,
    allow_role_fallback: bool,
) -> OperationRosterResult {
    let guest_refs: Vec<&MemberInput> = guests.iter().collect();
    compute_operation_roster(
        clan_members,
        assigned_ids,
        &guest_refs,
        player_controlled,
        source_level,
        max_target_level_gap,
        max_members,
        min_members,
        allow_role_fallback,
    )
    .result
}

/// Computes the ordered list of active background party IDs to dissolve.
pub fn plan_reclaim_parties(
    player_controlled: bool,
    assigned_ids: &[f64],
    members: &[MemberInput],
    parties: &[PartyStatusInput],
) -> Vec<String> {
    let party_map: HashMap<&str, &PartyStatusInput> = parties
        .iter()
        .map(|p| (p.party_id.as_str(), p))
        .collect();

    if player_controlled {
        let assigned: HashSet<u64> = assigned_ids
            .iter()
            .map(|id| f64_key(finite_or(*id, 0.0)))
            .collect();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut out = Vec::new();
        for m in members {
            let id_key = f64_key(finite_or(m.id, 0.0));
            if !assigned.contains(&id_key) || m.party_id.is_empty() {
                continue;
            }
            let pid = m.party_id.as_str();
            if !seen.insert(pid) {
                continue;
            }
            if party_map.get(pid).is_some_and(|p| p.active) {
                out.push(m.party_id.clone());
            }
        }
        return out;
    }

    let mut ready_roles: HashSet<&str> = HashSet::new();
    for m in members {
        if m.available {
            ready_roles.insert(m.role.as_str());
        }
    }

    let mut selected_party_ids: Vec<String> = Vec::new();
    let mut selected_set: HashSet<&str> = HashSet::new();

    for role in SUPPORT_ROLES {
        if ready_roles.contains(role) {
            continue;
        }
        let mut role_candidates: Vec<&MemberInput> = members
            .iter()
            .filter(|m| m.phase == "cold" && !m.party_id.is_empty() && m.role == role)
            .collect();
        role_candidates.sort_by(|left, right| {
            f64_cmp_desc(finite_or(left.level, 0.0), finite_or(right.level, 0.0))
                .then_with(|| f64_cmp_asc(finite_or(left.id, 0.0), finite_or(right.id, 0.0)))
        });

        if let Some(candidate) = role_candidates.into_iter().find(|m| {
            let pid = m.party_id.as_str();
            !selected_set.contains(pid)
                && party_map
                    .get(pid)
                    .is_some_and(|p| p.active && !p.protected)
        }) {
            selected_set.insert(candidate.party_id.as_str());
            selected_party_ids.push(candidate.party_id.clone());
        }
    }

    selected_party_ids
}

/// Computes the refreshed `assignedMemberIds` roster and whether it changed.
pub fn plan_refresh_roster(
    assigned_ids: &[f64],
    player_controlled: bool,
    clan_members: &[MemberInput],
    source_level: f64,
    max_target_level_gap: f64,
    max_members: f64,
) -> RefreshRosterResult {
    let mut assigned: Vec<f64> = assigned_ids.to_vec();
    assigned.sort_by(|a, b| f64_cmp_asc(*a, *b));

    if player_controlled && !assigned.is_empty() {
        return RefreshRosterResult {
            changed: false,
            projected: assigned,
        };
    }

    let eligible = eligible_clan_members(
        clan_members,
        player_controlled,
        source_level,
        max_target_level_gap,
    );
    let eligible_ids: HashSet<u64> = eligible
        .iter()
        .filter_map(|m| {
            let id = m.id;
            if id == 0.0 || id.is_nan() {
                None
            } else {
                Some(f64_key(id))
            }
        })
        .collect();

    let retained: Vec<f64> = assigned
        .iter()
        .copied()
        .filter(|id| eligible_ids.contains(&f64_key(*id)))
        .collect();

    let available = select_operation_members(&eligible, max_members);
    let available_set: HashSet<u64> = available.iter().map(|id| f64_key(*id)).collect();

    let cap = finite_or(max_members, 9.0).max(0.0).floor() as usize;
    let mut projected: Vec<f64> = Vec::with_capacity(available.len() + retained.len());
    projected.extend(available);
    for id in retained {
        if !available_set.contains(&f64_key(id)) {
            projected.push(id);
        }
    }
    projected.truncate(cap);
    projected.sort_by(|a, b| f64_cmp_asc(*a, *b));

    let changed = assigned.len() != projected.len()
        || assigned
            .iter()
            .zip(projected.iter())
            .any(|(a, b)| f64_key(*a) != f64_key(*b));

    RefreshRosterResult { changed, projected }
}

/// Computes candidate IDs (`clan_id == 0`) to try joining to cover missing support roles.
#[allow(clippy::too_many_arguments)]
pub fn plan_support_joins(
    clan_members: &[MemberInput],
    assigned_ids: &[f64],
    candidates: &[MemberInput],
    player_controlled: bool,
    source_level: f64,
    max_target_level_gap: f64,
    max_members: f64,
    min_members: usize,
) -> Vec<f64> {
    let base = compute_operation_roster(
        clan_members,
        assigned_ids,
        &[],
        player_controlled,
        source_level,
        max_target_level_gap,
        max_members,
        min_members,
        false,
    );
    let missing = missing_support_roles(&base.selected_members);
    let mut attempted: HashSet<u64> = HashSet::new();
    let mut join_ids = Vec::new();
    for role in missing {
        if let Some(candidate) = candidates.iter().find(|entry| {
            let cid = finite_or(entry.id, 0.0);
            finite_or(entry.clan_id, 0.0) == 0.0
                && entry.role == role
                && !attempted.contains(&f64_key(cid))
        }) {
            let cid = finite_or(candidate.id, 0.0);
            attempted.insert(f64_key(cid));
            join_ids.push(cid);
        }
    }
    join_ids
}

/// Selects guest candidates (missing support roles first, then headcount up to `min_members`)
/// and evaluates the resulting operation roster with `allow_role_fallback = true`.
#[allow(clippy::too_many_arguments)]
pub fn plan_guest_roster(
    clan_members: &[MemberInput],
    assigned_ids: &[f64],
    candidates: &[MemberInput],
    player_controlled: bool,
    source_level: f64,
    max_target_level_gap: f64,
    max_members: f64,
    min_members: usize,
) -> OperationRosterResult {
    let mut selected_guests: Vec<&MemberInput> = Vec::new();
    let mut guest_ids: HashSet<u64> = HashSet::new();
    let mut roster = compute_operation_roster(
        clan_members,
        assigned_ids,
        &selected_guests,
        player_controlled,
        source_level,
        max_target_level_gap,
        max_members,
        min_members,
        false,
    );

    let initial_missing = missing_support_roles(&roster.selected_members);
    for role in initial_missing {
        if let Some(candidate) = candidates.iter().find(|c| c.role == role) {
            let cid = f64_key(finite_or(candidate.id, 0.0));
            if guest_ids.insert(cid) {
                selected_guests.push(candidate);
                roster = compute_operation_roster(
                    clan_members,
                    assigned_ids,
                    &selected_guests,
                    player_controlled,
                    source_level,
                    max_target_level_gap,
                    max_members,
                    min_members,
                    false,
                );
            }
        }
    }

    for candidate in candidates {
        if roster.result.selected.len() >= min_members {
            break;
        }
        let cid = f64_key(finite_or(candidate.id, 0.0));
        if guest_ids.insert(cid) {
            selected_guests.push(candidate);
            roster = compute_operation_roster(
                clan_members,
                assigned_ids,
                &selected_guests,
                player_controlled,
                source_level,
                max_target_level_gap,
                max_members,
                min_members,
                false,
            );
        }
    }

    compute_operation_roster(
        clan_members,
        assigned_ids,
        &selected_guests,
        player_controlled,
        source_level,
        max_target_level_gap,
        max_members,
        min_members,
        true,
    )
    .result
}

/// Evaluates clan farm-operation gate eligibility and computes `operation_key` / `target_npc_id`.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_clan_gate(
    has_clan: bool,
    clan_id: f64,
    clan_level: f64,
    mode: &str,
    has_goal: bool,
    goal_type: &str,
    plan_kind: &str,
    controlled_by: &str,
    progress: f64,
    required: f64,
    party_id: &str,
    updated_at: f64,
    catastrophic_failures: f64,
    plan_source_id: f64,
    blood_mark_source_npc_id: f64,
) -> ClanGateResult {
    let mode_player_controlled = mode == "player_managed" && controlled_by == "player";
    let goal_player_controlled = controlled_by == "player";

    let skip_reason = if !has_clan || (!mode_player_controlled && finite_or(clan_level, 0.0) != 2.0) {
        Some("level_not_farmable".to_string())
    } else if !has_goal
        || goal_type != "item"
        || plan_kind != "farm"
        || finite_or(progress, 0.0) >= finite_or(required, 0.0)
    {
        Some("farm_goal_missing".to_string())
    } else {
        None
    };

    let operation_key = format!(
        "{}:farm:{}:{}",
        fmt_js_num(clan_id),
        fmt_js_num(updated_at),
        fmt_js_num(catastrophic_failures)
    );

    let source_id = finite_or(plan_source_id, 0.0);
    let target_npc_id = if source_id != 0.0 {
        source_id
    } else if goal_player_controlled {
        0.0
    } else {
        finite_or(blood_mark_source_npc_id, 0.0)
    };

    ClanGateResult {
        skip_reason,
        mode_player_controlled,
        goal_player_controlled,
        needs_roster_prep: party_id.is_empty(),
        operation_key,
        target_npc_id,
    }
}

/// Computes hydrated killer level (or clan fallback), target NPC id, and spot avg level.
pub fn operation_fight_params(
    operation_member_ids: &[f64],
    hydrated_levels: &[f64],
    clan_members: &[MemberInput],
    operation_target_npc_id: f64,
    goal_player_controlled: bool,
    blood_mark_source_npc_id: f64,
    goal_source_level: f64,
) -> FightParamsResult {
    let mut sum = 0.0;
    let mut count = 0usize;
    for &lvl in hydrated_levels {
        let l = finite_or(lvl, 0.0);
        if l > 0.0 {
            sum += l;
            count += 1;
        }
    }

    let average = if count > 0 {
        sum / (count as f64)
    } else {
        let mut clan_sum = 0.0;
        let mut clan_count = 0usize;
        for &id in operation_member_ids {
            let key = f64_key(finite_or(id, 0.0));
            if let Some(m) = clan_members
                .iter()
                .find(|m| f64_key(finite_or(m.id, 0.0)) == key)
            {
                let l = finite_or(m.level, 0.0);
                if l > 0.0 {
                    clan_sum += l;
                    clan_count += 1;
                }
            }
        }
        if clan_count > 0 {
            clan_sum / (clan_count as f64)
        } else {
            0.0
        }
    };

    let killer_level = average.round().max(1.0);
    let op_npc = finite_or(operation_target_npc_id, 0.0);
    let target_npc_id = if op_npc != 0.0 {
        op_npc
    } else if goal_player_controlled {
        0.0
    } else {
        finite_or(blood_mark_source_npc_id, 0.0)
    };
    let spot_avg_level = finite_or(goal_source_level, 60.0).max(1.0);

    FightParamsResult {
        killer_level,
        target_npc_id,
        spot_avg_level,
    }
}

/// Computes drop totals, Blood Mark reward, level-2 advancement eligibility, and demand key.
pub fn operation_completion_outcome(
    clan_id: f64,
    clan_level: f64,
    goal_player_controlled: bool,
    success: bool,
    blood_mark_item_id: f64,
    drop_self_ids: &[f64],
    drop_amounts: &[f64],
) -> CompletionOutcomeResult {
    let bm_id = finite_or(blood_mark_item_id, 0.0);
    let mut total_drops = 0.0;
    let mut reward_amount = 0.0;

    for (idx, &amt) in drop_amounts.iter().enumerate() {
        let amount = finite_or(amt, 0.0);
        total_drops += amount;
        let self_id = drop_self_ids
            .get(idx)
            .copied()
            .map(|v| finite_or(v, 0.0))
            .unwrap_or(0.0);
        if f64_key(self_id) == f64_key(bm_id) {
            reward_amount += amount;
        }
    }

    let should_advance_level_2 =
        !goal_player_controlled && success && reward_amount > 0.0 && finite_or(clan_level, 0.0) == 2.0;

    let demand_key = format!(
        "{}:level-{}:{}",
        fmt_js_num(clan_id),
        fmt_js_num(clan_level),
        fmt_js_num(blood_mark_item_id)
    );

    let advanced = if goal_player_controlled {
        Some(false)
    } else if success {
        Some(reward_amount > 0.0)
    } else {
        None
    };

    CompletionOutcomeResult {
        total_drops,
        reward_amount,
        should_advance_level_2,
        demand_key,
        advanced,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem(id: f64, role: &str, level: f64, phase: &str, party_id: &str, clan_id: f64) -> MemberInput {
        MemberInput {
            id,
            role: role.to_string(),
            level,
            available: phase == "cold" && party_id.is_empty(),
            phase: phase.to_string(),
            party_id: party_id.to_string(),
            clan_id,
        }
    }

    #[test]
    fn operation_roster_prioritizes_support_roles_and_splits_guests() {
        let clan_members = vec![
            mem(1.0, "tank", 60.0, "cold", "", 10.0),
            mem(2.0, "dps", 65.0, "cold", "", 10.0),
            mem(3.0, "healer", 50.0, "cold", "", 10.0), // below level threshold 55
            mem(4.0, "buffer", 58.0, "hot", "", 10.0),  // unavailable
        ];
        let guests = vec![
            mem(101.0, "healer", 60.0, "cold", "", 0.0),
            mem(102.0, "buffer", 60.0, "cold", "", 0.0),
        ];

        // Positive control: autonomous roster fills with eligible clan + guests and becomes ready
        let ok = operation_roster(
            &clan_members,
            &[],
            &guests,
            false,
            60.0,
            5.0,
            9.0,
            3,
            false,
        );
        assert!(ok.ready);
        assert_eq!(ok.clan_member_ids, vec![1.0, 2.0]);
        assert_eq!(ok.guest_member_ids, vec![101.0, 102.0]);
        assert_eq!(ok.selected, vec![1.0, 101.0, 102.0, 2.0]);

        // Negative control: without guests, missing healer & buffer -> not ready
        let not_ready = operation_roster(
            &clan_members,
            &[],
            &[],
            false,
            60.0,
            5.0,
            9.0,
            3,
            false,
        );
        assert!(!not_ready.ready);
        assert_eq!(not_ready.selected, vec![1.0, 2.0]);
    }

    #[test]
    fn operation_roster_player_controlled_ignores_level_gate_and_role_requirement() {
        let clan_members = vec![
            mem(10.0, "dps", 20.0, "cold", "", 5.0),
            mem(11.0, "dps", 21.0, "cold", "", 5.0),
            mem(12.0, "dps", 22.0, "cold", "", 5.0),
        ];
        // Positive control for player controlled
        let player_res = operation_roster(
            &clan_members,
            &[10.0, 11.0, 12.0],
            &[],
            true,
            60.0,
            5.0,
            9.0,
            3,
            false,
        );
        assert!(player_res.ready);
        assert_eq!(player_res.selected, vec![12.0, 11.0, 10.0]);

        // Negative control: same members under autonomous control fail level & role checks
        let auto_res = operation_roster(
            &clan_members,
            &[],
            &[],
            false,
            60.0,
            5.0,
            9.0,
            3,
            false,
        );
        assert!(!auto_res.ready);
        assert!(auto_res.selected.is_empty());
    }

    #[test]
    fn plan_reclaim_parties_handles_autonomous_and_player_orders() {
        let members = vec![
            mem(1.0, "tank", 60.0, "cold", "", 10.0),         // already available
            mem(2.0, "healer", 62.0, "cold", "p-prot", 10.0), // protected party
            mem(3.0, "healer", 59.0, "cold", "p-free", 10.0), // reclaimable
            mem(4.0, "buffer", 55.0, "cold", "p-free", 10.0), // same party already selected
            mem(5.0, "buffer", 50.0, "cold", "p-buf", 10.0),  // reclaimable
        ];
        let parties = vec![
            PartyStatusInput {
                party_id: "p-prot".to_string(),
                active: true,
                protected: true,
            },
            PartyStatusInput {
                party_id: "p-free".to_string(),
                active: true,
                protected: false,
            },
            PartyStatusInput {
                party_id: "p-buf".to_string(),
                active: true,
                protected: false,
            },
        ];

        // Autonomous mode skips protected p-prot, picks p-free for healer, then skips duplicate p-free and picks p-buf for buffer
        let auto_reclaim = plan_reclaim_parties(false, &[], &members, &parties);
        assert_eq!(auto_reclaim, vec!["p-free".to_string(), "p-buf".to_string()]);

        // Player-controlled order reclaims even protected parties for assigned members, deduplicated
        let player_reclaim = plan_reclaim_parties(true, &[2.0, 3.0, 4.0], &members, &parties);
        assert_eq!(
            player_reclaim,
            vec!["p-prot".to_string(), "p-free".to_string()]
        );

        // Negative control: inactive parties are never reclaimed
        let inactive_parties = vec![PartyStatusInput {
            party_id: "p-free".to_string(),
            active: false,
            protected: false,
        }];
        assert!(plan_reclaim_parties(false, &[], &members, &inactive_parties).is_empty());
    }

    #[test]
    fn plan_refresh_roster_detects_changes_and_preserves_player_assigned() {
        let members = vec![
            mem(1.0, "tank", 60.0, "cold", "", 10.0),
            mem(2.0, "healer", 60.0, "cold", "", 10.0),
            mem(3.0, "buffer", 60.0, "cold", "", 10.0),
            mem(4.0, "dps", 60.0, "hot", "", 10.0),
        ];
        let refreshed = plan_refresh_roster(&[1.0, 4.0, 999.0], false, &members, 60.0, 5.0, 9.0);
        assert!(refreshed.changed);
        assert_eq!(refreshed.projected, vec![1.0, 2.0, 3.0, 4.0]);

        // Unchanged roster
        let same = plan_refresh_roster(&[1.0, 2.0, 3.0, 4.0], false, &members, 60.0, 5.0, 9.0);
        assert!(!same.changed);

        // Player controlled with non-empty assigned stays unchanged
        let player = plan_refresh_roster(&[999.0, 1.0], true, &members, 60.0, 5.0, 9.0);
        assert!(!player.changed);
        assert_eq!(player.projected, vec![1.0, 999.0]);
    }

    #[test]
    fn plan_support_joins_and_guest_roster_follow_priority() {
        let clan_members = vec![
            mem(1.0, "tank", 60.0, "cold", "", 10.0),
            mem(2.0, "dps", 60.0, "cold", "", 10.0),
        ];
        let candidates = vec![
            mem(10.0, "healer", 60.0, "cold", "", 0.0),
            mem(11.0, "buffer", 60.0, "cold", "", 20.0), // already in another clan -> cannot join, can guest
            mem(12.0, "dps", 60.0, "cold", "", 0.0),
        ];

        let joins = plan_support_joins(&clan_members, &[], &candidates, false, 60.0, 5.0, 9.0, 3);
        assert_eq!(joins, vec![10.0]);

        // Suppose 10.0 joined the clan, now only 11.0 (in another clan) is candidate for guesting
        let mut updated_clan = clan_members.clone();
        updated_clan.push(mem(10.0, "healer", 60.0, "cold", "", 10.0));
        let post_join_candidates = vec![
            mem(11.0, "buffer", 60.0, "cold", "", 20.0),
            mem(12.0, "dps", 60.0, "cold", "", 0.0),
        ];
        let guest_roster = plan_guest_roster(
            &updated_clan,
            &[],
            &post_join_candidates,
            false,
            60.0,
            5.0,
            9.0,
            3,
        );
        assert!(guest_roster.ready);
        assert_eq!(guest_roster.clan_member_ids, vec![1.0, 10.0, 2.0]);
        assert_eq!(guest_roster.guest_member_ids, vec![11.0]);
    }

    #[test]
    fn clan_gate_fight_params_and_completion_outcome_match_js_semantics() {
        let gate_ok = evaluate_clan_gate(
            true,
            7.0,
            2.0,
            "autonomous",
            true,
            "item",
            "farm",
            "",
            0.0,
            1.0,
            "",
            12345.0,
            0.0,
            0.0,
            20172.0,
        );
        assert_eq!(gate_ok.skip_reason, None);
        assert_eq!(gate_ok.operation_key, "7:farm:12345:0");
        assert_eq!(gate_ok.target_npc_id, 20172.0);
        assert!(gate_ok.needs_roster_prep);

        let gate_skip = evaluate_clan_gate(
            true,
            7.0,
            3.0,
            "autonomous",
            true,
            "item",
            "farm",
            "",
            0.0,
            1.0,
            "",
            12345.0,
            0.0,
            0.0,
            20172.0,
        );
        assert_eq!(gate_skip.skip_reason.as_deref(), Some("level_not_farmable"));

        let clan_members = vec![mem(1.0, "tank", 58.0, "cold", "", 7.0), mem(2.0, "dps", 62.0, "cold", "", 7.0)];
        let params_hydrated = operation_fight_params(
            &[1.0, 2.0],
            &[61.0, 62.0],
            &clan_members,
            0.0,
            false,
            20172.0,
            60.0,
        );
        assert_eq!(params_hydrated.killer_level, 62.0);
        assert_eq!(params_hydrated.target_npc_id, 20172.0);

        let params_fallback = operation_fight_params(
            &[1.0, 2.0],
            &[],
            &clan_members,
            0.0,
            true,
            20172.0,
            f64::NAN,
        );
        assert_eq!(params_fallback.killer_level, 60.0);
        assert_eq!(params_fallback.target_npc_id, 0.0);
        assert_eq!(params_fallback.spot_avg_level, 60.0);

        let win = operation_completion_outcome(7.0, 2.0, false, true, 1419.0, &[57.0, 1419.0], &[100.0, 1.0]);
        assert_eq!(win.total_drops, 101.0);
        assert_eq!(win.reward_amount, 1.0);
        assert!(win.should_advance_level_2);
        assert_eq!(win.demand_key, "7:level-2:1419");
        assert_eq!(win.advanced, Some(true));

        let fail = operation_completion_outcome(7.0, 2.0, false, false, 1419.0, &[], &[]);
        assert!(!fail.should_advance_level_2);
        assert_eq!(fail.advanced, None);

        let player_fail = operation_completion_outcome(7.0, 4.0, true, false, 1419.0, &[], &[]);
        assert_eq!(player_fail.advanced, Some(false));
    }

    #[test]
    fn handles_nan_and_signed_zero_safely_in_sorting_and_keys() {
        let members = vec![
            mem(-0.0, "tank", f64::NAN, "cold", "", 10.0),
            mem(0.0, "tank", 60.0, "cold", "", 10.0),
            mem(f64::NAN, "healer", f64::INFINITY, "cold", "", 10.0),
        ];
        // Should not panic on NaN/Infinity/-0.0
        let roster = operation_roster(&members, &[-0.0], &[], false, f64::NAN, 5.0, 9.0, 1, true);
        assert_eq!(roster.selected.len(), 1);
        let refreshed = plan_refresh_roster(&[-0.0, 0.0, f64::NAN], false, &members, 60.0, 5.0, 9.0);
        assert_eq!(refreshed.projected.len(), 1);
    }
}
