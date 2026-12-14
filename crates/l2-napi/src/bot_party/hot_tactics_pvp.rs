//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_party_core::hot_tactics_pvp`.

use std::collections::HashMap;

use l2_bot_party_core::hot_tactics_pvp::{
    self as core, AvailCatalogItem, AvailDecideInput, AvailRankEntry, HotLodEvaluateInput,
    HotLodPlayerRef, HotLodTelemetry, OverlayMergeInput, OverlayPriorityRaw, PersonalGearSlotInput,
    RevengeOnAttackMemberInput, RevengeReadyInput, RevengeWarAllyInput, TacticsActiveEffect,
    TacticsPoint, TacticsSkillInput,
};
use napi_derive::napi;

// ---------------------------------------------------------------------------
// 1. HotActorLodPolicy (`bot_hot_lod_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsHotLodConstants {
    pub full_enter_radius: f64,
    pub full_exit_radius: f64,
    pub promotion_hold_ms: f64,
    pub player_threat_hold_ms: f64,
    pub full_ambient_tick_ms: f64,
    pub far_visible_tick_ms: f64,
    pub preload_tick_ms: f64,
    pub far_visible_status_ms: f64,
    pub full_status_ms: f64,
    pub far_visible_tick_budget_ms: f64,
}

#[napi(object)]
pub struct JsHotLodPromoteResult {
    pub promoted_until: f64,
    pub count_increment: bool,
}

#[napi(object)]
pub struct JsHotLodPlayerRef {
    pub player_id: f64,
    pub dest_id: f64,
}

#[napi(object)]
pub struct JsHotLodEvaluateInput {
    pub combat: bool,
    pub autopilot_permissions: bool,
    pub promoted_until: f64,
    pub last_promotion_reason: Option<String>,
    pub prev_tier: String,
    pub nearest_distance: f64,
    pub client_visibility_radius: f64,
    pub keep_hot_radius: f64,
    pub has_real_players: bool,
    pub now: f64,
}

#[napi(object)]
pub struct JsHotLodEvaluateOutput {
    pub tier: String,
    pub reason: String,
    pub rounded_distance: Option<f64>,
    pub player_visible: bool,
    pub high_risk: bool,
    pub held_promotion: bool,
}

#[napi(object)]
pub struct JsHotLodStats {
    pub count: u32,
    pub avg_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
}

#[napi(object)]
pub struct JsHotLodCounters {
    pub full_ticks: f64,
    pub visible_ticks: f64,
    pub preload_ticks: f64,
    pub deferrals: f64,
    pub promotions: f64,
    pub status_refreshes: f64,
    pub packet_broadcasts: f64,
    pub packet_skips: f64,
    pub packet_recipients: f64,
    pub packet_bytes: f64,
}

impl From<core::HotLodCounters> for JsHotLodCounters {
    fn from(c: core::HotLodCounters) -> Self {
        Self {
            full_ticks: c.full_ticks,
            visible_ticks: c.visible_ticks,
            preload_ticks: c.preload_ticks,
            deferrals: c.deferrals,
            promotions: c.promotions,
            status_refreshes: c.status_refreshes,
            packet_broadcasts: c.packet_broadcasts,
            packet_skips: c.packet_skips,
            packet_recipients: c.packet_recipients,
            packet_bytes: c.packet_bytes,
        }
    }
}

#[napi(object)]
pub struct JsHotLodSubsystemStats {
    pub count: u32,
    pub avg_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
    pub items: f64,
}

#[napi(object)]
pub struct JsHotLodSnapshot {
    pub counters: JsHotLodCounters,
    pub delta: JsHotLodCounters,
    pub tick: JsHotLodStats,
    pub status: JsHotLodStats,
    pub subsystems: HashMap<String, JsHotLodSubsystemStats>,
}

#[napi]
pub fn bot_hot_lod_constants() -> JsHotLodConstants {
    let c = core::hot_lod_constants();
    JsHotLodConstants {
        full_enter_radius: c.full_enter_radius,
        full_exit_radius: c.full_exit_radius,
        promotion_hold_ms: c.promotion_hold_ms,
        player_threat_hold_ms: c.player_threat_hold_ms,
        full_ambient_tick_ms: c.full_ambient_tick_ms,
        far_visible_tick_ms: c.far_visible_tick_ms,
        preload_tick_ms: c.preload_tick_ms,
        far_visible_status_ms: c.far_visible_status_ms,
        full_status_ms: c.full_status_ms,
        far_visible_tick_budget_ms: c.far_visible_tick_budget_ms,
    }
}

#[napi]
pub fn bot_hot_lod_promote_state(
    promoted_until: f64,
    last_promotion_reason: Option<String>,
    reason: String,
    now: f64,
) -> JsHotLodPromoteResult {
    let r = core::hot_lod_promote_state(
        promoted_until,
        last_promotion_reason.as_deref(),
        &reason,
        now,
    );
    JsHotLodPromoteResult {
        promoted_until: r.promoted_until,
        count_increment: r.count_increment,
    }
}

