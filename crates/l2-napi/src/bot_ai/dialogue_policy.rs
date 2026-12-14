//! Worker-safe Node-API bindings for `l2_bot_ai_core::dialogue_policy`.

use l2_bot_ai_core::dialogue_policy::{
    self, ChatterBudgetEngine, ConvSessionIn, DispatcherEngine, FeedbackEngine, FeedbackOutcomeIn,
    LearningNpcIn, LearningStageRow, PartyChatEventIn, RouterCandidateIn, RouterTurnIn,
    ServiceIdentityEngine, VoiceEngine, VoiceTemplateIn, VoiceTraits,
};
use napi_derive::napi;

// ============================================================================
// 1. BotChatText
// ============================================================================

#[napi]
pub fn bot_ai_dialogue_chat_text_normalize(text: Option<String>) -> String {
    dialogue_policy::chat_text_normalize(text.as_deref().unwrap_or(""))
}

#[napi]
pub fn bot_ai_dialogue_chat_text_split_for_tell(
    text: Option<String>,
    limit: Option<f64>,
    max_lines: Option<f64>,
) -> Vec<String> {
    dialogue_policy::chat_text_split_for_tell(text.as_deref().unwrap_or(""), limit, max_lines)
}

// ============================================================================
// 2. BotDialogueStyle
// ============================================================================

#[napi]
pub fn bot_ai_dialogue_style(speech_language: Option<String>) -> String {
    dialogue_policy::dialogue_style(speech_language.as_deref())
}

// ============================================================================
// 3. BotServiceIdentity
// ============================================================================

#[napi]
pub struct BotAiDialogueServiceIdentityEngine {
    inner: ServiceIdentityEngine,
}

#[napi]
pub fn bot_ai_dialogue_service_identity_create(
    names: Vec<String>,
) -> BotAiDialogueServiceIdentityEngine {
    BotAiDialogueServiceIdentityEngine {
        inner: ServiceIdentityEngine::new(&names),
    }
}

#[napi]
impl BotAiDialogueServiceIdentityEngine {
    #[napi]
    pub fn is_configured_merchant(&self, name: String) -> bool {
        self.inner.is_configured_merchant(&name)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn is_static_service(
        &self,
        static_service: bool,
        name: String,
        has_craft_marker: bool,
        plan: Option<String>,
        has_cold_market: bool,
        has_cold_craft: bool,
        has_cold_life: bool,
    ) -> bool {
        self.inner.is_static_service(
            static_service,
            &name,
            has_craft_marker,
            plan.as_deref(),
            has_cold_market,
            has_cold_craft,
            has_cold_life,
        )
    }
}

// ============================================================================
// 4. BotActionFeedback
// ============================================================================

#[napi(object)]
pub struct BotAiDialogueFeedbackOutcomeIn {
    pub damage: f64,
    pub heal: f64,
    pub mp_restore: f64,
    pub cp_restore: f64,
    pub cp_damage: f64,
    pub aggro_damage: f64,
    pub aggro_reduction: f64,
    pub sp_reward: f64,
    pub has_effect: bool,
    pub has_self_effect: bool,
    pub has_summon: bool,
    pub resurrected: bool,
    pub pulled: bool,
    pub aggro_removed: bool,
    pub charges: f64,
    pub cancelled_len: u32,
    pub created_items_len: u32,
}

#[napi]
pub fn bot_ai_dialogue_feedback_is_effective(outcome: BotAiDialogueFeedbackOutcomeIn) -> bool {
    dialogue_policy::feedback_is_effective(&FeedbackOutcomeIn {
        damage: outcome.damage,
        heal: outcome.heal,
        mp_restore: outcome.mp_restore,
        cp_restore: outcome.cp_restore,
        cp_damage: outcome.cp_damage,
        aggro_damage: outcome.aggro_damage,
        aggro_reduction: outcome.aggro_reduction,
        sp_reward: outcome.sp_reward,
        has_effect: outcome.has_effect,
        has_self_effect: outcome.has_self_effect,
        has_summon: outcome.has_summon,
        resurrected: outcome.resurrected,
        pulled: outcome.pulled,
        aggro_removed: outcome.aggro_removed,
        charges: outcome.charges,
        cancelled_len: outcome.cancelled_len,
        created_items_len: outcome.created_items_len,
    })
}

#[napi]
pub struct BotAiDialogueFeedbackEngine {
    inner: FeedbackEngine,
}

#[napi]
pub fn bot_ai_dialogue_feedback_create() -> BotAiDialogueFeedbackEngine {
    BotAiDialogueFeedbackEngine {
        inner: FeedbackEngine::new(),
    }
}

#[napi]
impl BotAiDialogueFeedbackEngine {
    #[napi]
    pub fn record(&mut self, actor_token: u32, key: String, rejected: bool, now: f64) {
        self.inner.record(actor_token, &key, rejected, now);
    }

