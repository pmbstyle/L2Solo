//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_party_core::bot_status_brain`.

use l2_bot_party_core::bot_status_brain::{
    self as core, AmbientCandidateInput, AmbientConfigInput, AmbientEligibleInput,
    AmbientMoodInput, AmbientSnapshotFormatInput, ContextItemInput, DecisionSummaryInput,
    GroundLookPostInput, GroundLookPreInput, GroundLookPreVerdict, HuntingBranchInput,
    HuntingBranchVerdict, OccupationVal, ReadyLookInput, SeqValue, StatusClassifyInput,
    StatusSummaryActionScore, StatusSummaryAmbient, StatusSummaryBuild, StatusSummaryInference,
    StatusSummaryInput, StatusSummaryRoleDecision, StatusSummarySocial, SuggestPreambleInput,
    WaitingCheckInput,
};
use napi::bindgen_prelude::*;
use napi::{JsObject, JsUnknown, ValueType};
use napi_derive::napi;

// ---------------------------------------------------------------------------
// 1. BotStatus (`bot_status_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsDecisionSummaryInput {
    pub score_text: Option<String>,
    pub reasons: Vec<String>,
    pub reason: Option<String>,
    pub target_name: Option<String>,
    pub target_id: Option<String>,
    pub skill_name: Option<String>,
    pub skill_id: Option<String>,
    pub action: Option<String>,
    pub threat_name: Option<String>,
    pub threat_id: Option<String>,
}

#[napi(object)]
pub struct JsStatusClassifyInput {
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub base_run_spd: f64,
    pub collective_run_spd: f64,
    pub dead: bool,
    pub has_pvp_defense: bool,
    pub pvp_defense_action: Option<String>,
    pub has_clan_hall_visit: bool,
    pub plan: Option<String>,
    pub resume_after_buff_reason: Option<String>,
    pub has_target: bool,
    pub bot_stay: bool,
    pub needs_rest_both: bool,
    pub needs_rest_hp: bool,
    pub needs_rest_mp: bool,
    pub stuck_ticks: f64,
    pub leader_distance: f64,
    pub no_target_ticks: f64,
    pub debuff_remaining_ms: Vec<f64>,
}

#[napi(object)]
pub struct JsStatusClassifyOutput {
    pub hp_pct: f64,
    pub mp_pct: f64,
    pub speed_multiplier: f64,
    pub mode: String,
    pub intent: String,
    pub blockers: Vec<String>,
    pub debuff_remaining_secs: Vec<f64>,
}

#[napi(object)]
pub struct JsStatusSummarySocial {
    pub player_name: String,
    pub relationship: String,
    pub trust: String,
}

#[napi(object)]
pub struct JsStatusSummaryAmbient {
    pub mood: String,
    pub intent: String,
}

#[napi(object)]
pub struct JsStatusSummaryInference {
    pub requests: String,
    pub max_requests: String,
}

#[napi(object)]
pub struct JsStatusSummaryRoleDecision {
    pub action: String,
    pub reason: String,
}

#[napi(object)]
pub struct JsStatusSummaryActionScore {
    pub head: String,
    pub score: String,
}

#[napi(object)]
pub struct JsStatusSummaryBuild {
    pub grade: String,
    pub weapon: String,
    pub armor: String,
}

#[napi(object)]
pub struct JsStatusSummaryInput {
    pub name: String,
    pub mode: String,
    pub intent: String,
    pub role: String,
    pub hp_pct: f64,
    pub mp_pct: f64,
    pub target_name: Option<String>,
    pub spot_name: Option<String>,
    pub home_region: Option<String>,
    pub home_visitor: bool,
    pub social: Option<JsStatusSummarySocial>,
    pub ambient: Option<JsStatusSummaryAmbient>,
    pub inference: Option<JsStatusSummaryInference>,
    pub role_decision: Option<JsStatusSummaryRoleDecision>,
    pub target_score: Option<String>,
    pub combat: Option<JsStatusSummaryActionScore>,
    pub pvp: Option<JsStatusSummaryActionScore>,
    pub build: Option<JsStatusSummaryBuild>,
    pub path_town: bool,
    pub buffs_refresh: bool,
    pub blockers: Vec<String>,
}

