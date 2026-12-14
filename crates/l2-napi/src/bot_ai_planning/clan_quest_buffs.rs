//! Worker-safe Node-API bindings for `l2_bot_ai_planning_core::clan_quest_buffs`.

use l2_bot_ai_planning_core::clan_quest_buffs::{
    alliance_landing_candidates, ambition_eval_recovery, buffed_at, cast_candidates,
    cast_effect_key, cast_position, closest_guide_index, eval_buff_state,
    evaluate_command_can_attack, filter_rejections, follow_candidates, format_party_line,
    formation_target, guide_in_reach, hazard_samples, is_buff_rebuffable, is_damage_skill,
    is_protected_control, is_trackable, is_transient_activation_refusal, may_cast,
    newbie_eligible, parse_command, pick_nearest_point, plan_alliance_tick, prepare_raid_decision,
    push_rejection, regroup_check, route_precheck, AllianceTickInput, AmbitionActionPlan, AmbitionEngine,
    AmbitionItemCount, AmbitionStateSnapshot, BuffEffectEntry, CanAttackOutcome,
    CastEntrySnapshot, MayCastInput, Point3, SupportRejection, BUFF_DURATION_MS, GUIDES,
    GUIDE_TOWN_RADIUS, NEWBIE_BUFF_TYPES, NEWBIE_GUIDE_MAX_LEVEL, PARTY_RADIUS,
    REFRESH_THRESHOLD_MS, SUPPORT_BUFF_TYPES, TARGET_DRIFT, CAST_RANGE_MARGIN,
};
use napi_derive::napi;

// ---------------------------------------------------------------------------
// 1. BotBuffs (`bot_ai_plan_clan_buff_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsPlanClanGuide {
    pub name: String,
    pub npc_self_id: u32,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub head: u32,
}

#[napi(object)]
pub struct JsPlanClanBuffConstants {
    pub buff_duration_ms: f64,
    pub refresh_threshold_ms: f64,
    pub newbie_guide_max_level: u32,
    pub guide_town_radius: f64,
    pub guides: Vec<JsPlanClanGuide>,
    pub newbie_buff_types: Vec<String>,
    pub support_buff_types: Vec<String>,
}

#[napi(object)]
pub struct JsPlanClanBuffEffectEntry {
    pub key: Option<String>,
    pub effect_type: Option<String>,
    pub toggle: Option<bool>,
    pub expires_at: f64,
}

#[napi(object)]
pub struct JsPlanClanBuffStateEval {
    pub missing_newbie: Vec<String>,
    pub needs_newbie_refresh: bool,
    pub next_support_buff: Option<String>,
    pub needs_support_refresh: bool,
    pub wind_walk_sec: f64,
    pub shield_sec: f64,
    pub haste_sec: f64,
    pub might_sec: f64,
}

#[napi]
pub fn bot_ai_plan_clan_buff_constants() -> JsPlanClanBuffConstants {
    JsPlanClanBuffConstants {
        buff_duration_ms: BUFF_DURATION_MS,
        refresh_threshold_ms: REFRESH_THRESHOLD_MS,
        newbie_guide_max_level: NEWBIE_GUIDE_MAX_LEVEL,
        guide_town_radius: GUIDE_TOWN_RADIUS,
        guides: GUIDES
            .iter()
            .map(|g| JsPlanClanGuide {
                name: g.name.to_string(),
                npc_self_id: g.npc_self_id,
                loc_x: g.loc_x,
                loc_y: g.loc_y,
                loc_z: g.loc_z,
                head: g.head,
            })
            .collect(),
        newbie_buff_types: NEWBIE_BUFF_TYPES.iter().map(|s| (*s).to_string()).collect(),
        support_buff_types: SUPPORT_BUFF_TYPES.iter().map(|s| (*s).to_string()).collect(),
    }
}

#[napi]
pub fn bot_ai_plan_clan_buff_closest_guide_index(loc_x: f64, loc_y: f64) -> u32 {
    closest_guide_index(loc_x, loc_y) as u32
}

