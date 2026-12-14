//! Thin, stateless, `worker_threads`-safe Node-API bindings for
//! `l2_bot_population_core::party_resolver`.

use l2_bot_population_core::party_resolver::{
    self, AdmissionAction, AssemblyGateAction, FinalizeRoundInput, MemberFinalizeInput,
};
use napi_derive::napi;

#[napi]
pub fn bot_pop_hunt_mana_music(
    effects: Vec<String>,
    self_ids: Vec<f64>,
    physical: f64,
    casters: f64,
    mages: f64,
    undead: bool,
) -> Vec<u32> {
    party_resolver::select_party_music(&effects, &self_ids, physical, casters, mages, undead)
}

#[napi(object)]
pub struct JsRoundStartOut {
    pub start: f64,
    pub budget_ms: f64,
}

#[napi]
pub fn bot_pop_party_res_round_start(
    timestamp: f64,
    elapsed_ms: f64,
    living_since: Vec<f64>,
) -> JsRoundStartOut {
    let out = party_resolver::compute_round_start(timestamp, elapsed_ms, &living_since);
    JsRoundStartOut {
        start: out.start,
        budget_ms: out.budget_ms,
    }
}

#[napi(object)]
pub struct JsRoundBudgetOut {
    pub fights: f64,
    pub actions: f64,
    pub share_mobs: f64,
}

#[napi]
pub fn bot_pop_party_res_round_budget(
    budget_ms: f64,
    walk_ms: f64,
    share: Option<f64>,
    member_count: u32,
    same_spot: bool,
    carry: f64,
) -> JsRoundBudgetOut {
    let out = party_resolver::compute_round_budget(
        budget_ms,
        walk_ms,
        share,
        member_count,
        same_spot,
        carry,
    );
    JsRoundBudgetOut {
        fights: out.fights,
        actions: out.actions,
        share_mobs: out.share_mobs,
    }
}

#[napi(object)]
pub struct JsAssessAssemblyOut {
    pub absent: Vec<f64>,
    pub has_assembly_absent: bool,
    pub whole: bool,
    pub note: String,
    pub note_end_moved: bool,
    pub next_resolve_at: Option<f64>,
    pub member_next_resolve_at: f64,
    pub assembly_at: Option<f64>,
}

#[napi]
pub fn bot_pop_party_res_assess_assembly(
    spot_raid_boss: bool,
    member_ids: Vec<f64>,
    wait_at: Option<f64>,
    wait_absent: Vec<f64>,
    before_assembly_at: f64,
    timestamp: f64,
    short: bool,
) -> JsAssessAssemblyOut {
    let out = party_resolver::assess_assembly(
        spot_raid_boss,
        &member_ids,
        wait_at,
        &wait_absent,
        before_assembly_at,
        timestamp,
        short,
    );
    JsAssessAssemblyOut {
        absent: out.absent,
        has_assembly_absent: out.has_assembly_absent,
        whole: out.whole,
        note: out.note.to_string(),
        note_end_moved: out.note_end_moved,
        next_resolve_at: out.next_resolve_at,
        member_next_resolve_at: out.member_next_resolve_at,
        assembly_at: out.assembly_at,
    }
}

#[napi(object)]
pub struct JsRaidFlagsOut {
    pub raid_objective: bool,
    pub raid_combat_active: bool,
}

#[napi]
pub fn bot_pop_party_res_raid_flags(
    spot_raid_boss: bool,
    spot_boss_id: Option<f64>,
    objective_source_kind: String,
    objective_boss_id: Option<f64>,
    raid_encounter_status: String,
    has_raid_encounter_inner: bool,
) -> JsRaidFlagsOut {
    let out = party_resolver::compute_raid_flags(
        spot_raid_boss,
        spot_boss_id,
        &objective_source_kind,
        objective_boss_id,
        &raid_encounter_status,
        has_raid_encounter_inner,
    );
    JsRaidFlagsOut {
        raid_objective: out.raid_objective,
        raid_combat_active: out.raid_combat_active,
    }
}