#[napi]
pub fn bot_status_ratio(value: f64, max: f64) -> f64 {
    core::bot_status_ratio(value, max)
}

#[napi]
pub fn bot_status_distance_xy(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    core::bot_status_distance_xy(ax, ay, bx, by)
}

#[napi]
pub fn bot_status_decision_summary(
    decision: Option<JsDecisionSummaryInput>,
    kind: String,
) -> String {
    let mapped = decision.map(|d| DecisionSummaryInput {
        score_text: d.score_text,
        reasons: d.reasons,
        reason: d.reason,
        target_name: d.target_name,
        target_id: d.target_id,
        skill_name: d.skill_name,
        skill_id: d.skill_id,
        action: d.action,
        threat_name: d.threat_name,
        threat_id: d.threat_id,
    });
    core::bot_status_decision_summary(mapped.as_ref(), &kind)
}

#[napi]
pub fn bot_status_classify(input: JsStatusClassifyInput) -> JsStatusClassifyOutput {
    let out = core::bot_status_classify(&StatusClassifyInput {
        hp: input.hp,
        max_hp: input.max_hp,
        mp: input.mp,
        max_mp: input.max_mp,
        base_run_spd: input.base_run_spd,
        collective_run_spd: input.collective_run_spd,
        dead: input.dead,
        has_pvp_defense: input.has_pvp_defense,
        pvp_defense_action: input.pvp_defense_action,
        has_clan_hall_visit: input.has_clan_hall_visit,
        plan: input.plan,
        resume_after_buff_reason: input.resume_after_buff_reason,
        has_target: input.has_target,
        bot_stay: input.bot_stay,
        needs_rest_both: input.needs_rest_both,
        needs_rest_hp: input.needs_rest_hp,
        needs_rest_mp: input.needs_rest_mp,
        stuck_ticks: input.stuck_ticks,
        leader_distance: input.leader_distance,
        no_target_ticks: input.no_target_ticks,
        debuff_remaining_ms: input.debuff_remaining_ms,
    });
    JsStatusClassifyOutput {
        hp_pct: out.hp_pct,
        mp_pct: out.mp_pct,
        speed_multiplier: out.speed_multiplier,
        mode: out.mode,
        intent: out.intent,
        blockers: out.blockers,
        debuff_remaining_secs: out.debuff_remaining_secs,
    }
}

#[napi]
pub fn bot_status_summarize(input: JsStatusSummaryInput) -> String {
    core::bot_status_summarize(&StatusSummaryInput {
        name: input.name,
        mode: input.mode,
        intent: input.intent,
        role: input.role,
        hp_pct: input.hp_pct,
        mp_pct: input.mp_pct,
        target_name: input.target_name,
        spot_name: input.spot_name,
        home_region: input.home_region,
        home_visitor: input.home_visitor,
        social: input.social.map(|s| StatusSummarySocial {
            player_name: s.player_name,
            relationship: s.relationship,
            trust: s.trust,
        }),
        ambient: input.ambient.map(|a| StatusSummaryAmbient {
            mood: a.mood,
            intent: a.intent,
        }),
        inference: input.inference.map(|i| StatusSummaryInference {
            requests: i.requests,
            max_requests: i.max_requests,
        }),
        role_decision: input.role_decision.map(|r| StatusSummaryRoleDecision {
            action: r.action,
            reason: r.reason,
        }),
        target_score: input.target_score,
        combat: input.combat.map(|c| StatusSummaryActionScore {
            head: c.head,
            score: c.score,
        }),
        pvp: input.pvp.map(|p| StatusSummaryActionScore {
            head: p.head,
            score: p.score,
        }),
        build: input.build.map(|b| StatusSummaryBuild {
            grade: b.grade,
            weapon: b.weapon,
            armor: b.armor,
        }),
        path_town: input.path_town,
        buffs_refresh: input.buffs_refresh,
        blockers: input.blockers,
    })
}

// ---------------------------------------------------------------------------
// 2. BotBrainContext (`bot_brain_ctx_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsContextItemInput {
    pub self_id: f64,
    pub equipped: bool,
    pub consumable: bool,
}

