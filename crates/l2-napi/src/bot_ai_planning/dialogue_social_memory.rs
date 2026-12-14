//! Thin Node-API adapters for `l2_bot_ai_planning_core::dialogue_social_memory`.
//! Uses `thread_local!` engines matching JS module-isolate scope with bounded maps/queues.

use l2_bot_ai_planning_core::dialogue_social_memory::{
    self as core, ClanChatEngine, ClanGoalInput, ClanHelpState, ClanJoinState, ClanQueueEntry,
    ClanTaskState, EquipmentRowKey, JournalEngine, JournalEvent, JournalPreparedRecord,
    JournalRecordInput, JournalSearchInput, ReactionActorInput, ReactionScene, ReactionsEngine,
    RelationInput, ReplySegment,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;
use std::cell::RefCell;
use std::collections::VecDeque;

#[derive(Default)]
struct SocialEngines {
    journal: JournalEngine,
    reactions: ReactionsEngine,
    clan_chat: ClanChatEngine,
}

thread_local! {
    static SOCIAL_ENGINES: RefCell<SocialEngines> = RefCell::new(SocialEngines::default());
}

// ---------------------------------------------------------------------------
// 1. Speech Language (`BotSpeechLanguage`)
// ---------------------------------------------------------------------------

#[napi]
pub fn bot_ai_plan_social_speech_intent_text(
    language: String,
    text: String,
    addressee: Option<String>,
) -> String {
    core::speech_intent_text(&language, &text, addressee.as_deref().unwrap_or(""))
}

#[napi]
pub fn bot_ai_plan_social_speech_format_template(line: String, values: Vec<String>) -> String {
    core::format_speech_template(&line, &values)
}

// ---------------------------------------------------------------------------
// 2. Event Journal (`BotEventJournal`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsJournalConstants {
    pub default_limit: u32,
    pub default_coalesce_window_ms: f64,
    pub max_summary_chars: u32,
    pub max_meta_chars: u32,
}

