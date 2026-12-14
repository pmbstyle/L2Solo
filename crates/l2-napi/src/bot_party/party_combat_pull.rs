//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_party_core::party_combat_pull`.

use l2_bot_party_core::party_combat_pull::{
    self as core, AwareMember, AwareNpcAttack, AwareNpcThreatCheck, AwarePartyNpc, Point2, Point3,
    PullCompanion, PullCrowdRecord, PullRankCandidate, RaidBuffMember, RaidClaimEntry,
    RaidPickupMember, RaidPickupTarget, RaidTankCandidate, RechargeCandidate,
};
use napi_derive::napi;

// ============================================================================
// Shared Point / Result N-API Objects
// ============================================================================

#[napi(object)]
pub struct JsPoint3 {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi(object)]
pub struct JsPoint2 {
    pub loc_x: f64,
    pub loc_y: f64,
}

impl From<JsPoint3> for Point3 {
    fn from(p: JsPoint3) -> Self {
        Self {
            x: p.loc_x,
            y: p.loc_y,
            z: p.loc_z,
        }
    }
}

impl From<Point3> for JsPoint3 {
    fn from(p: Point3) -> Self {
        Self {
            loc_x: p.x,
            loc_y: p.y,
            loc_z: p.z,
        }
    }
}

// ============================================================================
// 1. PartyPulling (`bot_party_pull_*`)
// ============================================================================

#[napi(object)]
pub struct JsPullCompanionIn {
    pub role: String,
    pub actor_id: f64,
}

#[napi(object)]
pub struct JsPullerResolutionOut {
    pub kind: String,
    pub companion_index: Option<u32>,
}

#[napi]
pub fn bot_party_pull_resolve_puller(
    pull_mode: String,
    has_leader_actor: bool,
    assigned_puller_id: f64,
    companions: Vec<JsPullCompanionIn>,
) -> JsPullerResolutionOut {
    let refs: Vec<PullCompanion<'_>> = companions
        .iter()
        .map(|c| PullCompanion {
            role: &c.role,
            actor_id: c.actor_id,
        })
        .collect();
    let res = core::resolve_puller(&pull_mode, has_leader_actor, assigned_puller_id, &refs);
    JsPullerResolutionOut {
        kind: res.kind.as_str().to_string(),
        companion_index: res.companion_index,
    }
}

