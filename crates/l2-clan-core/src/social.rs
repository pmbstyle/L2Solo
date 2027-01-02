//! Pure clan social reputation, half-life decay, stance hysteresis,
//! staged member discipline, bounded evidence windows, and relation retention.

use std::collections::HashSet;

use crate::{f64_cmp_asc, f64_cmp_desc, f64_key, finite_or, is_safe_integer, js_clamp, js_max, js_min};

pub const HOUR: f64 = 3_600_000.0;
pub const DAY: f64 = HOUR * 24.0;
pub const LIMIT_CHARACTER: usize = 128;
pub const LIMIT_CLAN: usize = 32;
pub const LIMIT_RECENT: usize = 256;
pub const EVIDENCE_LIMIT: usize = 8;

#[derive(Clone, Copy, Debug)]
pub struct SocialEventSpec {
    pub harm: f64,
    pub trust: f64,
    pub fear: f64,
    pub half_life: f64,
}

pub fn event_spec(event_type: &str) -> Option<SocialEventSpec> {
    match event_type {
        "mob_contested" => Some(SocialEventSpec {
            harm: 2.0,
            trust: -1.0,
            fear: 0.0,
            half_life: DAY,
        }),
        "attacked" => Some(SocialEventSpec {
            harm: 6.0,
            trust: -4.0,
            fear: 0.0,
            half_life: DAY * 3.0,
        }),
        "killed" => Some(SocialEventSpec {
            harm: 12.0,
            trust: -8.0,
            fear: 4.0,
            half_life: DAY * 7.0,
        }),
        "aided_opponent" => Some(SocialEventSpec {
            harm: 4.0,
            trust: -3.0,
            fear: 0.0,
            half_life: DAY * 3.0,
        }),
        "hunted_together" => Some(SocialEventSpec {
            harm: 0.0,
            trust: 1.0,
            fear: 0.0,
            half_life: DAY * 7.0,
        }),
        "helped_in_combat" => Some(SocialEventSpec {
            harm: -2.0,
            trust: 4.0,
            fear: 0.0,
            half_life: DAY * 7.0,
        }),
        "healed" => Some(SocialEventSpec {
            harm: -1.0,
            trust: 2.0,
            fear: 0.0,
            half_life: DAY * 7.0,
        }),
        "resurrected" => Some(SocialEventSpec {
            harm: -3.0,
            trust: 5.0,
            fear: 0.0,
            half_life: DAY * 7.0,
        }),
        "resources_received" => Some(SocialEventSpec {
            harm: -1.0,
            trust: 2.0,
            fear: 0.0,
            half_life: DAY * 7.0,
        }),
        _ => None,
    }
}

/// Share of a feeling remaining after `elapsed` ms; nothing grows before its time.
#[inline]
pub fn half_life(elapsed: f64, half_life_ms: f64) -> f64 {
    0.5_f64.powf(js_max(0.0, elapsed) / half_life_ms)
}

#[inline]
fn is_valid_episode(s: &str) -> bool {
    let len = s.len();
    (1..=96).contains(&len)
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'.' | b'-'))
}

