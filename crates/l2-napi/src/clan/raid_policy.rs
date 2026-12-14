//! Thin Node-API bindings for `l2-clan-core::raid_policy`.

use l2_clan_core::raid_policy;
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// Expedition (`ClanRaidExpedition`)
// ---------------------------------------------------------------------------

#[napi]
pub fn clan_raid_expedition_valid_groups(
    has_member_ids: bool,
    member_ids: Float64Array,
    has_core_array: bool,
    core_truthy: bool,
    core_ids: Float64Array,
) -> bool {
    raid_policy::expedition_valid_groups(
        has_member_ids,
        &member_ids,
        has_core_array,
        core_truthy,
        &core_ids,
    )
}

#[napi]
pub fn clan_raid_expedition_is_helper(
    member_ids: Float64Array,
    core_ids: Float64Array,
    core_truthy: bool,
    member_id: f64,
) -> bool {
    raid_policy::expedition_is_helper(&member_ids, &core_ids, core_truthy, member_id)
}

#[napi]
pub fn clan_raid_expedition_groups(
    member_ids: Float64Array,
    core_ids: Option<Float64Array>,
) -> Vec<Vec<f64>> {
    raid_policy::expedition_groups(&member_ids, core_ids.as_deref())
}

#[napi]
pub fn clan_raid_expedition_party_member_indices(
    member_ids: Float64Array,
    core_ids: Float64Array,
    target_id: f64,
    candidate_ids: Float64Array,
) -> Vec<u32> {
    raid_policy::expedition_party_member_indices(&member_ids, &core_ids, target_id, &candidate_ids)
}

#[napi]
pub fn clan_raid_expedition_capacity(
    has_member_ids: bool,
    member_ids: Float64Array,
    has_core_array: bool,
    core_truthy: bool,
    core_ids: Float64Array,
) -> u32 {
    raid_policy::expedition_capacity(
        has_member_ids,
        &member_ids,
        has_core_array,
        core_truthy,
        &core_ids,
    )
}

// ---------------------------------------------------------------------------
// Raid Policy (`ClanRaidPolicy`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsAvailableMemberInput {
    pub id: f64,
    pub phase: String,
    pub has_party_id: bool,
    pub retained: bool,
    pub reclaimable_equipment_party: bool,
    pub level: f64,
    pub boss_avg_level: f64,
    pub max_boss_level: f64,
    pub has_active_backoff: bool,
}

#[napi]
pub fn clan_raid_policy_available_member(input: JsAvailableMemberInput) -> bool {
    raid_policy::available_member(
        input.id,
        &input.phase,
        input.has_party_id,
        input.retained,
        input.reclaimable_equipment_party,
        input.level,
        input.boss_avg_level,
        input.max_boss_level,
        input.has_active_backoff,
    )
}

#[napi(object)]
pub struct JsAvailableClanMemberInput {
    pub id: f64,
    pub phase: String,
    pub has_party_id: bool,
    pub retained: bool,
    pub reclaimable_equipment_party: bool,
    pub level: f64,
    pub boss_avg_level: f64,
    pub max_boss_level: f64,
    pub has_active_backoff: bool,
    pub member_clan_id: f64,
}

#[napi]
pub fn clan_raid_policy_filter_available(
    members: Vec<JsAvailableClanMemberInput>,
    clan_id: f64,
) -> Vec<u32> {
    let entries: Vec<raid_policy::AvailableClanMemberInput> = members
        .into_iter()
        .map(|m| raid_policy::AvailableClanMemberInput {
            id: m.id,
            phase: m.phase,
            has_party_id: m.has_party_id,
            retained: m.retained,
            reclaimable_equipment_party: m.reclaimable_equipment_party,
            level: m.level,
            boss_avg_level: m.boss_avg_level,
            max_boss_level: m.max_boss_level,
            has_active_backoff: m.has_active_backoff,
            member_clan_id: m.member_clan_id,
        })
        .collect();
    raid_policy::filter_available_members(&entries, clan_id)
}

#[napi]
pub fn clan_raid_policy_raid_role(is_party_music_fighter: bool, roster_role: String) -> String {
    raid_policy::raid_role(is_party_music_fighter, &roster_role)
}

#[napi(object)]
pub struct JsCoreArmorSummary {
    pub weight: u32,
    pub rank: f64,
}

