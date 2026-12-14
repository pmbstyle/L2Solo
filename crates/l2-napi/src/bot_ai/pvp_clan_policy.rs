//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_ai_core::pvp_clan_policy`.

use l2_bot_ai_core::pvp_clan_policy::{
    clan_evict_conversations, clan_join_meta, clan_round_action_enum, clan_select_route,
    clan_system_prompt, collapse_ws_trim_slice, context_classify_intent,
    context_estimate_tokens, context_filter_and_compact_journal, raid_chatter_step,
    tool_normalize_definition, tool_normalize_result, tool_prepare_execution,
    tool_requires_fresh_world, tool_world_revision, ClanConvEntry, ClanRouteInput,
    ContextIntentInput, ContextJournalIn, RaidChatterInput, RaidMemberSnap, StoreLineInput,
    ToolPrepareInput, WorldRevisionInput,
};
use napi_derive::napi;

// ============================================================================
// 1. BotToolRegistry Bindings
// ============================================================================

#[napi(object)]
pub struct JsBotAiPvpStoreLineIn {
    pub self_id: f64,
    pub count: f64,
    pub price: f64,
}

#[napi(object)]
pub struct JsBotAiPvpWorldRevisionIn {
    pub has_actor: bool,
    pub actor_id: f64,
    pub plan: Option<String>,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub dest_or_target_id: f64,
    pub is_dead: bool,
    pub party_companion: bool,
    pub bot_stay: bool,
    pub inventory_len: u32,
    pub overlay_updated_at: f64,
    pub pull_mode: Option<String>,
    pub puller_id: f64,
    pub active_trade_id: Option<String>,
    pub active_trade_bot_items: u32,
    pub active_trade_player_items: u32,
    pub active_neg_id: Option<String>,
    pub active_neg_state: Option<String>,
    pub active_neg_round: f64,
    pub active_neg_price: f64,
    pub store_revision: f64,
    pub store_repricing: bool,
    pub store_lines: Vec<JsBotAiPvpStoreLineIn>,
}

#[napi(object)]
pub struct JsBotAiPvpToolDefOut {
    pub name: String,
    pub mutating: bool,
    pub description: String,
    pub kind: String,
    pub risk: String,
}

#[napi(object)]
pub struct JsBotAiPvpToolPrepareIn {
    pub raw_action: Option<String>,
    pub has_definition: bool,
    pub def_mutating: bool,
    pub session_plan: Option<String>,
    pub current_turn: Option<String>,
    pub player_id: Option<f64>,
    pub expected_revision: Option<String>,
    pub current_revision: String,
    pub confidence: Option<f64>,
    pub has_existing_mutation: bool,
    pub has_prior_turn_mutation: bool,
}

#[napi(object)]
pub struct JsBotAiPvpToolPrepareOut {
    pub action: String,
    pub freshness: String,
    pub mutation_key: Option<String>,
    pub is_replay: bool,
    pub early_reject_reason: Option<String>,
    pub post_avail_reject_reason: Option<String>,
}

#[napi(object)]
pub struct JsBotAiPvpToolResultOut {
    pub applied: bool,
    pub reason: String,
    pub audit_outcome: String,
}

#[napi]
pub fn bot_ai_pvp_tool_text(value: Option<String>, max_len: Option<u32>) -> String {
    collapse_ws_trim_slice(value.as_deref(), max_len.unwrap_or(160) as usize)
}