#[napi]
pub fn bot_hot_lod_match_player_context(
    bot_id: f64,
    current_target_id: f64,
    incoming_threat_id: f64,
    incoming_recent: bool,
    players: Vec<JsHotLodPlayerRef>,
) -> Option<String> {
    let refs: Vec<HotLodPlayerRef> = players
        .into_iter()
        .map(|p| HotLodPlayerRef {
            player_id: p.player_id,
            dest_id: p.dest_id,
        })
        .collect();
    core::hot_lod_match_player_context(
        bot_id,
        current_target_id,
        incoming_threat_id,
        incoming_recent,
        &refs,
    )
    .map(str::to_string)
}

#[napi]
pub fn bot_hot_lod_evaluate_tier(input: JsHotLodEvaluateInput) -> JsHotLodEvaluateOutput {
    let out = core::hot_lod_evaluate_tier(&HotLodEvaluateInput {
        combat: input.combat,
        autopilot_permissions: input.autopilot_permissions,
        promoted_until: input.promoted_until,
        last_promotion_reason: input.last_promotion_reason,
        prev_tier: input.prev_tier,
        nearest_distance: input.nearest_distance,
        client_visibility_radius: input.client_visibility_radius,
        keep_hot_radius: input.keep_hot_radius,
        has_real_players: input.has_real_players,
        now: input.now,
    });
    JsHotLodEvaluateOutput {
        tier: out.tier.to_string(),
        reason: out.reason,
        rounded_distance: out.rounded_distance,
        player_visible: out.player_visible,
        high_risk: out.high_risk,
        held_promotion: out.held_promotion,
    }
}

#[napi]
pub fn bot_hot_lod_tick_interval(
    tier: String,
    high_risk: bool,
    nearest_player_distance: f64,
    rand_unit: f64,
) -> f64 {
    core::hot_lod_tick_interval(&tier, high_risk, nearest_player_distance, rand_unit)
}

#[napi]
pub fn bot_hot_lod_should_refresh_status(
    tier: String,
    has_bot_status: bool,
    last_status_at: f64,
    now: f64,
) -> bool {
    core::hot_lod_should_refresh_status(&tier, has_bot_status, last_status_at, now)
}

#[napi]
pub fn bot_hot_lod_budget_exceeded(tier: String, tick_started_at: f64, now: f64) -> bool {
    core::hot_lod_budget_exceeded(&tier, tick_started_at, now)
}

#[napi]
pub fn bot_hot_lod_stats(values: Vec<f64>) -> JsHotLodStats {
    let s = core::hot_lod_stats(&values);
    JsHotLodStats {
        count: s.count,
        avg_ms: s.avg_ms,
        p95_ms: s.p95_ms,
        max_ms: s.max_ms,
    }
}

#[napi]
#[derive(Default)]
pub struct BotHotLodTelemetry {
    inner: HotLodTelemetry,
}

#[napi]
impl BotHotLodTelemetry {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            inner: HotLodTelemetry::new(),
        }
    }

    #[napi]
    pub fn record_promotion(&mut self) {
        self.inner.record_promotion();
    }

    #[napi]
    pub fn record_deferral(&mut self) {
        self.inner.record_deferral();
    }

    #[napi]
    pub fn record_status_refresh(&mut self, duration_ms: f64) {
        self.inner.record_status_refresh(duration_ms);
    }

    #[napi]
    pub fn record_tick(&mut self, tier: String, duration_ms: f64) {
        self.inner.record_tick(&tier, duration_ms);
    }

    #[napi]
    pub fn record_packet_broadcast(&mut self, recipients: f64, bytes: f64) {
        self.inner.record_packet_broadcast(recipients, bytes);
    }

    #[napi]
    pub fn record_subsystem(&mut self, name: String, duration_ms: f64, items: f64) {
        self.inner.record_subsystem(&name, duration_ms, items);
    }

    #[napi]
    pub fn snapshot(&mut self) -> JsHotLodSnapshot {
        let (counters, delta, tick, status, subs) = self.inner.snapshot();
        let subsystems = subs
            .into_iter()
            .map(|(k, v)| {
                (
                    k,
                    JsHotLodSubsystemStats {
                        count: v.count,
                        avg_ms: v.avg_ms,
                        p95_ms: v.p95_ms,
                        max_ms: v.max_ms,
                        items: v.items,
                    },
                )
            })
            .collect();
        JsHotLodSnapshot {
            counters: counters.into(),
            delta: delta.into(),
            tick: JsHotLodStats {
                count: tick.count,
                avg_ms: tick.avg_ms,
                p95_ms: tick.p95_ms,
                max_ms: tick.max_ms,
            },
            status: JsHotLodStats {
                count: status.count,
                avg_ms: status.avg_ms,
                p95_ms: status.p95_ms,
                max_ms: status.max_ms,
            },
            subsystems,
        }
    }
}

#[napi]
pub fn bot_hot_lod_telemetry_create() -> BotHotLodTelemetry {
    BotHotLodTelemetry {
        inner: HotLodTelemetry::new(),
    }
}

// ---------------------------------------------------------------------------
// 2. BotRevenge (`bot_revenge_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsRevengeConstants {
    pub encounter_ms: f64,
    pub players_a_stay: u32,
    pub max_target_name_len: u32,
}

