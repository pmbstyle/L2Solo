//! Thin, `worker_threads`-safe Node-API bindings for
//! `l2_bot_population_core::clan_party_rules`.

use l2_bot_population_core::clan_party_rules::{
    self, ClanEconHallCandidate, ClanEconHallsInput, ClanEconWishRow, EqPartyHuntBackoff,
    EqPartyMemberIn, EqPartyNeedsReviewInput, EqPartyRecordOutcomePrepInput, EqPartySpotBackoff,
    IntakeClassWeight, LeaderClaimMemberIn, LeaderClaimPlanInput, PersonaBackgroundIntentInput,
    PersonaPreferenceInput,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ============================================================================
// 1. ClanEconomyContext
// ============================================================================

#[napi]
pub fn bot_pop_clan_econ_treasury(
    self_ids: Float64Array,
    amounts: Float64Array,
    reserved: Float64Array,
) -> f64 {
    clan_party_rules::clan_econ_treasury(self_ids.as_ref(), amounts.as_ref(), reserved.as_ref())
}

#[napi]
pub fn bot_pop_clan_econ_rest_fraction(fight: f64, rest: f64) -> f64 {
    clan_party_rules::clan_econ_rest_fraction(fight, rest)
}

#[napi(object)]
pub struct JsClanEconHallCandidate {
    pub hall_id: f64,
    pub owner_id: f64,
    pub town: String,
    pub grade: f64,
    pub minimum_bid: f64,
    pub upgrade_hp: f64,
    pub upgrade_mp: f64,
    pub maintenance: f64,
}

#[napi(object)]
pub struct JsClanEconHallsInput {
    pub clan_id: f64,
    pub horizon: f64,
    pub member_count: u32,
    pub ambition: Option<f64>,
    pub strategy_hall_id: Option<f64>,
    pub member_horizons: Float64Array,
    pub member_rest_fractions: Float64Array,
    pub member_towns: Vec<String>,
    pub halls: Vec<JsClanEconHallCandidate>,
}

#[napi(object)]
pub struct JsClanEconEvaluatedHall {
    pub hall_id: f64,
    pub value_hours: f64,
    pub maintenance: f64,
    pub price: f64,
}

#[napi(object)]
pub struct JsClanEconHallsOutput {
    pub preferred_hall_id: Option<f64>,
    pub chosen_hall_id: Option<f64>,
    pub halls: Vec<JsClanEconEvaluatedHall>,
}

#[napi]
pub fn bot_pop_clan_econ_evaluate_halls(input: JsClanEconHallsInput) -> JsClanEconHallsOutput {
    let core_in = ClanEconHallsInput {
        clan_id: input.clan_id,
        horizon: input.horizon,
        member_count: input.member_count,
        ambition: input.ambition,
        strategy_hall_id: input.strategy_hall_id,
        member_horizons: input.member_horizons.to_vec(),
        member_rest_fractions: input.member_rest_fractions.to_vec(),
        member_towns: input.member_towns,
        halls: input
            .halls
            .into_iter()
            .map(|h| ClanEconHallCandidate {
                hall_id: h.hall_id,
                owner_id: h.owner_id,
                town: h.town,
                grade: h.grade,
                minimum_bid: h.minimum_bid,
                upgrade_hp: h.upgrade_hp,
                upgrade_mp: h.upgrade_mp,
                maintenance: h.maintenance,
            })
            .collect(),
    };
    let out = clan_party_rules::clan_econ_evaluate_halls(&core_in);
    JsClanEconHallsOutput {
        preferred_hall_id: out.preferred_hall_id,
        chosen_hall_id: out.chosen_hall_id,
        halls: out
            .halls
            .into_iter()
            .map(|h| JsClanEconEvaluatedHall {
                hall_id: h.hall_id,
                value_hours: h.value_hours,
                maintenance: h.maintenance,
                price: h.price,
            })
            .collect(),
    }
}

#[napi(object)]
pub struct JsClanEconWishRow {
    pub key: String,
    pub kind: String,
    pub target_id: f64,
    pub member_id: f64,
    pub fundable: bool,
    pub funded: bool,
    pub price: f64,
    pub value_hours: f64,
}

fn map_wish_rows(queue: Vec<JsClanEconWishRow>) -> Vec<ClanEconWishRow> {
    queue
        .into_iter()
        .map(|w| ClanEconWishRow {
            key: w.key,
            kind: w.kind,
            target_id: w.target_id,
            member_id: w.member_id,
            fundable: w.fundable,
            funded: w.funded,
            price: w.price,
            value_hours: w.value_hours,
        })
        .collect()
}

#[napi]
pub fn bot_pop_clan_econ_budget_for(
    queue: Vec<JsClanEconWishRow>,
    wallet: f64,
    reserve: f64,
    kind: String,
    id: Option<f64>,
    member_id: Option<f64>,
) -> f64 {
    let rows = map_wish_rows(queue);
    clan_party_rules::clan_econ_budget_for(&rows, wallet, reserve, &kind, id, member_id)
}

#[napi]
pub fn bot_pop_clan_econ_hall_bid(
    queue: Vec<JsClanEconWishRow>,
    wallet: f64,
    reserve: f64,
    money_price: f64,
    hall_id: f64,
    hall_key: String,
    maintenance: f64,
) -> f64 {
    let rows = map_wish_rows(queue);
    clan_party_rules::clan_econ_hall_bid(
        &rows,
        wallet,
        reserve,
        money_price,
        hall_id,
        &hall_key,
        maintenance,
    )
}

// ============================================================================
// 2. ClanLeaderPartyClaim
// ============================================================================

#[napi(object)]
pub struct JsLeaderClaimMemberIn {
    pub character_id: f64,
    pub exists: bool,
    pub phase: String,
    pub party_id: Option<String>,
    pub next_resolve_at: Option<f64>,
    pub const_group_id: Option<String>,
    pub const_active: bool,
    pub const_has_saved: bool,
    pub has_const_session: bool,
    pub takeover_party_id: Option<String>,
    pub takeover_player_id: f64,
}

#[napi(object)]
pub struct JsLeaderClaimPlanInput {
    pub character_id: f64,
    pub timestamp: f64,
    pub has_party: bool,
    pub party_id: String,
    pub party_status: String,
    pub party_leader_id: f64,
    pub party_takeover_player_id: f64,
    pub fixed_roster: bool,
    pub party_min_size: f64,
    pub expected_members: Option<Float64Array>,
    pub members: Vec<JsLeaderClaimMemberIn>,
}

#[napi(object)]
pub struct JsLeaderClaimMemberPlanOut {
    pub character_id: f64,
    pub active: bool,
    pub released: bool,
    pub phase: String,
    pub force_hunting_activity: bool,
    pub const_action: String,
    pub clear_party_id: bool,
    pub next_resolve_at: Option<f64>,
}

#[napi(object)]
pub struct JsLeaderClaimPlanOutput {
    pub ok: bool,
    pub reason: Option<String>,
    pub dissolve: bool,
    pub leader_id: f64,
    pub retained_ids: Vec<f64>,
    pub member_plans: Vec<JsLeaderClaimMemberPlanOut>,
}

#[napi]
pub fn bot_pop_leader_claim_plan(input: JsLeaderClaimPlanInput) -> JsLeaderClaimPlanOutput {
    let core_in = LeaderClaimPlanInput {
        character_id: input.character_id,
        timestamp: input.timestamp,
        has_party: input.has_party,
        party_id: input.party_id,
        party_status: input.party_status,
        party_leader_id: input.party_leader_id,
        party_takeover_player_id: input.party_takeover_player_id,
        fixed_roster: input.fixed_roster,
        party_min_size: input.party_min_size,
        expected_members: input.expected_members.map(|a| a.to_vec()),
        members: input
            .members
            .into_iter()
            .map(|m| LeaderClaimMemberIn {
                character_id: m.character_id,
                exists: m.exists,
                phase: m.phase,
                party_id: m.party_id,
                next_resolve_at: m.next_resolve_at,
                const_group_id: m.const_group_id,
                const_active: m.const_active,
                const_has_saved: m.const_has_saved,
                has_const_session: m.has_const_session,
                takeover_party_id: m.takeover_party_id,
                takeover_player_id: m.takeover_player_id,
            })
            .collect(),
    };
    let out = clan_party_rules::leader_claim_plan(&core_in);
    JsLeaderClaimPlanOutput {
        ok: out.ok,
        reason: out.reason,
        dissolve: out.dissolve,
        leader_id: out.leader_id,
        retained_ids: out.retained_ids,
        member_plans: out
            .member_plans
            .into_iter()
            .map(|m| JsLeaderClaimMemberPlanOut {
                character_id: m.character_id,
                active: m.active,
                released: m.released,
                phase: m.phase,
                force_hunting_activity: m.force_hunting_activity,
                const_action: m.const_action,
                clear_party_id: m.clear_party_id,
                next_resolve_at: m.next_resolve_at,
            })
            .collect(),
    }
}

// ============================================================================
// 3. ClanEquipmentPartyPolicy
// ============================================================================

#[napi(object)]
pub struct JsEqPartySpotBackoff {
    pub spot_id: String,
    pub deaths: f64,
    pub attempts: f64,
}

#[napi(object)]
pub struct JsEqPartyHuntBackoff {
    pub spot_id: String,
    pub until_step: f64,
    pub started_at: f64,
}

#[napi(object)]
pub struct JsEqPartyMemberIn {
    pub level: f64,
    pub step_count: f64,
    pub hunt_backoffs: Vec<JsEqPartyHuntBackoff>,
}

fn map_eq_spot_backoffs(rows: Vec<JsEqPartySpotBackoff>) -> Vec<EqPartySpotBackoff> {
    rows.into_iter()
        .map(|b| EqPartySpotBackoff {
            spot_id: b.spot_id,
            deaths: b.deaths,
            attempts: b.attempts,
        })
        .collect()
}

fn map_eq_hunt_backoffs(rows: Vec<JsEqPartyHuntBackoff>) -> Vec<EqPartyHuntBackoff> {
    rows.into_iter()
        .map(|b| EqPartyHuntBackoff {
            spot_id: b.spot_id,
            until_step: b.until_step,
            started_at: b.started_at,
        })
        .collect()
}

fn map_eq_member(m: JsEqPartyMemberIn) -> EqPartyMemberIn {
    EqPartyMemberIn {
        level: m.level,
        step_count: m.step_count,
        hunt_backoffs: map_eq_hunt_backoffs(m.hunt_backoffs),
    }
}

#[napi]
pub fn bot_pop_clan_eq_pty_abandoned_raid(
    party_spot_id: String,
    obj_spot_id: String,
    is_raid: bool,
    spot_backoffs: Vec<JsEqPartySpotBackoff>,
    raw_hp: f64,
    raw_max_hp: f64,
) -> bool {
    let backoffs = map_eq_spot_backoffs(spot_backoffs);
    clan_party_rules::clan_eq_pty_abandoned_raid(
        &party_spot_id,
        &obj_spot_id,
        is_raid,
        &backoffs,
        raw_hp,
        raw_max_hp,
    )
}

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_pop_clan_eq_pty_allowed(
    member: JsEqPartyMemberIn,
    obj_spot_id: String,
    obj_clan_op: Option<String>,
    obj_clan_id: f64,
    is_raid: bool,
    source_level: f64,
    grand_boss_max_level: f64,
    max_target_level_gap: f64,
) -> bool {
    let m = map_eq_member(member);
    clan_party_rules::clan_eq_pty_allowed(
        &m,
        &obj_spot_id,
        obj_clan_op.as_deref(),
        obj_clan_id,
        is_raid,
        source_level,
        grand_boss_max_level,
        max_target_level_gap,
    )
}

#[napi(object)]
pub struct JsEqPartyNeedsReviewInput {
    pub raid_failed: bool,
    pub raid_active_or_prep: bool,
    pub party_spot_id: String,
    pub obj_spot_id: String,
    pub obj_clan_op: Option<String>,
    pub obj_clan_id: f64,
    pub is_raid: bool,
    pub source_level: f64,
    pub grand_boss_max_level: f64,
    pub max_target_level_gap: f64,
    pub spot_backoffs: Vec<JsEqPartySpotBackoff>,
    pub hp: f64,
    pub max_hp: f64,
    pub members: Vec<JsEqPartyMemberIn>,
}

#[napi]
pub fn bot_pop_clan_eq_pty_needs_review(input: JsEqPartyNeedsReviewInput) -> bool {
    let core_in = EqPartyNeedsReviewInput {
        raid_failed: input.raid_failed,
        raid_active_or_prep: input.raid_active_or_prep,
        party_spot_id: input.party_spot_id,
        obj_spot_id: input.obj_spot_id,
        obj_clan_op: input.obj_clan_op,
        obj_clan_id: input.obj_clan_id,
        is_raid: input.is_raid,
        source_level: input.source_level,
        grand_boss_max_level: input.grand_boss_max_level,
        max_target_level_gap: input.max_target_level_gap,
        spot_backoffs: map_eq_spot_backoffs(input.spot_backoffs),
        hp: input.hp,
        max_hp: input.max_hp,
        members: input.members.into_iter().map(map_eq_member).collect(),
    };
    clan_party_rules::clan_eq_pty_needs_review(&core_in)
}

#[napi(object)]
pub struct JsEqPartyRecordOutcomePrepInput {
    pub obj_clan_op: Option<String>,
    pub obj_clan_id: f64,
    pub is_raid: bool,
    pub fights: f64,
    pub after_deaths: f64,
    pub before_deaths: f64,
    pub spot_id: String,
    pub step_count: f64,
    pub entered_at: f64,
    pub hunt_backoffs: Vec<JsEqPartyHuntBackoff>,
}

#[napi(object)]
pub struct JsEqPartyRecordOutcomePrepOutput {
    pub should_record: bool,
    pub deaths: f64,
    pub reset_previous_risk: bool,
}

#[napi]
pub fn bot_pop_clan_eq_pty_record_outcome_prep(
    input: JsEqPartyRecordOutcomePrepInput,
) -> JsEqPartyRecordOutcomePrepOutput {
    let core_in = EqPartyRecordOutcomePrepInput {
        obj_clan_op: input.obj_clan_op,
        obj_clan_id: input.obj_clan_id,
        is_raid: input.is_raid,
        fights: input.fights,
        after_deaths: input.after_deaths,
        before_deaths: input.before_deaths,
        spot_id: input.spot_id,
        step_count: input.step_count,
        entered_at: input.entered_at,
        hunt_backoffs: map_eq_hunt_backoffs(input.hunt_backoffs),
    };
    let out = clan_party_rules::clan_eq_pty_record_outcome_prep(&core_in);
    JsEqPartyRecordOutcomePrepOutput {
        should_record: out.should_record,
        deaths: out.deaths,
        reset_previous_risk: out.reset_previous_risk,
    }
}

// ============================================================================
// 4. PopulationIntakePolicy
// ============================================================================

#[napi(object)]
pub struct JsIntakeClassWeight {
    pub class_id: u32,
    pub weight: f64,
}

#[napi]
pub fn bot_pop_intake_parse_mix(text: String) -> Result<Vec<JsIntakeClassWeight>> {
    let out = clan_party_rules::intake_parse_mix(&text).map_err(Error::from_reason)?;
    Ok(out
        .into_iter()
        .map(|w| JsIntakeClassWeight {
            class_id: w.class_id,
            weight: w.weight,
        })
        .collect())
}

#[napi]
pub fn bot_pop_intake_race_shares(weights: Vec<JsIntakeClassWeight>) -> Vec<f64> {
    let core_weights: Vec<IntakeClassWeight> = weights
        .into_iter()
        .map(|w| IntakeClassWeight {
            class_id: w.class_id,
            weight: w.weight,
        })
        .collect();
    clan_party_rules::intake_race_shares(&core_weights).to_vec()
}

#[napi]
pub fn bot_pop_intake_pick_class(
    pool_class_ids: Uint32Array,
    pool_class_counts: Float64Array,
    seed: String,
    class_total: f64,
    weights: Vec<JsIntakeClassWeight>,
) -> Result<u32> {
    let core_weights: Vec<IntakeClassWeight> = weights
        .into_iter()
        .map(|w| IntakeClassWeight {
            class_id: w.class_id,
            weight: w.weight,
        })
        .collect();
    clan_party_rules::intake_pick_class(
        pool_class_ids.as_ref(),
        pool_class_counts.as_ref(),
        &seed,
        class_total,
        &core_weights,
    )
    .map_err(Error::from_reason)
}

// ============================================================================
// 5. PersonaPartyPolicy
// ============================================================================

#[napi]
pub fn bot_pop_persona_pty_base_score(
    drive: String,
    sociability: f64,
    commitment: f64,
    empathy: f64,
) -> f64 {
    clan_party_rules::persona_pty_base_score(&drive, sociability, commitment, empathy)
}

#[napi(object)]
pub struct JsPersonaBackgroundIntentInput {
    pub drive: String,
    pub sociability: f64,
    pub commitment: f64,
    pub empathy: f64,
    pub goal_required: bool,
    pub seeks_party: bool,
    pub seeks_progress: bool,
    pub progress_reason: String,
    pub established_bond: bool,
    pub char_id_part: Option<String>,
    pub seed_part: Option<String>,
}

#[napi(object)]
pub struct JsPersonaBackgroundIntentOutput {
    pub accept: bool,
    pub reason: String,
    pub score: f64,
}

#[napi]
pub fn bot_pop_persona_pty_background_intent(
    input: JsPersonaBackgroundIntentInput,
) -> JsPersonaBackgroundIntentOutput {
    let out = clan_party_rules::persona_pty_background_intent(&PersonaBackgroundIntentInput {
        drive: input.drive,
        sociability: input.sociability,
        commitment: input.commitment,
        empathy: input.empathy,
        goal_required: input.goal_required,
        seeks_party: input.seeks_party,
        seeks_progress: input.seeks_progress,
        progress_reason: input.progress_reason,
        established_bond: input.established_bond,
        char_id_part: input.char_id_part,
        seed_part: input.seed_part,
    });
    JsPersonaBackgroundIntentOutput {
        accept: out.accept,
        reason: out.reason,
        score: out.score,
    }
}

#[napi(object)]
pub struct JsPersonaPreferenceInput {
    pub sociability: f64,
    pub commitment: f64,
    pub caution: f64,
    pub ambition: f64,
    pub empathy: f64,
    pub familiarity: f64,
    pub tank_count: f64,
    pub healer_count: f64,
    pub buffer_count: f64,
}

#[napi(object)]
pub struct JsPersonaPreferenceOutput {
    pub score: f64,
    pub reasons: Vec<String>,
}

#[napi]
pub fn bot_pop_persona_pty_preference(
    input: JsPersonaPreferenceInput,
) -> JsPersonaPreferenceOutput {
    let out = clan_party_rules::persona_pty_preference(&PersonaPreferenceInput {
        sociability: input.sociability,
        commitment: input.commitment,
        caution: input.caution,
        ambition: input.ambition,
        empathy: input.empathy,
        familiarity: input.familiarity,
        tank_count: input.tank_count,
        healer_count: input.healer_count,
        buffer_count: input.buffer_count,
    });
    JsPersonaPreferenceOutput {
        score: out.score,
        reasons: out.reasons,
    }
}

// ============================================================================
// 6. PartyHuntingTarget
// ============================================================================

#[allow(clippy::too_many_arguments)]
#[napi]
pub fn bot_pop_hunt_tgt_pick_spawn(
    seed_key: String,
    leader_level: f64,
    min_level_gap: f64,
    max_level_advantage: f64,
    planned: f64,
    self_ids: Float64Array,
    levels: Float64Array,
    counts: Float64Array,
) -> f64 {
    clan_party_rules::hunt_tgt_pick_spawn(
        &seed_key,
        leader_level,
        min_level_gap,
        max_level_advantage,
        planned,
        self_ids.as_ref(),
        levels.as_ref(),
        counts.as_ref(),
    )
}