#[napi]
pub fn bot_ai_pvp_tool_world_revision(input: JsBotAiPvpWorldRevisionIn) -> String {
    tool_world_revision(&WorldRevisionInput {
        has_actor: input.has_actor,
        actor_id: input.actor_id,
        plan: input.plan.unwrap_or_default(),
        loc_x: input.loc_x,
        loc_y: input.loc_y,
        loc_z: input.loc_z,
        dest_or_target_id: input.dest_or_target_id,
        is_dead: input.is_dead,
        party_companion: input.party_companion,
        bot_stay: input.bot_stay,
        inventory_len: input.inventory_len,
        overlay_updated_at: input.overlay_updated_at,
        pull_mode: input.pull_mode.unwrap_or_default(),
        puller_id: input.puller_id,
        active_trade_id: input.active_trade_id.unwrap_or_default(),
        active_trade_bot_items: input.active_trade_bot_items,
        active_trade_player_items: input.active_trade_player_items,
        active_neg_id: input.active_neg_id.unwrap_or_default(),
        active_neg_state: input.active_neg_state.unwrap_or_default(),
        active_neg_round: input.active_neg_round,
        active_neg_price: input.active_neg_price,
        store_revision: input.store_revision,
        store_repricing: input.store_repricing,
        store_lines: input
            .store_lines
            .into_iter()
            .map(|l| StoreLineInput {
                self_id: l.self_id,
                count: l.count,
                price: l.price,
            })
            .collect(),
    })
}

#[napi]
pub fn bot_ai_pvp_tool_normalize_definition(
    name: String,
    mutating: Option<bool>,
    description: Option<String>,
    kind: Option<String>,
    risk: Option<String>,
) -> JsBotAiPvpToolDefOut {
    let out = tool_normalize_definition(
        &name,
        mutating,
        description.as_deref(),
        kind.as_deref(),
        risk.as_deref(),
    );
    JsBotAiPvpToolDefOut {
        name: out.name,
        mutating: out.mutating,
        description: out.description,
        kind: out.kind,
        risk: out.risk,
    }
}

#[napi]
pub fn bot_ai_pvp_tool_requires_fresh_world(
    action: Option<String>,
    mutating: Option<bool>,
) -> bool {
    tool_requires_fresh_world(action.as_deref().unwrap_or(""), mutating.unwrap_or(true))
}

#[napi]
pub fn bot_ai_pvp_tool_prepare_execution(
    input: JsBotAiPvpToolPrepareIn,
) -> JsBotAiPvpToolPrepareOut {
    let out = tool_prepare_execution(&ToolPrepareInput {
        raw_action: input.raw_action,
        has_definition: input.has_definition,
        def_mutating: input.def_mutating,
        session_plan: input.session_plan,
        current_turn: input.current_turn,
        player_id: input.player_id,
        expected_revision: input.expected_revision,
        current_revision: input.current_revision,
        confidence: input.confidence,
        has_existing_mutation: input.has_existing_mutation,
        has_prior_turn_mutation: input.has_prior_turn_mutation,
    });
    JsBotAiPvpToolPrepareOut {
        action: out.action,
        freshness: out.freshness,
        mutation_key: out.mutation_key,
        is_replay: out.is_replay,
        early_reject_reason: out.early_reject_reason,
        post_avail_reject_reason: out.post_avail_reject_reason,
    }
}

#[napi]
pub fn bot_ai_pvp_tool_normalize_result(
    applied: bool,
    reason: Option<String>,
    explicit_outcome: Option<String>,
) -> JsBotAiPvpToolResultOut {
    let out = tool_normalize_result(applied, reason.as_deref(), explicit_outcome.as_deref());
    JsBotAiPvpToolResultOut {
        applied: out.applied,
        reason: out.reason,
        audit_outcome: out.audit_outcome,
    }
}

// ============================================================================
// 2. BotContextAssembler Bindings
// ============================================================================

#[napi(object)]
pub struct JsBotAiPvpContextIntentIn {
    pub text: Option<String>,
    pub merchant_slice: bool,
    pub text_requests_inventory: bool,
    pub recent_has_inventory_request: bool,
    pub learned_skill_names: Vec<String>,
}

#[napi(object)]
pub struct JsBotAiPvpContextIntentOut {
    pub item_followup: bool,
    pub item_intent: bool,
    pub skill_intent: bool,
}

#[napi(object)]
pub struct JsBotAiPvpJournalIn {
    pub event_type: Option<String>,
    pub summary: Option<String>,
    pub count: f64,
    pub weight: f64,
}