#[napi]
pub fn clan_raid_policy_core_armor_summary(
    slots: Vec<i32>,
    ranks: Float64Array,
) -> Result<JsCoreArmorSummary> {
    let (weight, rank) =
        raid_policy::core_armor_summary(&slots, &ranks).map_err(Error::from_reason)?;
    Ok(JsCoreArmorSummary { weight, rank })
}

#[napi]
pub fn clan_raid_policy_tank_armor_requirement(
    member_level: f64,
    boss_avg_level: f64,
    required_rank: f64,
) -> f64 {
    raid_policy::tank_armor_requirement(member_level, boss_avg_level, required_rank)
}

#[napi]
pub fn clan_raid_policy_effective_combat_level(
    member_level: f64,
    readiness_effective_level: f64,
    armor_count: f64,
    armor_rank: f64,
    role: String,
    is_music_fighter: bool,
) -> f64 {
    raid_policy::effective_combat_level(
        member_level,
        readiness_effective_level,
        armor_count,
        armor_rank,
        &role,
        is_music_fighter,
    )
}

#[napi]
pub fn clan_raid_policy_needs_core_armor(
    role: String,
    is_damage: bool,
    member_level: f64,
    boss_avg_level: f64,
    required_rank: f64,
    readiness_armor_rank: f64,
) -> bool {
    raid_policy::needs_core_armor_fallback(
        &role,
        is_damage,
        member_level,
        boss_avg_level,
        required_rank,
        readiness_armor_rank,
    )
}

#[napi(object)]
pub struct JsCombatCapableInput {
    pub role: String,
    pub is_music_fighter: bool,
    pub is_damage: bool,
    pub has_weapon: bool,
    pub armor_count: f64,
    pub weapon_rank: f64,
    pub armor_rank: f64,
    pub effective_level: f64,
    pub member_level: f64,
    pub boss_avg_level: f64,
    pub required_rank: f64,
    pub core_armor_weight: Option<f64>,
    pub core_armor_rank: Option<f64>,
}

#[napi]
pub fn clan_raid_policy_combat_capable(input: JsCombatCapableInput) -> bool {
    raid_policy::combat_capable(
        &input.role,
        input.is_music_fighter,
        input.is_damage,
        input.has_weapon,
        input.armor_count,
        input.weapon_rank,
        input.armor_rank,
        input.effective_level,
        input.member_level,
        input.boss_avg_level,
        input.required_rank,
        input.core_armor_weight,
        input.core_armor_rank,
    )
}

#[napi(object)]
pub struct JsFeasibilityMemberInput {
    pub role: String,
    pub is_music_fighter: bool,
    pub member_level: f64,
    pub readiness_effective_level: f64,
    pub armor_count: f64,
    pub armor_rank: f64,
}

#[napi(object)]
pub struct JsFeasibilityResult {
    pub ready: bool,
    pub average_effective_level: f64,
    pub tank_effective_level: f64,
    pub required_gear_rank: f64,
    pub reason: String,
}

#[napi]
pub fn clan_raid_policy_feasibility(
    entries: Vec<JsFeasibilityMemberInput>,
    required_rank: f64,
) -> JsFeasibilityResult {
    let parsed: Vec<raid_policy::FeasibilityMemberInput> = entries
        .into_iter()
        .map(|e| raid_policy::FeasibilityMemberInput {
            role: e.role,
            is_music_fighter: e.is_music_fighter,
            member_level: e.member_level,
            readiness_effective_level: e.readiness_effective_level,
            armor_count: e.armor_count,
            armor_rank: e.armor_rank,
        })
        .collect();
    let res = raid_policy::feasibility(&parsed, required_rank);
    JsFeasibilityResult {
        ready: res.ready,
        average_effective_level: res.average_effective_level,
        tank_effective_level: res.tank_effective_level,
        required_gear_rank: res.required_gear_rank,
        reason: res.reason.to_string(),
    }
}

#[napi(object)]
pub struct JsCompositionMemberInput {
    pub raid_role: String,
    pub is_music_fighter: bool,
    pub is_healing_buffer: bool,
    pub capable_healer: bool,
    pub capable_main_buffer: bool,
    pub capable_healing_buffer: bool,
}