#[napi(object)]
pub struct JsPullPauseOut {
    pub reason: Option<String>,
    pub clear_recovery: bool,
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_pull_pause_eval(
    has_regroup: bool,
    leader_dead: bool,
    has_recovery: bool,
    recovery_expires_at: f64,
    now: f64,
    combat_active: bool,
    puller_seated: bool,
    seated_count: u32,
    member_count: u32,
    has_pending_support: bool,
) -> JsPullPauseOut {
    let res = core::eval_pull_pause(
        has_regroup,
        leader_dead,
        has_recovery,
        recovery_expires_at,
        now,
        combat_active,
        puller_seated,
        seated_count,
        member_count,
        has_pending_support,
    );
    JsPullPauseOut {
        reason: res.reason.map(|s| s.to_string()),
        clear_recovery: res.clear_recovery,
    }
}

#[napi]
pub fn bot_party_pull_attack_range(role: String, skill_range: f64) -> f64 {
    core::pull_attack_range(&role, skill_range)
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_pull_actor_can_engage(
    has_actor: bool,
    has_target: bool,
    protected_raid: bool,
    actor_x: f64,
    actor_y: f64,
    target_x: f64,
    target_y: f64,
    role: String,
    skill_range: f64,
) -> bool {
    core::actor_can_engage(
        has_actor,
        has_target,
        protected_raid,
        actor_x,
        actor_y,
        target_x,
        target_y,
        &role,
        skill_range,
    )
}

#[napi]
pub fn bot_party_pull_target_delivered(
    has_leader: bool,
    has_target: bool,
    leader_x: f64,
    leader_y: f64,
    target_x: f64,
    target_y: f64,
) -> bool {
    core::target_delivered_to_camp(
        has_leader,
        has_target,
        leader_x,
        leader_y,
        target_x,
        target_y,
    )
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_pull_travelling_away(
    enabled: bool,
    puller_is_bot: bool,
    phase: String,
    has_leader: bool,
    puller_x: f64,
    puller_y: f64,
    leader_x: f64,
    leader_y: f64,
) -> bool {
    core::travelling_puller_away_from_camp(
        enabled,
        puller_is_bot,
        &phase,
        has_leader,
        puller_x,
        puller_y,
        leader_x,
        leader_y,
    )
}

#[napi]
pub fn bot_party_pull_party_reference_level(levels: Vec<f64>, leader_level: f64) -> f64 {
    core::party_reference_level(&levels, leader_level)
}

#[napi]
pub fn bot_party_pull_social_radius(help_radius: f64, max_aggro_radius: f64) -> f64 {
    core::pull_social_radius(help_radius, max_aggro_radius)
}

#[napi(object)]
pub struct JsPullCrowdRecordIn {
    pub id: f64,
    pub x: f64,
    pub y: f64,
}

#[napi(object)]
pub struct JsPullScoreOut {
    pub score: f64,
    pub reasons: Vec<String>,
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_pull_score_target(
    reference_level: f64,
    raw_target_level: f64,
    social_allies: f64,
    target_id: f64,
    target_x: f64,
    target_y: f64,
    leader_x: f64,
    leader_y: f64,
    bot_x: f64,
    bot_y: f64,
    crowd_records: Vec<JsPullCrowdRecordIn>,
) -> JsPullScoreOut {
    let recs: Vec<PullCrowdRecord> = crowd_records
        .into_iter()
        .map(|r| PullCrowdRecord {
            id: r.id,
            x: r.x,
            y: r.y,
        })
        .collect();
    let out = core::score_pull_target(
        reference_level,
        raw_target_level,
        social_allies,
        target_id,
        target_x,
        target_y,
        leader_x,
        leader_y,
        bot_x,
        bot_y,
        &recs,
    );
    JsPullScoreOut {
        score: out.score,
        reasons: out.reasons,
    }
}

#[napi(object)]
pub struct JsPullRankCandidateIn {
    pub score: f64,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi]
pub fn bot_party_pull_rank_candidates(
    bot_x: f64,
    bot_y: f64,
    bot_z: f64,
    candidates: Vec<JsPullRankCandidateIn>,
) -> Vec<u32> {
    let cands: Vec<PullRankCandidate> = candidates
        .into_iter()
        .map(|c| PullRankCandidate {
            score: c.score,
            x: c.loc_x,
            y: c.loc_y,
            z: c.loc_z,
        })
        .collect();
    core::rank_pull_candidates(bot_x, bot_y, bot_z, &cands)
}

#[napi]
pub fn bot_party_pull_rank_by_distance(
    bot_x: f64,
    bot_y: f64,
    bot_z: f64,
    points: Vec<JsPoint3>,
    max_distance: Option<f64>,
) -> Vec<u32> {
    let pts: Vec<Point3> = points.into_iter().map(Into::into).collect();
    core::rank_points_by_distance(bot_x, bot_y, bot_z, &pts, max_distance)
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_pull_should_abandon(
    has_npc: bool,
    is_dead: bool,
    is_protected: bool,
    leader_x: f64,
    leader_y: f64,
    leader_z: f64,
    npc_x: f64,
    npc_y: f64,
    npc_z: f64,
) -> bool {
    core::should_abandon_pull_target(
        has_npc,
        is_dead,
        is_protected,
        leader_x,
        leader_y,
        leader_z,
        npc_x,
        npc_y,
        npc_z,
    )
}

#[napi(object)]
pub struct JsPullKeepMoveOut {
    pub keep: bool,
    pub reset_stuck: bool,
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_pull_keep_move(
    has_move_target: bool,
    move_phase: Option<String>,
    phase: String,
    moving: bool,
    has_stuck_ticks: bool,
    move_target_x: f64,
    move_target_y: f64,
    move_target_z: f64,
    target_x: f64,
    target_y: f64,
    target_z: f64,
) -> JsPullKeepMoveOut {
    let out = core::eval_keep_pull_move(
        has_move_target,
        move_phase.as_deref(),
        &phase,
        moving,
        has_stuck_ticks,
        move_target_x,
        move_target_y,
        move_target_z,
        target_x,
        target_y,
        target_z,
    );
    JsPullKeepMoveOut {
        keep: out.keep,
        reset_stuck: out.reset_stuck,
    }
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_pull_is_unreachable(
    phase: String,
    bot_x: f64,
    bot_y: f64,
    bot_z: f64,
    target_x: f64,
    target_y: f64,
    target_z: f64,
    diag_changed: bool,
    low_lod_warp: bool,
    route_usable_false: bool,
) -> bool {
    core::is_pull_route_unreachable(
        &phase,
        bot_x,
        bot_y,
        bot_z,
        target_x,
        target_y,
        target_z,
        diag_changed,
        low_lod_warp,
        route_usable_false,
    )
}

#[napi(object)]
pub struct JsPullPhaseStepOut {
    pub outcome: String,
    pub next_phase: String,
    pub clear_move: bool,
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_pull_eval_phase_step(
    phase: String,
    bot_x: f64,
    bot_y: f64,
    bot_z: f64,
    target_x: f64,
    target_y: f64,
    target_z: f64,
    leader_x: f64,
    leader_y: f64,
    leader_z: f64,
    target_dest_matches_bot: bool,
    aggro_in_flight: bool,
    aggro_requested_at: f64,
    now: f64,
) -> JsPullPhaseStepOut {
    let out = core::eval_pull_phase_step(
        &phase,
        bot_x,
        bot_y,
        bot_z,
        target_x,
        target_y,
        target_z,
        leader_x,
        leader_y,
        leader_z,
        target_dest_matches_bot,
        aggro_in_flight,
        aggro_requested_at,
        now,
    );
    JsPullPhaseStepOut {
        outcome: out.outcome.to_string(),
        next_phase: out.next_phase,
        clear_move: out.clear_move,
    }
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_pull_eval_current(
    has_puller_actor: bool,
    has_leader_actor: bool,
    puller_x: f64,
    puller_y: f64,
    leader_x: f64,
    leader_y: f64,
    has_target: bool,
    target_x: f64,
    target_y: f64,
    source: String,
    phase: String,
    companion_engageable: bool,
) -> bool {
    core::eval_pull_current_engageable(
        has_puller_actor,
        has_leader_actor,
        puller_x,
        puller_y,
        leader_x,
        leader_y,
        has_target,
        target_x,
        target_y,
        &source,
        &phase,
        companion_engageable,
    )
}

// ============================================================================
// 2. PartyRaidCombat (`bot_party_raid_combat_*`)
// ============================================================================

#[napi(object)]
pub struct JsRaidTankCandidateIn {
    pub actor_id: f64,
    pub role: String,
    pub is_helper: bool,
}

#[napi]
pub fn bot_party_raid_combat_main_tank(
    party_leader_id: f64,
    candidates: Vec<JsRaidTankCandidateIn>,
) -> Option<u32> {
    let refs: Vec<RaidTankCandidate<'_>> = candidates
        .iter()
        .map(|c| RaidTankCandidate {
            actor_id: c.actor_id,
            role: &c.role,
            is_helper: c.is_helper,
        })
        .collect();
    core::main_raid_tank_index(party_leader_id, &refs)
}

#[napi]
pub fn bot_party_raid_combat_action_key(target_id: f64, effect: String, skill_id: f64) -> String {
    core::raid_action_key(target_id, &effect, skill_id)
}

#[napi(object)]
pub struct JsRaidPickupMemberIn {
    pub actor_id: f64,
    pub role: String,
    pub is_music_fighter: bool,
    pub is_main_tank: bool,
    pub is_player_leader: bool,
    pub is_helper: bool,
    pub casts: bool,
    pub can_use_basic_action: bool,
    pub can_move: bool,
    pub has_aggression: bool,
    pub aggression_usable: bool,
    pub aggression_distance: f64,
    pub aggression_effect: String,
    pub aggression_skill_id: f64,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi(object)]
pub struct JsRaidPickupTargetIn {
    pub id: f64,
    pub is_boss: bool,
    pub alive: bool,
    pub dest_id: f64,
    pub disabled: bool,
    pub rooted: bool,
    pub is_focus_minion: bool,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi(object)]
pub struct JsRaidClaimEntryIn {
    pub key: String,
    pub until: f64,
}

#[napi(object)]
pub struct JsRaidPickupResultOut {
    pub member_index: Option<u32>,
    pub target_index: Option<u32>,
    pub prune_claims: bool,
}

#[napi]
pub fn bot_party_raid_combat_minion_pickup(
    now: f64,
    members: Vec<JsRaidPickupMemberIn>,
    targets: Vec<JsRaidPickupTargetIn>,
    claims: Vec<JsRaidClaimEntryIn>,
) -> JsRaidPickupResultOut {
    let m_refs: Vec<RaidPickupMember<'_>> = members
        .iter()
        .map(|m| RaidPickupMember {
            actor_id: m.actor_id,
            role: &m.role,
            is_music_fighter: m.is_music_fighter,
            is_main_tank: m.is_main_tank,
            is_player_leader: m.is_player_leader,
            is_helper: m.is_helper,
            casts: m.casts,
            can_use_basic_action: m.can_use_basic_action,
            can_move: m.can_move,
            has_aggression: m.has_aggression,
            aggression_usable: m.aggression_usable,
            aggression_distance: m.aggression_distance,
            aggression_effect: &m.aggression_effect,
            aggression_skill_id: m.aggression_skill_id,
            x: m.loc_x,
            y: m.loc_y,
            z: m.loc_z,
        })
        .collect();
    let t_vals: Vec<RaidPickupTarget> = targets
        .into_iter()
        .map(|t| RaidPickupTarget {
            id: t.id,
            is_boss: t.is_boss,
            alive: t.alive,
            dest_id: t.dest_id,
            disabled: t.disabled,
            rooted: t.rooted,
            is_focus_minion: t.is_focus_minion,
            x: t.loc_x,
            y: t.loc_y,
            z: t.loc_z,
        })
        .collect();
    let c_refs: Vec<RaidClaimEntry<'_>> = claims
        .iter()
        .map(|c| RaidClaimEntry {
            key: &c.key,
            until: c.until,
        })
        .collect();
    let out = core::raid_minion_pickup(now, &m_refs, &t_vals, &c_refs);
    JsRaidPickupResultOut {
        member_index: out.member_index,
        target_index: out.target_index,
        prune_claims: out.prune_claims,
    }
}

#[napi]
pub fn bot_party_raid_combat_anchor_covered(
    has_anchor: bool,
    anchor_alive: bool,
    anchor_hp: f64,
    anchor_max_hp: f64,
    anchor_heal_below: f64,
    rescue_at: f64,
    has_incoming_heal: bool,
) -> bool {
    core::anchor_covered_for_support(
        has_anchor,
        anchor_alive,
        anchor_hp,
        anchor_max_hp,
        anchor_heal_below,
        rescue_at,
        has_incoming_heal,
    )
}

#[napi]
pub fn bot_party_raid_combat_in_ally_range(
    radius: f64,
    has_locs: bool,
    px: f64,
    py: f64,
    tx: f64,
    ty: f64,
) -> bool {
    core::in_ally_cast_range(radius, has_locs, px, py, tx, ty)
}

#[napi(object)]
pub struct JsRaidBuffMemberIn {
    pub actor_id: f64,
    pub role: String,
    pub is_music_fighter: bool,
    pub is_player_leader: bool,
    pub mp: f64,
    pub max_mp: f64,
    pub casts: bool,
    pub has_pending_support: bool,
    pub pending_has_expires_at: bool,
    pub pending_expires_at: f64,
    pub can_cast: bool,
    pub needs_rebuff: bool,
    pub rebuff_until: f64,
    pub under_attack_by_id: bool,
    pub anchor_has_incoming_heal: bool,
}

#[napi(object)]
pub struct JsRaidBuffPlanOut {
    pub heal_below: f64,
    pub recovery_support_indices: Vec<u32>,
    pub support_indices: Vec<u32>,
    pub clear_pending_indices: Vec<u32>,
    pub clear_rebuff_by_time_indices: Vec<u32>,
    pub check_rebuff_indices: Vec<u32>,
    pub assigned_rebuff_until: Vec<f64>,
    pub ready_provider_indices: Vec<u32>,
    pub regular_ready_indices: Vec<u32>,
    pub music_ready_indices: Vec<u32>,
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_raid_combat_eval_buffs(
    now: f64,
    has_regular_providers: bool,
    has_anchor: bool,
    anchor_role: String,
    anchor_alive: bool,
    anchor_hp: f64,
    anchor_max_hp: f64,
    anchor_heal_below_override: Option<f64>,
    raid_tank_heal_below: f64,
    default_heal_below: f64,
    rescue_at: f64,
    session_index: Option<u32>,
    under_attack: bool,
    has_under_attack_ids: bool,
    members: Vec<JsRaidBuffMemberIn>,
) -> JsRaidBuffPlanOut {
    let m_refs: Vec<RaidBuffMember<'_>> = members
        .iter()
        .map(|m| RaidBuffMember {
            actor_id: m.actor_id,
            role: &m.role,
            is_music_fighter: m.is_music_fighter,
            is_player_leader: m.is_player_leader,
            mp: m.mp,
            max_mp: m.max_mp,
            casts: m.casts,
            has_pending_support: m.has_pending_support,
            pending_has_expires_at: m.pending_has_expires_at,
            pending_expires_at: m.pending_expires_at,
            can_cast: m.can_cast,
            needs_rebuff: m.needs_rebuff,
            rebuff_until: m.rebuff_until,
            under_attack_by_id: m.under_attack_by_id,
            anchor_has_incoming_heal: m.anchor_has_incoming_heal,
        })
        .collect();
    let out = core::eval_raid_buff_plan(
        now,
        has_regular_providers,
        has_anchor,
        &anchor_role,
        anchor_alive,
        anchor_hp,
        anchor_max_hp,
        anchor_heal_below_override,
        raid_tank_heal_below,
        default_heal_below,
        rescue_at,
        session_index,
        under_attack,
        has_under_attack_ids,
        &m_refs,
    );
    JsRaidBuffPlanOut {
        heal_below: out.heal_below,
        recovery_support_indices: out.recovery_support_indices,
        support_indices: out.support_indices,
        clear_pending_indices: out.clear_pending_indices,
        clear_rebuff_by_time_indices: out.clear_rebuff_by_time_indices,
        check_rebuff_indices: out.check_rebuff_indices,
        assigned_rebuff_until: out.assigned_rebuff_until,
        ready_provider_indices: out.ready_provider_indices,
        regular_ready_indices: out.regular_ready_indices,
        music_ready_indices: out.music_ready_indices,
    }
}

#[napi]
pub fn bot_party_raid_combat_healing_range(heal_skill_distance: f64) -> f64 {
    core::raid_healing_range(heal_skill_distance)
}

#[napi(object)]
pub struct JsRechargeCandidateIn {
    pub actor_id: f64,
    pub role: String,
    pub is_ranged: bool,
    pub mp: f64,
    pub max_mp: f64,
    pub excluded: bool,
}

#[napi]
pub fn bot_party_raid_combat_rank_recharge(
    combat: bool,
    candidates: Vec<JsRechargeCandidateIn>,
) -> Vec<u32> {
    let refs: Vec<RechargeCandidate<'_>> = candidates
        .iter()
        .map(|c| RechargeCandidate {
            actor_id: c.actor_id,
            role: &c.role,
            is_ranged: c.is_ranged,
            mp: c.mp,
            max_mp: c.max_mp,
            excluded: c.excluded,
        })
        .collect();
    core::rank_recharge_candidates(combat, &refs)
}

#[napi]
pub fn bot_party_raid_combat_recharge_approach_goals(
    from: JsPoint3,
    anchor: JsPoint3,
    target: JsPoint3,
    skill_distance: f64,
    heal_range: f64,
    cast_range_margin: f64,
) -> Vec<JsPoint3> {
    core::recharge_approach_goals(
        from.into(),
        anchor.into(),
        target.into(),
        skill_distance,
        heal_range,
        cast_range_margin,
    )
    .into_iter()
    .map(Into::into)
    .collect()
}

#[napi]
pub fn bot_party_raid_combat_recharge_route_guard(
    anchor_ready: bool,
    center: JsPoint3,
    bot_loc: JsPoint3,
    heal_range: f64,
    complete: bool,
    route: Vec<JsPoint3>,
) -> bool {
    let r: Vec<Point3> = route.into_iter().map(Into::into).collect();
    core::recharge_route_guard(
        anchor_ready,
        center.into(),
        bot_loc.into(),
        heal_range,
        complete,
        &r,
    )
}

#[napi(object)]
pub struct JsRaidTickPhaseOut {
    pub boss_held_by_tank: bool,
    pub wait_for_tank: bool,
    pub combat_target_is_boss: bool,
    pub should_taunt_boss: bool,
    pub decision_action: String,
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_raid_combat_tick_phase(
    is_raid_tank: bool,
    raid_tank_alive: bool,
    boss_dest_id: f64,
    raid_tank_id: f64,
    bot_id: f64,
    raid_opened_boss_id: f64,
    boss_id: f64,
    has_focus_minion: bool,
    has_aggression: bool,
    aggression_usable: bool,
    can_attempt_boss_taunt: bool,
) -> JsRaidTickPhaseOut {
    let out = core::eval_raid_tick_phase(
        is_raid_tank,
        raid_tank_alive,
        boss_dest_id,
        raid_tank_id,
        bot_id,
        raid_opened_boss_id,
        boss_id,
        has_focus_minion,
        has_aggression,
        aggression_usable,
        can_attempt_boss_taunt,
    );
    JsRaidTickPhaseOut {
        boss_held_by_tank: out.boss_held_by_tank,
        wait_for_tank: out.wait_for_tank,
        combat_target_is_boss: out.combat_target_is_boss,
        should_taunt_boss: out.should_taunt_boss,
        decision_action: out.decision_action.to_string(),
    }
}

#[napi(object)]
pub struct JsRaidHealerTickOut {
    pub wounded_anchor: bool,
    pub mode: String,
    pub should_sit: bool,
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_raid_combat_tick_healer(
    has_support_anchor: bool,
    anchor_in_support_members: bool,
    anchor_is_raid_tank: bool,
    anchor_hp: f64,
    anchor_max_hp: f64,
    raid_tank_heal_below: f64,
    default_heal_below: f64,
    heal_range: f64,
    dist_to_anchor: f64,
    needs_heal_route: bool,
    can_move: bool,
    towards: bool,
    has_attackers: bool,
    under_direct_attack: bool,
    all_near_within_900: bool,
    bot_mp: f64,
    bot_max_mp: f64,
    seated: bool,
) -> JsRaidHealerTickOut {
    let out = core::eval_raid_healer_tick(
        has_support_anchor,
        anchor_in_support_members,
        anchor_is_raid_tank,
        anchor_hp,
        anchor_max_hp,
        raid_tank_heal_below,
        default_heal_below,
        heal_range,
        dist_to_anchor,
        needs_heal_route,
        can_move,
        towards,
        has_attackers,
        under_direct_attack,
        all_near_within_900,
        bot_mp,
        bot_max_mp,
        seated,
    );
    JsRaidHealerTickOut {
        wounded_anchor: out.wounded_anchor,
        mode: out.mode.to_string(),
        should_sit: out.should_sit,
    }
}

// ============================================================================
// 3. PartyAwareness (`bot_party_aware_*`)
// ============================================================================

#[napi]
pub fn bot_party_aware_within_combat_height(actor_z: f64, target_z: f64) -> bool {
    core::within_combat_height(actor_z, target_z)
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_aware_within_defense_range(
    has_center: bool,
    has_actor: bool,
    same_actor: bool,
    has_observer: bool,
    center_x: f64,
    center_y: f64,
    center_z: f64,
    actor_x: f64,
    actor_y: f64,
    actor_z: f64,
) -> bool {
    core::within_party_defense_range(
        has_center,
        has_actor,
        same_actor,
        has_observer,
        center_x,
        center_y,
        center_z,
        actor_x,
        actor_y,
        actor_z,
    )
}

#[napi]
pub fn bot_party_aware_player_scan_reach(
    center_x: f64,
    center_y: f64,
    members: Vec<JsPoint2>,
) -> f64 {
    let pts: Vec<Point2> = members
        .into_iter()
        .map(|p| Point2 {
            x: p.loc_x,
            y: p.loc_y,
        })
        .collect();
    core::player_scan_reach(center_x, center_y, &pts)
}

#[napi]
pub fn bot_party_aware_player_in_member_radius(
    actor_x: f64,
    actor_y: f64,
    radius: f64,
    members: Vec<JsPoint2>,
) -> bool {
    let pts: Vec<Point2> = members
        .into_iter()
        .map(|p| Point2 {
            x: p.loc_x,
            y: p.loc_y,
        })
        .collect();
    core::player_in_member_radius(actor_x, actor_y, radius, &pts)
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_aware_recent_incoming_valid(
    has_threat_id: bool,
    has_actor: bool,
    now: f64,
    threat_at: f64,
    npc_exists: bool,
    npc_attackable: bool,
    npc_dead: bool,
    actor_x: f64,
    actor_y: f64,
    actor_z: f64,
    npc_x: f64,
    npc_y: f64,
    npc_z: f64,
    npc_radius: f64,
) -> bool {
    core::recent_incoming_valid(
        has_threat_id,
        has_actor,
        now,
        threat_at,
        npc_exists,
        npc_attackable,
        npc_dead,
        actor_x,
        actor_y,
        actor_z,
        npc_x,
        npc_y,
        npc_z,
        npc_radius,
    )
}

#[napi(object)]
pub struct JsAwareNpcAttackIn {
    pub attackable: bool,
    pub dead: bool,
    pub state_dead: bool,
    pub dest_id: f64,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi]
pub fn bot_party_aware_filter_attacking_npcs(
    actor_id: f64,
    actor_x: f64,
    actor_y: f64,
    actor_z: f64,
    radius: f64,
    check_radius: bool,
    npcs: Vec<JsAwareNpcAttackIn>,
) -> Vec<u32> {
    let items: Vec<AwareNpcAttack> = npcs
        .into_iter()
        .map(|n| AwareNpcAttack {
            attackable: n.attackable,
            dead: n.dead,
            state_dead: n.state_dead,
            dest_id: n.dest_id,
            x: n.loc_x,
            y: n.loc_y,
            z: n.loc_z,
        })
        .collect();
    core::filter_attacking_npcs(
        actor_id,
        actor_x,
        actor_y,
        actor_z,
        radius,
        check_radius,
        &items,
    )
}

#[napi]
pub fn bot_party_aware_has_direct_attacker(
    actor_id: f64,
    actor_z: f64,
    npcs: Vec<JsAwareNpcAttackIn>,
) -> bool {
    let items: Vec<AwareNpcAttack> = npcs
        .into_iter()
        .map(|n| AwareNpcAttack {
            attackable: n.attackable,
            dead: n.dead,
            state_dead: n.state_dead,
            dest_id: n.dest_id,
            x: n.loc_x,
            y: n.loc_y,
            z: n.loc_z,
        })
        .collect();
    core::has_direct_attacker(actor_id, actor_z, &items)
}

#[napi(object)]
pub struct JsAwareNpcThreatCheckIn {
    pub attackable: bool,
    pub dead: bool,
    pub state_dead: bool,
    pub dest_id: f64,
    pub hating: f64,
    pub loc_z: f64,
}

#[napi]
pub fn bot_party_aware_find_threatening_npc(
    actor_id: f64,
    actor_z: f64,
    npcs: Vec<JsAwareNpcThreatCheckIn>,
) -> Option<u32> {
    let items: Vec<AwareNpcThreatCheck> = npcs
        .into_iter()
        .map(|n| AwareNpcThreatCheck {
            attackable: n.attackable,
            dead: n.dead,
            state_dead: n.state_dead,
            dest_id: n.dest_id,
            hating: n.hating,
            z: n.loc_z,
        })
        .collect();
    core::find_threatening_npc(actor_id, actor_z, &items)
}

#[napi(object)]
pub struct JsAwareMemberIn {
    pub actor_id: f64,
    pub role: String,
    pub is_leader: bool,
}

#[napi(object)]
pub struct JsAwarePartyNpcIn {
    pub id: f64,
    pub dest_id: f64,
    pub protected_raid: bool,
    pub engaged_raid: bool,
    pub is_raid_boss: bool,
    pub disabled: bool,
    pub attackable: bool,
    pub dead: bool,
}

#[napi]
pub fn bot_party_aware_pick_raid_threat(npcs: Vec<JsAwarePartyNpcIn>) -> Option<u32> {
    let items: Vec<AwarePartyNpc> = npcs
        .into_iter()
        .map(|n| AwarePartyNpc {
            id: n.id,
            dest_id: n.dest_id,
            protected_raid: n.protected_raid,
            engaged_raid: n.engaged_raid,
            is_raid_boss: n.is_raid_boss,
            disabled: n.disabled,
            attackable: n.attackable,
            dead: n.dead,
        })
        .collect();
    core::pick_raid_threat(&items)
}

#[napi]
pub fn bot_party_aware_pick_npc_threat(
    puller_id: f64,
    members: Vec<JsAwareMemberIn>,
    npcs: Vec<JsAwarePartyNpcIn>,
) -> Option<u32> {
    let m_refs: Vec<AwareMember<'_>> = members
        .iter()
        .map(|m| AwareMember {
            actor_id: m.actor_id,
            role: &m.role,
            is_leader: m.is_leader,
        })
        .collect();
    let items: Vec<AwarePartyNpc> = npcs
        .into_iter()
        .map(|n| AwarePartyNpc {
            id: n.id,
            dest_id: n.dest_id,
            protected_raid: n.protected_raid,
            engaged_raid: n.engaged_raid,
            is_raid_boss: n.is_raid_boss,
            disabled: n.disabled,
            attackable: n.attackable,
            dead: n.dead,
        })
        .collect();
    core::pick_npc_threat(puller_id, &m_refs, &items)
}

#[napi]
pub fn bot_party_aware_options_key(npc_radius: f64, player_radius: f64) -> String {
    core::awareness_options_key(npc_radius, player_radius)
}

#[napi]
pub fn bot_party_aware_max_age_ms(opt_max_age: Option<f64>) -> f64 {
    core::awareness_max_age_ms(opt_max_age)
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_party_aware_cached_threat_usable(
    has_entry: bool,
    now: f64,
    created_at: f64,
    max_age_ms: f64,
    options_key_matches: bool,
    same_npc_registry: bool,
    same_npc_radius_reader: bool,
    entry_npc_threat_rev: f64,
    world_npc_threat_rev: f64,
    entry_user_rev: f64,
    world_user_rev: f64,
    has_actor: bool,
    actor_dead: bool,
    actor_state_dead: bool,
    is_recent_incoming_source: bool,
    projected_target_id: f64,
    current_target_id: f64,
) -> bool {
    core::cached_threat_usable(
        has_entry,
        now,
        created_at,
        max_age_ms,
        options_key_matches,
        same_npc_registry,
        same_npc_radius_reader,
        entry_npc_threat_rev,
        world_npc_threat_rev,
        entry_user_rev,
        world_user_rev,
        has_actor,
        actor_dead,
        actor_state_dead,
        is_recent_incoming_source,
        projected_target_id,
        current_target_id,
    )
}

#[napi]
pub fn bot_party_aware_leader_npc_target_valid(
    protected_raid: bool,
    engaged_raid: bool,
    allow_player_raid: bool,
    attackable: bool,
    dead: bool,
    leader_z: f64,
    npc_z: f64,
) -> bool {
    core::leader_npc_target_valid(
        protected_raid,
        engaged_raid,
        allow_player_raid,
        attackable,
        dead,
        leader_z,
        npc_z,
    )
}

#[napi]
pub fn bot_party_aware_leader_player_target_valid(
    online: bool,
    is_ally: bool,
    karma: f64,
    pvp_flag: f64,
) -> bool {
    core::leader_player_target_valid(online, is_ally, karma, pvp_flag)
}
