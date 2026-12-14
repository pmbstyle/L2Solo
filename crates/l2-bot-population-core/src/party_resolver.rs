//! Pure-safe Rust domain kernels for background party resolution and party hunt mana/music.

use crate::{clamp, f64_cmp_asc, f64_cmp_desc, js_max, js_min, js_round};

pub const RAID_RESOLVE_INTERVAL_MS: f64 = 15_000.0;
pub const PARTY_RESOLVE_MIN_MS: f64 = 45_000.0;
pub const PARTY_RESOLVE_SPREAD_MS: f64 = 90_000.0;
pub const PARTY_RESOLVE_MAX_MS: f64 = PARTY_RESOLVE_MIN_MS + PARTY_RESOLVE_SPREAD_MS;

#[derive(Debug, Clone)]
struct ScoredMusic {
    index: u32,
    value: f64,
    self_id: f64,
}

/// Score a single song/dance effect name for the current party composition.
pub fn score_music_effect(
    effect: &str,
    physical: f64,
    casters: f64,
    mages: f64,
    size: f64,
    undead: bool,
) -> f64 {
    match effect {
        "dance_of_concentration" => 3.0 * casters,
        "dance_of_mystic" => 3.0 * mages,
        "dance_of_siren" => 2.0 * mages,
        "dance_of_light" => {
            if undead {
                4.0 * physical
            } else {
                0.0
            }
        }
        "dance_of_fury" => 3.0 * physical,
        "dance_of_warrior" => 2.0 * physical,
        "dance_of_fire" => 1.5 * physical,
        "dance_of_vampire" => physical,
        "song_of_meditation" => 3.0 * casters,
        "song_of_renewal" => 2.0 * casters,
        "song_of_champion" => 2.0 * physical,
        "song_of_hunter" => 3.0 * physical,
        "song_of_earth" => size,
        "song_of_vitality" => 0.9 * size,
        "song_of_life" => 0.5 * size,
        _ => 0.0,
    }
}

/// Select up to 2 highest-scoring music skills for a musician, tie-breaking by `self_id` ascending.
pub fn select_party_music(
    effects: &[String],
    self_ids: &[f64],
    physical: f64,
    casters: f64,
    mages: f64,
    undead: bool,
) -> Vec<u32> {
    if effects.is_empty() {
        return Vec::new();
    }
    let size = physical + casters;
    let mut scored: Vec<ScoredMusic> = Vec::new();
    for (idx, effect) in effects.iter().enumerate() {
        let value = score_music_effect(effect.as_str(), physical, casters, mages, size, undead);
        if value > 0.0 {
            let self_id = self_ids.get(idx).copied().unwrap_or(f64::NAN);
            scored.push(ScoredMusic {
                index: idx as u32,
                value,
                self_id,
            });
        }
    }
    scored.sort_by(|a, b| {
        f64_cmp_desc(a.value, b.value).then_with(|| f64_cmp_asc(a.self_id, b.self_id))
    });
    scored.truncate(2);
    scored.into_iter().map(|s| s.index).collect()
}