    #[napi]
    pub fn has_failures(&self, actor_token: u32) -> bool {
        self.inner.has_failures(actor_token)
    }

    #[napi]
    pub fn blocked(&self, actor_token: u32, key: String, now: f64) -> bool {
        self.inner.blocked(actor_token, &key, now)
    }
}

// ============================================================================
// 5. BotChatterBudget
// ============================================================================

#[napi]
pub struct BotAiDialogueBudgetEngine {
    inner: ChatterBudgetEngine,
}

#[napi]
pub fn bot_ai_dialogue_budget_create() -> BotAiDialogueBudgetEngine {
    BotAiDialogueBudgetEngine {
        inner: ChatterBudgetEngine::new(),
    }
}

#[napi]
impl BotAiDialogueBudgetEngine {
    #[napi]
    pub fn can_send(
        &mut self,
        speaker_id: String,
        has_point: bool,
        x: f64,
        y: f64,
        key: String,
        now: f64,
    ) -> bool {
        self.inner
            .can_send(&speaker_id, has_point, x, y, &key, now)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        speaker_id: String,
        has_point: bool,
        x: f64,
        y: f64,
        key: String,
        now: f64,
        reply: bool,
    ) {
        self.inner
            .record(&speaker_id, has_point, x, y, &key, now, reply);
    }

    #[napi]
    pub fn can_reply(&self, speaker_id: String, now: f64) -> bool {
        self.inner.can_reply(&speaker_id, now)
    }

    #[napi]
    pub fn record_speaker(&mut self, speaker_id: String, now: f64) {
        self.inner.record_speaker(&speaker_id, now);
    }

