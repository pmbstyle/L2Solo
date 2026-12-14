//! Thin Node-API adapters for `l2_bot_population_core::cold_rewards_utils`.

use l2_bot_population_core::cold_rewards_utils::{
    affinity_record_run, affinity_score, assembly_gathered, assembly_meeting_pending,
    assembly_nearby, assembly_ready, assembly_wait, estimate_rest, has_player_client,
    is_potential_real_player_session, is_real_player_session, lateness_add, lateness_bucket_of,
    lateness_empty, lateness_percentile, lateness_since, lateness_summary, midpoint_band,
    observe_player_activity, rest_seconds_from_regen, AffinityEntryInput, AssemblyMember,
    SessionSignalInput, StableOwnerSet, LATENESS_BOUNDS_MS,
};
use napi_derive::napi;

// ============================================================================
// 1. ColdRest
// ============================================================================

#[napi(object)]
pub struct JsRestEstimateResult {
    pub missing_hp: f64,
    pub missing_mp: f64,
    pub estimate_ms: f64,
}

#[napi]
pub fn bot_pop_rest_midpoint_band(level_band: String) -> f64 {
    midpoint_band(&level_band)
}

#[napi]
pub fn bot_pop_rest_seconds(
    missing_hp: f64,
    missing_mp: f64,
    regen_hp: f64,
    regen_mp: f64,
    require_mana: bool,
) -> f64 {
    rest_seconds_from_regen(missing_hp, missing_mp, regen_hp, regen_mp, require_mana)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_pop_rest_estimate(
    hp: f64,
    max_hp: f64,
    mp: f64,
    max_mp: f64,
    line_hp: f64,
    line_mp: f64,
    has_regen: bool,
    regen_hp: f64,
    regen_mp: f64,
    require_mana: bool,
) -> JsRestEstimateResult {
    let r = estimate_rest(
        hp,
        max_hp,
        mp,
        max_mp,
        line_hp,
        line_mp,
        has_regen,
        regen_hp,
        regen_mp,
        require_mana,
    );
    JsRestEstimateResult {
        missing_hp: r.missing_hp,
        missing_mp: r.missing_mp,
        estimate_ms: r.estimate_ms,
    }
}

// ============================================================================
// 2. PlayerActivitySignal
// ============================================================================

#[napi(object)]
pub struct JsSessionSignalInput {
    pub present: bool,
    pub player_autopilot: bool,
    pub is_sim_player: bool,
    pub ctor_name: String,
    pub account_id: String,
    pub has_actor: bool,
    pub actor_online: bool,
    pub party_companion: bool,
    pub follow_idx: i32,
}

#[napi(object)]
pub struct JsActivitySignal {
    pub real_players: u32,
    pub connecting_players: u32,
    pub companion_count: u32,
    pub active_party: bool,
    pub protected: bool,
    pub last_real_player_at: Option<f64>,
    pub protected_until: Option<f64>,
    pub mode: String,
}

#[napi(object)]
pub struct JsObserveSignalResult {
    pub next_last_real_player_at: f64,
    pub signal: JsActivitySignal,
}

fn to_session_input(s: JsSessionSignalInput) -> SessionSignalInput {
    SessionSignalInput {
        present: s.present,
        player_autopilot: s.player_autopilot,
        is_sim_player: s.is_sim_player,
        ctor_name: s.ctor_name,
        account_id: s.account_id,
        has_actor: s.has_actor,
        actor_online: s.actor_online,
        party_companion: s.party_companion,
        follow_idx: s.follow_idx,
    }
}

#[napi]
pub fn bot_pop_player_sig_has_client(session: Option<JsSessionSignalInput>) -> bool {
    session
        .map(to_session_input)
        .is_some_and(|s| has_player_client(&s))
}

#[napi]
pub fn bot_pop_player_sig_is_real(session: Option<JsSessionSignalInput>) -> bool {
    session
        .map(to_session_input)
        .is_some_and(|s| is_real_player_session(&s))
}

#[napi]
pub fn bot_pop_player_sig_is_potential(session: Option<JsSessionSignalInput>) -> bool {
    session
        .map(to_session_input)
        .is_some_and(|s| is_potential_real_player_session(&s))
}

#[napi]
pub fn bot_pop_player_sig_observe(
    last_real_player_at: f64,
    now: f64,
    grace_ms: f64,
    sessions: Vec<JsSessionSignalInput>,
    custom_real_players: Option<Vec<JsSessionSignalInput>>,
) -> JsObserveSignalResult {
    let sess: Vec<SessionSignalInput> = sessions.into_iter().map(to_session_input).collect();
    let custom: Option<Vec<SessionSignalInput>> =
        custom_real_players.map(|v| v.into_iter().map(to_session_input).collect());
    let out = observe_player_activity(
        last_real_player_at,
        now,
        grace_ms,
        &sess,
        custom.as_deref(),
    );
    JsObserveSignalResult {
        next_last_real_player_at: out.next_last_real_player_at,
        signal: JsActivitySignal {
            real_players: out.real_players,
            connecting_players: out.connecting_players,
            companion_count: out.companion_count,
            active_party: out.active_party,
            protected: out.protected_hot_path,
            last_real_player_at: out.last_real_player_at,
            protected_until: out.protected_until,
            mode: out.mode.to_string(),
        },
    }
}

// ============================================================================
// 3. StableOwnerSet
// ============================================================================

#[napi]
#[derive(Default)]
pub struct BotPopOwnerSet {
    inner: StableOwnerSet,
}

#[napi]
impl BotPopOwnerSet {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: StableOwnerSet::new(),
        }
    }

    #[napi]
    pub fn size(&self) -> u32 {
        self.inner.len().min(u32::MAX as usize) as u32
    }

    #[napi]
    pub fn has(&self, value: f64) -> bool {
        self.inner.has(value)
    }

    #[napi]
    pub fn add(&mut self, value: f64) -> bool {
        self.inner.add(value)
    }

    #[napi]
    pub fn delete(&mut self, value: f64) -> bool {
        self.inner.delete(value)
    }

    #[napi]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    #[napi]
    pub fn values(&self) -> Vec<f64> {
        self.inner.values().to_vec()
    }
}

