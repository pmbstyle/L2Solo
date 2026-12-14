//! Thin, `worker_threads`-safe Node-API bindings for `l2_bot_travel_core::spot_contest`.

use l2_bot_travel_core::spot_contest::{
    build_conflict_events, build_grievance, competition_classify_outcome, competition_loop_gate,
    competition_mode, competition_route_action, competition_select_candidates,
    competition_validate_apply, compute_state_side, conflict_reaction, enemy_met_available,
    enemy_met_event_key, enemy_met_hot_command, enemy_met_may_start, enemy_met_meet,
    enemy_met_player, is_nearby, revenge_allowed_check, run_spot_contest, score_conflict,
    select_conflict_roles, target_pressure_from_share, target_spawn_share, tendency_roll,
    Affiliation, CompetitionEventMeta, ConflictHelpIn, ConflictIncidentIn, ConflictScoreIn,
    ConflictSideInput, ContestMemberSpec, ContestUnitSpec, DisciplineStage, EnemyStateSpec,
    EquippedItemSpec, FeelingRaw, MemberCoord, NpcSpawnEntry, PersonaTraits, RelationAssess,
    RollPart, SpotActivityLru, VisibleLook, VisibleSide, MAX_CONFLICT_ROSTER,
};
use std::cell::RefCell;
use std::collections::HashMap;

use napi::bindgen_prelude::*;
use napi::{Env, JsFunction, JsObject, JsUnknown, ValueType};
use napi_derive::napi;

// ---------------------------------------------------------------------------
// Internal JS Value Helpers
// ---------------------------------------------------------------------------

fn unk_to_f64_or(u: JsUnknown, default: f64) -> Result<f64> {
    match u.get_type()? {
        ValueType::Undefined | ValueType::Null => Ok(default),
        _ => u.coerce_to_number()?.get_double(),
    }
}

fn unk_to_opt_f64(u: JsUnknown) -> Result<Option<f64>> {
    match u.get_type()? {
        ValueType::Undefined | ValueType::Null => Ok(None),
        _ => Ok(Some(u.coerce_to_number()?.get_double()?)),
    }
}

fn unk_to_bool(u: JsUnknown) -> Result<bool> {
    match u.get_type()? {
        ValueType::Undefined | ValueType::Null => Ok(false),
        _ => u.coerce_to_bool()?.get_value(),
    }
}

fn unk_to_string_or_empty(u: JsUnknown) -> Result<String> {
    match u.get_type()? {
        ValueType::Undefined | ValueType::Null => Ok(String::new()),
        _ => u.coerce_to_string()?.into_utf8()?.into_owned(),
    }
}

fn elem_f64(obj: &JsObject, idx: u32, default: f64) -> Result<f64> {
    unk_to_f64_or(obj.get_element::<JsUnknown>(idx)?, default)
}

fn elem_opt_f64(obj: &JsObject, idx: u32) -> Result<Option<f64>> {
    unk_to_opt_f64(obj.get_element::<JsUnknown>(idx)?)
}

fn elem_bool(obj: &JsObject, idx: u32) -> Result<bool> {
    unk_to_bool(obj.get_element::<JsUnknown>(idx)?)
}

fn elem_str(obj: &JsObject, idx: u32) -> Result<String> {
    unk_to_string_or_empty(obj.get_element::<JsUnknown>(idx)?)
}

fn call_roll_override(
    env: &Env,
    roll_fn: Option<&JsFunction>,
    parts: &[RollPart<'_>],
) -> Result<f64> {
    if let Some(cb) = roll_fn {
        let mut args = Vec::with_capacity(parts.len());
        for part in parts {
            match part {
                RollPart::Str(s) => args.push(env.create_string(s)?.into_unknown()),
                RollPart::Num(n) => args.push(env.create_double(*n)?.into_unknown()),
            }
        }
        let ret = cb.call(None, &args)?;
        ret.coerce_to_number()?.get_double()
    } else {
        Ok(tendency_roll(parts))
    }
}

fn parse_traits_array(obj: &JsObject, offset: u32) -> Result<PersonaTraits> {
    Ok(PersonaTraits::from_raw(
        elem_opt_f64(obj, offset)?,
        elem_opt_f64(obj, offset + 1)?,
        elem_opt_f64(obj, offset + 2)?,
        elem_opt_f64(obj, offset + 3)?,
        elem_opt_f64(obj, offset + 4)?,
        elem_opt_f64(obj, offset + 5)?,
        elem_opt_f64(obj, offset + 6)?,
    ))
}

fn parse_side_relation(obj: &JsObject, offset: u32) -> Result<RelationAssess> {
    let revision = elem_f64(obj, offset, 0.0)?;
    let source_clan_id = elem_f64(obj, offset + 1, 0.0)?;
    let target_clan_id = elem_f64(obj, offset + 2, 0.0)?;
    let disposition = elem_str(obj, offset + 3)?;
    let has_personal = elem_bool(obj, offset + 4)?;
    let has_feeling = elem_bool(obj, offset + 5)?;
    let feeling_raw = if has_feeling {
        Some(FeelingRaw {
            affinity: elem_f64(obj, offset + 6, 0.0)?,
            trust: elem_f64(obj, offset + 7, 0.0)?,
            hostility: elem_f64(obj, offset + 8, 0.0)?,
            fear: elem_f64(obj, offset + 9, 0.0)?,
        })
    } else {
        None
    };
    let stage = DisciplineStage::parse(&elem_str(obj, offset + 10)?);
    let war_mutual = elem_bool(obj, offset + 11)?;

    Ok(RelationAssess {
        ready: true,
        revision,
        affiliation: Affiliation::Stranger,
        source_clan_id,
        target_clan_id,
        disposition,
        personal: if has_personal { feeling_raw } else { None },
        effective: feeling_raw,
        self_discipline_stage: stage,
        individual_discipline_stage: DisciplineStage::None,
        war_mutual,
    })
}

// ---------------------------------------------------------------------------
// SpotContest N-API (`bot_spot_contest_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsSpawnShare {
    pub count: f64,
    pub total: f64,
}

#[napi(object)]
pub struct JsTargetPressure {
    pub pressure: f64,
    pub capacity: f64,
    pub fraction: f64,
}

#[napi(object)]
pub struct JsGrievance {
    pub key: String,
    pub source_id: f64,
    pub target_id: f64,
    pub kind: String,
    pub event_type: String,
    pub at: f64,
}

#[napi(object)]
pub struct JsEquippedItemIn {
    pub slots: Vec<i32>,
    pub rank: String,
    pub enchant: f64,
    pub has_worn_weapon_enchant: bool,
    pub worn_weapon_enchant: f64,
}