#[inline]
fn is_valid_responsibility(s: &str) -> bool {
    matches!(
        s,
        "aggression" | "provoked" | "defense" | "unknown" | "cooperation"
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClanEvidence {
    pub episode: String,
    pub source_clan_id: f64,
    pub target_clan_id: f64,
    pub responsibility: String,
    pub significant: bool,
    pub war_revision: Option<f64>,
}

/// Validates and normalizes clan social evidence.
pub fn validate_evidence(
    episode: &str,
    source_clan_id: f64,
    target_clan_id: f64,
    responsibility: &str,
    significant: bool,
    war_revision: Option<f64>,
) -> Result<ClanEvidence, &'static str> {
    if !is_valid_episode(episode)
        || !is_valid_responsibility(responsibility)
        || !is_safe_integer(source_clan_id)
        || source_clan_id < 0.0
        || !is_safe_integer(target_clan_id)
        || target_clan_id < 0.0
    {
        return Err("clan social: invalid evidence");
    }
    if let Some(wr) = war_revision {
        if !is_safe_integer(wr) || wr <= 0.0 {
            return Err("clan social: invalid evidence");
        }
    }
    Ok(ClanEvidence {
        episode: episode.to_string(),
        source_clan_id,
        target_clan_id,
        responsibility: responsibility.to_string(),
        significant,
        war_revision: war_revision.filter(|&w| w != 0.0),
    })
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct DisciplineState {
    pub stage: String,
    pub score: f64,
    pub at: f64,
    pub stage_at: f64,
    pub last_offense_at: f64,
    pub warning_at: Option<f64>,
    pub probation_at: Option<f64>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct SocialBudget {
    pub at: f64,
    pub help: f64,
    pub harm: f64,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct SocialReason {
    #[cfg_attr(feature = "serde", serde(rename = "type"))]
    pub event_type: String,
    pub at: f64,
    pub subject: Option<f64>,
    pub witness: Option<f64>,
    pub responsibility: String,
    pub castle_id: Option<f64>,
    pub subject_clan_id: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct EvidenceEntry {
    pub episode: String,
    pub category: String,
    pub subject: Option<f64>,
    pub subject_clan_id: f64,
    pub witness: Option<f64>,
    pub at: f64,
    pub severity: f64,
    pub weight: f64,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct SocialRelation {
    pub kind: String,
    pub target_id: f64,
    pub at: f64,
    pub trust: f64,
    pub hostility: f64,
    pub fear: f64,
    pub familiarity: f64,
    pub half_life: f64,
    pub stance: Option<String>,
    pub reasons: Option<Vec<SocialReason>>,
    pub evidence: Option<Vec<EvidenceEntry>>,
    pub budget: Option<SocialBudget>,
    pub discipline: Option<DisciplineState>,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct RecentEntry {
    pub key: String,
    pub at: f64,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct SocialSnapshot {
    pub version: u32,
    pub clan_id: f64,
    pub revision: f64,
    pub replay_floor: f64,
    pub relations: Vec<SocialRelation>,
    pub recent: Vec<RecentEntry>,
}

#[derive(Clone, Debug)]
pub struct SocialEvent {
    pub key: String,
    pub kind: String,
    pub event_type: String,
    pub source_id: f64,
    pub target_id: f64,
    pub at: f64,
    pub clan: Option<ClanEvidence>,
}

#[derive(Clone, Debug, Default)]
pub struct ApplyContext {
    pub authorised_war: bool,
    pub current_target_clan_id: Option<f64>,
    pub target_leader_id: Option<f64>,
    pub leader_empathy: f64,
    pub leader_assertiveness: f64,
}

/// Decays raw relation feeling scalars from `row_at` to `at`.
#[inline]
pub fn decay_scalars(
    row_at: f64,
    half_life_ms: f64,
    trust: f64,
    hostility: f64,
    fear: f64,
    familiarity: f64,
    at: f64,
) -> (f64, f64, f64, f64) {
    let factor = half_life(at - row_at, half_life_ms);
    (
        trust * factor,
        hostility * factor,
        fear * factor,
        familiarity * factor,
    )
}

/// Evaluates staged member discipline with half-hour offense debounce and 7-day decay.
pub fn advance_discipline(
    previous: Option<&DisciplineState>,
    harm: f64,
    at: f64,
    leader_empathy: f64,
    leader_assertiveness: f64,
) -> DisciplineState {
    let mut d = match previous {
        Some(prev) => prev.clone(),
        None => DisciplineState {
            stage: "clear".to_string(),
            score: 0.0,
            at,
            stage_at: at,
            last_offense_at: 0.0,
            warning_at: None,
            probation_at: None,
            reason: None,
        },
    };
    if d.stage == "expelled" {
        return d;
    }
    d.score *= half_life(at - d.at, 7.0 * DAY);
    d.at = at;
    if harm <= 0.0 {
        d.score = js_max(0.0, d.score + js_max(-1.0, harm));
        if d.score < 3.0 && at - d.last_offense_at >= DAY {
            d.stage = "clear".to_string();
            d.stage_at = at;
        }
        return d;
    }
    if d.last_offense_at != 0.0 && at - d.last_offense_at < HOUR / 2.0 {
        return d;
    }
    d.score = js_clamp(d.score + harm, 0.0, 100.0);
    d.last_offense_at = at;
    let tolerance = 12.0 + 4.0 * (leader_empathy - leader_assertiveness);
    let old = d.stage.clone();
    if old == "clear" && d.score >= 4.0 {
        d.stage = "concern".to_string();
    } else if old == "concern" && d.score >= tolerance {
        d.stage = "warned".to_string();
    } else if old == "warned" && d.score >= tolerance + 6.0 && at - d.stage_at >= HOUR {
        d.stage = "probation".to_string();
    } else if old == "probation" && d.score >= tolerance + 12.0 && at - d.stage_at >= HOUR {
        d.stage = "expulsion_pending".to_string();
    }
    if d.stage != old {
        d.stage_at = at;
        if d.stage == "warned" {
            d.warning_at = Some(at);
        }
        if d.stage == "probation" {
            d.probation_at = Some(at);
        }
    }
    d
}

/// Decays a full `SocialRelation` to timestamp `at`.
pub fn decay_relation(row: &SocialRelation, at: f64) -> SocialRelation {
    let (trust, hostility, fear, familiarity) = decay_scalars(
        row.at,
        row.half_life,
        row.trust,
        row.hostility,
        row.fear,
        row.familiarity,
        at,
    );
    let mut out = row.clone();
    out.trust = trust;
    out.hostility = hostility;
    out.fear = fear;
    out.familiarity = familiarity;
    if let Some(ref disc) = row.discipline {
        out.discipline = Some(advance_discipline(Some(disc), 0.0, at, 0.5, 0.5));
    }
    out
}

/// Computes stance with hysteresis from already-decayed `trust` and `hostility`.
#[inline]
pub fn stance_from_decayed(
    prev_stance: Option<&str>,
    trust: f64,
    hostility: f64,
) -> &'static str {
    let hostile_gate = if prev_stance == Some("hostile") {
        18.0
    } else {
        30.0
    };
    if hostility >= hostile_gate {
        return "hostile";
    }
    let friendly_gate = if prev_stance == Some("friendly") {
        6.0
    } else {
        12.0
    };
    if trust >= friendly_gate && hostility < 10.0 {
        return "friendly";
    }
    if hostility >= 6.0 || trust <= -6.0 {
        "wary"
    } else {
        "neutral"
    }
}

/// Decays a relation to `at` and returns its stance.
pub fn stance_of_relation(row: &SocialRelation, at: f64) -> &'static str {
    let (trust, hostility, _, _) = decay_scalars(
        row.at,
        row.half_life,
        row.trust,
        row.hostility,
        row.fear,
        row.familiarity,
        at,
    );
    stance_from_decayed(row.stance.as_deref(), trust, hostility)
}

/// Keeps at most `EVIDENCE_LIMIT` newest entries per bucket (`harm` vs `help`).
pub fn trim_evidence(entries: Vec<EvidenceEntry>) -> Vec<EvidenceEntry> {
    let mut harm_count = 0usize;
    let mut help_count = 0usize;
    let mut kept = Vec::with_capacity(entries.len().min(EVIDENCE_LIMIT * 2));
    for entry in entries.into_iter().rev() {
        if entry.category == "harm" {
            if harm_count >= EVIDENCE_LIMIT {
                continue;
            }
            harm_count += 1;
        } else {
            if help_count >= EVIDENCE_LIMIT {
                continue;
            }
            help_count += 1;
        }
        kept.push(entry);
    }
    kept.reverse();
    kept
}

#[inline]
fn has_active_harm(row: &SocialRelation, at: f64) -> bool {
    row.evidence
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|e| e.category == "harm" && e.weight > 0.0 && e.at <= at && at - e.at < 3.0 * DAY)
}

/// Enforces `LIMIT_CHARACTER` (128) and `LIMIT_CLAN` (32) with discipline retention
/// and half-slot active-harm protection.
pub fn limit_relations(relations: Vec<SocialRelation>, at: f64) -> Vec<SocialRelation> {
    let now = if at.is_finite() {
        at
    } else {
        relations
            .iter()
            .fold(0.0_f64, |acc, r| js_max(acc, finite_or(r.at, 0.0)))
    };

    let mut out = Vec::with_capacity(relations.len().min(LIMIT_CHARACTER + LIMIT_CLAN));
    let mut char_rows = Vec::new();
    let mut clan_rows = Vec::new();
    for r in relations {
        if r.kind == "character" {
            char_rows.push(r);
        } else if r.kind == "clan" {
            clan_rows.push(r);
        }
    }

    for (rows, limit) in [(char_rows, LIMIT_CHARACTER), (clan_rows, LIMIT_CLAN)] {
        if rows.len() <= limit {
            out.extend(rows);
            continue;
        }
        let scored: Vec<(f64, f64)> = rows
            .iter()
            .map(|r| {
                let (trust, hostility) = if r.half_life > 0.0 {
                    let (t, h, _, _) = decay_scalars(
                        r.at,
                        r.half_life,
                        r.trust,
                        r.hostility,
                        r.fear,
                        r.familiarity,
                        now,
                    );
                    (finite_or(t, 0.0), finite_or(h, 0.0))
                } else {
                    (finite_or(r.trust, 0.0), finite_or(r.hostility, 0.0))
                };
                (hostility, js_max(trust.abs(), hostility))
            })
            .collect();

        let cmp_strength = |&a: &usize, &b: &usize| {
            f64_cmp_desc(scored[a].1, scored[b].1)
                .then_with(|| f64_cmp_desc(rows[a].at, rows[b].at))
                .then_with(|| f64_cmp_asc(rows[a].target_id, rows[b].target_id))
        };
        let cmp_harm = |&a: &usize, &b: &usize| {
            f64_cmp_desc(scored[a].0, scored[b].0)
                .then_with(|| f64_cmp_desc(scored[a].1, scored[b].1))
                .then_with(|| f64_cmp_desc(rows[a].at, rows[b].at))
                .then_with(|| f64_cmp_asc(rows[a].target_id, rows[b].target_id))
        };

        let mut disciplined: Vec<usize> = Vec::new();
        let mut free_harm: Vec<usize> = Vec::new();
        let mut free_other: Vec<usize> = Vec::new();
        for (idx, r) in rows.iter().enumerate() {
            if r.discipline.as_ref().is_some_and(|d| d.stage != "clear") {
                disciplined.push(idx);
            } else if has_active_harm(r, now) {
                free_harm.push(idx);
            } else {
                free_other.push(idx);
            }
        }

        disciplined.sort_by(cmp_strength);
        disciplined.truncate(limit);
        let remaining = limit - disciplined.len();
        let mut chosen_indices = disciplined;

        if remaining > 0 {
            free_harm.sort_by(cmp_harm);
            free_other.sort_by(cmp_strength);
            let harm_cap = remaining / 2;
            let other_cap = remaining - harm_cap;
            let kept_harm_len = free_harm.len().min(harm_cap);
            let kept_other_len = free_other.len().min(other_cap);
            chosen_indices.extend_from_slice(&free_harm[..kept_harm_len]);
            chosen_indices.extend_from_slice(&free_other[..kept_other_len]);
            let extra = remaining - kept_harm_len - kept_other_len;
            if extra > 0 {
                let mut overflow = Vec::with_capacity(extra);
                for &idx in &free_harm[kept_harm_len..] {
                    if overflow.len() >= extra {
                        break;
                    }
                    overflow.push(idx);
                }
                for &idx in &free_other[kept_other_len..] {
                    if overflow.len() >= extra {
                        break;
                    }
                    overflow.push(idx);
                }
                chosen_indices.extend(overflow);
            }
        }

        let mut slots: Vec<Option<SocialRelation>> = rows.into_iter().map(Some).collect();
        for idx in chosen_indices {
            if let Some(row) = slots[idx].take() {
                out.push(row);
            }
        }
    }

    out
}

/// Applies one character social event to a clan snapshot.
/// Returns `Ok(None)` when the event is a no-op (caller keeps exact snapshot reference).
pub fn apply_event(
    snapshot: &SocialSnapshot,
    event: &SocialEvent,
    at: f64,
    context: &ApplyContext,
) -> Option<SocialSnapshot> {
    let mut next = snapshot.clone();
    apply_event_mut(&mut next, event, at, context)?;
    Some(next)
}

/// Apply a batch to an exclusively held snapshot without cloning its
/// evidence and replay ledgers for each accepted event. Rejections are inert.
pub fn apply_event_mut(
    snapshot: &mut SocialSnapshot,
    event: &SocialEvent,
    at: f64,
    context: &ApplyContext,
) -> Option<()> {
    let fact = event.clan.as_ref()?;
    let spec = event_spec(&event.event_type)?;
    if event.kind != "character" {
        return None;
    }
    if event.at > at || event.at <= snapshot.replay_floor || event.at < at - 7.0 * DAY {
        return None;
    }
    let key = format!(
        "{}:{}",
        event.key,
        crate::raid_failure::format_js_number(snapshot.clan_id)
    );
    if snapshot.recent.iter().any(|r| r.key == key) {
        return None;
    }
    let own = snapshot.clan_id == fact.target_clan_id;
    let observed = snapshot.clan_id == fact.source_clan_id;
    if !own && !observed {
        return None;
    }
    let positive = spec.trust > 0.0;
    if !positive && context.authorised_war {
        return None;
    }
    if event.event_type == "aided_opponent" && !fact.significant {
        return None;
    }
    if positive && event.event_type != "hunted_together" && !fact.significant {
        return None;
    }
    let factor = if positive {
        1.0
    } else if fact.responsibility == "aggression" {
        1.0
    } else if fact.responsibility == "provoked" {
        0.4
    } else {
        0.0
    };
    if factor == 0.0 {
        return None;
    }

    let clan_id = snapshot.clan_id;
    let next = snapshot;
    let category = if positive { "help" } else { "harm" };

    let update = |relations: &mut Vec<SocialRelation>,
                  kind: &str,
                  target_id: f64,
                  scale: f64,
                  internal: bool| {
        let old_idx = relations
            .iter()
            .position(|r| r.kind == kind && r.target_id == target_id);
        let old_at = old_idx.map(|i| relations[i].at).unwrap_or(0.0);
        let clock = js_max(event.at, old_at);
        let mut r = match old_idx {
            Some(i) => decay_relation(&relations[i], clock),
            None => SocialRelation {
                kind: kind.to_string(),
                target_id,
                at: clock,
                trust: 0.0,
                hostility: 0.0,
                fear: 0.0,
                familiarity: 0.0,
                half_life: spec.half_life,
                stance: None,
                reasons: Some(Vec::new()),
                evidence: Some(Vec::new()),
                budget: None,
                discipline: None,
            },
        };

        let mut evs: Vec<EvidenceEntry> = r
            .evidence
            .take()
            .unwrap_or_default()
            .into_iter()
            .filter(|e| clock - e.at < 3.0 * DAY)
            .collect();

        let prior_idx = evs
            .iter()
            .position(|e| e.episode == fact.episode && e.category == category);
        let severity = js_max(js_max(spec.harm, spec.trust), 0.0);
        let increment = match prior_idx {
            Some(pi) => js_max(0.0, severity - evs[pi].severity),
            None => severity,
        };
        let same_subject = evs.iter().any(|e| {
            e.category == category
                && e.subject == Some(event.target_id)
                && clock - e.at < HOUR
        });
        let repetition = if prior_idx.is_none() && same_subject {
            0.25
        } else {
            1.0
        };

        let need_new_budget = match &r.budget {
            None => true,
            Some(b) => clock - b.at >= DAY,
        };
        if need_new_budget {
            r.budget = Some(SocialBudget {
                at: clock,
                help: 0.0,
                harm: 0.0,
            });
        }
        let budget = r.budget.as_mut().unwrap();
        let used_budget = if positive { budget.help } else { budget.harm };
        let cap = if positive { 6.0 } else { 24.0 };
        let credit = js_min(
            increment * factor * scale * repetition,
            js_max(0.0, cap - used_budget),
        );
        if positive {
            budget.help += credit;
        } else {
            budget.harm += credit;
        }
        r.at = clock;
        if let Some(pi) = prior_idx {
            evs[pi].severity = js_max(evs[pi].severity, severity);
            evs[pi].weight += credit;
        } else if credit > 0.0 {
            evs.push(EvidenceEntry {
                episode: fact.episode.clone(),
                category: category.to_string(),
                subject: Some(event.target_id),
                subject_clan_id: fact.target_clan_id,
                witness: Some(event.source_id),
                at: event.at,
                severity,
                weight: credit,
            });
        }
        r.evidence = Some(trim_evidence(evs));

        if credit == 0.0 || credit.is_nan() {
            if let Some(i) = old_idx {
                relations[i] = r;
            }
            return;
        }

        let amount = credit / severity;
        r.trust = js_clamp(r.trust + spec.trust * amount, -100.0, 100.0);
        r.hostility = js_clamp(r.hostility + spec.harm * amount, 0.0, 100.0);
        r.fear = js_clamp(r.fear + spec.fear * amount, 0.0, 100.0);
        r.familiarity = js_clamp(r.familiarity + amount, 0.0, 100.0);
        r.at = clock;
        r.half_life = js_max(r.half_life, spec.half_life);
        let mut reasons = r.reasons.take().unwrap_or_default();
        reasons.insert(
            0,
            SocialReason {
                event_type: event.event_type.clone(),
                at: event.at,
                subject: Some(event.target_id),
                witness: Some(event.source_id),
                responsibility: fact.responsibility.clone(),
                castle_id: None,
                subject_clan_id: None,
            },
        );
        reasons.truncate(3);
        r.reasons = Some(reasons);
        r.stance = Some(stance_of_relation(&r, clock).to_string());
        if internal
            && (context.current_target_clan_id.is_none()
                || context.current_target_clan_id == Some(clan_id))
        {
            let mut disc = advance_discipline(
                r.discipline.as_ref(),
                if positive { -credit } else { credit },
                event.at,
                context.leader_empathy,
                context.leader_assertiveness,
            );
            disc.reason = Some(event.event_type.clone());
            r.discipline = Some(disc);
        }
        if let Some(i) = old_idx {
            relations[i] = r;
        } else {
            relations.push(r);
        }
    };

    if observed {
        update(&mut next.relations, "character", event.target_id, 1.0, own);
    }
    if own && !observed {
        update(
            &mut next.relations,
            "character",
            event.target_id,
            if positive { 0.5 } else { 1.0 },
            true,
        );
    }
    if observed && fact.target_clan_id != 0.0 && fact.target_clan_id != clan_id {
        let mut subjects: HashSet<Option<u64>> = HashSet::new();
        let mut episodes: HashSet<&str> = HashSet::new();
        for rel in &next.relations {
            if rel.kind != "character" {
                continue;
            }
            for ev in rel.evidence.as_deref().unwrap_or(&[]) {
                if ev.category == category
                    && event.at - ev.at < 3.0 * DAY
                    && ev.subject_clan_id == fact.target_clan_id
                {
                    subjects.insert(ev.subject.map(f64_key));
                    episodes.insert(ev.episode.as_str());
                }
            }
        }
        if (subjects.len() >= 2 && episodes.len() >= 2)
            || context.target_leader_id == Some(event.target_id)
        {
            update(
                &mut next.relations,
                "clan",
                fact.target_clan_id,
                0.35,
                false,
            );
        }
    }

    next.relations = limit_relations(std::mem::take(&mut next.relations), at);
    next.recent.push(RecentEntry { key, at: event.at });
    next.recent.sort_by(|a, b| f64_cmp_desc(a.at, b.at));
    for evicted in next.recent.iter().skip(LIMIT_RECENT) {
        next.replay_floor = js_max(next.replay_floor, evicted.at);
    }
    next.recent.truncate(LIMIT_RECENT);
    next.recent.retain(|r| r.at > next.replay_floor);
    next.revision += 1.0;
    Some(())
}

/// Records a castle siege assault in clan social memory.
pub fn apply_castle_assault(
    snapshot: &SocialSnapshot,
    attacker: f64,
    owner: f64,
    castle_id: f64,
    starts_at: f64,
    at: f64,
) -> SocialSnapshot {
    let defending = snapshot.clan_id == owner;
    let target_id = if defending { attacker } else { owner };
    let old_idx = snapshot
        .relations
        .iter()
        .position(|r| r.kind == "clan" && r.target_id == target_id);
    let old_at = old_idx.map(|i| snapshot.relations[i].at).unwrap_or(0.0);
    let clock = js_max(at, old_at);
    let mut row = match old_idx {
        Some(i) => decay_relation(&snapshot.relations[i], clock),
        None => SocialRelation {
            kind: "clan".to_string(),
            target_id,
            at: clock,
            trust: 0.0,
            hostility: 0.0,
            fear: 0.0,
            familiarity: 0.0,
            half_life: 0.0,
            stance: None,
            reasons: None,
            evidence: None,
            budget: None,
            discipline: None,
        },
    };
    let harm = if defending { 24.0 } else { 12.0 };
    row.at = clock;
    row.half_life = js_max(finite_or(row.half_life, 0.0), 7.0 * DAY);
    row.trust = js_clamp(row.trust - harm / 2.0, -100.0, 100.0);
    row.hostility = js_clamp(row.hostility + harm, 0.0, 100.0);
    row.familiarity = js_clamp(row.familiarity + 1.0, 0.0, 100.0);
    let mut reasons = row.reasons.take().unwrap_or_default();
    reasons.insert(
        0,
        SocialReason {
            event_type: "castle_assault".to_string(),
            at,
            subject: None,
            witness: None,
            responsibility: if defending {
                "aggression".to_string()
            } else {
                "defense".to_string()
            },
            castle_id: Some(castle_id),
            subject_clan_id: Some(target_id),
        },
    );
    reasons.truncate(3);
    row.reasons = Some(reasons);
    if defending {
        let mut evs = row.evidence.take().unwrap_or_default();
        let episode = format!(
            "siege:{}:{}:{}:{}",
            crate::raid_failure::format_js_number(castle_id),
            crate::raid_failure::format_js_number(starts_at),
            crate::raid_failure::format_js_number(attacker),
            crate::raid_failure::format_js_number(owner),
        );
        evs.push(EvidenceEntry {
            episode,
            category: "harm".to_string(),
            subject: None,
            subject_clan_id: attacker,
            witness: None,
            at,
            severity: harm,
            weight: harm,
        });
        row.evidence = Some(trim_evidence(evs));
    }
    row.stance = Some(stance_of_relation(&row, clock).to_string());

    let mut relations = Vec::with_capacity(snapshot.relations.len() + 1);
    for (idx, r) in snapshot.relations.iter().enumerate() {
        if Some(idx) != old_idx {
            relations.push(r.clone());
        }
    }
    relations.push(row);

    SocialSnapshot {
        version: snapshot.version,
        clan_id: snapshot.clan_id,
        revision: snapshot.revision + 1.0,
        replay_floor: snapshot.replay_floor,
        relations: limit_relations(relations, at),
        recent: snapshot.recent.clone(),
    }
}

/// Computes blended effective `(trust, hostility, fear)` from personal, individual,
/// collective, and impression signals.
#[allow(clippy::too_many_arguments)]
pub fn blend_assess_feelings(
    p_trust: f64,
    p_hostility: f64,
    p_fear: f64,
    ind_trust: f64,
    ind_hostility: f64,
    ind_fear: f64,
    col_trust: f64,
    col_hostility: f64,
    col_fear: f64,
    imp_trust: f64,
    imp_hostility: f64,
    imp_fear: f64,
) -> (f64, f64, f64) {
    let nz = |v: f64| if v.is_nan() { 0.0 } else { v };
    let weight = if p_trust >= 5.0 { 0.2 } else { 0.5 };
    let agg_trust = js_clamp(nz(ind_trust) + nz(col_trust) + nz(imp_trust), -100.0, 100.0);
    let agg_hostility = js_clamp(
        nz(ind_hostility) + nz(col_hostility) + nz(imp_hostility),
        0.0,
        100.0,
    );
    let agg_fear = js_clamp(nz(ind_fear) + nz(col_fear) + nz(imp_fear), 0.0, 100.0);
    (
        js_clamp(nz(p_trust) + agg_trust * weight, -100.0, 100.0),
        js_clamp(nz(p_hostility) + agg_hostility * weight, 0.0, 100.0),
        js_clamp(nz(p_fear) + agg_fear * weight, 0.0, 100.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_snap(clan_id: f64) -> SocialSnapshot {
        SocialSnapshot {
            version: 1,
            clan_id,
            revision: 0.0,
            replay_floor: -1.0,
            relations: Vec::new(),
            recent: Vec::new(),
        }
    }

    #[test]
    fn half_life_and_discipline_exact_values() {
        let t = 2_000_000_000_000.0;
        let (tr, ho, fe, fa) = decay_scalars(t, 3.0 * DAY, 8.0, 6.0, 4.0, 2.0, t + 5.0 * DAY);
        assert_eq!(tr, 2.5198420997897464);
        assert_eq!(ho, 1.8898815748423097);
        assert_eq!(fe, 1.2599210498948732);
        assert_eq!(fa, 0.6299605249474366);

        let concern = DisciplineState {
            stage: "concern".to_string(),
            score: 8.0,
            at: t,
            stage_at: t,
            last_offense_at: t,
            warning_at: None,
            probation_at: None,
            reason: None,
        };
        let later = advance_discipline(Some(&concern), 0.0, t + 10.0 * DAY, 0.5, 0.5);
        assert_eq!(later.score, 2.971988578273897);
        assert_eq!(later.stage, "clear");
    }

    #[test]
    fn collective_attribution_requires_two_actors_and_episodes() {
        let base = 1_700_000_000_000.0;
        let ctx = ApplyContext {
            leader_empathy: 0.5,
            leader_assertiveness: 0.5,
            ..Default::default()
        };
        let mut s = empty_snap(20.0);
        for i in 0..5 {
            let ev = SocialEvent {
                key: format!("e:{i}"),
                kind: "character".to_string(),
                event_type: "attacked".to_string(),
                source_id: 3.0,
                target_id: 2.0,
                at: base + (i as f64) * 2.0 * HOUR,
                clan: Some(
                    validate_evidence(&format!("ep:{i}"), 20.0, 10.0, "aggression", true, None)
                        .unwrap(),
                ),
            };
            s = apply_event(&s, &ev, ev.at, &ctx).unwrap();
        }
        assert!(!s.relations.iter().any(|r| r.kind == "clan"));

        let ev2 = SocialEvent {
            key: "e:5".to_string(),
            kind: "character".to_string(),
            event_type: "attacked".to_string(),
            source_id: 4.0,
            target_id: 1.0,
            at: base + 10.0 * HOUR,
            clan: Some(validate_evidence("ep:5", 20.0, 10.0, "aggression", true, None).unwrap()),
        };
        s = apply_event(&s, &ev2, ev2.at, &ctx).unwrap();
        assert!(s
            .relations
            .iter()
            .any(|r| r.kind == "clan" && r.target_id == 10.0));
    }

    #[test]
    fn castle_assault_preserves_help_window() {
        let base = 1_700_000_000_000.0;
        let mut s = empty_snap(20.0);
        let ctx = ApplyContext {
            target_leader_id: Some(401.0),
            leader_empathy: 0.5,
            leader_assertiveness: 0.5,
            ..Default::default()
        };
        for i in 0..8 {
            let t = base + (i as f64) * 2.0 * HOUR;
            let ev = SocialEvent {
                key: format!("h:{i}"),
                kind: "character".to_string(),
                event_type: "hunted_together".to_string(),
                source_id: 3.0,
                target_id: 401.0,
                at: t,
                clan: Some(
                    validate_evidence(&format!("hep:{i}"), 20.0, 10.0, "cooperation", false, None)
                        .unwrap(),
                ),
            };
            s = apply_event(&s, &ev, t, &ctx).unwrap();
        }
        let s2 = apply_castle_assault(&s, 10.0, 20.0, 1.0, base, base + 18.0 * HOUR);
        let clan_row = s2
            .relations
            .iter()
            .find(|r| r.kind == "clan" && r.target_id == 10.0)
            .unwrap();
        let evs = clan_row.evidence.as_deref().unwrap_or(&[]);
        assert_eq!(evs.iter().filter(|e| e.category == "harm").count(), 1);
        assert_eq!(evs.iter().filter(|e| e.category == "help").count(), 8);
    }
}
