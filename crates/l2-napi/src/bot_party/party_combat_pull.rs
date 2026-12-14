//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_party_core::party_combat_pull`.

use l2_bot_party_core::party_combat_pull::{
    self as core, AwareMember, AwarePartyNpc, Point2, Point3, PullBatchCandidateIn,
    PullCompanion, PullCrowdRecord, RaidBuffMember, RaidClaimEntry, RaidPickupMember,
    RaidPickupTarget, RaidTankCandidate, RechargeCandidate,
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
pub struct JsPullBatchCandidateIn {
    pub raw_target_level: f64,
    pub social_allies: f64,
    pub target_id: f64,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub crowd_records: Vec<JsPullCrowdRecordIn>,
}

#[napi(object)]
pub struct JsPullBatchRankedOut {
    pub index: u32,
    pub score: f64,
    pub reasons: Vec<String>,
}

#[napi]
pub fn bot_party_pull_score_and_rank_targets(
    reference_level: f64,
    leader_x: f64,
    leader_y: f64,
    bot_x: f64,
    bot_y: f64,
    bot_z: f64,
    candidates: Vec<JsPullBatchCandidateIn>,
) -> Vec<JsPullBatchRankedOut> {
    let cands: Vec<PullBatchCandidateIn> = candidates
        .into_iter()
        .map(|c| PullBatchCandidateIn {
            raw_target_level: c.raw_target_level,
            social_allies: c.social_allies,
            target_id: c.target_id,
            loc_x: c.loc_x,
            loc_y: c.loc_y,
            loc_z: c.loc_z,
            crowd_records: c
                .crowd_records
                .into_iter()
                .map(|r| PullCrowdRecord {
                    id: r.id,
                    x: r.x,
                    y: r.y,
                })
                .collect(),
        })
        .collect();
    core::score_and_rank_pull_targets(
        reference_level,
        leader_x,
        leader_y,
        bot_x,
        bot_y,
        bot_z,
        &cands,
    )
    .into_iter()
    .map(|r| JsPullBatchRankedOut {
        index: r.index,
        score: r.score,
        reasons: r.reasons,
    })
    .collect()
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
    pub under_attack_by_id: bool,
    pub anchor_has_incoming_heal: bool,
}

#[napi(object)]
pub struct JsRaidBuffPlanOut {
    pub recovery_support_indices: Vec<u32>,
    pub clear_pending_indices: Vec<u32>,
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
        recovery_support_indices: out.recovery_support_indices,
        clear_pending_indices: out.clear_pending_indices,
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
