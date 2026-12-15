//! Pure-safe domain kernels for `LifeStateCache` and `ColdSimulationOwner`.
//! Zero unsafe code, zero external dependencies, zero `napi` dependencies.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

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

// ===========================================================================
// LifeStateCache: Recency Order & Cold Walker Run Index
// ===========================================================================

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WalkerRun {
    pub from_x: f64,
    pub from_y: f64,
    pub to_x: f64,
    pub to_y: f64,
    pub start_at: f64,
    pub end_at: f64,
}

#[derive(Debug, Clone)]
struct OrderEntry {
    id: f64,
    at: f64,
    sequence: u64,
}

#[derive(Debug, Clone)]
struct WalkerEntry {
    id: f64,
    run: WalkerRun,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WalkersNearResult {
    pub visited: u32,
    pub ids: Vec<f64>,
}

#[inline]
fn cmp_at_desc(a: f64, b: f64) -> Ordering {
    match (a.is_nan(), b.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            let na = if a == 0.0 { 0.0 } else { a };
            let nb = if b == 0.0 { 0.0 } else { b };
            crate::f64_cmp_desc(na, nb)
        }
    }
}

#[inline]
fn cmp_order(a_at: f64, a_seq: u64, b_at: f64, b_seq: u64) -> Ordering {
    cmp_at_desc(a_at, b_at).then_with(|| a_seq.cmp(&b_seq))
}

#[derive(Debug, Default)]
pub struct LifeOrderWalkerIndex {
    ordered: Vec<OrderEntry>,
    order_map: HashMap<u64, (f64, u64)>,
    next_sequence: u64,
    walkers: BTreeMap<u64, WalkerEntry>,
    walker_seq_by_id: HashMap<u64, u64>,
    next_walker_seq: u64,
}

impl LifeOrderWalkerIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert(&mut self, id: f64, updated_at: f64, walker: Option<WalkerRun>) {
        let id_bits = f64_key(id);
        match self.order_map.get(&id_bits).copied() {
            Some((old_at, seq)) => {
                if cmp_at_desc(old_at, updated_at) != Ordering::Equal {
                    if let Ok(idx) = self
                        .ordered
                        .binary_search_by(|e| cmp_order(e.at, e.sequence, old_at, seq))
                    {
                        self.ordered.remove(idx);
                    }
                    let insert_idx = self
                        .ordered
                        .binary_search_by(|e| cmp_order(e.at, e.sequence, updated_at, seq))
                        .unwrap_or_else(|i| i);
                    self.ordered.insert(
                        insert_idx,
                        OrderEntry {
                            id,
                            at: updated_at,
                            sequence: seq,
                        },
                    );
                    self.order_map.insert(id_bits, (updated_at, seq));
                } else if id.to_bits() != 0.0_f64.to_bits() {
                    if let Ok(idx) = self
                        .ordered
                        .binary_search_by(|e| cmp_order(e.at, e.sequence, old_at, seq))
                    {
                        self.ordered[idx].id = id;
                    }
                }
            }
            None => {
                let seq = self.next_sequence;
                self.next_sequence += 1;
                let insert_idx = self
                    .ordered
                    .binary_search_by(|e| cmp_order(e.at, e.sequence, updated_at, seq))
                    .unwrap_or_else(|i| i);
                self.ordered.insert(
                    insert_idx,
                    OrderEntry {
                        id,
                        at: updated_at,
                        sequence: seq,
                    },
                );
                self.order_map.insert(id_bits, (updated_at, seq));
            }
        }

