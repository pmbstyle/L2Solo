//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_party_core::party_rules`.

use l2_bot_party_core::party_rules::{
    self, CanMeetInput, CanMeetMember, CompCandidate, GoalDeclaration, GoalDeclarationInput,
    GoalJointActivity, HelpDealInput, LeaderCandidate, MarketAbsenceEntry, PeerRuns,
    TraceCommitInput,
};
use napi::bindgen_prelude::*;
use napi::{JsFunction, JsUnknown, ValueType};
use napi_derive::napi;

// ---------------------------------------------------------------------------
// 1. BackgroundPartyComposition (`bot_party_comp_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsCompRoleInput {
    pub is_spoiler: bool,
    pub explicit_role: Option<String>,
}

#[napi(object)]
pub struct JsRoleCount {
    pub role: String,
    pub count: u32,
}

#[napi(object)]
pub struct JsCompLeaderInput {
    pub is_spoiler: bool,
    pub explicit_role: Option<String>,
    pub level: f64,
    pub character_id: f64,
}

#[napi(object)]
pub struct JsPeerRuns {
    pub peer_id: f64,
    pub runs: f64,
}

#[napi(object)]
pub struct JsCompCandidate {
    pub character_id: f64,
    pub level: f64,
    pub role: String,
    pub clan_id: f64,
    pub party_history: Vec<JsPeerRuns>,
    pub has_persona: bool,
    pub sociability: f64,
    pub ambition: f64,
    pub empathy: f64,
    pub commitment: f64,
    pub caution: f64,
}

#[napi(object)]
pub struct JsSelectMembersOptions {
    pub min_size: f64,
    pub max_size: f64,
    pub level_range: f64,
    pub prefer_damage: bool,
    pub anchor_ids: Option<Vec<f64>>,
}

#[napi(object)]
pub struct JsSelectRecruitsOptions {
    pub max_size: f64,
    pub level_range: f64,
    pub leader_member_idx: Option<u32>,
}

fn to_core_candidates(items: Vec<JsCompCandidate>) -> Vec<CompCandidate> {
    items
        .into_iter()
        .map(|c| CompCandidate {
            character_id: c.character_id,
            level: c.level,
            role: c.role,
            clan_id: c.clan_id,
            party_history: c
                .party_history
                .into_iter()
                .map(|p| PeerRuns {
                    peer_id: p.peer_id,
                    runs: p.runs,
                })
                .collect(),
            has_persona: c.has_persona,
            sociability: c.sociability,
            ambition: c.ambition,
            empathy: c.empathy,
            commitment: c.commitment,
            caution: c.caution,
        })
        .collect()
}

#[napi]
pub fn bot_party_comp_role_for_state(is_spoiler: bool, explicit_role: Option<String>) -> String {
    party_rules::comp_role_for_state(is_spoiler, explicit_role.as_deref())
}

#[napi]
pub fn bot_party_comp_support_role(
    has_objective: bool,
    is_spoiler: bool,
    explicit_role: Option<String>,
) -> Option<String> {
    party_rules::comp_support_role(has_objective, is_spoiler, explicit_role.as_deref())
}

#[napi]
pub fn bot_party_comp_role_coverage(members: Vec<JsCompRoleInput>) -> Vec<JsRoleCount> {
    party_rules::comp_role_coverage(
        members
            .iter()
            .map(|m| (m.is_spoiler, m.explicit_role.as_deref())),
    )
    .into_iter()
    .map(|r| JsRoleCount {
        role: r.role,
        count: r.count,
    })
    .collect()
}

#[napi]
pub fn bot_party_comp_choose_leader(members: Vec<JsCompLeaderInput>) -> Option<u32> {
    let cands: Vec<LeaderCandidate> = members
        .into_iter()
        .map(|m| LeaderCandidate {
            is_spoiler: m.is_spoiler,
            explicit_role: m.explicit_role,
            level: m.level,
            character_id: m.character_id,
        })
        .collect();
    party_rules::comp_choose_leader(&cands).map(|i| i as u32)
}