#[napi(object)]
pub struct JsCompositionHealing {
    pub healers: u32,
    pub healing_buffers: u32,
}

#[napi(object)]
pub struct JsCompositionRequirements {
    pub members: f64,
    pub core_members: u32,
    pub tanks: u32,
    pub main_buffers: u32,
    pub damage: u32,
    pub healing: JsCompositionHealing,
}

#[napi(object)]
pub struct JsCompositionDeficits {
    pub members: f64,
    pub tanks: u32,
    pub main_buffers: u32,
    pub damage: u32,
    pub healing: JsCompositionHealing,
}

#[napi(object)]
pub struct JsCompositionResult {
    pub ready: bool,
    pub tanks: u32,
    pub healers: u32,
    pub buffers: u32,
    pub healing_buffers: u32,
    pub music_fighters: u32,
    pub damage_roles: u32,
    pub requirements: JsCompositionRequirements,
    pub deficits: JsCompositionDeficits,
    pub reason: String,
}

#[napi]
pub fn clan_raid_policy_composition(
    members: Vec<JsCompositionMemberInput>,
    desired_members: f64,
) -> JsCompositionResult {
    let parsed: Vec<raid_policy::CompositionMemberInput> = members
        .into_iter()
        .map(|m| raid_policy::CompositionMemberInput {
            raid_role: m.raid_role,
            is_music_fighter: m.is_music_fighter,
            is_healing_buffer: m.is_healing_buffer,
            capable_healer: m.capable_healer,
            capable_main_buffer: m.capable_main_buffer,
            capable_healing_buffer: m.capable_healing_buffer,
        })
        .collect();
    let res = raid_policy::composition(&parsed, desired_members);
    JsCompositionResult {
        ready: res.ready,
        tanks: res.tanks,
        healers: res.healers,
        buffers: res.buffers,
        healing_buffers: res.healing_buffers,
        music_fighters: res.music_fighters,
        damage_roles: res.damage_roles,
        requirements: JsCompositionRequirements {
            members: res.desired_members,
            core_members: raid_policy::MIN_MEMBERS as u32,
            tanks: 1,
            main_buffers: 1,
            damage: 2,
            healing: JsCompositionHealing {
                healers: 1,
                healing_buffers: 2,
            },
        },
        deficits: JsCompositionDeficits {
            members: res.deficit_members,
            tanks: res.deficit_tanks,
            main_buffers: res.deficit_main_buffers,
            damage: res.deficit_damage,
            healing: JsCompositionHealing {
                healers: res.deficit_healing_healers,
                healing_buffers: res.deficit_healing_buffers,
            },
        },
        reason: res.reason.to_string(),
    }
}

#[napi(object)]
pub struct JsRankMemberInput {
    pub id: f64,
    pub activity: String,
    pub has_travel: bool,
    pub strength: f64,
    pub level: f64,
}

#[napi]
pub fn clan_raid_policy_rank_members(
    members: Vec<JsRankMemberInput>,
    preferred_ids: Float64Array,
) -> Vec<u32> {
    let parsed: Vec<raid_policy::RankMemberInput> = members
        .into_iter()
        .map(|m| raid_policy::RankMemberInput {
            id: m.id,
            activity: m.activity,
            has_travel: m.has_travel,
            strength: m.strength,
            level: m.level,
        })
        .collect();
    raid_policy::rank_raid_members(&parsed, &preferred_ids)
}

#[napi(object)]
pub struct JsSelectMemberInput {
    pub id: f64,
    pub raid_role: String,
    pub role_class_id: Option<f64>,
    pub is_music_fighter: bool,
    pub is_healing_buffer: bool,
    pub capable_main_buffer: bool,
    pub capable_healer: bool,
    pub capable_healing_buffer: bool,
}

#[napi]
pub fn clan_raid_policy_select_ranked_members(
    ranked: Vec<JsSelectMemberInput>,
    preferred_ids: Float64Array,
    beneficiary_id: f64,
    require_capabilities: bool,
) -> Vec<u32> {
    let parsed: Vec<raid_policy::SelectMemberInput> = ranked
        .into_iter()
        .map(|m| raid_policy::SelectMemberInput {
            id: m.id,
            raid_role: m.raid_role,
            role_class_id: m.role_class_id,
            is_music_fighter: m.is_music_fighter,
            is_healing_buffer: m.is_healing_buffer,
            capable_main_buffer: m.capable_main_buffer,
            capable_healer: m.capable_healer,
            capable_healing_buffer: m.capable_healing_buffer,
        })
        .collect();
    raid_policy::select_ranked_members(&parsed, &preferred_ids, beneficiary_id, require_capabilities)
}

