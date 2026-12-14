//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_party_core::raid_safety_retreat`.

use l2_bot_party_core::raid_safety_retreat::{
    self as core, ClanRaidMinionIn, OpenerCandidate, PartyActivityEntityIn, PartyActivityMemberIn,
    PetBuffSkillIn, PetEffectIn, Point3D, RaidPhaseStepIn, RaidTankSyncMemberIn,
    RetreatCandidateEvalIn, RetreatCandidateEvalOut, RetreatHazardIn, RetreatPrepareIn,
    SummonSkillCandidateIn,
};
use napi_derive::napi;

// ---------------------------------------------------------------------------
// 1. BotRaidSafety (`bot_raid_safety_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsRaidSafetyConstants {
    pub default_retreat_distance: f64,
    pub raid_disengage_grace_ms: f64,
    pub raid_rejoin_window_ms: f64,
    pub raid_tank_opening_grace_ms: f64,
    pub raid_opener_min_hp_ratio: f64,
    pub raid_pull_radius: f64,
    pub raid_retreat_safe_distance: f64,
}

#[napi(object)]
pub struct JsOpenerCandidate {
    pub is_tank: bool,
    pub has_heavy_armor: bool,
    pub hp: f64,
    pub max_hp: f64,
    pub p_def: f64,
    pub id: f64,
}

#[napi(object)]
pub struct JsRecentHitCheck {
    pub valid: bool,
    pub hit_boss: bool,
}

#[napi(object)]
pub struct JsPartyActivityMemberIn {
    pub actor_id: f64,
    pub is_leader: bool,
    pub hits: bool,
    pub casts: bool,
    pub combats: bool,
    pub combat_target_id: Option<f64>,
}

#[napi(object)]
pub struct JsPartyActivityEntityIn {
    pub id: f64,
    pub dest_id: f64,
}

#[napi(object)]
pub struct JsPartyActivityOut {
    pub active: bool,
    pub boss_victim_id: Option<f64>,
}

#[napi(object)]
pub struct JsRaidTankSyncMemberIn {
    pub id: f64,
    pub is_leader: bool,
    pub is_tank: bool,
    pub above_raid_threshold: bool,
}

#[napi(object)]
pub struct JsRaidTankSyncOut {
    pub new_main_tank_id: Option<f64>,
    pub set_retreat: bool,
}

#[napi(object)]
pub struct JsRaidPhaseStepIn {
    pub phase: String,
    pub raid_boss_id: f64,
    pub opener_id: Option<f64>,
    pub main_tank_id: Option<f64>,
    pub last_active_at: f64,
    pub tank_opening_since: Option<f64>,
    pub raid_opened_boss_id: Option<f64>,
    pub now: f64,
    pub selected_matches: bool,
    pub pull_mode: String,
    pub active_combat: bool,
    pub active_at: Option<f64>,
    pub boss_victim_id: Option<f64>,
    pub last_hit_is_boss: bool,
    pub last_hit_at: Option<f64>,
    pub opener_still_available: bool,
    pub leader_is_tank: bool,
    pub leader_id: Option<f64>,
}

#[napi(object)]
pub struct JsRaidPhaseStepOut {
    pub action: String,
    pub phase: String,
    pub opener_id: Option<f64>,
    pub main_tank_id: Option<f64>,
    pub last_active_at: f64,
    pub tank_opening_since: Option<f64>,
    pub raid_opened_boss_id: Option<f64>,
    pub need_replace_opener: bool,
    pub need_sync_tank: bool,
}

#[napi(object)]
pub struct JsClanRaidMinionIn {
    pub id: f64,
    pub heals: bool,
    pub sleeping: bool,
}

#[napi(object)]
pub struct JsClanRaidCombatPlanOut {
    pub ordered_indices: Vec<u32>,
    pub focus_index: Option<u32>,
    pub focus_minion_id: Option<f64>,
    pub control_indices: Vec<u32>,
}

#[napi]
pub fn bot_raid_safety_constants() -> JsRaidSafetyConstants {
    let c = core::raid_safety_constants();
    JsRaidSafetyConstants {
        default_retreat_distance: c.default_retreat_distance,
        raid_disengage_grace_ms: c.raid_disengage_grace_ms,
        raid_rejoin_window_ms: c.raid_rejoin_window_ms,
        raid_tank_opening_grace_ms: c.raid_tank_opening_grace_ms,
        raid_opener_min_hp_ratio: c.raid_opener_min_hp_ratio,
        raid_pull_radius: c.raid_pull_radius,
        raid_retreat_safe_distance: c.raid_retreat_safe_distance,
    }
}