#[napi(object)]
pub struct JsBotAiPvpCompactJournalOut {
    pub orig_idx: u32,
    pub event_type: String,
    pub summary: String,
    pub count: f64,
    pub weight: f64,
}

#[napi(object)]
pub struct JsBotAiPvpJournalOut {
    pub kept_indices: Vec<u32>,
    pub compacted: Vec<JsBotAiPvpCompactJournalOut>,
}

#[napi]
pub fn bot_ai_pvp_context_estimate_tokens(serialized_len: f64) -> u32 {
    context_estimate_tokens(serialized_len)
}

#[napi]
pub fn bot_ai_pvp_context_trim_text(value: Option<String>, max_len: u32) -> String {
    collapse_ws_trim_slice(value.as_deref(), max_len as usize)
}

#[napi]
pub fn bot_ai_pvp_context_classify_intent(
    input: JsBotAiPvpContextIntentIn,
) -> JsBotAiPvpContextIntentOut {
    let out = context_classify_intent(&ContextIntentInput {
        text: input.text.unwrap_or_default(),
        merchant_slice: input.merchant_slice,
        text_requests_inventory: input.text_requests_inventory,
        recent_has_inventory_request: input.recent_has_inventory_request,
        learned_skill_names: input.learned_skill_names,
    });
    JsBotAiPvpContextIntentOut {
        item_followup: out.item_followup,
        item_intent: out.item_intent,
        skill_intent: out.skill_intent,
    }
}

#[napi]
pub fn bot_ai_pvp_context_prepare_journal(
    events: Vec<JsBotAiPvpJournalIn>,
    merchant_slice: bool,
    max_items: u32,
) -> JsBotAiPvpJournalOut {
    let converted: Vec<ContextJournalIn> = events
        .into_iter()
        .map(|e| ContextJournalIn {
            event_type: e.event_type.unwrap_or_default(),
            summary: e.summary.unwrap_or_default(),
            count: e.count,
            weight: e.weight,
        })
        .collect();
    let (kept_indices, compacted) =
        context_filter_and_compact_journal(&converted, merchant_slice, max_items as usize);
    JsBotAiPvpJournalOut {
        kept_indices,
        compacted: compacted
            .into_iter()
            .map(|c| JsBotAiPvpCompactJournalOut {
                orig_idx: c.orig_idx,
                event_type: c.event_type,
                summary: c.summary,
                count: c.count,
                weight: c.weight,
            })
            .collect(),
    }
}

// ============================================================================
// 3. PlayerPartyRaidChatter Bindings
// ============================================================================

#[napi(object)]
pub struct JsBotAiPvpRaidMemberIn {
    pub id: f64,
    pub role: String,
    pub hp_ratio: f64,
    pub mp_ratio: f64,
    pub alive: bool,
    pub has_pvp_threats: bool,
}

#[napi(object)]
pub struct JsBotAiPvpRaidChatterIn {
    pub owner_valid: bool,
    pub has_raid: bool,
    pub raid_boss_id: f64,
    pub raid_selected_at: f64,
    pub raid_last_active_at: Option<f64>,
    pub raid_main_tank_id: f64,
    pub raid_phase: Option<String>,
    pub check_at: f64,
    pub now: f64,
    pub has_state: bool,
    pub state_boss_id: f64,
    pub state_started_at: f64,
    pub state_sequence: u32,
    pub state_next_message_at: f64,
    pub state_lowest_spoken_hp: u32,
    pub state_last_observed_at: f64,
    pub state_last_speaker_id: Option<f64>,
    pub state_victory_at: Option<f64>,
    pub state_victory_speaker_id: Option<f64>,
    pub state_victory_lines: u32,
    pub state_mana_ok_at: Option<f64>,
    pub state_mana_low_at: Option<f64>,
    pub state_tank_at: Option<f64>,
    pub boss_exists: bool,
    pub owner_boss_dist: f64,
    pub boss_dead: bool,
    pub boss_hp_ratio: f64,
    pub boss_dest_id: f64,
    pub participated: bool,
    pub owner_alive: bool,
    pub owner_id: f64,
    pub owner_role: String,
    pub owner_hp_ratio: f64,
    pub owner_has_pvp_threats: bool,
    pub speakers: Vec<JsBotAiPvpRaidMemberIn>,
    pub rand_draw: f64,
}