#[napi(object)]
pub struct JsContextItemFilterOutput {
    pub indices: Vec<u32>,
    pub truncated: bool,
}

#[napi(object)]
pub struct JsContextSkillFilterOutput {
    pub active_indices: Vec<u32>,
    pub passive_count: u32,
    pub truncated: bool,
}

#[napi]
pub fn bot_brain_ctx_text_requests_inventory(text: String) -> bool {
    core::bot_brain_ctx_text_requests_inventory(&text)
}

#[napi]
pub fn bot_brain_ctx_text_requests_skills(text: String) -> bool {
    core::bot_brain_ctx_text_requests_skills(&text)
}

#[napi]
pub fn bot_brain_ctx_slot_name(slot_id: f64) -> Option<String> {
    core::bot_brain_ctx_slot_name(slot_id).map(str::to_string)
}

#[napi]
pub fn bot_brain_ctx_pct(value: f64) -> f64 {
    core::bot_brain_ctx_pct(value)
}

#[napi]
pub fn bot_brain_ctx_round_distance(distance: f64) -> Option<f64> {
    core::bot_brain_ctx_round_distance(distance)
}

#[napi]
pub fn bot_brain_ctx_filter_notable_items(
    items: Vec<JsContextItemInput>,
    shot_self_id: f64,
    wants_items: bool,
) -> JsContextItemFilterOutput {
    let core_items: Vec<ContextItemInput> = items
        .into_iter()
        .map(|i| ContextItemInput {
            self_id: i.self_id,
            equipped: i.equipped,
            consumable: i.consumable,
        })
        .collect();
    let out = core::bot_brain_ctx_filter_notable_items(&core_items, shot_self_id, wants_items);
    JsContextItemFilterOutput {
        indices: out.indices,
        truncated: out.truncated,
    }
}

#[napi]
pub fn bot_brain_ctx_filter_skills(
    passives: Vec<bool>,
    wants_skills: bool,
) -> JsContextSkillFilterOutput {
    let out = core::bot_brain_ctx_filter_skills(&passives, wants_skills);
    JsContextSkillFilterOutput {
        active_indices: out.active_indices,
        passive_count: out.passive_count,
        truncated: out.truncated,
    }
}

// ---------------------------------------------------------------------------
// 3. BotDecisionService (`bot_decision_svc_*`)
// ---------------------------------------------------------------------------

fn read_occupation_val(obj: &JsObject, key: &str) -> Result<OccupationVal> {
    let val: JsUnknown = obj.get_named_property(key)?;
    match val.get_type()? {
        ValueType::Undefined | ValueType::Null => Ok(OccupationVal::Null),
        ValueType::Boolean => Ok(OccupationVal::Bool(val.coerce_to_bool()?.get_value()?)),
        ValueType::Number => Ok(OccupationVal::Num(val.coerce_to_number()?.get_double()?)),
        ValueType::String => Ok(OccupationVal::Str(
            val.coerce_to_string()?.into_utf8()?.into_owned()?,
        )),
        _ => Ok(OccupationVal::Null),
    }
}

fn read_seq_val(val: JsUnknown) -> Result<SeqValue> {
    match val.get_type()? {
        ValueType::Undefined => Ok(SeqValue::Undefined),
        ValueType::Null => Ok(SeqValue::Null),
        ValueType::Number => Ok(SeqValue::Num(val.coerce_to_number()?.get_double()?)),
        ValueType::String => Ok(SeqValue::Str(
            val.coerce_to_string()?.into_utf8()?.into_owned()?,
        )),
        _ => Ok(SeqValue::Other),
    }
}

#[napi(object)]
pub struct JsReadyLookInput {
    pub has_pet: bool,
    pub pet_rested: bool,
    pub pet_heal_waits: bool,
    pub summon_skill_mp_costs: Vec<f64>,
    pub has_castable_summon: bool,
    pub mp: f64,
    pub max_mp: f64,
    pub rest_waits_for_mana: bool,
}