#[napi]
pub fn bot_party_comp_select_members(
    env: Env,
    candidates: Vec<JsCompCandidate>,
    options: JsSelectMembersOptions,
    memory_pair_score: Option<JsFunction>,
) -> Result<Vec<u32>> {
    let core_cands = to_core_candidates(candidates);
    let has_mem_fn = memory_pair_score.is_some();
    let mut pair_fn = |a: usize, b: usize| -> Result<f64> {
        let Some(ref f) = memory_pair_score else {
            return Ok(0.0);
        };
        let arg_a = env.create_uint32(a as u32)?.into_unknown();
        let arg_b = env.create_uint32(b as u32)?.into_unknown();
        f.call(None, &[arg_a, arg_b])?
            .coerce_to_number()?
            .get_double()
    };
    let picked = party_rules::comp_select_members(
        &core_cands,
        options.min_size,
        options.max_size,
        options.level_range,
        options.prefer_damage,
        options.anchor_ids.as_deref(),
        has_mem_fn,
        &mut pair_fn,
    )?;
    Ok(picked.into_iter().map(|i| i as u32).collect())
}

#[napi]
pub fn bot_party_comp_select_recruits(
    env: Env,
    members: Vec<JsCompCandidate>,
    candidates: Vec<JsCompCandidate>,
    options: JsSelectRecruitsOptions,
    memory_pair_score: Option<JsFunction>,
) -> Result<Vec<u32>> {
    let members_len = members.len();
    let mut all = to_core_candidates(members);
    all.extend(to_core_candidates(candidates));
    let has_mem_fn = memory_pair_score.is_some();
    let mut pair_fn = |a: usize, b: usize| -> Result<f64> {
        let Some(ref f) = memory_pair_score else {
            return Ok(0.0);
        };
        let arg_a = env.create_uint32(a as u32)?.into_unknown();
        let arg_b = env.create_uint32(b as u32)?.into_unknown();
        f.call(None, &[arg_a, arg_b])?
            .coerce_to_number()?
            .get_double()
    };
    let picked = party_rules::comp_select_recruits(
        &all,
        members_len,
        options.max_size,
        options.level_range,
        options.leader_member_idx.map(|i| i as usize),
        has_mem_fn,
        &mut pair_fn,
    )?;
    Ok(picked.into_iter().map(|i| i as u32).collect())
}

// ---------------------------------------------------------------------------
// 2. PartyGoalPolicy (`bot_party_goal_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsGoalDeclarationInput {
    pub character_id: f64,
    pub wish_focus_0: Option<String>,
    pub request_spot_id: Option<String>,
    pub plan_next_spot_id: Option<String>,
    pub state_spot_id: Option<String>,
    pub request_npc_id: f64,
    pub plan_next_npc_id: f64,
    pub request_item_id: f64,
    pub plan_next_item_id: f64,
    pub request_reason: Option<String>,
    pub plan_status: Option<String>,
}

#[napi(object)]
pub struct JsGoalDeclaration {
    pub character_id: f64,
    pub wish: Option<String>,
    pub spot_id: Option<String>,
    pub npc_id: Option<f64>,
    pub item_id: Option<f64>,
    pub need: String,
}

#[napi(object)]
pub struct JsGoalParticipationInput {
    pub declaration: JsGoalDeclarationInput,
    pub sociability: f64,
    pub empathy: f64,
    pub commitment: f64,
    pub roll: f64,
    pub bonus: f64,
}

#[napi(object)]
pub struct JsGoalParticipationResult {
    pub accept: bool,
    pub probability: f64,
    pub roll: f64,
    pub goal: JsGoalDeclaration,
}

#[napi(object)]
pub struct JsGoalJointActivity {
    pub is_hunting: bool,
    pub spot_id: Option<String>,
    pub npc_id: f64,
    pub item_id: f64,
    pub node_index: f64,
}