#[napi]
pub fn bot_ai_plan_clan_buff_guide_in_reach(
    loc_x: f64,
    loc_y: f64,
    guide_x: Option<f64>,
    guide_y: Option<f64>,
) -> bool {
    let guide = match (guide_x, guide_y) {
        (Some(gx), Some(gy)) => Some((gx, gy)),
        _ => None,
    };
    guide_in_reach(loc_x, loc_y, guide)
}

#[napi]
pub fn bot_ai_plan_clan_buff_newbie_eligible(
    level: f64,
    karma: f64,
    require_zero_karma: bool,
) -> bool {
    newbie_eligible(level, karma, require_zero_karma)
}

#[napi]
pub fn bot_ai_plan_clan_buff_rebuffable(
    key: Option<String>,
    effect_type: Option<String>,
    toggle: Option<bool>,
) -> bool {
    is_buff_rebuffable(key.as_deref(), effect_type.as_deref(), toggle)
}

#[napi]
pub fn bot_ai_plan_clan_buff_buffed_at(
    effects: Vec<JsPlanClanBuffEffectEntry>,
    at: f64,
) -> bool {
    let entries: Vec<BuffEffectEntry> = effects
        .into_iter()
        .map(|e| BuffEffectEntry {
            key: e.key,
            effect_type: e.effect_type,
            toggle: e.toggle,
            expires_at: e.expires_at,
        })
        .collect();
    buffed_at(&entries, at)
}

#[napi]
pub fn bot_ai_plan_clan_buff_eval_state(
    eligible: bool,
    threshold_ms: f64,
    rem_wind_walk: f64,
    rem_shield: f64,
    rem_haste: f64,
    rem_might: f64,
) -> JsPlanClanBuffStateEval {
    let out = eval_buff_state(
        eligible,
        threshold_ms,
        rem_wind_walk,
        rem_shield,
        rem_haste,
        rem_might,
    );
    JsPlanClanBuffStateEval {
        missing_newbie: out.missing_newbie,
        needs_newbie_refresh: out.needs_newbie_refresh,
        next_support_buff: out.next_support_buff,
        needs_support_refresh: out.needs_support_refresh,
        wind_walk_sec: out.wind_walk_sec as f64,
        shield_sec: out.shield_sec as f64,
        haste_sec: out.haste_sec as f64,
        might_sec: out.might_sec as f64,
    }
}

// ---------------------------------------------------------------------------
// 2. PartySupportMovement (`bot_ai_plan_clan_support_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsPlanClanSupportConstants {
    pub party_radius: f64,
    pub target_drift: f64,
    pub cast_range_margin: f64,
}

#[napi(object)]
pub struct JsPlanClanPoint3 {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi(object)]
pub struct JsPlanClanSupportRejection {
    pub goal: JsPlanClanPoint3,
    pub anchor: JsPlanClanPoint3,
    pub at: f64,
}

#[napi(object)]
pub struct JsPlanClanRejectionCheck {
    pub rejections: Vec<JsPlanClanSupportRejection>,
    pub rejected: bool,
}

#[napi(object)]
pub struct JsPlanClanRoutePrecheck {
    pub ok: bool,
    pub scan_radius: f64,
}

fn to_point3(p: &JsPlanClanPoint3) -> Point3 {
    Point3 {
        loc_x: p.loc_x,
        loc_y: p.loc_y,
        loc_z: p.loc_z,
    }
}

fn from_point3(p: Point3) -> JsPlanClanPoint3 {
    JsPlanClanPoint3 {
        loc_x: p.loc_x,
        loc_y: p.loc_y,
        loc_z: p.loc_z,
    }
}

#[napi]
pub fn bot_ai_plan_clan_support_constants() -> JsPlanClanSupportConstants {
    JsPlanClanSupportConstants {
        party_radius: PARTY_RADIUS,
        target_drift: TARGET_DRIFT,
        cast_range_margin: CAST_RANGE_MARGIN,
    }
}

#[napi]
pub fn bot_ai_plan_clan_support_cast_position(
    from: JsPlanClanPoint3,
    target: JsPlanClanPoint3,
    range: f64,
) -> JsPlanClanPoint3 {
    from_point3(cast_position(to_point3(&from), to_point3(&target), range))
}