#[napi(object)]
pub struct JsGroundLookPreInput {
    pub no_target_ticks: f64,
    pub has_empty_ground: bool,
    pub spot_id: Option<String>,
    pub has_actor: bool,
    pub has_hot_bg_party: bool,
    pub has_follow_player: bool,
    pub party_companion: bool,
    pub hunt_target_scan_pending: bool,
    pub ground_looked_at: Option<String>,
    pub empty_ground: Option<String>,
}

#[napi(object)]
pub struct JsGroundLookPostInput {
    pub ready_admits: bool,
    pub look: String,
    pub spot_id: String,
    pub tried_spot_id: Option<String>,
    pub tried_look: Option<String>,
}

#[napi(object)]
pub struct JsGroundLookPostOutput {
    pub outcome: String,
    pub clear_readying: bool,
    pub set_readying: bool,
    pub reset_look_state: bool,
    pub raise_empty: bool,
}

#[napi(object)]
pub struct JsSuggestPreambleInput {
    pub available: bool,
    pub blockers: Vec<String>,
    pub mode: String,
    pub party_stance: Option<String>,
    pub has_target: bool,
    pub target_dead_is_false: bool,
}

#[napi(object)]
pub struct JsSuggestPreambleOutput {
    pub resolved: bool,
    pub run_hunting: bool,
    pub action: String,
    pub reason: String,
    pub include_leader: bool,
    pub include_target: bool,
}

#[napi(object)]
pub struct JsHuntingBranchInput {
    pub hunt: bool,
    pub forbidden_spot: bool,
    pub arrived: bool,
    pub has_spot: bool,
    pub same_physical_as_spot: bool,
    pub displaced: bool,
    pub planned_on: bool,
    pub completed_visit: bool,
    pub economy_decided_false: bool,
}

#[napi(object)]
pub struct JsActionReason {
    pub action: String,
    pub reason: String,
}

#[napi]
pub fn bot_decision_svc_occupation_key(leaf: JsObject) -> Result<String> {
    let fields = [
        read_occupation_val(&leaf, "activity")?,
        read_occupation_val(&leaf, "rootKey")?,
        read_occupation_val(&leaf, "kind")?,
        read_occupation_val(&leaf, "itemId")?,
        read_occupation_val(&leaf, "npcId")?,
        read_occupation_val(&leaf, "town")?,
        read_occupation_val(&leaf, "spotId")?,
        read_occupation_val(&leaf, "recipeId")?,
        read_occupation_val(&leaf, "sourceType")?,
    ];
    Ok(core::bot_decision_svc_occupation_key(&fields))
}

#[napi]
pub fn bot_decision_svc_waiting_check(
    retry_at: f64,
    now: f64,
    leaf_activity: Option<String>,
    leaf_key: Option<String>,
    wait_activity_key: Option<String>,
    decision_seq: JsUnknown,
    wait_decision_seq: JsUnknown,
    held_spot_allowed: bool,
) -> Result<bool> {
    let d_seq = read_seq_val(decision_seq)?;
    let w_seq = read_seq_val(wait_decision_seq)?;
    Ok(core::bot_decision_svc_waiting_check(&WaitingCheckInput {
        retry_at,
        now,
        leaf_activity,
        leaf_key,
        wait_activity_key,
        decision_seq: d_seq,
        wait_decision_seq: w_seq,
        held_spot_allowed,
    }))
}

#[napi]
pub fn bot_decision_svc_off_ground_verdict(
    held_is_pending: bool,
    has_held_accepted: bool,
    held_id: Option<String>,
    ground_id: Option<String>,
) -> String {
    core::bot_decision_svc_off_ground_verdict(
        held_is_pending,
        has_held_accepted,
        held_id.as_deref(),
        ground_id.as_deref(),
    )
    .to_string()
}

#[napi]
pub fn bot_decision_svc_ready_look(input: JsReadyLookInput) -> String {
    core::bot_decision_svc_ready_look(&ReadyLookInput {
        has_pet: input.has_pet,
        pet_rested: input.pet_rested,
        pet_heal_waits: input.pet_heal_waits,
        summon_skill_mp_costs: input.summon_skill_mp_costs,
        has_castable_summon: input.has_castable_summon,
        mp: input.mp,
        max_mp: input.max_mp,
        rest_waits_for_mana: input.rest_waits_for_mana,
    })
    .to_string()
}