#[napi(object)]
pub struct JsJournalRecordInput {
    pub bot_id: f64,
    pub player_id: Option<f64>,
    pub event_type: String,
    pub summary: String,
    pub weight: Option<f64>,
    pub dedupe_key: Option<String>,
    pub coalesce_window_ms: Option<f64>,
    pub created_at: Option<f64>,
    pub now_ms: f64,
    pub meta_json: Option<String>,
    pub participant_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsJournalPreparedRecord {
    pub ok: bool,
    pub reason: Option<String>,
    pub bot_id: f64,
    pub player_id: Option<f64>,
    pub event_type: String,
    pub summary: String,
    pub weight: f64,
    pub dedupe_key: Option<String>,
    pub coalesce_window_ms: f64,
    pub created_at: f64,
    pub meta_json: Option<String>,
    pub db_meta_json: Option<String>,
    pub participant_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsJournalEvent {
    pub id: f64,
    pub player_id: Option<f64>,
    pub bot_id: f64,
    pub event_type: String,
    pub summary: String,
    pub weight: f64,
    pub dedupe_key: Option<String>,
    pub count: f64,
    pub created_at: f64,
    pub updated_at: f64,
    pub meta_json: Option<String>,
}

#[napi(object)]
pub struct JsJournalSearchInput {
    pub bot_id: f64,
    pub player_id: Option<f64>,
    pub query: Option<String>,
    pub limit: Option<f64>,
    pub combat_kind: Option<String>,
    pub include_combat: bool,
    pub since: Option<f64>,
    pub before: Option<f64>,
    pub with_participant: Option<f64>,
    pub match_participant_names: bool,
}

#[napi(object)]
pub struct JsJournalSearchPlan {
    pub bot_id: f64,
    pub player_id: Option<f64>,
    pub count: u32,
    pub needle: String,
    pub escaped_like: String,
    pub participant: Option<f64>,
    pub types: Vec<String>,
    pub include_combat: bool,
    pub has_name_matches: bool,
    pub pvp_event_type: String,
    pub since: f64,
    pub before: f64,
}

#[napi(object)]
pub struct JsJournalRawRow {
    pub id: f64,
    pub player_id: Option<f64>,
    pub bot_id: f64,
    pub event_type: String,
    pub summary: String,
    pub weight: Option<f64>,
    pub dedupe_key: Option<String>,
    pub count: Option<f64>,
    pub created_at: f64,
    pub updated_at: f64,
    pub meta_json: Option<String>,
}

fn to_js_journal_event(e: JournalEvent) -> JsJournalEvent {
    JsJournalEvent {
        id: e.id as f64,
        player_id: e.player_id.map(|v| v as f64),
        bot_id: e.bot_id as f64,
        event_type: e.event_type,
        summary: e.summary,
        weight: e.weight as f64,
        dedupe_key: e.dedupe_key,
        count: e.count as f64,
        created_at: e.created_at,
        updated_at: e.updated_at,
        meta_json: e.meta_json,
    }
}

fn to_core_prepared(p: &JsJournalPreparedRecord) -> JournalPreparedRecord {
    JournalPreparedRecord {
        ok: p.ok,
        reason: p.reason.clone(),
        bot_id: p.bot_id as i64,
        player_id: p.player_id.map(|v| v as i64),
        event_type: p.event_type.clone(),
        summary: p.summary.clone(),
        weight: p.weight as i64,
        dedupe_key: p.dedupe_key.clone(),
        coalesce_window_ms: p.coalesce_window_ms,
        created_at: p.created_at,
        meta_json: p.meta_json.clone(),
        db_meta_json: p.db_meta_json.clone(),
        participant_ids: p
            .participant_ids
            .iter()
            .filter(|v| v.is_finite() && **v > 0.0)
            .map(|v| *v as i64)
            .collect(),
    }
}

fn to_core_search(input: &JsJournalSearchInput) -> JournalSearchInput {
    JournalSearchInput {
        bot_id: input.bot_id,
        player_id: input.player_id,
        query: input.query.clone(),
        limit: input.limit,
        combat_kind: input.combat_kind.clone(),
        include_combat: input.include_combat,
        since: input.since,
        before: input.before,
        with_participant: input.with_participant,
        match_participant_names: input.match_participant_names,
    }
}

#[napi]
pub fn bot_ai_plan_social_journal_constants() -> JsJournalConstants {
    JsJournalConstants {
        default_limit: core::JOURNAL_DEFAULT_LIMIT as u32,
        default_coalesce_window_ms: core::JOURNAL_DEFAULT_COALESCE_WINDOW_MS,
        max_summary_chars: core::JOURNAL_MAX_SUMMARY_CHARS as u32,
        max_meta_chars: core::JOURNAL_MAX_META_CHARS as u32,
    }
}

#[napi]
pub fn bot_ai_plan_social_journal_prepare_record(
    input: JsJournalRecordInput,
) -> JsJournalPreparedRecord {
    let rec = core::prepare_journal_record(&JournalRecordInput {
        bot_id: input.bot_id,
        player_id: input.player_id,
        event_type: input.event_type,
        summary: input.summary,
        weight: input.weight,
        dedupe_key: input.dedupe_key,
        coalesce_window_ms: input.coalesce_window_ms,
        created_at: input.created_at,
        now_ms: input.now_ms,
        meta_json: input.meta_json,
        participant_ids: input.participant_ids,
    });
    JsJournalPreparedRecord {
        ok: rec.ok,
        reason: rec.reason,
        bot_id: rec.bot_id as f64,
        player_id: rec.player_id.map(|v| v as f64),
        event_type: rec.event_type,
        summary: rec.summary,
        weight: rec.weight as f64,
        dedupe_key: rec.dedupe_key,
        coalesce_window_ms: rec.coalesce_window_ms,
        created_at: rec.created_at,
        meta_json: rec.meta_json,
        db_meta_json: rec.db_meta_json,
        participant_ids: rec.participant_ids.into_iter().map(|v| v as f64).collect(),
    }
}

#[napi]
pub fn bot_ai_plan_social_journal_try_coalesce_memory(
    input: JsJournalPreparedRecord,
) -> Option<JsJournalEvent> {
    let rec = to_core_prepared(&input);
    SOCIAL_ENGINES.with(|e| e.borrow_mut().journal.try_coalesce_memory(&rec))
        .map(to_js_journal_event)
}

#[napi]
pub fn bot_ai_plan_social_journal_push_memory(input: JsJournalPreparedRecord) -> JsJournalEvent {
    let rec = to_core_prepared(&input);
    let ev = SOCIAL_ENGINES.with(|e| e.borrow_mut().journal.push_memory(&rec));
    to_js_journal_event(ev)
}

#[napi(object)]
pub struct JsJournalBeginOut {
    pub prep: JsJournalPreparedRecord,
    pub coalesced_event: Option<JsJournalEvent>,
}

#[napi]
pub fn bot_ai_plan_social_journal_begin_record(
    input: JsJournalRecordInput,
) -> JsJournalBeginOut {
    let core_in = JournalRecordInput {
        bot_id: input.bot_id,
        player_id: input.player_id,
        event_type: input.event_type,
        summary: input.summary,
        weight: input.weight,
        dedupe_key: input.dedupe_key,
        coalesce_window_ms: input.coalesce_window_ms,
        created_at: input.created_at,
        now_ms: input.now_ms,
        meta_json: input.meta_json,
        participant_ids: input.participant_ids,
    };
    let (rec, coalesced) = SOCIAL_ENGINES.with(|e| e.borrow_mut().journal.begin_record(&core_in));
    JsJournalBeginOut {
        prep: JsJournalPreparedRecord {
            ok: rec.ok,
            reason: rec.reason,
            bot_id: rec.bot_id as f64,
            player_id: rec.player_id.map(|v| v as f64),
            event_type: rec.event_type,
            summary: rec.summary,
            weight: rec.weight as f64,
            dedupe_key: rec.dedupe_key,
            coalesce_window_ms: rec.coalesce_window_ms,
            created_at: rec.created_at,
            meta_json: rec.meta_json,
            db_meta_json: rec.db_meta_json,
            participant_ids: rec.participant_ids.into_iter().map(|v| v as f64).collect(),
        },
        coalesced_event: coalesced.map(to_js_journal_event),
    }
}

#[napi]
pub fn bot_ai_plan_social_journal_commit_pending_memory() -> Option<JsJournalEvent> {
    SOCIAL_ENGINES
        .with(|e| e.borrow_mut().journal.commit_pending_memory())
        .map(to_js_journal_event)
}

#[napi]
pub fn bot_ai_plan_social_journal_recent_memory(
    bot_id: f64,
    player_id: Option<f64>,
    limit: Option<f64>,
) -> Vec<JsJournalEvent> {
    SOCIAL_ENGINES
        .with(|e| e.borrow().journal.recent_memory(bot_id, player_id, limit))
        .into_iter()
        .map(to_js_journal_event)
        .collect()
}

#[napi]
pub fn bot_ai_plan_social_journal_search_plan(
    input: JsJournalSearchInput,
) -> JsJournalSearchPlan {
    let p = core::build_journal_search_plan(&to_core_search(&input));
    JsJournalSearchPlan {
        bot_id: p.bot_id as f64,
        player_id: p.player_id.map(|v| v as f64),
        count: p.count,
        needle: p.needle,
        escaped_like: p.escaped_like,
        participant: p.participant.map(|v| v as f64),
        types: p.types,
        include_combat: p.include_combat,
        has_name_matches: p.has_name_matches,
        pvp_event_type: p.pvp_event_type,
        since: p.since,
        before: p.before,
    }
}

#[napi]
pub fn bot_ai_plan_social_journal_search_memory(
    input: JsJournalSearchInput,
) -> Vec<JsJournalEvent> {
    let s = to_core_search(&input);
    SOCIAL_ENGINES
        .with(|e| e.borrow().journal.search_memory(&s))
        .into_iter()
        .map(to_js_journal_event)
        .collect()
}

#[napi]
pub fn bot_ai_plan_social_journal_normalize_row(row: JsJournalRawRow) -> JsJournalEvent {
    let (et, sm, w, dk, c) = core::normalize_journal_row_fields(
        &row.event_type,
        &row.summary,
        row.weight,
        row.dedupe_key.as_deref(),
        row.count,
    );
    JsJournalEvent {
        id: row.id,
        player_id: row.player_id.filter(|v| v.is_finite() && *v > 0.0 && v.fract() == 0.0),
        bot_id: row.bot_id,
        event_type: et,
        summary: sm,
        weight: w as f64,
        dedupe_key: dk,
        count: c as f64,
        created_at: row.created_at,
        updated_at: row.updated_at,
        meta_json: row.meta_json,
    }
}

#[napi]
pub fn bot_ai_plan_social_journal_reset_memory() {
    SOCIAL_ENGINES.with(|e| e.borrow_mut().journal.reset());
}

#[napi]
pub fn bot_ai_plan_social_journal_memory_size() -> u32 {
    SOCIAL_ENGINES.with(|e| e.borrow().journal.size())
}

// ---------------------------------------------------------------------------
// 3. Chat Reactions (`BotChatReactions`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsReactionConstants {
    pub response_window_ms: f64,
    pub max_local_scenes: u32,
    pub local_range: f64,
}

#[napi(object)]
pub struct JsReactionActorInput {
    pub id: f64,
    pub name: String,
    pub has_actor: bool,
    pub phase: String,
    pub activity: String,
    pub hp: f64,
    pub has_travel: bool,
    pub bot_session: bool,
    pub account_id: String,
    pub ai_active: bool,
    pub is_online: bool,
    pub party_companion: bool,
    pub has_follow_player: bool,
    pub in_conversation: bool,
    pub chat_arrival_active: bool,
    pub active_trade: bool,
    pub active_negotiation: bool,
    pub is_dead: bool,
    pub state_dead: bool,
    pub state_hits: bool,
    pub state_casts: bool,
    pub plan: String,
}

#[napi(object)]
pub struct JsReactionScene {
    pub scene_id: u32,
    pub channel: String,
    pub topic: String,
    pub opener_id: f64,
    pub opener_name: String,
    pub has_source_actor: bool,
    pub started_at: f64,
    pub due_at: f64,
    pub expires_at: f64,
    pub responder_id: Option<f64>,
    pub has_responder_actor: bool,
    pub close_text: Option<String>,
}

#[napi(object)]
pub struct JsReactionOpenInput {
    pub channel: String,
    pub topic_or_key: String,
    pub opener_id: f64,
    pub opener_name: String,
    pub has_source_actor: bool,
    pub now: f64,
    pub enabled: bool,
    pub chance: f64,
    pub rng_chance: f64,
    pub rng_delay: f64,
}

#[napi(object)]
pub struct JsReactionOpenOut {
    pub scene_id: Option<u32>,
    pub removed_scene_ids: Vec<u32>,
}

#[napi(object)]
pub struct JsReactionBusyOut {
    pub busy: bool,
    pub removed_scene_ids: Vec<u32>,
}

#[napi(object)]
pub struct JsReactionPeekGlobalOut {
    pub scene: Option<JsReactionScene>,
    pub removed_scene_ids: Vec<u32>,
}

#[napi(object)]
pub struct JsReactionListLocalOut {
    pub scenes: Vec<JsReactionScene>,
    pub removed_scene_ids: Vec<u32>,
}

#[napi(object)]
pub struct JsReactionSnapshotOut {
    pub global: bool,
    pub local: u32,
    pub removed_scene_ids: Vec<u32>,
}

fn to_js_reaction_scene(s: ReactionScene) -> JsReactionScene {
    JsReactionScene {
        scene_id: s.scene_id,
        channel: s.channel,
        topic: s.topic,
        opener_id: s.opener_id,
        opener_name: s.opener_name,
        has_source_actor: s.has_source_actor,
        started_at: s.started_at,
        due_at: s.due_at,
        expires_at: s.expires_at,
        responder_id: s.responder_id,
        has_responder_actor: s.has_responder_actor,
        close_text: s.close_text,
    }
}

#[napi]
pub fn bot_ai_plan_social_reaction_constants() -> JsReactionConstants {
    JsReactionConstants {
        response_window_ms: core::REACTION_RESPONSE_WINDOW_MS,
        max_local_scenes: core::REACTION_MAX_LOCAL_SCENES as u32,
        local_range: core::REACTION_LOCAL_RANGE,
    }
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_ai_plan_social_reaction_eligible_mask(
    id: f64,
    has_name: bool,
    phase: String,
    activity: String,
    hp: f64,
    mask: u32,
    account_id: String,
    plan: String,
) -> bool {
    core::reaction_eligible_mask(id, has_name, &phase, &activity, hp, mask, &account_id, &plan)
}

#[napi]
pub fn bot_ai_plan_social_reaction_eligible(input: JsReactionActorInput) -> bool {
    core::reaction_eligible(&ReactionActorInput {
        id: input.id,
        name: input.name,
        has_actor: input.has_actor,
        phase: input.phase,
        activity: input.activity,
        hp: input.hp,
        has_travel: input.has_travel,
        bot_session: input.bot_session,
        account_id: input.account_id,
        ai_active: input.ai_active,
        is_online: input.is_online,
        party_companion: input.party_companion,
        has_follow_player: input.has_follow_player,
        in_conversation: input.in_conversation,
        chat_arrival_active: input.chat_arrival_active,
        active_trade: input.active_trade,
        active_negotiation: input.active_negotiation,
        is_dead: input.is_dead,
        state_dead: input.state_dead,
        state_hits: input.state_hits,
        state_casts: input.state_casts,
        plan: input.plan,
    })
}

#[napi]
pub fn bot_ai_plan_social_reaction_nearby(
    ax: f64,
    ay: f64,
    az: f64,
    bx: f64,
    by: f64,
    bz: f64,
) -> bool {
    core::reaction_nearby(ax, ay, az, bx, by, bz)
}

#[napi]
pub fn bot_ai_plan_social_reaction_is_busy(
    source_id: f64,
    now: f64,
    enabled: bool,
    except_scene_id: Option<u32>,
) -> JsReactionBusyOut {
    let (busy, removed_scene_ids) =
        SOCIAL_ENGINES.with(|e| e.borrow_mut().reactions.is_busy(source_id, now, enabled, except_scene_id));
    JsReactionBusyOut {
        busy,
        removed_scene_ids,
    }
}

#[napi]
pub fn bot_ai_plan_social_reaction_open_scene(input: JsReactionOpenInput) -> JsReactionOpenOut {
    let (scene_id, removed_scene_ids) = SOCIAL_ENGINES.with(|e| {
        e.borrow_mut().reactions.open_scene(
            &input.channel,
            &input.topic_or_key,
            input.opener_id,
            &input.opener_name,
            input.has_source_actor,
            input.now,
            input.enabled,
            input.chance,
            input.rng_chance,
            input.rng_delay,
        )
    });
    JsReactionOpenOut {
        scene_id,
        removed_scene_ids,
    }
}

#[napi]
pub fn bot_ai_plan_social_reaction_peek_global(
    now: f64,
    enabled: bool,
) -> JsReactionPeekGlobalOut {
    let (scene, removed_scene_ids) =
        SOCIAL_ENGINES.with(|e| e.borrow_mut().reactions.peek_global(now, enabled));
    JsReactionPeekGlobalOut {
        scene: scene.map(to_js_reaction_scene),
        removed_scene_ids,
    }
}

#[napi]
pub fn bot_ai_plan_social_reaction_clear_global() -> Option<u32> {
    SOCIAL_ENGINES.with(|e| e.borrow_mut().reactions.clear_global())
}

#[napi]
pub fn bot_ai_plan_social_reaction_commit_global_reply(
    scene_id: u32,
    responder_id: f64,
    has_responder_actor: bool,
    close_text: String,
    now: f64,
    keep_open: bool,
    rng_delay: f64,
) -> Option<u32> {
    SOCIAL_ENGINES.with(|e| {
        e.borrow_mut().reactions.commit_global_reply(
            scene_id,
            responder_id,
            has_responder_actor,
            close_text,
            now,
            keep_open,
            rng_delay,
        )
    })
}

#[napi]
pub fn bot_ai_plan_social_reaction_list_local(
    now: f64,
    enabled: bool,
) -> JsReactionListLocalOut {
    let (scenes, removed_scene_ids) =
        SOCIAL_ENGINES.with(|e| e.borrow_mut().reactions.list_local(now, enabled));
    JsReactionListLocalOut {
        scenes: scenes.into_iter().map(to_js_reaction_scene).collect(),
        removed_scene_ids,
    }
}

#[napi]
pub fn bot_ai_plan_social_reaction_remove_local(scene_id: u32) -> bool {
    SOCIAL_ENGINES.with(|e| e.borrow_mut().reactions.remove_local(scene_id))
}

#[napi]
pub fn bot_ai_plan_social_reaction_commit_local_reply(
    scene_id: u32,
    responder_id: f64,
    close_text: String,
    now: f64,
    keep_open: bool,
    rng_delay: f64,
) -> bool {
    SOCIAL_ENGINES.with(|e| {
        e.borrow_mut().reactions.commit_local_reply(
            scene_id,
            responder_id,
            close_text,
            now,
            keep_open,
            rng_delay,
        )
    })
}

#[napi]
pub fn bot_ai_plan_social_reaction_cancel(source_id: f64) -> Vec<u32> {
    SOCIAL_ENGINES.with(|e| e.borrow_mut().reactions.cancel(source_id))
}

#[napi]
pub fn bot_ai_plan_social_reaction_snapshot(
    now: f64,
    enabled: bool,
) -> JsReactionSnapshotOut {
    let (global, local, removed_scene_ids) =
        SOCIAL_ENGINES.with(|e| e.borrow_mut().reactions.snapshot(now, enabled));
    JsReactionSnapshotOut {
        global,
        local,
        removed_scene_ids,
    }
}

#[napi]
pub fn bot_ai_plan_social_reaction_reset() {
    SOCIAL_ENGINES.with(|e| e.borrow_mut().reactions.reset());
}

// ---------------------------------------------------------------------------
// 4. Clan Chat (`BotClanChat`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsClanConstants {
    pub death_window_ms: f64,
    pub event_cooldown_ms: f64,
    pub queue_ttl_ms: f64,
    pub max_pending: u32,
    pub max_clans: u32,
}

#[napi(object)]
pub struct JsClanJoinState {
    pub newcomer_id: f64,
    pub name: String,
    pub replies: Vec<f64>,
    pub texts: Vec<String>,
}

#[napi(object)]
pub struct JsClanHelpState {
    pub helper_id: f64,
    pub requester_id: f64,
    pub party_id: String,
    pub clan_id: f64,
}

#[napi(object)]
pub struct JsClanTaskState {
    pub party_id: String,
    pub clan_id: f64,
    pub goal_key: String,
    pub members: Vec<f64>,
}

#[napi(object)]
pub struct JsClanEnqueueInput {
    pub clan_id: f64,
    pub source_id: f64,
    pub topic: String,
    pub values_item: Option<String>,
    pub values_level: Option<f64>,
    pub values_name: Option<String>,
    pub event_key: String,
    pub now: f64,
    pub goal: Option<String>,
    pub join: Option<JsClanJoinState>,
    pub help: Option<JsClanHelpState>,
    pub task: Option<JsClanTaskState>,
}

#[napi(object)]
pub struct JsClanEnqueueOut {
    pub seq: Option<u32>,
    pub removed_seqs: Vec<u32>,
}

#[napi(object)]
pub struct JsClanQueueEntry {
    pub seq: u32,
    pub source_id: f64,
    pub topic: String,
    pub values_item: Option<String>,
    pub values_level: Option<f64>,
    pub values_name: Option<String>,
    pub key: String,
    pub at: f64,
    pub goal: Option<String>,
    pub join: Option<JsClanJoinState>,
    pub help: Option<JsClanHelpState>,
    pub task: Option<JsClanTaskState>,
}

#[napi(object)]
pub struct JsClanFlushBegin {
    pub run: bool,
    pub clan_ids: Vec<f64>,
    pub cleared_seqs: Vec<u32>,
}

#[napi(object)]
pub struct JsClanPopOut {
    pub entry: Option<JsClanQueueEntry>,
    pub expired_seqs: Vec<u32>,
}

#[napi(object)]
pub struct JsClanFinishInput {
    pub clan_id: f64,
    pub entry: JsClanQueueEntry,
    pub delivered: bool,
    pub text: Option<String>,
    pub min_interval_ms: f64,
    pub rng: f64,
    pub now: f64,
}

#[napi(object)]
pub struct JsClanSnapshot {
    pub clans: u32,
    pub pending: u32,
    pub history: u32,
    pub deaths: u32,
}

fn to_core_entry(e: JsClanQueueEntry) -> ClanQueueEntry {
    ClanQueueEntry {
        seq: e.seq,
        source_id: e.source_id,
        topic: e.topic,
        values_item: e.values_item,
        values_level: e.values_level,
        values_name: e.values_name,
        key: e.key,
        at: e.at,
        goal: e.goal,
        join: e.join.map(|j| ClanJoinState {
            newcomer_id: j.newcomer_id,
            name: j.name,
            replies: VecDeque::from(j.replies),
            texts: j.texts,
        }),
        help: e.help.map(|h| ClanHelpState {
            helper_id: h.helper_id,
            requester_id: h.requester_id,
            party_id: h.party_id,
            clan_id: h.clan_id,
        }),
        task: e.task.map(|t| ClanTaskState {
            party_id: t.party_id,
            clan_id: t.clan_id,
            goal_key: t.goal_key,
            members: t.members,
        }),
    }
}

fn to_js_entry(e: ClanQueueEntry) -> JsClanQueueEntry {
    JsClanQueueEntry {
        seq: e.seq,
        source_id: e.source_id,
        topic: e.topic,
        values_item: e.values_item,
        values_level: e.values_level,
        values_name: e.values_name,
        key: e.key,
        at: e.at,
        goal: e.goal,
        join: e.join.map(|j| JsClanJoinState {
            newcomer_id: j.newcomer_id,
            name: j.name,
            replies: j.replies.into_iter().collect(),
            texts: j.texts,
        }),
        help: e.help.map(|h| JsClanHelpState {
            helper_id: h.helper_id,
            requester_id: h.requester_id,
            party_id: h.party_id,
            clan_id: h.clan_id,
        }),
        task: e.task.map(|t| JsClanTaskState {
            party_id: t.party_id,
            clan_id: t.clan_id,
            goal_key: t.goal_key,
            members: t.members,
        }),
    }
}

#[napi]
pub fn bot_ai_plan_social_clan_constants() -> JsClanConstants {
    JsClanConstants {
        death_window_ms: core::CLAN_DEATH_WINDOW_MS,
        event_cooldown_ms: core::CLAN_EVENT_COOLDOWN_MS,
        queue_ttl_ms: core::CLAN_QUEUE_TTL_MS,
        max_pending: core::CLAN_MAX_PENDING as u32,
        max_clans: core::CLAN_MAX_CLANS as u32,
    }
}

#[napi]
pub fn bot_ai_plan_social_clan_sanitize_item_name(
    raw: Option<String>,
    is_routine: bool,
) -> String {
    core::clan_sanitize_item_name(raw.as_deref(), is_routine)
}

#[napi(object)]
pub struct JsClanGoalPlanInput {
    pub goal_type: Option<String>,
    pub item_id: Option<f64>,
    pub item_name: Option<String>,
    pub level: Option<f64>,
    pub source_level: f64,
    pub prev_goal_type: Option<String>,
    pub prev_item_id: Option<f64>,
    pub prev_item_name: Option<String>,
    pub prev_level: Option<f64>,
    pub is_routine: bool,
    pub prev_is_routine: bool,
    pub sanitized_item: String,
}

#[napi(object)]
pub struct JsClanGoalPlanOut {
    pub ok: bool,
    pub topic: String,
    pub event_key: String,
    pub goal_key: String,
    pub item: Option<String>,
    pub level: Option<f64>,
}

#[napi]
pub fn bot_ai_plan_social_clan_plan_goal(input: JsClanGoalPlanInput) -> JsClanGoalPlanOut {
    let r = core::clan_plan_goal(
        input.goal_type.as_deref(),
        input.item_id,
        input.item_name.as_deref(),
        input.level,
        input.source_level,
        input.prev_goal_type.as_deref(),
        input.prev_item_id,
        input.prev_item_name.as_deref(),
        input.prev_level,
        input.is_routine,
        input.prev_is_routine,
        &input.sanitized_item,
    );
    JsClanGoalPlanOut {
        ok: r.ok,
        topic: r.topic,
        event_key: r.event_key,
        goal_key: r.goal_key,
        item: r.item,
        level: r.level,
    }
}

#[napi]
pub fn bot_ai_plan_social_clan_pick_weighted_indices(
    weights: Vec<f64>,
    rng_count: f64,
    rng_picks: Vec<f64>,
) -> Vec<u32> {
    core::clan_pick_weighted_indices(&weights, rng_count, &rng_picks)
}

#[napi]
pub fn bot_ai_plan_social_clan_goal_key(
    goal_type: Option<String>,
    item_id: Option<f64>,
    item_name: Option<String>,
    level: Option<f64>,
    is_routine: bool,
) -> String {
    core::clan_goal_key(
        goal_type.as_deref(),
        item_id,
        item_name.as_deref(),
        level,
        is_routine,
    )
}

#[napi]
pub fn bot_ai_plan_social_clan_enqueue(input: JsClanEnqueueInput) -> JsClanEnqueueOut {
    let clan_id = if input.clan_id.is_finite() {
        input.clan_id as i64
    } else {
        0
    };
    let (seq, removed_seqs) = SOCIAL_ENGINES.with(|e| {
        e.borrow_mut().clan_chat.enqueue(
            clan_id,
            input.source_id,
            input.topic,
            input.values_item,
            input.values_level,
            input.values_name,
            &input.event_key,
            input.now,
            input.goal,
            input.join.map(|j| ClanJoinState {
                newcomer_id: j.newcomer_id,
                name: j.name,
                replies: VecDeque::from(j.replies),
                texts: j.texts,
            }),
            input.help.map(|h| ClanHelpState {
                helper_id: h.helper_id,
                requester_id: h.requester_id,
                party_id: h.party_id,
                clan_id: h.clan_id,
            }),
            input.task.map(|t| ClanTaskState {
                party_id: t.party_id,
                clan_id: t.clan_id,
                goal_key: t.goal_key,
                members: t.members,
            }),
        )
    });
    JsClanEnqueueOut { seq, removed_seqs }
}

#[napi]
pub fn bot_ai_plan_social_clan_record_death(char_id: f64, token: String, now: f64) -> bool {
    let cid = if char_id.is_finite() { char_id as i64 } else { 0 };
    SOCIAL_ENGINES.with(|e| e.borrow_mut().clan_chat.record_death(cid, &token, now))
}

#[napi]
pub fn bot_ai_plan_social_clan_should_flush(
    now: f64,
    immediate: bool,
    enabled: bool,
) -> JsClanFlushBegin {
    let (run, clan_ids, cleared_seqs) =
        SOCIAL_ENGINES.with(|e| e.borrow_mut().clan_chat.should_flush(now, immediate, enabled));
    JsClanFlushBegin {
        run,
        clan_ids: clan_ids.into_iter().map(|v| v as f64).collect(),
        cleared_seqs,
    }
}

#[napi]
pub fn bot_ai_plan_social_clan_pop_entry(clan_id: f64, now: f64) -> JsClanPopOut {
    let cid = if clan_id.is_finite() { clan_id as i64 } else { 0 };
    let (entry, expired_seqs) =
        SOCIAL_ENGINES.with(|e| e.borrow_mut().clan_chat.pop_entry(cid, now));
    JsClanPopOut {
        entry: entry.map(to_js_entry),
        expired_seqs,
    }
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_ai_plan_social_clan_finish_in_flight(
    clan_id: f64,
    seq: u32,
    remaining_replies: Option<Vec<f64>>,
    delivered: bool,
    text: Option<String>,
    min_interval_ms: f64,
    rng: f64,
    now: f64,
) -> bool {
    let cid = if clan_id.is_finite() { clan_id as i64 } else { 0 };
    SOCIAL_ENGINES.with(|e| {
        e.borrow_mut().clan_chat.finish_in_flight(
            cid,
            seq,
            remaining_replies,
            delivered,
            text,
            min_interval_ms,
            rng,
            now,
        )
    })
}

#[napi]
pub fn bot_ai_plan_social_clan_drop_in_flight(seq: u32) {
    SOCIAL_ENGINES.with(|e| e.borrow_mut().clan_chat.drop_in_flight(seq));
}

#[napi]
pub fn bot_ai_plan_social_clan_finish_entry(input: JsClanFinishInput) -> bool {
    let cid = if input.clan_id.is_finite() {
        input.clan_id as i64
    } else {
        0
    };
    let entry = to_core_entry(input.entry);
    SOCIAL_ENGINES.with(|e| {
        e.borrow_mut().clan_chat.finish_entry(
            cid,
            entry,
            input.delivered,
            input.text,
            input.min_interval_ms,
            input.rng,
            input.now,
        )
    })
}

#[napi]
pub fn bot_ai_plan_social_clan_prune_queue(clan_id: f64, now: f64) {
    let cid = if clan_id.is_finite() { clan_id as i64 } else { 0 };
    SOCIAL_ENGINES.with(|e| e.borrow_mut().clan_chat.prune_queue(cid, now));
}

#[napi]
pub fn bot_ai_plan_social_clan_snapshot() -> JsClanSnapshot {
    let (clans, pending, history, deaths) =
        SOCIAL_ENGINES.with(|e| e.borrow().clan_chat.snapshot());
    JsClanSnapshot {
        clans,
        pending,
        history,
        deaths,
    }
}

#[napi]
pub fn bot_ai_plan_social_clan_reset() {
    SOCIAL_ENGINES.with(|e| e.borrow_mut().clan_chat.reset());
}

// ---------------------------------------------------------------------------
// 5. Dialogue Knowledge (`BotDialogueKnowledge`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsDescriptor {
    pub action: String,
    pub description: String,
}

#[napi(object)]
pub struct JsKnowledgeConfig {
    pub page_size: u32,
    pub remote_actions: Vec<String>,
    pub actions: Vec<String>,
    pub topics: Vec<String>,
    pub descriptors: Vec<JsDescriptor>,
    pub grounding_prompt: String,
}

#[napi(object)]
pub struct JsPageKey {
    pub name: String,
    pub id_str: String,
}

#[napi(object)]
pub struct JsPagedIndices {
    pub page: u32,
    pub total: u32,
    pub has_more: bool,
    pub indices: Vec<u32>,
}

#[napi(object)]
pub struct JsEquipmentRowKey {
    pub name: String,
    pub id_str: String,
    pub slot: Option<f64>,
    pub kind: String,
}

#[napi(object)]
pub struct JsEquipmentPageOut {
    pub available_total: u32,
    pub page: u32,
    pub total: u32,
    pub has_more: bool,
    pub indices: Vec<u32>,
}

#[napi(object)]
pub struct JsSelfContextFlags {
    pub wants_equipment: bool,
    pub wants_relationships: bool,
}

#[napi(object)]
pub struct JsClanGoalInput {
    pub goal_type: String,
    pub status: String,
    pub progress: f64,
    pub required: f64,
    pub goal_key: Option<String>,
    pub target_item_name: Option<String>,
    pub target_item_id: Option<f64>,
    pub target_level: Option<f64>,
    pub target_npc_id: Option<f64>,
    pub target_npc_name: Option<String>,
    pub target_member_id: Option<f64>,
    pub plan_source_id: Option<f64>,
    pub plan_kind: Option<String>,
    pub plan_beneficiary_id: Option<f64>,
    pub plan_reason_code: Option<String>,
    pub first_reason_code: Option<String>,
    pub assigned_member_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsClanGoalsInput {
    pub goals: Vec<JsClanGoalInput>,
    pub clan_id: f64,
    pub char_id: f64,
    pub obj_goal_key: Option<String>,
    pub obj_clan_id: Option<f64>,
    pub obj_status: Option<String>,
    pub obj_source_kind: Option<String>,
    pub gear_goal_key: Option<String>,
    pub gear_clan_id: Option<f64>,
    pub gear_status: Option<String>,
    pub gear_strategy: Option<String>,
}

#[napi(object)]
pub struct JsClanGoalAssignment {
    pub role: String,
    pub task: Option<String>,
}

#[napi(object)]
pub struct JsClanGoalOut {
    pub goal_type: String,
    pub status: String,
    pub progress: f64,
    pub required: f64,
    pub item_name: Option<String>,
    pub item_id: Option<f64>,
    pub target_member_level: Option<f64>,
    pub target_level: Option<f64>,
    pub npc_id: Option<f64>,
    pub npc_name: Option<String>,
    pub approach: Option<String>,
    pub reason: Option<String>,
    pub assignment: Option<JsClanGoalAssignment>,
}

#[napi(object)]
pub struct JsGoalMaterialReq {
    pub self_id: f64,
    pub amount: f64,
}

#[napi(object)]
pub struct JsGoalBagEntry {
    pub self_id: f64,
    pub amount: f64,
}

#[napi(object)]
pub struct JsGoalMaterialOut {
    pub self_id: f64,
    pub required: f64,
    pub in_bag: Option<f64>,
    pub missing_from_bag: Option<f64>,
}

#[napi(object)]
pub struct JsGoalMaterialsOut {
    pub materials: Vec<JsGoalMaterialOut>,
    pub material_types: u32,
}

#[napi(object)]
pub struct JsRelationInput {
    pub kind: String,
    pub target_id: f64,
    pub affinity: f64,
    pub trust: f64,
    pub hostility: f64,
    pub familiarity: f64,
    pub at: f64,
}

#[napi(object)]
pub struct JsRelationFilteredItem {
    pub orig_idx: u32,
    pub relationship: String,
}

#[napi(object)]
pub struct JsRelationFilterOut {
    pub items: Vec<JsRelationFilteredItem>,
    pub named_search: bool,
}

#[napi(object)]
pub struct JsReadDecision {
    pub action: String,
    pub topic: Option<String>,
    pub query: Option<String>,
    pub direct_answer: bool,
    pub answer_only: bool,
}

#[napi(object)]
pub struct JsRecallPlan {
    pub combat_kind: Option<String>,
    pub primary_query: String,
    pub fallback_query: Option<String>,
    pub since: Option<f64>,
    pub before: Option<f64>,
    pub limit: Option<u32>,
    pub with_participant: Option<f64>,
    pub direct: bool,
    pub remember_when_empty: bool,
}

#[napi(object)]
pub struct JsKillPair {
    pub killer_id: f64,
    pub victim_id: f64,
}

#[napi(object)]
pub struct JsPvpOutcomeEval {
    pub bot_side: i32,
    pub result_for_bot: String,
    pub retreating_side: Option<String>,
}

#[napi(object)]
pub struct JsGoalReplyMaterial {
    pub name: String,
    pub in_bag: f64,
    pub required: f64,
    pub missing_from_bag: Option<f64>,
}

#[napi(object)]
pub struct JsGoalReplyInput {
    pub target_name: Option<String>,
    pub goal_status: Option<String>,
    pub errand_item_name: Option<String>,
    pub materials: Vec<JsGoalReplyMaterial>,
    pub activity_blocker: Option<String>,
    pub message: String,
}

#[napi(object)]
pub struct JsInvReplyRow {
    pub name: String,
    pub count: Option<f64>,
}

#[napi(object)]
pub struct JsCombatReplyInput {
    pub is_raid: bool,
    pub outcome: Option<String>,
    pub boss_name: Option<String>,
    pub defeated_by_bot_party: Option<bool>,
    pub speaker_participation_confirmed: bool,
    pub allies: Vec<String>,
    pub opponents: Vec<String>,
    pub retreating_side: Option<String>,
    pub scope: Option<String>,
    pub result_for_bot: Option<String>,
    pub query: String,
    pub public_chat: bool,
}

#[napi(object)]
pub struct JsReplySegment {
    pub literal: Option<String>,
    pub template: Option<String>,
    pub args: Vec<String>,
}

fn to_js_segments(segs: Vec<ReplySegment>) -> Vec<JsReplySegment> {
    segs.into_iter()
        .map(|s| JsReplySegment {
            literal: s.literal,
            template: s.template,
            args: s.args,
        })
        .collect()
}

#[napi]
pub fn bot_ai_plan_social_knowledge_config() -> JsKnowledgeConfig {
    JsKnowledgeConfig {
        page_size: core::KNOWLEDGE_PAGE_SIZE as u32,
        remote_actions: core::knowledge_remote_actions()
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        actions: core::knowledge_actions()
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        topics: core::knowledge_topics()
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        descriptors: core::knowledge_descriptors()
            .iter()
            .map(|(a, d)| JsDescriptor {
                action: (*a).to_string(),
                description: (*d).to_string(),
            })
            .collect(),
        grounding_prompt: core::KNOWLEDGE_GROUNDING_PROMPT.to_string(),
    }
}

#[napi]
pub fn bot_ai_plan_social_page_indices(
    keys: Vec<JsPageKey>,
    query: Option<String>,
    page: Option<f64>,
) -> JsPagedIndices {
    let pairs: Vec<(String, String)> = keys.into_iter().map(|k| (k.name, k.id_str)).collect();
    let p = core::page_indices(&pairs, query.as_deref(), page);
    JsPagedIndices {
        page: p.page,
        total: p.total,
        has_more: p.has_more,
        indices: p.indices,
    }
}

#[napi]
pub fn bot_ai_plan_social_equipment_page(
    rows: Vec<JsEquipmentRowKey>,
    query: Option<String>,
    page: Option<f64>,
) -> JsEquipmentPageOut {
    let keys: Vec<EquipmentRowKey> = rows
        .into_iter()
        .map(|r| EquipmentRowKey {
            name: r.name,
            id_str: r.id_str,
            slot: r.slot,
            kind: r.kind,
        })
        .collect();
    let (available_total, paged) = core::equipment_page_indices(&keys, query.as_deref(), page);
    JsEquipmentPageOut {
        available_total,
        page: paged.page,
        total: paged.total,
        has_more: paged.has_more,
        indices: paged.indices,
    }
}

#[napi]
pub fn bot_ai_plan_social_self_context_flags(
    text: String,
    recent_player_turns: Vec<String>,
) -> JsSelfContextFlags {
    JsSelfContextFlags {
        wants_equipment: core::wants_equipment(&text)
            || core::is_equipment_followup(&text, &recent_player_turns),
        wants_relationships: core::wants_relationships(&text),
    }
}

#[napi]
pub fn bot_ai_plan_social_clan_goals(input: JsClanGoalsInput) -> Vec<JsClanGoalOut> {
    let goals: Vec<ClanGoalInput> = input
        .goals
        .into_iter()
        .map(|g| ClanGoalInput {
            goal_type: g.goal_type,
            status: g.status,
            progress: g.progress,
            required: g.required,
            goal_key: g.goal_key,
            target_item_name: g.target_item_name,
            target_item_id: g.target_item_id,
            target_level: g.target_level,
            target_npc_id: g.target_npc_id,
            target_npc_name: g.target_npc_name,
            target_member_id: g.target_member_id,
            plan_source_id: g.plan_source_id,
            plan_kind: g.plan_kind,
            plan_beneficiary_id: g.plan_beneficiary_id,
            plan_reason_code: g.plan_reason_code,
            first_reason_code: g.first_reason_code,
            assigned_member_ids: g.assigned_member_ids,
        })
        .collect();
    core::build_clan_goals(
        &goals,
        input.clan_id,
        input.char_id,
        input.obj_goal_key.as_deref(),
        input.obj_clan_id,
        input.obj_status.as_deref(),
        input.obj_source_kind.as_deref(),
        input.gear_goal_key.as_deref(),
        input.gear_clan_id,
        input.gear_status.as_deref(),
        input.gear_strategy.as_deref(),
    )
    .into_iter()
    .map(|g| JsClanGoalOut {
        goal_type: g.goal_type,
        status: g.status,
        progress: g.progress,
        required: g.required,
        item_name: g.item_name,
        item_id: g.item_id,
        target_member_level: g.target_member_level,
        target_level: g.target_level,
        npc_id: g.npc_id,
        npc_name: g.npc_name,
        approach: g.approach,
        reason: g.reason,
        assignment: g.assignment.map(|a| JsClanGoalAssignment {
            role: a.role,
            task: a.task,
        }),
    })
    .collect()
}

#[napi]
pub fn bot_ai_plan_social_aggregate_goal_materials(
    materials: Vec<JsGoalMaterialReq>,
    bag_entries: Vec<JsGoalBagEntry>,
    has_inventory: bool,
) -> JsGoalMaterialsOut {
    let reqs: Vec<(f64, f64)> = materials.into_iter().map(|m| (m.self_id, m.amount)).collect();
    let bags: Vec<(f64, f64)> = bag_entries
        .into_iter()
        .map(|b| (b.self_id, b.amount))
        .collect();
    let (items, total) = core::aggregate_goal_materials(&reqs, &bags, has_inventory);
    JsGoalMaterialsOut {
        materials: items
            .into_iter()
            .map(|m| JsGoalMaterialOut {
                self_id: m.self_id,
                required: m.required,
                in_bag: m.in_bag,
                missing_from_bag: m.missing_from_bag,
            })
            .collect(),
        material_types: total as u32,
    }
}

#[napi]
pub fn bot_ai_plan_social_filter_relationships(
    relations: Vec<JsRelationInput>,
    query_lower_trimmed: String,
    direct_answer: bool,
) -> JsRelationFilterOut {
    let rels: Vec<RelationInput> = relations
        .into_iter()
        .map(|r| RelationInput {
            kind: r.kind,
            target_id: r.target_id,
            affinity: r.affinity,
            trust: r.trust,
            hostility: r.hostility,
            familiarity: r.familiarity,
            at: r.at,
        })
        .collect();
    let (items, named_search) =
        core::filter_sort_relationships(&rels, &query_lower_trimmed, direct_answer);
    JsRelationFilterOut {
        items: items
            .into_iter()
            .map(|it| JsRelationFilteredItem {
                orig_idx: it.orig_idx,
                relationship: it.relationship.to_string(),
            })
            .collect(),
        named_search,
    }
}

#[napi]
pub fn bot_ai_plan_social_read_for_question(message: String) -> Option<JsReadDecision> {
    core::read_for_question(&message).map(|d| JsReadDecision {
        action: d.action.to_string(),
        topic: d.topic.map(|t| t.to_string()),
        query: d.query,
        direct_answer: d.direct_answer,
        answer_only: d.answer_only,
    })
}

#[napi]
pub fn bot_ai_plan_social_recall_plan(
    decision_query: String,
    player_message: String,
    direct_answer: bool,
    player_id: Option<f64>,
    today_start: f64,
    yesterday_start: f64,
) -> JsRecallPlan {
    let p = core::build_recall_plan(
        &decision_query,
        &player_message,
        direct_answer,
        player_id,
        today_start,
        yesterday_start,
    );
    JsRecallPlan {
        combat_kind: p.combat_kind,
        primary_query: p.primary_query,
        fallback_query: p.fallback_query,
        since: p.since,
        before: p.before,
        limit: p.limit,
        with_participant: p.with_participant,
        direct: p.direct,
        remember_when_empty: p.remember_when_empty,
    }
}

#[napi]
pub fn bot_ai_plan_social_preview_participants(
    participant_ids: Vec<f64>,
    matched_ids: Vec<f64>,
    sides: Option<Vec<Vec<f64>>>,
    kills: Vec<JsKillPair>,
    bot_id: f64,
    player_id: Option<f64>,
) -> Vec<f64> {
    let kpairs: Vec<(f64, f64)> = kills
        .into_iter()
        .map(|k| (k.killer_id, k.victim_id))
        .collect();
    core::preview_participants(
        &participant_ids,
        &matched_ids,
        sides.as_deref(),
        &kpairs,
        bot_id,
        player_id,
    )
}

#[napi]
pub fn bot_ai_plan_social_eval_pvp_outcome(
    sides: Vec<Vec<f64>>,
    bot_id: f64,
    scope: String,
    outcome: String,
    losing_side: Option<i32>,
) -> JsPvpOutcomeEval {
    let ev = core::eval_pvp_outcome(&sides, bot_id, &scope, &outcome, losing_side);
    JsPvpOutcomeEval {
        bot_side: ev.bot_side,
        result_for_bot: ev.result_for_bot.to_string(),
        retreating_side: ev.retreating_side.map(|s| s.to_string()),
    }
}

#[napi]
pub fn bot_ai_plan_social_goal_reply(input: JsGoalReplyInput) -> Vec<JsReplySegment> {
    let mats: Vec<(String, f64, f64, Option<f64>)> = input
        .materials
        .into_iter()
        .map(|m| (m.name, m.in_bag, m.required, m.missing_from_bag))
        .collect();
    to_js_segments(core::goal_reply_segments(
        input.target_name.as_deref(),
        input.goal_status.as_deref(),
        input.errand_item_name.as_deref(),
        &mats,
        input.activity_blocker.as_deref(),
        &input.message,
    ))
}

#[napi]
pub fn bot_ai_plan_social_inventory_reply(
    ok: bool,
    has_more: bool,
    rows: Vec<JsInvReplyRow>,
    query: String,
) -> Vec<JsReplySegment> {
    let r: Vec<(String, Option<f64>)> = rows.into_iter().map(|row| (row.name, row.count)).collect();
    to_js_segments(core::inventory_reply_segments(ok, has_more, &r, &query))
}

#[napi]
pub fn bot_ai_plan_social_relationship_reply(
    reason: Option<String>,
    relationship: Option<String>,
    reason_types: Vec<String>,
    message: String,
) -> Vec<JsReplySegment> {
    to_js_segments(core::relationship_reply_segments(
        reason.as_deref(),
        relationship.as_deref(),
        &reason_types,
        &message,
    ))
}

#[napi]
pub fn bot_ai_plan_social_combat_reply(input: JsCombatReplyInput) -> Vec<JsReplySegment> {
    to_js_segments(core::combat_reply_segments(
        input.is_raid,
        input.outcome.as_deref(),
        input.boss_name.as_deref(),
        input.defeated_by_bot_party,
        input.speaker_participation_confirmed,
        &input.allies,
        &input.opponents,
        input.retreating_side.as_deref(),
        input.scope.as_deref(),
        input.result_for_bot.as_deref(),
        &input.query,
        input.public_chat,
    ))
}

#[napi(object)]
pub struct JsLookupPrecheck {
    pub current_page: u32,
    pub query: String,
    pub entity_id: Option<f64>,
    pub list_kind: Option<String>,
    pub needs_item_resolve: bool,
    pub error_reason: Option<String>,
}

#[napi]
pub fn bot_ai_plan_social_lookup_precheck(
    topic: String,
    entity_id: f64,
    query: Option<String>,
    page: Option<f64>,
) -> JsLookupPrecheck {
    let r = core::lookup_precheck(&topic, entity_id, query.as_deref(), page);
    JsLookupPrecheck {
        current_page: r.current_page,
        query: r.query,
        entity_id: r.entity_id,
        list_kind: r.list_kind,
        needs_item_resolve: r.needs_item_resolve,
        error_reason: r.error_reason,
    }
}

#[napi]
pub fn bot_ai_plan_social_observation_evidence_template(evidence: String) -> String {
    core::observation_evidence_template(&evidence).to_string()
}

// ---------------------------------------------------------------------------
// 6. Chat Location (`BotChatLocation`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsLocationPoint {
    pub loc_x: f64,
    pub loc_y: f64,
}

#[napi]
pub fn bot_ai_plan_social_location_clean_name(raw: Option<String>) -> String {
    core::location_clean_name(raw.as_deref())
}

#[napi]
pub fn bot_ai_plan_social_location_landmark_dir(dx: f64, dy: f64) -> Option<String> {
    core::location_landmark_direction(dx, dy).map(|s| s.to_string())
}

#[napi]
pub fn bot_ai_plan_social_location_parse_cell(
    spot_id: String,
    cell_size: f64,
) -> Option<JsLocationPoint> {
    core::location_parse_cell_center(&spot_id, cell_size)
        .map(|(loc_x, loc_y)| JsLocationPoint { loc_x, loc_y })
}

// Keep unused napi prelude import satisfied when Result isn't needed explicitly.
#[allow(dead_code)]
fn _napi_err(msg: &str) -> Error {
    Error::from_reason(msg.to_string())
}
