//! Pure-safe Rust domain kernels for clan economy context, clan-leader party
//! claims, clan equipment party policies, bot population intake, persona party
//! intent/preferences, and hunting target selection.

use crate::{clamp, f64_cmp_asc, f64_cmp_desc, js_max, js_min, js_round};

const TENDENCY_MIN: f64 = 0.02;
const TENDENCY_MAX: f64 = 0.98;
const FNV_OFFSET: u32 = 2_166_136_261;
const FNV_PRIME: u32 = 16_777_619;
const ADENA_ITEM_ID: f64 = 57.0;

#[inline]
pub fn positive(v: f64) -> f64 {
    if v.is_nan() || v <= 0.0 {
        0.0
    } else {
        v
    }
}

#[inline]
fn js_num_or_zero(v: f64) -> f64 {
    if v.is_nan() || v == 0.0 {
        0.0
    } else {
        v
    }
}

/// Format an `f64` matching ECMAScript `Number.prototype.toString()` for
/// finite integers, zeroes, infinities, NaN, and general finite floats.
pub fn js_number_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_string();
    }
    if x == 0.0 {
        return "0".to_string();
    }
    if x.is_infinite() {
        return if x.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0 {
        return format!("{}", x as i64);
    }
    format!("{}", x)
}

#[inline]
fn fnv1a_utf16_codepoints(mut h: u32, text: &str) -> u32 {
    let mut buf = [0u16; 2];
    for ch in text.chars() {
        let units = ch.encode_utf16(&mut buf);
        h = (h ^ (units[0] as u32)).wrapping_mul(FNV_PRIME);
    }
    h
}

#[inline]
fn fnv1a_utf16_all(mut h: u32, text: &str) -> u32 {
    for unit in text.encode_utf16() {
        h = (h ^ (unit as u32)).wrapping_mul(FNV_PRIME);
    }
    h
}

#[inline]
fn mulberry32(h: u32) -> f64 {
    let mut t = (h ^ (h >> 15)).wrapping_mul(1 | h);
    t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t));
    ((t ^ (t >> 14)) as f64) / 4_294_967_296.0
}

#[inline]
pub fn tendency_chance(p: f64) -> f64 {
    let val = if p.is_nan() { 0.0 } else { p };
    clamp(val, TENDENCY_MIN, TENDENCY_MAX)
}

pub fn tendency_roll_parts(parts: &[Option<&str>]) -> f64 {
    let mut h = FNV_OFFSET;
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            h = (h ^ 0x3A).wrapping_mul(FNV_PRIME);
        }
        if let Some(s) = part {
            h = fnv1a_utf16_codepoints(h, s);
        }
    }
    mulberry32(h.wrapping_add(0x6D2B_79F5))
}

pub fn persona_hash(seed: &str, salt: &str) -> u32 {
    let mut value = FNV_OFFSET;
    value = fnv1a_utf16_all(value, seed);
    value = (value ^ (b':' as u32)).wrapping_mul(FNV_PRIME);
    value = fnv1a_utf16_all(value, salt);
    value = value.wrapping_add(value << 13);
    value ^= value >> 7;
    value = value.wrapping_add(value << 3);
    value ^= value >> 17;
    value = value.wrapping_add(value << 5);
    value
}

#[inline]
pub fn persona_random(seed: &str, salt: &str) -> f64 {
    (persona_hash(seed, salt) as f64) / 4_294_967_296.0
}

// ============================================================================
// 1. ClanEconomyContext
// ============================================================================

pub fn clan_econ_treasury(self_ids: &[f64], amounts: &[f64], reserved: &[f64]) -> f64 {
    let n = self_ids.len().min(amounts.len()).min(reserved.len());
    let mut sum = 0.0;
    for i in 0..n {
        if self_ids[i] == ADENA_ITEM_ID {
            let free = positive(amounts[i]) - positive(reserved[i]);
            if free > 0.0 {
                sum += free;
            }
        }
    }
    sum
}

pub fn clan_econ_rest_fraction(fight: f64, rest: f64) -> f64 {
    let f = positive(fight);
    let r = positive(rest);
    let total = f + r;
    if total > 0.0 {
        clamp(r / total, 0.0, 1.0)
    } else {
        0.0
    }
}

#[derive(Debug, Clone)]
pub struct ClanEconHallCandidate {
    pub hall_id: f64,
    pub owner_id: f64,
    pub town: String,
    pub grade: f64,
    pub minimum_bid: f64,
    pub upgrade_hp: f64,
    pub upgrade_mp: f64,
    pub maintenance: f64,
}

