//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_population_core::clan_brains_policy`.

use l2_bot_population_core::clan_brains_policy::{
    self as core, BrainCandidateStub, CandidateFingerprintInput, CandidateMarketIn,
    CandidateOut, CandidateSourceIn, ClanBrainStore, FpEquippedItem, FpMember, GoalStallInput,
    GoalStallOutput, MemberPlanIn, NetworkWishIn, PrevGoalRef, ReviewStore, ReviewStoreCounts,
    SnapshotAssembleInput, StallCurrentCandidateIn, StallMemberIn, TitleBrainStore, TrackClanInput,
    WatchDemandInput, TESSERA_BATCH, TESSERA_COLORS, TESSERA_PIXELS,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ============================================================================
// 1. CrestGeneration: Monogram & TesseraSampler
// ============================================================================

#[napi]
pub fn bot_pop_cb_monogram_colors() -> Vec<String> {
    core::monogram_color_names()
}

#[napi]
pub fn bot_pop_cb_normalize_monogram(value: String) -> Option<String> {
    core::normalize_monogram(&value)
}

#[napi]
pub fn bot_pop_cb_normalize_monogram_color(value: String) -> Option<String> {
    core::normalize_monogram_color(&value)
}

#[napi]
pub fn bot_pop_cb_monogram_tokens(
    letter: String,
    palette_rgb: Int32Array,
    width: i32,
    height: i32,
    color: Option<String>,
) -> Int32Array {
    let pairs = core::monogram_tokens(
        &letter,
        palette_rgb.as_ref(),
        width,
        height,
        color.as_deref().unwrap_or("gold"),
    );
    let mut flat = Vec::with_capacity(pairs.len() * 2);
    for (pixel, token) in pairs {
        flat.push(pixel);
        flat.push(i32::try_from(token).unwrap_or(i32::MAX));
    }
    Int32Array::new(flat)
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_pop_cb_tessera_init(
    palette_rgb: Int32Array,
    monogram: String,
    monogram_color: String,
    text: Float32Array,
    pooled: Float32Array,
    mut tokens_out: BigInt64Array,
    mut text_batch_out: Float32Array,
    mut pooled_batch_out: Float32Array,
    mut remaining_out: Float32Array,
    mut unconditional_out: Uint8Array,
) -> Result<u32> {
    if tokens_out.len() < TESSERA_BATCH * TESSERA_PIXELS
        || remaining_out.len() < TESSERA_BATCH
        || unconditional_out.len() < TESSERA_BATCH
        || text_batch_out.len() < TESSERA_BATCH * text.len()
        || pooled_batch_out.len() < TESSERA_BATCH * pooled.len()
    {
        return Err(Error::from_reason("tessera_init output buffers too small"));
    }
    Ok(core::tessera_init(
        palette_rgb.as_ref(),
        &monogram,
        &monogram_color,
        text.as_ref(),
        pooled.as_ref(),
        tokens_out.as_mut(),
        text_batch_out.as_mut(),
        pooled_batch_out.as_mut(),
        remaining_out.as_mut(),
        unconditional_out.as_mut(),
    ))
}

#[napi]
pub fn bot_pop_cb_tessera_step(
    step: u32,
    editable_pixels: u32,
    logits: Float32Array,
    mut tokens: BigInt64Array,
    mut remaining: Float32Array,
    mut probabilities: Float32Array,
    randoms: Float64Array,
) -> Result<()> {
    let min_probs = TESSERA_BATCH * TESSERA_PIXELS * TESSERA_COLORS;
    let min_tokens = TESSERA_BATCH * TESSERA_PIXELS;
    if logits.len() < min_probs
        || probabilities.len() < min_probs
        || tokens.len() < min_tokens
        || remaining.len() < TESSERA_BATCH
    {
        return Err(Error::from_reason("tessera_step buffers too small"));
    }
    core::tessera_step(
        step,
        editable_pixels,
        logits.as_ref(),
        tokens.as_mut(),
        remaining.as_mut(),
        probabilities.as_mut(),
        randoms.as_ref(),
    );
    Ok(())
}

#[napi]
pub fn bot_pop_cb_tessera_to_base64(
    tokens: BigInt64Array,
    palette_rgb: Int32Array,
) -> Result<Vec<String>> {
    if tokens.len() < TESSERA_BATCH * TESSERA_PIXELS {
        return Err(Error::from_reason("tessera_to_base64 tokens buffer too small"));
    }
    Ok(core::tessera_to_base64(tokens.as_ref(), palette_rgb.as_ref()))
}

// ============================================================================
// 2. ClanGoalCandidateService
// ============================================================================

#[napi(object)]
pub struct JsFpEquippedItem {
    pub self_id: f64,
    pub slot: f64,
    pub rank: String,
}

#[napi(object)]
pub struct JsFpMember {
    pub member_id: f64,
    pub level: f64,
    pub simulation_revision: f64,
    pub phase: String,
    pub party_id: String,
    pub equipped: Vec<JsFpEquippedItem>,
}

#[napi(object)]
pub struct JsCandidateFingerprintInput {
    pub clan_id: f64,
    pub clan_level: f64,
    pub state_updated_at: f64,
    pub warehouse_revision: f64,
    pub prev_goal_key: String,
    pub prev_goal_status: String,
    pub prev_goal_updated_at: f64,
    pub members: Vec<JsFpMember>,
}

#[napi]
pub fn bot_pop_cb_candidate_fingerprint(input: JsCandidateFingerprintInput) -> String {
    let core_in = CandidateFingerprintInput {
        clan_id: input.clan_id,
        clan_level: input.clan_level,
        state_updated_at: input.state_updated_at,
        warehouse_revision: input.warehouse_revision,
        prev_goal_key: input.prev_goal_key,
        prev_goal_status: input.prev_goal_status,
        prev_goal_updated_at: input.prev_goal_updated_at,
        members: input
            .members
            .into_iter()
            .map(|m| FpMember {
                member_id: m.member_id,
                level: m.level,
                simulation_revision: m.simulation_revision,
                phase: m.phase,
                party_id: m.party_id,
                equipped: m
                    .equipped
                    .into_iter()
                    .map(|e| FpEquippedItem {
                        self_id: e.self_id,
                        slot: e.slot,
                        rank: e.rank,
                    })
                    .collect(),
            })
            .collect(),
    };
    core::candidate_fingerprint(&core_in)
}

#[napi(object)]
pub struct JsStallMemberIn {
    pub member_id: f64,
    pub party_id: String,
    pub spot_id: String,
    pub has_objective: bool,
    pub has_objective_goal_key: bool,
    pub objective_goal_key: String,
    pub objective_priority: String,
    pub objective_status: String,
    pub objective_last_matched_at: f64,
}

#[napi(object)]
pub struct JsStallCurrentCandidateIn {
    pub route_available: bool,
    pub party_need: String,
    pub source_spot_id: String,
}

#[napi(object)]
pub struct JsGoalStallInput {
    pub has_prev_goal: bool,
    pub prev_goal_type: String,
    pub prev_goal_status: String,
    pub prev_goal_key: String,
    pub prev_goal_progress_at: f64,
    pub prev_goal_created_at: f64,
    pub prev_goal_updated_at: f64,
    pub prev_goal_assigned_member_ids: Vec<f64>,
    pub now: f64,
    pub hard_stall_ms: f64,
    pub party_stall_ms: f64,
    pub members: Vec<JsStallMemberIn>,
    pub current_candidate: Option<JsStallCurrentCandidateIn>,
}

#[napi(object)]
pub struct JsGoalStallOutput {
    pub stalled: bool,
    pub reason: Option<String>,
    pub age_ms: Option<f64>,
    pub hard_stall_ms: Option<f64>,
    pub party_stall_ms: Option<f64>,
    pub active_at_objective: Option<bool>,
    pub recent_match_at: Option<f64>,
    pub assigned_members: Option<f64>,
    pub open_objectives: Option<f64>,
    pub conflicting_party_count: Option<f64>,
    pub source_spot_id: Option<String>,
    pub has_source_spot_id: bool,
}

fn map_stall_out(out: GoalStallOutput) -> JsGoalStallOutput {
    JsGoalStallOutput {
        stalled: out.stalled,
        reason: out.reason,
        age_ms: out.age_ms,
        hard_stall_ms: out.hard_stall_ms,
        party_stall_ms: out.party_stall_ms,
        active_at_objective: out.active_at_objective,
        recent_match_at: out.recent_match_at,
        assigned_members: out.assigned_members,
        open_objectives: out.open_objectives,
        conflicting_party_count: out.conflicting_party_count,
        source_spot_id: out.source_spot_id,
        has_source_spot_id: out.has_source_spot_id,
    }
}

fn map_stall_members(members: Vec<JsStallMemberIn>) -> Vec<StallMemberIn> {
    members
        .into_iter()
        .map(|m| StallMemberIn {
            member_id: m.member_id,
            party_id: m.party_id,
            spot_id: m.spot_id,
            has_objective: m.has_objective,
            has_objective_goal_key: m.has_objective_goal_key,
            objective_goal_key: m.objective_goal_key,
            objective_priority: m.objective_priority,
            objective_status: m.objective_status,
            objective_last_matched_at: m.objective_last_matched_at,
        })
        .collect()
}

#[napi]
pub fn bot_pop_cb_goal_stall_assessment(input: JsGoalStallInput) -> JsGoalStallOutput {
    let core_in = GoalStallInput {
        has_prev_goal: input.has_prev_goal,
        prev_goal_type: input.prev_goal_type,
        prev_goal_status: input.prev_goal_status,
        prev_goal_key: input.prev_goal_key,
        prev_goal_progress_at: input.prev_goal_progress_at,
        prev_goal_created_at: input.prev_goal_created_at,
        prev_goal_updated_at: input.prev_goal_updated_at,
        prev_goal_assigned_member_ids: input.prev_goal_assigned_member_ids,
        now: input.now,
        hard_stall_ms: input.hard_stall_ms,
        party_stall_ms: input.party_stall_ms,
        members: map_stall_members(input.members),
        current_candidate: input.current_candidate.map(|c| StallCurrentCandidateIn {
            route_available: c.route_available,
            party_need: c.party_need,
            source_spot_id: c.source_spot_id,
        }),
    };
    map_stall_out(core::goal_stall_assessment(&core_in))
}

#[napi(object)]
pub struct JsCandidateSourceIn {
    pub spot_id: String,
    pub npc_id: f64,
    pub npc_name: String,
    pub source_kind: String,
    pub raid_boss: bool,
    pub raid_roster_size: f64,
}

#[napi(object)]
pub struct JsCandidateMarketIn {
    pub town: String,
    pub price: f64,
    pub source_type: String,
}

#[napi(object)]
pub struct JsMemberPlanIn {
    pub member_id: f64,
    pub member_name: String,
    pub level: f64,
    pub has_level: bool,
    pub phase: String,
    pub role: String,
    pub has_plan: bool,
    pub is_acquisition: bool,
    pub priority: f64,
    pub plan_priority: f64,
    pub route_kind: String,
    pub target_self_id: f64,
    pub target_name: String,
    pub target_slot: f64,
    pub grade: String,
    pub plan_status: String,
    pub expected_kills: f64,
    pub expected_effort: Option<f64>,
    pub party_need: String,
    pub reason: String,
    pub party_need_reason: String,
    pub source: Option<JsCandidateSourceIn>,
    pub market: Option<JsCandidateMarketIn>,
}

#[napi(object)]
pub struct JsNetworkWishIn {
    pub kind: String,
    pub member_id: f64,
    pub item_id: f64,
}

#[napi(object)]
pub struct JsPrevGoalRef {
    pub is_equipment: bool,
    pub status: String,
    pub key: String,
    pub member_id: f64,
    pub item_id: f64,
    pub slot: f64,
    pub progress_at: f64,
    pub created_at: f64,
    pub updated_at: f64,
    pub assigned_member_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsCandidateSourceOut {
    pub spot_id: Option<String>,
    pub npc_id: Option<f64>,
    pub npc_name: Option<String>,
    pub source_kind: Option<String>,
    pub raid_boss: bool,
    pub raid_roster_size: f64,
}

#[napi(object)]
pub struct JsCandidateMarketOut {
    pub town: Option<String>,
    pub price: f64,
    pub source_type: Option<String>,
}

#[napi(object)]
pub struct JsCandidateRouteOut {
    pub kind: String,
    pub available: bool,
    pub status: String,
    pub expected_kills: f64,
    pub expected_effort: f64,
    pub party_need: String,
    pub source: Option<JsCandidateSourceOut>,
    pub market: Option<JsCandidateMarketOut>,
}

#[napi(object)]
pub struct JsCandidateBeneficiaryOut {
    pub id: f64,
    pub name: String,
    pub level: f64,
    pub role: String,
}

#[napi(object)]
pub struct JsCandidateItemOut {
    pub id: f64,
    pub name: String,
    pub grade: String,
    pub slot: f64,
}

#[napi(object)]
pub struct JsCandidateAssessmentOut {
    pub server_rank: u32,
    pub priority: f64,
    pub current: bool,
    pub reason: String,
}

#[napi(object)]
pub struct JsCandidateOut {
    pub id: String,
    #[napi(js_name = "type")]
    pub kind: String,
    pub member_id: f64,
    pub item_id: f64,
    pub slot: f64,
    pub beneficiary: JsCandidateBeneficiaryOut,
    pub item: JsCandidateItemOut,
    pub assessment: JsCandidateAssessmentOut,
    pub route: JsCandidateRouteOut,
    pub blockers: Vec<String>,
}

fn map_member_plan(entry: JsMemberPlanIn) -> MemberPlanIn {
    MemberPlanIn {
        member_id: entry.member_id,
        member_name: entry.member_name,
        level: entry.level,
        has_level: entry.has_level,
        phase: entry.phase,
        role: entry.role,
        has_plan: entry.has_plan,
        is_acquisition: entry.is_acquisition,
        priority: entry.priority,
        plan_priority: entry.plan_priority,
        route_kind: entry.route_kind,
        target_self_id: entry.target_self_id,
        target_name: entry.target_name,
        target_slot: entry.target_slot,
        grade: entry.grade,
        plan_status: entry.plan_status,
        expected_kills: entry.expected_kills,
        expected_effort: entry.expected_effort,
        party_need: entry.party_need,
        reason: entry.reason,
        party_need_reason: entry.party_need_reason,
        source: entry.source.map(|s| CandidateSourceIn {
            spot_id: s.spot_id,
            npc_id: s.npc_id,
            npc_name: s.npc_name,
            source_kind: s.source_kind,
            raid_boss: s.raid_boss,
            raid_roster_size: s.raid_roster_size,
        }),
        market: entry.market.map(|m| CandidateMarketIn {
            town: m.town,
            price: m.price,
            source_type: m.source_type,
        }),
    }
}

fn map_prev_goal(prev: JsPrevGoalRef) -> PrevGoalRef {
    PrevGoalRef {
        is_equipment: prev.is_equipment,
        status: prev.status,
        key: prev.key,
        member_id: prev.member_id,
        item_id: prev.item_id,
        slot: prev.slot,
        progress_at: prev.progress_at,
        created_at: prev.created_at,
        updated_at: prev.updated_at,
        assigned_member_ids: prev.assigned_member_ids,
    }
}

fn map_candidate_out(c: CandidateOut) -> JsCandidateOut {
    JsCandidateOut {
        id: c.id,
        kind: c.r#type,
        member_id: c.member_id,
        item_id: c.item_id,
        slot: c.slot,
        beneficiary: JsCandidateBeneficiaryOut {
            id: c.beneficiary.id,
            name: c.beneficiary.name,
            level: c.beneficiary.level,
            role: c.beneficiary.role,
        },
        item: JsCandidateItemOut {
            id: c.item.id,
            name: c.item.name,
            grade: c.item.grade,
            slot: c.item.slot,
        },
        assessment: JsCandidateAssessmentOut {
            server_rank: c.assessment.server_rank,
            priority: c.assessment.priority,
            current: c.assessment.current,
            reason: c.assessment.reason,
        },
        route: JsCandidateRouteOut {
            kind: c.route.kind,
            available: c.route.available,
            status: c.route.status,
            expected_kills: c.route.expected_kills,
            expected_effort: c.route.expected_effort,
            party_need: c.route.party_need,
            source: c.route.source.map(|s| JsCandidateSourceOut {
                spot_id: s.spot_id,
                npc_id: s.npc_id,
                npc_name: s.npc_name,
                source_kind: s.source_kind,
                raid_boss: s.raid_boss,
                raid_roster_size: s.raid_roster_size,
            }),
            market: c.route.market.map(|m| JsCandidateMarketOut {
                town: m.town,
                price: m.price,
                source_type: m.source_type,
            }),
        },
        blockers: c.blockers,
    }
}

#[napi]
pub fn bot_pop_cb_ranked_candidates(
    clan_id: f64,
    entries: Vec<JsMemberPlanIn>,
    prev: JsPrevGoalRef,
    limit: f64,
) -> Vec<JsCandidateOut> {
    let core_entries: Vec<MemberPlanIn> = entries.into_iter().map(map_member_plan).collect();
    let core_prev = map_prev_goal(prev);
    core::ranked_candidates(clan_id, &core_entries, &core_prev, limit)
        .into_iter()
        .map(map_candidate_out)
        .collect()
}

#[napi]
pub fn bot_pop_cb_network_candidates(
    clan_id: f64,
    entries: Vec<JsMemberPlanIn>,
    wishes: Vec<JsNetworkWishIn>,
    prev: JsPrevGoalRef,
) -> Vec<JsCandidateOut> {
    let core_entries: Vec<MemberPlanIn> = entries.into_iter().map(map_member_plan).collect();
    let core_wishes: Vec<NetworkWishIn> = wishes
        .into_iter()
        .map(|w| NetworkWishIn {
            kind: w.kind,
            member_id: w.member_id,
            item_id: w.item_id,
        })
        .collect();
    let core_prev = map_prev_goal(prev);
    core::network_candidates(clan_id, &core_entries, &core_wishes, &core_prev)
        .into_iter()
        .map(map_candidate_out)
        .collect()
}

#[napi(object)]
pub struct JsSnapshotAssembleInput {
    pub clan_id: f64,
    pub has_economy: bool,
    pub previous_fulfilled: bool,
    pub limit: f64,
    pub now: f64,
    pub hard_stall_ms: f64,
    pub party_stall_ms: f64,
    pub prev: JsPrevGoalRef,
    pub entries: Vec<JsMemberPlanIn>,
    pub wishes: Vec<JsNetworkWishIn>,
    pub selection: Option<JsMemberPlanIn>,
    pub stall_members: Vec<JsStallMemberIn>,
}

#[napi(object)]
pub struct JsSnapshotAssembleOutput {
    pub candidates: Vec<JsCandidateOut>,
    pub deterministic_candidate_id: Option<String>,
    pub stall: JsGoalStallOutput,
    pub decision_reason: String,
    pub decision_needed: bool,
}

#[napi]
pub fn bot_pop_cb_assemble_snapshot(input: JsSnapshotAssembleInput) -> JsSnapshotAssembleOutput {
    let core_in = SnapshotAssembleInput {
        clan_id: input.clan_id,
        has_economy: input.has_economy,
        previous_fulfilled: input.previous_fulfilled,
        limit: input.limit,
        now: input.now,
        hard_stall_ms: input.hard_stall_ms,
        party_stall_ms: input.party_stall_ms,
        prev: map_prev_goal(input.prev),
        entries: input.entries.into_iter().map(map_member_plan).collect(),
        wishes: input
            .wishes
            .into_iter()
            .map(|w| NetworkWishIn {
                kind: w.kind,
                member_id: w.member_id,
                item_id: w.item_id,
            })
            .collect(),
        selection: input.selection.map(map_member_plan),
        stall_members: map_stall_members(input.stall_members),
    };
    let out = core::assemble_snapshot(&core_in);
    JsSnapshotAssembleOutput {
        candidates: out.candidates.into_iter().map(map_candidate_out).collect(),
        deterministic_candidate_id: out.deterministic_candidate_id,
        stall: map_stall_out(out.stall),
        decision_reason: out.decision_reason,
        decision_needed: out.decision_needed,
    }
}

// ============================================================================
// 3. ClanBrain
// ============================================================================

#[napi]
pub fn bot_pop_cb_clan_brain_system_prompt() -> String {
    core::clan_brain_system_prompt().to_string()
}

#[napi]
pub fn bot_pop_cb_clan_brain_reason_codes() -> Vec<String> {
    core::CLAN_BRAIN_REASON_CODES
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

#[napi]
pub fn bot_pop_cb_clan_brain_decision_key(snapshot_key: String, action_id: f64) -> String {
    ClanBrainStore::decision_key(&snapshot_key, action_id)
}

#[napi(object)]
pub struct JsBrainCandidateStub {
    pub id: String,
    pub route_kind: String,
}

#[napi(object)]
pub struct JsBrainPreflightOut {
    pub action: String,
    pub key: String,
    pub pending: bool,
    pub source: Option<String>,
    pub candidate_id: Option<String>,
    pub route: Option<String>,
    pub reason_code: String,
    pub reused_decision_key: Option<String>,
    pub evicted_keys: Vec<String>,
}

#[napi(object)]
pub struct JsBrainCommitOut {
    pub source: String,
    pub candidate_id: Option<String>,
    pub route: Option<String>,
    pub reason_code: String,
}

#[napi(object)]
pub struct JsClanBrainMetrics {
    pub requested: f64,
    pub pending: f64,
    pub selected: f64,
    pub fallback: f64,
    pub disabled: f64,
    pub budget_denied: f64,
    pub invalid: f64,
    pub failed: f64,
    pub prompt_tokens_estimated: f64,
    pub prompt_tokens_actual: f64,
    pub completion_tokens: f64,
    pub cost: f64,
    pub latency_ms: f64,
    pub latency_max_ms: f64,
    pub pending_entries: u32,
    pub cache_entries: u32,
    pub latency_avg_ms: f64,
}

fn map_brain_stubs(stubs: Vec<JsBrainCandidateStub>) -> Vec<BrainCandidateStub> {
    stubs
        .into_iter()
        .map(|s| BrainCandidateStub {
            id: s.id,
            route_kind: s.route_kind,
        })
        .collect()
}

#[napi]
pub struct BotPopCbClanBrainStore {
    inner: ClanBrainStore,
}

#[napi]
impl BotPopCbClanBrainStore {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: ClanBrainStore::default(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[napi]
    pub fn choose_preflight(
        &mut self,
        now: f64,
        diag: bool,
        snapshot_key: String,
        action_id: f64,
        candidates: Vec<JsBrainCandidateStub>,
        deterministic_id: Option<String>,
        decision_needed: bool,
        has_config: bool,
    ) -> JsBrainPreflightOut {
        let stubs = map_brain_stubs(candidates);
        let out = self.inner.choose_preflight(
            now,
            diag,
            &snapshot_key,
            action_id,
            &stubs,
            deterministic_id.as_deref(),
            decision_needed,
            has_config,
        );
        JsBrainPreflightOut {
            action: out.action,
            key: out.key,
            pending: out.pending,
            source: out.source,
            candidate_id: out.candidate_id,
            route: out.route,
            reason_code: out.reason_code,
            reused_decision_key: out.reused_decision_key,
            evicted_keys: out.evicted_keys,
        }
    }

    #[napi]
    pub fn record_budget_denied(
        &mut self,
        key: String,
        diag: bool,
        candidates: Vec<JsBrainCandidateStub>,
        deterministic_id: Option<String>,
        reason: String,
        latency_ms: f64,
    ) -> JsBrainCommitOut {
        let stubs = map_brain_stubs(candidates);
        let (candidate_id, route, reason_code) = self.inner.record_budget_denied(
            &key,
            diag,
            &stubs,
            deterministic_id.as_deref(),
            &reason,
            latency_ms,
        );
        JsBrainCommitOut {
            source: "deterministic".to_string(),
            candidate_id,
            route,
            reason_code,
        }
    }

    #[napi]
    pub fn record_usage(
        &mut self,
        diag: bool,
        estimated_prompt_tokens: f64,
        prompt_tokens: f64,
        completion_tokens: f64,
        cost: f64,
        latency_ms: f64,
    ) {
        self.inner.record_usage(
            diag,
            estimated_prompt_tokens,
            prompt_tokens,
            completion_tokens,
            cost,
            latency_ms,
        );
    }

    #[allow(clippy::too_many_arguments)]
    #[napi]
    pub fn commit_resolution(
        &mut self,
        key: String,
        diag: bool,
        result_ok: bool,
        selected_candidate_id: Option<String>,
        selected_route: Option<String>,
        reason_code: Option<String>,
        candidates: Vec<JsBrainCandidateStub>,
        deterministic_id: Option<String>,
        fail_reason: String,
        latency_ms: f64,
    ) -> JsBrainCommitOut {
        let stubs = map_brain_stubs(candidates);
        let (source, candidate_id, route, final_reason) = self.inner.commit_resolution(
            &key,
            diag,
            result_ok,
            selected_candidate_id.as_deref(),
            selected_route.as_deref(),
            reason_code.as_deref(),
            &stubs,
            deterministic_id.as_deref(),
            &fail_reason,
            latency_ms,
        );
        JsBrainCommitOut {
            source,
            candidate_id,
            route,
            reason_code: final_reason,
        }
    }

    #[napi]
    pub fn metrics(&self) -> JsClanBrainMetrics {
        let m = &self.inner.metrics;
        JsClanBrainMetrics {
            requested: m.requested,
            pending: m.pending,
            selected: m.selected,
            fallback: m.fallback,
            disabled: m.disabled,
            budget_denied: m.budget_denied,
            invalid: m.invalid,
            failed: m.failed,
            prompt_tokens_estimated: m.prompt_tokens_estimated,
            prompt_tokens_actual: m.prompt_tokens_actual,
            completion_tokens: m.completion_tokens,
            cost: m.cost,
            latency_ms: m.latency_ms,
            latency_max_ms: m.latency_max_ms,
            pending_entries: self.inner.pending_count() as u32,
            cache_entries: self.inner.cache_count() as u32,
            latency_avg_ms: if m.requested != 0.0 {
                m.latency_ms / m.requested
            } else {
                0.0
            },
        }
    }

    #[napi]
    pub fn reset(&mut self) {
        self.inner.reset();
    }
}

// ============================================================================
// 4. ClanTitleBrain
// ============================================================================

#[napi]
pub fn bot_pop_cb_title_brain_system_prompt() -> String {
    core::title_brain_system_prompt().to_string()
}

#[napi]
pub fn bot_pop_cb_title_brain_completion_token_limit(member_count: f64) -> f64 {
    core::title_brain_completion_token_limit(member_count)
}

#[napi(object)]
pub struct JsTitlePreflightOut {
    pub action: String,
    pub key: String,
    pub evicted_keys: Vec<String>,
}

#[napi(object)]
pub struct JsTitleBrainMetrics {
    pub requested: f64,
    pub pending: f64,
    pub selected: f64,
    pub disabled: f64,
    pub budget_denied: f64,
    pub invalid: f64,
    pub failed: f64,
    pub prompt_tokens_estimated: f64,
    pub prompt_tokens_actual: f64,
    pub completion_tokens: f64,
    pub cost: f64,
    pub latency_ms: f64,
    pub latency_max_ms: f64,
    pub pending_entries: u32,
    pub cache_entries: u32,
    pub latency_avg_ms: f64,
}

#[napi]
pub struct BotPopCbTitleBrainStore {
    inner: TitleBrainStore,
}

#[napi]
impl BotPopCbTitleBrainStore {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: TitleBrainStore::default(),
        }
    }

    #[napi]
    pub fn choose_preflight(
        &mut self,
        key: String,
        now: f64,
        diag: bool,
        has_config: bool,
    ) -> JsTitlePreflightOut {
        let out = self.inner.choose_preflight(&key, now, diag, has_config);
        JsTitlePreflightOut {
            action: out.action,
            key: out.key,
            evicted_keys: out.evicted_keys,
        }
    }

    #[napi]
    pub fn record_estimated_tokens(&mut self, diag: bool, tokens: f64) {
        self.inner.record_estimated_tokens(diag, tokens);
    }

    #[napi]
    pub fn record_budget_denied(&mut self, key: String, now: f64, diag: bool, latency_ms: f64) {
        self.inner.record_budget_denied(&key, now, diag, latency_ms);
    }

    #[allow(clippy::too_many_arguments)]
    #[napi]
    pub fn commit_resolution(
        &mut self,
        key: String,
        now: f64,
        diag: bool,
        ok: bool,
        code: Option<String>,
        prompt_tokens: f64,
        completion_tokens: f64,
        cost: f64,
        latency_ms: f64,
    ) {
        self.inner.commit_resolution(
            &key,
            now,
            diag,
            ok,
            code.as_deref(),
            prompt_tokens,
            completion_tokens,
            cost,
            latency_ms,
        );
    }

    #[napi]
    pub fn forget(&mut self, key: String) {
        self.inner.forget(&key);
    }

    #[napi]
    pub fn metrics(&self) -> JsTitleBrainMetrics {
        let m = &self.inner.metrics;
        JsTitleBrainMetrics {
            requested: m.requested,
            pending: m.pending,
            selected: m.selected,
            disabled: m.disabled,
            budget_denied: m.budget_denied,
            invalid: m.invalid,
            failed: m.failed,
            prompt_tokens_estimated: m.prompt_tokens_estimated,
            prompt_tokens_actual: m.prompt_tokens_actual,
            completion_tokens: m.completion_tokens,
            cost: m.cost,
            latency_ms: m.latency_ms,
            latency_max_ms: m.latency_max_ms,
            pending_entries: self.inner.pending_count() as u32,
            cache_entries: self.inner.cache_count() as u32,
            latency_avg_ms: if m.requested != 0.0 {
                m.latency_ms / m.requested
            } else {
                0.0
            },
        }
    }

    #[napi]
    pub fn reset(&mut self) {
        self.inner.reset();
    }
}

// ============================================================================
// 5. ClanReviewEvents
// ============================================================================

#[napi(object)]
pub struct JsWatchDemandInput {
    pub class_ids: Vec<f64>,
    pub status: String,
    pub min_level: f64,
    pub max_level: f64,
    pub recipe_ids: Vec<f64>,
    pub source_ids: Vec<String>,
    pub skill_ids: Option<Vec<f64>>,
}

#[napi(object)]
pub struct JsTrackClanInput {
    pub clan_id: f64,
    pub level: f64,
    pub mode: String,
    pub leader_id: f64,
    pub required_sp: Option<f64>,
    pub cash_level_goal: bool,
    pub wanted_item_ids: Vec<f64>,
    pub watch_demand: Option<JsWatchDemandInput>,
}

#[napi(object)]
pub struct JsCandidateCheckpoint {
    pub has_candidates: bool,
    pub candidates: Vec<f64>,
    pub has_reservations: bool,
    pub reservation_ids: Vec<f64>,
    pub reservation_deltas: Vec<f64>,
}

#[napi(object)]
pub struct JsCommitCandidateInputsOut {
    pub notified_clans: Vec<f64>,
    pub flipped_reservations: Vec<f64>,
}

#[napi(object)]
pub struct JsSkillSigPair {
    pub self_id: f64,
    pub sig: String,
}

#[napi(object)]
pub struct JsCommittedMemberEvent {
    pub clan_id: f64,
    pub cause: String,
}

#[napi(object)]
pub struct JsBackoffRowIn {
    pub spot_id: String,
    pub json: String,
}

#[napi(object)]
pub struct JsReviewStoreCounts {
    pub recruitment_count: u32,
    pub proof_waiter_count: u32,
    pub leader_count: u32,
    pub tracked_count: u32,
}

impl From<ReviewStoreCounts> for JsReviewStoreCounts {
    fn from(c: ReviewStoreCounts) -> Self {
        Self {
            recruitment_count: c.recruitment_count,
            proof_waiter_count: c.proof_waiter_count,
            leader_count: c.leader_count,
            tracked_count: c.tracked_count,
        }
    }
}

#[napi(object)]
pub struct JsReviewWatchOut {
    pub ok: bool,
    pub counts: JsReviewStoreCounts,
}

#[napi(object)]
pub struct JsDrainedClanEvent {
    pub clan_id: f64,
    pub causes: Vec<String>,
}

fn map_watch_demand(d: JsWatchDemandInput) -> WatchDemandInput {
    WatchDemandInput {
        class_ids: d.class_ids,
        status: d.status,
        min_level: d.min_level,
        max_level: d.max_level,
        recipe_ids: d.recipe_ids,
        source_ids: d.source_ids,
        skill_ids: d.skill_ids,
    }
}

#[napi]
pub struct BotPopCbReviewStore {
    inner: ReviewStore,
}

#[napi]
impl BotPopCbReviewStore {
    #[napi(constructor)]
    pub fn new(proof_id: f64) -> Self {
        Self {
            inner: ReviewStore::new(proof_id),
        }
    }

    #[napi]
    pub fn set_relevant_skills(&mut self, skill_ids: Float64Array) {
        self.inner.set_relevant_skills(skill_ids.as_ref());
    }

    #[napi]
    pub fn changed(&mut self, clan_id: f64, cause: String) -> bool {
        self.inner.changed(clan_id, &cause)
    }

    #[napi]
    pub fn forget_leader(&mut self, clan_id: f64) -> JsReviewStoreCounts {
        self.inner.forget_leader(clan_id).into()
    }

    #[napi]
    pub fn untrack(&mut self, clan_id: f64) -> JsReviewStoreCounts {
        self.inner.untrack(clan_id).into()
    }

    #[napi]
    pub fn track(&mut self, input: JsTrackClanInput) -> JsReviewStoreCounts {
        self.inner
            .track(&TrackClanInput {
                clan_id: input.clan_id,
                level: input.level,
                mode: input.mode,
                leader_id: input.leader_id,
                required_sp: input.required_sp,
                cash_level_goal: input.cash_level_goal,
                wanted_item_ids: input.wanted_item_ids,
                watch_demand: input.watch_demand.map(map_watch_demand),
            })
            .into()
    }

    #[napi]
    pub fn leader_sp_changed(&mut self, leader_id: f64, before_sp: f64, after_sp: f64) -> Option<f64> {
        self.inner.leader_sp_changed(leader_id, before_sp, after_sp)
    }

    #[napi]
    pub fn board_changed(
        &mut self,
        reset: bool,
        ready: bool,
        has_self_ids: bool,
        self_ids: Float64Array,
    ) -> Vec<f64> {
        self.inner
            .board_changed(reset, ready, has_self_ids, self_ids.as_ref())
    }

    #[napi]
    pub fn tracks(&self, clan_id: f64, self_id: f64) -> bool {
        self.inner.tracks(clan_id, self_id)
    }

    #[napi]
    pub fn tracked_items(&self, clan_id: f64) -> Vec<f64> {
        self.inner.tracked_items(clan_id)
    }

    #[napi]
    pub fn watch_recruitment(&mut self, clan_id: f64, demand: JsWatchDemandInput) -> JsReviewWatchOut {
        let (ok, counts) = self
            .inner
            .watch_recruitment(clan_id, &map_watch_demand(demand));
        JsReviewWatchOut {
            ok,
            counts: counts.into(),
        }
    }

    #[napi]
    pub fn unwatch_recruitment(&mut self, clan_id: f64) -> JsReviewWatchOut {
        let (ok, counts) = self.inner.unwatch_recruitment(clan_id);
        JsReviewWatchOut {
            ok,
            counts: counts.into(),
        }
    }

    #[napi]
    pub fn recruitment_count(&self) -> u32 {
        self.inner.recruitment_count() as u32
    }

    #[napi]
    pub fn record_reservation_delta(&mut self, character_id: f64, delta: f64) {
        self.inner.record_reservation_delta(character_id, delta);
    }

    #[napi]
    pub fn set_active_reservations(&mut self, ids: Float64Array, counts: Float64Array) {
        self.inner
            .set_active_reservations(ids.as_ref(), counts.as_ref());
    }

    #[napi]
    pub fn is_operation_reserved(&self, character_id: f64) -> bool {
        self.inner.is_operation_reserved(character_id)
    }

    #[napi]
    pub fn clear_reservations(&mut self) {
        self.inner.clear_reservations();
    }

    #[napi]
    pub fn begin_candidate_commit(&mut self) {
        self.inner.begin_candidate_commit();
    }

    #[napi]
    pub fn discard_candidate_commit(&mut self) {
        self.inner.discard_candidate_commit();
    }

    #[napi]
    pub fn candidate_checkpoint(&self) -> JsCandidateCheckpoint {
        let cp = self.inner.candidate_checkpoint();
        JsCandidateCheckpoint {
            has_candidates: cp.has_candidates,
            candidates: cp.candidates,
            has_reservations: cp.has_reservations,
            reservation_ids: cp.reservation_ids,
            reservation_deltas: cp.reservation_deltas,
        }
    }

    #[napi]
    pub fn restore_candidate_checkpoint(&mut self, checkpoint: Option<JsCandidateCheckpoint>) {
        let mapped = checkpoint.map(|cp| core::CandidateCheckpointData {
            has_candidates: cp.has_candidates,
            candidates: cp.candidates,
            has_reservations: cp.has_reservations,
            reservation_ids: cp.reservation_ids,
            reservation_deltas: cp.reservation_deltas,
        });
        self.inner.restore_candidate_checkpoint(mapped.as_ref());
    }

    #[napi]
    pub fn commit_candidate_inputs(&mut self) -> JsCommitCandidateInputsOut {
        let (notified_clans, flipped_reservations) = self.inner.commit_candidate_inputs();
        JsCommitCandidateInputsOut {
            notified_clans,
            flipped_reservations,
        }
    }

    #[napi]
    pub fn watched_candidate(
        &self,
        class_id: f64,
        level: f64,
        available: bool,
        clan_id: f64,
    ) -> bool {
        self.inner
            .watched_candidate(class_id, level, available, clan_id)
    }

    #[napi]
    pub fn candidate_input(
        &mut self,
        class_id: f64,
        level: f64,
        available: bool,
        clan_id: f64,
        skill_id: Option<f64>,
    ) {
        self.inner
            .candidate_input(class_id, level, available, clan_id, skill_id);
    }

    #[napi]
    pub fn recipe_input(
        &mut self,
        class_id: f64,
        level: f64,
        available: bool,
        clan_id: f64,
        recipe_id: f64,
    ) {
        self.inner
            .recipe_input(class_id, level, available, clan_id, recipe_id);
    }

    #[napi]
    pub fn saved_capabilities_diff(
        &mut self,
        class_id: f64,
        level: f64,
        available: bool,
        clan_id: f64,
        before_pairs: Vec<JsSkillSigPair>,
        after_pairs: Vec<JsSkillSigPair>,
    ) {
        let before: Vec<(f64, String)> = before_pairs
            .into_iter()
            .map(|p| (p.self_id, p.sig))
            .collect();
        let after: Vec<(f64, String)> = after_pairs
            .into_iter()
            .map(|p| (p.self_id, p.sig))
            .collect();
        self.inner
            .saved_capabilities_diff(class_id, level, available, clan_id, &before, &after);
    }

    #[allow(clippy::too_many_arguments)]
    #[napi]
    pub fn committed_member_apply(
        &mut self,
        clan_id: f64,
        character_id: f64,
        prev_sp: f64,
        after_sp: f64,
        prev_level: f64,
        after_level: f64,
        prev_backoffs: Vec<JsBackoffRowIn>,
        next_backoffs: Vec<JsBackoffRowIn>,
        flipped_item_ids: Float64Array,
    ) -> Vec<JsCommittedMemberEvent> {
        let prev_b: Vec<(String, String)> = prev_backoffs
            .into_iter()
            .map(|r| (r.spot_id, r.json))
            .collect();
        let next_b: Vec<(String, String)> = next_backoffs
            .into_iter()
            .map(|r| (r.spot_id, r.json))
            .collect();
        self.inner
            .committed_member_apply(
                clan_id,
                character_id,
                prev_sp,
                after_sp,
                prev_level,
                after_level,
                &prev_b,
                &next_b,
                flipped_item_ids.as_ref(),
            )
            .into_iter()
            .map(|(clan_id, cause)| JsCommittedMemberEvent { clan_id, cause })
            .collect()
    }

    #[napi]
    pub fn drain(&mut self, limit: f64) -> Vec<JsDrainedClanEvent> {
        self.inner
            .drain(limit)
            .into_iter()
            .map(|(clan_id, causes)| JsDrainedClanEvent { clan_id, causes })
            .collect()
    }

    #[napi]
    pub fn pending(&self) -> u32 {
        self.inner.pending() as u32
    }

    #[napi]
    pub fn stop(&mut self) {
        self.inner.stop();
    }
}
