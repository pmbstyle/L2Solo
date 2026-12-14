//! Thin `worker_threads`-safe Node-API bindings for
//! `l2_population_state_core::cold_occupation_cache`.

use l2_population_state_core::cold_occupation_cache::{
    self, CommitBatchEntryInput, EligibilityInput, LifeOrderWalkerIndex, WalkerRun,
};
use napi_derive::napi;

#[napi(object)]
pub struct PopStCocWalkerRunInput {
    pub from_x: f64,
    pub from_y: f64,
    pub to_x: f64,
    pub to_y: f64,
    pub start_at: f64,
    pub end_at: f64,
}

#[napi(object)]
pub struct PopStCocWalkersNearResult {
    pub visited: u32,
    pub ids: Vec<f64>,
}

#[napi]
pub struct PopStCocLifeIndex {
    inner: LifeOrderWalkerIndex,
}

impl Default for PopStCocLifeIndex {
    fn default() -> Self {
        Self::new()
    }
}

#[napi]
impl PopStCocLifeIndex {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: LifeOrderWalkerIndex::new(),
        }
    }

    #[napi]
    pub fn upsert(
        &mut self,
        id: f64,
        updated_at: f64,
        walker: Option<PopStCocWalkerRunInput>,
    ) {
        let run = walker.map(|w| WalkerRun {
            from_x: w.from_x,
            from_y: w.from_y,
            to_x: w.to_x,
            to_y: w.to_y,
            start_at: w.start_at,
            end_at: w.end_at,
        });
        self.inner.upsert(id, updated_at, run);
    }

    #[napi]
    pub fn remove(&mut self, id: f64) {
        self.inner.remove(id);
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    pub fn has_effects(&self) -> bool {
        self.inner.has_effects()
    }

    #[napi]
    pub fn walker_count(&self) -> u32 {
        self.inner.walker_count()
    }

    #[napi]
    pub fn recent_ids(&self, limit: Option<f64>) -> Vec<f64> {
        self.inner.recent_ids(limit)
    }

    #[napi]
    pub fn walkers_near(
        &self,
        x: f64,
        y: f64,
        radius: f64,
        timestamp: f64,
    ) -> PopStCocWalkersNearResult {
        let res = self.inner.walkers_near(x, y, radius, timestamp);
        PopStCocWalkersNearResult {
            visited: res.visited,
            ids: res.ids,
        }
    }
}

#[napi(object)]
pub struct PopStCocEligibilityInput {
    pub has_character_id: Option<bool>,
    pub is_cold: Option<bool>,
    pub activity: Option<String>,
    pub has_party: Option<bool>,
    pub allow_lifecycle: Option<bool>,
    pub allow_party: Option<bool>,
    pub has_warehouse_workflow: Option<bool>,
    pub has_mammon_return: Option<bool>,
    pub busy_reason: Option<String>,
    pub has_background_party_id: Option<bool>,
    pub equipment_strategy: Option<String>,
    pub has_travel: Option<bool>,
    pub travel_arrival_activity: Option<String>,
    pub travel_reason: Option<String>,
}

#[napi(object)]
pub struct PopStCocEligibilityResult {
    pub ok: bool,
    pub reason: String,
}

fn to_core_eligibility(input: PopStCocEligibilityInput) -> EligibilityInput {
    EligibilityInput {
        has_character_id: input.has_character_id.unwrap_or(false),
        is_cold: input.is_cold.unwrap_or(false),
        activity: input.activity.unwrap_or_default(),
        has_party: input.has_party.unwrap_or(false),
        allow_lifecycle: input.allow_lifecycle.unwrap_or(false),
        allow_party: input.allow_party.unwrap_or(false),
        has_warehouse_workflow: input.has_warehouse_workflow.unwrap_or(false),
        has_mammon_return: input.has_mammon_return.unwrap_or(false),
        busy_reason: input.busy_reason,
        has_background_party_id: input.has_background_party_id.unwrap_or(false),
        equipment_strategy: input.equipment_strategy.unwrap_or_default(),
        has_travel: input.has_travel.unwrap_or(false),
        travel_arrival_activity: input.travel_arrival_activity.unwrap_or_default(),
        travel_reason: input.travel_reason.unwrap_or_default(),
    }
}

#[napi]
pub fn pop_st_coc_eligibility(input: PopStCocEligibilityInput) -> PopStCocEligibilityResult {
    let res = cold_occupation_cache::evaluate_eligibility(&to_core_eligibility(input));
    PopStCocEligibilityResult {
        ok: res.ok,
        reason: res.reason,
    }
}

#[napi(object)]
pub struct PopStCocCommitEntryInput {
    pub index: u32,
    pub character_id: f64,
    pub revision: f64,
    pub eligibility: PopStCocEligibilityInput,
    pub atomic_group_id: Option<String>,
    pub atomic_member_ids: Option<Vec<f64>>,
}

#[napi(object)]
pub struct PopStCocCommitRejectedOutput {
    pub character_id: f64,
    pub reason: String,
    pub detail: Option<String>,
}

#[napi(object)]
pub struct PopStCocCommitBatchPlanOutput {
    pub accepted_indices: Vec<u32>,
    pub rejected: Vec<PopStCocCommitRejectedOutput>,
}

#[napi]
pub fn pop_st_coc_plan_commit_batch(
    entries: Vec<PopStCocCommitEntryInput>,
    max_members: u32,
) -> PopStCocCommitBatchPlanOutput {
    let converted: Vec<CommitBatchEntryInput> = entries
        .into_iter()
        .map(|entry| CommitBatchEntryInput {
            index: entry.index,
            character_id: entry.character_id,
            revision: entry.revision,
            eligibility: to_core_eligibility(entry.eligibility),
            atomic_group_id: entry.atomic_group_id,
            atomic_member_ids: entry.atomic_member_ids.unwrap_or_default(),
        })
        .collect();
    let plan = cold_occupation_cache::plan_commit_batch(&converted, max_members as usize);
    PopStCocCommitBatchPlanOutput {
        accepted_indices: plan.accepted_indices,
        rejected: plan
            .rejected
            .into_iter()
            .map(|r| PopStCocCommitRejectedOutput {
                character_id: r.character_id,
                reason: r.reason,
                detail: r.detail,
            })
            .collect(),
    }
}
