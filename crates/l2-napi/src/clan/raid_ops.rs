//! Thin Node-API bindings for `l2_clan_core::raid_ops` (`ClanRaidOffense`,
//! `ClanRaidEstimate`, and `ClanRaidRoster`).

use l2_clan_core::raid_ops;
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// Raid Offense (`ClanRaidOffense`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsOffensePlanInput {
    pub melee_damage_avg: f64,
    pub normal_attack_ms: f64,
    pub mp: f64,
    pub melee_uses_shots: bool,
    pub has_selected_spell: bool,
    pub skill_id: f64,
    pub hit_damage_avg: f64,
    pub raw_cast_ms: f64,
    pub raw_reuse: f64,
    pub static_reuse: bool,
    pub m_reuse_mul: f64,
    pub m_reuse_div: f64,
    pub cast_spd: f64,
    pub skill_reuse: f64,
    pub skill_mp: f64,
    pub item_casts: f64,
    pub spell_uses_shots: bool,
}

#[napi(object)]
pub struct JsOffensePlan {
    pub melee_dps: f64,
    pub mp: f64,
    pub has_selected: bool,
    pub uses_shots: bool,
    pub skill_id: f64,
    pub cast_ms: f64,
    pub cycle_ms: f64,
    pub cold_cycle_ms: f64,
    pub item_casts: f64,
    pub cost: f64,
    pub hit: f64,
}

#[napi(object)]
pub struct JsOffenseAttackResult {
    pub dps: f64,
    pub rate: f64,
    pub reserve_rate: Option<f64>,
    pub uses_shots: bool,
    pub magic: bool,
    pub skill_id: Option<f64>,
    pub casts: Option<f64>,
    pub cast_ms: Option<f64>,
    pub cost: Option<f64>,
}

#[napi]
pub fn clan_raid_ops_offense_item_casts(
    item_id: f64,
    item_count: f64,
    self_ids: Float64Array,
    amounts: Float64Array,
) -> Result<f64> {
    if self_ids.len() != amounts.len() {
        return Err(Error::from_reason(
            "clan_raid_ops_offense_item_casts array length mismatch",
        ));
    }
    Ok(raid_ops::offense_item_casts(
        item_id,
        item_count,
        &self_ids,
        &amounts,
    ))
}

#[napi]
pub fn clan_raid_ops_offense_build_plan(input: JsOffensePlanInput) -> JsOffensePlan {
    let plan = raid_ops::build_offense_plan(&raid_ops::OffensePlanInput {
        melee_damage_avg: input.melee_damage_avg,
        normal_attack_ms: input.normal_attack_ms,
        mp: input.mp,
        melee_uses_shots: input.melee_uses_shots,
        has_selected_spell: input.has_selected_spell,
        skill_id: input.skill_id,
        hit_damage_avg: input.hit_damage_avg,
        raw_cast_ms: input.raw_cast_ms,
        raw_reuse: input.raw_reuse,
        static_reuse: input.static_reuse,
        m_reuse_mul: input.m_reuse_mul,
        m_reuse_div: input.m_reuse_div,
        cast_spd: input.cast_spd,
        skill_reuse: input.skill_reuse,
        skill_mp: input.skill_mp,
        item_casts: input.item_casts,
        spell_uses_shots: input.spell_uses_shots,
    });
    JsOffensePlan {
        melee_dps: plan.melee_dps,
        mp: plan.mp,
        has_selected: plan.has_selected,
        uses_shots: plan.uses_shots,
        skill_id: plan.skill_id,
        cast_ms: plan.cast_ms,
        cycle_ms: plan.cycle_ms,
        cold_cycle_ms: plan.cold_cycle_ms,
        item_casts: plan.item_casts,
        cost: plan.cost,
        hit: plan.hit,
    }
}