#[napi]
pub fn bot_ai_plan_clan_support_follow_candidates(
    formation: JsPlanClanPoint3,
    anchor: JsPlanClanPoint3,
) -> Vec<JsPlanClanPoint3> {
    follow_candidates(to_point3(&formation), to_point3(&anchor))
        .into_iter()
        .map(from_point3)
        .collect()
}

#[napi]
pub fn bot_ai_plan_clan_support_cast_candidates(
    from: JsPlanClanPoint3,
    target: JsPlanClanPoint3,
    anchor: JsPlanClanPoint3,
    cast_range: f64,
) -> Vec<JsPlanClanPoint3> {
    cast_candidates(
        to_point3(&from),
        to_point3(&target),
        to_point3(&anchor),
        cast_range,
    )
    .into_iter()
    .map(from_point3)
    .collect()
}

#[napi]
pub fn bot_ai_plan_clan_support_filter_rejections(
    rejections: Vec<JsPlanClanSupportRejection>,
    goal: JsPlanClanPoint3,
    anchor: JsPlanClanPoint3,
    now_ms: f64,
) -> JsPlanClanRejectionCheck {
    let core_rej: Vec<SupportRejection> = rejections
        .iter()
        .map(|r| SupportRejection {
            goal: to_point3(&r.goal),
            anchor: to_point3(&r.anchor),
            at: r.at,
        })
        .collect();
    let (filtered, rejected) =
        filter_rejections(&core_rej, to_point3(&goal), to_point3(&anchor), now_ms);
    JsPlanClanRejectionCheck {
        rejections: filtered
            .into_iter()
            .map(|r| JsPlanClanSupportRejection {
                goal: from_point3(r.goal),
                anchor: from_point3(r.anchor),
                at: r.at,
            })
            .collect(),
        rejected,
    }
}

#[napi]
pub fn bot_ai_plan_clan_support_push_rejection(
    rejections: Vec<JsPlanClanSupportRejection>,
    goal: JsPlanClanPoint3,
    anchor: JsPlanClanPoint3,
    now_ms: f64,
) -> Vec<JsPlanClanSupportRejection> {
    let core_rej: Vec<SupportRejection> = rejections
        .iter()
        .map(|r| SupportRejection {
            goal: to_point3(&r.goal),
            anchor: to_point3(&r.anchor),
            at: r.at,
        })
        .collect();
    push_rejection(&core_rej, to_point3(&goal), to_point3(&anchor), now_ms)
        .into_iter()
        .map(|r| JsPlanClanSupportRejection {
            goal: from_point3(r.goal),
            anchor: from_point3(r.anchor),
            at: r.at,
        })
        .collect()
}

#[napi]
pub fn bot_ai_plan_clan_support_route_precheck(
    from: JsPlanClanPoint3,
    anchor: JsPlanClanPoint3,
    route: Vec<JsPlanClanPoint3>,
    goal: JsPlanClanPoint3,
    complete: bool,
    max_aggro_radius: f64,
) -> JsPlanClanRoutePrecheck {
    let core_route: Vec<Point3> = route.iter().map(to_point3).collect();
    let (ok, scan_radius) = route_precheck(
        to_point3(&from),
        to_point3(&anchor),
        &core_route,
        to_point3(&goal),
        complete,
        max_aggro_radius,
    );
    JsPlanClanRoutePrecheck { ok, scan_radius }
}

#[napi]
pub fn bot_ai_plan_clan_support_hazard_samples(
    waypoints: Vec<JsPlanClanPoint3>,
    goal: JsPlanClanPoint3,
    hazard: JsPlanClanPoint3,
    clearance: f64,
    max_z_diff: f64,
    endpoint_only: bool,
) -> Vec<JsPlanClanPoint3> {
    let core_wps: Vec<Point3> = waypoints.iter().map(to_point3).collect();
    hazard_samples(
        &core_wps,
        to_point3(&goal),
        to_point3(&hazard),
        clearance,
        max_z_diff,
        endpoint_only,
    )
    .into_iter()
    .map(from_point3)
    .collect()
}

// ---------------------------------------------------------------------------
// 3. HotPartyCastTracker (`bot_ai_plan_clan_cast_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsPlanClanCastEntry {
    pub same_scope: bool,
    pub same_actor: bool,
    pub skill_type: Option<String>,
    pub effect: Option<String>,
    pub stack_family: Option<String>,
    pub lands_at: f64,
    pub expected_damage: f64,
}

