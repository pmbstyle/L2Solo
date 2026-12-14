//! Thin, `worker_threads`-safe Node-API bindings for `l2_bot_travel_core::party_dialogue`.

use l2_bot_travel_core::party_dialogue::{
    self, AddrCandidate, BotId, DialogueState, DialogueTurn, EvalCandidateOut,
    RawCandidateEvalIn, RoleCandidate, RouteCandidate, RouteMetrics, SelectRouteInput,
};
use napi_derive::napi;

#[napi(object)]
pub struct JsAddrCandidateIn {
    pub id_key: String,
    pub name: String,
}

#[napi(object)]
pub struct JsAddrResolveOut {
    pub status: String,
    pub candidate_index: Option<u32>,
    pub match_indices: Vec<u32>,
    pub alias: Option<String>,
    pub match_type: Option<String>,
}

#[napi(object)]
pub struct JsRoleCandidateIn {
    pub role: String,
    pub puller: bool,
}

#[napi(object)]
pub struct JsRoleAddressOut {
    pub status: String,
    pub role: Option<String>,
    pub match_indices: Vec<u32>,
}

#[napi(object)]
pub struct JsRawCandidateIn {
    pub ax: f64,
    pub ay: f64,
    pub az: f64,
    pub companion: bool,
    pub role_lower: String,
    pub party_puller_flag: bool,
    pub id_num: f64,
}

#[napi(object)]
pub struct JsEvalCandidateOut {
    pub orig_index: u32,
    pub distance: f64,
    pub role: String,
    pub puller: bool,
}

#[napi(object)]
pub struct JsRouteCandidateIn {
    pub addr_id_key: String,
    pub id_str: String,
    pub id_num: f64,
    pub name: String,
    pub role: String,
    pub puller: bool,
    pub companion: bool,
    pub selected: bool,
    pub pending_interaction: bool,
    pub has_party_membership: bool,
    pub distance: f64,
}

#[napi(object)]
pub struct JsSelectRouteIn {
    pub text: String,
    pub kind: f64,
    pub now: f64,
    pub allow_spokesperson_fallback: bool,
    pub is_join_request: bool,
    pub spokesperson_id: Option<String>,
    pub in_flight_bot_id: Option<String>,
    pub previous_id: Option<String>,
    pub previous_at: f64,
    pub candidates: Vec<JsRouteCandidateIn>,
}

#[napi(object)]
pub struct JsSelectRouteOut {
    pub candidate_index: Option<u32>,
    pub status: String,
    pub reason: String,
    pub match_type: Option<String>,
    pub match_indices: Option<Vec<u32>>,
}

#[napi(object)]
pub struct JsRouteMetrics {
    pub messages: f64,
    pub deterministic_routes: f64,
    pub router_invocations: f64,
    pub router_bot_routes: f64,
    pub clarified: f64,
    pub unresolved: f64,
    pub dispatches: f64,
    pub multi_dispatch_violations: f64,
}

#[napi(object)]
pub struct JsBotId {
    pub num: Option<f64>,
    pub text: Option<String>,
}

#[napi(object)]
pub struct JsDialogueTurn {
    pub role: Option<String>,
    pub bot_id: Option<JsBotId>,
    pub text: String,
    pub channel: Option<String>,
    pub at: Option<f64>,
}

#[napi(object)]
pub struct JsDialogueState {
    pub version: Option<f64>,
    pub active_bot_id: Option<JsBotId>,
    pub active_since: Option<f64>,
    pub in_flight_bot_id: Option<JsBotId>,
    pub in_flight_since: Option<f64>,
    pub last_explicit_bot_id: Option<JsBotId>,
    pub last_explicit_at: Option<f64>,
    pub last_delivered_bot_id: Option<JsBotId>,
    pub last_delivered_at: Option<f64>,
    pub last_delivered_turn_id: Option<String>,
    pub spokesperson_id: Option<JsBotId>,
    pub router_in_flight_at: Option<f64>,
    pub recent_turns: Vec<JsDialogueTurn>,
}

#[napi(object)]
pub struct JsStateTransitionOut {
    pub state: JsDialogueState,
    pub responder_id: Option<JsBotId>,
    pub responder_at: Option<f64>,
}

#[napi(object)]
pub struct JsBeginRouterOut {
    pub started: bool,
    pub state: Option<JsDialogueState>,
}