#[napi]
pub fn bot_decision_svc_ground_look_pre(input: JsGroundLookPreInput) -> String {
    match core::bot_decision_svc_ground_look_pre(&GroundLookPreInput {
        no_target_ticks: input.no_target_ticks,
        has_empty_ground: input.has_empty_ground,
        spot_id: input.spot_id,
        has_actor: input.has_actor,
        has_hot_bg_party: input.has_hot_bg_party,
        has_follow_player: input.has_follow_player,
        party_companion: input.party_companion,
        hunt_target_scan_pending: input.hunt_target_scan_pending,
        ground_looked_at: input.ground_looked_at,
        empty_ground: input.empty_ground,
    }) {
        GroundLookPreVerdict::ResetAndSkip => "reset_skip".to_string(),
        GroundLookPreVerdict::Skip => "skip".to_string(),
        GroundLookPreVerdict::ProbeMatchup => "probe".to_string(),
    }
}

#[napi]
pub fn bot_decision_svc_ground_look_post(input: JsGroundLookPostInput) -> JsGroundLookPostOutput {
    let out = core::bot_decision_svc_ground_look_post(&GroundLookPostInput {
        ready_admits: input.ready_admits,
        look: input.look,
        spot_id: input.spot_id,
        tried_spot_id: input.tried_spot_id,
        tried_look: input.tried_look,
    });
    JsGroundLookPostOutput {
        outcome: out.outcome,
        clear_readying: out.clear_readying,
        set_readying: out.set_readying,
        reset_look_state: out.reset_look_state,
        raise_empty: out.raise_empty,
    }
}

#[napi]
pub fn bot_decision_svc_suggest_preamble(
    input: JsSuggestPreambleInput,
) -> JsSuggestPreambleOutput {
    let out = core::bot_decision_svc_suggest_preamble(&SuggestPreambleInput {
        available: input.available,
        blockers: input.blockers,
        mode: input.mode,
        party_stance: input.party_stance,
        has_target: input.has_target,
        target_dead_is_false: input.target_dead_is_false,
    });
    JsSuggestPreambleOutput {
        resolved: out.resolved,
        run_hunting: out.run_hunting,
        action: out.action,
        reason: out.reason,
        include_leader: out.include_leader,
        include_target: out.include_target,
    }
}

#[napi]
pub fn bot_decision_svc_hunting_branch(input: JsHuntingBranchInput) -> String {
    match core::bot_decision_svc_hunting_branch(&HuntingBranchInput {
        hunt: input.hunt,
        forbidden_spot: input.forbidden_spot,
        arrived: input.arrived,
        has_spot: input.has_spot,
        same_physical_as_spot: input.same_physical_as_spot,
        displaced: input.displaced,
        planned_on: input.planned_on,
        completed_visit: input.completed_visit,
        economy_decided_false: input.economy_decided_false,
    }) {
        HuntingBranchVerdict::ArrivedOrPlanned => "arrived".to_string(),
        HuntingBranchVerdict::Displaced => "displaced".to_string(),
        HuntingBranchVerdict::NeedSpotFallback => "need_spot".to_string(),
        HuntingBranchVerdict::NoSpotAwait => "no_spot_await".to_string(),
        HuntingBranchVerdict::NoSpotSelected => "no_spot_selected".to_string(),
        HuntingBranchVerdict::MoveToSpot => "move_to_spot".to_string(),
    }
}

#[napi]
pub fn bot_decision_svc_ground_look_decision(
    look: String,
    normal_reason: String,
    raised_reason: String,
) -> JsActionReason {
    let (action, reason) =
        core::bot_decision_svc_ground_look_decision(&look, &normal_reason, &raised_reason);
    JsActionReason {
        action: action.to_string(),
        reason,
    }
}

// ---------------------------------------------------------------------------
// 4. BotAmbientDirector (`bot_ambient_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsAmbientConstants {
    pub moods: Vec<String>,
    pub default_scene_cooldown_ms: f64,
    pub default_pair_cooldown_ms: f64,
    pub default_scene_ttl_ms: f64,
    pub default_state_ttl_ms: f64,
    pub max_reason_chars: u32,
}