#[napi(object)]
pub struct JsGoalJointInput {
    pub member_inputs: Vec<JsGoalDeclarationInput>,
    pub previous_spot_id: Option<String>,
    pub previous_keep_existing: bool,
    pub previous_priority: Option<String>,
    pub activity: Option<JsGoalJointActivity>,
}

#[napi(object)]
pub struct JsGoalJointObjective {
    pub character_id: Option<f64>,
    pub wish: Option<String>,
    pub spot_id: Option<String>,
    pub npc_id: Option<f64>,
    pub item_id: Option<f64>,
    pub need: Option<String>,
    pub status: String,
    pub priority: String,
    pub objective_key: String,
}

#[napi(object)]
pub struct JsGoalJointResult {
    pub keep_previous: bool,
    pub objective: Option<JsGoalJointObjective>,
    pub member_goals: Vec<JsGoalDeclaration>,
}

fn to_core_goal_input(i: JsGoalDeclarationInput) -> GoalDeclarationInput {
    GoalDeclarationInput {
        character_id: i.character_id,
        wish_focus_0: i.wish_focus_0,
        request_spot_id: i.request_spot_id,
        plan_next_spot_id: i.plan_next_spot_id,
        state_spot_id: i.state_spot_id,
        request_npc_id: i.request_npc_id,
        plan_next_npc_id: i.plan_next_npc_id,
        request_item_id: i.request_item_id,
        plan_next_item_id: i.plan_next_item_id,
        request_reason: i.request_reason,
        plan_status: i.plan_status,
    }
}

fn to_js_goal(g: GoalDeclaration) -> JsGoalDeclaration {
    JsGoalDeclaration {
        character_id: g.character_id,
        wish: g.wish,
        spot_id: g.spot_id,
        npc_id: g.npc_id,
        item_id: g.item_id,
        need: g.need,
    }
}

#[napi]
pub fn bot_party_goal_declaration(input: JsGoalDeclarationInput) -> JsGoalDeclaration {
    to_js_goal(party_rules::goal_declaration(to_core_goal_input(input)))
}

#[napi]
pub fn bot_party_goal_declarations(inputs: Vec<JsGoalDeclarationInput>) -> Vec<JsGoalDeclaration> {
    inputs
        .into_iter()
        .map(|i| to_js_goal(party_rules::goal_declaration(to_core_goal_input(i))))
        .collect()
}

#[napi]
pub fn bot_party_goal_peer_key(peer_ids: Vec<f64>) -> String {
    party_rules::goal_peer_key(&peer_ids)
}

#[napi]
pub fn bot_party_goal_participation(
    input: JsGoalParticipationInput,
) -> JsGoalParticipationResult {
    let res = party_rules::goal_participation(
        to_core_goal_input(input.declaration),
        input.sociability,
        input.empathy,
        input.commitment,
        input.roll,
        input.bonus,
    );
    JsGoalParticipationResult {
        accept: res.accept,
        probability: res.probability,
        roll: res.roll,
        goal: to_js_goal(res.goal),
    }
}

#[napi]
pub fn bot_party_goal_verdict_free(has_clan_goal_key: bool, source_kind: Option<String>) -> bool {
    party_rules::goal_verdict_free(has_clan_goal_key, source_kind.as_deref())
}

#[napi]
pub fn bot_party_goal_joint(input: JsGoalJointInput) -> JsGoalJointResult {
    let members: Vec<GoalDeclarationInput> = input
        .member_inputs
        .into_iter()
        .map(to_core_goal_input)
        .collect();
    let act = input.activity.map(|a| GoalJointActivity {
        is_hunting: a.is_hunting,
        spot_id: a.spot_id,
        npc_id: a.npc_id,
        item_id: a.item_id,
        node_index: a.node_index,
    });
    let res = party_rules::goal_joint(
        members,
        input.previous_spot_id.as_deref(),
        input.previous_keep_existing,
        input.previous_priority.as_deref(),
        act,
    );
    JsGoalJointResult {
        keep_previous: res.keep_previous,
        objective: res.objective.map(|o| JsGoalJointObjective {
            character_id: o.character_id,
            wish: o.wish,
            spot_id: o.spot_id,
            npc_id: o.npc_id,
            item_id: o.item_id,
            need: o.need,
            status: o.status,
            priority: o.priority,
            objective_key: o.objective_key,
        }),
        member_goals: res.member_goals.into_iter().map(to_js_goal).collect(),
    }
}