#[inline]
fn js_or(primary: f64, fallback: f64) -> f64 {
    if primary != 0.0 && !primary.is_nan() {
        primary
    } else {
        fallback
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemberVitals {
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
}

/// Exact parity for `memberVitals(state)` in `BackgroundPartyResolver.js`.
pub fn resolve_member_vitals(
    level: f64,
    hp: Option<f64>,
    max_hp: f64,
    hp_or: f64,
    mp: Option<f64>,
    max_mp: f64,
    mp_or: f64,
) -> MemberVitals {
    let lv = js_or(level, 1.0);
    let resolved_max_hp = js_or(max_hp, js_or(hp_or, 100.0 + lv * 35.0));
    let resolved_max_mp = js_or(max_mp, js_or(mp_or, 50.0 + lv * 18.0));
    MemberVitals {
        hp: hp.unwrap_or(resolved_max_hp),
        max_hp: resolved_max_hp,
        mp: mp.unwrap_or(resolved_max_mp),
        max_mp: resolved_max_mp,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundStart {
    pub start: f64,
    pub budget_ms: f64,
}

pub fn compute_round_start(timestamp: f64, elapsed_ms: f64, living_since: &[f64]) -> RoundStart {
    let clamped = js_min(js_max(0.0, elapsed_ms), PARTY_RESOLVE_MAX_MS);
    let mut start = timestamp - clamped;
    for &since in living_since {
        start = js_max(start, since);
    }
    RoundStart {
        start,
        budget_ms: timestamp - start,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundBudget {
    pub fights: f64,
    pub actions: f64,
    pub share_mobs: f64,
}

pub fn compute_round_budget(
    budget_ms: f64,
    walk_ms: f64,
    share: Option<f64>,
    member_count: u32,
    same_spot: bool,
    carry: f64,
) -> RoundBudget {
    let denom = js_max(1.0, walk_ms);
    let fights = (budget_ms / denom).ceil() + 1.0;
    let actions = fights * 48.0;
    let share_mobs = match share {
        None => f64::INFINITY,
        Some(s) => {
            let carry_add = if same_spot && carry != 0.0 && !carry.is_nan() {
                carry
            } else {
                0.0
            };
            s * (member_count as f64) + carry_add
        }
    };
    RoundBudget {
        fights,
        actions,
        share_mobs,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssemblyAssessment {
    pub absent: Vec<f64>,
    pub has_assembly_absent: bool,
    pub whole: bool,
    pub note: &'static str,
    pub note_end_moved: bool,
    pub next_resolve_at: Option<f64>,
    pub member_next_resolve_at: f64,
    pub assembly_at: Option<f64>,
}

pub fn assess_assembly(
    spot_raid_boss: bool,
    member_ids: &[f64],
    wait_at: Option<f64>,
    wait_absent: &[f64],
    before_assembly_at: f64,
    timestamp: f64,
    short: bool,
) -> AssemblyAssessment {
    let valid_wait_at = wait_at.filter(|&v| v != 0.0 && !v.is_nan());
    let absent: Vec<f64> = if valid_wait_at.is_some() {
        Vec::new()
    } else if !short && !wait_absent.is_empty() {
        wait_absent.to_vec()
    } else {
        member_ids.to_vec()
    };
    let whole = !absent.is_empty() && (absent.len() == member_ids.len() || spot_raid_boss);
    let (note, note_end_moved) = if valid_wait_at.is_some() {
        let moved =
            before_assembly_at != 0.0 && !before_assembly_at.is_nan() && before_assembly_at <= timestamp;
        ("party:assembly:wait", moved)
    } else if short || !wait_absent.is_empty() {
        ("party:assembly:failed", false)
    } else {
        ("party:assembly:stuck", false)
    };
    let next_resolve_at = valid_wait_at.or(if whole { None } else { Some(timestamp + 1000.0) });
    let member_next_resolve_at = next_resolve_at.unwrap_or(timestamp + 1000.0);
    let has_assembly_absent = !absent.is_empty() && !whole;
    AssemblyAssessment {
        absent,
        has_assembly_absent,
        whole,
        note,
        note_end_moved,
        next_resolve_at,
        member_next_resolve_at,
        assembly_at: valid_wait_at,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RaidFlags {
    pub raid_objective: bool,
    pub raid_combat_active: bool,
}

pub fn compute_raid_flags(
    spot_raid_boss: bool,
    spot_boss_id: Option<f64>,
    objective_source_kind: &str,
    objective_boss_id: Option<f64>,
    raid_encounter_status: &str,
    has_raid_encounter_inner: bool,
) -> RaidFlags {
    let boss_match = match (spot_boss_id, objective_boss_id) {
        (Some(s), Some(o)) => !s.is_nan() && !o.is_nan() && s == o,
        _ => false,
    };
    let raid_objective = spot_raid_boss && objective_source_kind == "raid" && boss_match;
    let raid_combat_active =
        raid_objective && raid_encounter_status == "active" && has_raid_encounter_inner;
    RaidFlags {
        raid_objective,
        raid_combat_active,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AdmissionAction {
    Proceed,
    Recheck,
    Assembling,
    CancelDissolved,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AdmissionGate {
    pub action: AdmissionAction,
    pub reason: String,
    pub recovering_assembly: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate_admission_gate(
    marked: bool,
    admission_ok: bool,
    admission_held: bool,
    admission_reason: Option<&str>,
    in_cancel_reasons: bool,
    any_member_resting: bool,
    has_raid_encounter_inner: bool,
    raid_encounter_status: &str,
    roster_recheck: &str,
    has_wait_at: bool,
) -> AdmissionGate {
    if !marked {
        return AdmissionGate {
            action: AdmissionAction::Proceed,
            reason: String::new(),
            recovering_assembly: false,
        };
    }
    let recovering_assembly = admission_reason == Some("party_assembling")
        && any_member_resting
        && !has_raid_encounter_inner;
    let blocked = (!admission_ok && !recovering_assembly)
        || (!admission_held && raid_encounter_status == "defeated");
    if !blocked {
        return AdmissionGate {
            action: AdmissionAction::Proceed,
            reason: String::new(),
            recovering_assembly,
        };
    }
    let reason = admission_reason
        .filter(|s| !s.is_empty())
        .unwrap_or("raid_roster_not_opened")
        .to_string();
    if in_cancel_reasons {
        return AdmissionGate {
            action: AdmissionAction::CancelDissolved,
            reason,
            recovering_assembly,
        };
    }
    if reason != "party_assembling"
        && reason != "raid_roster_incomplete"
        && roster_recheck != reason
        && !has_wait_at
    {
        return AdmissionGate {
            action: AdmissionAction::Recheck,
            reason,
            recovering_assembly,
        };
    }
    AdmissionGate {
        action: AdmissionAction::Assembling,
        reason,
        recovering_assembly,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SyncRestResult {
    pub resting_count: u32,
    pub is_resting: bool,
    pub next_rest_until: Option<f64>,
    pub next_resolve_at: f64,
    pub cohesion: f64,
    pub risk: f64,
    pub rests: f64,
    pub debug_activity: &'static str,
}

#[allow(clippy::too_many_arguments)]
pub fn compute_sync_rest(
    member_activities: &[String],
    member_rest_untils: &[f64],
    timestamp: f64,
    signs_denied: bool,
    raid_objective: bool,
    party_cohesion: f64,
    party_risk: f64,
    party_rests: f64,
) -> SyncRestResult {
    let mut resting_count: u32 = 0;
    for activity in member_activities {
        if activity == "resting" {
            resting_count += 1;
        }
    }
    let is_resting = resting_count > 0;
    let next_rest_until = if is_resting {
        let mut max_until = 0.0_f64;
        for &u in member_rest_untils {
            let v = if u.is_nan() { 0.0 } else { u };
            max_until = js_max(max_until, v);
        }
        Some(max_until)
    } else {
        None
    };
    let next_resolve_at = if let Some(ru) = next_rest_until {
        ru
    } else {
        let offset = if signs_denied {
            1000.0
        } else if raid_objective {
            RAID_RESOLVE_INTERVAL_MS
        } else {
            45_000.0
        };
        timestamp + offset
    };
    SyncRestResult {
        resting_count,
        is_resting,
        next_rest_until,
        next_resolve_at,
        cohesion: js_or(party_cohesion, 0.65),
        risk: js_or(party_risk, 0.25),
        rests: (if party_rests.is_nan() { 0.0 } else { party_rests }) + 1.0,
        debug_activity: if is_resting { "resting" } else { "recovered" },
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AssemblyGateAction {
    Proceed,
    Assembling,
    NativeWait,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssemblyGateResult {
    pub action: AssemblyGateAction,
    pub reason: String,
    pub short: bool,
    pub next_resolve_at: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate_assembly_gate(
    raid: bool,
    admission_held: bool,
    has_clan_goal_key: bool,
    member_count: u32,
    min_party_size: f64,
    raid_comp_ready: bool,
    raid_comp_reason: &str,
    assembly_ready: bool,
    opportunistic_raid: bool,
    is_grand_boss: bool,
    expires_at: f64,
    timestamp: f64,
) -> AssemblyGateResult {
    let min_size = js_max(2.0, js_or(min_party_size, 3.0));
    let understaffed = !admission_held && has_clan_goal_key && (member_count as f64) < min_size;
    let raid_roster_incomplete = raid && !admission_held && !raid_comp_ready;
    if understaffed || raid_roster_incomplete || !assembly_ready {
        let reason = if understaffed {
            "clan_party_understaffed".to_string()
        } else if raid_roster_incomplete {
            raid_comp_reason.to_string()
        } else {
            "party_assembling".to_string()
        };
        return AssemblyGateResult {
            action: AssemblyGateAction::Assembling,
            reason,
            short: understaffed || raid_roster_incomplete,
            next_resolve_at: 0.0,
        };
    }
    if opportunistic_raid || is_grand_boss {
        let next_resolve_at = if expires_at > timestamp {
            expires_at
        } else {
            timestamp + 10_000.0
        };
        return AssemblyGateResult {
            action: AssemblyGateAction::NativeWait,
            reason: "raid_wait_native_activation".to_string(),
            short: false,
            next_resolve_at,
        };
    }
    AssemblyGateResult {
        action: AssemblyGateAction::Proceed,
        reason: String::new(),
        short: false,
        next_resolve_at: 0.0,
    }
}

#[derive(Debug, Clone)]
pub struct MemberFinalizeInput {
    pub character_id: f64,
    pub initial_hp: f64,
    pub initial_deaths: f64,
    pub level: f64,
    pub has_resolved_vitals: bool,
    pub resolved_max_hp: Option<f64>,
    pub resolved_hp_or: f64,
    pub resolved_max_mp: Option<f64>,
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

#[derive(Debug, Clone, PartialEq)]
pub struct MemberFinalizeOutput {
    pub hp: f64,
    pub max_hp: Option<f64>,
    pub mp: f64,
    pub max_mp: Option<f64>,
    pub activity: String,
    pub newly_dead: bool,
    pub death_count: f64,
    pub clear_cold_combat: bool,
    pub next_resolve_at: f64,
}

#[derive(Debug, Clone)]
pub struct FinalizeRoundInput {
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
    pub members: Vec<MemberFinalizeInput>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FinalizeRoundOutput {
    pub raid_next_resolve_at: f64,
    pub party_roster: String,
    pub member_outputs: Vec<MemberFinalizeOutput>,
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
    pub party_hunt_weight: u32,
    pub unhuntable: bool,
}

pub fn finalize_round(input: &FinalizeRoundInput) -> FinalizeRoundOutput {
    let raid_step = if input.raid_action_bound {
        js_max(1000.0, js_min(RAID_RESOLVE_INTERVAL_MS, input.combat_ms))
    } else {
        RAID_RESOLVE_INTERVAL_MS
    };
    let raid_next_resolve_at = (input.timestamp + raid_step).ceil();

    let mut sorted_ids: Vec<f64> = input.members.iter().map(|m| m.character_id).collect();
    sorted_ids.sort_by(|&a, &b| f64_cmp_asc(a, b));
    let party_roster = sorted_ids
        .into_iter()
        .map(crate::format_js_number)
        .collect::<Vec<_>>()
        .join(",");

    let mut deaths = 0.0_f64;
    let mut resting = 0.0_f64;
    let mut drops_rolled = 0.0_f64;
    let mut drops_awarded = 0.0_f64;
    let mut member_outputs = Vec::with_capacity(input.members.len());

    let ended_is_some = input.ended.as_deref().is_some_and(|s| !s.is_empty());

    for m in &input.members {
        drops_rolled += m.drops_rolled;
        drops_awarded += m.drops_awarded;

        if m.is_helper_recovery {
            member_outputs.push(MemberFinalizeOutput {
                hp: 0.0,
                max_hp: Some(0.0),
                mp: 0.0,
                max_mp: Some(0.0),
                activity: String::new(),
                newly_dead: false,
                death_count: m.initial_deaths,
                clear_cold_combat: false,
                next_resolve_at: 0.0,
            });
            continue;
        }

        let (raw_hp, max_hp, raw_mp, max_mp) = if m.has_resolved_vitals {
            (
                m.resolved_hp_or,
                m.resolved_max_hp,
                m.resolved_mp_or,
                m.resolved_max_mp,
            )
        } else {
            let v = resolve_member_vitals(
                m.level,
                m.fallback_hp,
                m.fallback_max_hp,
                m.fallback_hp_or,
                m.fallback_mp,
                m.fallback_max_mp,
                m.fallback_mp_or,
            );
            (v.hp, Some(v.max_hp), v.mp, Some(v.max_mp))
        };
        let hp = js_max(0.0, raw_hp);
        let mp = js_max(0.0, raw_mp);
        let mut activity = "grouped".to_string();
        let mut newly_dead = false;
        let mut death_count = if m.initial_deaths.is_nan() {
            0.0
        } else {
            m.initial_deaths
        };
        let mut clear_cold_combat = false;

        if hp <= 0.0 {
            activity = "dead".to_string();
            clear_cold_combat = true;
            if m.initial_hp > 0.0 {
                newly_dead = true;
                death_count += 1.0;
                deaths += 1.0;
            }
        } else if !input.pending_fight && m.needs_rest {
            activity = "resting".to_string();
            resting += 1.0;
        }

        let next_resolve_at = if input.raid {
            raid_next_resolve_at
        } else if ended_is_some {
            input.done_at
        } else {
            input.done_at
                + PARTY_RESOLVE_MIN_MS
                + js_round(m.rng_roll * PARTY_RESOLVE_SPREAD_MS)
        };

        member_outputs.push(MemberFinalizeOutput {
            hp,
            max_hp,
            mp,
            max_mp,
            activity,
            newly_dead,
            death_count,
            clear_cold_combat,
            next_resolve_at,
        });
    }

    let mut fights = input.fights;
    let mut losses = input.losses;
    if input.raid_failed {
        fights += 1.0;
        losses += 1.0;
    }

    let cohesion_delta = if fights == 0.0 {
        0.0
    } else if input.wins >= losses {
        0.015
    } else {
        -0.035
    };
    let risk_delta = if fights == 0.0 {
        0.0
    } else if deaths > 0.0 {
        0.05
    } else if losses > input.wins {
        0.02
    } else {
        -0.01
    };

    let cohesion = clamp(js_or(input.party_cohesion, 0.65) + cohesion_delta, 0.1, 1.0);
    let risk = clamp(js_or(input.party_risk, 0.25) + risk_delta, 0.05, 0.95);

    let cold_share_carry = if input.round_has_share {
        let left = input.round_share_mobs - input.mobs_killed;
        let frac = if left < 0.0 { left } else { left % 1.0 };
        Some(js_round(frac * 1000.0) / 1000.0)
    } else {
        None
    };

    let dissolved = input.raid_failed || input.raid_defeated;
    let party_break_reason = if input.raid_failed {
        Some("raid_failed".to_string())
    } else if input.raid_defeated {
        Some("raid_defeated".to_string())
    } else {
        None
    };

    let party_rest_until = input.rest_until.filter(|&v| v != 0.0 && !v.is_nan());

    let unhuntable = !input.raid
        && input.attempted_fights == 0.0
        && input.avoided_reason.as_deref().is_some_and(|s| !s.is_empty());

    FinalizeRoundOutput {
        raid_next_resolve_at,
        party_roster,
        member_outputs,
        fights,
        wins: input.wins,
        losses,
        deaths,
        resting,
        drops_rolled,
        drops_awarded,
        cohesion,
        risk,
        cold_share_carry,
        fights_resolved: input.party_fights_resolved + fights,
        fights_won: input.party_fights_won + input.wins,
        party_deaths_total: input.party_deaths + deaths,
        party_rests_total: input.party_rests + resting,
        dissolved,
        party_break_reason,
        party_rest_until,
        party_hunt_weight: if input.wins >= 6.0 { 3 } else { 2 },
        unhuntable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn music_scores_and_tie_breaks_by_self_id() {
        let effects = vec![
            "song_of_earth".to_string(),
            "dance_of_warrior".to_string(),
            "dance_of_fury".to_string(),
            "song_of_hunter".to_string(),
            "dance_of_light".to_string(),
        ];
        let self_ids = vec![271.0, 275.0, 274.0, 269.0, 277.0];
        // physical = 2, casters = 0, undead = false -> dance_of_light=0, fury=6, hunter=6, warrior=4, earth=2
        // Tie at 6 between index 2 (self_id 274) and index 3 (self_id 269) -> 269 first!
        let picked = select_party_music(&effects, &self_ids, 2.0, 0.0, 0.0, false);
        assert_eq!(picked, vec![3, 2]);

        // With undead = true -> dance_of_light = 8 wins!
        let picked_undead = select_party_music(&effects, &self_ids, 2.0, 0.0, 0.0, true);
        assert_eq!(picked_undead, vec![4, 3]);
    }

    #[test]
    fn music_handles_nan_self_ids_safely() {
        let effects = vec!["song_of_earth".to_string(), "song_of_vitality".to_string()];
        let self_ids = vec![f64::NAN, 100.0];
        let picked = select_party_music(&effects, &self_ids, 1.0, 1.0, 0.0, false);
        assert_eq!(picked, vec![0, 1]);
    }

    #[test]
    fn member_vitals_preserves_zero_hp_fallback_semantics() {
        let v = resolve_member_vitals(40.0, Some(0.0), 0.0, 0.0, None, 0.0, 0.0);
        assert_eq!(v.max_hp, 100.0 + 40.0 * 35.0);
        assert_eq!(v.hp, 0.0);
        assert_eq!(v.max_mp, 50.0 + 40.0 * 18.0);
        assert_eq!(v.mp, v.max_mp);
    }

    #[test]
    fn round_start_and_budget_match_js_bounds() {
        let rs = compute_round_start(200_000.0, 300_000.0, &[100_000.0, 150_000.0]);
        assert_eq!(rs.start, 150_000.0);
        assert_eq!(rs.budget_ms, 50_000.0);

        let rb = compute_round_budget(50_000.0, 10_000.0, Some(2.5), 3, true, 0.25);
        assert_eq!(rb.fights, 6.0);
        assert_eq!(rb.actions, 288.0);
        assert_eq!(rb.share_mobs, 7.75);

        let rb_unbounded = compute_round_budget(50_000.0, 10_000.0, None, 3, false, 0.5);
        assert!(rb_unbounded.share_mobs.is_infinite());
    }

    #[test]
    fn assess_assembly_waiting_and_whole_dissolve() {
        let waiting = assess_assembly(
            false,
            &[1.0, 2.0],
            Some(12_000.0),
            &[2.0],
            10_000.0,
            10_500.0,
            false,
        );
        assert!(waiting.absent.is_empty());
        assert!(!waiting.whole);
        assert_eq!(waiting.note, "party:assembly:wait");
        assert!(waiting.note_end_moved);
        assert_eq!(waiting.next_resolve_at, Some(12_000.0));

        let raid_absent = assess_assembly(true, &[1.0, 2.0], None, &[2.0], 0.0, 10_500.0, false);
        assert!(raid_absent.whole);
        assert!(!raid_absent.has_assembly_absent);
        assert_eq!(raid_absent.next_resolve_at, None);
        assert_eq!(raid_absent.member_next_resolve_at, 11_500.0);
    }

    #[test]
    fn raid_flags_and_admission_gate_behave_accurately() {
        let flags = compute_raid_flags(true, Some(25001.0), "raid", Some(25001.0), "active", true);
        assert!(flags.raid_objective);
        assert!(flags.raid_combat_active);

        let no_match = compute_raid_flags(true, None, "raid", None, "active", true);
        assert!(!no_match.raid_objective);

        let recheck = evaluate_admission_gate(
            true,
            false,
            false,
            Some("level_mismatch"),
            false,
            false,
            false,
            "",
            "",
            false,
        );
        assert_eq!(recheck.action, AdmissionAction::Recheck);
        assert_eq!(recheck.reason, "level_mismatch");

        let recovering = evaluate_admission_gate(
            true,
            false,
            false,
            Some("party_assembling"),
            false,
            true,
            false,
            "",
            "",
            false,
        );
        assert_eq!(recovering.action, AdmissionAction::Proceed);
        assert!(recovering.recovering_assembly);
    }

    #[test]
    fn sync_rest_and_assembly_gate_work() {
        let resting = compute_sync_rest(
            &["resting".to_string(), "grouped".to_string()],
            &[50_000.0, 0.0],
            40_000.0,
            false,
            false,
            0.0,
            0.0,
            3.0,
        );
        assert!(resting.is_resting);
        assert_eq!(resting.next_rest_until, Some(50_000.0));
        assert_eq!(resting.next_resolve_at, 50_000.0);
        assert_eq!(resting.cohesion, 0.65);
        assert_eq!(resting.risk, 0.25);
        assert_eq!(resting.rests, 4.0);

        let gate = evaluate_assembly_gate(
            true, false, false, 2, 0.0, true, "", true, true, false, 99_000.0, 50_000.0,
        );
        assert_eq!(gate.action, AssemblyGateAction::NativeWait);
        assert_eq!(gate.next_resolve_at, 99_000.0);
    }

    #[test]
    fn finalize_round_computes_roster_carry_deltas_and_raid_failure() {
        let out = finalize_round(&FinalizeRoundInput {
            raid: true,
            raid_action_bound: true,
            combat_ms: 4_200.1,
            timestamp: 100_000.0,
            done_at: 100_000.0,
            ended: None,
            attempted_fights: 1.0,
            avoided_reason: None,
            fights: 0.0,
            wins: 0.0,
            losses: 0.0,
            pending_fight: true,
            rest_until: None,
            party_cohesion: 0.7,
            party_risk: 0.2,
            party_fights_resolved: 5.0,
            party_fights_won: 4.0,
            party_deaths: 0.0,
            party_rests: 1.0,
            round_has_share: true,
            round_share_mobs: 4.3336,
            mobs_killed: 2.0,
            raid_failed: true,
            raid_defeated: false,
            members: vec![
                MemberFinalizeInput {
                    character_id: 20.0,
                    initial_hp: 500.0,
                    initial_deaths: 0.0,
                    level: 40.0,
                    has_resolved_vitals: true,
                    resolved_max_hp: Some(1500.0),
                    resolved_hp_or: 0.0,
                    resolved_max_mp: Some(500.0),
                    resolved_mp_or: 100.0,
                    fallback_hp: None,
                    fallback_max_hp: 0.0,
                    fallback_hp_or: 0.0,
                    fallback_mp: None,
                    fallback_max_mp: 0.0,
                    fallback_mp_or: 0.0,
                    needs_rest: false,
                    is_helper_recovery: false,
                    drops_rolled: 1.0,
                    drops_awarded: 2.0,
                    rng_roll: 0.5,
                },
                MemberFinalizeInput {
                    character_id: 10.0,
                    initial_hp: 1500.0,
                    initial_deaths: 1.0,
                    level: 40.0,
                    has_resolved_vitals: true,
                    resolved_max_hp: Some(1500.0),
                    resolved_hp_or: 1200.0,
                    resolved_max_mp: Some(500.0),
                    resolved_mp_or: 400.0,
                    fallback_hp: None,
                    fallback_max_hp: 0.0,
                    fallback_hp_or: 0.0,
                    fallback_mp: None,
                    fallback_max_mp: 0.0,
                    fallback_mp_or: 0.0,
                    needs_rest: true,
                    is_helper_recovery: false,
                    drops_rolled: 0.0,
                    drops_awarded: 0.0,
                    rng_roll: 0.5,
                },
            ],
        });
        assert_eq!(out.party_roster, "10,20");
        assert_eq!(out.raid_next_resolve_at, 104_201.0);
        assert_eq!(out.fights, 1.0);
        assert_eq!(out.losses, 1.0);
        assert_eq!(out.deaths, 1.0);
        assert_eq!(out.resting, 0.0); // pending_fight is true
        assert!(out.dissolved);
        assert_eq!(out.party_break_reason.as_deref(), Some("raid_failed"));
        assert_eq!(out.cold_share_carry, Some(0.334));
        assert!((out.cohesion - 0.665).abs() < 1e-12);
        assert!((out.risk - 0.25).abs() < 1e-12);
        assert_eq!(out.member_outputs[0].activity, "dead");
        assert!(out.member_outputs[0].newly_dead);
        assert_eq!(out.member_outputs[0].death_count, 1.0);
        assert!(out.member_outputs[0].clear_cold_combat);
        assert_eq!(out.member_outputs[0].max_hp, Some(1500.0));
    }

    #[test]
    fn finalize_round_preserves_missing_resolved_max_hp_and_infinity_roster() {
        let out = finalize_round(&FinalizeRoundInput {
            raid: false,
            raid_action_bound: false,
            combat_ms: 0.0,
            timestamp: 100_000.0,
            done_at: 100_000.0,
            ended: None,
            attempted_fights: 0.0,
            avoided_reason: None,
            fights: 0.0,
            wins: 0.0,
            losses: 0.0,
            pending_fight: false,
            rest_until: None,
            party_cohesion: 0.65,
            party_risk: 0.25,
            party_fights_resolved: 0.0,
            party_fights_won: 0.0,
            party_deaths: 0.0,
            party_rests: 0.0,
            round_has_share: false,
            round_share_mobs: 0.0,
            mobs_killed: 0.0,
            raid_failed: false,
            raid_defeated: false,
            members: vec![
                MemberFinalizeInput {
                    character_id: f64::INFINITY,
                    initial_hp: 100.0,
                    initial_deaths: 0.0,
                    level: 10.0,
                    has_resolved_vitals: true,
                    resolved_max_hp: None,
                    resolved_hp_or: 50.0,
                    resolved_max_mp: None,
                    resolved_mp_or: 20.0,
                    fallback_hp: None,
                    fallback_max_hp: 0.0,
                    fallback_hp_or: 0.0,
                    fallback_mp: None,
                    fallback_max_mp: 0.0,
                    fallback_mp_or: 0.0,
                    needs_rest: false,
                    is_helper_recovery: false,
                    drops_rolled: 0.0,
                    drops_awarded: 0.0,
                    rng_roll: 0.0,
                },
                MemberFinalizeInput {
                    character_id: f64::NEG_INFINITY,
                    initial_hp: 100.0,
                    initial_deaths: 0.0,
                    level: 10.0,
                    has_resolved_vitals: false,
                    resolved_max_hp: None,
                    resolved_hp_or: 0.0,
                    resolved_max_mp: None,
                    resolved_mp_or: 0.0,
                    fallback_hp: Some(100.0),
                    fallback_max_hp: 0.0,
                    fallback_hp_or: 0.0,
                    fallback_mp: Some(50.0),
                    fallback_max_mp: 0.0,
                    fallback_mp_or: 0.0,
                    needs_rest: false,
                    is_helper_recovery: false,
                    drops_rolled: 0.0,
                    drops_awarded: 0.0,
                    rng_roll: 0.0,
                },
            ],
        });
        assert_eq!(out.party_roster, "-Infinity,Infinity");
        assert_eq!(out.member_outputs[0].max_hp, None);
        assert_eq!(out.member_outputs[0].max_mp, None);
        assert_eq!(out.member_outputs[1].max_hp, Some(450.0));
    }
}