#[napi(object)]
pub struct JsContestMemberIn {
    pub character_id: f64,
    pub activity: String,
    pub has_spot_id: bool,
    pub hp: f64,
    pub max_hp: f64,
    pub cold_pvp_until: f64,
    pub summon_active: bool,
    pub summon_expires_at: f64,
    pub inventory: Vec<JsEquippedItemIn>,
}

#[napi(object)]
pub struct JsContestUnitIn {
    pub key: String,
    pub id: f64,
    pub name: String,
    pub party_id: Option<String>,
    pub party_revision: Option<f64>,
    pub size: f64,
    pub level: f64,
    pub hunters: f64,
    pub holds: Option<String>,
    pub npc_id: f64,
    pub hot: bool,
    pub revision: f64,
    pub karma: f64,
    pub flag_until: f64,
    pub members: Vec<JsContestMemberIn>,
}

#[napi(object)]
pub struct JsContestParticipantOut {
    pub id: f64,
    pub name: String,
    pub size: f64,
    pub active_size: f64,
    pub party_id: Option<String>,
    pub party_revision: Option<f64>,
    pub revision: f64,
    pub memory_revision: f64,
}

#[napi(object)]
pub struct JsContestEventOut {
    pub at: f64,
    pub key: String,
    pub spot_id: String,
    pub npc_id: f64,
    pub context_version: u32,
    pub decision_rolls: Vec<f64>,
    pub demand: f64,
    pub capacity: f64,
    pub pressure: f64,
    pub actor: JsContestParticipantOut,
    pub peer: JsContestParticipantOut,
    pub relationship: Vec<String>,
    pub action: String,
    pub pvp_intent: bool,
    pub reason: String,
    pub willing: Vec<bool>,
}

#[napi(object)]
pub struct JsSpotContestOutcome {
    pub action: String,
    pub pressure: f64,
    pub reason: Option<String>,
    pub spot_id: Option<String>,
    pub displaced: Option<Vec<f64>>,
    pub peer_idx: Option<u32>,
    pub event: Option<JsContestEventOut>,
    pub notes: Vec<String>,
    pub trace_displaced: u32,
    pub trace_target_id: Option<f64>,
}

fn map_contest_unit(u: JsContestUnitIn) -> ContestUnitSpec {
    ContestUnitSpec {
        key: u.key,
        id: u.id,
        name: u.name,
        party_id: u.party_id,
        party_revision: u.party_revision,
        size: u.size,
        level: u.level,
        hunters: u.hunters,
        holds: u.holds,
        npc_id: u.npc_id,
        hot: u.hot,
        revision: u.revision,
        karma: u.karma,
        flag_until: u.flag_until,
        members: u
            .members
            .into_iter()
            .map(|m| ContestMemberSpec {
                character_id: m.character_id,
                activity: m.activity,
                has_spot_id: m.has_spot_id,
                hp: m.hp,
                max_hp: m.max_hp,
                cold_pvp_until: m.cold_pvp_until,
                summon_active: m.summon_active,
                summon_expires_at: m.summon_expires_at,
                inventory: m
                    .inventory
                    .into_iter()
                    .map(|it| EquippedItemSpec {
                        slots: it.slots,
                        rank: it.rank,
                        enchant: it.enchant,
                        has_worn_weapon_enchant: it.has_worn_weapon_enchant,
                        worn_weapon_enchant: it.worn_weapon_enchant,
                    })
                    .collect(),
            })
            .collect(),
    }
}

#[napi]
pub fn bot_spot_contest_spawn_share(
    self_ids: Float64Array,
    counts: Float64Array,
    npc_id: f64,
) -> Result<JsSpawnShare> {
    if self_ids.len() != counts.len() {
        return Err(Error::from_reason(
            "self_ids and counts length mismatch",
        ));
    }
    let mut entries = Vec::with_capacity(self_ids.len());
    for i in 0..self_ids.len() {
        entries.push(NpcSpawnEntry {
            self_id: self_ids[i],
            count: counts[i],
        });
    }
    let (count, total) = target_spawn_share(&entries, npc_id);
    Ok(JsSpawnShare { count, total })
}

#[napi]
pub fn bot_spot_contest_target_pressure(
    count: f64,
    total: f64,
    spot_capacity: f64,
    demand: f64,
    untargeted: f64,
) -> JsTargetPressure {
    let out = target_pressure_from_share(count, total, spot_capacity, demand, untargeted);
    JsTargetPressure {
        pressure: out.pressure,
        capacity: out.capacity,
        fraction: out.fraction,
    }
}