#[napi(object)]
pub struct JsBotAiPvpRaidChatterOut {
    pub handled: bool,
    pub clear_state: bool,
    pub init_state: bool,
    pub update_check_at: bool,
    pub next_check_at: f64,
    pub state_last_observed_at: f64,
    pub state_next_message_at: f64,
    pub state_lowest_spoken_hp: u32,
    pub state_victory_at: Option<f64>,
    pub should_send: bool,
    pub speaker_idx: u32,
    pub topic: String,
    pub hp_arg: Option<u32>,
    pub is_victory: bool,
    pub priority: String,
    pub announce_key: String,
    pub next_message_after_send: f64,
    pub status_key: Option<String>,
}

#[napi]
pub fn bot_ai_pvp_raid_chatter_step(input: JsBotAiPvpRaidChatterIn) -> JsBotAiPvpRaidChatterOut {
    let out = raid_chatter_step(&RaidChatterInput {
        owner_valid: input.owner_valid,
        has_raid: input.has_raid,
        raid_boss_id: input.raid_boss_id,
        raid_selected_at: input.raid_selected_at,
        raid_last_active_at: input.raid_last_active_at,
        raid_main_tank_id: input.raid_main_tank_id,
        raid_phase: input.raid_phase.unwrap_or_default(),
        check_at: input.check_at,
        now: input.now,
        has_state: input.has_state,
        state_boss_id: input.state_boss_id,
        state_started_at: input.state_started_at,
        state_sequence: input.state_sequence,
        state_next_message_at: input.state_next_message_at,
        state_lowest_spoken_hp: input.state_lowest_spoken_hp,
        state_last_observed_at: input.state_last_observed_at,
        state_last_speaker_id: input.state_last_speaker_id,
        state_victory_at: input.state_victory_at,
        state_victory_speaker_id: input.state_victory_speaker_id,
        state_victory_lines: input.state_victory_lines,
        state_mana_ok_at: input.state_mana_ok_at,
        state_mana_low_at: input.state_mana_low_at,
        state_tank_at: input.state_tank_at,
        boss_exists: input.boss_exists,
        owner_boss_dist: input.owner_boss_dist,
        boss_dead: input.boss_dead,
        boss_hp_ratio: input.boss_hp_ratio,
        boss_dest_id: input.boss_dest_id,
        participated: input.participated,
        owner_alive: input.owner_alive,
        owner_id: input.owner_id,
        owner_role: input.owner_role,
        owner_hp_ratio: input.owner_hp_ratio,
        owner_has_pvp_threats: input.owner_has_pvp_threats,
        speakers: input
            .speakers
            .into_iter()
            .map(|m| RaidMemberSnap {
                id: m.id,
                role: m.role,
                hp_ratio: m.hp_ratio,
                mp_ratio: m.mp_ratio,
                alive: m.alive,
                has_pvp_threats: m.has_pvp_threats,
            })
            .collect(),
        rand_draw: input.rand_draw,
    });
    JsBotAiPvpRaidChatterOut {
        handled: out.handled,
        clear_state: out.clear_state,
        init_state: out.init_state,
        update_check_at: out.update_check_at,
        next_check_at: out.next_check_at,
        state_last_observed_at: out.state_last_observed_at,
        state_next_message_at: out.state_next_message_at,
        state_lowest_spoken_hp: out.state_lowest_spoken_hp,
        state_victory_at: out.state_victory_at,
        should_send: out.should_send,
        speaker_idx: out.speaker_idx,
        topic: out.topic,
        hp_arg: out.hp_arg,
        is_victory: out.is_victory,
        priority: out.priority,
        announce_key: out.announce_key,
        next_message_after_send: out.next_message_after_send,
        status_key: out.status_key,
    }
}