#[napi(object)]
pub struct JsRevengeParticipationDecision {
    pub allowed: bool,
    pub block_participation: bool,
}

#[napi(object)]
pub struct JsRevengeReadyInput {
    pub is_bot: bool,
    pub arena_ephemeral: bool,
    pub static_service: bool,
    pub party_companion: bool,
    pub has_pvp_defense: bool,
    pub has_pvp_revenge: bool,
    pub aggressors_count: u32,
    pub has_pending_provocation: bool,
    pub plan: String,
    pub reason: String,
    pub clan_war_enabled: bool,
    pub has_follow_player_session: bool,
    pub has_pvp_encounter: bool,
    pub can_use_basic_action: bool,
}

#[napi(object)]
pub struct JsRevengeWarAllyInput {
    pub same_as_initiator: bool,
    pub is_bot: bool,
    pub party_companion: bool,
    pub has_follow_player_session: bool,
    pub static_service: bool,
    pub arena_ephemeral: bool,
    pub has_pvp_defense: bool,
    pub has_pvp_revenge: bool,
    pub has_pvp_encounter: bool,
    pub eligible: bool,
    pub mutual_war: bool,
    pub distance: f64,
    pub party_radius: f64,
}

#[napi(object)]
pub struct JsRevengeOnAttackMemberInput {
    pub is_bot: bool,
    pub same_as_attacker: bool,
    pub participation_supports: bool,
    pub static_service: bool,
    pub arena_ephemeral: bool,
    pub same_objective: bool,
    pub has_participation: bool,
    pub participation_available: bool,
    pub eligible: bool,
    pub distance: f64,
    pub party_radius: f64,
    pub has_pvp_defense: bool,
    pub has_pending_provocation: bool,
    pub can_use_basic_action: bool,
    pub has_other_revenge: bool,
}

#[napi]
pub fn bot_revenge_constants() -> JsRevengeConstants {
    JsRevengeConstants {
        encounter_ms: core::REVENGE_ENCOUNTER_MS,
        players_a_stay: core::REVENGE_PLAYERS_A_STAY,
        max_target_name_len: core::REVENGE_MAX_TARGET_NAME_LEN as u32,
    }
}