#[napi(object)]
pub struct JsDialogueSnapshotOut {
    pub version: Option<f64>,
    pub active_bot_id: Option<JsBotId>,
    pub active_since: Option<f64>,
    pub in_flight_bot_id: Option<JsBotId>,
    pub in_flight_since: Option<f64>,
    pub last_explicit_bot_id: Option<JsBotId>,
    pub last_explicit_at: Option<f64>,
    pub last_delivered_bot_id: Option<JsBotId>,
    pub last_delivered_at: Option<f64>,
    pub spokesperson_id: Option<JsBotId>,
    pub router_in_flight_at: Option<f64>,
    pub recent_turns: Vec<JsDialogueTurn>,
}

fn bot_id_from_js(id: Option<JsBotId>) -> Option<BotId> {
    let val = id?;
    if let Some(n) = val.num {
        Some(BotId::Num(n))
    } else {
        val.text.map(BotId::Str)
    }
}

fn bot_id_to_js(id: Option<&BotId>) -> Option<JsBotId> {
    id.map(|val| match val {
        BotId::Num(n) => JsBotId {
            num: Some(*n),
            text: None,
        },
        BotId::Str(s) => JsBotId {
            num: None,
            text: Some(s.clone()),
        },
    })
}

fn state_from_js(input: JsDialogueState) -> DialogueState {
    DialogueState {
        version: input.version,
        active_bot_id: bot_id_from_js(input.active_bot_id),
        active_since: input.active_since,
        in_flight_bot_id: bot_id_from_js(input.in_flight_bot_id),
        in_flight_since: input.in_flight_since,
        last_explicit_bot_id: bot_id_from_js(input.last_explicit_bot_id),
        last_explicit_at: input.last_explicit_at,
        last_delivered_bot_id: bot_id_from_js(input.last_delivered_bot_id),
        last_delivered_at: input.last_delivered_at,
        last_delivered_turn_id: input.last_delivered_turn_id,
        spokesperson_id: bot_id_from_js(input.spokesperson_id),
        router_in_flight_at: input.router_in_flight_at,
        recent_turns: input
            .recent_turns
            .into_iter()
            .map(|t| DialogueTurn {
                role: t.role,
                bot_id: bot_id_from_js(t.bot_id),
                text: t.text,
                channel: t.channel,
                at: t.at,
            })
            .collect(),
    }
}

fn turn_to_js(t: &DialogueTurn) -> JsDialogueTurn {
    JsDialogueTurn {
        role: t.role.clone(),
        bot_id: bot_id_to_js(t.bot_id.as_ref()),
        text: t.text.clone(),
        channel: t.channel.clone(),
        at: t.at,
    }
}

fn state_to_js(state: &DialogueState) -> JsDialogueState {
    JsDialogueState {
        version: state.version,
        active_bot_id: bot_id_to_js(state.active_bot_id.as_ref()),
        active_since: state.active_since,
        in_flight_bot_id: bot_id_to_js(state.in_flight_bot_id.as_ref()),
        in_flight_since: state.in_flight_since,
        last_explicit_bot_id: bot_id_to_js(state.last_explicit_bot_id.as_ref()),
        last_explicit_at: state.last_explicit_at,
        last_delivered_bot_id: bot_id_to_js(state.last_delivered_bot_id.as_ref()),
        last_delivered_at: state.last_delivered_at,
        last_delivered_turn_id: state.last_delivered_turn_id.clone(),
        spokesperson_id: bot_id_to_js(state.spokesperson_id.as_ref()),
        router_in_flight_at: state.router_in_flight_at,
        recent_turns: state.recent_turns.iter().map(turn_to_js).collect(),
    }
}

// ---------------------------------------------------------------------------
// PartyAddressResolver N-API exports
// ---------------------------------------------------------------------------

#[napi]
pub fn bot_party_addr_name_variants(name: String) -> Vec<String> {
    party_dialogue::name_variants(&name)
}

#[napi]
pub fn bot_party_addr_edit_distance_at_most_one(left: String, right: String) -> bool {
    party_dialogue::edit_distance_at_most_one(&left, &right)
}

#[napi]
pub fn bot_party_addr_resolve(
    text: String,
    candidates: Vec<JsAddrCandidateIn>,
    min_prefix_length: Option<f64>,
) -> JsAddrResolveOut {
    let refs: Vec<AddrCandidate<'_>> = candidates
        .iter()
        .map(|c| AddrCandidate {
            id_key: &c.id_key,
            name: &c.name,
        })
        .collect();
    let res = party_dialogue::resolve_address(&text, &refs, min_prefix_length);
    JsAddrResolveOut {
        status: res.status.as_str().to_string(),
        candidate_index: res.candidate_index.map(|i| i as u32),
        match_indices: res.match_indices.into_iter().map(|i| i as u32).collect(),
        alias: res.alias,
        match_type: res.match_type.map(str::to_string),
    }
}