// ---------------------------------------------------------------------------
// 3. PartyMarketBreak (`bot_party_break_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsCleanupFreeInput {
    pub has_state: bool,
    pub phase: Option<String>,
    pub has_party_id: bool,
    pub party_market_return_reason: Option<String>,
    pub has_travel: bool,
    pub busy_with_market_return: bool,
    pub activity: Option<String>,
}

#[napi(object)]
pub struct JsMarketAbsenceInput {
    pub until: f64,
    pub cleanup_reason: Option<String>,
    pub has_current_ticket: bool,
    pub same_party_id: bool,
    pub same_started_at: bool,
}

#[napi(object)]
pub struct JsCanMeetMember {
    pub exists: bool,
    pub character_id: f64,
    pub same_party_id: bool,
    pub phase: Option<String>,
    pub hp: f64,
    pub activity: Option<String>,
    pub has_travel: bool,
    pub has_pvp_encounter: bool,
    pub has_player_party_takeover: bool,
    pub has_party_market_return: bool,
    pub has_trade_meeting: bool,
    pub same_meeting_id: bool,
    pub role: String,
}

#[napi(object)]
pub struct JsCanMeetInput {
    pub party_status: Option<String>,
    pub leader_id: f64,
    pub member_id: f64,
    pub member_role: String,
    pub objective_priority: Option<String>,
    pub has_clan_goal_key: bool,
    pub has_raid_boss: bool,
    pub has_opportunistic_raid: bool,
    pub objective_source_kind: Option<String>,
    pub is_material_objective: bool,
    pub has_forming: bool,
    pub has_travel: bool,
    pub has_war_operation: bool,
    pub has_raid_encounter: bool,
    pub has_pending_recruits: bool,
    pub help_status: Option<String>,
    pub has_pending_absence: bool,
    pub member_in_roster: bool,
    pub roster_len: u32,
    pub party_min_size: f64,
    pub members: Vec<JsCanMeetMember>,
}

#[napi(object)]
pub struct JsSameObjectiveInput {
    pub cleanup_reason: Option<String>,
    pub same_party_id: bool,
    pub party_objective_key: Option<String>,
    pub token_objective_key: Option<String>,
    pub same_clan_goal_key: bool,
}

#[napi(object)]
pub struct JsTraceCommitInput {
    pub has_before: bool,
    pub has_after: bool,
    pub same_ticket: bool,
    pub before_until: f64,
    pub before_started_at: f64,
    pub before_party_id: String,
    pub after_party_id: String,
    pub after_cleanup_reason: Option<String>,
    pub state_same_party_as_before: bool,
    pub state_activity: Option<String>,
    pub party_exists: bool,
    pub party_status: Option<String>,
    pub same_objective: bool,
    pub now: f64,
}

#[napi(object)]
pub struct JsTraceCommitResult {
    pub trace_before: bool,
    pub expired: bool,
    pub before_outcome: Option<String>,
    pub before_reason: Option<String>,
    pub before_duration_ms: Option<f64>,
    pub trace_after: bool,
}

#[napi(object)]
pub struct JsBreakReadyInput {
    pub has_party_market_return: bool,
    pub has_party_id: bool,
    pub has_travel: bool,
    pub has_market_return: bool,
    pub activity: Option<String>,
}

#[napi]
pub fn bot_party_break_floor_need(action: Option<String>, reason: Option<String>) -> Option<String> {
    party_rules::break_floor_need_reason(action.as_deref(), reason.as_deref())
}