#[napi]
pub fn bot_revenge_still_wanted(
    reason: String,
    chance: f64,
    revenge_roll: f64,
    starts_no_fight: bool,
) -> bool {
    core::revenge_still_wanted(&reason, chance, revenge_roll, starts_no_fight)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_revenge_allows_precheck(
    has_objective: bool,
    same_target: bool,
    expires_at: f64,
    now: f64,
    eligible: bool,
    distance: f64,
    party_radius: f64,
    reason: String,
) -> String {
    core::revenge_allows_precheck(
        has_objective,
        same_target,
        expires_at,
        now,
        eligible,
        distance,
        party_radius,
        &reason,
    )
    .to_string()
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_revenge_allows_continued(
    encounter_expires_at: f64,
    now: f64,
    encounter_reason: String,
    mutual_war: bool,
    own_id: f64,
    target_id: f64,
    sides: Vec<Vec<f64>>,
    own_role: Option<String>,
) -> bool {
    core::revenge_allows_continued(
        encounter_expires_at,
        now,
        &encounter_reason,
        mutual_war,
        own_id,
        target_id,
        &sides,
        own_role.as_deref(),
    )
}

#[napi]
pub fn bot_revenge_allows_participation(
    started: bool,
    participation_valid: bool,
    still_wanted: bool,
    participation_supports: bool,
    is_initiator: bool,
    same_party_with_initiator: bool,
) -> JsRevengeParticipationDecision {
    let d = core::revenge_allows_participation(
        started,
        participation_valid,
        still_wanted,
        participation_supports,
        is_initiator,
        same_party_with_initiator,
    );
    JsRevengeParticipationDecision {
        allowed: d.allowed,
        block_participation: d.block_participation,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_revenge_pending_precheck(
    expires_at: f64,
    now: f64,
    has_defense: bool,
    has_revenge: bool,
    plan: String,
    eligible: bool,
    distance: f64,
    notice_radius: f64,
    has_threats: bool,
) -> String {
    core::revenge_pending_precheck(
        expires_at,
        now,
        has_defense,
        has_revenge,
        &plan,
        eligible,
        distance,
        notice_radius,
        has_threats,
    )
    .to_string()
}

#[napi]
pub fn bot_revenge_pending_post_speak(attack: bool, defense_action: String) -> bool {
    core::revenge_pending_post_speak(attack, &defense_action)
}

#[napi]
pub fn bot_revenge_ready(input: JsRevengeReadyInput) -> bool {
    core::revenge_ready(&RevengeReadyInput {
        is_bot: input.is_bot,
        arena_ephemeral: input.arena_ephemeral,
        static_service: input.static_service,
        party_companion: input.party_companion,
        has_pvp_defense: input.has_pvp_defense,
        has_pvp_revenge: input.has_pvp_revenge,
        aggressors_count: input.aggressors_count,
        has_pending_provocation: input.has_pending_provocation,
        plan: input.plan,
        reason: input.reason,
        clan_war_enabled: input.clan_war_enabled,
        has_follow_player_session: input.has_follow_player_session,
        has_pvp_encounter: input.has_pvp_encounter,
        can_use_basic_action: input.can_use_basic_action,
    })
}

#[napi]
pub fn bot_revenge_war_ally(input: JsRevengeWarAllyInput) -> bool {
    core::revenge_war_ally(&RevengeWarAllyInput {
        same_as_initiator: input.same_as_initiator,
        is_bot: input.is_bot,
        party_companion: input.party_companion,
        has_follow_player_session: input.has_follow_player_session,
        static_service: input.static_service,
        arena_ephemeral: input.arena_ephemeral,
        has_pvp_defense: input.has_pvp_defense,
        has_pvp_revenge: input.has_pvp_revenge,
        has_pvp_encounter: input.has_pvp_encounter,
        eligible: input.eligible,
        mutual_war: input.mutual_war,
        distance: input.distance,
        party_radius: input.party_radius,
    })
}

#[napi]
pub fn bot_revenge_meet_gate(
    ready: bool,
    eligible: bool,
    distance: f64,
    notice_radius: f64,
    reason: String,
    mutual_war: bool,
) -> Option<String> {
    core::revenge_meet_gate(ready, eligible, distance, notice_radius, &reason, mutual_war)
        .map(str::to_string)
}

#[napi]
pub fn bot_revenge_provocation_templates(reason: String) -> Vec<String> {
    core::revenge_provocation_templates(&reason)
        .into_iter()
        .map(str::to_string)
        .collect()
}

#[napi]
pub fn bot_revenge_sanitize_name(raw: String) -> String {
    core::revenge_sanitize_name(&raw)
}

#[napi]
pub fn bot_revenge_meet_outcome(started: bool, has_pending: bool) -> String {
    core::revenge_meet_outcome(started, has_pending).to_string()
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_revenge_player_seen_gate(
    has_session: bool,
    is_bot: bool,
    same_actor: bool,
    target_is_bot: bool,
    current_stay: Option<f64>,
    stay: f64,
    already_judged: bool,
    judged_count: u32,
) -> String {
    core::revenge_player_seen_gate(
        has_session,
        is_bot,
        same_actor,
        target_is_bot,
        current_stay,
        stay,
        already_judged,
        judged_count,
    )
    .to_string()
}

#[napi]
pub fn bot_revenge_on_attack_member_eligible(input: JsRevengeOnAttackMemberInput) -> bool {
    core::revenge_on_attack_member_eligible(&RevengeOnAttackMemberInput {
        is_bot: input.is_bot,
        same_as_attacker: input.same_as_attacker,
        participation_supports: input.participation_supports,
        static_service: input.static_service,
        arena_ephemeral: input.arena_ephemeral,
        same_objective: input.same_objective,
        has_participation: input.has_participation,
        participation_available: input.participation_available,
        eligible: input.eligible,
        distance: input.distance,
        party_radius: input.party_radius,
        has_pvp_defense: input.has_pvp_defense,
        has_pending_provocation: input.has_pending_provocation,
        can_use_basic_action: input.can_use_basic_action,
        has_other_revenge: input.has_other_revenge,
    })
}

// ---------------------------------------------------------------------------
// 3. BotAvailability (`bot_avail_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsAvailDecideInput {
    pub static_service: bool,
    pub const_party: bool,
    pub const_party_current: bool,
    pub clan_leader: bool,
    pub already_grouped: bool,
    pub relationship_reason: Option<String>,
    pub memory_trust: f64,
    pub memory_hostility: f64,
    pub bot_level: f64,
    pub player_level: f64,
}

#[napi(object)]
pub struct JsAvailDecideOutput {
    pub available: bool,
    pub reason: String,
    pub reason_template: String,
}

#[napi(object)]
pub struct JsAvailRankEntry {
    pub index: u32,
    pub available: bool,
    pub distance: Option<f64>,
}

#[napi(object)]
pub struct JsAvailCatalogItem {
    pub id: f64,
    pub name: String,
    pub eligible: bool,
}

#[napi(object)]
pub struct JsAvailCatalogFilterResult {
    pub hot_indices: Vec<u32>,
    pub cold_indices: Vec<u32>,
}

#[napi]
pub fn bot_avail_reason_template(reason: String) -> String {
    core::avail_reason_template(&reason)
}

#[napi]
pub fn bot_avail_social_refusal(trust: f64, hostility: f64) -> Option<String> {
    core::avail_social_refusal(trust, hostility).map(str::to_string)
}

#[napi]
pub fn bot_avail_decide_reason(input: JsAvailDecideInput) -> JsAvailDecideOutput {
    let out = core::avail_decide_reason(&AvailDecideInput {
        static_service: input.static_service,
        const_party: input.const_party,
        const_party_current: input.const_party_current,
        clan_leader: input.clan_leader,
        already_grouped: input.already_grouped,
        relationship_reason: input.relationship_reason,
        memory_trust: input.memory_trust,
        memory_hostility: input.memory_hostility,
        bot_level: input.bot_level,
        player_level: input.player_level,
    });
    JsAvailDecideOutput {
        available: out.available,
        reason: out.reason,
        reason_template: out.reason_template,
    }
}

#[napi]
pub fn bot_avail_rank_list(entries: Vec<JsAvailRankEntry>) -> Vec<u32> {
    let list: Vec<AvailRankEntry> = entries
        .into_iter()
        .map(|e| AvailRankEntry {
            index: e.index,
            available: e.available,
            distance: e.distance,
        })
        .collect();
    core::avail_rank_list(&list)
}

#[napi]
pub fn bot_avail_filter_catalog(
    hot_all: Vec<JsAvailCatalogItem>,
    cold_all: Vec<JsAvailCatalogItem>,
) -> JsAvailCatalogFilterResult {
    let hot: Vec<AvailCatalogItem> = hot_all
        .into_iter()
        .map(|i| AvailCatalogItem {
            id: i.id,
            name: i.name,
            eligible: i.eligible,
        })
        .collect();
    let cold: Vec<AvailCatalogItem> = cold_all
        .into_iter()
        .map(|i| AvailCatalogItem {
            id: i.id,
            name: i.name,
            eligible: i.eligible,
        })
        .collect();
    let res = core::avail_filter_catalog(&hot, &cold);
    JsAvailCatalogFilterResult {
        hot_indices: res.hot_indices,
        cold_indices: res.cold_indices,
    }
}

// ---------------------------------------------------------------------------
// 4. PartyClassTactics (`bot_party_class_tactics_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsTacticsSelfCandidate {
    pub skill_id: u32,
    pub reserve_ratio: f64,
    pub reason: String,
}

#[napi(object)]
pub struct JsTacticsActiveEffect {
    pub id: f64,
    pub key: String,
    pub stack_family: String,
}

#[napi(object)]
pub struct JsTacticsPoint {
    pub index: u32,
    pub x: f64,
    pub y: f64,
}

#[napi(object)]
pub struct JsTacticsSkillInput {
    pub index: u32,
    pub target_kind: String,
    pub skill_type: String,
    pub effect: String,
    pub effect_type: String,
    pub source_target: String,
    pub requires_item_kind: String,
    pub not_used_in_c4: bool,
}

#[napi(object)]
pub struct JsTacticsRaidPlan {
    pub reserve_ratio: f64,
    pub skill_indices: Vec<u32>,
}

#[napi(object)]
pub struct JsTacticsNonRaidCcPlan {
    pub reserve_ratio: f64,
    pub preference_ids: Vec<i32>,
    pub reason: String,
}

#[napi]
pub fn bot_party_class_tactics_lineage_class_id(class_id: f64) -> f64 {
    core::tactics_lineage_class_id(class_id)
}

#[napi]
pub fn bot_party_class_tactics_has_equipped_shield(armor_kinds: Vec<String>) -> bool {
    core::tactics_has_equipped_shield(&armor_kinds)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_party_class_tactics_self_action_candidates(
    role: String,
    class_id: f64,
    hp: f64,
    max_hp: f64,
    active_mobs: u32,
    raid_boss: bool,
    has_ud: bool,
    anchored: bool,
) -> Vec<JsTacticsSelfCandidate> {
    core::tactics_self_action_candidates(
        &role,
        class_id,
        hp,
        max_hp,
        active_mobs,
        raid_boss,
        has_ud,
        anchored,
    )
    .into_iter()
    .map(|c| JsTacticsSelfCandidate {
        skill_id: c.skill_id,
        reserve_ratio: c.reserve_ratio,
        reason: c.reason.to_string(),
    })
    .collect()
}

#[napi]
pub fn bot_party_class_tactics_is_effect_active(
    skill_id: f64,
    skill_effect: String,
    skill_stack_family: Option<String>,
    all_effects: Vec<JsTacticsActiveEffect>,
    non_debuff_effects: Vec<JsTacticsActiveEffect>,
) -> bool {
    let all: Vec<TacticsActiveEffect> = all_effects
        .into_iter()
        .map(|e| TacticsActiveEffect {
            id: e.id,
            key: e.key,
            stack_family: e.stack_family,
        })
        .collect();
    let non_debuff: Vec<TacticsActiveEffect> = non_debuff_effects
        .into_iter()
        .map(|e| TacticsActiveEffect {
            id: e.id,
            key: e.key,
            stack_family: e.stack_family,
        })
        .collect();
    core::tactics_is_effect_active(
        skill_id,
        &skill_effect,
        skill_stack_family.as_deref(),
        &all,
        &non_debuff,
    )
}

#[napi]
pub fn bot_party_class_tactics_in_radius_count(
    actor_x: f64,
    actor_y: f64,
    radius: f64,
    points: Vec<JsTacticsPoint>,
) -> u32 {
    let pts: Vec<TacticsPoint> = points
        .into_iter()
        .map(|p| TacticsPoint {
            index: p.index,
            x: p.x,
            y: p.y,
        })
        .collect();
    core::tactics_in_radius_count(actor_x, actor_y, radius, &pts)
}

#[napi]
pub fn bot_party_class_tactics_should_tank_stun(
    threats_len: u32,
    protected_role: Option<String>,
) -> bool {
    core::tactics_should_tank_stun(threats_len, protected_role.as_deref())
}

#[napi]
pub fn bot_party_class_tactics_pick_nearest(
    actor_x: f64,
    actor_y: f64,
    candidates: Vec<JsTacticsPoint>,
) -> Option<u32> {
    let pts: Vec<TacticsPoint> = candidates
        .into_iter()
        .map(|p| TacticsPoint {
            index: p.index,
            x: p.x,
            y: p.y,
        })
        .collect();
    core::tactics_pick_nearest(actor_x, actor_y, &pts)
}

fn to_core_skills(skills: Vec<JsTacticsSkillInput>) -> Vec<TacticsSkillInput> {
    skills
        .into_iter()
        .map(|s| TacticsSkillInput {
            index: s.index,
            target_kind: s.target_kind,
            skill_type: s.skill_type,
            effect: s.effect,
            effect_type: s.effect_type,
            source_target: s.source_target,
            requires_item_kind: s.requires_item_kind,
            not_used_in_c4: s.not_used_in_c4,
        })
        .collect()
}

#[napi]
pub fn bot_party_class_tactics_raid_cc_plan(
    role: String,
    has_shield: bool,
    effect_skill_type: String,
    skills: Vec<JsTacticsSkillInput>,
) -> JsTacticsRaidPlan {
    let core_skills = to_core_skills(skills);
    let plan = core::tactics_raid_cc_plan(&role, has_shield, &effect_skill_type, &core_skills);
    JsTacticsRaidPlan {
        reserve_ratio: plan.reserve_ratio,
        skill_indices: plan.skill_indices,
    }
}

#[napi]
pub fn bot_party_class_tactics_sort_raid_adds(
    primary_target_id: Option<f64>,
    add_ids: Vec<f64>,
) -> Vec<u32> {
    core::tactics_sort_raid_adds(primary_target_id, &add_ids)
}

#[napi]
pub fn bot_party_class_tactics_non_raid_cc_plan(
    role: String,
    threats_len: u32,
    self_defense: bool,
    mp: f64,
    max_mp: f64,
) -> Option<JsTacticsNonRaidCcPlan> {
    core::tactics_non_raid_cc_plan(&role, threats_len, self_defense, mp, max_mp).map(|p| {
        JsTacticsNonRaidCcPlan {
            reserve_ratio: p.reserve_ratio,
            preference_ids: p.preference_ids,
            reason: p.reason.to_string(),
        }
    })
}

#[napi]
pub fn bot_party_class_tactics_raid_debuff_plan(
    role: String,
    effect_type: String,
    cancel_type: String,
    bane_type: String,
    skills: Vec<JsTacticsSkillInput>,
) -> JsTacticsRaidPlan {
    let core_skills = to_core_skills(skills);
    let plan = core::tactics_raid_debuff_plan(
        &role,
        &effect_type,
        &cancel_type,
        &bane_type,
        &core_skills,
    );
    JsTacticsRaidPlan {
        reserve_ratio: plan.reserve_ratio,
        skill_indices: plan.skill_indices,
    }
}

// ---------------------------------------------------------------------------
// 5. HotBotPolicyOverlay (`bot_policy_overlay_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsOverlayConstants {
    pub default_ttl_ms: f64,
    pub min_ttl_ms: f64,
    pub max_ttl_ms: f64,
    pub max_skill_priorities: u32,
    pub max_skill_weight: f64,
    pub max_buff_policies: u32,
    pub stances: Vec<String>,
}

#[napi(object)]
pub struct JsOverlayPriorityRaw {
    pub skill_id: f64,
    pub weight: f64,
}

#[napi(object)]
pub struct JsOverlayPriorityEntry {
    pub skill_id: String,
    pub weight: f64,
}

#[napi(object)]
pub struct JsOverlayBuffPolicy {
    pub excluded: Vec<String>,
    pub allowed: Vec<String>,
}

#[napi(object)]
pub struct JsOverlayPull {
    pub permission: Option<String>,
    pub mode: Option<String>,
    pub puller_id: Option<f64>,
}

#[napi(object)]
pub struct JsOverlayPullApplied {
    pub mode: String,
    pub puller_id: Option<f64>,
}

#[napi(object)]
pub struct JsOverlayMergeInput {
    pub now: f64,
    pub raw_reason: String,
    pub previous_created_at: f64,
    pub requested_ttl_ms: f64,
    pub skill_priorities: Vec<JsOverlayPriorityRaw>,
    pub clear_skill_priorities: bool,
    pub combat_stance: Option<String>,
    pub clear_combat_stance: bool,
    pub has_buff_policy: bool,
    pub buff_excluded: Option<Vec<String>>,
    pub buff_allowed: Option<Vec<String>>,
    pub clear_buff_policy: bool,
    pub has_pull: bool,
    pub pull_permission: Option<String>,
    pub pull_mode: Option<String>,
    pub puller_id: f64,
    pub clear_pull: bool,
    pub has_patch_pull: bool,
    pub prev_pull_applied_mode: Option<String>,
    pub prev_pull_applied_puller_id: Option<f64>,
}

#[napi(object)]
pub struct JsOverlayMerged {
    pub reason: String,
    pub created_at: f64,
    pub updated_at: f64,
    pub expires_at: f64,
    pub skill_priorities: Vec<JsOverlayPriorityEntry>,
    pub combat_stance: Option<String>,
    pub buff_policy: JsOverlayBuffPolicy,
    pub pull: Option<JsOverlayPull>,
    pub pull_applied: Option<JsOverlayPullApplied>,
}

#[napi]
pub fn bot_policy_overlay_constants() -> JsOverlayConstants {
    JsOverlayConstants {
        default_ttl_ms: core::OVERLAY_DEFAULT_TTL_MS,
        min_ttl_ms: core::OVERLAY_MIN_TTL_MS,
        max_ttl_ms: core::OVERLAY_MAX_TTL_MS,
        max_skill_priorities: core::OVERLAY_MAX_SKILL_PRIORITIES as u32,
        max_skill_weight: core::OVERLAY_MAX_SKILL_WEIGHT,
        max_buff_policies: core::OVERLAY_MAX_BUFF_POLICIES as u32,
        stances: core::OVERLAY_STANCES
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
    }
}

#[napi]
pub fn bot_policy_overlay_can_restore_pull(
    current_mode: Option<String>,
    current_puller_id: f64,
    applied_mode: Option<String>,
    applied_puller_id: f64,
) -> bool {
    core::overlay_can_restore_pull(
        current_mode.as_deref(),
        current_puller_id,
        applied_mode.as_deref(),
        applied_puller_id,
    )
}

#[napi]
pub fn bot_policy_overlay_normalize_priorities(
    entries: Vec<JsOverlayPriorityRaw>,
) -> Vec<JsOverlayPriorityEntry> {
    let raw: Vec<OverlayPriorityRaw> = entries
        .into_iter()
        .map(|e| OverlayPriorityRaw {
            skill_id: e.skill_id,
            weight: e.weight,
        })
        .collect();
    core::overlay_normalize_priorities(&raw)
        .into_iter()
        .map(|e| JsOverlayPriorityEntry {
            skill_id: e.skill_id,
            weight: e.weight,
        })
        .collect()
}

#[napi]
pub fn bot_policy_overlay_normalize_stance(value: Option<String>) -> Option<String> {
    core::overlay_normalize_stance(value.as_deref())
}

#[napi]
pub fn bot_policy_overlay_normalize_buff_policy(
    has_obj: bool,
    excluded: Option<Vec<String>>,
    allowed: Option<Vec<String>>,
) -> JsOverlayBuffPolicy {
    let bp = core::overlay_normalize_buff_policy(has_obj, excluded.as_deref(), allowed.as_deref());
    JsOverlayBuffPolicy {
        excluded: bp.excluded,
        allowed: bp.allowed,
    }
}

#[napi]
pub fn bot_policy_overlay_normalize_pull(
    has_obj: bool,
    permission: Option<String>,
    mode: Option<String>,
    puller_id: f64,
) -> Option<JsOverlayPull> {
    core::overlay_normalize_pull(has_obj, permission.as_deref(), mode.as_deref(), puller_id).map(
        |p| JsOverlayPull {
            permission: p.permission,
            mode: p.mode,
            puller_id: p.puller_id,
        },
    )
}

#[napi]
pub fn bot_policy_overlay_merge(input: JsOverlayMergeInput) -> JsOverlayMerged {
    let merged = core::overlay_merge(&OverlayMergeInput {
        now: input.now,
        raw_reason: input.raw_reason,
        previous_created_at: input.previous_created_at,
        requested_ttl_ms: input.requested_ttl_ms,
        skill_priorities: input
            .skill_priorities
            .into_iter()
            .map(|e| OverlayPriorityRaw {
                skill_id: e.skill_id,
                weight: e.weight,
            })
            .collect(),
        clear_skill_priorities: input.clear_skill_priorities,
        combat_stance: input.combat_stance,
        clear_combat_stance: input.clear_combat_stance,
        has_buff_policy: input.has_buff_policy,
        buff_excluded: input.buff_excluded,
        buff_allowed: input.buff_allowed,
        clear_buff_policy: input.clear_buff_policy,
        has_pull: input.has_pull,
        pull_permission: input.pull_permission,
        pull_mode: input.pull_mode,
        puller_id: input.puller_id,
        clear_pull: input.clear_pull,
        has_patch_pull: input.has_patch_pull,
        prev_pull_applied_mode: input.prev_pull_applied_mode,
        prev_pull_applied_puller_id: input.prev_pull_applied_puller_id,
    });
    JsOverlayMerged {
        reason: merged.reason,
        created_at: merged.created_at,
        updated_at: merged.updated_at,
        expires_at: merged.expires_at,
        skill_priorities: merged
            .skill_priorities
            .into_iter()
            .map(|e| JsOverlayPriorityEntry {
                skill_id: e.skill_id,
                weight: e.weight,
            })
            .collect(),
        combat_stance: merged.combat_stance,
        buff_policy: JsOverlayBuffPolicy {
            excluded: merged.buff_policy.excluded,
            allowed: merged.buff_policy.allowed,
        },
        pull: merged.pull.map(|p| JsOverlayPull {
            permission: p.permission,
            mode: p.mode,
            puller_id: p.puller_id,
        }),
        pull_applied: merged.pull_applied.map(|pa| JsOverlayPullApplied {
            mode: pa.mode,
            puller_id: pa.puller_id,
        }),
    }
}

#[napi]
pub fn bot_policy_overlay_expires_in_sec(expires_at: f64, now: f64) -> f64 {
    core::overlay_expires_in_sec(expires_at, now)
}

// ---------------------------------------------------------------------------
// 6. PersonalGearProgression (`bot_personal_gear_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsPersonalGearConstants {
    pub prepared_level: i32,
}

#[napi(object)]
pub struct JsPersonalGearBaselineParams {
    pub level: f64,
    pub baseline_level: i32,
    pub rank: i32,
}

#[napi(object)]
pub struct JsPersonalGearSlotInput {
    pub slot: i32,
    pub empty: bool,
    pub current_rank: Option<String>,
    pub current_starter: bool,
    pub current_score: f64,
    pub min_score: f64,
}

#[napi(object)]
pub struct JsPersonalGearGap {
    pub slot: i32,
    pub rank: i32,
    pub min_score: f64,
    pub priority: i32,
}

#[napi(object)]
pub struct JsPersonalGearGapResult {
    pub required: bool,
    pub gaps: Vec<JsPersonalGearGap>,
}

#[napi]
pub fn bot_personal_gear_constants() -> JsPersonalGearConstants {
    JsPersonalGearConstants {
        prepared_level: core::GEAR_PREPARED_LEVEL,
    }
}

#[napi]
pub fn bot_personal_gear_is_adventurer(
    has_craft_station_id: bool,
    activity: Option<String>,
    has_craft_shop: bool,
    generated_index: f64,
) -> bool {
    core::personal_gear_is_adventurer(
        has_craft_station_id,
        activity.as_deref(),
        has_craft_shop,
        generated_index,
    )
}

#[napi]
pub fn bot_personal_gear_is_c_grade_helmet(rank: Option<String>, slot: f64) -> bool {
    core::personal_gear_is_c_grade_helmet(rank.as_deref(), slot)
}

#[napi]
pub fn bot_personal_gear_is_market_only_tier(slot: f64, rank: Option<String>) -> bool {
    core::personal_gear_is_market_only_tier(slot, rank.as_deref())
}

#[napi]
pub fn bot_personal_gear_baseline_params(
    raw_level: f64,
    minimum_rank: Option<i32>,
) -> JsPersonalGearBaselineParams {
    let p = core::personal_gear_baseline_params(raw_level, minimum_rank);
    JsPersonalGearBaselineParams {
        level: p.level,
        baseline_level: p.baseline_level,
        rank: p.rank,
    }
}

#[napi]
pub fn bot_personal_gear_evaluate_gaps(
    level: f64,
    rank: i32,
    two_handed: bool,
    entries: Vec<JsPersonalGearSlotInput>,
) -> JsPersonalGearGapResult {
    let slots: Vec<PersonalGearSlotInput> = entries
        .into_iter()
        .map(|e| PersonalGearSlotInput {
            slot: e.slot,
            empty: e.empty,
            current_rank: e.current_rank,
            current_starter: e.current_starter,
            current_score: e.current_score,
            min_score: e.min_score,
        })
        .collect();
    let r = core::personal_gear_evaluate_gaps(level, rank, two_handed, &slots);
    JsPersonalGearGapResult {
        required: r.required,
        gaps: r
            .gaps
            .into_iter()
            .map(|g| JsPersonalGearGap {
                slot: g.slot,
                rank: g.rank,
                min_score: g.min_score,
                priority: g.priority,
            })
            .collect(),
    }
}

#[napi]
pub fn bot_personal_gear_needs_b_grade_reassess(required: bool, level: f64) -> bool {
    core::personal_gear_needs_b_grade_reassess(required, level)
}

#[napi]
pub fn bot_personal_gear_acquisition_rank(
    level_rank: String,
    assessment_required: bool,
    assessment_rank: Option<i32>,
) -> String {
    core::personal_gear_acquisition_rank(&level_rank, assessment_required, assessment_rank)
}

#[napi]
pub fn bot_personal_gear_gap_slot_lookup(slot: f64, gap_slots: Vec<i32>) -> Option<i32> {
    core::personal_gear_gap_slot_lookup(slot, &gap_slots)
}

#[napi]
pub fn bot_personal_gear_eval_priority(
    item_rank: Option<String>,
    is_starter: bool,
    item_score: f64,
    gap_rank: i32,
    gap_min_score: f64,
    gap_priority: i32,
) -> i32 {
    core::personal_gear_eval_priority(
        item_rank.as_deref(),
        is_starter,
        item_score,
        gap_rank,
        gap_min_score,
        gap_priority,
    )
}

#[napi]
pub fn bot_personal_gear_prep_eligible(is_personal: bool, level: f64) -> bool {
    core::personal_gear_prep_eligible(is_personal, level)
}

#[napi]
pub fn bot_personal_gear_allows_c_grade(
    is_adventurer: bool,
    level: f64,
    is_personal: bool,
) -> bool {
    core::personal_gear_allows_c_grade(is_adventurer, level, is_personal)
}