    #[napi]
    pub fn reset(&mut self) {
        self.inner.reset();
    }
}

// ============================================================================
// 6. BotDialogueParty
// ============================================================================

#[napi]
pub fn bot_ai_dialogue_party_is_candidate_request(text: String) -> bool {
    dialogue_policy::party_is_candidate_request(&text)
}

#[napi]
pub fn bot_ai_dialogue_party_is_request(text: String) -> bool {
    dialogue_policy::party_is_request(&text)
}

#[napi]
pub fn bot_ai_dialogue_party_is_arrival_request(text: String) -> bool {
    dialogue_policy::party_is_arrival_request(&text)
}

#[napi]
pub fn bot_ai_dialogue_party_should_check(
    text: String,
    party_intent: Option<String>,
    reply: Option<String>,
) -> bool {
    dialogue_policy::party_should_check(&text, party_intent.as_deref(), reply.as_deref())
}

#[napi]
pub fn bot_ai_dialogue_party_wants_level(text: String) -> bool {
    dialogue_policy::party_wants_level(&text)
}

// ============================================================================
// 7. BotChatVoice
// ============================================================================

#[napi(object)]
pub struct BotAiDialogueVoiceTraitsIn {
    pub sociability: f64,
    pub empathy: f64,
    pub assertiveness: f64,
    pub caution: f64,
    pub ambition: f64,
    pub resilience: f64,
    pub commitment: f64,
}

fn traits_from_js(t: BotAiDialogueVoiceTraitsIn) -> VoiceTraits {
    VoiceTraits {
        sociability: t.sociability,
        empathy: t.empathy,
        assertiveness: t.assertiveness,
        caution: t.caution,
        ambition: t.ambition,
        resilience: t.resilience,
        commitment: t.commitment,
    }
}

#[napi(object)]
pub struct BotAiDialogueVoiceTemplateIn {
    pub style: String,
    pub raw_template: String,
    pub localized_template: String,
}

#[napi(object)]
pub struct BotAiDialogueVoiceValueIn {
    pub key: String,
    pub value: String,
}

#[napi]
pub fn bot_ai_dialogue_voice_style_weight(
    traits: BotAiDialogueVoiceTraitsIn,
    primary_drive: Option<String>,
    style: String,
) -> f64 {
    dialogue_policy::voice_style_weight(traits_from_js(traits), primary_drive.as_deref(), &style)
}

#[napi]
pub fn bot_ai_dialogue_voice_topic_weight(
    traits: BotAiDialogueVoiceTraitsIn,
    primary_drive: Option<String>,
    topic: String,
) -> f64 {
    dialogue_policy::voice_topic_weight(traits_from_js(traits), primary_drive.as_deref(), &topic)
}

#[napi]
pub fn bot_ai_dialogue_voice_initiation(traits: BotAiDialogueVoiceTraitsIn) -> f64 {
    dialogue_policy::voice_initiation(traits_from_js(traits))
}

#[napi]
pub fn bot_ai_dialogue_voice_close_chance(traits: BotAiDialogueVoiceTraitsIn) -> f64 {
    dialogue_policy::voice_close_chance(traits_from_js(traits))
}

#[napi]
pub fn bot_ai_dialogue_voice_willing_to_reply(
    character_id: f64,
    opener_id: String,
    started_at: String,
    channel: String,
    topic: String,
    traits: BotAiDialogueVoiceTraitsIn,
) -> bool {
    dialogue_policy::voice_willing_to_reply(
        character_id,
        &opener_id,
        &started_at,
        &channel,
        &topic,
        traits_from_js(traits),
    )
}

#[napi]
pub struct BotAiDialogueVoiceEngine {
    inner: VoiceEngine,
}

#[napi]
pub fn bot_ai_dialogue_voice_create() -> BotAiDialogueVoiceEngine {
    BotAiDialogueVoiceEngine {
        inner: VoiceEngine::new(),
    }
}

#[napi]
impl BotAiDialogueVoiceEngine {
    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn select_line(
        &mut self,
        key: String,
        templates: Vec<BotAiDialogueVoiceTemplateIn>,
        traits: BotAiDialogueVoiceTraitsIn,
        primary_drive: Option<String>,
        values: Vec<BotAiDialogueVoiceValueIn>,
        excluded: Vec<String>,
        roll_unit: f64,
    ) -> String {
        let core_templates: Vec<VoiceTemplateIn> = templates
            .into_iter()
            .map(|t| VoiceTemplateIn {
                style: t.style,
                raw_template: t.raw_template,
                localized_template: t.localized_template,
            })
            .collect();
        let core_values: Vec<(String, String)> =
            values.into_iter().map(|v| (v.key, v.value)).collect();
        self.inner.select_line(
            &key,
            &core_templates,
            traits_from_js(traits),
            primary_drive.as_deref(),
            &core_values,
            &excluded,
            roll_unit,
        )
    }

    #[napi]
    pub fn snapshot_count(&self) -> u32 {
        self.inner.snapshot_count()
    }