// ---------------------------------------------------------------------------
// PartyDialogueRouter N-API exports
// ---------------------------------------------------------------------------

#[napi]
pub fn bot_party_dialogue_is_group_address(text: String) -> bool {
    party_dialogue::is_group_address(&text)
}

#[napi]
pub fn bot_party_dialogue_is_continuation_message(text: String) -> bool {
    party_dialogue::is_continuation_message(&text)
}

#[napi]
pub fn bot_party_dialogue_role_address_matches(
    text: String,
    candidates: Vec<JsRoleCandidateIn>,
) -> JsRoleAddressOut {
    let refs: Vec<RoleCandidate<'_>> = candidates
        .iter()
        .map(|c| RoleCandidate {
            role: &c.role,
            puller: c.puller,
        })
        .collect();
    let res = party_dialogue::role_address_matches(&text, &refs);
    JsRoleAddressOut {
        status: res.status.to_string(),
        role: res.role.map(str::to_string),
        match_indices: res.match_indices.into_iter().map(|i| i as u32).collect(),
    }
}

#[napi]
pub fn bot_party_dialogue_eval_candidates(
    has_player: bool,
    px: f64,
    py: f64,
    pz: f64,
    party_channel: bool,
    hearing_radius: f64,
    configured_puller_id: f64,
    candidates: Vec<JsRawCandidateIn>,
) -> Vec<JsEvalCandidateOut> {
    let core_in: Vec<RawCandidateEvalIn> = candidates
        .into_iter()
        .map(|c| RawCandidateEvalIn {
            ax: c.ax,
            ay: c.ay,
            az: c.az,
            companion: c.companion,
            role_lower: c.role_lower,
            party_puller_flag: c.party_puller_flag,
            id_num: c.id_num,
        })
        .collect();
    party_dialogue::eval_candidates(
        has_player,
        px,
        py,
        pz,
        party_channel,
        hearing_radius,
        configured_puller_id,
        &core_in,
    )
    .into_iter()
    .map(|e: EvalCandidateOut| JsEvalCandidateOut {
        orig_index: e.orig_index as u32,
        distance: e.distance,
        role: e.role,
        puller: e.puller,
    })
    .collect()
}

#[napi]
pub fn bot_party_dialogue_select_route(input: JsSelectRouteIn) -> JsSelectRouteOut {
    let core_cands: Vec<RouteCandidate> = input
        .candidates
        .into_iter()
        .map(|c| RouteCandidate {
            addr_id_key: c.addr_id_key,
            id_str: c.id_str,
            id_num: c.id_num,
            name: c.name,
            role: c.role,
            puller: c.puller,
            companion: c.companion,
            selected: c.selected,
            pending_interaction: c.pending_interaction,
            has_party_membership: c.has_party_membership,
            distance: c.distance,
        })
        .collect();
    let res = party_dialogue::select_route(&SelectRouteInput {
        text: &input.text,
        kind: input.kind,
        now: input.now,
        allow_spokesperson_fallback: input.allow_spokesperson_fallback,
        is_join_request: input.is_join_request,
        spokesperson_id: input.spokesperson_id.as_deref(),
        in_flight_bot_id: input.in_flight_bot_id.as_deref(),
        previous_id: input.previous_id.as_deref(),
        previous_at: input.previous_at,
        candidates: &core_cands,
    });
    JsSelectRouteOut {
        candidate_index: res.candidate_index.map(|i| i as u32),
        status: res.status.to_string(),
        reason: res.reason,
        match_type: res.match_type.map(str::to_string),
        match_indices: res
            .match_indices
            .map(|v| v.into_iter().map(|i| i as u32).collect()),
    }
}