#[napi]
pub fn clan_raid_ops_offense_attack(
    plan: JsOffensePlan,
    seconds: f64,
    normal_attack_ms: f64,
    cold_reuse: bool,
) -> JsOffenseAttackResult {
    let res = raid_ops::compute_offense_attack(
        &raid_ops::OffensePlan {
            melee_dps: plan.melee_dps,
            mp: plan.mp,
            has_selected: plan.has_selected,
            uses_shots: plan.uses_shots,
            skill_id: plan.skill_id,
            cast_ms: plan.cast_ms,
            cycle_ms: plan.cycle_ms,
            cold_cycle_ms: plan.cold_cycle_ms,
            item_casts: plan.item_casts,
            cost: plan.cost,
            hit: plan.hit,
        },
        seconds,
        normal_attack_ms,
        cold_reuse,
    );
    JsOffenseAttackResult {
        dps: res.dps,
        rate: res.rate,
        reserve_rate: res.reserve_rate,
        uses_shots: res.uses_shots,
        magic: res.magic,
        skill_id: res.skill_id,
        casts: res.casts,
        cast_ms: res.cast_ms,
        cost: res.cost,
    }
}

// ---------------------------------------------------------------------------
// Raid Estimate (`ClanRaidEstimate`)
// ---------------------------------------------------------------------------

#[napi]
pub fn clan_raid_ops_combat_role(is_music_fighter: bool, inferred_role: String) -> String {
    raid_ops::combat_role(is_music_fighter, &inferred_role).to_string()
}

#[napi]
pub fn clan_raid_ops_prep_cache_key(
    clan_id: f64,
    member_ids: Vec<String>,
    core_ids: Option<Vec<String>>,
    prune_helpers: bool,
) -> String {
    raid_ops::preparation_cache_key(clan_id, &member_ids, core_ids.as_deref(), prune_helpers)
}

#[napi]
pub fn clan_raid_ops_helper_supply_key(
    prep_key: String,
    supply_horizon: f64,
    boss_self_id: Option<String>,
) -> String {
    raid_ops::helper_supply_cache_key(&prep_key, supply_horizon, boss_self_id.as_deref())
}

#[napi]
pub fn clan_raid_ops_supply_horizon(max_fight_seconds: Option<f64>) -> f64 {
    raid_ops::supply_horizon(max_fight_seconds)
}