#[napi(object)]
pub struct JsPlanClanMayCastInput {
    pub is_enemy_skill: bool,
    pub party_companion: bool,
    pub can_attack: bool,
    pub has_scope: bool,
    pub can_taunt: bool,
    pub skill_type: Option<String>,
    pub effect: Option<String>,
    pub stack_family: Option<String>,
    pub source_target: Option<String>,
    pub target_hp: f64,
    pub expected_damage: f64,
    pub hit_ms: f64,
    pub now_ms: f64,
    pub target_protected_control: bool,
    pub impairment_disabled: bool,
    pub impairment_rooted: bool,
    pub entries: Vec<JsPlanClanCastEntry>,
}

#[napi(object)]
pub struct JsPlanClanMayCastDecision {
    pub allowed: bool,
    pub need_area_check: bool,
}

#[napi]
pub fn bot_ai_plan_clan_cast_effect_key(
    skill_type: Option<String>,
    effect: Option<String>,
    stack_family: Option<String>,
) -> Option<String> {
    cast_effect_key(
        skill_type.as_deref(),
        effect.as_deref(),
        stack_family.as_deref(),
    )
}

#[napi]
pub fn bot_ai_plan_clan_cast_is_damage_skill(skill_type: Option<String>) -> bool {
    is_damage_skill(skill_type.as_deref())
}

#[napi]
pub fn bot_ai_plan_clan_cast_is_protected_control(
    scope_dest_id: Option<f64>,
    target_id: Option<f64>,
    effect_keys: Vec<String>,
    pending_effects: Vec<String>,
) -> bool {
    is_protected_control(scope_dest_id, target_id, &effect_keys, &pending_effects)
}

#[napi]
pub fn bot_ai_plan_clan_cast_is_trackable(
    party_companion: bool,
    has_follow_session: bool,
    has_scope: bool,
    target_attackable: bool,
    target_online: bool,
    is_enemy_skill: bool,
) -> bool {
    is_trackable(
        party_companion,
        has_follow_session,
        has_scope,
        target_attackable,
        target_online,
        is_enemy_skill,
    )
}

#[napi]
pub fn bot_ai_plan_clan_cast_may_cast(
    input: JsPlanClanMayCastInput,
) -> JsPlanClanMayCastDecision {
    let core_in = MayCastInput {
        is_enemy_skill: input.is_enemy_skill,
        party_companion: input.party_companion,
        can_attack: input.can_attack,
        has_scope: input.has_scope,
        can_taunt: input.can_taunt,
        skill_type: input.skill_type,
        effect: input.effect,
        stack_family: input.stack_family,
        source_target: input.source_target,
        target_hp: input.target_hp,
        expected_damage: input.expected_damage,
        hit_ms: input.hit_ms,
        now_ms: input.now_ms,
        target_protected_control: input.target_protected_control,
        impairment_disabled: input.impairment_disabled,
        impairment_rooted: input.impairment_rooted,
        entries: input
            .entries
            .into_iter()
            .map(|e| CastEntrySnapshot {
                same_scope: e.same_scope,
                same_actor: e.same_actor,
                skill_type: e.skill_type,
                effect: e.effect,
                stack_family: e.stack_family,
                lands_at: e.lands_at,
                expected_damage: e.expected_damage,
            })
            .collect(),
    };
    let res = may_cast(&core_in);
    JsPlanClanMayCastDecision {
        allowed: res.allowed,
        need_area_check: res.need_area_check,
    }
}

// ---------------------------------------------------------------------------
// 4. ClanCommandParty (`bot_ai_plan_clan_cmd_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsPlanClanParsedCommand {
    pub matched: bool,
    pub kind: String,
    pub action: String,
    pub selector: Option<String>,
    pub order: Option<String>,
    pub party_number: Option<u32>,
    pub arg: Option<String>,
}

#[napi(object)]
pub struct JsPlanClanRegroupCheck {
    pub active: bool,
    pub expired: bool,
}