    #[napi]
    pub fn reset(&mut self) {
        self.inner.reset();
    }
}

// ============================================================================
// 8. KnowledgeLearning
// ============================================================================

#[napi(object)]
pub struct BotAiDialogueLearningNpcIn {
    pub self_id: f64,
    pub level: f64,
    pub is_monster: bool,
    pub raid_boss: bool,
    pub reward: f64,
}

#[napi(object)]
pub struct BotAiDialogueLearningStageOut {
    pub grade: String,
    pub min_level: u32,
    pub max_level: u32,
    pub kills: u32,
    pub half_life: u32,
}

#[napi(object)]
pub struct BotAiDialogueLearningFloatOut {
    pub ok: bool,
    pub err: Option<String>,
    pub value: f64,
}

#[napi(object)]
pub struct BotAiDialogueLearningStagesOut {
    pub ok: bool,
    pub err: Option<String>,
    pub rows: Vec<BotAiDialogueLearningStageOut>,
}

#[napi(object)]
pub struct BotAiDialogueLearningHalfLifeOut {
    pub ok: bool,
    pub err: Option<String>,
    pub value: u32,
}

#[napi]
pub fn bot_ai_dialogue_learning_learned_error(
    base: f64,
    floor: f64,
    points: f64,
    half_life: f64,
) -> BotAiDialogueLearningFloatOut {
    match dialogue_policy::learning_learned_error(base, floor, points, half_life) {
        Ok(value) => BotAiDialogueLearningFloatOut {
            ok: true,
            err: None,
            value,
        },
        Err(msg) => BotAiDialogueLearningFloatOut {
            ok: false,
            err: Some(msg.to_string()),
            value: 0.0,
        },
    }
}

#[napi]
pub fn bot_ai_dialogue_learning_grade_of_level(level: f64) -> String {
    dialogue_policy::learning_grade_of_level(level).to_string()
}

#[napi]
pub fn bot_ai_dialogue_learning_compute_stages(
    experience: Vec<f64>,
    npcs: Vec<BotAiDialogueLearningNpcIn>,
) -> BotAiDialogueLearningStagesOut {
    let core_npcs: Vec<LearningNpcIn> = npcs
        .into_iter()
        .map(|n| LearningNpcIn {
            self_id: n.self_id,
            level: n.level,
            is_monster: n.is_monster,
            raid_boss: n.raid_boss,
            reward: n.reward,
        })
        .collect();
    match dialogue_policy::learning_compute_stages(&experience, &core_npcs) {
        Ok(rows) => BotAiDialogueLearningStagesOut {
            ok: true,
            err: None,
            rows: rows
                .into_iter()
                .map(|r| BotAiDialogueLearningStageOut {
                    grade: r.grade.to_string(),
                    min_level: r.min_level,
                    max_level: r.max_level,
                    kills: r.kills,
                    half_life: r.half_life,
                })
                .collect(),
        },
        Err(msg) => BotAiDialogueLearningStagesOut {
            ok: false,
            err: Some(msg),
            rows: Vec::new(),
        },
    }
}

fn static_grade(g: &str) -> &'static str {
    match g {
        "none" => "none",
        "d" => "d",
        "c" => "c",
        "b" => "b",
        "a" => "a",
        "s" => "s",
        _ => "",
    }
}

#[napi]
pub fn bot_ai_dialogue_learning_half_life_of(
    stages: Vec<BotAiDialogueLearningStageOut>,
    grade: String,
    domain: String,
) -> BotAiDialogueLearningHalfLifeOut {
    let core_rows: Vec<LearningStageRow> = stages
        .into_iter()
        .map(|r| LearningStageRow {
            grade: static_grade(&r.grade),
            min_level: r.min_level,
            max_level: r.max_level,
            kills: r.kills,
            half_life: r.half_life,
        })
        .collect();
    match dialogue_policy::learning_half_life_of(&core_rows, &grade, &domain) {
        Ok(value) => BotAiDialogueLearningHalfLifeOut {
            ok: true,
            err: None,
            value,
        },
        Err(msg) => BotAiDialogueLearningHalfLifeOut {
            ok: false,
            err: Some(msg.to_string()),
            value: 0,
        },
    }
}

// ============================================================================
// 9. TownChatter
// ============================================================================

#[napi(object)]
pub struct BotAiDialogueTownChooseOut {
    pub selected: String,
    pub next_cursor: Option<u32>,
    pub next_recent: Vec<String>,
}

#[napi]
pub fn bot_ai_dialogue_town_clean_templates(templates: Vec<String>) -> Vec<String> {
    dialogue_policy::town_clean_templates(&templates)
}

#[napi]
pub fn bot_ai_dialogue_town_choose(
    actor_seed: f64,
    has_state: bool,
    cursor_opt: Option<f64>,
    recent: Vec<String>,
    templates: Vec<String>,
) -> BotAiDialogueTownChooseOut {
    let out = dialogue_policy::town_choose(actor_seed, has_state, cursor_opt, &recent, &templates);
    BotAiDialogueTownChooseOut {
        selected: out.selected,
        next_cursor: out.next_cursor,
        next_recent: out.next_recent,
    }
}

