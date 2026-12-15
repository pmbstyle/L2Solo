//! Pure-safe domain kernels for `src/GameServer/Bot/Population/PopulationService.js`.
//! Zero external dependencies, zero `napi` dependencies, zero global mutable state.

use std::collections::{HashMap, HashSet};

use crate::{f64_cmp_asc, f64_cmp_desc, finite_or, js_max, js_min};

const WAL_TRUNCATE_PLAYER_TURN_MS: f64 = 50.0;
const WAL_TRUNCATE_FIRST_ESTIMATE_MS: f64 = 40.0;
const WAL_TRUNCATE_ESTIMATE_RETRY_MS: f64 = 10.0 * 60.0 * 1000.0;
const WAL_TRUNCATE_FORCE_WAL_BYTES: f64 = 512.0 * 1024.0 * 1024.0;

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
pub fn js_round(v: f64) -> f64 {
    if !v.is_finite() {
        return v;
    }
    if v == 0.0 {
        return v;
    }
    if v >= -0.5 && v < 0.0 {
        return -0.0;
    }
    (v + 0.5).floor()
}

#[inline]
fn num_or_zero(v: f64) -> f64 {
    if v.is_nan() || v == 0.0 {
        0.0
    } else {
        v
    }
}

// ===========================================================================
// 1. Spot & Objective Party Candidate Grouping
// ===========================================================================

#[derive(Debug, Clone)]
pub struct SpotCandidateInput {
    pub index: u32,
    pub spot_id: String,
    pub level: f64,
    pub is_planned: bool,
    pub is_party_waiter: bool,
    pub wait_requested_at: f64,
}

#[derive(Debug, Clone)]
pub struct SpotCountEntry {
    pub spot_id: String,
    pub count: f64,
}

struct SpotGroupBucket {
    spot_id: String,
    entries: Vec<(u32, f64)>,
    party_waiters: usize,
    oldest_party_wait_at: f64,
    planned_count: usize,
}

pub fn group_by_spot(
    candidates: &[SpotCandidateInput],
    prioritize_party_wait: bool,
    active_parties_by_spot: &[SpotCountEntry],
) -> Vec<Vec<u32>> {
    let mut group_idx_by_spot: HashMap<&str, usize> = HashMap::new();
    let mut groups: Vec<SpotGroupBucket> = Vec::new();

    for cand in candidates {
        if cand.spot_id.is_empty() {
            continue;
        }
        let g_idx = if let Some(&idx) = group_idx_by_spot.get(cand.spot_id.as_str()) {
            idx
        } else {
            let idx = groups.len();
            group_idx_by_spot.insert(cand.spot_id.as_str(), idx);
            groups.push(SpotGroupBucket {
                spot_id: cand.spot_id.clone(),
                entries: Vec::new(),
                party_waiters: 0,
                oldest_party_wait_at: f64::INFINITY,
                planned_count: 0,
            });
            idx
        };
        let group = &mut groups[g_idx];
        group.entries.push((cand.index, cand.level));
        if cand.is_planned {
            group.planned_count += 1;
        }
        if cand.is_party_waiter {
            group.party_waiters += 1;
            group.oldest_party_wait_at = js_min(group.oldest_party_wait_at, cand.wait_requested_at);
        }
    }

    for group in &mut groups {
        group.entries.sort_by(|a, b| f64_cmp_asc(a.1, b.1));
    }

    let mut active_map: HashMap<&str, f64> = HashMap::with_capacity(active_parties_by_spot.len());
    for entry in active_parties_by_spot {
        active_map.insert(entry.spot_id.as_str(), entry.count);
    }

    groups.sort_by(|a, b| {
        if prioritize_party_wait {
            let a_active = active_map.get(a.spot_id.as_str()).copied().unwrap_or(0.0);
            let b_active = active_map.get(b.spot_id.as_str()).copied().unwrap_or(0.0);
            let a_deficit = (a.party_waiters as f64) / (1.0 + num_or_zero(a_active));
            let b_deficit = (b.party_waiters as f64) / (1.0 + num_or_zero(b_active));
            if a_deficit != b_deficit && !a_deficit.is_nan() && !b_deficit.is_nan() {
                return f64_cmp_desc(a_deficit, b_deficit);
            }
            if a.oldest_party_wait_at != b.oldest_party_wait_at
                && !a.oldest_party_wait_at.is_nan()
                && !b.oldest_party_wait_at.is_nan()
            {
                return f64_cmp_asc(a.oldest_party_wait_at, b.oldest_party_wait_at);
            }
        }
        b.planned_count
            .cmp(&a.planned_count)
            .then_with(|| b.entries.len().cmp(&a.entries.len()))
    });

    groups
        .into_iter()
        .map(|g| g.entries.into_iter().map(|(idx, _)| idx).collect())
        .collect()
}

#[derive(Debug, Clone)]
pub struct ObjectiveCandidateInput {
    pub index: u32,
    pub key: String,
    pub spot_id: String,
    pub level: f64,
    pub raw_level: f64,
    pub is_support: bool,
    pub meeting_key: Option<String>,
    pub is_craft_material: bool,
    pub is_party_waiter: bool,
    pub objective_open: bool,
    pub objective_required: bool,
    pub objective_requested_at: f64,
}

fn compute_admission_priority(
    member_indices: &[usize],
    candidates: &[ObjectiveCandidateInput],
    timestamp: f64,
) -> f64 {
    let mut has_open = false;
    let mut best = 0.0_f64;
    for &idx in member_indices {
        let cand = &candidates[idx];
        if !cand.objective_open {
            continue;
        }
        let urgency = if cand.objective_required { 2.0 } else { 0.0 };
        let req_at = num_or_zero(cand.objective_requested_at);
        let age = if req_at > 0.0 {
            js_max(0.0, timestamp - req_at)
        } else {
            0.0
        };
        let score = urgency + js_min(6.0, age / 120_000.0);
        if !has_open {
            best = score;
            has_open = true;
        } else {
            best = js_max(best, score);
        }
    }
    if has_open { best } else { 0.0 }
}

pub fn group_by_objective(
    candidates: &[ObjectiveCandidateInput],
    default_level_range: i32,
    prioritize_party_wait: bool,
    timestamp: f64,
    active_parties_by_spot: &[SpotCountEntry],
) -> Vec<Vec<u32>> {
    if candidates.is_empty() {
        return Vec::new();
    }

    let mut group_idx_by_key: HashMap<&str, usize> = HashMap::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut supports_by_level: HashMap<u64, Vec<usize>> = HashMap::new();
    let mut meeting_count = 0usize;

    for (pos, cand) in candidates.iter().enumerate() {
        let g_idx = if let Some(&idx) = group_idx_by_key.get(cand.key.as_str()) {
            idx
        } else {
            let idx = groups.len();
            group_idx_by_key.insert(cand.key.as_str(), idx);
            groups.push(Vec::new());
            idx
        };
        groups[g_idx].push(pos);

        if cand.is_support {
            let pool = supports_by_level.entry(f64_key(cand.raw_level)).or_default();
            if pool.len() < 12 {
                pool.push(pos);
            }
        }
        if cand.meeting_key.is_some() {
            meeting_count += 1;
        }
    }

    if meeting_count > 1 {
        for group in &mut groups {
            let anchor_meeting = group
                .iter()
                .find_map(|&pos| candidates[pos].meeting_key.as_deref());
            let Some(meeting) = anchor_meeting else {
                continue;
            };
            let in_group: HashSet<usize> = group.iter().copied().collect();
            for (pos, cand) in candidates.iter().enumerate() {
                if !in_group.contains(&pos) && cand.meeting_key.as_deref() == Some(meeting) {
                    group.push(pos);
                }
            }
        }
    }

    let max_gap = default_level_range.max(0);
    for group in &mut groups {
        let Some(&anchor_pos) = group.first() else {
            continue;
        };
        if !candidates[anchor_pos].is_craft_material {
            continue;
        }
        let anchor_level = candidates[anchor_pos].raw_level;
        let mut helpers: Vec<usize> = Vec::new();
        for gap in 0..=max_gap {
            if helpers.len() >= 12 {
                break;
            }
            let levels: [f64; 2] = if gap == 0 {
                [anchor_level, anchor_level]
            } else {
                [anchor_level - (gap as f64), anchor_level + (gap as f64)]
            };
            let count = if gap == 0 { 1 } else { 2 };
            for &lvl in &levels[..count] {
                if helpers.len() >= 12 {
                    break;
                }
                if let Some(pool) = supports_by_level.get(&f64_key(lvl)) {
                    let take = (12 - helpers.len()).min(pool.len());
                    helpers.extend_from_slice(&pool[..take]);
                }
            }
        }
        group.extend(helpers);
    }

    let mut active_map: HashMap<&str, f64> = HashMap::with_capacity(active_parties_by_spot.len());
    for entry in active_parties_by_spot {
        active_map.insert(entry.spot_id.as_str(), entry.count);
    }

    struct BuiltObjectiveGroup {
        spot_id: String,
        indices: Vec<u32>,
        admission_priority: f64,
        party_waiters: usize,
    }

    let mut built: Vec<BuiltObjectiveGroup> = groups
        .into_iter()
        .map(|mut member_pos| {
            let spot_id = member_pos
                .first()
                .map(|&p| candidates[p].spot_id.clone())
                .unwrap_or_default();
            let admission_priority = compute_admission_priority(&member_pos, candidates, timestamp);
            let party_waiters = member_pos
                .iter()
                .filter(|&&p| candidates[p].is_party_waiter)
                .count();
            member_pos.sort_by(|&a, &b| f64_cmp_asc(candidates[a].level, candidates[b].level));
            let indices = member_pos
                .into_iter()
                .map(|p| candidates[p].index)
                .collect();
            BuiltObjectiveGroup {
                spot_id,
                indices,
                admission_priority,
                party_waiters,
            }
        })
        .collect();

    built.sort_by(|a, b| {
        if a.admission_priority != b.admission_priority
            && !a.admission_priority.is_nan()
            && !b.admission_priority.is_nan()
        {
            return f64_cmp_desc(a.admission_priority, b.admission_priority);
        }
        if prioritize_party_wait && a.party_waiters != b.party_waiters {
            return b.party_waiters.cmp(&a.party_waiters);
        }
        let a_active = num_or_zero(active_map.get(a.spot_id.as_str()).copied().unwrap_or(0.0));
        let b_active = num_or_zero(active_map.get(b.spot_id.as_str()).copied().unwrap_or(0.0));
        if a_active != b_active {
            return f64_cmp_asc(a_active, b_active);
        }
        b.indices.len().cmp(&a.indices.len())
    });

    built.into_iter().map(|g| g.indices).collect()
}