#[napi]
pub fn bot_raid_safety_is_raid_boss(
    fetch_is_raid_boss: bool,
    model_raid_boss: bool,
    template_raid_boss: bool,
    kind: String,
    template_kind: String,
    model_template_kind: String,
) -> bool {
    core::is_raid_boss(
        fetch_is_raid_boss,
        model_raid_boss,
        template_raid_boss,
        &kind,
        &template_kind,
        &model_template_kind,
    )
}

#[napi]
pub fn bot_raid_safety_is_raid_minion(
    minion_boss_object_id: f64,
    minion_boss_template_id: f64,
    in_minion_template_set: bool,
) -> bool {
    core::is_raid_minion(
        minion_boss_object_id,
        minion_boss_template_id,
        in_minion_template_set,
    )
}

#[napi]
pub fn bot_raid_safety_is_valid_clan_raid_objective(
    party_status: String,
    encounter_status: String,
    source_kind: String,
    raid_boss_template_id: f64,
    npc_id: f64,
) -> bool {
    core::is_valid_clan_raid_objective(
        &party_status,
        &encounter_status,
        &source_kind,
        raid_boss_template_id,
        npc_id,
    )
}

#[napi]
pub fn bot_raid_safety_is_player_leader(
    has_leader: bool,
    party_companion: bool,
    account_id: String,
) -> bool {
    core::is_player_leader(has_leader, party_companion, &account_id)
}

#[napi]
pub fn bot_raid_safety_belongs_to_raid(
    is_protected: bool,
    boss_id: Option<f64>,
    raid_boss_id: f64,
) -> bool {
    core::belongs_to_raid(is_protected, boss_id, raid_boss_id)
}

#[napi]
pub fn bot_raid_safety_is_opener_ready(hp: f64, max_hp: f64) -> bool {
    core::is_raid_opener_ready(hp, max_hp)
}

#[napi]
pub fn bot_raid_safety_select_opener(candidates: Vec<JsOpenerCandidate>) -> Option<u32> {
    let mapped: Vec<OpenerCandidate> = candidates
        .into_iter()
        .map(|c| OpenerCandidate {
            is_tank: c.is_tank,
            has_heavy_armor: c.has_heavy_armor,
            hp: c.hp,
            max_hp: c.max_hp,
            p_def: c.p_def,
            id: c.id,
        })
        .collect();
    core::select_raid_opener(&mapped).map(|idx| idx as u32)
}

#[napi]
pub fn bot_raid_safety_check_recent_hit(
    has_hit: bool,
    hit_at: f64,
    hit_target_id: f64,
    hit_boss_id: f64,
    now: f64,
) -> JsRecentHitCheck {
    let out = core::check_recent_player_raid_hit(has_hit, hit_at, hit_target_id, hit_boss_id, now);
    JsRecentHitCheck {
        valid: out.valid,
        hit_boss: out.hit_boss,
    }
}