#[napi]
pub fn bot_party_break_is_floor_reason(reason: Option<String>) -> bool {
    party_rules::break_is_floor_reason(reason.as_deref())
}

#[napi]
pub fn bot_party_break_cleanup_free(input: JsCleanupFreeInput) -> bool {
    party_rules::break_cleanup_free(
        input.has_state,
        input.phase.as_deref(),
        input.has_party_id,
        input.party_market_return_reason.as_deref(),
        input.has_travel,
        input.busy_with_market_return,
        input.activity.as_deref(),
    )
}

#[napi]
pub fn bot_party_break_should_strip_started_trip(
    before_activity: Option<String>,
    resolved_activity: Option<String>,
) -> bool {
    party_rules::break_should_strip_started_trip(
        before_activity.as_deref(),
        resolved_activity.as_deref(),
    )
}

#[napi]
pub fn bot_party_break_clan_duty(priority: Option<String>, has_clan_goal_key: bool) -> bool {
    party_rules::break_clan_duty(priority.as_deref(), has_clan_goal_key)
}

#[napi]
pub fn bot_party_break_held(until: f64, now: f64) -> bool {
    party_rules::break_held(until, now)
}

#[napi]
pub fn bot_party_break_pending_indexes(
    absences: Vec<JsMarketAbsenceInput>,
    now: f64,
) -> Vec<u32> {
    let entries: Vec<MarketAbsenceEntry> = absences
        .into_iter()
        .map(|a| MarketAbsenceEntry {
            until: a.until,
            cleanup_reason: a.cleanup_reason,
            has_current_ticket: a.has_current_ticket,
            same_party_id: a.same_party_id,
            same_started_at: a.same_started_at,
        })
        .collect();
    party_rules::break_pending_indexes(&entries, now)
}

#[napi]
pub fn bot_party_break_can_meet(input: JsCanMeetInput) -> bool {
    let core = CanMeetInput {
        party_status: input.party_status,
        leader_id: input.leader_id,
        member_id: input.member_id,
        member_role: input.member_role,
        objective_priority: input.objective_priority,
        has_clan_goal_key: input.has_clan_goal_key,
        has_raid_boss: input.has_raid_boss,
        has_opportunistic_raid: input.has_opportunistic_raid,
        objective_source_kind: input.objective_source_kind,
        is_material_objective: input.is_material_objective,
        has_forming: input.has_forming,
        has_travel: input.has_travel,
        has_war_operation: input.has_war_operation,
        has_raid_encounter: input.has_raid_encounter,
        has_pending_recruits: input.has_pending_recruits,
        help_status: input.help_status,
        has_pending_absence: input.has_pending_absence,
        member_in_roster: input.member_in_roster,
        roster_len: input.roster_len,
        party_min_size: input.party_min_size,
        members: input
            .members
            .into_iter()
            .map(|m| CanMeetMember {
                exists: m.exists,
                character_id: m.character_id,
                same_party_id: m.same_party_id,
                phase: m.phase,
                hp: m.hp,
                activity: m.activity,
                has_travel: m.has_travel,
                has_pvp_encounter: m.has_pvp_encounter,
                has_player_party_takeover: m.has_player_party_takeover,
                has_party_market_return: m.has_party_market_return,
                has_trade_meeting: m.has_trade_meeting,
                same_meeting_id: m.same_meeting_id,
                role: m.role,
            })
            .collect(),
    };
    party_rules::break_can_meet(&core)
}

#[napi]
pub fn bot_party_break_departure_until(now: f64) -> f64 {
    party_rules::break_departure_until(now)
}

#[napi]
pub fn bot_party_break_same_objective(input: JsSameObjectiveInput) -> bool {
    party_rules::break_same_objective(
        input.cleanup_reason.as_deref(),
        input.same_party_id,
        input.party_objective_key.as_deref(),
        input.token_objective_key.as_deref(),
        input.same_clan_goal_key,
    )
}