// ============================================================================
// 4. PartyHuntingAssembly
// ============================================================================

#[napi(object)]
pub struct JsAssemblyMember {
    pub character_id: f64,
    pub phase: String,
    pub activity: String,
    pub has_travel: bool,
    pub travel_arrival_at: f64,
    pub trade_meeting: bool,
    pub has_loc: bool,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub in_spot: bool,
}

#[napi(object)]
pub struct JsAssemblyWaitResult {
    pub at: Option<f64>,
    pub absent: Vec<f64>,
}

fn to_assembly_members(members: Vec<JsAssemblyMember>) -> Vec<AssemblyMember> {
    members
        .into_iter()
        .map(|m| AssemblyMember {
            character_id: m.character_id,
            phase: m.phase,
            activity: m.activity,
            has_travel: m.has_travel,
            travel_arrival_at: m.travel_arrival_at,
            trade_meeting: m.trade_meeting,
            has_loc: m.has_loc,
            loc_x: m.loc_x,
            loc_y: m.loc_y,
            loc_z: m.loc_z,
            in_spot: m.in_spot,
        })
        .collect()
}

#[napi]
pub fn bot_pop_hunt_asm_nearby(members: Vec<JsAssemblyMember>) -> bool {
    let list = to_assembly_members(members);
    assembly_nearby(&list)
}

#[napi]
pub fn bot_pop_hunt_asm_wait(
    members: Vec<JsAssemblyMember>,
    timestamp: f64,
) -> JsAssemblyWaitResult {
    let list = to_assembly_members(members);
    let r = assembly_wait(&list, timestamp);
    JsAssemblyWaitResult {
        at: r.at,
        absent: r.absent,
    }
}