        match walker {
            Some(run) => {
                if let Some(&wseq) = self.walker_seq_by_id.get(&id_bits) {
                    self.walkers.insert(wseq, WalkerEntry { id, run });
                } else {
                    let wseq = self.next_walker_seq;
                    self.next_walker_seq += 1;
                    self.walker_seq_by_id.insert(id_bits, wseq);
                    self.walkers.insert(wseq, WalkerEntry { id, run });
                }
            }
            None => {
                if let Some(wseq) = self.walker_seq_by_id.remove(&id_bits) {
                    self.walkers.remove(&wseq);
                }
            }
        }
    }

    pub fn remove(&mut self, id: f64) {
        let id_bits = f64_key(id);
        if let Some(wseq) = self.walker_seq_by_id.remove(&id_bits) {
            self.walkers.remove(&wseq);
        }
        if let Some((old_at, seq)) = self.order_map.remove(&id_bits) {
            if let Ok(idx) = self
                .ordered
                .binary_search_by(|e| cmp_order(e.at, e.sequence, old_at, seq))
            {
                self.ordered.remove(idx);
            }
        }
    }

    pub fn clear(&mut self) {
        self.ordered.clear();
        self.order_map.clear();
        self.walkers.clear();
        self.walker_seq_by_id.clear();
    }

    pub fn has_effects(&self) -> bool {
        !self.ordered.is_empty() || !self.order_map.is_empty() || !self.walkers.is_empty()
    }

    pub fn walker_count(&self) -> u32 {
        self.walkers.len() as u32
    }

    pub fn recent_ids(&self, limit: Option<f64>) -> Vec<f64> {
        let len = self.ordered.len();
        let count = match limit {
            None => len,
            Some(v) => {
                if v.is_nan() {
                    0
                } else if v.is_infinite() {
                    if v.is_sign_positive() {
                        len
                    } else {
                        0
                    }
                } else {
                    let t = v.trunc();
                    if t < 0.0 {
                        let abs = -t;
                        if abs >= len as f64 {
                            0
                        } else {
                            len - (abs as usize)
                        }
                    } else if t >= len as f64 {
                        len
                    } else {
                        t as usize
                    }
                }
            }
        };
        self.ordered[..count].iter().map(|e| e.id).collect()
    }

    pub fn walkers_near(&self, x: f64, y: f64, radius: f64, timestamp: f64) -> WalkersNearResult {
        let visited = self.walkers.len() as u32;
        let r2 = radius * radius;
        let mut ids = Vec::new();
        for entry in self.walkers.values() {
            let run = &entry.run;
            if timestamp < run.start_at || timestamp > run.end_at {
                continue;
            }
            let denom = crate::js_max(1.0, run.end_at - run.start_at);
            let progress = (timestamp - run.start_at) / denom;
            let px = run.from_x + (run.to_x - run.from_x) * progress;
            let py = run.from_y + (run.to_y - run.from_y) * progress;
            let dx = px - x;
            let dy = py - y;
            if dx * dx + dy * dy <= r2 {
                ids.push(entry.id);
            }
        }
        WalkersNearResult { visited, ids }
    }
}

// ===========================================================================
// ColdSimulationOwner: Eligibility & Atomic Batch Commit Planning
// ===========================================================================

#[derive(Debug, Clone, Default)]
pub struct EligibilityInput {
    pub has_character_id: bool,
    pub is_cold: bool,
    pub activity: String,
    pub has_party: bool,
    pub allow_lifecycle: bool,
    pub allow_party: bool,
    pub has_warehouse_workflow: bool,
    pub has_mammon_return: bool,
    pub busy_reason: Option<String>,
    pub has_background_party_id: bool,
    pub equipment_strategy: String,
    pub has_travel: bool,
    pub travel_arrival_activity: String,
    pub travel_reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EligibilityResult {
    pub ok: bool,
    pub reason: String,
}

#[inline]
fn is_simple_activity(activity: &str) -> bool {
    matches!(activity, "hunting" | "resting" | "traveling" | "dead")
}

#[inline]
fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    if needle.len() > haystack.len() {
        return false;
    }
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    h.windows(n.len())
        .any(|w| w.iter().zip(n).all(|(a, b)| a.to_ascii_lowercase() == *b))
}