#[napi(object)]
pub struct JsAmbientConfigInput {
    pub ambient_scenes_enabled_raw: Option<String>,
    pub ambient_scene_cooldown_ms: f64,
    pub ambient_pair_cooldown_ms: f64,
    pub ambient_scene_ttl_ms: f64,
    pub ambient_state_ttl_ms: f64,
}

#[napi(object)]
pub struct JsAmbientConfigOutput {
    pub enabled: bool,
    pub scene_cooldown_ms: f64,
    pub pair_cooldown_ms: f64,
    pub scene_ttl_ms: f64,
    pub state_ttl_ms: f64,
}

#[napi(object)]
pub struct JsAmbientMoodInput {
    pub has_actor: bool,
    pub dead: bool,
    pub plan: Option<String>,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub commerce_active: bool,
    pub party_duty: bool,
    pub last_social_event: Option<String>,
    pub primary_drive: Option<String>,
    pub sociability: f64,
    pub restlessness: f64,
    pub no_target_ticks: f64,
}

#[napi(object)]
pub struct JsAmbientMoodOutput {
    pub mood: String,
    pub intent: String,
    pub reason: String,
}

#[napi(object)]
pub struct JsAmbientSnapshotFormatInput {
    pub mood: Option<String>,
    pub intent: Option<String>,
    pub reason: Option<String>,
    pub updated_at: f64,
    pub last_scene_at: f64,
    pub now: f64,
    pub scene_cooldown_ms: f64,
}

#[napi(object)]
pub struct JsAmbientSnapshotFormatOutput {
    pub mood: String,
    pub intent: String,
    pub reason: String,
    pub updated_at: f64,
    pub cooldown_remaining_ms: f64,
}

#[napi(object)]
pub struct JsAmbientCandidateInput {
    pub is_bot: bool,
    pub online: bool,
    pub party_companion: bool,
    pub plan: Option<String>,
    pub in_conversation: bool,
    pub has_ambient_scene: bool,
    pub commerce_active: bool,
    pub has_loc: bool,
    pub loc_x: f64,
    pub loc_y: f64,
    pub last_scene_at: f64,
}

#[napi(object)]
pub struct JsAmbientEligibleInput {
    pub enabled: bool,
    pub same_session: bool,
    pub initiator: JsAmbientCandidateInput,
    pub responder: JsAmbientCandidateInput,
    pub conversation_range: f64,
    pub pair_last_scene_at: f64,
    pub pair_cooldown_ms: f64,
    pub scene_cooldown_ms: f64,
    pub now: f64,
}

#[napi(object)]
pub struct JsAmbientEligibleOutput {
    pub ok: bool,
    pub reason: Option<String>,
    pub distance: Option<f64>,
    pub retry_after_ms: Option<f64>,
}

#[napi]
pub fn bot_ambient_constants() -> JsAmbientConstants {
    JsAmbientConstants {
        moods: core::MOODS.iter().map(|s| s.to_string()).collect(),
        default_scene_cooldown_ms: core::DEFAULT_SCENE_COOLDOWN_MS,
        default_pair_cooldown_ms: core::DEFAULT_PAIR_COOLDOWN_MS,
        default_scene_ttl_ms: core::DEFAULT_SCENE_TTL_MS,
        default_state_ttl_ms: core::DEFAULT_STATE_TTL_MS,
        max_reason_chars: core::MAX_REASON_CHARS,
    }
}

#[napi]
pub fn bot_ambient_config(input: JsAmbientConfigInput) -> JsAmbientConfigOutput {
    let out = core::bot_ambient_config(&AmbientConfigInput {
        ambient_scenes_enabled_raw: input.ambient_scenes_enabled_raw,
        ambient_scene_cooldown_ms: input.ambient_scene_cooldown_ms,
        ambient_pair_cooldown_ms: input.ambient_pair_cooldown_ms,
        ambient_scene_ttl_ms: input.ambient_scene_ttl_ms,
        ambient_state_ttl_ms: input.ambient_state_ttl_ms,
    });
    JsAmbientConfigOutput {
        enabled: out.enabled,
        scene_cooldown_ms: out.scene_cooldown_ms,
        pair_cooldown_ms: out.pair_cooldown_ms,
        scene_ttl_ms: out.scene_ttl_ms,
        state_ttl_ms: out.state_ttl_ms,
    }
}