#[derive(Debug, Clone)]
pub struct ClanEconHallsInput {
    pub clan_id: f64,
    pub horizon: f64,
    pub member_count: u32,
    pub ambition: Option<f64>,
    pub strategy_hall_id: Option<f64>,
    pub member_horizons: Vec<f64>,
    pub member_rest_fractions: Vec<f64>,
    pub member_towns: Vec<String>,
    pub halls: Vec<ClanEconHallCandidate>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClanEconEvaluatedHall {
    pub hall_id: f64,
    pub value_hours: f64,
    pub maintenance: f64,
    pub price: f64,
    tie_break: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClanEconHallsOutput {
    pub preferred_hall_id: Option<f64>,
    pub chosen_hall_id: Option<f64>,
    pub halls: Vec<ClanEconEvaluatedHall>,
}

pub fn clan_econ_evaluate_halls(input: &ClanEconHallsInput) -> ClanEconHallsOutput {
    let ambition = match input.ambition {
        None => 0.5,
        Some(v) => clamp(v, 0.0, 1.0),
    };
    let clan_id_str = js_number_to_string(js_num_or_zero(input.clan_id));
    let member_len = input.member_towns.len().min(input.member_rest_fractions.len());
    let mut evaluated = Vec::with_capacity(input.halls.len());

    for hall in &input.halls {
        if hall.owner_id != 0.0 && !hall.owner_id.is_nan() {
            continue;
        }
        let hall_town = hall.town.to_ascii_lowercase();
        let hp_pos = positive(hall.upgrade_hp);
        let mp_pos = positive(hall.upgrade_mp);
        let recovery_gain = js_max(hp_pos / (100.0 + hp_pos), mp_pos / (100.0 + mp_pos));
        let mut recovery = 0.0;
        if !hall_town.is_empty() {
            for i in 0..member_len {
                if input.member_towns[i] == hall_town {
                    let rest_raw = input.member_rest_fractions[i];
                    let rest = if rest_raw.is_nan() || rest_raw == 0.0 {
                        0.0
                    } else {
                        clamp(rest_raw, 0.0, 1.0)
                    };
                    let h_val = input.member_horizons.get(i).copied().unwrap_or(0.0);
                    let h_safe = if h_val.is_nan() || h_val == 0.0 {
                        0.0
                    } else {
                        h_val
                    };
                    recovery += h_safe * rest * recovery_gain;
                }
            }
        }
        let value_hours = recovery
            + input.horizon * (input.member_count as f64) * ambition * positive(hall.grade) / 3.0;
        let price = positive(hall.minimum_bid) + hall.maintenance;
        let hall_id_str = js_number_to_string(js_num_or_zero(hall.hall_id));
        let tie_break = tendency_roll_parts(&[
            Some("clan_hall_lot"),
            Some(&clan_id_str),
            Some(&hall_id_str),
        ]);
        evaluated.push(ClanEconEvaluatedHall {
            hall_id: hall.hall_id,
            value_hours,
            maintenance: hall.maintenance,
            price,
            tie_break,
        });
    }

    evaluated.sort_by(|a, b| {
        let a_score = a.value_hours / js_max(1.0, a.price);
        let b_score = b.value_hours / js_max(1.0, b.price);
        let diff = b_score - a_score;
        let max_score = js_max(a_score, b_score);
        if diff.abs() > 1e-12 * max_score {
            return f64_cmp_desc(a_score, b_score);
        }
        if a.price != b.price {
            return f64_cmp_asc(a.price, b.price);
        }
        if a.tie_break != b.tie_break {
            return f64_cmp_asc(a.tie_break, b.tie_break);
        }
        f64_cmp_asc(a.hall_id, b.hall_id)
    });

    let preferred_hall_id = evaluated.first().map(|h| h.hall_id);
    let chosen_hall_id = match input.strategy_hall_id {
        Some(target_id) => evaluated
            .iter()
            .find(|h| h.hall_id == target_id)
            .map(|h| h.hall_id),
        None => preferred_hall_id,
    };

    ClanEconHallsOutput {
        preferred_hall_id,
        chosen_hall_id,
        halls: evaluated,
    }
}

#[derive(Debug, Clone)]
pub struct ClanEconWishRow {
    pub key: String,
    pub kind: String,
    pub target_id: f64,
    pub member_id: f64,
    pub fundable: bool,
    pub funded: bool,
    pub price: f64,
    pub value_hours: f64,
}

pub fn clan_econ_budget_for(
    queue: &[ClanEconWishRow],
    wallet: f64,
    reserve: f64,
    kind: &str,
    id: Option<f64>,
    member_id: Option<f64>,
) -> f64 {
    let mut left = js_max(0.0, wallet - reserve);
    for wish in queue {
        let id_ok = match id {
            None => true,
            Some(expected) => wish.target_id == expected,
        };
        let member_ok = match member_id {
            None => true,
            Some(expected) => wish.member_id == expected,
        };
        if wish.kind == kind && id_ok && member_ok {
            return if wish.fundable { left } else { 0.0 };
        }
        if !wish.fundable {
            continue;
        }
        if !wish.funded {
            return 0.0;
        }
        left -= wish.price;
    }
    0.0
}

pub fn clan_econ_hall_bid(
    queue: &[ClanEconWishRow],
    wallet: f64,
    reserve: f64,
    money_price: f64,
    hall_id: f64,
    hall_key: &str,
    maintenance: f64,
) -> f64 {
    let Some(wish) = queue.iter().find(|row| row.key == hall_key) else {
        return 0.0;
    };
    let budget = clan_econ_budget_for(queue, wallet, reserve, "hall", Some(hall_id), None);
    let purse = js_max(0.0, budget - maintenance);
    let worth = if money_price > 0.0 {
        wish.value_hours / money_price
    } else {
        purse
    };
    let floored = js_min(purse, worth).floor();
    js_max(0.0, floored)
}

// ============================================================================
// 2. ClanLeaderPartyClaim
// ============================================================================

#[derive(Debug, Clone)]
pub struct LeaderClaimMemberIn {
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

#[derive(Debug, Clone)]
pub struct LeaderClaimPlanInput {
    pub character_id: f64,
    pub timestamp: f64,
    pub has_party: bool,
    pub party_id: String,
    pub party_status: String,
    pub party_leader_id: f64,
    pub party_takeover_player_id: f64,
    pub fixed_roster: bool,
    pub party_min_size: f64,
    pub expected_members: Option<Vec<f64>>,
    pub members: Vec<LeaderClaimMemberIn>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LeaderClaimMemberPlanOut {
    pub character_id: f64,
    pub active: bool,
    pub released: bool,
    pub phase: String,
    pub force_hunting_activity: bool,
    pub const_action: String,
    pub clear_party_id: bool,
    pub next_resolve_at: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LeaderClaimPlanOutput {
    pub ok: bool,
    pub reason: Option<String>,
    pub dissolve: bool,
    pub leader_id: f64,
    pub retained_ids: Vec<f64>,
    pub member_plans: Vec<LeaderClaimMemberPlanOut>,
}

pub fn leader_claim_plan(input: &LeaderClaimPlanInput) -> LeaderClaimPlanOutput {
    let reject = |reason: &str| LeaderClaimPlanOutput {
        ok: false,
        reason: Some(reason.to_string()),
        dissolve: false,
        leader_id: 0.0,
        retained_ids: Vec::new(),
        member_plans: Vec::new(),
    };

    if !input.members.iter().any(|m| m.character_id == input.character_id) {
        return reject("party_changed");
    }

    if let Some(expected) = &input.expected_members {
        if input.members.len() != expected.len()
            || input
                .members
                .iter()
                .any(|m| !expected.contains(&m.character_id))
        {
            return reject("party_changed");
        }
    }

    if input.members.iter().any(|m| !m.exists) {
        return reject("party_changed");
    }

    if input.has_party {
        let mismatch = input.members.iter().any(|row| {
            let row_has_party = row
                .party_id
                .as_deref()
                .map_or(false, |s| !s.is_empty());
            match input.party_status.as_str() {
                "active" | "hot" => row.party_id.as_deref() != Some(input.party_id.as_str()),
                "const_paused" => {
                    row_has_party || row.const_group_id.as_deref() != Some(input.party_id.as_str())
                }
                "player_taken_over" => {
                    row_has_party
                        || row.takeover_party_id.as_deref() != Some(input.party_id.as_str())
                        || row.takeover_player_id != input.party_takeover_player_id
                }
                _ => true,
            }
        });
        if mismatch {
            return reject("party_membership_changed");
        }
    }

    let remaining: Vec<&LeaderClaimMemberIn> = input
        .members
        .iter()
        .filter(|m| m.character_id != input.character_id)
        .collect();
    let min_size = js_max(2.0, js_num_or_zero(input.party_min_size));
    let dissolve = input.fixed_roster || (remaining.len() as f64) < min_size;
    let leader_id = if remaining
        .iter()
        .any(|m| m.character_id == input.party_leader_id)
    {
        input.party_leader_id
    } else {
        remaining.first().map_or(0.0, |m| m.character_id)
    };
    let retained_ids = if dissolve {
        Vec::new()
    } else {
        remaining.iter().map(|m| m.character_id).collect()
    };

    let mut member_plans = Vec::with_capacity(input.members.len());
    for row in &input.members {
        let active = row.character_id == input.character_id;
        let released = active || dissolve;
        let checkpoint_inactive = row.has_const_session && !row.const_active;

        let phase = if active {
            "hot".to_string()
        } else if released && checkpoint_inactive {
            "cold".to_string()
        } else {
            row.phase.clone()
        };

        let force_hunting_activity = active || (released && checkpoint_inactive);

        let const_action = if active {
            "delete".to_string()
        } else if released {
            if !row.const_active {
                "delete".to_string()
            } else {
                "detach".to_string()
            }
        } else if row.const_has_saved {
            "update_leader".to_string()
        } else {
            "none".to_string()
        };

        let next_resolve_at = if active {
            None
        } else {
            match row.next_resolve_at {
                Some(v) if v != 0.0 && !v.is_nan() => Some(v),
                _ => Some(input.timestamp + 1000.0),
            }
        };

        member_plans.push(LeaderClaimMemberPlanOut {
            character_id: row.character_id,
            active,
            released,
            phase,
            force_hunting_activity,
            const_action,
            clear_party_id: released,
            next_resolve_at,
        });
    }

    LeaderClaimPlanOutput {
        ok: true,
        reason: None,
        dissolve,
        leader_id,
        retained_ids,
        member_plans,
    }
}

// ============================================================================
// 3. ClanEquipmentPartyPolicy
// ============================================================================

#[derive(Debug, Clone)]
pub struct EqPartySpotBackoff {
    pub spot_id: String,
    pub deaths: f64,
    pub attempts: f64,
}

#[derive(Debug, Clone)]
pub struct EqPartyHuntBackoff {
    pub spot_id: String,
    pub until_step: f64,
    pub started_at: f64,
}

#[derive(Debug, Clone)]
pub struct EqPartyMemberIn {
    pub level: f64,
    pub step_count: f64,
    pub hunt_backoffs: Vec<EqPartyHuntBackoff>,
}

#[inline]
pub fn clan_eq_pty_applies(clan_operation: Option<&str>, clan_id: f64) -> bool {
    clan_operation == Some("equipment") && clan_id > 0.0
}

pub fn clan_eq_pty_abandoned_raid(
    party_spot_id: &str,
    obj_spot_id: &str,
    is_raid: bool,
    spot_backoffs: &[EqPartySpotBackoff],
    raw_hp: f64,
    raw_max_hp: f64,
) -> bool {
    if !is_raid || party_spot_id == obj_spot_id {
        return false;
    }
    let Some(backoff) = spot_backoffs.iter().find(|e| e.spot_id == obj_spot_id) else {
        return false;
    };
    let hp = positive(raw_hp);
    let max_hp = if raw_max_hp != 0.0 && !raw_max_hp.is_nan() {
        js_max(1.0, raw_max_hp)
    } else if hp > 1.0 {
        hp
    } else {
        1.0
    };
    (hp / max_hp) > 0.30 || backoff.deaths >= 2.0 || backoff.attempts >= 2.0
}

#[inline]
fn raid_level_allowed(is_raid: bool, member_level: f64, source_level: f64, grand_boss_max_level: f64) -> bool {
    if !is_raid || source_level == 0.0 || source_level.is_nan() {
        return true;
    }
    let lvl = if member_level.is_nan() || member_level == 0.0 {
        0.0
    } else {
        member_level
    };
    lvl <= grand_boss_max_level
}

#[inline]
fn member_allowed_after_raid(
    member: &EqPartyMemberIn,
    obj_spot_id: &str,
    applies: bool,
    source_level: f64,
    max_target_level_gap: f64,
) -> bool {
    if !applies {
        return true;
    }
    if source_level != 0.0
        && !source_level.is_nan()
        && member.level > 0.0
        && member.level < source_level - max_target_level_gap
    {
        return false;
    }
    let steps = positive(member.step_count);
    !member
        .hunt_backoffs
        .iter()
        .any(|entry| entry.spot_id == obj_spot_id && entry.until_step > steps)
}

#[allow(clippy::too_many_arguments)]
pub fn clan_eq_pty_allowed(
    member: &EqPartyMemberIn,
    obj_spot_id: &str,
    obj_clan_op: Option<&str>,
    obj_clan_id: f64,
    is_raid: bool,
    source_level: f64,
    grand_boss_max_level: f64,
    max_target_level_gap: f64,
) -> bool {
    if !raid_level_allowed(is_raid, member.level, source_level, grand_boss_max_level) {
        return false;
    }
    let applies = clan_eq_pty_applies(obj_clan_op, obj_clan_id);
    member_allowed_after_raid(member, obj_spot_id, applies, source_level, max_target_level_gap)
}

#[derive(Debug, Clone)]
pub struct EqPartyNeedsReviewInput {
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
    pub spot_backoffs: Vec<EqPartySpotBackoff>,
    pub hp: f64,
    pub max_hp: f64,
    pub members: Vec<EqPartyMemberIn>,
}

pub fn clan_eq_pty_needs_review(input: &EqPartyNeedsReviewInput) -> bool {
    if input.raid_failed {
        return true;
    }
    if clan_eq_pty_abandoned_raid(
        &input.party_spot_id,
        &input.obj_spot_id,
        input.is_raid,
        &input.spot_backoffs,
        input.hp,
        input.max_hp,
    ) {
        return true;
    }
    if input.members.iter().any(|m| {
        !raid_level_allowed(
            input.is_raid,
            m.level,
            input.source_level,
            input.grand_boss_max_level,
        )
    }) {
        return true;
    }
    if input.is_raid && input.raid_active_or_prep {
        return false;
    }
    let applies = clan_eq_pty_applies(input.obj_clan_op.as_deref(), input.obj_clan_id);
    input.members.iter().any(|m| {
        !member_allowed_after_raid(
            m,
            &input.obj_spot_id,
            applies,
            input.source_level,
            input.max_target_level_gap,
        )
    })
}

#[derive(Debug, Clone)]
pub struct EqPartyRecordOutcomePrepInput {
    pub obj_clan_op: Option<String>,
    pub obj_clan_id: f64,
    pub is_raid: bool,
    pub fights: f64,
    pub after_deaths: f64,
    pub before_deaths: f64,
    pub spot_id: String,
    pub step_count: f64,
    pub entered_at: f64,
    pub hunt_backoffs: Vec<EqPartyHuntBackoff>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EqPartyRecordOutcomePrepOutput {
    pub should_record: bool,
    pub deaths: f64,
    pub reset_previous_risk: bool,
}

pub fn clan_eq_pty_record_outcome_prep(
    input: &EqPartyRecordOutcomePrepInput,
) -> EqPartyRecordOutcomePrepOutput {
    if !clan_eq_pty_applies(input.obj_clan_op.as_deref(), input.obj_clan_id)
        || input.fights == 0.0
        || input.fights.is_nan()
        || input.is_raid
    {
        return EqPartyRecordOutcomePrepOutput {
            should_record: false,
            deaths: 0.0,
            reset_previous_risk: false,
        };
    }
    let deaths = js_max(0.0, input.after_deaths - input.before_deaths);
    let steps = positive(input.step_count);
    let entered_at = js_num_or_zero(input.entered_at);
    let reset_previous_risk = match input
        .hunt_backoffs
        .iter()
        .find(|entry| entry.spot_id == input.spot_id)
    {
        Some(prior) => !(prior.until_step > steps) && entered_at <= prior.started_at,
        None => false,
    };
    EqPartyRecordOutcomePrepOutput {
        should_record: true,
        deaths,
        reset_previous_risk,
    }
}

// ============================================================================
// 4. PopulationIntakePolicy
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct IntakeClassWeight {
    pub class_id: u32,
    pub weight: f64,
}

fn intake_class_id_and_race(name: &str) -> Option<u32> {
    match name {
        "humanFighter" => Some(0),
        "humanMystic" => Some(10),
        "elfFighter" => Some(18),
        "elfMystic" => Some(25),
        "darkFighter" => Some(31),
        "darkMystic" => Some(38),
        "orcFighter" => Some(44),
        "orcMystic" => Some(49),
        "dwarf" => Some(53),
        _ => None,
    }
}

fn intake_race_of(class_id: u32) -> Option<usize> {
    match class_id {
        0 | 10 => Some(0),
        18 | 25 => Some(1),
        31 | 38 => Some(2),
        44 | 49 => Some(3),
        53 => Some(4),
        _ => None,
    }
}

fn parse_js_number(raw: &str) -> f64 {
    let s = raw.trim();
    if s.is_empty() {
        return 0.0;
    }
    if s == "Infinity" || s == "+Infinity" {
        return f64::INFINITY;
    }
    if s == "-Infinity" {
        return f64::NEG_INFINITY;
    }
    if s.bytes().any(|b| matches!(b, b'i' | b'I' | b'n' | b'N')) {
        return f64::NAN;
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).map_or(f64::NAN, |v| v as f64);
    }
    if let Some(bin) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        return u64::from_str_radix(bin, 2).map_or(f64::NAN, |v| v as f64);
    }
    if let Some(oct) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
        return u64::from_str_radix(oct, 8).map_or(f64::NAN, |v| v as f64);
    }
    s.parse::<f64>().unwrap_or(f64::NAN)
}

pub fn intake_parse_mix(text: &str) -> Result<Vec<IntakeClassWeight>, String> {
    let mut weights: Vec<IntakeClassWeight> = Vec::new();
    for entry in text.split(',') {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = entry.split(':');
        let name = parts.next().map_or("", str::trim);
        let value = parts.next().map(str::trim);
        let weight = match value {
            Some(v) => parse_js_number(v),
            None => f64::NAN,
        };
        let Some(class_id) = intake_class_id_and_race(name) else {
            return Err(format!("invalid classMix entry \"{trimmed}\""));
        };
        if !(weight >= 0.0) {
            return Err(format!("invalid classMix entry \"{trimmed}\""));
        }
        if let Some(existing) = weights.iter_mut().find(|w| w.class_id == class_id) {
            existing.weight = weight;
        } else {
            weights.push(IntakeClassWeight { class_id, weight });
        }
    }
    if !weights.iter().any(|w| w.weight > 0.0) {
        return Err("classMix has no positive weight".to_string());
    }
    Ok(weights)
}

pub fn intake_race_shares(weights: &[IntakeClassWeight]) -> [f64; 5] {
    let mut shares = [0.0f64; 5];
    let mut total = 0.0f64;
    for entry in weights {
        if let Some(race) = intake_race_of(entry.class_id) {
            shares[race] += entry.weight;
        }
        total += entry.weight;
    }
    [
        shares[0] / total,
        shares[1] / total,
        shares[2] / total,
        shares[3] / total,
        shares[4] / total,
    ]
}

pub fn intake_pick_class(
    pool_class_ids: &[u32],
    pool_class_counts: &[f64],
    seed: &str,
    class_total: f64,
    weights: &[IntakeClassWeight],
) -> Result<u32, String> {
    if pool_class_ids.is_empty() {
        return Err("empty_intake_class_pool".to_string());
    }
    let weight_of = |class_id: u32| -> f64 {
        weights
            .iter()
            .find(|w| w.class_id == class_id)
            .map_or(0.0, |w| if w.weight.is_nan() { 0.0 } else { w.weight })
    };
    let pool_weight: f64 = pool_class_ids.iter().map(|&id| weight_of(id)).sum();
    let pool_len = pool_class_ids.len() as f64;
    let mut entry_weights = Vec::with_capacity(pool_class_ids.len());
    let mut total_w = 0.0;
    for (i, &class_id) in pool_class_ids.iter().enumerate() {
        let share = if pool_weight > 0.0 {
            weight_of(class_id) / pool_weight
        } else {
            1.0 / pool_len
        };
        let count = pool_class_counts.get(i).copied().unwrap_or(0.0);
        let count_safe = if count.is_nan() || count == 0.0 {
            0.0
        } else {
            count
        };
        let target = js_max(1.0, share * class_total);
        let deficit = js_max(0.03, 1.0 - count_safe / target);
        let w = share * deficit;
        total_w += w;
        entry_weights.push(w);
    }
    let mut roll = persona_random(seed, "intake-class") * total_w;
    let mut index = 0usize;
    while index < pool_class_ids.len() - 1 && roll >= entry_weights[index] {
        roll -= entry_weights[index];
        index += 1;
    }
    Ok(index as u32)
}

// ============================================================================
// 5. PersonaPartyPolicy
// ============================================================================

#[inline]
pub fn persona_pty_base_score(drive: &str, sociability: f64, commitment: f64, empathy: f64) -> f64 {
    let drive_bonus = match drive {
        "social" => 18.0,
        "progression" => 4.0,
        _ => -8.0,
    };
    sociability * 55.0 + commitment * 25.0 + empathy * 10.0 + drive_bonus
}

#[derive(Debug, Clone)]
pub struct PersonaBackgroundIntentInput {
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

#[derive(Debug, Clone, PartialEq)]
pub struct PersonaBackgroundIntentOutput {
    pub accept: bool,
    pub reason: String,
    pub score: f64,
}

pub fn persona_pty_background_intent(
    input: &PersonaBackgroundIntentInput,
) -> PersonaBackgroundIntentOutput {
    if input.goal_required {
        return PersonaBackgroundIntentOutput {
            accept: true,
            reason: "goal_requires_party".to_string(),
            score: 100.0,
        };
    }
    let score = js_round(persona_pty_base_score(
        &input.drive,
        input.sociability,
        input.commitment,
        input.empathy,
    ));
    if input.seeks_party {
        return PersonaBackgroundIntentOutput {
            accept: true,
            reason: "no_solo_ground".to_string(),
            score,
        };
    }
    if input.seeks_progress {
        return PersonaBackgroundIntentOutput {
            accept: true,
            reason: input.progress_reason.clone(),
            score,
        };
    }
    let prob = tendency_chance(
        score / 100.0 + if input.established_bond { input.commitment / 4.0 } else { 0.0 },
    );
    let roll = tendency_roll_parts(&[
        Some("party_intent"),
        input.char_id_part.as_deref(),
        input.seed_part.as_deref(),
    ]);
    let accept = roll < prob;
    let reason = if input.established_bond {
        "established_party_bonds"
    } else if accept {
        "open_to_party"
    } else {
        "prefers_solo"
    };
    PersonaBackgroundIntentOutput {
        accept,
        reason: reason.to_string(),
        score,
    }
}

#[derive(Debug, Clone)]
pub struct PersonaPreferenceInput {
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

#[derive(Debug, Clone, PartialEq)]
pub struct PersonaPreferenceOutput {
    pub score: f64,
    pub reasons: Vec<String>,
}

pub fn persona_pty_preference(input: &PersonaPreferenceInput) -> PersonaPreferenceOutput {
    let supports = [input.tank_count, input.healer_count, input.buffer_count]
        .into_iter()
        .filter(|&c| c > 0.0)
        .count() as f64;
    let score = js_round(
        input.sociability * 40.0
            + input.ambition * 12.0
            + input.empathy * 8.0
            + input.familiarity * (10.0 + input.commitment * 10.0)
            + input.caution * supports * 5.0,
    );
    let mut reasons = Vec::with_capacity(3);
    if input.familiarity > 0.0 && input.commitment >= 0.5 {
        reasons.push("familiar_party".to_string());
    }
    if input.sociability >= 0.65 {
        reasons.push("social".to_string());
    }
    if input.caution >= 0.65 && supports > 0.0 {
        reasons.push("safe_composition".to_string());
    }
    if input.ambition >= 0.7 && reasons.len() < 3 {
        reasons.push("progress_focus".to_string());
    }
    PersonaPreferenceOutput { score, reasons }
}

// ============================================================================
// 6. PartyHuntingTarget
// ============================================================================

#[allow(clippy::too_many_arguments)]
pub fn hunt_tgt_pick_spawn(
    seed_key: &str,
    leader_level: f64,
    min_level_gap: f64,
    max_level_advantage: f64,
    planned: f64,
    self_ids: &[f64],
    levels: &[f64],
    counts: &[f64],
) -> f64 {
    let n = self_ids.len().min(levels.len()).min(counts.len());
    let mut spawns: Vec<(f64, f64, f64)> = Vec::with_capacity(n);
    for i in 0..n {
        if self_ids[i] > 0.0 {
            spawns.push((self_ids[i], levels[i], counts[i]));
        }
    }
    if spawns.is_empty() {
        return planned;
    }
    if planned != 0.0 && !planned.is_nan() && spawns.iter().any(|&(id, _, _)| id == planned) {
        return planned;
    }
    let min_lvl = leader_level + min_level_gap;
    let max_lvl = leader_level + max_level_advantage;
    let mut fitting: Vec<(f64, f64)> = spawns
        .iter()
        .filter(|&&(_, lvl, _)| lvl >= min_lvl && lvl <= max_lvl)
        .map(|&(id, _, cnt)| (id, cnt))
        .collect();
    if fitting.is_empty() {
        fitting = spawns.iter().map(|&(id, _, cnt)| (id, cnt)).collect();
    }
    fitting.sort_by(|a, b| f64_cmp_asc(a.0, b.0));

    let hash = fnv1a_utf16_codepoints(FNV_OFFSET, seed_key);
    let weight_of = |c: f64| -> f64 {
        if c.is_nan() || c == 0.0 {
            1.0
        } else {
            js_max(1.0, c)
        }
    };
    let total_weight: f64 = fitting.iter().map(|&(_, c)| weight_of(c)).sum();
    let mut roll = (hash as f64) / 4_294_967_296.0 * total_weight;
    for &(id, cnt) in &fitting {
        roll -= weight_of(cnt);
        if roll < 0.0 {
            return id;
        }
    }
    fitting.last().map_or(planned, |&(id, _)| id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_treasury_and_rest_fraction() {
        assert_eq!(
            clan_econ_treasury(&[57.0, 123.0, 57.0], &[1000.0, 500.0, 200.0], &[300.0, 0.0, 500.0]),
            700.0
        );
        assert_eq!(clan_econ_treasury(&[57.0], &[f64::NAN], &[10.0]), 0.0);
        assert_eq!(clan_econ_rest_fraction(75.0, 25.0), 0.25);
        assert_eq!(clan_econ_rest_fraction(0.0, 0.0), 0.0);
        assert_eq!(clan_econ_rest_fraction(f64::NAN, 10.0), 1.0);
    }

    #[test]
    fn test_evaluate_halls_locality_and_tie_break() {
        let halls = vec![
            ClanEconHallCandidate {
                hall_id: 31.0,
                owner_id: 0.0,
                town: "dion".to_string(),
                grade: 1.0,
                minimum_bid: 500_000.0,
                upgrade_hp: 160.0,
                upgrade_mp: 25.0,
                maintenance: 100_000.0,
            },
            ClanEconHallCandidate {
                hall_id: 22.0,
                owner_id: 0.0,
                town: "gludio".to_string(),
                grade: 2.0,
                minimum_bid: 1_000_000.0,
                upgrade_hp: 200.0,
                upgrade_mp: 30.0,
                maintenance: 200_000.0,
            },
            ClanEconHallCandidate {
                hall_id: 99.0,
                owner_id: 5.0,
                town: "giran".to_string(),
                grade: 3.0,
                minimum_bid: 100.0,
                upgrade_hp: 300.0,
                upgrade_mp: 40.0,
                maintenance: 100.0,
            },
        ];
        let out = clan_econ_evaluate_halls(&ClanEconHallsInput {
            clan_id: 901.0,
            horizon: 30.0,
            member_count: 1,
            ambition: Some(0.5),
            strategy_hall_id: None,
            member_horizons: vec![30.0],
            member_rest_fractions: vec![0.25],
            member_towns: vec!["gludio".to_string()],
            halls,
        });
        assert_eq!(out.halls.len(), 2);
        assert_eq!(out.preferred_hall_id, Some(22.0));
        assert_eq!(out.chosen_hall_id, Some(22.0));
    }

    #[test]
    fn test_budget_for_and_hall_bid() {
        let queue = vec![
            ClanEconWishRow {
                key: "clan-item:1:347".to_string(),
                kind: "equipment".to_string(),
                target_id: 347.0,
                member_id: 1.0,
                fundable: true,
                funded: true,
                price: 150_000.0,
                value_hours: 10.0,
            },
            ClanEconWishRow {
                key: "clan-hall:31".to_string(),
                kind: "hall".to_string(),
                target_id: 31.0,
                member_id: f64::NAN,
                fundable: true,
                funded: false,
                price: 600_000.0,
                value_hours: 20.0,
            },
        ];
        assert_eq!(
            clan_econ_budget_for(&queue, 500_000.0, 50_000.0, "hall", Some(31.0), None),
            300_000.0
        );
        assert_eq!(
            clan_econ_hall_bid(&queue, 500_000.0, 50_000.0, 0.0001, 31.0, "clan-hall:31", 100_000.0),
            200_000.0
        );
        // Unfunded earlier wish stops later hall budget
        let blocked = vec![
            ClanEconWishRow {
                key: "clan-item:1:347".to_string(),
                kind: "equipment".to_string(),
                target_id: 347.0,
                member_id: 1.0,
                fundable: true,
                funded: false,
                price: 150_000.0,
                value_hours: 10.0,
            },
            queue[1].clone(),
        ];
        assert_eq!(
            clan_econ_hall_bid(&blocked, 500_000.0, 50_000.0, 0.0001, 31.0, "clan-hall:31", 100_000.0),
            0.0
        );
    }

    #[test]
    fn test_js_hash_and_tendency_roll_parity() {
        assert!(
            (tendency_roll_parts(&[Some("clan_hall_lot"), Some("901"), Some("31")])
                - 0.2967759878374636)
                .abs()
                < 1e-15
        );
        assert!(
            (tendency_roll_parts(&[Some("party_intent"), Some("101"), Some("500")])
                - 0.9238748622592539)
                .abs()
                < 1e-15
        );
        assert!(
            (tendency_roll_parts(&[Some("party_intent"), None, None]) - 0.4125583826098591).abs()
                < 1e-15
        );
        assert_eq!(persona_hash("42", "intake-class"), 646_082_654);
        assert!((persona_random("42", "intake-class") - 0.15042784018442035).abs() < 1e-15);
        assert_eq!(persona_hash("0", "intake-class"), 2_188_023_766);
        assert!((persona_random("0", "intake-class") - 0.5094389817677438).abs() < 1e-15);
    }

    #[test]
    fn test_leader_claim_validation_errors() {
        let member = LeaderClaimMemberIn {
            character_id: 1.0,
            exists: true,
            phase: "cold".to_string(),
            party_id: Some("p1".to_string()),
            next_resolve_at: Some(5000.0),
            const_group_id: None,
            const_active: false,
            const_has_saved: false,
            has_const_session: false,
            takeover_party_id: None,
            takeover_player_id: f64::NAN,
        };
        let mut input = LeaderClaimPlanInput {
            character_id: 1.0,
            timestamp: 10_000.0,
            has_party: true,
            party_id: "p1".to_string(),
            party_status: "active".to_string(),
            party_leader_id: 1.0,
            party_takeover_player_id: f64::NAN,
            fixed_roster: false,
            party_min_size: 2.0,
            expected_members: Some(vec![1.0, 2.0]),
            members: vec![member.clone()],
        };
        let err_len = leader_claim_plan(&input);
        assert!(!err_len.ok);
        assert_eq!(err_len.reason.as_deref(), Some("party_changed"));

        input.expected_members = None;
        input.party_status = "player_taken_over".to_string();
        let err_takeover = leader_claim_plan(&input);
        assert!(!err_takeover.ok);
        assert_eq!(
            err_takeover.reason.as_deref(),
            Some("party_membership_changed")
        );
    }

    #[test]
    fn test_clan_eq_pty_needs_review_and_record_prep() {
        let review_in = EqPartyNeedsReviewInput {
            raid_failed: false,
            raid_active_or_prep: true,
            party_spot_id: "raid_spot".to_string(),
            obj_spot_id: "raid_spot".to_string(),
            obj_clan_op: Some("equipment".to_string()),
            obj_clan_id: 1.0,
            is_raid: true,
            source_level: 50.0,
            grand_boss_max_level: 58.0,
            max_target_level_gap: 10.0,
            spot_backoffs: Vec::new(),
            hp: 100.0,
            max_hp: 100.0,
            members: vec![EqPartyMemberIn {
                level: 70.0,
                step_count: 1.0,
                hunt_backoffs: Vec::new(),
            }],
        };
        // Overlevel member triggers review even when raid is active!
        assert!(clan_eq_pty_needs_review(&review_in));

        let prep = clan_eq_pty_record_outcome_prep(&EqPartyRecordOutcomePrepInput {
            obj_clan_op: Some("equipment".to_string()),
            obj_clan_id: 5.0,
            is_raid: false,
            fights: 4.0,
            after_deaths: 3.0,
            before_deaths: 1.0,
            spot_id: "s1".to_string(),
            step_count: 50.0,
            entered_at: 900.0,
            hunt_backoffs: vec![EqPartyHuntBackoff {
                spot_id: "s1".to_string(),
                until_step: 40.0,
                started_at: 1000.0,
            }],
        });
        assert!(prep.should_record);
        assert_eq!(prep.deaths, 2.0);
        assert!(prep.reset_previous_risk);
    }

    #[test]
    fn test_leader_claim_dissolve_and_retain() {
        let base_members = vec![
            LeaderClaimMemberIn {
                character_id: 1.0,
                exists: true,
                phase: "cold".to_string(),
                party_id: Some("p1".to_string()),
                next_resolve_at: Some(5000.0),
                const_group_id: None,
                const_active: false,
                const_has_saved: false,
                has_const_session: false,
                takeover_party_id: None,
                takeover_player_id: f64::NAN,
            },
            LeaderClaimMemberIn {
                character_id: 2.0,
                exists: true,
                phase: "cold".to_string(),
                party_id: Some("p1".to_string()),
                next_resolve_at: None,
                const_group_id: None,
                const_active: false,
                const_has_saved: true,
                has_const_session: true,
                takeover_party_id: None,
                takeover_player_id: f64::NAN,
            },
            LeaderClaimMemberIn {
                character_id: 3.0,
                exists: true,
                phase: "cold".to_string(),
                party_id: Some("p1".to_string()),
                next_resolve_at: Some(7000.0),
                const_group_id: None,
                const_active: false,
                const_has_saved: false,
                has_const_session: false,
                takeover_party_id: None,
                takeover_player_id: f64::NAN,
            },
        ];
        let retain_out = leader_claim_plan(&LeaderClaimPlanInput {
            character_id: 1.0,
            timestamp: 10_000.0,
            has_party: true,
            party_id: "p1".to_string(),
            party_status: "active".to_string(),
            party_leader_id: 1.0,
            party_takeover_player_id: f64::NAN,
            fixed_roster: false,
            party_min_size: 2.0,
            expected_members: Some(vec![1.0, 2.0, 3.0]),
            members: base_members.clone(),
        });
        assert!(retain_out.ok);
        assert!(!retain_out.dissolve);
        assert_eq!(retain_out.leader_id, 2.0);
        assert_eq!(retain_out.retained_ids, vec![2.0, 3.0]);
        assert_eq!(retain_out.member_plans[0].phase, "hot");
        assert_eq!(retain_out.member_plans[0].next_resolve_at, None);
        assert_eq!(retain_out.member_plans[1].const_action, "update_leader");
        assert_eq!(retain_out.member_plans[1].next_resolve_at, Some(11_000.0));

        let dissolve_out = leader_claim_plan(&LeaderClaimPlanInput {
            character_id: 1.0,
            timestamp: 10_000.0,
            has_party: true,
            party_id: "p1".to_string(),
            party_status: "active".to_string(),
            party_leader_id: 1.0,
            party_takeover_player_id: f64::NAN,
            fixed_roster: true,
            party_min_size: 2.0,
            expected_members: None,
            members: base_members,
        });
        assert!(dissolve_out.ok);
        assert!(dissolve_out.dissolve);
        assert!(dissolve_out.retained_ids.is_empty());
        assert_eq!(dissolve_out.member_plans[1].phase, "cold");
        assert!(dissolve_out.member_plans[1].force_hunting_activity);
        assert_eq!(dissolve_out.member_plans[1].const_action, "delete");
    }

    #[test]
    fn test_clan_equipment_party_policy() {
        let backoffs = vec![EqPartySpotBackoff {
            spot_id: "raid_spot".to_string(),
            deaths: 1.0,
            attempts: 1.0,
        }];
        assert!(clan_eq_pty_abandoned_raid("other", "raid_spot", true, &backoffs, 50.0, 100.0));
        assert!(!clan_eq_pty_abandoned_raid("other", "raid_spot", true, &backoffs, 20.0, 100.0));
        assert!(!clan_eq_pty_abandoned_raid("raid_spot", "raid_spot", true, &backoffs, 50.0, 100.0));

        let m = EqPartyMemberIn {
            level: 40.0,
            step_count: 10.0,
            hunt_backoffs: vec![EqPartyHuntBackoff {
                spot_id: "s1".to_string(),
                until_step: 20.0,
                started_at: 1000.0,
            }],
        };
        assert!(!clan_eq_pty_allowed(&m, "s1", Some("equipment"), 1.0, false, 45.0, 99.0, 10.0));
        assert!(clan_eq_pty_allowed(&m, "s2", Some("equipment"), 1.0, false, 45.0, 99.0, 10.0));
        assert!(!clan_eq_pty_allowed(&m, "s2", Some("equipment"), 1.0, false, 60.0, 99.0, 10.0));
    }

    #[test]
    fn test_intake_mix_and_pick() {
        let mix = intake_parse_mix(
            "humanFighter:18,humanMystic:4,elfFighter:16,elfMystic:6,darkFighter:17,darkMystic:6,orcFighter:16,orcMystic:5,dwarf:12",
        )
        .unwrap();
        let shares = intake_race_shares(&mix);
        assert!((shares[0] - 0.22).abs() < 1e-12);
        assert!((shares[4] - 0.12).abs() < 1e-12);
        assert!(intake_parse_mix("bad:1").is_err());
        assert!(intake_parse_mix("humanFighter:0").is_err());
        assert!(intake_parse_mix("humanFighter:inf").is_err());
        assert!(intake_parse_mix("humanFighter:+inf").is_err());
        assert!(intake_parse_mix("humanFighter:infinity").is_err());
        assert!(intake_parse_mix("humanFighter:nan").is_err());
        assert!(intake_parse_mix("humanFighter:Infinity").is_ok());

        let with_unknown = vec![
            IntakeClassWeight { class_id: 0, weight: 3.0 },
            IntakeClassWeight { class_id: 999, weight: 1.0 },
        ];
        let shares_unknown = intake_race_shares(&with_unknown);
        assert!((shares_unknown[0] - 0.75).abs() < 1e-12);
        assert!(shares_unknown.iter().all(|s| !s.is_nan()));

        let idx = intake_pick_class(&[0, 10], &[30.0, 0.0], "42", 30.0, &mix).unwrap();
        assert!(idx < 2);
    }

    #[test]
    fn test_persona_party_policy() {
        let base = persona_pty_base_score("social", 0.8, 0.6, 0.5);
        assert!((base - (0.8 * 55.0 + 0.6 * 25.0 + 0.5 * 10.0 + 18.0)).abs() < 1e-12);

        let intent = persona_pty_background_intent(&PersonaBackgroundIntentInput {
            drive: "social".to_string(),
            sociability: 0.8,
            commitment: 0.6,
            empathy: 0.5,
            goal_required: false,
            seeks_party: false,
            seeks_progress: false,
            progress_reason: "party_progress".to_string(),
            established_bond: true,
            char_id_part: Some("101".to_string()),
            seed_part: Some("500".to_string()),
        });
        assert_eq!(intent.reason, "established_party_bonds");
        assert_eq!(intent.score, 82.0);

        let pref = persona_pty_preference(&PersonaPreferenceInput {
            sociability: 0.7,
            commitment: 0.6,
            caution: 0.7,
            ambition: 0.8,
            empathy: 0.5,
            familiarity: 0.4,
            tank_count: 1.0,
            healer_count: 0.0,
            buffer_count: 1.0,
        });
        assert_eq!(
            pref.reasons,
            vec!["familiar_party", "social", "safe_composition"]
        );
    }

    #[test]
    fn test_hunt_tgt_pick_spawn() {
        let picked = hunt_tgt_pick_spawn(
            "p1:spot_a",
            20.0,
            -7.0,
            8.0,
            0.0,
            &[101.0, 102.0, 103.0],
            &[20.0, 50.0, 22.0],
            &[5.0, 10.0, 5.0],
        );
        assert!(picked == 101.0 || picked == 103.0);
        // Planned target present in spot wins immediately
        assert_eq!(
            hunt_tgt_pick_spawn(
                "p1:spot_a",
                20.0,
                -7.0,
                8.0,
                102.0,
                &[101.0, 102.0],
                &[20.0, 50.0],
                &[5.0, 10.0],
            ),
            102.0
        );
    }
}