// ============================================================================
// 4. ClanDialogueService Bindings
// ============================================================================

#[napi(object)]
pub struct JsBotAiPvpClanJoinMetaOut {
    pub action: String,
    pub server_applied: bool,
    pub ok: bool,
    pub reason: Option<String>,
    pub outcome: Option<String>,
    pub effect: Option<String>,
}

#[napi(object)]
pub struct JsBotAiPvpClanRouteIn {
    pub selection_candidate_id: Option<f64>,
    pub selection_status: Option<String>,
    pub selection_reason: Option<String>,
    pub routed_called: bool,
    pub routed_ok: bool,
    pub routed_route: Option<String>,
    pub routed_candidate_id: Option<f64>,
    pub spokesperson_id: Option<f64>,
    pub candidate_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsBotAiPvpClanRouteOut {
    pub early_none: bool,
    pub clarify: bool,
    pub candidate_id: f64,
}

#[napi(object)]
pub struct JsBotAiPvpClanConvIn {
    pub clan_id: f64,
    pub pending: u32,
    pub updated_at: f64,
}

#[napi(object)]
pub struct JsBotAiPvpClanConvOut {
    pub expired_clan_ids: Vec<f64>,
    pub evict_idle_clan_id: Option<f64>,
    pub busy: bool,
}

#[napi]
pub fn bot_ai_pvp_clan_system_prompt(style_prefix: String, can_look_around: bool) -> String {
    clan_system_prompt(&style_prefix, can_look_around)
}

#[napi]
pub fn bot_ai_pvp_clan_round_action_enum(
    is_final: bool,
    round: u32,
    can_read: bool,
    read_actions: Vec<String>,
) -> Vec<String> {
    clan_round_action_enum(is_final, round, can_read, &read_actions)
}

#[napi]
pub fn bot_ai_pvp_clan_join_meta(
    applied: bool,
    reason: Option<String>,
    outcome: Option<String>,
    effect: Option<String>,
) -> JsBotAiPvpClanJoinMetaOut {
    let out = clan_join_meta(
        applied,
        reason.as_deref(),
        outcome.as_deref(),
        effect.as_deref(),
    );
    JsBotAiPvpClanJoinMetaOut {
        action: out.action,
        server_applied: out.server_applied,
        ok: out.ok,
        reason: out.reason,
        outcome: out.outcome,
        effect: out.effect,
    }
}

#[napi]
pub fn bot_ai_pvp_clan_select_route(input: JsBotAiPvpClanRouteIn) -> JsBotAiPvpClanRouteOut {
    let out = clan_select_route(&ClanRouteInput {
        selection_candidate_id: input.selection_candidate_id,
        selection_status: input.selection_status,
        selection_reason: input.selection_reason,
        routed_called: input.routed_called,
        routed_ok: input.routed_ok,
        routed_route: input.routed_route,
        routed_candidate_id: input.routed_candidate_id,
        spokesperson_id: input.spokesperson_id,
        candidate_ids: input.candidate_ids,
    });
    JsBotAiPvpClanRouteOut {
        early_none: out.early_none,
        clarify: out.clarify,
        candidate_id: out.candidate_id,
    }
}

#[napi]
pub fn bot_ai_pvp_clan_evict_conversations(
    entries: Vec<JsBotAiPvpClanConvIn>,
    has_current: bool,
    current_pending: u32,
    now: f64,
) -> JsBotAiPvpClanConvOut {
    let converted: Vec<ClanConvEntry> = entries
        .into_iter()
        .map(|e| ClanConvEntry {
            clan_id: e.clan_id,
            pending: e.pending,
            updated_at: e.updated_at,
        })
        .collect();
    let out = clan_evict_conversations(&converted, has_current, current_pending, now);
    JsBotAiPvpClanConvOut {
        expired_clan_ids: out.expired_clan_ids,
        evict_idle_clan_id: out.evict_idle_clan_id,
        busy: out.busy,
    }
}