#[napi]
pub fn bot_pop_hunt_asm_gathered(members: Vec<JsAssemblyMember>) -> bool {
    let list = to_assembly_members(members);
    assembly_gathered(&list)
}

#[napi]
pub fn bot_pop_hunt_asm_meeting_pending(members: Vec<JsAssemblyMember>) -> bool {
    let list = to_assembly_members(members);
    assembly_meeting_pending(&list)
}

#[napi]
pub fn bot_pop_hunt_asm_ready(
    spot_id: String,
    raid_boss: bool,
    spot_id_matches: bool,
    members: Vec<JsAssemblyMember>,
) -> bool {
    let list = to_assembly_members(members);
    assembly_ready(&spot_id, raid_boss, spot_id_matches, &list)
}

// ============================================================================
// 5. StepLateness
// ============================================================================

#[napi(object)]
pub struct JsStepLatenessSummary {
    pub steps: f64,
    pub p50_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}

#[napi]
pub fn bot_pop_lateness_bounds_ms() -> Vec<f64> {
    LATENESS_BOUNDS_MS.to_vec()
}

#[napi]
pub fn bot_pop_lateness_empty() -> Vec<f64> {
    lateness_empty()
}

#[napi]
pub fn bot_pop_lateness_bucket_of(late_ms: f64) -> u32 {
    lateness_bucket_of(late_ms)
}

#[napi]
pub fn bot_pop_lateness_since(
    counts: Option<Vec<f64>>,
    earlier: Option<Vec<f64>>,
) -> Vec<f64> {
    lateness_since(counts.as_deref(), earlier.as_deref())
}

#[napi]
pub fn bot_pop_lateness_add(into: Vec<f64>, counts: Option<Vec<f64>>) -> Vec<f64> {
    lateness_add(&into, counts.as_deref())
}

#[napi]
pub fn bot_pop_lateness_percentile(counts: Vec<f64>, ratio: f64) -> f64 {
    lateness_percentile(&counts, ratio)
}

#[napi]
pub fn bot_pop_lateness_summary(counts: Vec<f64>, max_ms: f64) -> JsStepLatenessSummary {
    let s = lateness_summary(&counts, max_ms);
    JsStepLatenessSummary {
        steps: s.steps,
        p50_ms: s.p50_ms,
        p99_ms: s.p99_ms,
        max_ms: s.max_ms,
    }
}

// ============================================================================
// 6. BackgroundPartyAffinity
// ============================================================================

#[napi(object)]
pub struct JsAffinityEntryInput {
    pub peer_id: String,
    pub runs: f64,
    pub last_grouped_at: f64,
}

#[napi(object)]
pub struct JsAffinityEntryOutput {
    pub peer_id: String,
    pub runs: f64,
    pub last_grouped_at: f64,
    pub orig_idx: Option<u32>,
}

fn to_affinity_inputs(history: Vec<JsAffinityEntryInput>) -> Vec<AffinityEntryInput> {
    history
        .into_iter()
        .map(|h| AffinityEntryInput {
            peer_id: h.peer_id,
            runs: h.runs,
            last_grouped_at: h.last_grouped_at,
        })
        .collect()
}

#[napi]
pub fn bot_pop_affinity_score(
    history: Vec<JsAffinityEntryInput>,
    peer_keys: Vec<String>,
) -> f64 {
    let inputs = to_affinity_inputs(history);
    affinity_score(&inputs, &peer_keys)
}

#[napi]
pub fn bot_pop_affinity_record_run(
    history: Vec<JsAffinityEntryInput>,
    self_id: f64,
    member_ids: Vec<f64>,
    timestamp: f64,
) -> Vec<JsAffinityEntryOutput> {
    let inputs = to_affinity_inputs(history);
    affinity_record_run(&inputs, self_id, &member_ids, timestamp)
        .into_iter()
        .map(|o| JsAffinityEntryOutput {
            peer_id: o.peer_id,
            runs: o.runs,
            last_grouped_at: o.last_grouped_at,
            orig_idx: o.orig_idx,
        })
        .collect()
}