#[napi(object)]
pub struct JsGroupPrepSummary {
    pub ready: bool,
    pub at: f64,
    pub member_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsGroupPruningOutcome {
    pub kept_indices: Vec<u32>,
    pub dropped_helper_ids: Vec<f64>,
    pub max_at: f64,
    pub ready: bool,
}

#[napi]
pub fn clan_raid_ops_plan_group_pruning(
    groups: Vec<JsGroupPrepSummary>,
    prune_helpers: bool,
    timestamp: f64,
) -> Result<JsGroupPruningOutcome> {
    let core_groups: Vec<raid_ops::GroupPreparationSummary> = groups
        .into_iter()
        .map(|g| raid_ops::GroupPreparationSummary {
            ready: g.ready,
            at: g.at,
            member_ids: g.member_ids,
        })
        .collect();
    let out = raid_ops::plan_group_pruning(&core_groups, prune_helpers, timestamp);
    let mut kept_indices = Vec::with_capacity(out.kept_indices.len());
    for idx in out.kept_indices {
        kept_indices.push(
            u32::try_from(idx).map_err(|_| Error::from_reason("group index overflow"))?,
        );
    }
    Ok(JsGroupPruningOutcome {
        kept_indices,
        dropped_helper_ids: out.dropped_helper_ids,
        max_at: out.max_at,
        ready: out.ready,
    })
}

#[napi]
pub fn clan_raid_ops_helper_required_shots(
    max_action_rate: f64,
    supply_horizon: f64,
    per_action: f64,
) -> f64 {
    raid_ops::helper_required_shots(max_action_rate, supply_horizon, per_action)
}

#[napi(object)]
pub struct JsHelperSupplyTerm {
    pub per_action: f64,
    pub available: f64,
    pub missing: f64,
    pub cash: f64,
    pub reserve_cost: f64,
}

#[napi]
pub fn clan_raid_ops_resolve_helper_charged(
    terms: Vec<JsHelperSupplyTerm>,
    allow_helper_discharge: bool,
) -> Vec<bool> {
    let core_terms: Vec<raid_ops::HelperSupplyTerm> = terms
        .into_iter()
        .map(|t| raid_ops::HelperSupplyTerm {
            per_action: t.per_action,
            available: t.available,
            missing: t.missing,
            cash: t.cash,
            reserve_cost: t.reserve_cost,
        })
        .collect();
    raid_ops::resolve_initial_helper_charged(&core_terms, allow_helper_discharge)
}

#[napi(object)]
pub struct JsOffenseScreenResult {
    pub early: bool,
    pub reason: Option<String>,
    pub gross_dps: f64,
    pub regen: f64,
    pub seconds: Option<f64>,
}

#[napi]
pub fn clan_raid_ops_screen_offense(
    complete: bool,
    gross_dps: f64,
    regen: f64,
    seconds: f64,
    max_fight_seconds: f64,
) -> JsOffenseScreenResult {
    let res = raid_ops::screen_offense(complete, gross_dps, regen, seconds, max_fight_seconds);
    JsOffenseScreenResult {
        early: res.early,
        reason: res.reason.map(str::to_string),
        gross_dps: res.gross_dps,
        regen: res.regen,
        seconds: res.seconds,
    }
}

#[napi(object)]
pub struct JsShotPlanRow {
    pub id: f64,
    pub per_action: f64,
    pub stock: f64,
    pub required: f64,
}

#[napi(object)]
pub struct JsSupplyRow {
    pub id: f64,
    pub self_id: f64,
    pub available: f64,
    pub missing: f64,
    pub cash: f64,
    pub reserve_or_cost: f64,
}

#[napi]
pub fn clan_raid_ops_resolve_helper_discharge(
    reasons: Vec<String>,
    core_ids: Float64Array,
    shot_plans: Vec<JsShotPlanRow>,
    supplies: Vec<JsSupplyRow>,
    helper_ids: Float64Array,
    helper_charged: Vec<bool>,
    fund_supplies: bool,
) -> Result<Option<Vec<bool>>> {
    if helper_ids.len() != helper_charged.len() {
        return Err(Error::from_reason(
            "clan_raid_ops_resolve_helper_discharge helper array length mismatch",
        ));
    }
    let plans: Vec<raid_ops::ShotPlanRow> = shot_plans
        .into_iter()
        .map(|p| raid_ops::ShotPlanRow {
            id: p.id,
            per_action: p.per_action,
            stock: p.stock,
            required: p.required,
        })
        .collect();
    let sups: Vec<raid_ops::SupplyRow> = supplies
        .into_iter()
        .map(|s| raid_ops::SupplyRow {
            id: s.id,
            self_id: s.self_id,
            available: s.available,
            missing: s.missing,
            cash: s.cash,
            reserve_or_cost: s.reserve_or_cost,
        })
        .collect();
    Ok(raid_ops::resolve_helper_discharge(
        &reasons,
        &core_ids,
        &plans,
        &sups,
        &helper_ids,
        &helper_charged,
        fund_supplies,
    ))
}

#[napi(object)]
pub struct JsFinalEstimate {
    pub fight_seconds: f64,
    pub preparation_seconds: f64,
    pub recovery_seconds: f64,
    pub success_chance: f64,
    pub damage_per_second: f64,
    pub regeneration_per_second: f64,
    pub healing_budget: f64,
    pub healing_per_second: f64,
    pub tank_survival_seconds: f64,
    pub supply_cost: f64,
    pub supply_reserve_cost: f64,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn clan_raid_ops_build_final_estimate(
    seconds: f64,
    prep_at: f64,
    timestamp: f64,
    gross_dps: f64,
    regen: f64,
    healing: f64,
    max_hp: f64,
    boss_dps: f64,
    guard_dps: f64,
    supply_costs: Float64Array,
    supply_reserve_costs: Float64Array,
) -> Result<JsFinalEstimate> {
    if supply_costs.len() != supply_reserve_costs.len() {
        return Err(Error::from_reason(
            "clan_raid_ops_build_final_estimate supply array length mismatch",
        ));
    }
    let est = raid_ops::build_final_estimate(
        seconds,
        prep_at,
        timestamp,
        gross_dps,
        regen,
        healing,
        max_hp,
        boss_dps,
        guard_dps,
        &supply_costs,
        &supply_reserve_costs,
    );
    Ok(JsFinalEstimate {
        fight_seconds: est.fight_seconds,
        preparation_seconds: est.preparation_seconds,
        recovery_seconds: est.recovery_seconds,
        success_chance: est.success_chance,
        damage_per_second: est.damage_per_second,
        regeneration_per_second: est.regeneration_per_second,
        healing_budget: est.healing_budget,
        healing_per_second: est.healing_per_second,
        tank_survival_seconds: est.tank_survival_seconds,
        supply_cost: est.supply_cost,
        supply_reserve_cost: est.supply_reserve_cost,
    })
}

// ---------------------------------------------------------------------------
// Raid Roster (`ClanRaidRoster`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsMarkerInput {
    pub clan_id: Option<f64>,
    pub owner_section: Option<String>,
    pub goal_key: Option<String>,
    pub goal_key_truthy: bool,
    pub generation: Option<String>,
    pub generation_truthy: bool,
    pub source_id: Option<String>,
    pub source_id_truthy: bool,
    pub npc_id: Option<f64>,
    pub raid_instance_id: Option<String>,
    pub raid_instance_id_truthy: bool,
    pub min_party_size: Option<f64>,
    pub max_party_size: Option<f64>,
    pub member_ids_is_array: bool,
    pub member_ids: Vec<f64>,
    pub has_core_member_ids: bool,
    pub core_member_ids_is_array: bool,
    pub core_member_ids: Vec<f64>,
    pub uncharged_is_undefined: bool,
    pub uncharged_is_array: bool,
    pub uncharged_helper_ids: Vec<f64>,
}

fn decode_marker(m: JsMarkerInput) -> raid_ops::MarkerData {
    raid_ops::MarkerData {
        clan_id: m.clan_id,
        owner_section: m.owner_section,
        goal_key: m.goal_key,
        goal_key_truthy: m.goal_key_truthy,
        generation: m.generation,
        generation_truthy: m.generation_truthy,
        source_id: m.source_id,
        source_id_truthy: m.source_id_truthy,
        npc_id: m.npc_id,
        raid_instance_id: m.raid_instance_id,
        raid_instance_id_truthy: m.raid_instance_id_truthy,
        min_party_size: m.min_party_size,
        max_party_size: m.max_party_size,
        member_ids_is_array: m.member_ids_is_array,
        member_ids: m.member_ids,
        has_core_member_ids: m.has_core_member_ids,
        core_member_ids_is_array: m.core_member_ids_is_array,
        core_member_ids: m.core_member_ids,
        uncharged_is_undefined: m.uncharged_is_undefined,
        uncharged_is_array: m.uncharged_is_array,
        uncharged_helper_ids: m.uncharged_helper_ids,
    }
}

#[napi(object)]
pub struct JsMarkerIdentityLists {
    pub member_ids: Vec<f64>,
    pub core_ids: Vec<f64>,
    pub uncharged_helper_ids: Vec<f64>,
    pub groups: Vec<Vec<f64>>,
}

#[napi]
pub fn clan_raid_ops_exact_ids(left: Float64Array, right: Float64Array) -> bool {
    raid_ops::exact_ids(&left, &right)
}

#[napi]
pub fn clan_raid_ops_marker_identity(marker: JsMarkerInput) -> JsMarkerIdentityLists {
    let m = decode_marker(marker);
    let lists = raid_ops::marker_identity_lists(&m);
    JsMarkerIdentityLists {
        member_ids: lists.member_ids,
        core_ids: lists.core_ids,
        uncharged_helper_ids: lists.uncharged_helper_ids,
        groups: lists.groups,
    }
}

#[napi]
pub fn clan_raid_ops_marker_same(left: JsMarkerInput, right: JsMarkerInput) -> bool {
    let l = decode_marker(left);
    let r = decode_marker(right);
    raid_ops::marker_same(&l, &r)
}

#[napi]
pub fn clan_raid_ops_marker_valid(marker: JsMarkerInput) -> bool {
    let m = decode_marker(marker);
    raid_ops::marker_valid(&m)
}

#[napi(object)]
pub struct JsSpotCheck {
    pub id: Option<String>,
    pub raid_boss_template_id: f64,
    pub raid_instance_id: Option<String>,
    pub raid_world_available: bool,
}

#[napi(object)]
pub struct JsAdmissionProofInput {
    pub party_id: Option<String>,
    pub opened_at: f64,
    pub started_at: Option<f64>,
    pub marker: Option<JsMarkerInput>,
    pub member_rows_valid: bool,
    pub member_row_ids: Vec<f64>,
    pub exec_at: Option<f64>,
    pub exec_attacker_id: Option<f64>,
    pub exec_target_id: Option<f64>,
    pub exec_boss_id: Option<f64>,
    pub exec_raid_instance_id: Option<String>,
}

fn decode_spot(s: JsSpotCheck) -> raid_ops::SpotCheck {
    raid_ops::SpotCheck {
        id: s.id,
        raid_boss_template_id: s.raid_boss_template_id,
        raid_instance_id: s.raid_instance_id,
        raid_world_available: s.raid_world_available,
    }
}

fn decode_proof(p: JsAdmissionProofInput) -> raid_ops::AdmissionProof {
    raid_ops::AdmissionProof {
        party_id: p.party_id,
        opened_at: p.opened_at,
        started_at: p.started_at,
        marker: p.marker.map(decode_marker),
        member_rows_valid: p.member_rows_valid,
        member_row_ids: p.member_row_ids,
        exec_at: p.exec_at,
        exec_attacker_id: p.exec_attacker_id,
        exec_target_id: p.exec_target_id,
        exec_boss_id: p.exec_boss_id,
        exec_raid_instance_id: p.exec_raid_instance_id,
    }
}

#[napi]
pub fn clan_raid_ops_party_admitted(
    marker: Option<JsMarkerInput>,
    party_id: Option<String>,
    proof: Option<JsAdmissionProofInput>,
    spot: Option<JsSpotCheck>,
) -> bool {
    let m = marker.map(decode_marker);
    let p = proof.map(decode_proof);
    let s = spot.map(decode_spot);
    raid_ops::party_admitted(m.as_ref(), party_id.as_deref(), p.as_ref(), s.as_ref())
}

#[napi]
pub fn clan_raid_ops_party_held(
    marker: Option<JsMarkerInput>,
    party_id: Option<String>,
    party_member_ids_is_array: bool,
    party_member_ids: Float64Array,
    proof: Option<JsAdmissionProofInput>,
    spot: Option<JsSpotCheck>,
) -> bool {
    let m = marker.map(decode_marker);
    let p = proof.map(decode_proof);
    let s = spot.map(decode_spot);
    raid_ops::party_held(
        m.as_ref(),
        party_id.as_deref(),
        party_member_ids_is_array,
        &party_member_ids,
        p.as_ref(),
        s.as_ref(),
    )
}

#[napi]
pub fn clan_raid_ops_native_hot_started(
    marker: Option<JsMarkerInput>,
    party_id: Option<String>,
    party_member_ids_is_array: bool,
    party_member_ids: Float64Array,
    proof: Option<JsAdmissionProofInput>,
) -> bool {
    let m = marker.map(decode_marker);
    let p = proof.map(decode_proof);
    raid_ops::native_hot_started(
        m.as_ref(),
        party_id.as_deref(),
        party_member_ids_is_array,
        &party_member_ids,
        p.as_ref(),
    )
}

#[napi(object)]
pub struct JsSelectMemberInput {
    pub id: f64,
    pub character_id: Option<f64>,
    pub clan_id: f64,
    pub objective_marker: Option<JsMarkerInput>,
}

#[napi(object)]
pub struct JsSelectMembersOutcome {
    pub valid: bool,
    pub core_indices: Vec<u32>,
    pub ordered_indices: Vec<Option<u32>>,
}

#[napi]
pub fn clan_raid_ops_select_member_indices(
    marker: JsMarkerInput,
    members: Vec<JsSelectMemberInput>,
) -> Result<JsSelectMembersOutcome> {
    let m = decode_marker(marker);
    let inputs: Vec<raid_ops::SelectMemberInput> = members
        .into_iter()
        .map(|mem| raid_ops::SelectMemberInput {
            id: mem.id,
            character_id: mem.character_id,
            clan_id: mem.clan_id,
            objective_marker: mem.objective_marker.map(decode_marker),
        })
        .collect();
    let out = raid_ops::select_member_indices(&m, &inputs);
    let mut core_indices = Vec::with_capacity(out.core_indices.len());
    for idx in out.core_indices {
        core_indices.push(u32::try_from(idx).map_err(|_| Error::from_reason("index overflow"))?);
    }
    let mut ordered_indices = Vec::with_capacity(out.ordered_indices.len());
    for opt_idx in out.ordered_indices {
        ordered_indices.push(match opt_idx {
            Some(idx) => {
                Some(u32::try_from(idx).map_err(|_| Error::from_reason("index overflow"))?)
            }
            None => None,
        });
    }
    Ok(JsSelectMembersOutcome {
        valid: out.valid,
        core_indices,
        ordered_indices,
    })
}

#[napi(object)]
pub struct JsOwnerMemberRow {
    pub id: f64,
    pub class_id: f64,
    pub clan_id: f64,
    pub level: f64,
    pub reserved: bool,
}

#[napi(object)]
pub struct JsAdmissionOwnerInput {
    pub mode: Option<String>,
    pub marker: Option<JsMarkerInput>,
    pub raid_blocked: bool,
    pub members: Vec<JsOwnerMemberRow>,
}

#[napi(object)]
pub struct JsAdmissionMemberInput {
    pub id: f64,
    pub clan_id: f64,
    pub class_id: f64,
    pub level: f64,
    pub party_id: String,
    pub phase: Option<String>,
    pub hp: f64,
    pub travel: bool,
    pub trade_meeting: bool,
    pub player_party_takeover: bool,
}

#[napi(object)]
pub struct JsAdmissionPrecheckResult {
    pub status: String,
    pub reason: Option<String>,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn clan_raid_ops_admission_precheck(
    marker: Option<JsMarkerInput>,
    party_id: Option<String>,
    party_spot_id: Option<String>,
    party_member_ids_is_array: bool,
    party_member_ids: Float64Array,
    proof: Option<JsAdmissionProofInput>,
    spot: Option<JsSpotCheck>,
    owner: Option<JsAdmissionOwnerInput>,
    members: Vec<JsAdmissionMemberInput>,
    phase: Option<String>,
    arrived: bool,
) -> JsAdmissionPrecheckResult {
    let m = marker.map(decode_marker);
    let p = proof.map(decode_proof);
    let s = spot.map(decode_spot);
    let own = owner.map(|o| raid_ops::AdmissionOwnerInput {
        mode: o.mode,
        marker: o.marker.map(decode_marker),
        raid_blocked: o.raid_blocked,
        members: o
            .members
            .into_iter()
            .map(|r| raid_ops::OwnerMemberRow {
                id: r.id,
                class_id: r.class_id,
                clan_id: r.clan_id,
                level: r.level,
                reserved: r.reserved,
            })
            .collect(),
    });
    let mems: Vec<raid_ops::AdmissionMemberInput> = members
        .into_iter()
        .map(|mem| raid_ops::AdmissionMemberInput {
            id: mem.id,
            clan_id: mem.clan_id,
            class_id: mem.class_id,
            level: mem.level,
            party_id: mem.party_id,
            phase: mem.phase,
            hp: mem.hp,
            travel: mem.travel,
            trade_meeting: mem.trade_meeting,
            player_party_takeover: mem.player_party_takeover,
        })
        .collect();
    match raid_ops::admission_precheck(
        m.as_ref(),
        party_id.as_deref(),
        party_spot_id.as_deref(),
        party_member_ids_is_array,
        &party_member_ids,
        p.as_ref(),
        s.as_ref(),
        own.as_ref(),
        &mems,
        phase.as_deref(),
        arrived,
    ) {
        raid_ops::AdmissionPrecheckStatus::Legacy => JsAdmissionPrecheckResult {
            status: "legacy".to_string(),
            reason: None,
        },
        raid_ops::AdmissionPrecheckStatus::Held => JsAdmissionPrecheckResult {
            status: "held".to_string(),
            reason: None,
        },
        raid_ops::AdmissionPrecheckStatus::Fail(reason) => JsAdmissionPrecheckResult {
            status: "fail".to_string(),
            reason: Some(reason.to_string()),
        },
        raid_ops::AdmissionPrecheckStatus::NeedsHotAndPolicy => JsAdmissionPrecheckResult {
            status: "check_policy".to_string(),
            reason: None,
        },
    }
}

#[napi]
pub fn clan_raid_ops_admission_postcheck(
    marker: JsMarkerInput,
    assessment_ready: bool,
    assessment_reason: Option<String>,
    eligible_ids_is_array: bool,
    eligible_ids: Float64Array,
) -> Option<String> {
    let m = decode_marker(marker);
    raid_ops::admission_postcheck(
        &m,
        assessment_ready,
        assessment_reason.as_deref(),
        eligible_ids_is_array,
        &eligible_ids,
    )
    .map(str::to_string)
}

#[napi]
pub fn clan_raid_ops_cancel_reasons() -> Vec<String> {
    raid_ops::CANCEL_REASONS
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

#[napi]
pub fn clan_raid_ops_is_cancel_reason(reason: String) -> bool {
    raid_ops::is_cancel_reason(&reason)
}
