//! Thin Node-API bindings for `l2-clan-core` (rules, social reputation, wars,
//! simulation, goals, equipment, raid failure, and contributions).

use l2_clan_core::{
    contribution, equipment, goal, raid_failure, rules, simulation, social, war,
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// Rules
// ---------------------------------------------------------------------------

#[napi]
pub fn clan_member_limit(level: f64) -> u32 {
    rules::member_limit(level)
}

#[napi(object)]
pub struct JsClanNameValidation {
    pub ok: bool,
    pub name: Option<String>,
    pub code: Option<String>,
}

#[napi]
pub fn clan_validate_name(name: String) -> JsClanNameValidation {
    match rules::validate_clan_name(&name) {
        Ok(valid) => JsClanNameValidation {
            ok: true,
            name: Some(valid),
            code: None,
        },
        Err(code) => JsClanNameValidation {
            ok: false,
            name: None,
            code: Some(code.to_string()),
        },
    }
}

// ---------------------------------------------------------------------------
// Social Reputation & Discipline
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsClanEvidence {
    pub episode: String,
    pub source_clan_id: f64,
    pub target_clan_id: f64,
    pub responsibility: String,
    pub significant: bool,
    pub war_revision: Option<f64>,
}

#[napi]
pub fn clan_social_validate_evidence(
    episode: String,
    source_clan_id: f64,
    target_clan_id: f64,
    responsibility: String,
    significant: bool,
    war_revision: Option<f64>,
) -> Result<JsClanEvidence> {
    let ev = social::validate_evidence(
        &episode,
        source_clan_id,
        target_clan_id,
        &responsibility,
        significant,
        war_revision,
    )
    .map_err(Error::from_reason)?;
    Ok(JsClanEvidence {
        episode: ev.episode,
        source_clan_id: ev.source_clan_id,
        target_clan_id: ev.target_clan_id,
        responsibility: ev.responsibility,
        significant: ev.significant,
        war_revision: ev.war_revision,
    })
}

#[napi(object)]
pub struct JsDisciplineInput {
    pub stage: Option<String>,
    pub score: Option<f64>,
    pub at: Option<f64>,
    pub stage_at: Option<f64>,
    pub last_offense_at: Option<f64>,
    pub warning_at: Option<f64>,
    pub probation_at: Option<f64>,
    pub reason: Option<String>,
}

#[napi(object)]
pub struct JsDisciplineState {
    pub stage: String,
    pub score: f64,
    pub at: f64,
    pub stage_at: f64,
    pub last_offense_at: f64,
    pub warning_at: Option<f64>,
    pub probation_at: Option<f64>,
    pub reason: Option<String>,
}

fn decode_discipline(inp: &JsDisciplineInput, default_at: f64) -> social::DisciplineState {
    social::DisciplineState {
        stage: inp.stage.clone().unwrap_or_else(|| "clear".to_string()),
        score: inp.score.unwrap_or(0.0),
        at: inp.at.unwrap_or(default_at),
        stage_at: inp.stage_at.unwrap_or(default_at),
        last_offense_at: inp.last_offense_at.unwrap_or(0.0),
        warning_at: inp.warning_at,
        probation_at: inp.probation_at,
        reason: inp.reason.clone(),
    }
}

fn encode_discipline(d: social::DisciplineState) -> JsDisciplineState {
    JsDisciplineState {
        stage: d.stage,
        score: d.score,
        at: d.at,
        stage_at: d.stage_at,
        last_offense_at: d.last_offense_at,
        warning_at: d.warning_at,
        probation_at: d.probation_at,
        reason: d.reason,
    }
}

#[napi(object)]
pub struct JsSocialBudget {
    pub at: f64,
    pub help: f64,
    pub harm: f64,
}

#[napi(object)]
pub struct JsSocialReason {
    #[napi(js_name = "type")]
    pub event_type: String,
    pub at: f64,
    pub subject: Option<f64>,
    pub witness: Option<f64>,
    pub responsibility: String,
    pub castle_id: Option<f64>,
    pub subject_clan_id: Option<f64>,
}

#[napi(object)]
pub struct JsSocialReasonInput {
    #[napi(js_name = "type")]
    pub event_type: Option<String>,
    pub at: Option<f64>,
    pub subject: Option<f64>,
    pub witness: Option<f64>,
    pub responsibility: Option<String>,
    pub castle_id: Option<f64>,
    pub subject_clan_id: Option<f64>,
}

#[napi(object)]
pub struct JsEvidenceEntryInput {
    pub episode: Option<String>,
    pub category: Option<String>,
    pub subject: Option<f64>,
    pub subject_clan_id: Option<f64>,
    pub witness: Option<f64>,
    pub at: Option<f64>,
    pub severity: Option<f64>,
    pub weight: Option<f64>,
}

#[napi(object)]
pub struct JsEvidenceEntry {
    pub episode: String,
    pub category: String,
    pub subject: Option<f64>,
    pub subject_clan_id: f64,
    pub witness: Option<f64>,
    pub at: f64,
    pub severity: f64,
    pub weight: f64,
}

fn decode_evidence_entry(e: &JsEvidenceEntryInput) -> social::EvidenceEntry {
    social::EvidenceEntry {
        episode: e.episode.clone().unwrap_or_default(),
        category: e.category.clone().unwrap_or_default(),
        subject: e.subject,
        subject_clan_id: e.subject_clan_id.unwrap_or(0.0),
        witness: e.witness,
        at: e.at.unwrap_or(0.0),
        severity: e.severity.unwrap_or(0.0),
        weight: e.weight.unwrap_or(0.0),
    }
}

#[napi(object)]
pub struct JsSocialRelation {
    pub kind: String,
    pub target_id: f64,
    pub at: f64,
    pub trust: f64,
    pub hostility: f64,
    pub fear: f64,
    pub familiarity: f64,
    pub half_life: f64,
    pub stance: Option<String>,
    pub reasons: Option<Vec<JsSocialReason>>,
    pub evidence: Option<Vec<JsEvidenceEntry>>,
    pub budget: Option<JsSocialBudget>,
    pub discipline: Option<JsDisciplineState>,
}

#[napi(object)]
pub struct JsSocialRelationInput {
    pub kind: Option<String>,
    pub target_id: Option<f64>,
    pub at: Option<f64>,
    pub trust: Option<f64>,
    pub hostility: Option<f64>,
    pub fear: Option<f64>,
    pub familiarity: Option<f64>,
    pub half_life: Option<f64>,
    pub stance: Option<String>,
    pub reasons: Option<Vec<JsSocialReasonInput>>,
    pub evidence: Option<Vec<JsEvidenceEntryInput>>,
    pub budget: Option<JsSocialBudget>,
    pub discipline: Option<JsDisciplineInput>,
}

#[napi(object)]
pub struct JsRecentEntry {
    pub key: String,
    pub at: f64,
}

#[napi(object)]
pub struct JsSocialSnapshot {
    pub version: u32,
    pub clan_id: f64,
    pub revision: f64,
    pub replay_floor: f64,
    pub relations: Vec<JsSocialRelation>,
    pub recent: Vec<JsRecentEntry>,
}

#[napi(object)]
pub struct JsSocialSnapshotInput {
    pub version: Option<u32>,
    pub clan_id: f64,
    pub revision: Option<f64>,
    pub replay_floor: Option<f64>,
    pub relations: Option<Vec<JsSocialRelationInput>>,
    pub recent: Option<Vec<JsRecentEntry>>,
}

#[napi(object)]
pub struct JsSocialEventInput {
    pub key: String,
    pub kind: String,
    #[napi(js_name = "type")]
    pub event_type: String,
    pub source_id: f64,
    pub target_id: f64,
    pub at: f64,
    pub clan: JsClanEvidence,
}

#[napi(object)]
pub struct JsLeaderTraitsInput {
    pub empathy: Option<f64>,
    pub assertiveness: Option<f64>,
}

#[napi(object)]
pub struct JsApplyContextInput {
    pub authorised_war: Option<bool>,
    pub current_target_clan_id: Option<f64>,
    pub target_leader_id: Option<f64>,
    pub leader_traits: Option<JsLeaderTraitsInput>,
}

fn decode_relation(r: &JsSocialRelationInput) -> social::SocialRelation {
    let r_at = r.at.unwrap_or(0.0);
    social::SocialRelation {
        kind: r.kind.clone().unwrap_or_default(),
        target_id: r.target_id.unwrap_or(0.0),
        at: r_at,
        trust: r.trust.unwrap_or(0.0),
        hostility: r.hostility.unwrap_or(0.0),
        fear: r.fear.unwrap_or(0.0),
        familiarity: r.familiarity.unwrap_or(0.0),
        half_life: r.half_life.unwrap_or(0.0),
        stance: r.stance.clone(),
        reasons: r.reasons.as_ref().map(|vec| {
            vec.iter()
                .map(|x| social::SocialReason {
                    event_type: x.event_type.clone().unwrap_or_default(),
                    at: x.at.unwrap_or(0.0),
                    subject: x.subject,
                    witness: x.witness,
                    responsibility: x.responsibility.clone().unwrap_or_default(),
                    castle_id: x.castle_id,
                    subject_clan_id: x.subject_clan_id,
                })
                .collect()
        }),
        evidence: r
            .evidence
            .as_ref()
            .map(|vec| vec.iter().map(decode_evidence_entry).collect()),
        budget: r.budget.as_ref().map(|b| social::SocialBudget {
            at: b.at,
            help: b.help,
            harm: b.harm,
        }),
        discipline: r.discipline.as_ref().map(|d| decode_discipline(d, r_at)),
    }
}

fn encode_relation(r: social::SocialRelation) -> JsSocialRelation {
    JsSocialRelation {
        kind: r.kind,
        target_id: r.target_id,
        at: r.at,
        trust: r.trust,
        hostility: r.hostility,
        fear: r.fear,
        familiarity: r.familiarity,
        half_life: r.half_life,
        stance: r.stance,
        reasons: r.reasons.map(|vec| {
            vec.into_iter()
                .map(|x| JsSocialReason {
                    event_type: x.event_type,
                    at: x.at,
                    subject: x.subject,
                    witness: x.witness,
                    responsibility: x.responsibility,
                    castle_id: x.castle_id,
                    subject_clan_id: x.subject_clan_id,
                })
                .collect()
        }),
        evidence: r.evidence.map(|vec| {
            vec.into_iter()
                .map(|e| JsEvidenceEntry {
                    episode: e.episode,
                    category: e.category,
                    subject: e.subject,
                    subject_clan_id: e.subject_clan_id,
                    witness: e.witness,
                    at: e.at,
                    severity: e.severity,
                    weight: e.weight,
                })
                .collect()
        }),
        budget: r.budget.map(|b| JsSocialBudget {
            at: b.at,
            help: b.help,
            harm: b.harm,
        }),
        discipline: r.discipline.map(encode_discipline),
    }
}

fn decode_snapshot(s: &JsSocialSnapshotInput) -> social::SocialSnapshot {
    social::SocialSnapshot {
        version: s.version.unwrap_or(1),
        clan_id: s.clan_id,
        revision: s.revision.unwrap_or(0.0),
        replay_floor: s.replay_floor.unwrap_or(-1.0),
        relations: s
            .relations
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(decode_relation)
            .collect(),
        recent: s
            .recent
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|r| social::RecentEntry {
                key: r.key.clone(),
                at: r.at,
            })
            .collect(),
    }
}