#[napi]
pub fn bot_party_break_trace_commit(input: JsTraceCommitInput) -> JsTraceCommitResult {
    let res = party_rules::break_trace_commit(&TraceCommitInput {
        has_before: input.has_before,
        has_after: input.has_after,
        same_ticket: input.same_ticket,
        before_until: input.before_until,
        before_started_at: input.before_started_at,
        before_party_id: input.before_party_id,
        after_party_id: input.after_party_id,
        after_cleanup_reason: input.after_cleanup_reason,
        state_same_party_as_before: input.state_same_party_as_before,
        state_activity: input.state_activity,
        party_exists: input.party_exists,
        party_status: input.party_status,
        same_objective: input.same_objective,
        now: input.now,
    });
    JsTraceCommitResult {
        trace_before: res.trace_before,
        expired: res.expired,
        before_outcome: res.before_outcome,
        before_reason: res.before_reason,
        before_duration_ms: res.before_duration_ms,
        trace_after: res.trace_after,
    }
}

#[napi]
pub fn bot_party_break_ready(input: JsBreakReadyInput) -> bool {
    party_rules::break_ready(
        input.has_party_market_return,
        input.has_party_id,
        input.has_travel,
        input.has_market_return,
        input.activity.as_deref(),
    )
}

// ---------------------------------------------------------------------------
// 4. ConstPartyActivity (`bot_const_party_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsConstPartyConstants {
    pub fields: Vec<String>,
    pub clocks: Vec<String>,
    pub pause_clear_keys: Vec<String>,
    pub restore_delete_keys: Vec<String>,
    pub restore_shifted_delete_keys: Vec<String>,
}

#[napi(object)]
pub struct JsConstPausePartyDecision {
    pub use_party: bool,
    pub previous_takeover: bool,
    pub reject_reason: Option<String>,
}

#[napi(object)]
pub struct JsConstRestorePlan {
    pub elapsed: f64,
    pub due: f64,
    pub activity: String,
    pub activity_started_at: f64,
    pub clear_party_links: bool,
}

#[napi(object)]
pub struct JsConstPartyResumeDue {
    pub elapsed: f64,
    pub next_resolve_at: f64,
}

#[napi]
pub fn bot_const_party_constants() -> JsConstPartyConstants {
    JsConstPartyConstants {
        fields: party_rules::CONST_PARTY_FIELDS
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        clocks: party_rules::CONST_PARTY_CLOCKS
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        pause_clear_keys: party_rules::CONST_PARTY_PAUSE_CLEAR_KEYS
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        restore_delete_keys: party_rules::CONST_PARTY_RESTORE_DELETE_KEYS
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        restore_shifted_delete_keys: party_rules::CONST_PARTY_RESTORE_SHIFTED_DELETE_KEYS
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
    }
}

#[napi]
pub fn bot_const_party_shift_clock(value: f64, elapsed: f64) -> f64 {
    party_rules::const_party_shift_clock(value, elapsed)
}

fn shift_js_value(env: &Env, value: JsUnknown, elapsed: f64, depth: usize) -> Result<JsUnknown> {
    if depth > 128 {
        return Err(Error::from_reason("const_party_shift depth limit exceeded"));
    }
    if value.is_array()? {
        let arr = value.coerce_to_object()?;
        let len = arr.get_array_length()?;
        let mut out = env.create_array_with_length(len as usize)?;
        for idx in 0..len {
            let item: JsUnknown = arr.get_element(idx)?;
            let shifted = shift_js_value(env, item, elapsed, depth + 1)?;
            out.set_element(idx, shifted)?;
        }
        return Ok(out.into_unknown());
    }
    if value.get_type()? != ValueType::Object {
        return Ok(value);
    }
    let obj = value.coerce_to_object()?;
    let keys = obj.get_property_names()?;
    let len = keys.get_array_length()?;
    let mut out = env.create_object()?;
    for idx in 0..len {
        let key_js = keys.get_element::<JsUnknown>(idx)?.coerce_to_string()?;
        let key_utf8 = key_js.into_utf8()?;
        let key = key_utf8.as_str()?;
        let item: JsUnknown = obj.get_named_property(key)?;
        if party_rules::const_party_is_clock_field(key) && item.get_type()? == ValueType::Number {
            let num = item.coerce_to_number()?.get_double()?;
            let shifted = party_rules::const_party_shift_clock(num, elapsed);
            out.set_named_property(key, shifted)?;
        } else {
            let shifted = shift_js_value(env, item, elapsed, depth + 1)?;
            out.set_named_property(key, shifted)?;
        }
    }
    Ok(out.into_unknown())
}