#[napi]
pub fn bot_spot_contest_grievance(victim: f64, by: f64, step: f64, at: f64) -> JsGrievance {
    let g = build_grievance(victim, by, step, at);
    JsGrievance {
        key: g.key,
        source_id: g.source_id,
        target_id: g.target_id,
        kind: g.kind.to_string(),
        event_type: g.event_type.to_string(),
        at: g.at,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_spot_contest_run(
    env: Env,
    spot_id: String,
    npc_id: f64,
    untargeted: f64,
    at: f64,
    step: f64,
    pvp: bool,
    pvp_aggression: f64,
    spawn_count: f64,
    spawn_total: f64,
    spot_capacity: Option<f64>,
    arriving: JsContestUnitIn,
    standing: Vec<JsContestUnitIn>,
    assess_pair_fn: JsFunction,
    persona_fn: JsFunction,
    own_side_fn: Option<JsFunction>,
    uncertainty_fn: Option<JsFunction>,
    roll_fn: Option<JsFunction>,
) -> Result<JsSpotContestOutcome> {
    let arriving_spec = map_contest_unit(arriving);
    let standing_specs: Vec<ContestUnitSpec> = standing.into_iter().map(map_contest_unit).collect();

    let cb_err: RefCell<Option<Error>> = RefCell::new(None);
    let unit_has_persona: RefCell<HashMap<isize, bool>> = RefCell::new(HashMap::new());

    let outcome = run_spot_contest(
        &spot_id,
        npc_id,
        untargeted,
        at,
        step,
        pvp,
        pvp_aggression,
        spawn_count,
        spawn_total,
        spot_capacity,
        &arriving_spec,
        &standing_specs,
        |a_id, b_id| {
            if cb_err.borrow().is_some() {
                return None;
            }
            let call_res = (|| -> Result<Option<(RelationAssess, RelationAssess)>> {
                let a = env.create_double(a_id)?.into_unknown();
                let b = env.create_double(b_id)?.into_unknown();
                let ret = assess_pair_fn.call(None, &[a, b])?;
                if matches!(ret.get_type()?, ValueType::Null | ValueType::Undefined) {
                    return Ok(None);
                }
                let obj = ret.coerce_to_object()?;
                let ab = parse_side_relation(&obj, 0)?;
                let ba = parse_side_relation(&obj, 12)?;
                Ok(Some((ab, ba)))
            })();
            match call_res {
                Ok(v) => v,
                Err(e) => {
                    *cb_err.borrow_mut() = Some(e);
                    None
                }
            }
        },
        |unit_idx| {
            if cb_err.borrow().is_some() {
                return PersonaTraits::default();
            }
            let call_res = (|| -> Result<(bool, PersonaTraits)> {
                let idx_arg = env.create_int32(unit_idx as i32)?.into_unknown();
                let ret = persona_fn.call(None, &[idx_arg])?;
                if matches!(ret.get_type()?, ValueType::Null | ValueType::Undefined) {
                    return Ok((false, PersonaTraits::default()));
                }
                let obj = ret.coerce_to_object()?;
                Ok((true, parse_traits_array(&obj, 0)?))
            })();
            match call_res {
                Ok((has_p, traits)) => {
                    unit_has_persona.borrow_mut().insert(unit_idx, has_p);
                    traits
                }
                Err(e) => {
                    *cb_err.borrow_mut() = Some(e);
                    PersonaTraits::default()
                }
            }
        },
        |unit_idx| {
            if cb_err.borrow().is_some() {
                return VisibleSide {
                    look: VisibleLook::default(),
                    people: 1.0,
                    strength: 1.0,
                };
            }
            if let Some(ref own_cb) = own_side_fn {
                let call_res = (|| -> Result<VisibleSide> {
                    let idx_arg = env.create_int32(unit_idx as i32)?.into_unknown();
                    let ret = own_cb.call(None, &[idx_arg])?;
                    let obj = ret.coerce_to_object()?;
                    let weapon = elem_f64(&obj, 0, 0.0)?.clamp(0.0, 5.0) as u8;
                    let glow = elem_f64(&obj, 1, 0.0)?.clamp(0.0, 3.0) as u8;
                    let body = elem_f64(&obj, 2, 0.0)?.clamp(0.0, 5.0) as u8;
                    let people = elem_f64(&obj, 3, 1.0)?;
                    let strength = elem_f64(&obj, 4, people)?;
                    Ok(VisibleSide {
                        look: VisibleLook { weapon, glow, body },
                        people,
                        strength,
                    })
                })();
                match call_res {
                    Ok(s) => s,
                    Err(e) => {
                        *cb_err.borrow_mut() = Some(e);
                        VisibleSide {
                            look: VisibleLook::default(),
                            people: 1.0,
                            strength: 1.0,
                        }
                    }
                }
            } else {
                let members = if unit_idx < 0 {
                    &arriving_spec.members
                } else {
                    &standing_specs[unit_idx as usize].members
                };
                compute_state_side(members, at)
            }
        },
        |unit_idx| {
            if cb_err.borrow().is_some() {
                return 0.0;
            }
            if !unit_has_persona
                .borrow()
                .get(&unit_idx)
                .copied()
                .unwrap_or(false)
            {
                return 0.0;
            }
            let Some(ref unc_cb) = uncertainty_fn else {
                return 0.0;
            };
            let call_res = (|| -> Result<f64> {
                let idx_arg = env.create_int32(unit_idx as i32)?.into_unknown();
                let ret = unc_cb.call(None, &[idx_arg])?;
                unk_to_f64_or(ret, 0.0)
            })();
            match call_res {
                Ok(v) => v,
                Err(e) => {
                    *cb_err.borrow_mut() = Some(e);
                    0.0
                }
            }
        },
        |parts| {
            if cb_err.borrow().is_some() {
                return 0.0;
            }
            match call_roll_override(&env, roll_fn.as_ref(), parts) {
                Ok(v) => v,
                Err(e) => {
                    *cb_err.borrow_mut() = Some(e);
                    0.0
                }
            }
        },
    );

    if let Some(e) = cb_err.into_inner() {
        return Err(e);
    }

    Ok(JsSpotContestOutcome {
        action: outcome.action.to_string(),
        pressure: outcome.pressure,
        reason: outcome.reason,
        spot_id: outcome.spot_id,
        displaced: outcome.displaced,
        peer_idx: outcome.peer_idx.map(|i| i as u32),
        event: outcome.event.map(|ev| JsContestEventOut {
            at: ev.at,
            key: ev.key,
            spot_id: ev.spot_id,
            npc_id: ev.npc_id,
            context_version: ev.context_version,
            decision_rolls: ev.decision_rolls,
            demand: ev.demand,
            capacity: ev.capacity,
            pressure: ev.pressure,
            actor: JsContestParticipantOut {
                id: ev.actor.id,
                name: ev.actor.name,
                size: ev.actor.size,
                active_size: ev.actor.active_size,
                party_id: ev.actor.party_id,
                party_revision: ev.actor.party_revision,
                revision: ev.actor.revision,
                memory_revision: ev.actor.memory_revision,
            },
            peer: JsContestParticipantOut {
                id: ev.peer.id,
                name: ev.peer.name,
                size: ev.peer.size,
                active_size: ev.peer.active_size,
                party_id: ev.peer.party_id,
                party_revision: ev.peer.party_revision,
                revision: ev.peer.revision,
                memory_revision: ev.peer.memory_revision,
            },
            relationship: ev.relationship.to_vec(),
            action: ev.action.to_string(),
            pvp_intent: ev.pvp_intent,
            reason: ev.reason.to_string(),
            willing: ev.willing,
        }),
        notes: outcome.notes,
        trace_displaced: outcome.trace_displaced,
        trace_target_id: outcome.trace_target_id,
    })
}

// ---------------------------------------------------------------------------
// ColdPartyConflict N-API (`bot_party_conflict_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsPersonaTraitsIn {
    pub sociability: Option<f64>,
    pub commitment: Option<f64>,
    pub caution: Option<f64>,
    pub ambition: Option<f64>,
    pub assertiveness: Option<f64>,
    pub empathy: Option<f64>,
    pub resilience: Option<f64>,
}

#[napi(object)]
pub struct JsConflictRelationIn {
    pub ready: bool,
    pub affinity: f64,
    pub trust: f64,
    pub hostility: f64,
    pub affiliation: String,
    pub individual_discipline_stage: String,
}

#[napi(object)]
pub struct JsConflictSideIn {
    pub principal_id: f64,
    pub party_leader_id: Option<f64>,
    pub member_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsConflictRoleOut {
    pub id: f64,
    pub role: String,
}

#[napi(object)]
pub struct JsConflictSelectionOut {
    pub roles: Vec<JsConflictRoleOut>,
    pub deescalated: bool,
}

#[napi(object)]
pub struct JsMemberCoordIn {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[napi(object)]
pub struct JsRevengeAllowedIn {
    pub war: bool,
    pub revenge: bool,
    pub has_resume: bool,
    pub war_mutual: bool,
    pub relation_ready: bool,
    pub relation_affiliation: String,
    pub has_personal: bool,
    pub personal_affinity: f64,
    pub personal_trust: f64,
    pub personal_hostility: f64,
    pub personal_fear: f64,
    pub has_effective: bool,
    pub effective_affinity: f64,
    pub effective_trust: f64,
    pub effective_hostility: f64,
    pub effective_fear: f64,
    pub self_discipline_stage: String,
    pub relation_war_mutual: bool,
    pub traits: JsPersonaTraitsIn,
    pub own_karma: f64,
    pub target_karma: f64,
    pub target_flagged: bool,
    pub pvp_aggression: f64,
    pub revenge_roll: f64,
    pub all_available: bool,
    pub side0_may_start: bool,
    pub same_spot: bool,
    pub side0_principal: JsMemberCoordIn,
    pub side0_members: Vec<JsMemberCoordIn>,
    pub side1_principal: JsMemberCoordIn,
    pub side1_members: Vec<JsMemberCoordIn>,
}

#[napi(object)]
pub struct JsConflictScoreIn {
    pub event_at: f64,
    pub timestamp: f64,
    pub wait_ms: f64,
    pub revenge: bool,
    pub deescalated: bool,
    pub willing_0: bool,
    pub willing_1: bool,
    pub pvp_started: bool,
    pub pvp_ongoing: bool,
    pub pvp_outcome: String,
    pub pvp_losing_side: u32,
    pub pvp_until: f64,
    pub pvp_duration_ms: f64,
    pub combat_at: f64,
    pub has_step_expires_at: bool,
    pub step_expires_at: f64,
    pub has_encounter_expires_at: bool,
    pub encounter_expires_at: f64,
    pub resume_started_at: Option<f64>,
    pub side0_has_party: bool,
    pub side1_has_party: bool,
    pub side0_party_next_resolve_at: f64,
    pub side1_party_next_resolve_at: f64,
}

#[napi(object)]
pub struct JsConflictScoreOut {
    pub opener: u32,
    pub push_chance: f64,
    pub displaced: bool,
    pub losing_index: u32,
    pub outcome: String,
    pub wait_start: f64,
    pub wait_until: f64,
    pub wait_combat: bool,
    pub episode_at: f64,
    pub episode_action: String,
    pub party_delayed_0: bool,
    pub party_delayed_1: bool,
    pub party_next_resolve_at_0: f64,
    pub party_next_resolve_at_1: f64,
    pub matchup: String,
    pub extension_ms: f64,
    pub duration_ms: f64,
}

#[napi(object)]
pub struct JsConflictIncidentIn {
    pub source_id: f64,
    pub target_id: f64,
    pub killed: bool,
}

#[napi(object)]
pub struct JsConflictHelpIn {
    pub source_id: f64,
    pub target_id: f64,
    pub help_type: String,
}

#[napi(object)]
pub struct JsConflictEventsIn {
    pub event_key: String,
    pub timestamp: f64,
    pub resume_started_at: Option<f64>,
    pub has_resume: bool,
    pub revenge: bool,
    pub deescalated: bool,
    pub pvp_started: bool,
    pub side0_principal_id: f64,
    pub side1_principal_id: f64,
    pub side0_involved_ids: Vec<f64>,
    pub side1_involved_ids: Vec<f64>,
    pub side0_all_ids: Vec<f64>,
    pub side1_all_ids: Vec<f64>,
    pub incidents: Vec<JsConflictIncidentIn>,
    pub helps: Vec<JsConflictHelpIn>,
    pub resume_seen: Vec<String>,
}

#[napi(object)]
pub struct JsConflictBuiltEventOut {
    pub key: String,
    pub source_id: f64,
    pub target_id: f64,
    pub event_type: String,
    pub at: f64,
    pub perspective: String,
    pub positive_or_aided: bool,
    pub help_idx: Option<u32>,
}

#[napi(object)]
pub struct JsConflictEventsOut {
    pub events: Vec<JsConflictBuiltEventOut>,
    pub pushed_seen: Vec<String>,
}

#[napi]
pub fn bot_party_conflict_reaction(
    traits: JsPersonaTraitsIn,
    toward_principal: JsConflictRelationIn,
    toward_opponent: JsConflictRelationIn,
    can_participate: bool,
    rng_fn: JsFunction,
) -> Result<String> {
    let t = PersonaTraits::from_raw(
        traits.sociability,
        traits.commitment,
        traits.caution,
        traits.ambition,
        traits.assertiveness,
        traits.empathy,
        traits.resilience,
    );
    let tp = RelationAssess {
        ready: toward_principal.ready,
        affiliation: Affiliation::parse(&toward_principal.affiliation),
        individual_discipline_stage: DisciplineStage::parse(
            &toward_principal.individual_discipline_stage,
        ),
        effective: Some(FeelingRaw {
            affinity: toward_principal.affinity,
            trust: toward_principal.trust,
            hostility: toward_principal.hostility,
            fear: 0.0,
        }),
        ..Default::default()
    };
    let to = RelationAssess {
        ready: toward_opponent.ready,
        effective: Some(FeelingRaw {
            affinity: toward_opponent.affinity,
            trust: toward_opponent.trust,
            hostility: toward_opponent.hostility,
            fear: 0.0,
        }),
        ..Default::default()
    };
    let mut rng_err: Option<Error> = None;
    let role = conflict_reaction(&t, &tp, &to, can_participate, || {
        if rng_err.is_some() {
            return 0.0;
        }
        match rng_fn
            .call_without_args(None)
            .and_then(|v| v.coerce_to_number()?.get_double())
        {
            Ok(v) => v,
            Err(e) => {
                rng_err = Some(e);
                0.0
            }
        }
    });
    if let Some(e) = rng_err {
        return Err(e);
    }
    Ok(role.as_str().to_string())
}

#[napi]
pub fn bot_party_conflict_select_roles(
    env: Env,
    sides: Vec<JsConflictSideIn>,
    war: bool,
    eval_member_fn: JsFunction,
    rng_fn: JsFunction,
) -> Result<JsConflictSelectionOut> {
    if sides.len() != 2 {
        return Err(Error::from_reason("invalid conflict participants"));
    }
    let total_members: usize = sides.iter().map(|s| s.member_ids.len()).sum();
    if total_members > MAX_CONFLICT_ROSTER {
        return Err(Error::from_reason("invalid conflict participants"));
    }
    let mut iter = sides.into_iter();
    let s0 = iter.next().unwrap();
    let s1 = iter.next().unwrap();
    let pair = [
        ConflictSideInput {
            principal_id: s0.principal_id,
            party_leader_id: s0.party_leader_id,
            member_ids: s0.member_ids,
        },
        ConflictSideInput {
            principal_id: s1.principal_id,
            party_leader_id: s1.party_leader_id,
            member_ids: s1.member_ids,
        },
    ];

    let cb_err: RefCell<Option<Error>> = RefCell::new(None);
    let out = select_conflict_roles(
        &pair,
        war,
        |side_idx, member_id| {
            if cb_err.borrow().is_some() {
                return None;
            }
            let call_res = (|| -> Result<(PersonaTraits, RelationAssess, RelationAssess, bool, bool)> {
                let s_arg = env.create_int32(side_idx as i32)?.into_unknown();
                let m_arg = env.create_double(member_id)?.into_unknown();
                let ret = eval_member_fn.call(None, &[s_arg, m_arg])?;
                let obj = ret.coerce_to_object()?;
                if war {
                    let war_mutual = elem_bool(&obj, 0)?;
                    return Ok((
                        PersonaTraits::default(),
                        RelationAssess::default(),
                        RelationAssess::default(),
                        true,
                        war_mutual,
                    ));
                }
                let traits = parse_traits_array(&obj, 0)?;
                let tp = RelationAssess {
                    ready: elem_bool(&obj, 7)?,
                    affiliation: Affiliation::parse(&elem_str(&obj, 11)?),
                    individual_discipline_stage: DisciplineStage::parse(&elem_str(&obj, 12)?),
                    effective: Some(FeelingRaw {
                        affinity: elem_f64(&obj, 8, 0.0)?,
                        trust: elem_f64(&obj, 9, 0.0)?,
                        hostility: elem_f64(&obj, 10, 0.0)?,
                        fear: 0.0,
                    }),
                    ..Default::default()
                };
                let to = RelationAssess {
                    ready: elem_bool(&obj, 13)?,
                    effective: Some(FeelingRaw {
                        affinity: elem_f64(&obj, 14, 0.0)?,
                        trust: elem_f64(&obj, 15, 0.0)?,
                        hostility: elem_f64(&obj, 16, 0.0)?,
                        fear: 0.0,
                    }),
                    ..Default::default()
                };
                let can_participate = elem_bool(&obj, 17)?;
                Ok((traits, tp, to, can_participate, false))
            })();
            match call_res {
                Ok(v) => Some(v),
                Err(e) => {
                    *cb_err.borrow_mut() = Some(e);
                    None
                }
            }
        },
        || {
            if cb_err.borrow().is_some() {
                return 0.0;
            }
            match rng_fn
                .call_without_args(None)
                .and_then(|v| v.coerce_to_number()?.get_double())
            {
                Ok(v) => v,
                Err(e) => {
                    *cb_err.borrow_mut() = Some(e);
                    0.0
                }
            }
        },
    )
    .map_err(Error::from_reason)?;

    if let Some(e) = cb_err.into_inner() {
        return Err(e);
    }

    Ok(JsConflictSelectionOut {
        roles: out
            .roles
            .into_iter()
            .map(|(id, role)| JsConflictRoleOut {
                id,
                role: role.as_str().to_string(),
            })
            .collect(),
        deescalated: out.deescalated,
    })
}

#[napi]
pub fn bot_party_conflict_nearby(ax: f64, ay: f64, az: f64, bx: f64, by: f64, bz: f64) -> bool {
    is_nearby(ax, ay, az, bx, by, bz)
}

#[napi]
pub fn bot_party_conflict_revenge_allowed(input: JsRevengeAllowedIn) -> bool {
    let rel = RelationAssess {
        ready: input.relation_ready,
        affiliation: Affiliation::parse(&input.relation_affiliation),
        personal: if input.has_personal {
            Some(FeelingRaw {
                affinity: input.personal_affinity,
                trust: input.personal_trust,
                hostility: input.personal_hostility,
                fear: input.personal_fear,
            })
        } else {
            None
        },
        effective: if input.has_effective {
            Some(FeelingRaw {
                affinity: input.effective_affinity,
                trust: input.effective_trust,
                hostility: input.effective_hostility,
                fear: input.effective_fear,
            })
        } else {
            None
        },
        self_discipline_stage: DisciplineStage::parse(&input.self_discipline_stage),
        war_mutual: input.relation_war_mutual,
        ..Default::default()
    };
    let traits = PersonaTraits::from_raw(
        input.traits.sociability,
        input.traits.commitment,
        input.traits.caution,
        input.traits.ambition,
        input.traits.assertiveness,
        input.traits.empathy,
        input.traits.resilience,
    );
    let s0p = MemberCoord {
        x: input.side0_principal.x,
        y: input.side0_principal.y,
        z: input.side0_principal.z,
    };
    let s1p = MemberCoord {
        x: input.side1_principal.x,
        y: input.side1_principal.y,
        z: input.side1_principal.z,
    };
    let s0m: Vec<MemberCoord> = input
        .side0_members
        .into_iter()
        .map(|m| MemberCoord {
            x: m.x,
            y: m.y,
            z: m.z,
        })
        .collect();
    let s1m: Vec<MemberCoord> = input
        .side1_members
        .into_iter()
        .map(|m| MemberCoord {
            x: m.x,
            y: m.y,
            z: m.z,
        })
        .collect();
    revenge_allowed_check(
        input.war,
        input.revenge,
        input.has_resume,
        input.war_mutual,
        &rel,
        &traits,
        input.own_karma,
        input.target_karma,
        input.target_flagged,
        input.pvp_aggression,
        input.revenge_roll,
        input.all_available,
        input.side0_may_start,
        input.same_spot,
        s0p,
        &s0m,
        s1p,
        &s1m,
    )
}

#[napi]
pub fn bot_party_conflict_score_and_plan(
    input: JsConflictScoreIn,
    rng_fn: JsFunction,
) -> Result<JsConflictScoreOut> {
    let mut rng_err: Option<Error> = None;
    let out = score_conflict(
        &ConflictScoreIn {
            event_at: input.event_at,
            timestamp: input.timestamp,
            wait_ms: input.wait_ms,
            revenge: input.revenge,
            deescalated: input.deescalated,
            willing_0: input.willing_0,
            willing_1: input.willing_1,
            pvp_started: input.pvp_started,
            pvp_ongoing: input.pvp_ongoing,
            pvp_outcome: input.pvp_outcome,
            pvp_losing_side: input.pvp_losing_side as usize,
            pvp_until: input.pvp_until,
            pvp_duration_ms: input.pvp_duration_ms,
            combat_at: input.combat_at,
            has_step_expires_at: input.has_step_expires_at,
            step_expires_at: input.step_expires_at,
            has_encounter_expires_at: input.has_encounter_expires_at,
            encounter_expires_at: input.encounter_expires_at,
            resume_started_at: input.resume_started_at,
            side0_has_party: input.side0_has_party,
            side1_has_party: input.side1_has_party,
            side0_party_next_resolve_at: input.side0_party_next_resolve_at,
            side1_party_next_resolve_at: input.side1_party_next_resolve_at,
        },
        || {
            if rng_err.is_some() {
                return 0.0;
            }
            match rng_fn
                .call_without_args(None)
                .and_then(|v| v.coerce_to_number()?.get_double())
            {
                Ok(v) => v,
                Err(e) => {
                    rng_err = Some(e);
                    0.0
                }
            }
        },
    );
    if let Some(e) = rng_err {
        return Err(e);
    }
    Ok(JsConflictScoreOut {
        opener: out.opener as u32,
        push_chance: out.push_chance,
        displaced: out.displaced,
        losing_index: out.losing_index as u32,
        outcome: out.outcome,
        wait_start: out.wait_start,
        wait_until: out.wait_until,
        wait_combat: out.wait_combat,
        episode_at: out.episode_at,
        episode_action: out.episode_action.to_string(),
        party_delayed_0: out.party_delayed[0],
        party_delayed_1: out.party_delayed[1],
        party_next_resolve_at_0: out.party_next_resolve_at[0],
        party_next_resolve_at_1: out.party_next_resolve_at[1],
        matchup: out.matchup.to_string(),
        extension_ms: out.extension_ms,
        duration_ms: out.duration_ms,
    })
}

#[napi]
pub fn bot_party_conflict_build_events(input: JsConflictEventsIn) -> JsConflictEventsOut {
    let incidents: Vec<ConflictIncidentIn> = input
        .incidents
        .into_iter()
        .map(|i| ConflictIncidentIn {
            source_id: i.source_id,
            target_id: i.target_id,
            killed: i.killed,
        })
        .collect();
    let helps: Vec<ConflictHelpIn> = input
        .helps
        .into_iter()
        .map(|h| ConflictHelpIn {
            source_id: h.source_id,
            target_id: h.target_id,
            help_type: h.help_type,
        })
        .collect();
    let (events, pushed_seen) = build_conflict_events(
        &input.event_key,
        input.timestamp,
        input.resume_started_at,
        input.has_resume,
        input.revenge,
        input.deescalated,
        input.pvp_started,
        input.side0_principal_id,
        input.side1_principal_id,
        &input.side0_involved_ids,
        &input.side1_involved_ids,
        &input.side0_all_ids,
        &input.side1_all_ids,
        &incidents,
        &helps,
        &input.resume_seen,
    );
    JsConflictEventsOut {
        events: events
            .into_iter()
            .map(|e| JsConflictBuiltEventOut {
                key: e.key,
                source_id: e.source_id,
                target_id: e.target_id,
                event_type: e.event_type,
                at: e.at,
                perspective: e.perspective.to_string(),
                positive_or_aided: e.positive_or_aided,
                help_idx: e.help_idx.map(|i| i as u32),
            })
            .collect(),
        pushed_seen,
    }
}

// ---------------------------------------------------------------------------
// ColdCompetitionActions N-API (`bot_competition_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsCompetitionEventMetaIn {
    pub at: f64,
    pub action: String,
    pub pvp_intent: bool,
}

#[napi(object)]
pub struct JsCompetitionSelectionOut {
    pub next_last_scan_at: f64,
    pub selected_indices: Vec<u32>,
}

#[napi(object)]
pub struct JsCompetitionApplyCheckOut {
    pub valid: bool,
    pub needs_refresh: bool,
}

#[napi(object)]
pub struct JsCompetitionRouteOut {
    pub dispatch: bool,
    pub wait_ms: f64,
}

#[napi(object)]
pub struct JsCompetitionOutcomeTagsOut {
    pub rejected_reason_key: Option<String>,
    pub pvp_rejected_key: Option<String>,
    pub pvp_suppressed_key: Option<String>,
    pub kind_counter: Option<String>,
    pub record_spot_contest: bool,
    pub pvp_completed: bool,
    pub pvp_outcome_key: Option<String>,
}

#[napi(object)]
pub struct JsSpotActivityRowOut {
    pub spot_id: String,
    pub since: f64,
    pub applied: u32,
    pub contests: u32,
    pub pvp_fights: u32,
    pub last_at: f64,
    pub last_pvp_at: Option<f64>,
}

#[napi(object)]
pub struct JsCompetitionSpotSnapshotOut {
    pub rows: Vec<JsSpotActivityRowOut>,
    pub evicted: u32,
}

#[napi]
pub fn bot_competition_select_candidates(
    events: Vec<JsCompetitionEventMetaIn>,
    forecast_at: f64,
    last_scan_at: f64,
    framed: bool,
    conflicts_enabled: bool,
    pvp_enabled: bool,
) -> JsCompetitionSelectionOut {
    let metas: Vec<CompetitionEventMeta> = events
        .into_iter()
        .map(|e| CompetitionEventMeta {
            at: e.at,
            action: e.action,
            pvp_intent: e.pvp_intent,
        })
        .collect();
    let out = competition_select_candidates(
        &metas,
        forecast_at,
        last_scan_at,
        framed,
        conflicts_enabled,
        pvp_enabled,
    );
    JsCompetitionSelectionOut {
        next_last_scan_at: out.next_last_scan_at,
        selected_indices: out.selected_indices,
    }
}

#[napi]
pub fn bot_competition_validate_apply(
    has_key: bool,
    at: f64,
    now: f64,
    actor_id: f64,
    peer_id: f64,
    action: String,
    pressure: f64,
) -> JsCompetitionApplyCheckOut {
    let out = competition_validate_apply(has_key, at, now, actor_id, peer_id, &action, pressure);
    JsCompetitionApplyCheckOut {
        valid: out.valid,
        needs_refresh: out.needs_refresh,
    }
}

#[napi]
pub fn bot_competition_route_action(
    action: String,
    any_party: bool,
    pvp_intent: bool,
    conflicts_enabled: bool,
    pvp_enabled: bool,
) -> JsCompetitionRouteOut {
    let out = competition_route_action(
        &action,
        any_party,
        pvp_intent,
        conflicts_enabled,
        pvp_enabled,
    );
    JsCompetitionRouteOut {
        dispatch: out.dispatch,
        wait_ms: out.wait_ms,
    }
}

#[napi]
pub fn bot_competition_loop_gate(
    applied: u32,
    attempted: u32,
    stopping: bool,
    can_run: bool,
    elapsed_ms: f64,
) -> bool {
    competition_loop_gate(applied, attempted, stopping, can_run, elapsed_ms)
}

#[napi]
pub fn bot_competition_mode(conflicts_enabled: bool, pvp_enabled: bool) -> String {
    competition_mode(conflicts_enabled, pvp_enabled).to_string()
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_competition_classify_outcome(
    ok: bool,
    deescalated: bool,
    pvp: bool,
    has_encounter: bool,
    action: String,
    pvp_intent: bool,
    reason: String,
    detail: String,
    pvp_reason: String,
    outcome: String,
) -> JsCompetitionOutcomeTagsOut {
    let out = competition_classify_outcome(
        ok,
        deescalated,
        pvp,
        has_encounter,
        &action,
        pvp_intent,
        &reason,
        &detail,
        &pvp_reason,
        &outcome,
    );
    JsCompetitionOutcomeTagsOut {
        rejected_reason_key: out.rejected_reason_key,
        pvp_rejected_key: out.pvp_rejected_key,
        pvp_suppressed_key: out.pvp_suppressed_key,
        kind_counter: out.kind_counter.map(|s| s.to_string()),
        record_spot_contest: out.record_spot_contest,
        pvp_completed: out.pvp_completed,
        pvp_outcome_key: out.pvp_outcome_key,
    }
}

#[napi]
pub struct NativeCompetitionSpotCache {
    inner: SpotActivityLru,
}

#[napi]
impl NativeCompetitionSpotCache {
    #[napi(constructor)]
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            inner: SpotActivityLru::new(),
        }
    }

    #[napi]
    pub fn record(&mut self, spot_id: String, now: f64, is_contest: bool, is_pvp: bool) {
        self.inner.record(&spot_id, now, is_contest, is_pvp);
    }

    #[napi]
    pub fn snapshot(&self) -> JsCompetitionSpotSnapshotOut {
        let (rows, evicted) = self.inner.snapshot();
        JsCompetitionSpotSnapshotOut {
            rows: rows
                .iter()
                .map(|r| JsSpotActivityRowOut {
                    spot_id: r.spot_id.clone(),
                    since: r.since,
                    applied: r.applied,
                    contests: r.contests,
                    pvp_fights: r.pvp_fights,
                    last_at: r.last_at,
                    last_pvp_at: r.last_pvp_at,
                })
                .collect(),
            evicted,
        }
    }
}

// ---------------------------------------------------------------------------
// EnemyMet N-API (`bot_enemy_met_*`)
// ---------------------------------------------------------------------------

#[napi(object)]
pub struct JsEnemyBotIn {
    pub character_id: f64,
    pub phase: String,
    pub activity: String,
    pub hp: f64,
    pub has_spot_id: bool,
    pub has_travel: bool,
    pub has_wait: bool,
    pub has_supply_errand: bool,
    pub has_warehouse_workflow: bool,
    pub has_market_return: bool,
    pub pvp_expires_at: f64,
    pub clan_id: f64,
    pub party_id: Option<String>,
    pub karma: f64,
    pub flag_until: f64,
    pub has_mutual_war: bool,
    pub remembered_ids: Vec<f64>,
}

#[napi(object)]
pub struct JsEnemyPlayerOut {
    pub reason: String,
    pub roll: f64,
    pub chance: f64,
}

#[napi(object)]
pub struct JsEnemyTraceOut {
    pub holder_id: f64,
    pub peer_id: f64,
    pub reason: String,
    pub outcome: String,
}

#[napi(object)]
pub struct JsEnemyMeetingOut {
    pub holder_is_arriving: bool,
    pub holder_idx: u32,
    pub peer_is_arriving: bool,
    pub peer_idx: u32,
    pub reason: String,
    pub roll: f64,
    pub chance: f64,
    pub kind: String,
}

#[napi(object)]
pub struct JsEnemyMeetRunOut {
    pub meeting: Option<JsEnemyMeetingOut>,
    pub notes: Vec<String>,
    pub traces: Vec<JsEnemyTraceOut>,
}

#[napi(object)]
pub struct JsEnemyHotCommandOut {
    pub kind: String,
    pub key: String,
    pub at: f64,
    pub reason: String,
    pub actor_id: f64,
    pub peer_id: f64,
    pub roll: f64,
    pub chance: f64,
}

fn map_enemy_state(b: JsEnemyBotIn) -> EnemyStateSpec {
    EnemyStateSpec {
        character_id: b.character_id,
        phase: b.phase,
        activity: b.activity,
        hp: b.hp,
        has_spot_id: b.has_spot_id,
        has_travel: b.has_travel,
        has_wait: b.has_wait,
        has_supply_errand: b.has_supply_errand,
        has_warehouse_workflow: b.has_warehouse_workflow,
        has_market_return: b.has_market_return,
        pvp_expires_at: b.pvp_expires_at,
        clan_id: b.clan_id,
        party_id: b.party_id,
        karma: b.karma,
        flag_until: b.flag_until,
        has_mutual_war: b.has_mutual_war,
        remembered_ids: b.remembered_ids,
    }
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_enemy_met_available(
    phase: String,
    activity: String,
    hp: f64,
    has_spot_id: bool,
    has_travel: bool,
    has_wait: bool,
    has_supply_errand: bool,
    has_warehouse_workflow: bool,
    has_market_return: bool,
    pvp_expires_at: f64,
    at: f64,
) -> bool {
    let spec = EnemyStateSpec {
        character_id: 0.0,
        phase,
        activity,
        hp,
        has_spot_id,
        has_travel,
        has_wait,
        has_supply_errand,
        has_warehouse_workflow,
        has_market_return,
        pvp_expires_at,
        clan_id: 0.0,
        party_id: None,
        karma: 0.0,
        flag_until: 0.0,
        has_mutual_war: false,
        remembered_ids: Vec::new(),
    };
    enemy_met_available(&spec, at)
}

#[napi]
pub fn bot_enemy_met_may_start(karma: f64, has_mutual_war: bool) -> bool {
    enemy_met_may_start(karma, has_mutual_war)
}

#[napi]
pub fn bot_enemy_met_player(
    env: Env,
    bot_id: f64,
    player_id: f64,
    stay: f64,
    social_chance: f64,
    social_reason: String,
    roll_fn: Option<JsFunction>,
) -> Result<Option<JsEnemyPlayerOut>> {
    let mut cb_err: Option<Error> = None;
    let out = enemy_met_player(
        bot_id,
        player_id,
        stay,
        social_chance,
        &social_reason,
        |parts| match call_roll_override(&env, roll_fn.as_ref(), parts) {
            Ok(v) => v,
            Err(e) => {
                cb_err = Some(e);
                0.0
            }
        },
    );
    if let Some(e) = cb_err {
        return Err(e);
    }
    Ok(out.map(|m| JsEnemyPlayerOut {
        reason: m.reason.to_string(),
        roll: m.roll,
        chance: m.chance,
    }))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_enemy_met_meet(
    env: Env,
    arriving: Vec<JsEnemyBotIn>,
    standing: Vec<JsEnemyBotIn>,
    spot_id_str: String,
    at: f64,
    step: f64,
    pvp_aggression: f64,
    war_fn: Option<JsFunction>,
    assess_fn: JsFunction,
    persona_fn: JsFunction,
    roll_fn: Option<JsFunction>,
) -> Result<JsEnemyMeetRunOut> {
    let arr_specs: Vec<EnemyStateSpec> = arriving.into_iter().map(map_enemy_state).collect();
    let st_specs: Vec<EnemyStateSpec> = standing.into_iter().map(map_enemy_state).collect();
    let cb_err: RefCell<Option<Error>> = RefCell::new(None);

    let (meeting, notes, traces) = enemy_met_meet(
        &arr_specs,
        &st_specs,
        &spot_id_str,
        at,
        step,
        pvp_aggression,
        |c1, c2| {
            if cb_err.borrow().is_some() {
                return false;
            }
            let Some(ref wf) = war_fn else {
                return false;
            };
            let call_res = (|| -> Result<bool> {
                let a = env.create_double(c1)?.into_unknown();
                let b = env.create_double(c2)?.into_unknown();
                let ret = wf.call(None, &[a, b])?;
                unk_to_bool(ret)
            })();
            match call_res {
                Ok(v) => v,
                Err(e) => {
                    *cb_err.borrow_mut() = Some(e);
                    false
                }
            }
        },
        |h_arr, h_idx, p_arr, p_idx| {
            if cb_err.borrow().is_some() {
                return RelationAssess::default();
            }
            let call_res = (|| -> Result<RelationAssess> {
                let a1 = env.get_boolean(h_arr)?.into_unknown();
                let a2 = env.create_int32(h_idx as i32)?.into_unknown();
                let b1 = env.get_boolean(p_arr)?.into_unknown();
                let b2 = env.create_int32(p_idx as i32)?.into_unknown();
                let ret = assess_fn.call(None, &[a1, a2, b1, b2])?;
                let obj = ret.coerce_to_object()?;
                let ready = elem_bool(&obj, 0)?;
                let affiliation = Affiliation::parse(&elem_str(&obj, 1)?);
                let has_personal = elem_bool(&obj, 2)?;
                let personal = if has_personal {
                    Some(FeelingRaw {
                        affinity: elem_f64(&obj, 3, 0.0)?,
                        trust: elem_f64(&obj, 4, 0.0)?,
                        hostility: elem_f64(&obj, 5, 0.0)?,
                        fear: elem_f64(&obj, 6, 0.0)?,
                    })
                } else {
                    None
                };
                let has_effective = elem_bool(&obj, 7)?;
                let effective = if has_effective {
                    Some(FeelingRaw {
                        affinity: elem_f64(&obj, 8, 0.0)?,
                        trust: elem_f64(&obj, 9, 0.0)?,
                        hostility: elem_f64(&obj, 10, 0.0)?,
                        fear: elem_f64(&obj, 11, 0.0)?,
                    })
                } else {
                    None
                };
                let stage = DisciplineStage::parse(&elem_str(&obj, 12)?);
                let war_mutual = elem_bool(&obj, 13)?;
                let source_clan_id = elem_f64(&obj, 14, 0.0)?;
                let target_clan_id = elem_f64(&obj, 15, 0.0)?;
                Ok(RelationAssess {
                    ready,
                    revision: 0.0,
                    affiliation,
                    source_clan_id,
                    target_clan_id,
                    disposition: String::new(),
                    personal,
                    effective,
                    self_discipline_stage: stage,
                    individual_discipline_stage: DisciplineStage::None,
                    war_mutual,
                })
            })();
            match call_res {
                Ok(v) => v,
                Err(e) => {
                    *cb_err.borrow_mut() = Some(e);
                    RelationAssess::default()
                }
            }
        },
        |h_arr, h_idx| {
            if cb_err.borrow().is_some() {
                return PersonaTraits::default();
            }
            let call_res = (|| -> Result<PersonaTraits> {
                let a1 = env.get_boolean(h_arr)?.into_unknown();
                let a2 = env.create_int32(h_idx as i32)?.into_unknown();
                let ret = persona_fn.call(None, &[a1, a2])?;
                if matches!(ret.get_type()?, ValueType::Null | ValueType::Undefined) {
                    return Ok(PersonaTraits::default());
                }
                let obj = ret.coerce_to_object()?;
                parse_traits_array(&obj, 0)
            })();
            match call_res {
                Ok(v) => v,
                Err(e) => {
                    *cb_err.borrow_mut() = Some(e);
                    PersonaTraits::default()
                }
            }
        },
        |parts| {
            if cb_err.borrow().is_some() {
                return 0.0;
            }
            match call_roll_override(&env, roll_fn.as_ref(), parts) {
                Ok(v) => v,
                Err(e) => {
                    *cb_err.borrow_mut() = Some(e);
                    0.0
                }
            }
        },
    );

    if let Some(e) = cb_err.into_inner() {
        return Err(e);
    }

    Ok(JsEnemyMeetRunOut {
        meeting: meeting.map(|m| JsEnemyMeetingOut {
            holder_is_arriving: m.holder_is_arriving,
            holder_idx: m.holder_idx as u32,
            peer_is_arriving: m.peer_is_arriving,
            peer_idx: m.peer_idx as u32,
            reason: m.reason.to_string(),
            roll: m.roll,
            chance: m.chance,
            kind: m.kind.to_string(),
        }),
        notes,
        traces: traces
            .into_iter()
            .map(|t| JsEnemyTraceOut {
                holder_id: t.holder_id,
                peer_id: t.peer_id,
                reason: t.reason.to_string(),
                outcome: t.outcome.to_string(),
            })
            .collect(),
    })
}

#[napi]
pub fn bot_enemy_met_event_key(spot_id: String, holder_id: f64, peer_id: f64, step: f64) -> String {
    enemy_met_event_key(&spot_id, holder_id, peer_id, step)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn bot_enemy_met_hot_command(
    spot_id: String,
    at: f64,
    step: f64,
    reason: String,
    holder_id: f64,
    peer_id: f64,
    roll: f64,
    chance: f64,
) -> JsEnemyHotCommandOut {
    let cmd = enemy_met_hot_command(
        &spot_id,
        at,
        step,
        &reason,
        holder_id,
        peer_id,
        roll,
        chance,
    );
    JsEnemyHotCommandOut {
        kind: cmd.kind.to_string(),
        key: cmd.key,
        at: cmd.at,
        reason: cmd.reason,
        actor_id: cmd.actor_id,
        peer_id: cmd.peer_id,
        roll: cmd.roll,
        chance: cmd.chance,
    }
}