// ===========================================================================
// 2. Background Party Recruitment & Formation Planning
// ===========================================================================

#[derive(Debug, Clone)]
pub struct RecruitCandidateInput {
    pub index: u32,
    pub level: f64,
    pub spot_id: String,
    pub key: String,
    pub seeking: bool,
    pub request_priority: String,
    pub is_craft_material_request: bool,
    pub obj_spot_id: String,
    pub obj_npc_id: f64,
    pub obj_clan_goal_key: String,
}

#[derive(Debug, Clone)]
pub struct RecruitPartyInput {
    pub index: u32,
    pub leader_level: f64,
    pub leader_is_cold: bool,
    pub spot_id: String,
    pub member_count: u32,
    pub max_size: u32,
    pub has_travel: bool,
    pub has_pve_encounter: bool,
    pub has_pending_market_break: bool,
    pub has_pending_recruits: bool,
    pub has_objective: bool,
    pub obj_grouping_key: String,
    pub obj_spot_id: String,
    pub obj_npc_id: f64,
    pub obj_clan_goal_key: String,
    pub obj_is_open_roster: bool,
    pub obj_is_craft_material: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecruitPartyMatch {
    pub party_index: u32,
    pub candidate_indices: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecruitPlanResult {
    pub matched_parties: Vec<RecruitPartyMatch>,
    pub skipped_count: u32,
}

#[inline]
fn objectives_share_route(
    left_clan_goal: &str,
    left_spot: &str,
    left_npc: f64,
    right_clan_goal: &str,
    right_spot: &str,
    right_npc: f64,
) -> bool {
    if !left_clan_goal.is_empty() || !right_clan_goal.is_empty() {
        return !left_clan_goal.is_empty() && left_clan_goal == right_clan_goal;
    }
    let l_npc = num_or_zero(left_npc);
    let r_npc = num_or_zero(right_npc);
    left_spot == right_spot && l_npc > 0.0 && l_npc == r_npc
}

pub fn plan_party_recruitment(
    candidates: &[RecruitCandidateInput],
    parties: &[RecruitPartyInput],
    default_level_range: f64,
) -> RecruitPlanResult {
    let mut matched_entries: Vec<(u32, u32, Vec<u32>)> = Vec::new();
    let mut skipped_count: u32 = 0;

    for party in parties {
        if party.has_travel
            || party.has_pve_encounter
            || party.has_pending_market_break
            || party.member_count >= party.max_size
            || (party.has_pending_recruits && party.leader_is_cold)
        {
            continue;
        }

        let mut pool: Vec<u32> = Vec::new();
        for cand in candidates {
            let level_ok = (num_or_zero(party.leader_level) - num_or_zero(cand.level)).abs()
                <= default_level_range;
            let base_match = if cand.seeking && party.obj_is_open_roster && level_ok {
                true
            } else if party.has_objective {
                cand.key == party.obj_grouping_key
                    || objectives_share_route(
                        &party.obj_clan_goal_key,
                        &party.obj_spot_id,
                        party.obj_npc_id,
                        &cand.obj_clan_goal_key,
                        &cand.obj_spot_id,
                        cand.obj_npc_id,
                    )
                    || (party.obj_clan_goal_key.is_empty()
                        && cand.request_priority != "required"
                        && cand.obj_spot_id == party.obj_spot_id)
            } else {
                cand.spot_id == party.spot_id
            };

            if base_match && (party.obj_is_craft_material || !cand.is_craft_material_request) {
                pool.push(cand.index);
            }
        }

        if pool.is_empty() {
            skipped_count += 1;
            continue;
        }
        matched_entries.push((party.member_count, party.index, pool));
    }

    matched_entries.sort_by(|a, b| a.0.cmp(&b.0));

    RecruitPlanResult {
        matched_parties: matched_entries
            .into_iter()
            .map(|(_, party_index, candidate_indices)| RecruitPartyMatch {
                party_index,
                candidate_indices,
            })
            .collect(),
        skipped_count,
    }
}

#[derive(Debug, Clone)]
pub struct FormationBudgetGateInput {
    pub enabled: bool,
    pub background_party_enabled: bool,
    pub party_formation_running: bool,
    pub resolving: bool,
    pub activity_protected: bool,
    pub membership_writes_wait: bool,
    pub player_budget_ms: f64,
    pub idle_budget_ms: f64,
    pub lag_ms: f64,
    pub lag_throttle_ms: f64,
    pub lag_abort_ms: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FormationBudgetGateResult {
    pub proceed: bool,
    pub budget_ms: f64,
    pub set_pending: bool,
    pub record_deferral: bool,
}

pub fn party_formation_budget_ms(
    activity_protected: bool,
    player_budget_ms: f64,
    idle_budget_ms: f64,
    lag_ms: f64,
    lag_throttle_ms: f64,
    lag_abort_ms: f64,
) -> f64 {
    let base_budget = if activity_protected {
        player_budget_ms
    } else {
        idle_budget_ms
    };
    let lag = js_max(0.0, num_or_zero(lag_ms));
    let throttle = js_max(0.0, num_or_zero(lag_throttle_ms));
    let abort = js_max(0.0, num_or_zero(lag_abort_ms));

    if abort > 0.0 && lag >= abort {
        return 0.0;
    }
    if abort > throttle && lag > throttle {
        let pressure = js_min(1.0, (lag - throttle) / (abort - throttle));
        return js_max(25.0, js_round(base_budget * (1.0 - pressure)));
    }
    if abort == 0.0 && throttle > 0.0 && lag > throttle {
        let pressure = js_min(1.0, (lag - throttle) / throttle);
        return js_max(25.0, js_round(base_budget * (1.0 - pressure)));
    }
    js_max(25.0, base_budget)
}

pub fn party_formation_budget_gate(input: &FormationBudgetGateInput) -> FormationBudgetGateResult {
    let budget_ms = party_formation_budget_ms(
        input.activity_protected,
        input.player_budget_ms,
        input.idle_budget_ms,
        input.lag_ms,
        input.lag_throttle_ms,
        input.lag_abort_ms,
    );
    if input.party_formation_running || !input.enabled || !input.background_party_enabled {
        return FormationBudgetGateResult {
            proceed: false,
            budget_ms,
            set_pending: false,
            record_deferral: false,
        };
    }
    if input.resolving {
        return FormationBudgetGateResult {
            proceed: false,
            budget_ms,
            set_pending: true,
            record_deferral: false,
        };
    }
    if budget_ms <= 0.0 || (input.activity_protected && input.membership_writes_wait) {
        return FormationBudgetGateResult {
            proceed: false,
            budget_ms,
            set_pending: true,
            record_deferral: true,
        };
    }
    FormationBudgetGateResult {
        proceed: true,
        budget_ms,
        set_pending: false,
        record_deferral: false,
    }
}

#[derive(Debug, Clone)]
pub struct FormationMemberInput {
    pub index: u32,
    pub character_id: f64,
    pub objective_open: bool,
    pub objective_required: bool,
    pub is_clan_required: bool,
    pub is_training: bool,
    pub is_craft_material: bool,
    pub min_size: u32,
    pub max_size: u32,
    pub level_range: Option<f64>,
    pub moved: bool,
}

#[derive(Debug, Clone)]
pub struct FormationGroupInput {
    pub group_index: u32,
    pub members: Vec<FormationMemberInput>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FormationGroupPlan {
    pub group_index: u32,
    pub action: String, // "skip" | "unformable" | "select"
    pub unformable_reason: Option<String>,
    pub is_craft_material: bool,
    pub min_size: u32,
    pub max_size: u32,
    pub level_range: Option<f64>,
    pub prefer_damage: bool,
    pub try_asked_first: bool,
    pub asked_member_indices: Vec<u32>,
    pub group_member_indices: Vec<u32>,
    pub anchor_ids: Vec<f64>,
    pub objective_member_index: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FormationGroupsPlanResult {
    pub should_wait_slot: bool,
    pub max_new_parties: u32,
    pub plans: Vec<FormationGroupPlan>,
}

pub fn plan_formation_groups(
    groups: &[FormationGroupInput],
    capacity_limit: u32,
    active_parties: u32,
    batch_size: u32,
    activity_protected: bool,
    has_moved_set: bool,
    moved_ids: &[f64],
) -> FormationGroupsPlanResult {
    let slots = capacity_limit.saturating_sub(active_parties);
    let clan_demand = groups
        .iter()
        .any(|g| g.members.iter().any(|m| m.is_clan_required));

    if slots == 0 && !clan_demand {
        return FormationGroupsPlanResult {
            should_wait_slot: true,
            max_new_parties: 0,
            plans: Vec::new(),
        };
    }

    let slot_cap = if slots > 0 {
        slots
    } else if clan_demand {
        1
    } else {
        0
    };
    let protected_cap = if activity_protected { 1 } else { batch_size };
    let max_new_parties = slot_cap.min(batch_size).min(protected_cap);

    let mut ordered: Vec<(bool, &FormationGroupInput)> = groups
        .iter()
        .map(|g| (g.members.iter().any(|m| m.is_clan_required), g))
        .collect();
    ordered.sort_by(|a, b| b.0.cmp(&a.0));

    let mut plans = Vec::with_capacity(ordered.len());
    for (_, group) in ordered {
        if group.members.is_empty() {
            continue;
        }
        let obj_member = group
            .members
            .iter()
            .find(|m| m.objective_required)
            .unwrap_or(&group.members[0]);
        let min_size = obj_member.min_size;
        let max_size = obj_member.max_size;
        let level_range = obj_member.level_range;
        let is_training = obj_member.is_training;
        let is_craft_material = obj_member.is_craft_material;
        let group_len = group.members.len() as u32;
        let group_member_indices: Vec<u32> = group.members.iter().map(|m| m.index).collect();

        if is_training && group_len < min_size.max(4.min(max_size)) {
            plans.push(FormationGroupPlan {
                group_index: group.group_index,
                action: "skip".to_string(),
                unformable_reason: None,
                is_craft_material,
                min_size,
                max_size,
                level_range,
                prefer_damage: is_training,
                try_asked_first: false,
                asked_member_indices: Vec::new(),
                group_member_indices,
                anchor_ids: Vec::new(),
                objective_member_index: obj_member.index,
            });
            continue;
        }
        if group_len < min_size {
            plans.push(FormationGroupPlan {
                group_index: group.group_index,
                action: "unformable".to_string(),
                unformable_reason: Some("too_few_members".to_string()),
                is_craft_material,
                min_size,
                max_size,
                level_range,
                prefer_damage: is_training,
                try_asked_first: false,
                asked_member_indices: Vec::new(),
                group_member_indices,
                anchor_ids: Vec::new(),
                objective_member_index: obj_member.index,
            });
            continue;
        }

        let asked: Vec<&FormationMemberInput> =
            group.members.iter().filter(|m| m.objective_open).collect();
        if is_training && has_moved_set && !asked.iter().any(|m| m.moved) {
            plans.push(FormationGroupPlan {
                group_index: group.group_index,
                action: "skip".to_string(),
                unformable_reason: None,
                is_craft_material,
                min_size,
                max_size,
                level_range,
                prefer_damage: is_training,
                try_asked_first: false,
                asked_member_indices: Vec::new(),
                group_member_indices,
                anchor_ids: Vec::new(),
                objective_member_index: obj_member.index,
            });
            continue;
        }

        let asked_member_indices: Vec<u32> = asked.iter().map(|m| m.index).collect();
        let anchor_ids: Vec<f64> = if is_training && has_moved_set {
            moved_ids.to_vec()
        } else {
            asked.iter().map(|m| m.character_id).collect()
        };
        let try_asked_first = (asked.len() as u32) >= min_size && !is_craft_material;

        plans.push(FormationGroupPlan {
            group_index: group.group_index,
            action: "select".to_string(),
            unformable_reason: None,
            is_craft_material,
            min_size,
            max_size,
            level_range,
            prefer_damage: is_training,
            try_asked_first,
            asked_member_indices,
            group_member_indices,
            anchor_ids,
            objective_member_index: obj_member.index,
        });
    }

    FormationGroupsPlanResult {
        should_wait_slot: false,
        max_new_parties,
        plans,
    }
}

// ===========================================================================
// 3. Hot Activation Ordering & Cooldown Candidate Selection
// ===========================================================================

#[derive(Debug, Clone)]
pub struct ActivationCandidateInput {
    pub index: u32,
    pub activity: String,
    pub is_busy: bool,
    pub party_id: String,
    pub party_active: bool,
    pub has_craft_shop: bool,
}

pub fn order_activation_candidates(candidates: &[ActivationCandidateInput]) -> Vec<u32> {
    let mut seen_parties: HashSet<&str> = HashSet::new();
    let mut parties: Vec<u32> = Vec::new();
    let mut crafters: Vec<u32> = Vec::new();
    let mut ambient: Vec<u32> = Vec::new();

    for cand in candidates {
        if cand.is_busy || cand.activity == "pk_hunting" || cand.activity == "traveling" {
            continue;
        }
        if !cand.party_id.is_empty() {
            if !cand.party_active || !seen_parties.insert(cand.party_id.as_str()) {
                continue;
            }
            parties.push(cand.index);
            continue;
        }
        if cand.activity == "crafting" {
            if cand.has_craft_shop {
                crafters.push(cand.index);
            }
            continue;
        }
        if cand.activity == "merchant" {
            continue;
        }
        ambient.push(cand.index);
    }

    let mut ordered = Vec::with_capacity(parties.len() + crafters.len() + ambient.len());
    ordered.extend(parties);
    ordered.extend(crafters);
    ordered.extend(ambient);
    ordered
}

#[derive(Debug, Clone)]
pub struct PlayerLocInput {
    pub loc_x: f64,
    pub loc_y: f64,
}

#[derive(Debug, Clone)]
pub struct CooldownSessionInput {
    pub index: u32,
    pub loc_x: f64,
    pub loc_y: f64,
    pub hot_party_id: String,
    pub party_keep_hot: bool,
    pub party_raid_failure_ready: bool,
    pub population_hot_at: f64,
    pub pvp_encounter: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CooldownSelection {
    pub index: u32,
    pub reason: String,
    pub ignore_visibility: bool,
}

pub fn select_cooldown_candidates(
    sessions: &[CooldownSessionInput],
    players: &[PlayerLocInput],
    now: f64,
    cooldown_radius: f64,
    cooldown_grace_ms: f64,
    cooldown_batch_size: f64,
) -> Vec<CooldownSelection> {
    let batch_cap = if cooldown_batch_size.is_finite() && cooldown_batch_size > 0.0 {
        cooldown_batch_size.floor() as usize
    } else if cooldown_batch_size == f64::INFINITY {
        sessions.len()
    } else {
        0
    };
    if batch_cap == 0 {
        return Vec::new();
    }

    let mut seen_parties: HashSet<&str> = HashSet::new();
    let mut eligible: Vec<(f64, u32, bool)> = Vec::new();

    for sess in sessions {
        if !sess.hot_party_id.is_empty() && sess.party_keep_hot {
            continue;
        }

        let mut distance = f64::INFINITY;
        for player in players {
            let dx = num_or_zero(sess.loc_x) - num_or_zero(player.loc_x);
            let dy = num_or_zero(sess.loc_y) - num_or_zero(player.loc_y);
            let d = (dx * dx + dy * dy).sqrt();
            distance = js_min(distance, d);
        }

        let failed_raid_ready = !sess.hot_party_id.is_empty() && sess.party_raid_failure_ready;
        if !failed_raid_ready {
            let last_hot_at = num_or_zero(sess.population_hot_at);
            if last_hot_at != 0.0 && (now - last_hot_at) < cooldown_grace_ms && !sess.pvp_encounter
            {
                continue;
            }
            if !(distance > cooldown_radius) {
                continue;
            }
        }

        if !sess.hot_party_id.is_empty() && !seen_parties.insert(sess.hot_party_id.as_str()) {
            continue;
        }

        eligible.push((distance, sess.index, failed_raid_ready));
    }

    eligible.sort_by(|a, b| f64_cmp_desc(a.0, b.0));
    eligible.truncate(batch_cap);

    eligible
        .into_iter()
        .map(|(_, index, failed)| CooldownSelection {
            index,
            reason: if failed {
                "raid_failed".to_string()
            } else {
                "policy".to_string()
            },
            ignore_visibility: failed,
        })
        .collect()
}

// ===========================================================================
// 4. WAL Adaptive Reset, State Retention & Clan Scheduling
// ===========================================================================

#[derive(Debug, Clone)]
pub struct CheckpointPressureInput {
    pub last_after_bytes: f64,
    pub last_before_bytes: f64,
    pub last_generation_bytes: f64,
    pub last_reset_at: f64,
    pub reset_wal_bytes: f64,
    pub reset_growth_bytes: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CheckpointPressureResult {
    pub wal_bytes: f64,
    pub generation_bytes: f64,
    pub growth_bytes: f64,
    pub reset_growth_bytes: f64,
    pub reset_due: bool,
}

pub fn checkpoint_pressure(input: &CheckpointPressureInput) -> CheckpointPressureResult {
    let after_or_before = if num_or_zero(input.last_after_bytes) != 0.0 {
        input.last_after_bytes
    } else {
        input.last_before_bytes
    };
    let wal_bytes = js_max(0.0, num_or_zero(after_or_before));
    let generation_bytes = js_max(0.0, num_or_zero(input.last_generation_bytes));
    let has_reset_at = num_or_zero(input.last_reset_at) != 0.0;
    let growth_bytes = if has_reset_at {
        generation_bytes
    } else {
        wal_bytes
    };
    let reset_wal_bytes = js_max(0.0, num_or_zero(input.reset_wal_bytes));
    let reset_growth_raw = num_or_zero(input.reset_growth_bytes);
    let reset_growth_bytes = js_max(
        1.0,
        if reset_growth_raw != 0.0 {
            reset_growth_raw
        } else {
            64.0 * 1024.0 * 1024.0
        },
    );
    let reset_due = reset_wal_bytes > 0.0
        && wal_bytes >= reset_wal_bytes
        && (!has_reset_at || growth_bytes >= reset_growth_bytes);

    CheckpointPressureResult {
        wal_bytes,
        generation_bytes,
        growth_bytes,
        reset_growth_bytes,
        reset_due,
    }
}

#[derive(Debug, Clone)]
pub struct WalResetEvalInput {
    pub timestamp: f64,
    pub wal_reset_running: bool,
    pub next_wal_reset_at: f64,
    pub wal_reset_estimate_retry_at: f64,
    pub wal_truncate_estimate_ms: f64,
    pub checkpoint_in_flight: bool,
    pub last_ok: bool,
    pub last_mode: String,
    pub last_busy: f64,
    pub last_log_frames: f64,
    pub last_checkpointed_frames: f64,
    pub pressure: CheckpointPressureInput,
    pub busy_timeout_cfg_ms: f64,
    pub retry_cfg_ms: f64,
    pub cooldown_cfg_ms: f64,
    pub activity_protected: bool,
    pub governor_budget_ms: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WalResetEvalResult {
    pub proceed: bool,
    pub refuse_reason: Option<String>,
    pub next_estimate_retry_at: f64,
    pub forced: bool,
    pub busy_timeout_ms: f64,
    pub estimate_ms: f64,
    pub budget_ms: f64,
    pub ran_as: Option<String>,
    pub retry_ms: f64,
    pub cooldown_ms: f64,
    pub wal_bytes: f64,
}

pub fn evaluate_wal_reset(input: &WalResetEvalInput) -> WalResetEvalResult {
    let reset_wal_bytes = js_max(0.0, num_or_zero(input.pressure.reset_wal_bytes));
    let mut out = WalResetEvalResult {
        proceed: false,
        refuse_reason: None,
        next_estimate_retry_at: input.wal_reset_estimate_retry_at,
        forced: false,
        busy_timeout_ms: 0.0,
        estimate_ms: 0.0,
        budget_ms: 0.0,
        ran_as: None,
        retry_ms: 0.0,
        cooldown_ms: 0.0,
        wal_bytes: 0.0,
    };

    if reset_wal_bytes == 0.0 {
        return out;
    }
    if input.wal_reset_running {
        out.refuse_reason = Some("running".to_string());
        return out;
    }

    let p = checkpoint_pressure(&input.pressure);
    out.wal_bytes = p.wal_bytes;
    let forced = p.wal_bytes >= WAL_TRUNCATE_FORCE_WAL_BYTES;
    out.forced = forced;

    if !forced && input.timestamp < num_or_zero(input.next_wal_reset_at) {
        out.refuse_reason = Some("retry_window".to_string());
        return out;
    }
    if p.wal_bytes < reset_wal_bytes {
        out.refuse_reason = Some("wal_below_threshold".to_string());
        return out;
    }
    if input.checkpoint_in_flight {
        out.refuse_reason = Some("checkpoint_in_flight".to_string());
        return out;
    }
    let has_reset_at = num_or_zero(input.pressure.last_reset_at) != 0.0;
    if !forced && has_reset_at && p.growth_bytes < p.reset_growth_bytes {
        out.refuse_reason = Some("growth_below_threshold".to_string());
        return out;
    }

    let log_frames = js_max(0.0, num_or_zero(input.last_log_frames));
    let checkpointed_frames = js_max(0.0, num_or_zero(input.last_checkpointed_frames));
    if !input.last_ok
        || input.last_mode != "passive"
        || num_or_zero(input.last_busy) > 0.0
        || checkpointed_frames < log_frames
    {
        out.refuse_reason = Some("passive_incomplete".to_string());
        return out;
    }

    let busy_raw = num_or_zero(input.busy_timeout_cfg_ms);
    let configured_busy = js_max(1.0, js_min(250.0, if busy_raw != 0.0 { busy_raw } else { 50.0 }));
    let busy_timeout_ms = if input.activity_protected {
        js_min(20.0, configured_busy)
    } else {
        configured_busy
    };
    let est_base = if num_or_zero(input.wal_truncate_estimate_ms) != 0.0 {
        input.wal_truncate_estimate_ms
    } else {
        WAL_TRUNCATE_FIRST_ESTIMATE_MS
    };
    let estimate_ms = js_max(busy_timeout_ms, est_base).ceil();
    let player_budget_ms = js_min(WAL_TRUNCATE_PLAYER_TURN_MS, input.governor_budget_ms);

    let mut ran_as: Option<String> = if forced {
        Some("forced_over_ceiling".to_string())
    } else {
        None
    };

    if !forced && input.activity_protected && estimate_ms > player_budget_ms {
        let retry_at = num_or_zero(input.wal_reset_estimate_retry_at);
        if retry_at == 0.0 {
            out.next_estimate_retry_at = input.timestamp + WAL_TRUNCATE_ESTIMATE_RETRY_MS;
            out.refuse_reason = Some("estimate_over_budget".to_string());
            return out;
        }
        if input.timestamp < retry_at {
            out.refuse_reason = Some("estimate_over_budget".to_string());
            return out;
        }
        ran_as = Some("estimate_retry".to_string());
    }

    let retry_raw = num_or_zero(input.retry_cfg_ms);
    let retry_ms = js_max(1000.0, if retry_raw != 0.0 { retry_raw } else { 5000.0 });
    let cooldown_raw = num_or_zero(input.cooldown_cfg_ms);
    let cooldown_ms = js_max(
        retry_ms,
        if cooldown_raw != 0.0 {
            cooldown_raw
        } else {
            60_000.0
        },
    );

    out.proceed = true;
    out.busy_timeout_ms = busy_timeout_ms;
    out.estimate_ms = estimate_ms;
    out.budget_ms = if input.activity_protected {
        js_min(estimate_ms, player_budget_ms)
    } else {
        estimate_ms
    };
    out.ran_as = ran_as;
    out.retry_ms = retry_ms;
    out.cooldown_ms = cooldown_ms;
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct StateRetentionGateResult {
    pub proceed: bool,
    pub check_wal_pressure: bool,
    pub requested_budget_ms: f64,
    pub max_lag_ms: f64,
}

pub fn evaluate_state_retention_gate(
    state_retention_enabled: bool,
    population_enabled: bool,
    state_retention_running: bool,
    timestamp: f64,
    next_state_retention_at: f64,
    budget_cfg_ms: f64,
    lag_throttle_cfg_ms: f64,
) -> StateRetentionGateResult {
    if !state_retention_enabled
        || !population_enabled
        || state_retention_running
        || timestamp < num_or_zero(next_state_retention_at)
    {
        return StateRetentionGateResult {
            proceed: false,
            check_wal_pressure: false,
            requested_budget_ms: 0.0,
            max_lag_ms: 0.0,
        };
    }

    let budget_raw = num_or_zero(budget_cfg_ms);
    let requested_budget_ms = js_max(
        4.0,
        js_min(50.0, if budget_raw != 0.0 { budget_raw } else { 12.0 }),
    );
    let lag_raw = num_or_zero(lag_throttle_cfg_ms);
    let max_lag_ms = js_max(1.0, if lag_raw != 0.0 { lag_raw } else { 40.0 });

    StateRetentionGateResult {
        proceed: true,
        check_wal_pressure: true,
        requested_budget_ms,
        max_lag_ms,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClanJobStepPlan {
    pub requested_budget_ms: f64,
    pub minimum_budget_ms: f64,
    pub normal_interval_ms: f64,
    pub continuation_interval_ms: f64,
}

pub fn plan_clan_job_step(
    is_founder: bool,
    activity_protected: bool,
    idle_budget_cfg: f64,
    player_budget_cfg: f64,
    resolve_interval_cfg: f64,
    bg_tick_cfg: f64,
    bg_window_cfg: f64,
) -> ClanJobStepPlan {
    let idle_raw = num_or_zero(idle_budget_cfg);
    let player_raw = num_or_zero(player_budget_cfg);
    let (idle_budget, player_budget, min_cap) = if is_founder {
        let idle = js_max(1.0, if idle_raw != 0.0 { idle_raw } else { 20.0 });
        let player = js_max(
            1.0,
            js_min(idle, if player_raw != 0.0 { player_raw } else { 5.0 }),
        );
        (idle, player, 5.0)
    } else {
        let idle = js_max(10.0, if idle_raw != 0.0 { idle_raw } else { 80.0 });
        let player = js_max(
            1.0,
            js_min(idle, if player_raw != 0.0 { player_raw } else { 20.0 }),
        );
        (idle, player, 10.0)
    };
    let requested_budget_ms = if activity_protected {
        player_budget
    } else {
        idle_budget
    };
    let minimum_budget_ms = js_min(min_cap, requested_budget_ms);

    let int_raw = num_or_zero(resolve_interval_cfg);
    let normal_interval_ms = js_max(1000.0, if int_raw != 0.0 { int_raw } else { 60_000.0 });
    let tick_raw = num_or_zero(bg_tick_cfg);
    let win_raw = num_or_zero(bg_window_cfg);
    let continuation_interval_ms = js_max(
        js_max(50.0, if tick_raw != 0.0 { tick_raw } else { 250.0 }),
        js_max(100.0, if win_raw != 0.0 { win_raw } else { 1000.0 }),
    );

    ClanJobStepPlan {
        requested_budget_ms,
        minimum_budget_ms,
        normal_interval_ms,
        continuation_interval_ms,
    }
}

// ===========================================================================
// 5. Cold Resolve, Craft Outcome, Market Listing Intent & Overdue Formatting
// ===========================================================================

#[derive(Debug, Clone)]
pub struct CraftOutcomeInput {
    pub character_name: String,
    pub craft_reason: String,
    pub craft_activity: String,
    pub batch_count: f64,
    pub product_name: String,
    pub station_id: String,
    pub supplemented_parts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CraftOutcomePlan {
    pub completed: bool,
    pub upsert_reason: String,
    pub should_recover_hunting: bool,
    pub should_raise_reject: bool,
    pub reject_reason: String,
    pub check_warehouse_deposit: bool,
    pub event_type: String,
    pub event_weight: u32,
    pub event_summary: String,
    pub supply_summary: String,
}

pub fn plan_cold_craft_outcome(input: &CraftOutcomeInput) -> CraftOutcomePlan {
    let completed = matches!(
        input.craft_reason.as_str(),
        "crafted" | "component_crafted" | "dual_sword_combined"
    );
    let upsert_reason = match input.craft_reason.as_str() {
        "component_crafted" => "cold_component_craft_complete",
        "dual_sword_combined" => "cold_dual_sword_combine_complete",
        "crafted" => "cold_craft_complete",
        _ => "cold_craft_wait",
    }
    .to_string();

    let should_recover_hunting = !completed && input.craft_activity != "traveling";
    let should_raise_reject = !completed
        && matches!(
            input.craft_reason.as_str(),
            "materials_changed" | "missing_product" | "missing_station" | "insufficient_adena"
        );
    let reject_reason = if should_raise_reject {
        format!("craft:{}", input.craft_reason)
    } else {
        String::new()
    };
    let check_warehouse_deposit = input.craft_reason == "component_crafted";

    let supply_summary = if input.supplemented_parts.is_empty() {
        String::new()
    } else {
        format!(
            "{} received {} for crafting",
            input.character_name,
            input.supplemented_parts.join(", ")
        )
    };

    if !completed {
        return CraftOutcomePlan {
            completed: false,
            upsert_reason,
            should_recover_hunting,
            should_raise_reject,
            reject_reason,
            check_warehouse_deposit,
            event_type: String::new(),
            event_weight: 0,
            event_summary: String::new(),
            supply_summary,
        };
    }

    let event_type = match input.craft_reason.as_str() {
        "component_crafted" => "component_craft",
        "dual_sword_combined" => "dual_sword_combine",
        _ => "equipment_craft",
    }
    .to_string();

    let batch_raw = num_or_zero(input.batch_count);
    let quantity = js_max(1.0, if batch_raw != 0.0 { batch_raw } else { 1.0 });
    let verb = if input.craft_reason == "dual_sword_combined" {
        "combined"
    } else {
        "crafted"
    };
    let qty_prefix = if quantity > 1.0 {
        format!("{}x ", quantity)
    } else {
        String::new()
    };
    let event_summary = format!(
        "{} {} {}{} at {}",
        input.character_name, verb, qty_prefix, input.product_name, input.station_id
    );
    let event_weight = if matches!(
        input.craft_reason.as_str(),
        "crafted" | "dual_sword_combined"
    ) {
        3
    } else {
        2
    };

    CraftOutcomePlan {
        completed: true,
        upsert_reason,
        should_recover_hunting,
        should_raise_reject: false,
        reject_reason,
        check_warehouse_deposit,
        event_type,
        event_weight,
        event_summary,
        supply_summary,
    }
}

#[derive(Debug, Clone)]
pub struct MarketListingIntentInput {
    pub phase: String,
    pub activity: String,
    pub in_town: bool,
    pub current_region: String,
    pub town_visit_reason: String,
    pub town_visit_completed: bool,
    pub town_visit_town: String,
    pub has_forced_market_cleanup: bool,
    pub bag_floor_unload_reason: Option<String>,
    pub has_unused_arrows: bool,
    pub economy_activity: String,
    pub goal_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketListingIntentPlan {
    pub should_open: bool,
    pub sale_visit: bool,
    pub cleanup_source: String, // "none" | "existing" | "reason"
    pub cleanup_reason: String,
    pub clear_forced_cleanup: bool,
}

pub fn plan_market_listing_intent(input: &MarketListingIntentInput) -> MarketListingIntentPlan {
    let ordinary_visit =
        input.phase == "cold" && input.activity == "shopping" && input.in_town;

    let (cleanup_source, cleanup_reason) = if input.has_forced_market_cleanup {
        ("existing".to_string(), String::new())
    } else if let Some(reason) = input.bag_floor_unload_reason.as_ref() {
        ("reason".to_string(), reason.clone())
    } else if ordinary_visit && input.has_unused_arrows {
        ("reason".to_string(), "unused_arrows".to_string())
    } else {
        ("none".to_string(), String::new())
    };

    let visit_sale = input.town_visit_reason == "sell_inventory"
        && !input.town_visit_completed
        && (input.town_visit_town.is_empty() || input.town_visit_town == input.current_region);
    let selling = visit_sale || input.economy_activity == "selling";
    let has_forced = cleanup_source != "none";

    if !has_forced && input.goal_type != "sell_inventory" && !ordinary_visit && !selling {
        return MarketListingIntentPlan {
            should_open: false,
            sale_visit: false,
            cleanup_source: "none".to_string(),
            cleanup_reason: String::new(),
            clear_forced_cleanup: false,
        };
    }

    MarketListingIntentPlan {
        should_open: true,
        sale_visit: selling,
        cleanup_source,
        cleanup_reason,
        clear_forced_cleanup: has_forced,
    }
}

#[derive(Debug, Clone)]
pub struct ColdResolvePlanInput {
    pub activity: String,
    pub has_precomputed_result: bool,
    pub has_cleanup_goal: bool,
    pub rest_until: f64,
    pub has_mammon_return: bool,
    pub build_taken: bool,
    pub has_worker_plan: bool,
    pub has_acquisition_plan: bool,
    pub acquisition_target_self_id: f64,
    pub worker_target_self_id: f64,
    pub has_worker_party_request: bool,
    pub has_replan_failure: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColdResolvePlanResult {
    pub cleanup_after_fight: bool,
    pub check_cleanup_travel: bool,
    pub use_transition: bool,
    pub service_branch: String, // "mammon_finish" | "mammon_try_travel" | "none"
    pub use_worker_plan: bool,
    pub increment_plan_deferred: bool,
    pub party_request_source: String, // "state" | "worker" | "none"
    pub emit_fallback_event: bool,
}

pub fn plan_cold_resolve_step(input: &ColdResolvePlanInput) -> ColdResolvePlanResult {
    let cleanup_after_fight =
        input.has_precomputed_result && input.activity != "shopping" && input.has_cleanup_goal;
    let check_cleanup_travel = !input.has_precomputed_result;
    let use_transition = cleanup_after_fight
        || input.activity == "traveling"
        || (input.activity == "resting" && num_or_zero(input.rest_until) > 0.0);

    let service_branch = if input.activity == "crafting" && input.has_mammon_return {
        "mammon_finish"
    } else if input.build_taken {
        "mammon_try_travel"
    } else {
        "none"
    }
    .to_string();

    let use_worker_plan = input.has_worker_plan && input.has_acquisition_plan;
    let increment_plan_deferred = !input.has_acquisition_plan;
    let party_request_source = if !input.has_worker_plan {
        "state"
    } else if num_or_zero(input.worker_target_self_id)
        == num_or_zero(input.acquisition_target_self_id)
        && input.has_worker_party_request
    {
        "worker"
    } else {
        "none"
    }
    .to_string();
    let emit_fallback_event = use_worker_plan && input.has_replan_failure;

    ColdResolvePlanResult {
        cleanup_after_fight,
        check_cleanup_travel,
        use_transition,
        service_branch,
        use_worker_plan,
        increment_plan_deferred,
        party_request_source,
        emit_fallback_event,
    }
}

#[derive(Debug, Clone)]
pub struct OverdueLogInput {
    pub name: String,
    pub character_id: f64,
    pub activity: String,
    pub oldest_age_ms: f64,
    pub last_resolved_at: f64,
    pub now: f64,
    pub reason: String,
    pub carried_flags: Vec<String>,
    pub due_total: f64,
}

pub fn format_overdue_log(input: &OverdueLogInput) -> String {
    let due_sec = js_round(finite_or(input.oldest_age_ms, 0.0) / 1000.0);
    let last_step_sec = if num_or_zero(input.last_resolved_at) > 0.0 {
        js_round((input.now - input.last_resolved_at) / 1000.0)
    } else {
        -1.0
    };
    let carried = if input.carried_flags.is_empty() {
        String::new()
    } else {
        format!(" carries {}", input.carried_flags.join("+"))
    };
    format!(
        "overdue {}({}) {} due {}s ago, last step {}s ago, reason {}{}, due total {}",
        input.name,
        num_or_zero(input.character_id),
        input.activity,
        due_sec,
        last_step_sec,
        input.reason,
        carried,
        num_or_zero(input.due_total)
    )
}

#[derive(Debug, Clone)]
pub struct OrdinaryPartyReleaseGateInput {
    pub phase_is_cold: bool,
    pub hot_party_pending: bool,
    pub party_active: bool,
    pub has_clan_goal_or_op: bool,
    pub has_war_or_takeover: bool,
    pub is_raid_or_full_roster: bool,
    pub has_pvp_encounter: bool,
    pub reason: String,
    pub has_pve_encounter: bool,
    pub has_cold_competition_wait: bool,
    pub has_pending_market_break: bool,
}

pub fn allow_ordinary_party_release(input: &OrdinaryPartyReleaseGateInput) -> bool {
    if !input.phase_is_cold
        || input.hot_party_pending
        || !input.party_active
        || input.has_clan_goal_or_op
        || input.has_war_or_takeover
    {
        return false;
    }
    if (input.reason == "siege_supply" || input.reason == "clan_ambition")
        && (input.is_raid_or_full_roster || input.has_pvp_encounter)
    {
        return false;
    }
    !(input.has_pve_encounter || input.has_cold_competition_wait || input.has_pending_market_break)
}

#[derive(Debug, Clone)]
pub struct MarketStepPlanInput {
    pub purchased: bool,
    pub improved: bool,
    pub is_traveling: bool,
    pub activity: String,
    pub crystals_ready: bool,
    pub exchange_key: String,
    pub last_exchange_key: String,
    pub before_crystal_at: f64,
    pub after_crystal_at: f64,
    pub trip_edge: bool,
    pub bag_unload: bool,
    pub state_unload: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketStepPlanResult {
    pub post_purchase_action: String, // "raise_goal_done" | "return_state" | "batch_continue" | "continue"
    pub exchange_action: String,      // "clear_and_visit" | "wait_continue" | "crystal_visit"
    pub wake_visit: bool,
    pub begin_market_travel: bool,
}

pub fn plan_market_step_outcome(input: &MarketStepPlanInput) -> MarketStepPlanResult {
    let post_purchase_action = if input.purchased || input.improved {
        if input.is_traveling {
            if input.purchased {
                "raise_goal_done"
            } else {
                "return_state"
            }
        } else {
            "batch_continue"
        }
    } else {
        "continue"
    }
    .to_string();

    let has_exchange_key = input.activity == "shopping" && input.crystals_ready && !input.exchange_key.is_empty();
    let exchange_action = if !has_exchange_key {
        "clear_and_visit"
    } else if input.last_exchange_key != input.exchange_key {
        "wait_continue"
    } else {
        "crystal_visit"
    }
    .to_string();

    let wake_visit = num_or_zero(input.after_crystal_at) > num_or_zero(input.before_crystal_at);
    let begin_market_travel = input.trip_edge || (input.bag_unload && input.state_unload);

    MarketStepPlanResult {
        post_purchase_action,
        exchange_action,
        wake_visit,
        begin_market_travel,
    }
}

#[derive(Debug, Clone)]
pub struct MarketBreakResumeInput {
    pub cleanup_reason: String,
    pub party_status: String,
    pub same_objective: bool,
    pub party_member_count: u32,
    pub party_max_size: u32,
    pub timestamp: f64,
    pub party_next_resolve_at: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MarketBreakResumePlan {
    pub is_warehouse: bool,
    pub is_meeting: bool,
    pub preserve_personal_objective: bool,
    pub action: String, // "meeting_hot" | "try_rejoin" | "solo_unavailable" | "clan_wait"
    pub next_resolve_at: f64,
    pub upsert_reason: String,
}

pub fn plan_market_break_resume(input: &MarketBreakResumeInput) -> MarketBreakResumePlan {
    let is_warehouse = input.cleanup_reason == "craft_warehouse";
    let is_meeting = input.cleanup_reason == "trade_meeting";
    let preserve_personal_objective = is_warehouse || is_meeting;

    if is_meeting && input.party_status == "hot" {
        return MarketBreakResumePlan {
            is_warehouse,
            is_meeting,
            preserve_personal_objective,
            action: "meeting_hot".to_string(),
            next_resolve_at: input.timestamp + 30_000.0,
            upsert_reason: "meeting_party_return_wait".to_string(),
        };
    }
    if input.party_status == "active"
        && input.same_objective
        && input.party_member_count < input.party_max_size
    {
        let next_resolve_at = if is_meeting {
            js_max(input.timestamp, num_or_zero(input.party_next_resolve_at))
        } else {
            input.timestamp
        };
        return MarketBreakResumePlan {
            is_warehouse,
            is_meeting,
            preserve_personal_objective,
            action: "try_rejoin".to_string(),
            next_resolve_at,
            upsert_reason: "meeting_party_return".to_string(),
        };
    }
    if preserve_personal_objective {
        let upsert_reason = if is_meeting {
            "meeting_party_unavailable"
        } else {
            "craft_warehouse_party_unavailable"
        }
        .to_string();
        return MarketBreakResumePlan {
            is_warehouse,
            is_meeting,
            preserve_personal_objective,
            action: "solo_unavailable".to_string(),
            next_resolve_at: input.timestamp + 30_000.0,
            upsert_reason,
        };
    }
    MarketBreakResumePlan {
        is_warehouse,
        is_meeting,
        preserve_personal_objective,
        action: "clan_wait".to_string(),
        next_resolve_at: input.timestamp,
        upsert_reason: "clan_party_return_wait".to_string(),
    }
}

#[derive(Debug, Clone)]
pub struct ColdApplyGatesInput {
    pub updated_activity: String,
    pub is_occupation: bool,
    pub has_economy_plan: bool,
    pub corrected_bids: bool,
    pub visit_sells: bool,
    pub has_forced_cleanup: bool,
    pub in_town: bool,
    pub released_aborted: bool,
    pub has_warehouse_plan: bool,
    pub is_adventurer: bool,
    pub state_activity: String,
    pub can_resume_market_sale: bool,
    pub cleanup_after_fight: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColdApplyGatesResult {
    pub execute_economy_plan: bool,
    pub deposit_warehouse: bool,
    pub transition_handoff: String, // "cleanup_trip" | "market_recovery" | "none"
}

pub fn plan_cold_apply_gates(input: &ColdApplyGatesInput) -> ColdApplyGatesResult {
    let execute_economy_plan = (input.updated_activity == "shopping" || input.is_occupation)
        && input.has_economy_plan
        && !input.corrected_bids
        && (!input.visit_sells || input.has_forced_cleanup);
    let deposit_warehouse =
        input.in_town && !input.released_aborted && input.has_warehouse_plan && input.is_adventurer;
    let transition_handoff = if input.cleanup_after_fight {
        "cleanup_trip"
    } else if input.state_activity == "resting" && input.can_resume_market_sale {
        "market_recovery"
    } else {
        "none"
    }
    .to_string();

    ColdApplyGatesResult {
        execute_economy_plan,
        deposit_warehouse,
        transition_handoff,
    }
}

#[derive(Debug, Clone)]
pub struct VerdictMemberInput {
    pub index: u32,
    pub character_id: f64,
    pub obj_spot_id: String,
    pub obj_reason: String,
    pub obj_priority: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BackgroundPartyVerdictPlan {
    pub forming_party_id: String,
    pub ground_member_index: Option<u32>,
    pub training: bool,
    pub meeting: bool,
}

pub fn plan_background_party_verdict(
    members: &[VerdictMemberInput],
    has_requested: bool,
) -> BackgroundPartyVerdictPlan {
    let mut sorted_ids: Vec<f64> = members.iter().map(|m| m.character_id).collect();
    sorted_ids.sort_by(|a, b| f64_cmp_asc(*a, *b));
    let id_parts: Vec<String> = sorted_ids
        .into_iter()
        .map(|id| format!("{}", num_or_zero(id)))
        .collect();
    let forming_party_id = format!("forming_{}", id_parts.join("_"));

    let ground = if has_requested {
        None
    } else {
        members.iter().find(|m| !m.obj_spot_id.is_empty())
    };
    let training = ground
        .map(|g| g.obj_reason == "dungeon_leveling")
        .unwrap_or(false);
    let meeting = ground
        .map(|g| {
            g.obj_priority == "preferred"
                && (training
                    || g.obj_reason == "party_progress"
                    || g.obj_reason == "no_solo_ground")
        })
        .unwrap_or(false);

    BackgroundPartyVerdictPlan {
        forming_party_id,
        ground_member_index: ground.map(|g| g.index),
        training,
        meeting,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_by_spot_prioritizes_deficit_and_handles_nan_wait_times() {
        let candidates = vec![
            SpotCandidateInput {
                index: 0,
                spot_id: "crowded".into(),
                level: 10.0,
                is_planned: false,
                is_party_waiter: true,
                wait_requested_at: 20.0,
            },
            SpotCandidateInput {
                index: 1,
                spot_id: "crowded".into(),
                level: 10.0,
                is_planned: false,
                is_party_waiter: true,
                wait_requested_at: 20.0,
            },
            SpotCandidateInput {
                index: 2,
                spot_id: "under_served".into(),
                level: 12.0,
                is_planned: false,
                is_party_waiter: true,
                wait_requested_at: 10.0,
            },
            SpotCandidateInput {
                index: 3,
                spot_id: "under_served".into(),
                level: 8.0,
                is_planned: false,
                is_party_waiter: true,
                wait_requested_at: f64::NAN,
            },
            SpotCandidateInput {
                index: 4,
                spot_id: "".into(),
                level: 5.0,
                is_planned: false,
                is_party_waiter: false,
                wait_requested_at: 0.0,
            },
        ];
        let active = vec![SpotCountEntry {
            spot_id: "crowded".into(),
            count: 5.0,
        }];
        let grouped = group_by_spot(&candidates, true, &active);
        assert_eq!(grouped.len(), 2);
        // under_served has deficit 2/1=2.0 vs crowded 2/6=0.333, and level 8 before 12
        assert_eq!(grouped[0], vec![3, 2]);
        assert_eq!(grouped[1], vec![0, 1]);

        // Negative control: without prioritize_party_wait and equal planned_count, ties fall back to group size.
        let non_priority = group_by_spot(
            &[
                candidates[0].clone(),
                candidates[1].clone(),
                candidates[2].clone(),
            ],
            false,
            &active,
        );
        assert_eq!(non_priority[0], vec![0, 1]);
        assert_eq!(non_priority[1], vec![2]);
    }

    #[test]
    fn group_by_objective_merges_meetings_injects_supports_and_sorts_by_priority() {
        let candidates = vec![
            ObjectiveCandidateInput {
                index: 0,
                key: "spot:s1".into(),
                spot_id: "s1".into(),
                level: 25.0,
                raw_level: 25.0,
                is_support: false,
                meeting_key: Some("gludio:20".into()),
                is_craft_material: false,
                is_party_waiter: true,
                objective_open: true,
                objective_required: false,
                objective_requested_at: 1000.0,
            },
            ObjectiveCandidateInput {
                index: 1,
                key: "spot:s2".into(),
                spot_id: "s2".into(),
                level: 24.0,
                raw_level: 24.0,
                is_support: true,
                meeting_key: Some("gludio:20".into()),
                is_craft_material: false,
                is_party_waiter: true,
                objective_open: true,
                objective_required: false,
                objective_requested_at: 1000.0,
            },
            ObjectiveCandidateInput {
                index: 2,
                key: "craft-material:mat1".into(),
                spot_id: "mat1".into(),
                level: 25.0,
                raw_level: 25.0,
                is_support: false,
                meeting_key: None,
                is_craft_material: true,
                is_party_waiter: true,
                objective_open: true,
                objective_required: true,
                objective_requested_at: 1000.0,
            },
        ];
        let grouped = group_by_objective(&candidates, 5, true, 5000.0, &[]);
        // Group 2 (required, priority >= 2.0) sorts ahead of merged meeting groups.
        assert_eq!(grouped[0], vec![1, 2]);
        // Group 0 and Group 1 both merge via meeting_key "gludio:20".
        assert_eq!(grouped[1], vec![1, 0]);
        assert_eq!(grouped[2], vec![1, 0]);
    }

    #[test]
    fn plan_party_recruitment_matches_seekers_routes_and_skips_material_conflicts() {
        let candidates = vec![
            RecruitCandidateInput {
                index: 0,
                level: 20.0,
                spot_id: "cruma".into(),
                key: "spot:cruma".into(),
                seeking: true,
                request_priority: "preferred".into(),
                is_craft_material_request: false,
                obj_spot_id: "cruma".into(),
                obj_npc_id: 0.0,
                obj_clan_goal_key: String::new(),
            },
            RecruitCandidateInput {
                index: 1,
                level: 21.0,
                spot_id: "other".into(),
                key: "craft-material:other".into(),
                seeking: false,
                request_priority: "preferred".into(),
                is_craft_material_request: true,
                obj_spot_id: "other".into(),
                obj_npc_id: 0.0,
                obj_clan_goal_key: String::new(),
            },
        ];
        let parties = vec![
            RecruitPartyInput {
                index: 0,
                leader_level: 22.0,
                leader_is_cold: false,
                spot_id: "dion".into(),
                member_count: 3,
                max_size: 5,
                has_travel: false,
                has_pve_encounter: false,
                has_pending_market_break: false,
                has_pending_recruits: false,
                has_objective: true,
                obj_grouping_key: "spot:dion".into(),
                obj_spot_id: "dion".into(),
                obj_npc_id: 701.0,
                obj_clan_goal_key: String::new(),
                obj_is_open_roster: true,
                obj_is_craft_material: false,
            },
            RecruitPartyInput {
                index: 1,
                leader_level: 22.0,
                leader_is_cold: true,
                spot_id: "other".into(),
                member_count: 2,
                max_size: 5,
                has_travel: false,
                has_pve_encounter: false,
                has_pending_market_break: false,
                has_pending_recruits: true, // skipped because leader is cold + pending recruits
                has_objective: false,
                obj_grouping_key: String::new(),
                obj_spot_id: String::new(),
                obj_npc_id: 0.0,
                obj_clan_goal_key: String::new(),
                obj_is_open_roster: true,
                obj_is_craft_material: false,
            },
        ];
        let plan = plan_party_recruitment(&candidates, &parties, 5.0);
        assert_eq!(plan.matched_parties.len(), 1);
        assert_eq!(plan.matched_parties[0].party_index, 0);
        assert_eq!(plan.matched_parties[0].candidate_indices, vec![0]);
        assert_eq!(plan.skipped_count, 0);
    }

    #[test]
    fn select_cooldown_candidates_handles_infinity_nan_and_party_dedup() {
        let sessions = vec![
            CooldownSessionInput {
                index: 0,
                loc_x: 100.0,
                loc_y: 0.0,
                hot_party_id: "p1".into(),
                party_keep_hot: false,
                party_raid_failure_ready: false,
                population_hot_at: 0.0,
                pvp_encounter: false,
            },
            CooldownSessionInput {
                index: 1,
                loc_x: 200.0,
                loc_y: 0.0,
                hot_party_id: "p1".into(), // duplicate party
                party_keep_hot: false,
                party_raid_failure_ready: false,
                population_hot_at: 0.0,
                pvp_encounter: false,
            },
            CooldownSessionInput {
                index: 2,
                loc_x: 50.0,
                loc_y: 0.0,
                hot_party_id: "p2".into(),
                party_keep_hot: false,
                party_raid_failure_ready: true, // bypasses radius & grace
                population_hot_at: 999.0,
                pvp_encounter: false,
            },
            CooldownSessionInput {
                index: 3,
                loc_x: f64::NAN,
                loc_y: 0.0,
                hot_party_id: String::new(),
                party_keep_hot: false,
                party_raid_failure_ready: false,
                population_hot_at: 0.0,
                pvp_encounter: false,
            },
        ];
        // No players => all distances are Infinity; must not panic on Infinity sort!
        let selected = select_cooldown_candidates(&sessions, &[], 1000.0, 1000.0, 5000.0, 10.0);
        assert_eq!(selected.len(), 3);
        assert_eq!(selected[0].index, 0);
        assert_eq!(selected[0].reason, "policy");
        assert_eq!(selected[1].index, 2);
        assert_eq!(selected[1].reason, "raid_failed");
        assert!(selected[1].ignore_visibility);
        assert_eq!(selected[2].index, 3);

        // Positive control with player at origin: index 0/1 too close (<= 1000), index 2 still selected via raid_failed
        let near_selected = select_cooldown_candidates(
            &sessions,
            &[PlayerLocInput { loc_x: 0.0, loc_y: 0.0 }],
            1000.0,
            1000.0,
            5000.0,
            10.0,
        );
        assert_eq!(near_selected.len(), 1);
        assert_eq!(near_selected[0].index, 2);
    }

    #[test]
    fn wal_reset_gates_and_forced_ceiling() {
        let base_pressure = CheckpointPressureInput {
            last_after_bytes: 300.0,
            last_before_bytes: 0.0,
            last_generation_bytes: 0.0,
            last_reset_at: 0.0,
            reset_wal_bytes: 100.0,
            reset_growth_bytes: 50.0,
        };
        let mut input = WalResetEvalInput {
            timestamp: 1000.0,
            wal_reset_running: false,
            next_wal_reset_at: 0.0,
            wal_reset_estimate_retry_at: 0.0,
            wal_truncate_estimate_ms: 60.0,
            checkpoint_in_flight: false,
            last_ok: true,
            last_mode: "passive".into(),
            last_busy: 0.0,
            last_log_frames: 20.0,
            last_checkpointed_frames: 20.0,
            pressure: base_pressure.clone(),
            busy_timeout_cfg_ms: 50.0,
            retry_cfg_ms: 100.0,
            cooldown_cfg_ms: 1000.0,
            activity_protected: true,
            governor_budget_ms: 50.0,
        };
        let first = evaluate_wal_reset(&input);
        assert!(!first.proceed);
        assert_eq!(first.refuse_reason.as_deref(), Some("estimate_over_budget"));
        assert_eq!(first.next_estimate_retry_at, 1000.0 + WAL_TRUNCATE_ESTIMATE_RETRY_MS);

        // Retry period reached -> estimate_retry runs
        input.wal_reset_estimate_retry_at = first.next_estimate_retry_at;
        input.timestamp = first.next_estimate_retry_at;
        let retried = evaluate_wal_reset(&input);
        assert!(retried.proceed);
        assert_eq!(retried.ran_as.as_deref(), Some("estimate_retry"));

        // Over 512MB ceiling -> forced_over_ceiling
        input.pressure.last_after_bytes = WAL_TRUNCATE_FORCE_WAL_BYTES;
        input.wal_reset_estimate_retry_at = 0.0;
        input.timestamp = 1000.0;
        let forced = evaluate_wal_reset(&input);
        assert!(forced.proceed);
        assert!(forced.forced);
        assert_eq!(forced.ran_as.as_deref(), Some("forced_over_ceiling"));
    }

    #[test]
    fn signed_zero_f64_key_and_js_round() {
        assert_eq!(f64_key(-0.0), f64_key(0.0));
        assert!(js_round(2.5) == 3.0);
        assert!(js_round(-0.5).is_sign_negative());
        assert!(js_round(f64::NAN).is_nan());
    }

    #[test]
    fn party_formation_budget_and_group_planning() {
        // Lag abort returns 0 budget and records deferral
        let aborted = party_formation_budget_gate(&FormationBudgetGateInput {
            enabled: true,
            background_party_enabled: true,
            party_formation_running: false,
            resolving: false,
            activity_protected: false,
            membership_writes_wait: false,
            player_budget_ms: 40.0,
            idle_budget_ms: 200.0,
            lag_ms: 100.0,
            lag_throttle_ms: 40.0,
            lag_abort_ms: 100.0,
        });
        assert!(!aborted.proceed);
        assert_eq!(aborted.budget_ms, 0.0);
        assert!(aborted.set_pending);
        assert!(aborted.record_deferral);

        // Positive control: idle with 0 lag proceeds with idle_budget_ms
        let ok = party_formation_budget_gate(&FormationBudgetGateInput {
            enabled: true,
            background_party_enabled: true,
            party_formation_running: false,
            resolving: false,
            activity_protected: false,
            membership_writes_wait: false,
            player_budget_ms: 40.0,
            idle_budget_ms: 200.0,
            lag_ms: 0.0,
            lag_throttle_ms: 40.0,
            lag_abort_ms: 100.0,
        });
        assert!(ok.proceed);
        assert_eq!(ok.budget_ms, 200.0);

        // Formation group planning: clan_required group sorts ahead; small group -> unformable
        let groups = vec![
            FormationGroupInput {
                group_index: 0,
                members: vec![FormationMemberInput {
                    index: 0,
                    character_id: 10.0,
                    objective_open: true,
                    objective_required: false,
                    is_clan_required: false,
                    is_training: false,
                    is_craft_material: false,
                    min_size: 2,
                    max_size: 5,
                    level_range: Some(5.0),
                    moved: false,
                }],
            },
            FormationGroupInput {
                group_index: 1,
                members: vec![
                    FormationMemberInput {
                        index: 1,
                        character_id: 11.0,
                        objective_open: true,
                        objective_required: true,
                        is_clan_required: true,
                        is_training: false,
                        is_craft_material: false,
                        min_size: 2,
                        max_size: 9,
                        level_range: None,
                        moved: true,
                    },
                    FormationMemberInput {
                        index: 2,
                        character_id: 12.0,
                        objective_open: true,
                        objective_required: true,
                        is_clan_required: true,
                        is_training: false,
                        is_craft_material: false,
                        min_size: 2,
                        max_size: 9,
                        level_range: None,
                        moved: false,
                    },
                ],
            },
        ];
        let plan = plan_formation_groups(&groups, 5, 5, 2, false, false, &[]);
        assert!(!plan.should_wait_slot); // clan_demand allows 1 slot!
        assert_eq!(plan.max_new_parties, 1);
        assert_eq!(plan.plans[0].group_index, 1);
        assert_eq!(plan.plans[0].action, "select");
        assert!(plan.plans[0].try_asked_first);
        assert_eq!(plan.plans[1].group_index, 0);
        assert_eq!(plan.plans[1].action, "unformable");
        assert_eq!(plan.plans[1].unformable_reason.as_deref(), Some("too_few_members"));
    }

    #[test]
    fn activation_ordering_craft_outcome_market_and_release_gate() {
        let ordered = order_activation_candidates(&[
            ActivationCandidateInput {
                index: 0,
                activity: "hunting".into(),
                is_busy: false,
                party_id: String::new(),
                party_active: false,
                has_craft_shop: false,
            },
            ActivationCandidateInput {
                index: 1,
                activity: "crafting".into(),
                is_busy: false,
                party_id: String::new(),
                party_active: false,
                has_craft_shop: true,
            },
            ActivationCandidateInput {
                index: 2,
                activity: "grouped".into(),
                is_busy: false,
                party_id: "p1".into(),
                party_active: true,
                has_craft_shop: false,
            },
            ActivationCandidateInput {
                index: 3,
                activity: "grouped".into(),
                is_busy: false,
                party_id: "p1".into(), // duplicate party
                party_active: true,
                has_craft_shop: false,
            },
            ActivationCandidateInput {
                index: 4,
                activity: "traveling".into(),
                is_busy: false,
                party_id: String::new(),
                party_active: false,
                has_craft_shop: false,
            },
        ]);
        assert_eq!(ordered, vec![2, 1, 0]);

        let craft_wait = plan_cold_craft_outcome(&CraftOutcomeInput {
            character_name: "Crafter".into(),
            craft_reason: "materials_changed".into(),
            craft_activity: "crafting".into(),
            batch_count: 1.0,
            product_name: "Sword".into(),
            station_id: "giran".into(),
            supplemented_parts: vec![],
        });
        assert!(!craft_wait.completed);
        assert!(craft_wait.should_recover_hunting);
        assert!(craft_wait.should_raise_reject);
        assert_eq!(craft_wait.reject_reason, "craft:materials_changed");

        let craft_done = plan_cold_craft_outcome(&CraftOutcomeInput {
            character_name: "Crafter".into(),
            craft_reason: "dual_sword_combined".into(),
            craft_activity: "crafting".into(),
            batch_count: 2.0,
            product_name: "Dual".into(),
            station_id: "giran".into(),
            supplemented_parts: vec!["5 Stem".into()],
        });
        assert!(craft_done.completed);
        assert_eq!(craft_done.event_type, "dual_sword_combine");
        assert_eq!(craft_done.event_weight, 3);
        assert_eq!(craft_done.event_summary, "Crafter combined 2x Dual at giran");
        assert_eq!(craft_done.supply_summary, "Crafter received 5 Stem for crafting");

        let intent = plan_market_listing_intent(&MarketListingIntentInput {
            phase: "cold".into(),
            activity: "shopping".into(),
            in_town: true,
            current_region: "giran".into(),
            town_visit_reason: "sell_inventory".into(),
            town_visit_completed: false,
            town_visit_town: "giran".into(),
            has_forced_market_cleanup: false,
            bag_floor_unload_reason: Some("weight".into()),
            has_unused_arrows: false,
            economy_activity: String::new(),
            goal_type: String::new(),
        });
        assert!(intent.should_open);
        assert!(intent.sale_visit);
        assert_eq!(intent.cleanup_source, "reason");
        assert_eq!(intent.cleanup_reason, "weight");

        assert!(!allow_ordinary_party_release(&OrdinaryPartyReleaseGateInput {
            phase_is_cold: true,
            hot_party_pending: false,
            party_active: true,
            has_clan_goal_or_op: false,
            has_war_or_takeover: false,
            is_raid_or_full_roster: true,
            has_pvp_encounter: false,
            reason: "siege_supply".into(),
            has_pve_encounter: false,
            has_cold_competition_wait: false,
            has_pending_market_break: false,
        }));
        assert!(allow_ordinary_party_release(&OrdinaryPartyReleaseGateInput {
            phase_is_cold: true,
            hot_party_pending: false,
            party_active: true,
            has_clan_goal_or_op: false,
            has_war_or_takeover: false,
            is_raid_or_full_roster: true,
            has_pvp_encounter: false,
            reason: "clan_rescue".into(),
            has_pve_encounter: false,
            has_cold_competition_wait: false,
            has_pending_market_break: false,
        }));

        let step = plan_market_step_outcome(&MarketStepPlanInput {
            purchased: false,
            improved: false,
            is_traveling: false,
            activity: "shopping".into(),
            crystals_ready: true,
            exchange_key: "k1".into(),
            last_exchange_key: "".into(),
            before_crystal_at: 10.0,
            after_crystal_at: 20.0,
            trip_edge: false,
            bag_unload: true,
            state_unload: true,
        });
        assert_eq!(step.post_purchase_action, "continue");
        assert_eq!(step.exchange_action, "wait_continue");
        assert!(step.wake_visit);
        assert!(step.begin_market_travel);

        let resume_hot = plan_market_break_resume(&MarketBreakResumeInput {
            cleanup_reason: "trade_meeting".into(),
            party_status: "hot".into(),
            same_objective: true,
            party_member_count: 2,
            party_max_size: 5,
            timestamp: 1000.0,
            party_next_resolve_at: 500.0,
        });
        assert_eq!(resume_hot.action, "meeting_hot");
        assert_eq!(resume_hot.next_resolve_at, 31_000.0);

        let resume_clan_wait = plan_market_break_resume(&MarketBreakResumeInput {
            cleanup_reason: "inventory_cleanup".into(),
            party_status: "dissolved".into(),
            same_objective: false,
            party_member_count: 0,
            party_max_size: 5,
            timestamp: 1000.0,
            party_next_resolve_at: 0.0,
        });
        assert_eq!(resume_clan_wait.action, "clan_wait");
        assert!(!resume_clan_wait.preserve_personal_objective);

        let apply_gates = plan_cold_apply_gates(&ColdApplyGatesInput {
            updated_activity: "shopping".into(),
            is_occupation: false,
            has_economy_plan: true,
            corrected_bids: false,
            visit_sells: true,
            has_forced_cleanup: false,
            in_town: true,
            released_aborted: false,
            has_warehouse_plan: true,
            is_adventurer: true,
            state_activity: "resting".into(),
            can_resume_market_sale: true,
            cleanup_after_fight: false,
        });
        assert!(!apply_gates.execute_economy_plan);
        assert!(apply_gates.deposit_warehouse);
        assert_eq!(apply_gates.transition_handoff, "market_recovery");

        let verdict_plan = plan_background_party_verdict(
            &[
                VerdictMemberInput {
                    index: 0,
                    character_id: 20.0,
                    obj_spot_id: String::new(),
                    obj_reason: String::new(),
                    obj_priority: String::new(),
                },
                VerdictMemberInput {
                    index: 1,
                    character_id: 10.0,
                    obj_spot_id: "dion_camp".into(),
                    obj_reason: "party_progress".into(),
                    obj_priority: "preferred".into(),
                },
            ],
            false,
        );
        assert_eq!(verdict_plan.forming_party_id, "forming_10_20");
        assert_eq!(verdict_plan.ground_member_index, Some(1));
        assert!(!verdict_plan.training);
        assert!(verdict_plan.meeting);
    }
}