fn encode_snapshot(s: social::SocialSnapshot) -> JsSocialSnapshot {
    JsSocialSnapshot {
        version: s.version,
        clan_id: s.clan_id,
        revision: s.revision,
        replay_floor: s.replay_floor,
        relations: s.relations.into_iter().map(encode_relation).collect(),
        recent: s
            .recent
            .into_iter()
            .map(|r| JsRecentEntry {
                key: r.key,
                at: r.at,
            })
            .collect(),
    }
}

#[napi(object)]
pub struct JsDecayedRelationFields {
    pub trust: f64,
    pub hostility: f64,
    pub fear: f64,
    pub familiarity: f64,
    pub discipline: Option<JsDisciplineState>,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn clan_social_decay_relation(
    row_at: f64,
    row_half_life: f64,
    row_trust: f64,
    row_hostility: f64,
    row_fear: f64,
    row_familiarity: f64,
    discipline: Option<JsDisciplineInput>,
    at: f64,
) -> JsDecayedRelationFields {
    let (t, h, f, fam) = social::decay_scalars(
        row_at,
        row_half_life,
        row_trust,
        row_hostility,
        row_fear,
        row_familiarity,
        at,
    );
    let discipline = discipline.map(|d| {
        let prev = decode_discipline(&d, at);
        encode_discipline(social::advance_discipline(Some(&prev), 0.0, at, 0.5, 0.5))
    });
    JsDecayedRelationFields {
        trust: t,
        hostility: h,
        fear: f,
        familiarity: fam,
        discipline,
    }
}

#[napi]
pub fn clan_social_stance(
    row_at: f64,
    row_half_life: f64,
    row_trust: f64,
    row_hostility: f64,
    row_stance: Option<String>,
    at: f64,
) -> String {
    let (t, h, _, _) =
        social::decay_scalars(row_at, row_half_life, row_trust, row_hostility, 0.0, 0.0, at);
    social::stance_from_decayed(row_stance.as_deref(), t, h).to_string()
}

#[napi]
pub fn clan_social_discipline(
    previous: Option<JsDisciplineInput>,
    harm: f64,
    at: f64,
    leader: Option<JsLeaderTraitsInput>,
) -> JsDisciplineState {
    let prev = previous.as_ref().map(|d| decode_discipline(d, at));
    let emp = leader.as_ref().and_then(|l| l.empathy).unwrap_or(0.5);
    let ass = leader.as_ref().and_then(|l| l.assertiveness).unwrap_or(0.5);
    encode_discipline(social::advance_discipline(prev.as_ref(), harm, at, emp, ass))
}

#[napi]
pub fn clan_social_apply(
    snapshot: JsSocialSnapshotInput,
    event: JsSocialEventInput,
    at: f64,
    context: Option<JsApplyContextInput>,
) -> Result<Option<JsSocialSnapshot>> {
    let validated = social::validate_evidence(
        &event.clan.episode,
        event.clan.source_clan_id,
        event.clan.target_clan_id,
        &event.clan.responsibility,
        event.clan.significant,
        event.clan.war_revision,
    )
    .map_err(Error::from_reason)?;
    let snap = decode_snapshot(&snapshot);
    let ev = social::SocialEvent {
        key: event.key,
        kind: event.kind,
        event_type: event.event_type,
        source_id: event.source_id,
        target_id: event.target_id,
        at: event.at,
        clan: Some(validated),
    };
    let ctx = match context {
        Some(c) => social::ApplyContext {
            authorised_war: c.authorised_war.unwrap_or(false),
            current_target_clan_id: c.current_target_clan_id,
            target_leader_id: c.target_leader_id,
            leader_empathy: c
                .leader_traits
                .as_ref()
                .and_then(|t| t.empathy)
                .unwrap_or(0.5),
            leader_assertiveness: c
                .leader_traits
                .as_ref()
                .and_then(|t| t.assertiveness)
                .unwrap_or(0.5),
        },
        None => social::ApplyContext {
            leader_empathy: 0.5,
            leader_assertiveness: 0.5,
            ..Default::default()
        },
    };
    Ok(social::apply_event(&snap, &ev, at, &ctx).map(encode_snapshot))
}

#[napi]
pub fn clan_social_castle_assault(
    snapshot: JsSocialSnapshotInput,
    attacker: f64,
    owner: f64,
    castle_id: f64,
    starts_at: f64,
    at: f64,
) -> JsSocialSnapshot {
    let snap = decode_snapshot(&snapshot);
    encode_snapshot(social::apply_castle_assault(
        &snap, attacker, owner, castle_id, starts_at, at,
    ))
}

#[napi(object)]
pub struct JsFeelingTriplet {
    pub trust: Option<f64>,
    pub hostility: Option<f64>,
    pub fear: Option<f64>,
}

#[napi(object)]
pub struct JsBlendedFeelings {
    pub trust: f64,
    pub hostility: f64,
    pub fear: f64,
}

#[napi]
pub fn clan_social_blend_assess(
    personal: Option<JsFeelingTriplet>,
    individual: Option<JsFeelingTriplet>,
    collective: Option<JsFeelingTriplet>,
    impression: Option<JsFeelingTriplet>,
) -> JsBlendedFeelings {
    let pick = |opt: &Option<JsFeelingTriplet>| {
        opt.as_ref()
            .map(|f| {
                (
                    f.trust.unwrap_or(0.0),
                    f.hostility.unwrap_or(0.0),
                    f.fear.unwrap_or(0.0),
                )
            })
            .unwrap_or((0.0, 0.0, 0.0))
    };
    let (pt, ph, pf) = pick(&personal);
    let (it, ih, if_) = pick(&individual);
    let (ct, ch, cf) = pick(&collective);
    let (mt, mh, mf) = pick(&impression);
    let (trust, hostility, fear) =
        social::blend_assess_feelings(pt, ph, pf, it, ih, if_, ct, ch, cf, mt, mh, mf);
    JsBlendedFeelings {
        trust,
        hostility,
        fear,
    }
}

// ---------------------------------------------------------------------------
// War Policy
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsWarTraits {
    pub assertiveness: Option<f64>,
    pub commitment: Option<f64>,
    pub ambition: Option<f64>,
    pub caution: Option<f64>,
}

#[napi]
pub fn clan_war_threshold(traits: Option<JsWarTraits>, base: f64) -> f64 {
    let (c, a) = traits
        .as_ref()
        .map(|t| (t.caution, t.assertiveness))
        .unwrap_or((None, None));
    war::threshold(c, a, base)
}

#[napi(object)]
pub struct JsWarGrievance {
    pub hostility: f64,
    pub trust: f64,
    pub episodes: u32,
    pub last_harm_at: f64,
    pub threshold: f64,
    pub ready: bool,
}

#[napi(object)]
pub struct JsWarConfig {
    pub hostility_threshold: Option<f64>,
    pub min_harm_episodes: Option<f64>,
}

#[napi(object)]
pub struct JsGrievanceRowInput {
    pub at: Option<f64>,
    pub half_life: Option<f64>,
    pub trust: Option<f64>,
    pub hostility: Option<f64>,
    pub evidence: Option<Vec<JsEvidenceEntryInput>>,
}

#[napi]
pub fn clan_war_grievance(
    row: Option<JsGrievanceRowInput>,
    traits: Option<JsWarTraits>,
    at: f64,
    config: JsWarConfig,
) -> JsWarGrievance {
    let (c, a) = traits
        .as_ref()
        .map(|t| (t.caution, t.assertiveness))
        .unwrap_or((None, None));
    let (has_row, r_at, r_hl, r_t, r_h, evs) = match row {
        Some(r) => (
            true,
            r.at.unwrap_or(f64::NAN),
            r.half_life.unwrap_or(f64::NAN),
            r.trust.unwrap_or(f64::NAN),
            r.hostility.unwrap_or(f64::NAN),
            r.evidence
                .unwrap_or_default()
                .iter()
                .map(decode_evidence_entry)
                .collect::<Vec<_>>(),
        ),
        None => (false, 0.0, 0.0, 0.0, 0.0, Vec::new()),
    };
    let g = war::grievance(
        has_row,
        r_at,
        r_hl,
        r_t,
        r_h,
        0.0,
        0.0,
        &evs,
        c,
        a,
        at,
        config.hostility_threshold.unwrap_or(f64::NAN),
        config.min_harm_episodes.unwrap_or(f64::NAN),
    );
    JsWarGrievance {
        hostility: g.hostility,
        trust: g.trust,
        episodes: g.episodes,
        last_harm_at: g.last_harm_at,
        threshold: g.threshold,
        ready: g.ready,
    }
}

#[napi(object)]
pub struct JsWarAcceptsInput {
    pub traits: Option<JsWarTraits>,
    pub own_members: Option<f64>,
    pub enemy_members: Option<f64>,
    pub hostility: Option<f64>,
}

#[napi]
pub fn clan_war_accepts(input: JsWarAcceptsInput) -> bool {
    let t = input.traits.as_ref();
    war::accepts(
        t.and_then(|x| x.assertiveness),
        t.and_then(|x| x.commitment),
        t.and_then(|x| x.ambition),
        t.and_then(|x| x.caution),
        input.own_members.unwrap_or(f64::NAN),
        input.enemy_members.unwrap_or(0.0),
        input.hostility.unwrap_or(0.0),
    )
}

#[napi(object)]
pub struct JsCeasefireEntry {
    pub clan_id: String,
    pub until: f64,
    pub withdrawn_at: Option<f64>,
    pub incoming_revision: Option<f64>,
}

#[napi(object)]
pub struct JsLegacyWithdrawDecision {
    pub accepted: Option<bool>,
    pub action: Option<String>,
    pub target_clan_id: Option<String>,
    pub at: Option<f64>,
}

fn decode_legacy_decision(d: Option<JsLegacyWithdrawDecision>) -> Option<war::LegacyWithdrawDecision> {
    d.map(|x| war::LegacyWithdrawDecision {
        accepted: x.accepted.unwrap_or(false),
        action: x.action.unwrap_or_default(),
        target_clan_id: x.target_clan_id.unwrap_or_default(),
        at: x.at.unwrap_or(0.0),
    })
}

#[napi]
pub fn clan_war_ceasefires(
    entries: Vec<JsCeasefireEntry>,
    legacy_ceasefire_until: Option<f64>,
    last_decision: Option<JsLegacyWithdrawDecision>,
    at: f64,
) -> Vec<JsCeasefireEntry> {
    let raw: Vec<war::CeasefireEntry> = entries
        .into_iter()
        .map(|e| war::CeasefireEntry {
            clan_id: e.clan_id,
            until: e.until,
            withdrawn_at: e.withdrawn_at,
            incoming_revision: e.incoming_revision,
        })
        .collect();
    let legacy = decode_legacy_decision(last_decision);
    war::active_ceasefires(&raw, legacy_ceasefire_until, legacy.as_ref(), at)
        .into_iter()
        .map(|e| JsCeasefireEntry {
            clan_id: e.clan_id,
            until: e.until,
            withdrawn_at: e.withdrawn_at,
            incoming_revision: e.incoming_revision,
        })
        .collect()
}

#[napi(object)]
pub struct JsIncomingWar {
    pub declared_at: Option<f64>,
    pub revision: Option<f64>,
}

#[napi]
pub fn clan_war_can_declare(
    entries: Vec<JsCeasefireEntry>,
    legacy_ceasefire_until: Option<f64>,
    last_decision: Option<JsLegacyWithdrawDecision>,
    enemy_clan_id: String,
    at: f64,
    incoming: Option<JsIncomingWar>,
) -> bool {
    let raw: Vec<war::CeasefireEntry> = entries
        .into_iter()
        .map(|e| war::CeasefireEntry {
            clan_id: e.clan_id,
            until: e.until,
            withdrawn_at: e.withdrawn_at,
            incoming_revision: e.incoming_revision,
        })
        .collect();
    let legacy = decode_legacy_decision(last_decision);
    let active = war::active_ceasefires(&raw, legacy_ceasefire_until, legacy.as_ref(), at);
    let (inc_decl, inc_rev) = match incoming {
        Some(inc) => (Some(inc.declared_at.unwrap_or(f64::NAN)), inc.revision),
        None => (None, None),
    };
    war::can_declare(&active, &enemy_clan_id, inc_decl, inc_rev)
}

#[napi(object)]
pub struct JsWarPressure {
    pub losses: Option<f64>,
    pub kills: Option<f64>,
    pub victims: Option<f64>,
}

#[napi(object)]
pub struct JsWarLossInput {
    pub pressure: Option<JsWarPressure>,
    pub traits: Option<JsWarTraits>,
    pub members: Option<f64>,
    pub ready_members: Option<f64>,
    pub mutual: Option<bool>,
}

#[napi]
pub fn clan_war_loss_response(input: JsWarLossInput) -> Option<String> {
    let p = input.pressure.as_ref();
    let t = input.traits.as_ref();
    war::loss_response(
        p.and_then(|x| x.losses).unwrap_or(0.0),
        p.and_then(|x| x.kills).unwrap_or(0.0),
        p.and_then(|x| x.victims).unwrap_or(0.0),
        t.and_then(|x| x.assertiveness),
        t.and_then(|x| x.commitment),
        t.and_then(|x| x.ambition),
        t.and_then(|x| x.caution),
        input.members.unwrap_or(f64::NAN),
        input.ready_members.unwrap_or(f64::NAN),
        input.mutual.unwrap_or(false),
    )
    .map(str::to_string)
}

#[napi]
pub fn clan_war_operation_outcome(
    mutual: bool,
    clan_id: f64,
    member_present: Vec<bool>,
    member_clan_ids: Float64Array,
    member_hps: Float64Array,
    expires_at: f64,
    at: f64,
) -> Result<Option<String>> {
    let len = member_present.len();
    if member_clan_ids.len() != len || member_hps.len() != len {
        return Err(Error::from_reason(
            "clan_war_operation_outcome array length mismatch",
        ));
    }
    Ok(war::operation_outcome(
        mutual,
        clan_id,
        &member_present,
        &member_clan_ids,
        &member_hps,
        expires_at,
        at,
    )
    .map(str::to_string))
}

#[napi]
pub fn clan_war_select_roster(
    roles: Uint8Array,
    levels: Float64Array,
    min: u32,
    max: u32,
) -> Result<Uint32Array> {
    if roles.len() != levels.len() {
        return Err(Error::from_reason(
            "clan_war_select_roster roles/levels length mismatch",
        ));
    }
    Ok(Uint32Array::new(war::select_roster(
        &roles,
        &levels,
        min as usize,
        max as usize,
    )))
}

// ---------------------------------------------------------------------------
// Simulation Policy
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsKeyCount {
    pub key: String,
    pub count: u32,
}

#[napi]
pub fn clan_sim_role_counts(roles: Vec<String>) -> Vec<JsKeyCount> {
    simulation::role_counts(&roles)
        .into_iter()
        .map(|(key, count)| JsKeyCount { key, count })
        .collect()
}

#[napi]
pub fn clan_sim_roster_needs(member_roles: Vec<String>, desired: Vec<String>) -> Vec<JsKeyCount> {
    simulation::roster_needs(&member_roles, &desired)
        .into_iter()
        .map(|(key, count)| JsKeyCount { key, count })
        .collect()
}

#[napi]
pub fn clan_sim_leader_score(assertiveness: f64, sociability: f64) -> f64 {
    simulation::leader_score(assertiveness, sociability)
}

#[napi(object)]
pub struct JsFounderThresholdRow {
    pub drive: String,
    pub minimum: Option<f64>,
}

#[napi]
pub fn clan_sim_founder_thresholds(
    drives: Vec<String>,
    assertiveness: Float64Array,
    sociability: Float64Array,
    share: f64,
) -> Result<Vec<JsFounderThresholdRow>> {
    let n = drives.len();
    if assertiveness.len() != n || sociability.len() != n {
        return Err(Error::from_reason(
            "clan_sim_founder_thresholds array length mismatch",
        ));
    }
    let personas: Vec<(String, f64, f64)> = drives
        .into_iter()
        .enumerate()
        .map(|(i, d)| (d, assertiveness[i], sociability[i]))
        .collect();
    Ok(simulation::founder_thresholds(&personas, share)
        .into_iter()
        .map(|(drive, minimum)| JsFounderThresholdRow { drive, minimum })
        .collect())
}

#[napi(object)]
pub struct JsFounderEligibilityResult {
    pub ok: bool,
    pub reasons: Vec<String>,
    pub score: f64,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn clan_sim_founder_eligibility(
    is_static_service: bool,
    level: f64,
    clan_id: f64,
    has_first_profession: bool,
    assertiveness: f64,
    sociability: f64,
    threshold_minimum: Option<f64>,
    party_history_runs: f64,
    quorum_count: f64,
    founder_min_level: f64,
    founder_min_party_history: f64,
    founder_quorum: f64,
) -> JsFounderEligibilityResult {
    let res = simulation::founder_eligibility(
        is_static_service,
        level,
        clan_id,
        has_first_profession,
        assertiveness,
        sociability,
        threshold_minimum,
        party_history_runs,
        quorum_count,
        founder_min_level,
        founder_min_party_history,
        founder_quorum,
    );
    JsFounderEligibilityResult {
        ok: res.ok,
        reasons: res.reasons.into_iter().map(str::to_string).collect(),
        score: res.score,
    }
}

#[napi]
pub fn clan_sim_social_affinity(
    explicit_affinity: Option<f64>,
    triples_flat: Float64Array,
) -> Result<f64> {
    if triples_flat.len() % 3 != 0 {
        return Err(Error::from_reason(
            "clan_sim_social_affinity triples_flat length must be divisible by 3",
        ));
    }
    let triples: Vec<(f64, f64, f64)> = triples_flat
        .chunks_exact(3)
        .map(|c| (c[0], c[1], c[2]))
        .collect();
    Ok(simulation::social_affinity(explicit_affinity, &triples))
}

#[napi(object)]
pub struct JsClanSuitabilityResult {
    pub ok: bool,
    pub score: f64,
    pub role_need: bool,
    pub growth_need: bool,
    pub target_member_count: f64,
    pub member_gap: f64,
    pub reason_codes: Vec<String>,
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn clan_sim_suitability(
    clan_level: f64,
    member_count: f64,
    role_need_from_roster: bool,
    role_need_override: Option<bool>,
    target_member_count_override: Option<f64>,
    growth_need_override: Option<bool>,
    party_history_runs: f64,
    affinity_score: f64,
    commitment: f64,
    role_weight: f64,
    contextual_allowed: bool,
    threshold: f64,
) -> JsClanSuitabilityResult {
    let res = simulation::clan_suitability(
        clan_level,
        member_count,
        role_need_from_roster,
        role_need_override,
        target_member_count_override,
        growth_need_override,
        party_history_runs,
        affinity_score,
        commitment,
        role_weight,
        contextual_allowed,
        threshold,
    );
    JsClanSuitabilityResult {
        ok: res.ok,
        score: res.score,
        role_need: res.role_need,
        growth_need: res.growth_need,
        target_member_count: res.target_member_count,
        member_gap: res.member_gap,
        reason_codes: res.reason_codes.into_iter().map(str::to_string).collect(),
    }
}

#[napi]
pub fn clan_sim_max_bot_members(population: f64, share: f64) -> f64 {
    simulation::max_bot_members(population, share)
}

#[napi(object)]
pub struct JsCanReserveResult {
    pub ok: bool,
    pub limit: f64,
    pub current_members: f64,
    pub requested: f64,
    pub next_members: f64,
    pub reason: Option<String>,
}

#[napi]
pub fn clan_sim_can_reserve(
    population: f64,
    current_members: f64,
    requested: f64,
    share: f64,
) -> JsCanReserveResult {
    let r = simulation::can_reserve(population, current_members, requested, share);
    JsCanReserveResult {
        ok: r.ok,
        limit: r.limit,
        current_members: r.current_members,
        requested: r.requested,
        next_members: r.next_members,
        reason: r.reason.map(str::to_string),
    }
}

// ---------------------------------------------------------------------------
// Goal Policy
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsOperationMemberInput {
    pub id: f64,
    pub role: String,
    pub level: f64,
    pub available: bool,
}

#[napi]
pub fn clan_goal_operation_members(
    members: Vec<JsOperationMemberInput>,
    limit: f64,
    default_limit: f64,
) -> Vec<f64> {
    let inputs: Vec<goal::OperationMemberInput> = members
        .into_iter()
        .map(|m| goal::OperationMemberInput {
            id: m.id,
            role: m.role,
            level: m.level,
            available: m.available,
        })
        .collect();
    goal::operation_members(&inputs, limit, default_limit)
}

#[napi]
pub fn clan_goal_has_ready_roles(members: Vec<JsOperationMemberInput>, min_members: u32) -> bool {
    let inputs: Vec<goal::OperationMemberInput> = members
        .into_iter()
        .map(|m| goal::OperationMemberInput {
            id: m.id,
            role: m.role,
            level: m.level,
            available: m.available,
        })
        .collect();
    goal::has_ready_roles(&inputs, min_members as usize)
}

#[napi]
pub fn clan_goal_operation_level_threshold(source_level: f64, max_gap: f64) -> f64 {
    goal::operation_level_threshold(source_level, max_gap)
}

#[napi(object)]
pub struct JsPlanContextInput {
    pub progress: Option<f64>,
    pub required: Option<f64>,
    pub warehouse: Option<f64>,
    pub market_offer: Option<bool>,
    pub market_demand_fresh: Option<bool>,
    pub craft_ready: Option<bool>,
    pub party_ready: Option<bool>,
    pub leveling: Option<bool>,
    pub source_npc_id: Option<f64>,
    pub beneficiary_id: Option<f64>,
}

#[napi]
pub fn clan_goal_plan_candidates(
    goal_type: String,
    context: Option<JsPlanContextInput>,
    avoid_plans: Vec<String>,
) -> Vec<String> {
    let c = context.as_ref();
    goal::plan_candidates(
        &goal_type,
        c.and_then(|x| x.progress).unwrap_or(f64::NAN),
        c.and_then(|x| x.required).unwrap_or(f64::NAN),
        c.and_then(|x| x.warehouse).unwrap_or(f64::NAN),
        c.and_then(|x| x.market_offer).unwrap_or(false),
        c.and_then(|x| x.market_demand_fresh).unwrap_or(false),
        c.and_then(|x| x.craft_ready).unwrap_or(false),
        c.and_then(|x| x.party_ready).unwrap_or(false),
        c.and_then(|x| x.leveling).unwrap_or(false),
        &avoid_plans,
    )
    .into_iter()
    .map(str::to_string)
    .collect()
}

#[napi(object)]
pub struct JsExecutionPlan {
    pub kind: String,
    pub source_id: Option<f64>,
    pub beneficiary_id: Option<f64>,
    pub selected_at: f64,
    pub reason_code: String,
}

#[napi]
pub fn clan_goal_select_execution_plan(
    goal_type: String,
    context: Option<JsPlanContextInput>,
    timestamp: f64,
    avoid_plans: Vec<String>,
) -> JsExecutionPlan {
    let c = context.as_ref();
    let p = goal::select_execution_plan(
        &goal_type,
        c.and_then(|x| x.progress).unwrap_or(f64::NAN),
        c.and_then(|x| x.required).unwrap_or(f64::NAN),
        c.and_then(|x| x.warehouse).unwrap_or(f64::NAN),
        c.and_then(|x| x.market_offer).unwrap_or(false),
        c.and_then(|x| x.market_demand_fresh).unwrap_or(false),
        c.and_then(|x| x.craft_ready).unwrap_or(false),
        c.and_then(|x| x.party_ready).unwrap_or(false),
        c.and_then(|x| x.leveling).unwrap_or(false),
        c.and_then(|x| x.source_npc_id).unwrap_or(0.0),
        c.and_then(|x| x.beneficiary_id).unwrap_or(0.0),
        timestamp,
        &avoid_plans,
    );
    JsExecutionPlan {
        kind: p.kind.to_string(),
        source_id: p.source_id,
        beneficiary_id: p.beneficiary_id,
        selected_at: p.selected_at,
        reason_code: p.reason_code.to_string(),
    }
}

#[napi(object)]
pub struct JsGoalBuildContextInput {
    pub leveling_target_level: Option<f64>,
    pub leveling_progress: Option<f64>,
    pub required: Option<f64>,
    pub progress: Option<f64>,
    pub warehouse: Option<f64>,
    pub item_id: Option<f64>,
    pub item_name: Option<String>,
    pub source_level: Option<f64>,
    pub market_offer: Option<bool>,
    pub market_demand_fresh: Option<bool>,
    pub craft_ready: Option<bool>,
    pub party_ready: Option<bool>,
    pub source_npc_id: Option<f64>,
    pub beneficiary_id: Option<f64>,
}

#[napi(object)]
pub struct JsGoalShape {
    pub goal_type: String,
    pub target_level: Option<f64>,
    pub target_item_id: Option<f64>,
    pub target_item_name: Option<String>,
    pub target_source_level: Option<f64>,
    pub required: f64,
    pub progress: f64,
    pub warehouse: f64,
    pub market_offer: bool,
    pub market_demand_fresh: bool,
    pub craft_ready: bool,
    pub party_ready: bool,
    pub leveling: bool,
    pub source_npc_id: f64,
    pub beneficiary_id: f64,
}

#[napi]
pub fn clan_goal_build_shape(
    clan_level: f64,
    context: Option<JsGoalBuildContextInput>,
) -> JsGoalShape {
    let c = context.as_ref();
    let req_opt = c.and_then(|x| x.required);
    let s = goal::build_goal_shape(
        clan_level,
        c.and_then(|x| x.leveling_target_level).unwrap_or(0.0),
        c.and_then(|x| x.leveling_progress).unwrap_or(0.0),
        req_opt.unwrap_or(0.0),
        req_opt.is_some(),
        c.and_then(|x| x.progress).unwrap_or(0.0),
        c.and_then(|x| x.warehouse).unwrap_or(0.0),
        c.and_then(|x| x.item_id).unwrap_or(0.0),
        c.and_then(|x| x.item_name.as_deref()),
        c.and_then(|x| x.source_level).unwrap_or(0.0),
        c.and_then(|x| x.market_offer).unwrap_or(false),
        c.and_then(|x| x.market_demand_fresh).unwrap_or(false),
        c.and_then(|x| x.craft_ready).unwrap_or(false),
        c.and_then(|x| x.party_ready).unwrap_or(false),
        c.and_then(|x| x.source_npc_id).unwrap_or(0.0),
        c.and_then(|x| x.beneficiary_id).unwrap_or(0.0),
    );
    JsGoalShape {
        goal_type: s.goal_type.to_string(),
        target_level: s.target_level,
        target_item_id: s.target_item_id,
        target_item_name: s.target_item_name,
        target_source_level: s.target_source_level,
        required: s.required,
        progress: s.progress,
        warehouse: s.warehouse,
        market_offer: s.market_offer,
        market_demand_fresh: s.market_demand_fresh,
        craft_ready: s.craft_ready,
        party_ready: s.party_ready,
        leveling: s.leveling,
        source_npc_id: s.source_npc_id,
        beneficiary_id: s.beneficiary_id,
    }
}

#[napi]
pub fn clan_goal_merge_replan_reasons(existing: Vec<String>, added: Option<String>) -> Vec<String> {
    goal::merge_replan_reasons(&existing, added.as_deref())
}

// ---------------------------------------------------------------------------
// Equipment Policy
// ---------------------------------------------------------------------------

#[napi]
pub fn clan_equip_slot_matches(left: i32, right: i32) -> bool {
    equipment::slot_matches(left, right)
}

#[napi]
pub fn clan_equip_route_for(strategy: String) -> String {
    equipment::route_for(&strategy).to_string()
}

#[napi]
pub fn clan_equip_is_acquisition_plan(
    status: String,
    target_self_id: f64,
    target_slot: f64,
) -> bool {
    equipment::is_acquisition_plan(&status, target_self_id, target_slot)
}

#[napi]
pub fn clan_equip_plan_priority(status: String, effort: f64) -> f64 {
    equipment::plan_priority(&status, effort)
}

#[napi]
pub fn clan_equip_goal_key(clan_id: f64, member_id: f64, item_id: f64, slot: f64) -> String {
    equipment::goal_key(clan_id, member_id, item_id, slot)
}

#[napi(object)]
pub struct JsEquippedItemSummary {
    pub slots: Vec<i32>,
    pub rank: u32,
}

#[napi]
pub fn clan_equip_priority(
    equipped: Vec<JsEquippedItemSummary>,
    target_slot: i32,
    target_grade: String,
    plan_status: String,
    role: String,
) -> f64 {
    let items: Vec<equipment::EquippedItemSummary> = equipped
        .into_iter()
        .map(|i| equipment::EquippedItemSummary {
            slots: i.slots,
            rank: i.rank,
        })
        .collect();
    equipment::equipment_priority(&items, target_slot, &target_grade, &plan_status, &role)
}

#[napi]
pub fn clan_equip_has_higher_rank_in_slot(
    equipped: Vec<JsEquippedItemSummary>,
    target_slot: i32,
    target_rank: u32,
) -> bool {
    let items: Vec<equipment::EquippedItemSummary> = equipped
        .into_iter()
        .map(|i| equipment::EquippedItemSummary {
            slots: i.slots,
            rank: i.rank,
        })
        .collect();
    equipment::has_higher_rank_in_slot(&items, target_slot, target_rank)
}

#[napi(object)]
pub struct JsEquipmentCandidate {
    pub index: u32,
    pub member_id: f64,
    pub level: f64,
    pub eligible_pool: bool,
    pub target_self_id: f64,
    pub target_slot_raw: f64,
    pub plan_status: String,
    pub plan_effort: f64,
    pub target_slot: i32,
    pub target_grade: String,
    pub role: String,
    pub equipped: Vec<JsEquippedItemSummary>,
}

#[napi(object)]
pub struct JsTargetMemberSelection {
    pub index: u32,
    pub priority: f64,
    pub preserved: bool,
    pub rotated: bool,
    pub previous_member_id: Option<f64>,
}

#[napi]
pub fn clan_equip_select_target_member(
    candidates: Vec<JsEquipmentCandidate>,
    previous_member_id: f64,
    previous_goal_completed: bool,
    previous_fulfilled: bool,
) -> Option<JsTargetMemberSelection> {
    let cands: Vec<equipment::EquipmentCandidate> = candidates
        .into_iter()
        .map(|c| equipment::EquipmentCandidate {
            index: c.index,
            member_id: c.member_id,
            level: c.level,
            eligible_pool: c.eligible_pool,
            target_self_id: c.target_self_id,
            target_slot_raw: c.target_slot_raw,
            plan_status: c.plan_status,
            plan_effort: c.plan_effort,
            target_slot: c.target_slot,
            target_grade: c.target_grade,
            role: c.role,
            equipped: c
                .equipped
                .into_iter()
                .map(|i| equipment::EquippedItemSummary {
                    slots: i.slots,
                    rank: i.rank,
                })
                .collect(),
        })
        .collect();
    equipment::select_target_member(
        &cands,
        previous_member_id,
        previous_goal_completed,
        previous_fulfilled,
    )
    .map(|sel| JsTargetMemberSelection {
        index: sel.index,
        priority: sel.priority,
        preserved: sel.preserved,
        rotated: sel.rotated,
        previous_member_id: sel.previous_member_id,
    })
}

#[napi]
pub fn clan_equip_goal_status(plan_status: String) -> String {
    equipment::goal_status_for_plan(&plan_status).to_string()
}

#[napi]
pub fn clan_equip_normalize_assigned(raw: Float64Array, member_id: f64) -> Vec<f64> {
    equipment::normalize_assigned_member_ids(&raw, member_id)
}

// ---------------------------------------------------------------------------
// Raid Failure Policy
// ---------------------------------------------------------------------------

#[napi]
pub fn clan_raid_failure_hp_ratio(explicit: Option<f64>, hp: f64, max_hp: f64) -> f64 {
    raid_failure::remaining_hp_ratio(explicit, hp, max_hp)
}

#[napi(object)]
pub struct JsRaidFailureDecision {
    pub boss_template_id: f64,
    pub consecutive_failures: f64,
    pub remaining_hp_ratio: f64,
    pub retry_allowed: bool,
    pub reason_code: String,
}

#[napi]
pub fn clan_raid_failure_decision(
    prev_boss_id: f64,
    prev_consecutive: f64,
    boss_id: f64,
    explicit_ratio: Option<f64>,
    hp: f64,
    max_hp: f64,
) -> JsRaidFailureDecision {
    let d = raid_failure::decision(
        prev_boss_id,
        prev_consecutive,
        boss_id,
        explicit_ratio,
        hp,
        max_hp,
    );
    JsRaidFailureDecision {
        boss_template_id: d.boss_template_id,
        consecutive_failures: d.consecutive_failures,
        remaining_hp_ratio: d.remaining_hp_ratio,
        retry_allowed: d.retry_allowed,
        reason_code: d.reason_code.to_string(),
    }
}

#[napi(object)]
pub struct JsLatestFailureWinner {
    pub boss_id: f64,
    pub index: u32,
}

#[napi]
pub fn clan_raid_failure_latest_indices(
    boss_ids: Float64Array,
    failed_ats: Float64Array,
) -> Result<Vec<JsLatestFailureWinner>> {
    if boss_ids.len() != failed_ats.len() {
        return Err(Error::from_reason(
            "clan_raid_failure_latest_indices array length mismatch",
        ));
    }
    let pairs: Vec<(f64, f64)> = boss_ids
        .iter()
        .copied()
        .zip(failed_ats.iter().copied())
        .collect();
    Ok(raid_failure::latest_failure_indices(&pairs)
        .into_iter()
        .map(|(boss_id, index)| JsLatestFailureWinner {
            boss_id,
            index: index as u32,
        })
        .collect())
}

#[napi]
pub fn clan_raid_failure_blocked_spots(
    boss_ids: Float64Array,
    failed_ats: Float64Array,
    retry_allowed: Vec<bool>,
) -> Result<Vec<String>> {
    let n = boss_ids.len();
    if failed_ats.len() != n || retry_allowed.len() != n {
        return Err(Error::from_reason(
            "clan_raid_failure_blocked_spots array length mismatch",
        ));
    }
    let entries: Vec<(f64, f64, bool)> = (0..n)
        .map(|i| (boss_ids[i], failed_ats[i], retry_allowed[i]))
        .collect();
    Ok(raid_failure::blocked_spot_ids(&entries))
}

// ---------------------------------------------------------------------------
// Contribution Policy
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsContribTraits {
    pub empathy: Option<f64>,
    pub commitment: Option<f64>,
    pub sociability: Option<f64>,
    pub ambition: Option<f64>,
}

#[napi]
pub fn clan_contrib_scaled_adena(
    level: f64,
    level_one_base: f64,
    level_two_base: f64,
    adena_rate: f64,
    exponent: f64,
) -> f64 {
    contribution::scaled_adena_requirement(
        level,
        level_one_base,
        level_two_base,
        adena_rate,
        exponent,
    )
}

#[napi]
pub fn clan_contrib_give_factor(traits: Option<JsContribTraits>) -> f64 {
    let t = traits.as_ref();
    contribution::give_factor(
        t.and_then(|x| x.empathy),
        t.and_then(|x| x.commitment),
        t.and_then(|x| x.sociability),
    )
}

#[napi]
pub fn clan_contrib_asked_share(traits: Option<JsContribTraits>) -> f64 {
    let t = traits.as_ref();
    contribution::asked_share(
        t.and_then(|x| x.empathy),
        t.and_then(|x| x.commitment),
        t.and_then(|x| x.sociability),
    )
}

#[napi]
pub fn clan_contrib_dues_rate(member_traits: Vec<Option<JsContribTraits>>) -> f64 {
    let ambitions: Vec<Option<f64>> = member_traits
        .iter()
        .map(|opt| opt.as_ref().and_then(|t| t.ambition))
        .collect();
    contribution::dues_rate(&ambitions)
}

#[napi]
pub fn clan_contrib_member_rate(
    clan_rate: f64,
    traits: Option<JsContribTraits>,
    buying_own_gear: bool,
    max_fraction: f64,
) -> f64 {
    let t = traits.as_ref();
    contribution::member_rate(
        clan_rate,
        t.and_then(|x| x.empathy),
        t.and_then(|x| x.commitment),
        t.and_then(|x| x.sociability),
        buying_own_gear,
        max_fraction,
    )
}

#[napi]
pub fn clan_contrib_invest_fraction(
    traits: Option<JsContribTraits>,
    buying_own_gear: bool,
    max_fraction: f64,
) -> f64 {
    let t = traits.as_ref();
    contribution::invest_fraction(
        t.and_then(|x| x.commitment),
        t.and_then(|x| x.ambition),
        buying_own_gear,
        max_fraction,
    )
}