#[napi]
pub fn bot_ai_dialogue_town_event_kind(key: String, has_priority: bool) -> i32 {
    dialogue_policy::town_event_kind(&key, has_priority)
}

// ============================================================================
// 10. BotPartyChat
// ============================================================================

#[napi(object)]
pub struct BotAiDialoguePartyChatEventIn {
    pub key: String,
    pub at: f64,
}

#[napi(object)]
pub struct BotAiDialoguePartyChatPrepareOut {
    pub allowed: bool,
    pub next_sequence: u32,
    pub chosen_text: String,
    pub expired_keys: Vec<String>,
}

#[napi]
pub fn bot_ai_dialogue_party_chat_clean(text: Option<String>) -> String {
    dialogue_policy::party_chat_clean(text.as_deref().unwrap_or(""))
}

#[napi]
pub fn bot_ai_dialogue_party_chat_did_land(
    effect: bool,
    resurrected: bool,
    heal: f64,
    mp_restore: f64,
    cp_restore: f64,
) -> bool {
    dialogue_policy::party_chat_did_land(effect, resurrected, heal, mp_restore, cp_restore)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_ai_dialogue_party_chat_prepare(
    events: Vec<BotAiDialoguePartyChatEventIn>,
    last_party_message_at: f64,
    sequence: u32,
    priority: String,
    dedupe_ms: Option<f64>,
    key: String,
    text: Option<String>,
    templates: Vec<String>,
    now: f64,
) -> BotAiDialoguePartyChatPrepareOut {
    let core_events: Vec<PartyChatEventIn> = events
        .into_iter()
        .map(|e| PartyChatEventIn {
            key: e.key,
            at: e.at,
        })
        .collect();
    let out = dialogue_policy::party_chat_prepare(
        &core_events,
        last_party_message_at,
        sequence,
        &priority,
        dedupe_ms,
        &key,
        text.as_deref(),
        &templates,
        now,
    );
    BotAiDialoguePartyChatPrepareOut {
        allowed: out.allowed,
        next_sequence: out.next_sequence,
        chosen_text: out.chosen_text,
        expired_keys: out.expired_keys,
    }
}

// ============================================================================
// 11. PartyLLMRouter
// ============================================================================

#[napi(object)]
pub struct BotAiDialogueRouterTurnIn {
    pub role: String,
    pub bot_id: Option<String>,
    pub name: Option<String>,
    pub text: String,
    pub channel: String,
}

#[napi(object)]
pub struct BotAiDialogueRouterCandidateIn {
    pub id_num: Option<f64>,
    pub id_str: Option<String>,
    pub name: String,
    pub role: String,
    pub companion: bool,
}

#[napi(object)]
pub struct BotAiDialogueRouterTurnOut {
    pub role: String,
    pub bot_id: Option<String>,
    pub name: Option<String>,
    pub text: String,
}

#[napi(object)]
pub struct BotAiDialogueRouterCardOut {
    pub id_num: Option<f64>,
    pub id_str: Option<String>,
    pub name: String,
    pub role: String,
    pub companion: bool,
    pub last_spoke: Option<String>,
}

#[napi(object)]
pub struct BotAiDialogueRouterPromptOut {
    pub group: String,
    pub channel: String,
    pub message: String,
    pub system_prompt: String,
    pub recent_turns: Vec<BotAiDialogueRouterTurnOut>,
    pub cards: Vec<BotAiDialogueRouterCardOut>,
}

#[napi(object)]
pub struct BotAiDialogueRouterNormalizeOut {
    pub ok: bool,
    pub route: String,
    pub candidate_index: Option<u32>,
    pub intent: String,
    pub confidence: f64,
    pub reason: String,
}

#[napi]
pub fn bot_ai_dialogue_router_build_prompt(
    text: String,
    channel: Option<String>,
    recent_turns: Vec<BotAiDialogueRouterTurnIn>,
    candidates: Vec<BotAiDialogueRouterCandidateIn>,
) -> BotAiDialogueRouterPromptOut {
    let core_turns: Vec<RouterTurnIn> = recent_turns
        .into_iter()
        .map(|t| RouterTurnIn {
            role: t.role,
            bot_id: t.bot_id,
            name: t.name,
            text: t.text,
            channel: t.channel,
        })
        .collect();
    let core_cands: Vec<RouterCandidateIn> = candidates
        .into_iter()
        .map(|c| RouterCandidateIn {
            id_num: c.id_num,
            id_str: c.id_str,
            name: c.name,
            role: c.role,
            companion: c.companion,
        })
        .collect();
    let out = dialogue_policy::router_build_prompt(
        &text,
        channel.as_deref(),
        &core_turns,
        &core_cands,
    );
    BotAiDialogueRouterPromptOut {
        group: out.group,
        channel: out.channel,
        message: out.message,
        system_prompt: out.system_prompt,
        recent_turns: out
            .recent_turns
            .into_iter()
            .map(|t| BotAiDialogueRouterTurnOut {
                role: t.role,
                bot_id: t.bot_id,
                name: t.name,
                text: t.text,
            })
            .collect(),
        cards: out
            .cards
            .into_iter()
            .map(|c| BotAiDialogueRouterCardOut {
                id_num: c.id_num,
                id_str: c.id_str,
                name: c.name,
                role: c.role,
                companion: c.companion,
                last_spoke: c.last_spoke,
            })
            .collect(),
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_ai_dialogue_router_normalize(
    route_in: Option<String>,
    bot_id: Option<f64>,
    intent_in: Option<String>,
    confidence_in: Option<f64>,
    reason_in: Option<String>,
    group: String,
    candidate_ids: Vec<f64>,
) -> BotAiDialogueRouterNormalizeOut {
    let out = dialogue_policy::router_normalize(
        route_in.as_deref(),
        bot_id,
        intent_in.as_deref(),
        confidence_in,
        reason_in.as_deref(),
        &group,
        &candidate_ids,
    );
    BotAiDialogueRouterNormalizeOut {
        ok: out.ok,
        route: out.route,
        candidate_index: out.candidate_index,
        intent: out.intent,
        confidence: out.confidence,
        reason: out.reason,
    }
}

// ============================================================================
// 12. BotConversationService
// ============================================================================

#[napi(object)]
pub struct BotAiDialogueConvSessionIn {
    pub has_session: bool,
    pub has_actor: bool,
    pub account_id: Option<String>,
    pub account_name: Option<String>,
    pub actor_id: f64,
    pub actor_name: Option<String>,
}

fn conv_session_from_js(s: BotAiDialogueConvSessionIn) -> ConvSessionIn {
    ConvSessionIn {
        has_session: s.has_session,
        has_actor: s.has_actor,
        account_id: s.account_id,
        account_name: s.account_name,
        actor_id: s.actor_id,
        actor_name: s.actor_name,
    }
}

#[napi(object)]
pub struct BotAiDialogueConvBeginTurnOut {
    pub ok: bool,
    pub err: Option<String>,
    pub player_id: f64,
    pub bot_id: f64,
    pub channel: String,
    pub turn_id: String,
    pub player_text: String,
}

#[napi(object)]
pub struct BotAiDialogueConvReplyOut {
    pub player_id: f64,
    pub bot_id: f64,
    pub channel: String,
    pub text: String,
}

#[napi]
pub fn bot_ai_dialogue_conv_valid_pair(
    player: BotAiDialogueConvSessionIn,
    bot: BotAiDialogueConvSessionIn,
) -> bool {
    dialogue_policy::conv_valid_pair(&conv_session_from_js(player), &conv_session_from_js(bot))
}

#[napi]
pub fn bot_ai_dialogue_conv_reset_sequence() {
    dialogue_policy::conv_reset_sequence();
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_ai_dialogue_conv_prepare_begin_turn(
    player: BotAiDialogueConvSessionIn,
    bot: BotAiDialogueConvSessionIn,
    channel: Option<String>,
    turn_id: Option<String>,
    text: Option<String>,
    max_text_chars: u32,
    now: f64,
) -> BotAiDialogueConvBeginTurnOut {
    match dialogue_policy::conv_prepare_begin_turn(
        &conv_session_from_js(player),
        &conv_session_from_js(bot),
        channel.as_deref(),
        turn_id.as_deref(),
        text.as_deref(),
        max_text_chars,
        now,
    ) {
        Ok(out) => BotAiDialogueConvBeginTurnOut {
            ok: true,
            err: None,
            player_id: out.player_id,
            bot_id: out.bot_id,
            channel: out.channel,
            turn_id: out.turn_id,
            player_text: out.player_text,
        },
        Err(msg) => BotAiDialogueConvBeginTurnOut {
            ok: false,
            err: Some(msg.to_string()),
            player_id: 0.0,
            bot_id: 0.0,
            channel: String::new(),
            turn_id: String::new(),
            player_text: String::new(),
        },
    }
}

#[napi]
pub fn bot_ai_dialogue_conv_prepare_reply(
    player: BotAiDialogueConvSessionIn,
    bot: BotAiDialogueConvSessionIn,
    channel: Option<String>,
    turn_id: Option<String>,
    text: Option<String>,
    max_text_chars: u32,
) -> Option<BotAiDialogueConvReplyOut> {
    dialogue_policy::conv_prepare_reply(
        &conv_session_from_js(player),
        &conv_session_from_js(bot),
        channel.as_deref(),
        turn_id.as_deref(),
        text.as_deref(),
        max_text_chars,
    )
    .map(|out| BotAiDialogueConvReplyOut {
        player_id: out.player_id,
        bot_id: out.bot_id,
        channel: out.channel,
        text: out.text,
    })
}

// ============================================================================
// 13. HotAiDispatcher
// ============================================================================

#[napi(object)]
pub struct BotAiDialogueDispatcherSnapshotOut {
    pub enabled: bool,
    pub enqueued: f64,
    pub completed: f64,
    pub coalesced: f64,
    pub canceled: f64,
    pub errors: f64,
    pub urgent: f64,
    pub yields: f64,
    pub max_depth: f64,
    pub depth: u32,
    pub urgent_depth: u32,
    pub wait_p95_ms: f64,
    pub wait_max_ms: f64,
    pub run_p95_ms: f64,
    pub run_max_ms: f64,
}

#[napi]
pub struct BotAiDialogueDispatcherEngine {
    inner: DispatcherEngine,
}

#[napi]
pub fn bot_ai_dialogue_dispatcher_create() -> BotAiDialogueDispatcherEngine {
    BotAiDialogueDispatcherEngine {
        inner: DispatcherEngine::new(),
    }
}

#[napi]
impl BotAiDialogueDispatcherEngine {
    #[napi]
    pub fn enqueue(&mut self, id: u32, urgent: bool, now: Option<f64>, diag: bool) -> bool {
        self.inner.enqueue(id, urgent, now, diag)
    }

    #[napi]
    pub fn pop_next(&mut self, now: Option<f64>, diag: bool) -> Option<u32> {
        self.inner.pop_next(now, diag)
    }

    #[napi]
    pub fn finish_task(&mut self, ok: bool, elapsed_ms: Option<f64>, diag: bool) -> bool {
        self.inner.finish_task(ok, elapsed_ms, diag)
    }

    #[napi]
    pub fn cancel(&mut self, id: u32, diag: bool) -> bool {
        self.inner.cancel(id, diag)
    }

    #[napi]
    pub fn has_pending(&self) -> bool {
        self.inner.has_pending()
    }

    #[napi]
    pub fn snapshot(&self, diag: bool) -> BotAiDialogueDispatcherSnapshotOut {
        let s = self.inner.snapshot(diag);
        BotAiDialogueDispatcherSnapshotOut {
            enabled: s.enabled,
            enqueued: s.enqueued as f64,
            completed: s.completed as f64,
            coalesced: s.coalesced as f64,
            canceled: s.canceled as f64,
            errors: s.errors as f64,
            urgent: s.urgent as f64,
            yields: s.yields as f64,
            max_depth: s.max_depth as f64,
            depth: s.depth,
            urgent_depth: s.urgent_depth,
            wait_p95_ms: s.wait_p95_ms,
            wait_max_ms: s.wait_max_ms,
            run_p95_ms: s.run_p95_ms,
            run_max_ms: s.run_max_ms,
        }
    }

    #[napi]
    pub fn reset(&mut self) {
        self.inner.reset();
    }
}