#[napi]
pub fn bot_const_party_shift_value(
    env: Env,
    value: JsUnknown,
    elapsed: f64,
) -> Result<JsUnknown> {
    shift_js_value(&env, value, elapsed, 0)
}

#[napi]
pub fn bot_const_party_pause_party_decision(
    has_selected_party_id: bool,
    has_party: bool,
    party_status: Option<String>,
    party_takeover_player_id: f64,
    request_player_id: f64,
) -> JsConstPausePartyDecision {
    let res = party_rules::const_party_pause_party_decision(
        has_selected_party_id,
        has_party,
        party_status.as_deref(),
        party_takeover_player_id,
        request_player_id,
    );
    JsConstPausePartyDecision {
        use_party: res.use_party,
        previous_takeover: res.previous_takeover,
        reject_reason: res.reject_reason,
    }
}

#[napi]
pub fn bot_const_party_restore_plan(
    saved_activity: String,
    saved_at: f64,
    saved_next_resolve_at: f64,
    saved_activity_started_at: f64,
    has_group_id: bool,
    timestamp: f64,
) -> JsConstRestorePlan {
    let res = party_rules::const_party_restore_plan(
        &saved_activity,
        saved_at,
        saved_next_resolve_at,
        saved_activity_started_at,
        has_group_id,
        timestamp,
    );
    JsConstRestorePlan {
        elapsed: res.elapsed,
        due: res.due,
        activity: res.activity,
        activity_started_at: res.activity_started_at,
        clear_party_links: res.clear_party_links,
    }
}

#[napi]
pub fn bot_const_party_party_resume_due(
    pause_at: f64,
    pause_next_resolve_at: f64,
    timestamp: f64,
) -> JsConstPartyResumeDue {
    let res = party_rules::const_party_party_resume_due(pause_at, pause_next_resolve_at, timestamp);
    JsConstPartyResumeDue {
        elapsed: res.elapsed,
        next_resolve_at: res.next_resolve_at,
    }
}

// ---------------------------------------------------------------------------
// 5. PartyAgreement (`bot_party_agree_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsHelpDealInput {
    pub payer_id: f64,
    pub item_id: f64,
    pub count: f64,
    pub fee: f64,
}

#[napi(object)]
pub struct JsHelpAgreement {
    pub payer_id: f64,
    pub item_id: f64,
    pub count: f64,
    pub fee: f64,
    pub remaining: f64,
    pub status: String,
}

#[napi(object)]
pub struct JsAgreementProposeInput {
    pub empathy: f64,
    pub commitment: f64,
    pub rng_roll: f64,
    pub affinity: f64,
    pub leader_id: f64,
    pub member_ids: Vec<f64>,
    pub help_deal: Option<JsHelpDealInput>,
}

#[napi(object)]
pub struct JsAgreementProposeResult {
    pub mode: String,
    pub spoil: String,
    pub cursor: u32,
    pub leader_id: f64,
    pub member_ids: Vec<f64>,
    pub help: Option<JsHelpAgreement>,
}

#[napi(object)]
pub struct JsSelectRecipientInput {
    pub mode: String,
    pub spoil: Option<String>,
    pub has_material_needs: bool,
    pub party_spoil: bool,
    pub copies_len: u32,
    pub source_idx: Option<u32>,
    pub help_owner_idx: Option<u32>,
    pub fitting: Vec<bool>,
    pub cursor: u32,
}