#[napi(object)]
pub struct JsFillerMemberInput {
    pub id: f64,
    pub level: f64,
}

#[napi]
pub fn clan_raid_policy_select_fillers(
    available: Vec<JsFillerMemberInput>,
    already_selected_ids: Float64Array,
    preferred_ids: Float64Array,
    current_count: u32,
) -> Vec<u32> {
    let parsed: Vec<raid_policy::FillerMemberInput> = available
        .into_iter()
        .map(|m| raid_policy::FillerMemberInput {
            id: m.id,
            level: m.level,
        })
        .collect();
    raid_policy::select_fillers(
        &parsed,
        &already_selected_ids,
        &preferred_ids,
        current_count as usize,
    )
}

#[napi]
pub fn clan_raid_policy_should_expand_helpers(
    structural_ready: bool,
    eligible_len: u32,
    has_core_member_ids: bool,
    allow_helpers: bool,
    clan_id: f64,
    desired_members: f64,
    forecast_reason: Option<String>,
) -> bool {
    raid_policy::should_expand_helpers(
        structural_ready,
        eligible_len as usize,
        has_core_member_ids,
        allow_helpers,
        clan_id,
        desired_members,
        forecast_reason.as_deref(),
    )
}

#[napi(object)]
pub struct JsHelperCandidateInput {
    pub id: f64,
    pub clan_id: f64,
    pub raid_role: String,
    pub damage_score: f64,
}

#[napi]
pub fn clan_raid_policy_rank_helper_candidates(
    available: Vec<JsHelperCandidateInput>,
    main_ids: Float64Array,
    clan_id: f64,
    has_core_member_ids: bool,
    preferred_ids: Float64Array,
) -> Vec<u32> {
    let parsed: Vec<raid_policy::HelperCandidateInput> = available
        .into_iter()
        .map(|m| raid_policy::HelperCandidateInput {
            id: m.id,
            clan_id: m.clan_id,
            raid_role: m.raid_role,
            damage_score: m.damage_score,
        })
        .collect();
    raid_policy::rank_helper_candidates(
        &parsed,
        &main_ids,
        clan_id,
        has_core_member_ids,
        &preferred_ids,
    )
}

#[napi(object)]
pub struct JsFinalizeAssessmentInput {
    pub eligible_ids: Float64Array,
    pub core_len: u32,
    pub desired_members: f64,
    pub core_member_ids: Option<Float64Array>,
    pub raid_composition_ready: bool,
    pub power_ready: bool,
    pub power_reason: String,
    pub forecast_ready: Option<bool>,
    pub forecast_reason: Option<String>,
    pub forecast_reasons: Vec<String>,
    pub shot_plan_ids: Float64Array,
}

#[napi(object)]
pub struct JsFinalizedAssessment {
    pub ready: bool,
    pub reason: String,
    pub uncharged_helper_ids: Option<Vec<f64>>,
    pub deficit_core_members: u32,
    pub deficit_gear: u32,
    pub deficit_power: u32,
    pub min_members: f64,
    pub max_members: u32,
}

#[napi]
pub fn clan_raid_policy_finalize_assessment(
    input: JsFinalizeAssessmentInput,
) -> JsFinalizedAssessment {
    let res = raid_policy::finalize_assessment(
        &input.eligible_ids,
        input.core_len as usize,
        input.desired_members,
        input.core_member_ids.as_deref(),
        input.raid_composition_ready,
        input.power_ready,
        &input.power_reason,
        input.forecast_ready,
        input.forecast_reason.as_deref(),
        &input.forecast_reasons,
        &input.shot_plan_ids,
    );
    JsFinalizedAssessment {
        ready: res.ready,
        reason: res.reason,
        uncharged_helper_ids: res.uncharged_helper_ids,
        deficit_core_members: res.deficit_core_members,
        deficit_gear: res.deficit_gear,
        deficit_power: res.deficit_power,
        min_members: res.min_members,
        max_members: res.max_members,
    }
}