#[napi(object)]
pub struct JsAdmissionGateOut {
    pub action: String,
    pub reason: String,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_pop_party_res_admission_gate(
    marked: bool,
    admission_ok: bool,
    admission_held: bool,
    admission_reason: Option<String>,
    in_cancel_reasons: bool,
    any_member_resting: bool,
    has_raid_encounter_inner: bool,
    raid_encounter_status: String,
    roster_recheck: String,
    has_wait_at: bool,
) -> JsAdmissionGateOut {
    let out = party_resolver::evaluate_admission_gate(
        marked,
        admission_ok,
        admission_held,
        admission_reason.as_deref(),
        in_cancel_reasons,
        any_member_resting,
        has_raid_encounter_inner,
        &raid_encounter_status,
        &roster_recheck,
        has_wait_at,
    );
    let action = match out.action {
        AdmissionAction::Proceed => "proceed",
        AdmissionAction::Recheck => "recheck",
        AdmissionAction::Assembling => "assembling",
        AdmissionAction::CancelDissolved => "cancel_dissolved",
    };
    JsAdmissionGateOut {
        action: action.to_string(),
        reason: out.reason,
    }
}

#[napi(object)]
pub struct JsSyncRestOut {
    pub resting_count: u32,
    pub is_resting: bool,
    pub next_rest_until: Option<f64>,
    pub next_resolve_at: f64,
    pub cohesion: f64,
    pub risk: f64,
    pub rests: f64,
    pub debug_activity: String,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_pop_party_res_sync_rest(
    member_activities: Vec<String>,
    member_rest_untils: Vec<f64>,
    timestamp: f64,
    signs_denied: bool,
    raid_objective: bool,
    party_cohesion: f64,
    party_risk: f64,
    party_rests: f64,
) -> JsSyncRestOut {
    let out = party_resolver::compute_sync_rest(
        &member_activities,
        &member_rest_untils,
        timestamp,
        signs_denied,
        raid_objective,
        party_cohesion,
        party_risk,
        party_rests,
    );
    JsSyncRestOut {
        resting_count: out.resting_count,
        is_resting: out.is_resting,
        next_rest_until: out.next_rest_until,
        next_resolve_at: out.next_resolve_at,
        cohesion: out.cohesion,
        risk: out.risk,
        rests: out.rests,
        debug_activity: out.debug_activity.to_string(),
    }
}

#[napi(object)]
pub struct JsAssemblyGateOut {
    pub action: String,
    pub reason: String,
    pub short: bool,
    pub next_resolve_at: f64,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_pop_party_res_assembly_gate(
    raid: bool,
    admission_held: bool,
    has_clan_goal_key: bool,
    member_count: u32,
    min_party_size: f64,
    raid_comp_ready: bool,
    raid_comp_reason: String,
    assembly_ready: bool,
    opportunistic_raid: bool,
    is_grand_boss: bool,
    expires_at: f64,
    timestamp: f64,
) -> JsAssemblyGateOut {
    let out = party_resolver::evaluate_assembly_gate(
        raid,
        admission_held,
        has_clan_goal_key,
        member_count,
        min_party_size,
        raid_comp_ready,
        &raid_comp_reason,
        assembly_ready,
        opportunistic_raid,
        is_grand_boss,
        expires_at,
        timestamp,
    );
    let action = match out.action {
        AssemblyGateAction::Proceed => "proceed",
        AssemblyGateAction::Assembling => "assembling",
        AssemblyGateAction::NativeWait => "native_wait",
    };
    JsAssemblyGateOut {
        action: action.to_string(),
        reason: out.reason,
        short: out.short,
        next_resolve_at: out.next_resolve_at,
    }
}

#[napi(object)]
pub struct JsMemberFinalizeIn {
    pub character_id: f64,
    pub initial_hp: f64,
    pub initial_deaths: f64,
    pub level: f64,
    pub has_resolved_vitals: bool,
    pub resolved_max_hp: f64,
    pub resolved_hp_or: f64,
    pub resolved_max_mp: f64,
    pub resolved_mp_or: f64,
    pub fallback_hp: Option<f64>,
    pub fallback_max_hp: f64,
    pub fallback_hp_or: f64,
    pub fallback_mp: Option<f64>,
    pub fallback_max_mp: f64,
    pub fallback_mp_or: f64,
    pub needs_rest: bool,
    pub is_helper_recovery: bool,
    pub drops_rolled: f64,
    pub drops_awarded: f64,
    pub rng_roll: f64,
}

#[napi(object)]
pub struct JsFinalizeRoundIn {
    pub raid: bool,
    pub raid_action_bound: bool,
    pub combat_ms: f64,
    pub timestamp: f64,
    pub done_at: f64,
    pub ended: Option<String>,
    pub attempted_fights: f64,
    pub avoided_reason: Option<String>,
    pub fights: f64,
    pub wins: f64,
    pub losses: f64,
    pub pending_fight: bool,
    pub rest_until: Option<f64>,
    pub party_cohesion: f64,
    pub party_risk: f64,
    pub party_fights_resolved: f64,
    pub party_fights_won: f64,
    pub party_deaths: f64,
    pub party_rests: f64,
    pub round_has_share: bool,
    pub round_share_mobs: f64,
    pub mobs_killed: f64,
    pub raid_failed: bool,
    pub raid_defeated: bool,
    pub outer_rng_roll: f64,
    pub members: Vec<JsMemberFinalizeIn>,
}

#[napi(object)]
pub struct JsMemberFinalizeOut {
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub activity: String,
    pub newly_dead: bool,
    pub death_count: f64,
    pub clear_cold_combat: bool,
    pub next_resolve_at: f64,
}

#[napi(object)]
pub struct JsFinalizeRoundOut {
    pub raid_next_resolve_at: f64,
    pub party_roster: String,
    pub member_outputs: Vec<JsMemberFinalizeOut>,
    pub fights: f64,
    pub wins: f64,
    pub losses: f64,
    pub deaths: f64,
    pub resting: f64,
    pub drops_rolled: f64,
    pub drops_awarded: f64,
    pub cohesion: f64,
    pub risk: f64,
    pub cold_share_carry: Option<f64>,
    pub fights_resolved: f64,
    pub fights_won: f64,
    pub party_deaths_total: f64,
    pub party_rests_total: f64,
    pub dissolved: bool,
    pub party_break_reason: Option<String>,
    pub party_rest_until: Option<f64>,
    pub next_resolve_at: Option<f64>,
    pub party_hunt_weight: u32,
    pub unhuntable: bool,
}

#[napi]
pub fn bot_pop_party_res_finalize_round(input: JsFinalizeRoundIn) -> JsFinalizeRoundOut {
    let core_in = FinalizeRoundInput {
        raid: input.raid,
        raid_action_bound: input.raid_action_bound,
        combat_ms: input.combat_ms,
        timestamp: input.timestamp,
        done_at: input.done_at,
        ended: input.ended,
        attempted_fights: input.attempted_fights,
        avoided_reason: input.avoided_reason,
        fights: input.fights,
        wins: input.wins,
        losses: input.losses,
        pending_fight: input.pending_fight,
        rest_until: input.rest_until,
        party_cohesion: input.party_cohesion,
        party_risk: input.party_risk,
        party_fights_resolved: input.party_fights_resolved,
        party_fights_won: input.party_fights_won,
        party_deaths: input.party_deaths,
        party_rests: input.party_rests,
        round_has_share: input.round_has_share,
        round_share_mobs: input.round_share_mobs,
        mobs_killed: input.mobs_killed,
        raid_failed: input.raid_failed,
        raid_defeated: input.raid_defeated,
        outer_rng_roll: input.outer_rng_roll,
        members: input
            .members
            .into_iter()
            .map(|m| MemberFinalizeInput {
                character_id: m.character_id,
                initial_hp: m.initial_hp,
                initial_deaths: m.initial_deaths,
                level: m.level,
                has_resolved_vitals: m.has_resolved_vitals,
                resolved_max_hp: m.resolved_max_hp,
                resolved_hp_or: m.resolved_hp_or,
                resolved_max_mp: m.resolved_max_mp,
                resolved_mp_or: m.resolved_mp_or,
                fallback_hp: m.fallback_hp,
                fallback_max_hp: m.fallback_max_hp,
                fallback_hp_or: m.fallback_hp_or,
                fallback_mp: m.fallback_mp,
                fallback_max_mp: m.fallback_max_mp,
                fallback_mp_or: m.fallback_mp_or,
                needs_rest: m.needs_rest,
                is_helper_recovery: m.is_helper_recovery,
                drops_rolled: m.drops_rolled,
                drops_awarded: m.drops_awarded,
                rng_roll: m.rng_roll,
            })
            .collect(),
    };
    let out = party_resolver::finalize_round(&core_in);
    JsFinalizeRoundOut {
        raid_next_resolve_at: out.raid_next_resolve_at,
        party_roster: out.party_roster,
        member_outputs: out
            .member_outputs
            .into_iter()
            .map(|m| JsMemberFinalizeOut {
                hp: m.hp,
                max_hp: m.max_hp,
                mp: m.mp,
                max_mp: m.max_mp,
                activity: m.activity,
                newly_dead: m.newly_dead,
                death_count: m.death_count,
                clear_cold_combat: m.clear_cold_combat,
                next_resolve_at: m.next_resolve_at,
            })
            .collect(),
        fights: out.fights,
        wins: out.wins,
        losses: out.losses,
        deaths: out.deaths,
        resting: out.resting,
        drops_rolled: out.drops_rolled,
        drops_awarded: out.drops_awarded,
        cohesion: out.cohesion,
        risk: out.risk,
        cold_share_carry: out.cold_share_carry,
        fights_resolved: out.fights_resolved,
        fights_won: out.fights_won,
        party_deaths_total: out.party_deaths_total,
        party_rests_total: out.party_rests_total,
        dissolved: out.dissolved,
        party_break_reason: out.party_break_reason,
        party_rest_until: out.party_rest_until,
        next_resolve_at: out.next_resolve_at,
        party_hunt_weight: out.party_hunt_weight,
        unhuntable: out.unhuntable,
    }
}