pub fn evaluate_eligibility(input: &EligibilityInput) -> EligibilityResult {
    let fail = |reason: &str| EligibilityResult {
        ok: false,
        reason: reason.to_string(),
    };
    let ok = |reason: &str| EligibilityResult {
        ok: true,
        reason: reason.to_string(),
    };

    if !input.has_character_id {
        return fail("missing_state");
    }
    if !input.is_cold {
        return fail("not_cold");
    }
    if !is_simple_activity(&input.activity) && !input.allow_lifecycle {
        return fail("legacy_activity");
    }
    if input.has_party && !input.allow_party {
        return fail("background_party");
    }
    if input.allow_lifecycle {
        return ok(if input.has_party {
            "background_party_cold"
        } else {
            "trusted_cold_lifecycle"
        });
    }
    if input.has_warehouse_workflow {
        return fail("warehouse_state");
    }
    if input.has_mammon_return {
        return fail("craft_state");
    }
    if let Some(reason) = &input.busy_reason {
        return EligibilityResult {
            ok: false,
            reason: reason.clone(),
        };
    }
    if input.has_background_party_id && !input.allow_party {
        return fail("background_party");
    }
    if matches!(input.equipment_strategy.as_str(), "market" | "craft") {
        return EligibilityResult {
            ok: false,
            reason: format!("{}_plan", input.equipment_strategy),
        };
    }
    if input.activity == "traveling" && input.has_travel {
        let arrival = if input.travel_arrival_activity.is_empty() {
            "shopping"
        } else {
            input.travel_arrival_activity.as_str()
        };
        if !is_simple_activity(arrival) {
            return fail("legacy_travel");
        }
        if contains_ascii_ci(&input.travel_reason, "market")
            || contains_ascii_ci(&input.travel_reason, "shop")
            || contains_ascii_ci(&input.travel_reason, "sell")
            || contains_ascii_ci(&input.travel_reason, "buy")
        {
            return fail("market_state");
        }
        if contains_ascii_ci(&input.travel_reason, "craft") {
            return fail("craft_state");
        }
    }
    ok(if input.has_party {
        "background_party_cold"
    } else {
        "simple_solo_cold"
    })
}