#[napi]
pub fn bot_party_dialogue_record_metric(
    current: JsRouteMetrics,
    source: String,
    dispatch_count: f64,
    has_candidate: bool,
    route: String,
    status: String,
    reason: String,
) -> JsRouteMetrics {
    let updated = party_dialogue::record_metric(
        RouteMetrics {
            messages: current.messages,
            deterministic_routes: current.deterministic_routes,
            router_invocations: current.router_invocations,
            router_bot_routes: current.router_bot_routes,
            clarified: current.clarified,
            unresolved: current.unresolved,
            dispatches: current.dispatches,
            multi_dispatch_violations: current.multi_dispatch_violations,
        },
        &source,
        dispatch_count,
        has_candidate,
        &route,
        &status,
        &reason,
    );
    JsRouteMetrics {
        messages: updated.messages,
        deterministic_routes: updated.deterministic_routes,
        router_invocations: updated.router_invocations,
        router_bot_routes: updated.router_bot_routes,
        clarified: updated.clarified,
        unresolved: updated.unresolved,
        dispatches: updated.dispatches,
        multi_dispatch_violations: updated.multi_dispatch_violations,
    }
}

// ---------------------------------------------------------------------------
// PartyDialogueState N-API exports
// ---------------------------------------------------------------------------

#[napi]
pub fn bot_party_dialogue_new_state() -> JsDialogueState {
    state_to_js(&DialogueState::new())
}

#[napi]
pub fn bot_party_dialogue_begin_request(
    state: JsDialogueState,
    bot_id: Option<JsBotId>,
    reason: String,
    text: String,
    channel: String,
    spokesperson_id: Option<JsBotId>,
    at: f64,
) -> JsStateTransitionOut {
    let mut core = state_from_js(state);
    let updated_id = party_dialogue::begin_request(
        &mut core,
        bot_id_from_js(bot_id),
        &reason,
        &text,
        &channel,
        bot_id_from_js(spokesperson_id),
        at,
    );
    let responder_at = updated_id.as_ref().map(|_| at);
    JsStateTransitionOut {
        state: state_to_js(&core),
        responder_id: bot_id_to_js(updated_id.as_ref()),
        responder_at,
    }
}

#[napi]
pub fn bot_party_dialogue_clear_in_flight(
    state: JsDialogueState,
    bot_id: Option<JsBotId>,
) -> JsDialogueState {
    let mut core = state_from_js(state);
    let parsed = bot_id_from_js(bot_id);
    party_dialogue::clear_in_flight(&mut core, parsed.as_ref());
    state_to_js(&core)
}

#[napi]
pub fn bot_party_dialogue_begin_router(state: JsDialogueState, at: f64) -> JsBeginRouterOut {
    let mut core = state_from_js(state);
    let started = party_dialogue::begin_router(&mut core, at);
    JsBeginRouterOut {
        started,
        state: if started {
            Some(state_to_js(&core))
        } else {
            None
        },
    }
}

#[napi]
pub fn bot_party_dialogue_clear_router(state: JsDialogueState) -> JsDialogueState {
    let mut core = state_from_js(state);
    party_dialogue::clear_router(&mut core);
    state_to_js(&core)
}

#[napi]
pub fn bot_party_dialogue_record_delivered_reply(
    state: JsDialogueState,
    bot_id: Option<JsBotId>,
    text: String,
    turn_id: Option<String>,
    channel: String,
    at: f64,
) -> JsStateTransitionOut {
    let mut core = state_from_js(state);
    let updated_id = party_dialogue::record_delivered_reply(
        &mut core,
        bot_id_from_js(bot_id),
        &text,
        turn_id.as_deref(),
        &channel,
        at,
    );
    let responder_at = updated_id.as_ref().map(|_| at);
    JsStateTransitionOut {
        state: state_to_js(&core),
        responder_id: bot_id_to_js(updated_id.as_ref()),
        responder_at,
    }
}

#[napi]
pub fn bot_party_dialogue_snapshot(state: JsDialogueState) -> JsDialogueSnapshotOut {
    let core = state_from_js(state);
    let snap = party_dialogue::snapshot_state(&core);
    JsDialogueSnapshotOut {
        version: snap.version,
        active_bot_id: bot_id_to_js(snap.active_bot_id.as_ref()),
        active_since: snap.active_since,
        in_flight_bot_id: bot_id_to_js(snap.in_flight_bot_id.as_ref()),
        in_flight_since: snap.in_flight_since,
        last_explicit_bot_id: bot_id_to_js(snap.last_explicit_bot_id.as_ref()),
        last_explicit_at: snap.last_explicit_at,
        last_delivered_bot_id: bot_id_to_js(snap.last_delivered_bot_id.as_ref()),
        last_delivered_at: snap.last_delivered_at,
        spokesperson_id: bot_id_to_js(snap.spokesperson_id.as_ref()),
        router_in_flight_at: snap.router_in_flight_at,
        recent_turns: snap.recent_turns.iter().map(turn_to_js).collect(),
    }
}