#[napi]
pub fn bot_ai_plan_clan_cmd_parse(text: String) -> JsPlanClanParsedCommand {
    let p = parse_command(&text);
    JsPlanClanParsedCommand {
        matched: p.matched,
        kind: p.kind,
        action: p.action,
        selector: p.selector,
        order: p.order,
        party_number: p.party_number,
        arg: p.arg,
    }
}

#[napi]
pub fn bot_ai_plan_clan_cmd_formation_target(
    commander_x: f64,
    commander_y: f64,
    commander_z: f64,
    commander_head: f64,
    group_number: i32,
    member_index: u32,
) -> JsPlanClanPoint3 {
    from_point3(formation_target(
        commander_x,
        commander_y,
        commander_z,
        commander_head,
        group_number,
        member_index,
    ))
}

#[napi]
pub fn bot_ai_plan_clan_cmd_regroup_check(
    movement: String,
    regroup_until: f64,
    now_ms: f64,
    all_have_targets: bool,
    member_distances: Vec<f64>,
) -> JsPlanClanRegroupCheck {
    let r = regroup_check(
        &movement,
        regroup_until,
        now_ms,
        all_have_targets,
        &member_distances,
    );
    JsPlanClanRegroupCheck {
        active: r.active,
        expired: r.expired,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_ai_plan_clan_cmd_can_attack(
    in_group: bool,
    regrouping: bool,
    bot_siege_party: bool,
    siege_monster_match: bool,
    bot_stay: bool,
    has_stay_location: bool,
    stay_dist_to_target: f64,
    player_siege_castle: bool,
    siege_defense_post: bool,
    focus_match: bool,
    target_is_guard: bool,
) -> String {
    match evaluate_command_can_attack(
        in_group,
        regrouping,
        bot_siege_party,
        siege_monster_match,
        bot_stay,
        has_stay_location,
        stay_dist_to_target,
        player_siege_castle,
        siege_defense_post,
        focus_match,
        target_is_guard,
    ) {
        CanAttackOutcome::Allow => "allow".to_string(),
        CanAttackOutcome::Deny => "deny".to_string(),
        CanAttackOutcome::CheckSiegeDefender => "check_siege_defender".to_string(),
        CanAttackOutcome::CheckGuardAttacking => "check_guard_attacking".to_string(),
    }
}

#[napi]
pub fn bot_ai_plan_clan_cmd_prepare_raid(
    pending: bool,
    has_action: bool,
    combat: bool,
    provider_is_self: bool,
    waiting_self: bool,
    all_raid_ready: bool,
) -> u32 {
    u32::from(prepare_raid_decision(
        pending,
        has_action,
        combat,
        provider_is_self,
        waiting_self,
        all_raid_ready,
    ))
}

#[napi]
pub fn bot_ai_plan_clan_cmd_format_party_line(
    number: i32,
    leader_name: Option<String>,
    roster_count: u32,
    movement: String,
    member_names: Vec<String>,
    member_dead: Vec<bool>,
) -> String {
    format_party_line(
        number,
        leader_name.as_deref(),
        roster_count as usize,
        &movement,
        &member_names,
        &member_dead,
    )
}

// ---------------------------------------------------------------------------
// 5. ClanAmbitionQuestAI (`bot_ai_plan_clan_amb_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsPlanClanAmbitionItem {
    pub id: u32,
    pub amount: f64,
}

#[napi(object)]
pub struct JsPlanClanAmbitionState {
    pub attempt: Option<String>,
    pub cond: f64,
    pub fritz_kills: Option<u32>,
    pub lutz_kills: Option<u32>,
    pub kurtz_kills: Option<u32>,
}

#[napi(object)]
pub struct JsPlanClanAmbitionAction {
    pub kind: String,
    pub event: Option<String>,
    pub encounter_kind: Option<String>,
    pub npc_id: Option<u32>,
    pub mob_ids: Vec<u32>,
}

#[napi(object)]
pub struct JsPlanClanAmbitionDeathResult {
    pub should_backoff: bool,
    pub backoff_count: u32,
    pub backoff_until: f64,
}

#[napi(object)]
pub struct JsPlanClanAmbitionLeaderGate {
    pub decision: String,
    pub retry_at: Option<f64>,
}

fn to_ambition_state(s: JsPlanClanAmbitionState) -> AmbitionStateSnapshot {
    AmbitionStateSnapshot {
        attempt: s.attempt,
        cond: if s.cond.is_finite() { s.cond as i64 } else { 0 },
        fritz_kills: s.fritz_kills,
        lutz_kills: s.lutz_kills,
        kurtz_kills: s.kurtz_kills,
    }
}

fn to_ambition_items(items: Vec<JsPlanClanAmbitionItem>) -> Vec<AmbitionItemCount> {
    items
        .into_iter()
        .map(|i| AmbitionItemCount {
            id: i.id,
            amount: if i.amount.is_finite() { i.amount as i64 } else { 0 },
        })
        .collect()
}

fn from_ambition_action(a: AmbitionActionPlan) -> JsPlanClanAmbitionAction {
    JsPlanClanAmbitionAction {
        kind: a.kind,
        event: a.event,
        encounter_kind: a.encounter_kind,
        npc_id: a.npc_id,
        mob_ids: a.mob_ids,
    }
}

#[napi]
pub struct BotAiPlanClanAmbitionEngine {
    inner: AmbitionEngine,
}

#[napi]
pub fn bot_ai_plan_clan_amb_create() -> BotAiPlanClanAmbitionEngine {
    BotAiPlanClanAmbitionEngine {
        inner: AmbitionEngine::new(),
    }
}

#[napi]
impl BotAiPlanClanAmbitionEngine {
    #[napi]
    pub fn record_death(
        &mut self,
        id: f64,
        state: JsPlanClanAmbitionState,
        items: Vec<JsPlanClanAmbitionItem>,
        lacks_shots: bool,
        now_ms: f64,
    ) -> JsPlanClanAmbitionDeathResult {
        let out = self.inner.record_death(
            id as i64,
            &to_ambition_state(state),
            &to_ambition_items(items),
            lacks_shots,
            now_ms,
        );
        JsPlanClanAmbitionDeathResult {
            should_backoff: out.should_backoff,
            backoff_count: out.backoff_count,
            backoff_until: out.backoff_until,
        }
    }

    #[napi]
    pub fn clear_death_state(&mut self, id: f64) {
        self.inner.clear_death_state(id as i64);
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn check_tick_action(
        &mut self,
        id: Option<f64>,
        eligible: bool,
        state: JsPlanClanAmbitionState,
        items: Vec<JsPlanClanAmbitionItem>,
        bot_sp: f64,
        raise_cost: f64,
        now_ms: f64,
    ) -> Option<JsPlanClanAmbitionAction> {
        let bot_id = id.filter(|v| v.is_finite()).map(|v| v as i64);
        self.inner
            .check_tick_action(
                bot_id,
                eligible,
                &to_ambition_state(state),
                &to_ambition_items(items),
                bot_sp,
                raise_cost,
                now_ms,
            )
            .map(from_ambition_action)
    }

    #[napi]
    pub fn clear_activation_retry(&mut self, id: f64) {
        self.inner.clear_activation_retry(id as i64);
    }

    #[napi]
    pub fn set_activation_retry(&mut self, id: f64, retry_ms: f64, now_ms: f64) -> f64 {
        self.inner.set_activation_retry(id as i64, retry_ms, now_ms)
    }

    #[napi]
    #[allow(clippy::too_many_arguments)]
    pub fn check_leader_gate(
        &mut self,
        id: f64,
        is_cold: bool,
        seal_held: bool,
        life_sp: f64,
        raise_cost: f64,
        busy_flags: bool,
        now_ms: f64,
    ) -> JsPlanClanAmbitionLeaderGate {
        let (decision, retry_at) = self.inner.check_leader_gate(
            id as i64, is_cold, seal_held, life_sp, raise_cost, busy_flags, now_ms,
        );
        JsPlanClanAmbitionLeaderGate {
            decision: decision.to_string(),
            retry_at,
        }
    }
}

#[napi]
pub fn bot_ai_plan_clan_amb_eval_recovery(
    threat_present: bool,
    hp_ratio: f64,
    mp_ratio: f64,
    should_rest_mana: bool,
    recovering: bool,
) -> bool {
    ambition_eval_recovery(
        threat_present,
        hp_ratio,
        mp_ratio,
        should_rest_mana,
        recovering,
    )
}

#[napi]
pub fn bot_ai_plan_clan_amb_is_transient_refusal(reason: Option<String>) -> bool {
    is_transient_activation_refusal(reason.as_deref())
}

// ---------------------------------------------------------------------------
// 6. ClanAllianceQuestAI (`bot_ai_plan_clan_alliance_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsPlanClanPoint2 {
    pub x: f64,
    pub y: f64,
}

#[napi(object)]
pub struct JsPlanClanAllianceTickInput {
    pub valid_state: bool,
    pub stage: String,
    pub leader_online_alive: bool,
    pub spot_relocation: bool,
    pub member_pledged: bool,
    pub member_loyalty_delivered: bool,
    pub member_herb: bool,
    pub member_blood: bool,
    pub member_delivered: bool,
    pub member_blood_delivered: bool,
    pub ritual_complete: bool,
    pub delivered_count: u32,
    pub blood_obtained: bool,
    pub has_chests: bool,
    pub chest_bingo: u32,
    pub chest_deadline: f64,
    pub chest_token: Option<String>,
    pub prev_action_key: Option<String>,
    pub retry_at: f64,
    pub now_ms: f64,
    pub is_casting: bool,
    pub has_threat: bool,
    pub hp_ratio: f64,
    pub mp_ratio: f64,
    pub needs_mana_for_herb: bool,
    pub recovering: bool,
}

#[napi(object)]
pub struct JsPlanClanAllianceTickPlan {
    pub kind: String,
    pub next_action_key: Option<String>,
    pub action_changed: bool,
    pub report_code: Option<String>,
    pub report_kind: Option<String>,
    pub needs_delivery: bool,
    pub delivery_return_false: bool,
}

#[napi]
pub fn bot_ai_plan_clan_alliance_landing_candidates(
    center_x: f64,
    center_y: f64,
    bot_id: f64,
) -> Vec<JsPlanClanPoint2> {
    alliance_landing_candidates(center_x, center_y, bot_id)
        .into_iter()
        .map(|(x, y)| JsPlanClanPoint2 { x, y })
        .collect()
}

#[napi]
pub fn bot_ai_plan_clan_alliance_plan_tick(
    input: JsPlanClanAllianceTickInput,
) -> JsPlanClanAllianceTickPlan {
    let out = plan_alliance_tick(&AllianceTickInput {
        valid_state: input.valid_state,
        stage: input.stage,
        leader_online_alive: input.leader_online_alive,
        spot_relocation: input.spot_relocation,
        member_pledged: input.member_pledged,
        member_loyalty_delivered: input.member_loyalty_delivered,
        member_herb: input.member_herb,
        member_blood: input.member_blood,
        member_delivered: input.member_delivered,
        member_blood_delivered: input.member_blood_delivered,
        ritual_complete: input.ritual_complete,
        delivered_count: input.delivered_count,
        blood_obtained: input.blood_obtained,
        has_chests: input.has_chests,
        chest_bingo: input.chest_bingo,
        chest_deadline: input.chest_deadline,
        chest_token: input.chest_token,
        prev_action_key: input.prev_action_key,
        retry_at: input.retry_at,
        now_ms: input.now_ms,
        is_casting: input.is_casting,
        has_threat: input.has_threat,
        hp_ratio: input.hp_ratio,
        mp_ratio: input.mp_ratio,
        needs_mana_for_herb: input.needs_mana_for_herb,
        recovering: input.recovering,
    });
    JsPlanClanAllianceTickPlan {
        kind: out.kind,
        next_action_key: out.next_action_key,
        action_changed: out.action_changed,
        report_code: out.report_code,
        report_kind: out.report_kind,
        needs_delivery: out.needs_delivery,
        delivery_return_false: out.delivery_return_false,
    }
}

#[napi]
pub fn bot_ai_plan_clan_alliance_pick_nearest(
    bot_x: f64,
    bot_y: f64,
    points: Vec<JsPlanClanPoint2>,
) -> Option<u32> {
    let raw: Vec<(f64, f64)> = points.into_iter().map(|p| (p.x, p.y)).collect();
    pick_nearest_point(bot_x, bot_y, &raw).map(|idx| idx as u32)
}