#[derive(Debug, Clone)]
pub struct CommitBatchEntryInput {
    pub index: u32,
    pub character_id: f64,
    pub revision: f64,
    pub eligibility: EligibilityInput,
    pub atomic_group_id: Option<String>,
    pub atomic_member_ids: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommitRejected {
    pub character_id: f64,
    pub reason: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommitBatchPlan {
    pub accepted_indices: Vec<u32>,
    pub rejected: Vec<CommitRejected>,
}

#[inline]
fn is_valid_revision(rev: f64) -> bool {
    rev.is_finite() && rev >= 0.0 && rev <= 9_007_199_254_740_991.0 && rev.fract() == 0.0
}

#[inline]
fn is_truthy_number(v: f64) -> bool {
    v != 0.0 && !v.is_nan()
}

pub fn plan_commit_batch(entries: &[CommitBatchEntryInput], max_members: usize) -> CommitBatchPlan {
    let limit = entries.len().min(max_members);
    let mut rejected = Vec::new();
    let mut accepted: Vec<(u32, f64, Option<String>)> = Vec::new();
    let mut grouped_entries: HashMap<String, (Vec<f64>, Vec<f64>)> = HashMap::new();

    for entry in &entries[..limit] {
        let partition = evaluate_eligibility(&entry.eligibility);
        let group_id = entry
            .atomic_group_id
            .as_ref()
            .filter(|s| !s.is_empty())
            .cloned();
        if let Some(gid) = &group_id {
            let group = grouped_entries
                .entry(gid.clone())
                .or_insert_with(|| (entry.atomic_member_ids.clone(), Vec::new()));
            group.1.push(entry.character_id);
        }
        let valid_revision = is_valid_revision(entry.revision);
        if !valid_revision || !partition.ok {
            rejected.push(CommitRejected {
                character_id: entry.character_id,
                reason: if !valid_revision {
                    "invalid_revision".to_string()
                } else {
                    "partition_rejected".to_string()
                },
                detail: if !partition.ok {
                    Some(partition.reason)
                } else {
                    None
                },
            });
            continue;
        }
        accepted.push((entry.index, entry.character_id, group_id));
    }

    let mut aborted_groups: HashMap<String, &'static str> = HashMap::new();
    for (group_id, (first_member_ids, present_char_ids)) in &grouped_entries {
        let expected_ids: HashSet<u64> = first_member_ids
            .iter()
            .copied()
            .filter(|&v| is_truthy_number(v))
            .map(f64_key)
            .collect();
        let present_ids: HashSet<u64> = present_char_ids
            .iter()
            .copied()
            .filter(|&v| is_truthy_number(v))
            .map(f64_key)
            .collect();
        let valid_ids: HashSet<u64> = accepted
            .iter()
            .filter(|(_, _, gid)| gid.as_deref() == Some(group_id.as_str()))
            .map(|(_, cid, _)| *cid)
            .filter(|&v| is_truthy_number(v))
            .map(f64_key)
            .collect();
        let complete = !expected_ids.is_empty()
            && expected_ids.len() == present_ids.len()
            && expected_ids.iter().all(|id| present_ids.contains(id));
        if !complete || valid_ids.len() != present_ids.len() {
            aborted_groups.insert(
                group_id.clone(),
                if !complete {
                    "party_group_incomplete"
                } else {
                    "party_group_invalid"
                },
            );
        }
    }

    let mut accepted_indices = Vec::with_capacity(accepted.len());
    for (index, character_id, group_id) in accepted {
        if let Some(gid) = group_id.as_deref() {
            if let Some(detail) = aborted_groups.get(gid) {
                rejected.push(CommitRejected {
                    character_id,
                    reason: "party_group_aborted".to_string(),
                    detail: Some((*detail).to_string()),
                });
                continue;
            }
        }
        accepted_indices.push(index);
    }

    CommitBatchPlan {
        accepted_indices,
        rejected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solo_cold_input() -> EligibilityInput {
        EligibilityInput {
            has_character_id: true,
            is_cold: true,
            activity: "hunting".to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn life_order_preserves_descending_updated_at_and_first_insertion_on_ties() {
        let mut idx = LifeOrderWalkerIndex::new();
        idx.upsert(1.0, 10.0, None);
        idx.upsert(2.0, 10.0, None);
        idx.upsert(3.0, 20.0, None);
        assert_eq!(idx.recent_ids(None), vec![3.0, 1.0, 2.0]);

        // Updating an existing id preserves its original sequence on tie
        idx.upsert(1.0, 20.0, None);
        assert_eq!(idx.recent_ids(None), vec![1.0, 3.0, 2.0]);
        idx.upsert(1.0, 10.0, None);
        assert_eq!(idx.recent_ids(None), vec![3.0, 1.0, 2.0]);

        // Deleting forgets sequence, re-inserting appends after existing ties
        idx.remove(1.0);
        idx.upsert(1.0, 10.0, None);
        assert_eq!(idx.recent_ids(None), vec![3.0, 2.0, 1.0]);
    }

    #[test]
    fn life_order_handles_slice_edge_cases_and_float_keys() {
        let mut idx = LifeOrderWalkerIndex::new();
        idx.upsert(-0.0, 0.0, None);
        idx.upsert(0.0, -0.0, None); // same SameValueZero key as -0.0
        idx.upsert(f64::NAN, f64::NAN, None);
        idx.upsert(f64::INFINITY, 5.0, None);
        assert_eq!(idx.recent_ids(None).len(), 3);
        assert_eq!(idx.recent_ids(Some(0.0)), vec![]);
        assert_eq!(idx.recent_ids(Some(f64::NAN)), vec![]);
        assert_eq!(idx.recent_ids(Some(-1.0)).len(), 2);
        assert_eq!(idx.recent_ids(Some(-10.0)), vec![]);
        assert_eq!(idx.recent_ids(Some(f64::INFINITY)).len(), 3);
        assert_eq!(idx.recent_ids(Some(f64::NEG_INFINITY)), vec![]);

        idx.remove(f64::NAN);
        assert_eq!(idx.recent_ids(None).len(), 2);
        idx.clear();
        assert!(!idx.has_effects());
        assert_eq!(idx.recent_ids(None), vec![]);
    }

    #[test]
    fn walkers_near_interpolates_and_handles_nan_infinity_and_insertion_order() {
        let mut idx = LifeOrderWalkerIndex::new();
        idx.upsert(
            4100.0,
            100.0,
            Some(WalkerRun {
                from_x: 0.0,
                from_y: 0.0,
                to_x: 1000.0,
                to_y: 0.0,
                start_at: 100.0,
                end_at: 200.0,
            }),
        );
        idx.upsert(
            4101.0,
            100.0,
            Some(WalkerRun {
                from_x: 0.0,
                from_y: 0.0,
                to_x: 1000.0,
                to_y: 0.0,
                start_at: 100.0,
                end_at: 100.0, // zero duration -> denom clamps to 1.0
            }),
        );
        assert_eq!(idx.walker_count(), 2);

        let mid = idx.walkers_near(500.0, 0.0, 50.0, 150.0);
        assert_eq!(mid.visited, 2);
        assert_eq!(mid.ids, vec![4100.0]);

        let start = idx.walkers_near(0.0, 0.0, 10.0, 100.0);
        assert_eq!(start.ids, vec![4100.0, 4101.0]);

        // Negative control: NaN timestamp or NaN radius returns empty
        assert_eq!(idx.walkers_near(500.0, 0.0, 50.0, f64::NAN).ids, vec![]);
        assert_eq!(idx.walkers_near(500.0, 0.0, f64::NAN, 150.0).ids, vec![]);

        // Update removes walker when run becomes None
        idx.upsert(4100.0, 110.0, None);
        assert_eq!(idx.walker_count(), 1);
    }

    #[test]
    fn eligibility_covers_positive_and_negative_controls() {
        assert_eq!(
            evaluate_eligibility(&solo_cold_input()),
            EligibilityResult {
                ok: true,
                reason: "simple_solo_cold".to_string()
            }
        );

        let mut missing = solo_cold_input();
        missing.has_character_id = false;
        assert_eq!(evaluate_eligibility(&missing).reason, "missing_state");

        let mut not_cold = solo_cold_input();
        not_cold.is_cold = false;
        assert_eq!(evaluate_eligibility(&not_cold).reason, "not_cold");

        let mut legacy = solo_cold_input();
        legacy.activity = "shopping".to_string();
        assert_eq!(evaluate_eligibility(&legacy).reason, "legacy_activity");
        legacy.allow_lifecycle = true;
        assert_eq!(
            evaluate_eligibility(&legacy),
            EligibilityResult {
                ok: true,
                reason: "trusted_cold_lifecycle".to_string()
            }
        );

        let mut travel_market = solo_cold_input();
        travel_market.activity = "traveling".to_string();
        travel_market.has_travel = true;
        travel_market.travel_arrival_activity = "hunting".to_string();
        travel_market.travel_reason = "Go To Market".to_string();
        assert_eq!(evaluate_eligibility(&travel_market).reason, "market_state");

        travel_market.travel_reason = "Craft_Run".to_string();
        assert_eq!(evaluate_eligibility(&travel_market).reason, "craft_state");

        let mut plan = solo_cold_input();
        plan.equipment_strategy = "craft".to_string();
        assert_eq!(evaluate_eligibility(&plan).reason, "craft_plan");
    }

    #[test]
    fn plan_commit_batch_handles_partial_stale_and_atomic_groups() {
        let ok_entry = |index: u32, cid: f64, rev: f64| CommitBatchEntryInput {
            index,
            character_id: cid,
            revision: rev,
            eligibility: solo_cold_input(),
            atomic_group_id: None,
            atomic_member_ids: Vec::new(),
        };

        let mut invalid_elig = solo_cold_input();
        invalid_elig.is_cold = false;

        let entries = vec![
            ok_entry(0, 10.0, 1.0),
            ok_entry(1, 11.0, f64::NAN), // invalid revision
            CommitBatchEntryInput {
                index: 2,
                character_id: 12.0,
                revision: 1.0,
                eligibility: invalid_elig,
                atomic_group_id: Some("g1".to_string()),
                atomic_member_ids: vec![12.0, 13.0],
            },
            CommitBatchEntryInput {
                index: 3,
                character_id: 13.0,
                revision: 2.0,
                eligibility: EligibilityInput {
                    allow_party: true,
                    has_party: true,
                    ..solo_cold_input()
                },
                atomic_group_id: Some("g1".to_string()),
                atomic_member_ids: vec![12.0, 13.0],
            },
            CommitBatchEntryInput {
                index: 4,
                character_id: 14.0,
                revision: 0.0,
                eligibility: solo_cold_input(),
                atomic_group_id: Some("g2".to_string()),
                atomic_member_ids: vec![14.0, 15.0], // 15 missing -> incomplete
            },
        ];

        let plan = plan_commit_batch(&entries, 40);
        assert_eq!(plan.accepted_indices, vec![0]);
        assert_eq!(
            plan.rejected,
            vec![
                CommitRejected {
                    character_id: 11.0,
                    reason: "invalid_revision".to_string(),
                    detail: None,
                },
                CommitRejected {
                    character_id: 12.0,
                    reason: "partition_rejected".to_string(),
                    detail: Some("not_cold".to_string()),
                },
                CommitRejected {
                    character_id: 13.0,
                    reason: "party_group_aborted".to_string(),
                    detail: Some("party_group_invalid".to_string()),
                },
                CommitRejected {
                    character_id: 14.0,
                    reason: "party_group_aborted".to_string(),
                    detail: Some("party_group_incomplete".to_string()),
                },
            ]
        );
    }
}