#[napi]
pub fn bot_ambient_clean(value: String, max_chars: u32) -> String {
    core::bot_ambient_clean(&value, max_chars)
}

#[napi]
pub fn bot_ambient_pair_key(a_id: f64, b_id: f64) -> String {
    core::bot_ambient_pair_key(a_id, b_id)
}

#[napi]
pub fn bot_ambient_derive_mood(input: JsAmbientMoodInput) -> JsAmbientMoodOutput {
    let out = core::bot_ambient_derive_mood(&AmbientMoodInput {
        has_actor: input.has_actor,
        dead: input.dead,
        plan: input.plan,
        hp: input.hp,
        max_hp: input.max_hp,
        mp: input.mp,
        max_mp: input.max_mp,
        commerce_active: input.commerce_active,
        party_duty: input.party_duty,
        last_social_event: input.last_social_event,
        primary_drive: input.primary_drive,
        sociability: input.sociability,
        restlessness: input.restlessness,
        no_target_ticks: input.no_target_ticks,
    });
    JsAmbientMoodOutput {
        mood: out.mood,
        intent: out.intent,
        reason: out.reason,
    }
}

#[napi]
pub fn bot_ambient_snapshot_meta(
    input: JsAmbientSnapshotFormatInput,
) -> JsAmbientSnapshotFormatOutput {
    let out = core::bot_ambient_snapshot_meta(&AmbientSnapshotFormatInput {
        mood: input.mood,
        intent: input.intent,
        reason: input.reason,
        updated_at: input.updated_at,
        last_scene_at: input.last_scene_at,
        now: input.now,
        scene_cooldown_ms: input.scene_cooldown_ms,
    });
    JsAmbientSnapshotFormatOutput {
        mood: out.mood,
        intent: out.intent,
        reason: out.reason,
        updated_at: out.updated_at,
        cooldown_remaining_ms: out.cooldown_remaining_ms,
    }
}

fn to_core_candidate(c: JsAmbientCandidateInput) -> AmbientCandidateInput {
    AmbientCandidateInput {
        is_bot: c.is_bot,
        online: c.online,
        party_companion: c.party_companion,
        plan: c.plan,
        in_conversation: c.in_conversation,
        has_ambient_scene: c.has_ambient_scene,
        commerce_active: c.commerce_active,
        has_loc: c.has_loc,
        loc_x: c.loc_x,
        loc_y: c.loc_y,
        last_scene_at: c.last_scene_at,
    }
}

#[napi]
pub fn bot_ambient_eligible(input: JsAmbientEligibleInput) -> JsAmbientEligibleOutput {
    let out = core::bot_ambient_eligible(&AmbientEligibleInput {
        enabled: input.enabled,
        same_session: input.same_session,
        initiator: to_core_candidate(input.initiator),
        responder: to_core_candidate(input.responder),
        conversation_range: input.conversation_range,
        pair_last_scene_at: input.pair_last_scene_at,
        pair_cooldown_ms: input.pair_cooldown_ms,
        scene_cooldown_ms: input.scene_cooldown_ms,
        now: input.now,
    });
    JsAmbientEligibleOutput {
        ok: out.ok,
        reason: out.reason,
        distance: out.distance,
        retry_after_ms: out.retry_after_ms,
    }
}

#[napi]
pub fn bot_ambient_scene_expired(expires_at: f64, now: f64) -> bool {
    core::bot_ambient_scene_expired(expires_at, now)
}

#[napi]
pub fn bot_ambient_expired_pair_indices(
    timestamps: Vec<f64>,
    now: f64,
    pair_cooldown_ms: f64,
) -> Vec<u32> {
    core::bot_ambient_expired_pair_indices(&timestamps, now, pair_cooldown_ms)
}