#[napi(object)]
pub struct JsSelectRecipientResult {
    pub recipient_idx: Option<u32>,
    pub next_cursor: u32,
    pub refused: bool,
}

#[napi(object)]
pub struct JsAgreementDescribeInput {
    pub named_item: Option<String>,
    pub destination: Option<String>,
    pub place: Option<String>,
    pub has_goal_item_id: bool,
    pub help_fee: f64,
    pub mode: Option<String>,
}

#[napi]
pub fn bot_party_agree_propose(input: JsAgreementProposeInput) -> JsAgreementProposeResult {
    let res = party_rules::agree_propose(
        input.empathy,
        input.commitment,
        input.rng_roll,
        input.affinity,
        input.leader_id,
        input.member_ids,
        input.help_deal.map(|h| HelpDealInput {
            payer_id: h.payer_id,
            item_id: h.item_id,
            count: h.count,
            fee: h.fee,
        }),
    );
    JsAgreementProposeResult {
        mode: res.mode,
        spoil: res.spoil,
        cursor: res.cursor,
        leader_id: res.leader_id,
        member_ids: res.member_ids,
        help: res.help.map(|h| JsHelpAgreement {
            payer_id: h.payer_id,
            item_id: h.item_id,
            count: h.count,
            fee: h.fee,
            remaining: h.remaining,
            status: h.status,
        }),
    }
}

#[napi]
pub fn bot_party_agree_select_recipient(
    env: Env,
    input: JsSelectRecipientInput,
    need_scores_fn: Option<JsFunction>,
    rng_fn: Option<JsFunction>,
) -> Result<JsSelectRecipientResult> {
    let mut need_cb = |indices: &[usize]| -> Result<Vec<f64>> {
        let Some(ref f) = need_scores_fn else {
            return Ok(vec![f64::NEG_INFINITY; indices.len()]);
        };
        let mut arr = env.create_array_with_length(indices.len())?;
        for (pos, &idx) in indices.iter().enumerate() {
            arr.set_element(pos as u32, env.create_uint32(idx as u32)?)?;
        }
        let raw = f.call(None, &[arr.into_unknown()])?;
        let flat = Float64Array::from_unknown(raw)?;
        Ok(flat.as_ref().to_vec())
    };
    let mut rng_cb = || -> Result<f64> {
        let Some(ref f) = rng_fn else {
            return Ok(0.0);
        };
        f.call_without_args(None)?.coerce_to_number()?.get_double()
    };
    let res = party_rules::agree_select_recipient(
        &input.mode,
        input.spoil.as_deref(),
        input.has_material_needs,
        input.party_spoil,
        input.copies_len as usize,
        input.source_idx.map(|i| i as usize),
        input.help_owner_idx.map(|i| i as usize),
        &input.fitting,
        input.cursor,
        &mut need_cb,
        &mut rng_cb,
    )?;
    Ok(JsSelectRecipientResult {
        recipient_idx: res.recipient_idx,
        next_cursor: res.next_cursor,
        refused: res.refused,
    })
}

#[napi]
pub fn bot_party_agree_fee_text(value: f64) -> String {
    party_rules::agree_fee_text(value)
}

#[napi]
pub fn bot_party_agree_describe(input: JsAgreementDescribeInput) -> String {
    party_rules::agree_describe(
        input.named_item.as_deref(),
        input.destination.as_deref(),
        input.place.as_deref(),
        input.has_goal_item_id,
        input.help_fee,
        input.mode.as_deref(),
    )
}

#[napi]
pub fn bot_party_agree_formation_text(
    name: String,
    place: String,
    input: JsAgreementDescribeInput,
) -> String {
    party_rules::agree_formation_text(
        &name,
        &place,
        input.named_item.as_deref(),
        input.destination.as_deref(),
        input.has_goal_item_id,
        input.help_fee,
        input.mode.as_deref(),
    )
}