#[napi]
pub fn bot_raid_safety_party_activity(
    raid_boss_id: f64,
    members: Vec<JsPartyActivityMemberIn>,
    entities: Vec<JsPartyActivityEntityIn>,
) -> JsPartyActivityOut {
    let m: Vec<PartyActivityMemberIn> = members
        .into_iter()
        .map(|item| PartyActivityMemberIn {
            actor_id: item.actor_id,
            is_leader: item.is_leader,
            hits: item.hits,
            casts: item.casts,
            combats: item.combats,
            combat_target_id: item.combat_target_id,
        })
        .collect();
    let e: Vec<PartyActivityEntityIn> = entities
        .into_iter()
        .map(|item| PartyActivityEntityIn {
            id: item.id,
            dest_id: item.dest_id,
        })
        .collect();
    let out = core::party_raid_activity(raid_boss_id, &m, &e);
    JsPartyActivityOut {
        active: out.active,
        boss_victim_id: out.boss_victim_id,
    }
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_raid_safety_can_start_pull_geometry(
    pull_mode: String,
    blocked_boss_id: Option<f64>,
    boss_id: Option<f64>,
    has_pull_target: bool,
    pull_type: String,
    origin_x: f64,
    origin_y: f64,
    origin_z: f64,
    boss_x: f64,
    boss_y: f64,
    boss_z: f64,
) -> bool {
    core::can_start_player_raid_pull_geometry(
        &pull_mode,
        blocked_boss_id,
        boss_id,
        has_pull_target,
        &pull_type,
        origin_x,
        origin_y,
        origin_z,
        boss_x,
        boss_y,
        boss_z,
    )
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_raid_safety_should_clear_disengaged(
    now: f64,
    last_active_at: f64,
    pull_mode: String,
    boss_alive: bool,
    leader_online: bool,
    leader_x: f64,
    leader_y: f64,
    leader_z: f64,
    boss_x: f64,
    boss_y: f64,
    boss_z: f64,
) -> bool {
    core::should_clear_disengaged_raid(
        now,
        last_active_at,
        &pull_mode,
        boss_alive,
        leader_online,
        leader_x,
        leader_y,
        leader_z,
        boss_x,
        boss_y,
        boss_z,
    )
}

#[napi]
pub fn bot_raid_safety_sync_tank(
    main_tank_id: f64,
    boss_victim_id: f64,
    members: Vec<JsRaidTankSyncMemberIn>,
) -> JsRaidTankSyncOut {
    let m: Vec<RaidTankSyncMemberIn> = members
        .into_iter()
        .map(|item| RaidTankSyncMemberIn {
            id: item.id,
            is_leader: item.is_leader,
            is_tank: item.is_tank,
            above_raid_threshold: item.above_raid_threshold,
        })
        .collect();
    let out = core::sync_raid_tank(main_tank_id, boss_victim_id, &m);
    JsRaidTankSyncOut {
        new_main_tank_id: out.new_main_tank_id,
        set_retreat: out.set_retreat,
    }
}

fn map_phase_in(input: JsRaidPhaseStepIn) -> RaidPhaseStepIn {
    RaidPhaseStepIn {
        phase: input.phase,
        raid_boss_id: input.raid_boss_id,
        opener_id: input.opener_id,
        main_tank_id: input.main_tank_id,
        last_active_at: input.last_active_at,
        tank_opening_since: input.tank_opening_since,
        raid_opened_boss_id: input.raid_opened_boss_id,
        now: input.now,
        selected_matches: input.selected_matches,
        pull_mode: input.pull_mode,
        active_combat: input.active_combat,
        active_at: input.active_at,
        boss_victim_id: input.boss_victim_id,
        last_hit_is_boss: input.last_hit_is_boss,
        last_hit_at: input.last_hit_at,
        opener_still_available: input.opener_still_available,
        leader_is_tank: input.leader_is_tank,
        leader_id: input.leader_id,
    }
}

fn map_phase_out(out: core::RaidPhaseStepOut) -> JsRaidPhaseStepOut {
    JsRaidPhaseStepOut {
        action: out.action,
        phase: out.phase,
        opener_id: out.opener_id,
        main_tank_id: out.main_tank_id,
        last_active_at: out.last_active_at,
        tank_opening_since: out.tank_opening_since,
        raid_opened_boss_id: out.raid_opened_boss_id,
        need_replace_opener: out.need_replace_opener,
        need_sync_tank: out.need_sync_tank,
    }
}

#[napi]
pub fn bot_raid_safety_step_phase_pre_tank(input: JsRaidPhaseStepIn) -> JsRaidPhaseStepOut {
    map_phase_out(core::step_raid_phase_pre_tank(&map_phase_in(input)))
}

#[napi]
pub fn bot_raid_safety_step_phase_post_tank(input: JsRaidPhaseStepIn) -> JsRaidPhaseStepOut {
    map_phase_out(core::step_raid_phase_post_tank(&map_phase_in(input)))
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_raid_safety_can_engage_player_raid(
    is_command_party: bool,
    is_online_companion: bool,
    belongs_to_raid_flag: bool,
    phase: String,
    actor_id: Option<f64>,
    main_tank_id: Option<f64>,
    opener_id: Option<f64>,
    target_id: Option<f64>,
    raid_boss_id: Option<f64>,
) -> bool {
    core::can_engage_player_raid(
        is_command_party,
        is_online_companion,
        belongs_to_raid_flag,
        &phase,
        actor_id,
        main_tank_id,
        opener_id,
        target_id,
        raid_boss_id,
    )
}

#[napi]
pub fn bot_raid_safety_plan_clan_combat(
    boss_id: Option<f64>,
    prev_boss_id: Option<f64>,
    prev_focus_id: Option<f64>,
    minions: Vec<JsClanRaidMinionIn>,
) -> JsClanRaidCombatPlanOut {
    let m: Vec<ClanRaidMinionIn> = minions
        .into_iter()
        .map(|item| ClanRaidMinionIn {
            id: item.id,
            heals: item.heals,
            sleeping: item.sleeping,
        })
        .collect();
    let out = core::plan_clan_raid_combat(boss_id, prev_boss_id, prev_focus_id, &m);
    JsClanRaidCombatPlanOut {
        ordered_indices: out.ordered_indices.into_iter().map(|i| i as u32).collect(),
        focus_index: out.focus_index.map(|i| i as u32),
        focus_minion_id: out.focus_minion_id,
        control_indices: out.control_indices.into_iter().map(|i| i as u32).collect(),
    }
}

#[napi]
pub fn bot_raid_safety_retreat_resume_plan(
    current_plan: String,
    is_companion: bool,
    has_leader: bool,
) -> Option<String> {
    core::retreat_resume_plan(&current_plan, is_companion, has_leader).map(|s| s.to_string())
}

#[napi]
pub fn bot_raid_safety_retreat_distance(raw_distance: f64) -> f64 {
    core::raid_retreat_distance(raw_distance)
}

// ---------------------------------------------------------------------------
// 2. BotRetreatPlanner (`bot_retreat_plan_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsRetreatPlanConstants {
    pub default_retreat_distance: f64,
    pub aggro_buffer: f64,
    pub same_floor_z_delta: f64,
    pub retreat_path_tolerance: f64,
    pub candidate_angles: Vec<f64>,
}

#[napi(object)]
#[derive(Clone)]
pub struct JsPoint3D {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

impl From<JsPoint3D> for Point3D {
    fn from(p: JsPoint3D) -> Self {
        Point3D {
            loc_x: p.loc_x,
            loc_y: p.loc_y,
            loc_z: p.loc_z,
        }
    }
}

impl From<Point3D> for JsPoint3D {
    fn from(p: Point3D) -> Self {
        JsPoint3D {
            loc_x: p.loc_x,
            loc_y: p.loc_y,
            loc_z: p.loc_z,
        }
    }
}

#[napi(object)]
pub struct JsRetreatPrepareIn {
    pub from: JsPoint3D,
    pub threat: JsPoint3D,
    pub preferred_point: Option<JsPoint3D>,
    pub party_anchor: Option<JsPoint3D>,
    pub raw_distance: f64,
    pub raw_party_radius: f64,
    pub raw_aggro_radius: f64,
    pub max_aggro_radius: f64,
}

#[napi(object)]
pub struct JsRetreatCandidateDest {
    pub angle: Option<f64>,
    pub angle_rank: u32,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[napi(object)]
pub struct JsRetreatPrepareOut {
    pub distance: f64,
    pub party_radius: f64,
    pub fixed_radius: Option<f64>,
    pub search_radius: f64,
    pub candidates: Vec<JsRetreatCandidateDest>,
}

#[napi(object)]
pub struct JsRetreatHazardIn {
    pub loc_x: f64,
    pub loc_y: f64,
    pub aggro_radius: f64,
}

#[napi(object)]
pub struct JsRetreatCandidateEvalIn {
    pub angle: Option<f64>,
    pub angle_rank: u32,
    pub from: JsPoint3D,
    pub threat: JsPoint3D,
    pub requested_to: JsPoint3D,
    pub to: JsPoint3D,
    pub route: Vec<JsPoint3D>,
    pub route_usable: bool,
    pub low_lod_warp: bool,
    pub route_strategy: Option<String>,
    pub party_anchor: Option<JsPoint3D>,
    pub party_radius: f64,
}

#[napi(object)]
#[derive(Clone)]
pub struct JsRetreatCandidateEvalOut {
    pub angle: Option<f64>,
    pub angle_rank: u32,
    pub requested_to: JsPoint3D,
    pub to: JsPoint3D,
    pub route_usable: bool,
    pub route_strategy: Option<String>,
    pub new_aggro_count: u32,
    pub endpoint_aggro_count: u32,
    pub buffer_intrusion_count: u32,
    pub approaching_hazard_count: u32,
    pub minimum_endpoint_clearance: f64,
    pub minimum_endpoint_clearance_rounded: Option<f64>,
    pub threat_distance: f64,
    pub minimum_threat_distance: f64,
    pub moves_away: bool,
    pub party_movement_allowed: Option<bool>,
    pub safe: bool,
}

#[napi]
pub fn bot_retreat_plan_constants() -> JsRetreatPlanConstants {
    JsRetreatPlanConstants {
        default_retreat_distance: core::RETREAT_DEFAULT_DISTANCE,
        aggro_buffer: core::AGGRO_BUFFER,
        same_floor_z_delta: core::SAME_FLOOR_Z_DELTA,
        retreat_path_tolerance: core::RETREAT_PATH_TOLERANCE,
        candidate_angles: core::CANDIDATE_ANGLES.to_vec(),
    }
}

#[napi]
pub fn bot_retreat_plan_distance_to_segment(
    tx: f64,
    ty: f64,
    fx: f64,
    fy: f64,
    tox: f64,
    toy: f64,
) -> f64 {
    core::distance_to_segment(tx, ty, fx, fy, tox, toy)
}

#[napi]
pub fn bot_retreat_plan_prepare(input: JsRetreatPrepareIn) -> JsRetreatPrepareOut {
    let out = core::prepare_retreat(&RetreatPrepareIn {
        from: input.from.into(),
        threat: input.threat.into(),
        preferred_point: input.preferred_point.map(Into::into),
        party_anchor: input.party_anchor.map(Into::into),
        raw_distance: input.raw_distance,
        raw_party_radius: input.raw_party_radius,
        raw_aggro_radius: input.raw_aggro_radius,
        max_aggro_radius: input.max_aggro_radius,
    });
    JsRetreatPrepareOut {
        distance: out.distance,
        party_radius: out.party_radius,
        fixed_radius: out.fixed_radius,
        search_radius: out.search_radius,
        candidates: out
            .candidates
            .into_iter()
            .map(|c| JsRetreatCandidateDest {
                angle: c.angle,
                angle_rank: c.angle_rank,
                loc_x: c.loc_x,
                loc_y: c.loc_y,
                loc_z: c.loc_z,
            })
            .collect(),
    }
}

#[napi]
pub fn bot_retreat_plan_eval_candidate(
    input: JsRetreatCandidateEvalIn,
    hazards: Vec<JsRetreatHazardIn>,
) -> JsRetreatCandidateEvalOut {
    let h: Vec<RetreatHazardIn> = hazards
        .into_iter()
        .map(|hz| RetreatHazardIn {
            loc_x: hz.loc_x,
            loc_y: hz.loc_y,
            aggro_radius: hz.aggro_radius,
        })
        .collect();
    let out = core::evaluate_retreat_candidate(
        &RetreatCandidateEvalIn {
            angle: input.angle,
            angle_rank: input.angle_rank,
            from: input.from.into(),
            threat: input.threat.into(),
            requested_to: input.requested_to.into(),
            to: input.to.into(),
            route: input.route.into_iter().map(Into::into).collect(),
            route_usable: input.route_usable,
            low_lod_warp: input.low_lod_warp,
            route_strategy: input.route_strategy,
            party_anchor: input.party_anchor.map(Into::into),
            party_radius: input.party_radius,
        },
        &h,
    );
    JsRetreatCandidateEvalOut {
        angle: out.angle,
        angle_rank: out.angle_rank,
        requested_to: out.requested_to.into(),
        to: out.to.into(),
        route_usable: out.route_usable,
        route_strategy: out.route_strategy,
        new_aggro_count: out.new_aggro_count,
        endpoint_aggro_count: out.endpoint_aggro_count,
        buffer_intrusion_count: out.buffer_intrusion_count,
        approaching_hazard_count: out.approaching_hazard_count,
        minimum_endpoint_clearance: out.minimum_endpoint_clearance,
        minimum_endpoint_clearance_rounded: out.minimum_endpoint_clearance_rounded,
        threat_distance: out.threat_distance,
        minimum_threat_distance: out.minimum_threat_distance,
        moves_away: out.moves_away,
        party_movement_allowed: out.party_movement_allowed,
        safe: out.safe,
    }
}

#[napi]
pub fn bot_retreat_plan_sort_candidates(
    candidates: Vec<JsRetreatCandidateEvalOut>,
    has_party_anchor: bool,
) -> Vec<JsRetreatCandidateEvalOut> {
    let mut mapped: Vec<RetreatCandidateEvalOut> = candidates
        .into_iter()
        .map(|c| RetreatCandidateEvalOut {
            angle: c.angle,
            angle_rank: c.angle_rank,
            requested_to: c.requested_to.into(),
            to: c.to.into(),
            route_usable: c.route_usable,
            route_strategy: c.route_strategy,
            new_aggro_count: c.new_aggro_count,
            endpoint_aggro_count: c.endpoint_aggro_count,
            buffer_intrusion_count: c.buffer_intrusion_count,
            approaching_hazard_count: c.approaching_hazard_count,
            minimum_endpoint_clearance: c.minimum_endpoint_clearance,
            minimum_endpoint_clearance_rounded: c.minimum_endpoint_clearance_rounded,
            threat_distance: c.threat_distance,
            minimum_threat_distance: c.minimum_threat_distance,
            moves_away: c.moves_away,
            party_movement_allowed: c.party_movement_allowed,
            safe: c.safe,
        })
        .collect();
    core::sort_retreat_candidates(&mut mapped, has_party_anchor);
    mapped
        .into_iter()
        .map(|out| JsRetreatCandidateEvalOut {
            angle: out.angle,
            angle_rank: out.angle_rank,
            requested_to: out.requested_to.into(),
            to: out.to.into(),
            route_usable: out.route_usable,
            route_strategy: out.route_strategy,
            new_aggro_count: out.new_aggro_count,
            endpoint_aggro_count: out.endpoint_aggro_count,
            buffer_intrusion_count: out.buffer_intrusion_count,
            approaching_hazard_count: out.approaching_hazard_count,
            minimum_endpoint_clearance: out.minimum_endpoint_clearance,
            minimum_endpoint_clearance_rounded: out.minimum_endpoint_clearance_rounded,
            threat_distance: out.threat_distance,
            minimum_threat_distance: out.minimum_threat_distance,
            moves_away: out.moves_away,
            party_movement_allowed: out.party_movement_allowed,
            safe: out.safe,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 3. SummonerTactics (`bot_summoner_tactics_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsSummonSkillCandidateIn {
    pub passive: bool,
    pub skill_type: String,
    pub target_kind: String,
    pub summon_npc_id: f64,
    pub summon_is_cubic: bool,
    pub self_id: f64,
    pub level: f64,
    pub consumed_mp: f64,
    pub can_use: bool,
}

#[napi(object)]
pub struct JsPetEffectIn {
    pub id: f64,
    pub key: String,
    pub effect_type: String,
    pub stack_family: String,
    pub stack_order: f64,
}

#[napi(object)]
pub struct JsPetBuffSkillIn {
    pub target_kind: String,
    pub self_id: f64,
    pub level: f64,
    pub consumed_mp: f64,
    pub can_use: bool,
    pub semantic_effect: String,
    pub stack_family: String,
    pub stack_order: f64,
}

#[napi(object)]
pub struct JsNoSummonDecision {
    pub handled: bool,
    pub reason: String,
}

#[napi(object)]
pub struct JsWithSummonDecision {
    pub handled: bool,
    pub reason: String,
    pub ordered: bool,
    pub need_follow: bool,
}

#[napi]
pub fn bot_summoner_tactics_pet_buff_ids() -> Vec<i32> {
    core::PET_BUFF_IDS.to_vec()
}

#[napi]
pub fn bot_summoner_tactics_is_summon_skill(
    passive: bool,
    skill_type: String,
    target_kind: String,
    summon_npc_id: f64,
    summon_is_cubic: bool,
    expected_summon_type: String,
) -> bool {
    core::is_summon_skill(
        passive,
        &skill_type,
        &target_kind,
        summon_npc_id,
        summon_is_cubic,
        &expected_summon_type,
    )
}

#[napi]
pub fn bot_summoner_tactics_is_corpse_summon_skill(
    passive: bool,
    skill_type: String,
    target_kind: String,
    summon_npc_id: f64,
    summon_is_cubic: bool,
    expected_summon_type: String,
) -> bool {
    core::is_corpse_summon_skill(
        passive,
        &skill_type,
        &target_kind,
        summon_npc_id,
        summon_is_cubic,
        &expected_summon_type,
    )
}

fn map_summon_skills(skills: Vec<JsSummonSkillCandidateIn>) -> Vec<SummonSkillCandidateIn> {
    skills
        .into_iter()
        .map(|s| SummonSkillCandidateIn {
            passive: s.passive,
            skill_type: s.skill_type,
            target_kind: s.target_kind,
            summon_npc_id: s.summon_npc_id,
            summon_is_cubic: s.summon_is_cubic,
            self_id: s.self_id,
            level: s.level,
            consumed_mp: s.consumed_mp,
            can_use: s.can_use,
        })
        .collect()
}

#[napi]
pub fn bot_summoner_tactics_select_summon_skill(
    skills: Vec<JsSummonSkillCandidateIn>,
    actor_mp: f64,
    expected_summon_type: String,
) -> Option<u32> {
    let mapped = map_summon_skills(skills);
    core::select_summon_skill(&mapped, actor_mp, &expected_summon_type).map(|i| i as u32)
}

#[napi]
pub fn bot_summoner_tactics_select_corpse_summon_skill(
    skills: Vec<JsSummonSkillCandidateIn>,
    actor_mp: f64,
    expected_summon_type: String,
) -> Option<u32> {
    let mapped = map_summon_skills(skills);
    core::select_corpse_summon_skill(&mapped, actor_mp, &expected_summon_type).map(|i| i as u32)
}

#[napi]
pub fn bot_summoner_tactics_select_pet_buff(
    skills: Vec<JsPetBuffSkillIn>,
    effects: Vec<JsPetEffectIn>,
    actor_mp: f64,
) -> Option<u32> {
    let s: Vec<PetBuffSkillIn> = skills
        .into_iter()
        .map(|sk| PetBuffSkillIn {
            target_kind: sk.target_kind,
            self_id: sk.self_id,
            level: sk.level,
            consumed_mp: sk.consumed_mp,
            can_use: sk.can_use,
            semantic_effect: sk.semantic_effect,
            stack_family: sk.stack_family,
            stack_order: sk.stack_order,
        })
        .collect();
    let e: Vec<PetEffectIn> = effects
        .into_iter()
        .map(|ef| PetEffectIn {
            id: ef.id,
            key: ef.key,
            effect_type: ef.effect_type,
            stack_family: ef.stack_family,
            stack_order: ef.stack_order,
        })
        .collect();
    core::select_pet_buff(&s, &e, actor_mp).map(|i| i as u32)
}

#[napi]
pub fn bot_summoner_tactics_corpse_candidate_ids(
    current_id: f64,
    remembered_id: f64,
    remembered_at: f64,
    now: f64,
) -> Vec<f64> {
    core::corpse_candidate_ids(current_id, remembered_id, remembered_at, now)
}

#[napi]
pub fn bot_summoner_tactics_decide_no_summon(
    is_necromancer: bool,
    has_corpse_skill: bool,
    has_summon_skill: bool,
    strikes_alone: bool,
) -> JsNoSummonDecision {
    let out = core::decide_no_summon(
        is_necromancer,
        has_corpse_skill,
        has_summon_skill,
        strikes_alone,
    );
    JsNoSummonDecision {
        handled: out.handled,
        reason: out.reason.to_string(),
    }
}

#[napi]
pub fn bot_summoner_tactics_decide_with_summon(
    has_heal_skill: bool,
    heal_is_pet_heal: bool,
    has_target: bool,
    target_id: f64,
    control_mode: String,
    attack_target_id: f64,
    has_buff_skill: bool,
) -> JsWithSummonDecision {
    let out = core::decide_with_summon(
        has_heal_skill,
        heal_is_pet_heal,
        has_target,
        target_id,
        &control_mode,
        attack_target_id,
        has_buff_skill,
    );
    JsWithSummonDecision {
        handled: out.handled,
        reason: out.reason.to_string(),
        ordered: out.ordered,
        need_follow: out.need_follow,
    }
}

// ---------------------------------------------------------------------------
// 4. CompanionNavigationRecovery (`bot_companion_nav_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsCompanionNavConstants {
    pub max_route_failures: u32,
    pub base_retry_delay_ms: f64,
    pub max_retry_delay_ms: f64,
    pub target_tolerance: f64,
    pub default_arrival_radius: f64,
    pub initial_errand_path_max_nodes: u32,
    pub recovery_errand_path_max_nodes: u32,
}

#[napi(object)]
pub struct JsMovePlanIn {
    pub kind: String,
    pub target_actor_id: f64,
    pub target: JsPoint3D,
    pub prev_key: Option<String>,
    pub prev_failures: u32,
    pub prev_last_failure_at: f64,
    pub prev_retry_at: f64,
    pub prev_last_attempt_at: f64,
    pub now: f64,
    pub bot_id: f64,
    pub diag_route_usable: Option<bool>,
    pub diag_at: f64,
    pub diag_requested_to: Option<JsPoint3D>,
    pub diag_error: String,
    pub pending_requested_to: Option<JsPoint3D>,
    pub has_move_timer: bool,
    pub bot_in_motion: bool,
    pub bot_towards: bool,
    pub raw_arrival_radius: f64,
}

#[napi(object)]
pub struct JsMovePlanOut {
    pub key: String,
    pub failures: u32,
    pub last_failure_at: f64,
    pub retry_at: f64,
    pub last_attempt_at: f64,
    pub status: String,
    pub reason: Option<String>,
    pub clear_town_route_plan: bool,
    pub used_current_failure_as_diagnostic: bool,
    pub force_repath: bool,
    pub arrival_radius: f64,
    pub path_max_nodes: u32,
}

#[napi]
pub fn bot_companion_nav_constants() -> JsCompanionNavConstants {
    let c = core::companion_nav_constants();
    JsCompanionNavConstants {
        max_route_failures: c.max_route_failures,
        base_retry_delay_ms: c.base_retry_delay_ms,
        max_retry_delay_ms: c.max_retry_delay_ms,
        target_tolerance: c.target_tolerance,
        default_arrival_radius: c.default_arrival_radius,
        initial_errand_path_max_nodes: c.initial_errand_path_max_nodes,
        recovery_errand_path_max_nodes: c.recovery_errand_path_max_nodes,
    }
}

#[napi]
pub fn bot_companion_nav_same_target(
    ax: f64,
    ay: f64,
    az: f64,
    bx: f64,
    by: f64,
    bz: f64,
    tolerance: f64,
) -> bool {
    core::same_target(ax, ay, az, bx, by, bz, tolerance)
}

#[napi]
pub fn bot_companion_nav_target_key(
    kind: String,
    actor_id: f64,
    loc_x: f64,
    loc_y: f64,
    loc_z: f64,
) -> String {
    core::target_key(&kind, actor_id, loc_x, loc_y, loc_z)
}

#[napi]
pub fn bot_companion_nav_normalize_head(head: f64) -> Option<f64> {
    core::normalize_head(head)
}

#[napi]
pub fn bot_companion_nav_plan_move(input: JsMovePlanIn) -> JsMovePlanOut {
    let out = core::plan_companion_move(&core::MovePlanIn {
        kind: input.kind,
        target_actor_id: input.target_actor_id,
        target: input.target.into(),
        prev_key: input.prev_key,
        prev_failures: input.prev_failures,
        prev_last_failure_at: input.prev_last_failure_at,
        prev_retry_at: input.prev_retry_at,
        prev_last_attempt_at: input.prev_last_attempt_at,
        now: input.now,
        bot_id: input.bot_id,
        diag_route_usable: input.diag_route_usable,
        diag_at: input.diag_at,
        diag_requested_to: input.diag_requested_to.map(Into::into),
        diag_error: input.diag_error,
        pending_requested_to: input.pending_requested_to.map(Into::into),
        has_move_timer: input.has_move_timer,
        bot_in_motion: input.bot_in_motion,
        bot_towards: input.bot_towards,
        raw_arrival_radius: input.raw_arrival_radius,
    });
    JsMovePlanOut {
        key: out.key,
        failures: out.failures,
        last_failure_at: out.last_failure_at,
        retry_at: out.retry_at,
        last_attempt_at: out.last_attempt_at,
        status: out.status,
        reason: out.reason,
        clear_town_route_plan: out.clear_town_route_plan,
        used_current_failure_as_diagnostic: out.used_current_failure_as_diagnostic,
        force_repath: out.force_repath,
        arrival_radius: out.arrival_radius,
        path_max_nodes: out.path_max_nodes,
    }
}
