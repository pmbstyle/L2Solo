#![forbid(unsafe_code)]
//! Pure-safe Rust domain kernels for spot arrival contests, cold party
//! conflicts, competition action scheduling/telemetry, and enemy-met encounters.
//!
//! Zero external dependencies and zero `napi` coupling. Mirrors:
//! - `SpotContest.js`
//! - `ColdPartyConflict.js` (+ `ConflictParticipationPolicy.js`)
//! - `ColdCompetitionActions.js`
//! - `EnemyMet.js` (+ `RevengePolicy.js`, `ResourceCompetitionPolicy.js`,
//!   `VisibleStrength.js`, `PvpAggression.js`, `TendencyRoll.js`, `GearGradeRule.js`)

use std::collections::{HashMap, VecDeque};

use crate::{f64_cmp_asc, f64_cmp_desc, js_max, js_min};

// ---------------------------------------------------------------------------
// Shared Constants
// ---------------------------------------------------------------------------

pub const MAX_PEERS: usize = 4;
pub const MAX_DISPLACED: usize = 8;
pub const CONTEST_ROLLS: usize = 4;
pub const EVENT_TTL_MS: f64 = 10_000.0;
pub const CROWDED: f64 = 2.0;

pub const WAIT_MS: f64 = 15_000.0;
pub const CLAN_WAR_WAIT_MS: f64 = 1_000.0;
pub const STEP_MS: f64 = 1_000.0;
pub const NEARBY_XY_MAX: f64 = 1_800.0;
pub const NEARBY_Z_MAX: f64 = 500.0;
pub const MAX_CONFLICT_EVENTS: usize = 64;
pub const MAX_CONFLICT_ROSTER: usize = 18;

pub const COMPETITION_MAX_APPLIED: u32 = 4;
pub const COMPETITION_MAX_ATTEMPTS: u32 = 8;
pub const COMPETITION_BUDGET_MS: f64 = 75.0;
pub const COMPETITION_SPOT_ACTIVITY_CAP: usize = 128;

pub const ENEMY_MET_MAX_STANDING: usize = 36;

pub const TENDENCY_MIN: f64 = 0.02;
pub const TENDENCY_MAX: f64 = 0.98;
pub const FNV_OFFSET: u32 = 2_166_136_261;
pub const FNV_PRIME: u32 = 16_777_619;

pub const CLANMATE_WARMTH: f64 = (5.0 * 2.0) / 30.0;
pub const TOLERANCE_MAX: f64 = 1.15;
pub const VISIBLE_SLOPE: f64 = 2.0;
pub const WAR_HOSTILITY: f64 = 0.5;

// ---------------------------------------------------------------------------
// TendencyRoll + Numeric / Grade Helpers
// ---------------------------------------------------------------------------

#[inline]
pub fn js_num_or_zero(v: f64) -> f64 {
    if v.is_nan() || v == 0.0 {
        0.0
    } else {
        v
    }
}

#[inline]
pub fn clamp_range(v: f64, lo: f64, hi: f64) -> f64 {
    js_max(lo, js_min(hi, js_num_or_zero(v)))
}

#[inline]
pub fn clamp_01(v: f64) -> f64 {
    clamp_range(v, 0.0, 1.0)
}

#[inline]
pub fn tendency_chance(p: f64) -> f64 {
    clamp_range(p, TENDENCY_MIN, TENDENCY_MAX)
}

#[inline]
fn hash_utf16(mut h: u32, text: &str) -> u32 {
    let mut iter = text.encode_utf16().peekable();
    while let Some(unit) = iter.next() {
        h = (h ^ (unit as u32)).wrapping_mul(FNV_PRIME);
        if (0xD800..=0xDBFF).contains(&unit) {
            if let Some(&next) = iter.peek() {
                if (0xDC00..=0xDFFF).contains(&next) {
                    iter.next();
                }
            }
        }
    }
    h
}

#[inline]
fn mulberry32(h: u32) -> f64 {
    let mut t = (h ^ (h >> 15)).wrapping_mul(1 | h);
    t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t));
    ((t ^ (t >> 14)) as f64) / 4_294_967_296.0
}

pub fn format_js_number(v: f64) -> String {
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v == 0.0 {
        return "0".to_string();
    }
    if v.is_infinite() {
        return if v.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if v.fract() == 0.0 && v.abs() <= 9_007_199_254_740_991.0 {
        return format!("{}", v as i64);
    }
    format!("{v}")
}

#[derive(Debug, Clone, Copy)]
pub enum RollPart<'a> {
    Str(&'a str),
    Num(f64),
}

/// JS TendencyRoll.seeded. A vote consumes one continuous stream,
/// then a subsequent draw selects the warning.
pub fn tendency_stream(seed: &str) -> impl FnMut() -> f64 + use<> {
    let mut h = hash_utf16(FNV_OFFSET, seed);
    move || {
        h = h.wrapping_add(0x6D2B_79F5);
        mulberry32(h)
    }
}

pub fn tendency_roll(parts: &[RollPart<'_>]) -> f64 {
    let mut h = FNV_OFFSET;
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            h = (h ^ 0x3A).wrapping_mul(FNV_PRIME);
        }
        match part {
            RollPart::Str(s) => {
                h = hash_utf16(h, s);
            }
            RollPart::Num(n) => {
                let s = format_js_number(*n);
                h = hash_utf16(h, &s);
            }
        }
    }
    mulberry32(h.wrapping_add(0x6D2B_79F5))
}

#[inline]
pub fn grade_rank(grade: &str) -> u8 {
    let trimmed = grade.trim();
    if trimmed.is_empty() {
        return 0;
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "d" => 1,
        "c" => 2,
        "b" => 3,
        "a" => 4,
        "s" => 5,
        _ => 0,
    }
}

/// Lexicographical key tie-breaker matching JS `String(a).localeCompare(String(b))`
/// closely for ASCII keys (`solo:*`, `party-*`, alphanumeric ids) with deterministic total order.
#[inline]
fn cmp_key(a: &str, b: &str) -> std::cmp::Ordering {
    a.cmp(b)
}

// ---------------------------------------------------------------------------
// VisibleStrength & PvpAggression
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VisibleLook {
    pub weapon: u8,
    pub glow: u8,
    pub body: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisibleSide {
    pub look: VisibleLook,
    pub people: f64,
    pub strength: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrengthVerdict {
    Stronger,
    Weaker,
    Even,
}

#[derive(Debug, Clone)]
pub struct EquippedItemSpec {
    pub slots: Vec<i32>,
    pub rank: String,
    pub enchant: f64,
    pub has_worn_weapon_enchant: bool,
    pub worn_weapon_enchant: f64,
}

#[derive(Debug, Clone)]
pub struct ContestMemberSpec {
    pub character_id: f64,
    pub activity: String,
    pub has_spot_id: bool,
    pub hp: f64,
    pub max_hp: f64,
    pub cold_pvp_until: f64,
    pub summon_active: bool,
    pub summon_expires_at: f64,
    pub inventory: Vec<EquippedItemSpec>,
}

#[inline]
pub fn weapon_glow(enchant: f64) -> u8 {
    let level = js_num_or_zero(enchant);
    if !level.is_finite() {
        return 0;
    }
    if level >= 16.0 {
        3
    } else if level >= 7.0 {
        2
    } else if level >= 4.0 {
        1
    } else {
        0
    }
}

#[inline]
pub fn build_look(weapon_rank: Option<&str>, weapon_enchant: f64, body_rank: Option<&str>) -> VisibleLook {
    let has_weapon = matches!(weapon_rank, Some(s) if !s.is_empty());
    VisibleLook {
        weapon: weapon_rank.map(grade_rank).unwrap_or(0),
        glow: if has_weapon {
            weapon_glow(weapon_enchant)
        } else {
            0
        },
        body: body_rank.map(grade_rank).unwrap_or(0),
    }
}

#[inline]
pub fn look_rank(x: VisibleLook) -> u32 {
    ((x.weapon as u32) * 4 + (x.glow as u32)) * 6 + (x.body as u32)
}

#[inline]
pub fn compare_looks(a: VisibleLook, b: VisibleLook) -> i8 {
    let weapon = (a.weapon as i8 - b.weapon as i8).signum();
    let weapon_or_glow = if weapon != 0 {
        weapon
    } else {
        (a.glow as i8 - b.glow as i8).signum()
    };
    let body = (a.body as i8 - b.body as i8).signum();
    if weapon_or_glow * body < 0 {
        0
    } else {
        (weapon_or_glow + body).signum()
    }
}

pub fn best_look(looks: &[VisibleLook]) -> VisibleLook {
    let mut top = VisibleLook::default();
    for &x in looks {
        if look_rank(x) > look_rank(top) {
            top = x;
        }
    }
    top
}

pub fn compute_state_look(items: &[EquippedItemSpec]) -> VisibleLook {
    let mut weapon: Option<&str> = None;
    let mut enchant = 0.0;
    let mut body: Option<&str> = None;
    for item in items {
        if item.slots.iter().any(|&s| s == 7 || s == 14) {
            weapon = if item.rank.is_empty() {
                Some("none")
            } else {
                Some(item.rank.as_str())
            };
            enchant = if item.has_worn_weapon_enchant {
                item.worn_weapon_enchant
            } else {
                item.enchant
            };
        }
        if item.slots.iter().any(|&s| s == 10 || s == 15)
            && grade_rank(&item.rank) > body.map(grade_rank).unwrap_or(0)
        {
            body = if item.rank.is_empty() {
                None
            } else {
                Some(item.rank.as_str())
            };
        }
    }
    build_look(weapon, enchant, body)
}

#[inline]
pub fn state_people(member: &ContestMemberSpec, timestamp: f64) -> f64 {
    let bonus = if member.summon_active
        && js_num_or_zero(member.summon_expires_at) > timestamp
    {
        1.0
    } else {
        0.0
    };
    1.0 + bonus
}

#[inline]
pub fn state_cue(member: &ContestMemberSpec, timestamp: f64) -> bool {
    let in_seen_activity = matches!(
        member.activity.as_str(),
        "hunting" | "grouped" | "resting"
    ) && (member.activity == "resting" || member.has_spot_id);
    in_seen_activity || js_num_or_zero(member.cold_pvp_until) > timestamp
}

#[inline]
pub fn seen_condition(hp_ratio: f64, cue: bool) -> f64 {
    if !cue {
        return 1.0;
    }
    let clamped = clamp_01(hp_ratio);
    js_max(0.25, (clamped * 4.0).ceil() / 4.0)
}

#[inline]
pub fn state_seen(member: &ContestMemberSpec, timestamp: f64) -> f64 {
    let max_hp = js_max(
        1.0,
        if member.max_hp.is_nan() || member.max_hp == 0.0 {
            1.0
        } else {
            member.max_hp
        },
    );
    seen_condition(member.hp / max_hp, state_cue(member, timestamp))
}

pub fn compute_state_side(members: &[ContestMemberSpec], timestamp: f64) -> VisibleSide {
    let mut top = VisibleLook::default();
    let mut people = 0.0;
    let mut strength = 0.0;
    for m in members {
        let lk = compute_state_look(&m.inventory);
        if look_rank(lk) > look_rank(top) {
            top = lk;
        }
        let p = state_people(m, timestamp);
        people += p;
        strength += state_seen(m, timestamp) + p - 1.0;
    }
    VisibleSide {
        look: top,
        people,
        strength,
    }
}

#[inline]
pub fn verdict_of(own: VisibleSide, other: VisibleSide) -> StrengthVerdict {
    let people = own.people / js_max(1.0, other.people);
    let gear = compare_looks(own.look, other.look);
    if gear > 0 && people >= 1.0 {
        StrengthVerdict::Stronger
    } else if gear < 0 && people <= 1.0 {
        StrengthVerdict::Weaker
    } else {
        StrengthVerdict::Even
    }
}

#[inline]
pub fn normalize_aggression(value: Option<f64>) -> f64 {
    match value {
        None => 0.5,
        Some(v) if v.is_finite() => js_max(0.0, js_min(1.0, v)),
        Some(_) => 0.5,
    }
}

#[inline]
pub fn scale_chance(chance: f64, aggression: f64) -> f64 {
    let base = clamp_01(chance);
    if base == 0.0 {
        return 0.0;
    }
    let level = normalize_aggression(Some(aggression));
    if level <= 0.5 {
        base * level * 2.0
    } else {
        base + (1.0 - base) * (level * 2.0 - 1.0)
    }
}

#[inline]
pub fn retreat_multiplier(aggression: f64) -> f64 {
    let level = normalize_aggression(Some(aggression));
    if level <= 0.5 {
        2.0 / (1.0 + level * 2.0)
    } else {
        1.0 - (level - 0.5) * 0.8
    }
}

#[inline]
pub fn retreat_chance(chance: f64, aggression: f64) -> f64 {
    clamp_01(chance * retreat_multiplier(aggression))
}

#[inline]
pub fn karma_cost(
    caution: f64,
    own_karma: f64,
    target_karma: f64,
    target_flagged: bool,
    war: bool,
) -> f64 {
    if war {
        return 0.0;
    }
    if own_karma > 0.0 {
        return 1.0;
    }
    let c = clamp_01(caution);
    let target_white = !(target_karma > 0.0);
    if target_white && !target_flagged {
        0.2 + c * 0.4
    } else if target_white {
        c * 0.1
    } else {
        0.0
    }
}

// ---------------------------------------------------------------------------
// Persona, Relations, ResourceCompetitionPolicy, RevengePolicy
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PersonaTraits {
    pub sociability: f64,
    pub commitment: f64,
    pub caution: f64,
    pub ambition: f64,
    pub assertiveness: f64,
    pub empathy: f64,
    pub resilience: f64,
}

impl Default for PersonaTraits {
    fn default() -> Self {
        Self {
            sociability: 0.5,
            commitment: 0.5,
            caution: 0.5,
            ambition: 0.5,
            assertiveness: 0.5,
            empathy: 0.5,
            resilience: 0.5,
        }
    }
}

impl PersonaTraits {
    pub fn from_raw(
        sociability: Option<f64>,
        commitment: Option<f64>,
        caution: Option<f64>,
        ambition: Option<f64>,
        assertiveness: Option<f64>,
        empathy: Option<f64>,
        resilience: Option<f64>,
    ) -> Self {
        Self {
            sociability: clamp_01(sociability.unwrap_or(0.5)),
            commitment: clamp_01(commitment.unwrap_or(0.5)),
            caution: clamp_01(caution.unwrap_or(0.5)),
            ambition: clamp_01(ambition.unwrap_or(0.5)),
            assertiveness: clamp_01(assertiveness.unwrap_or(0.5)),
            empathy: clamp_01(empathy.unwrap_or(0.5)),
            resilience: clamp_01(resilience.unwrap_or(0.5)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DisciplineStage {
    #[default]
    None,
    Concern,
    Warned,
    Probation,
    ExpulsionPending,
}

impl DisciplineStage {
    pub fn parse(s: &str) -> Self {
        match s {
            "concern" => Self::Concern,
            "warned" => Self::Warned,
            "probation" => Self::Probation,
            "expulsion_pending" => Self::ExpulsionPending,
            _ => Self::None,
        }
    }

    pub fn restraint_weight(self) -> f64 {
        match self {
            Self::None => 0.0,
            Self::Concern => 0.2,
            Self::Warned => 0.4,
            Self::Probation => 0.7,
            Self::ExpulsionPending => 0.85,
        }
    }

    pub fn is_severe(self) -> bool {
        matches!(self, Self::Warned | Self::Probation | Self::ExpulsionPending)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Affiliation {
    SelfRel,
    Own,
    Ally,
    #[default]
    Stranger,
}

impl Affiliation {
    pub fn parse(s: &str) -> Self {
        match s {
            "self" => Self::SelfRel,
            "own" => Self::Own,
            "ally" => Self::Ally,
            _ => Self::Stranger,
        }
    }

    pub fn is_protected(self) -> bool {
        matches!(self, Self::SelfRel | Self::Own | Self::Ally)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FeelingRaw {
    pub affinity: f64,
    pub trust: f64,
    pub hostility: f64,
    pub fear: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RelationAssess {
    pub ready: bool,
    pub revision: f64,
    pub affiliation: Affiliation,
    pub source_clan_id: f64,
    pub target_clan_id: f64,
    pub disposition: String,
    pub personal: Option<FeelingRaw>,
    pub effective: Option<FeelingRaw>,
    pub self_discipline_stage: DisciplineStage,
    pub individual_discipline_stage: DisciplineStage,
    pub war_mutual: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Feeling {
    pub warmth: f64,
    pub hostility: f64,
    pub fear: f64,
}

#[inline]
pub fn relation_fear(rel: &RelationAssess) -> f64 {
    let p = if rel.ready {
        rel.effective.or(rel.personal)
    } else {
        None
    };
    match p {
        Some(f) => clamp_01(f.fear / 30.0),
        None => 0.0,
    }
}

#[inline]
pub fn same_clan(rel: &RelationAssess) -> bool {
    rel.source_clan_id > 0.0 && rel.source_clan_id == rel.target_clan_id
}

pub fn relation_feeling(rel: &RelationAssess) -> Feeling {
    let p = if rel.ready {
        rel.effective.or(rel.personal)
    } else {
        None
    };
    let mut result = match p {
        Some(f) => Feeling {
            warmth: clamp_range((f.affinity + f.trust * 2.0) / 30.0, -1.0, 1.0),
            hostility: clamp_01(f.hostility / 30.0),
            fear: relation_fear(rel),
        },
        None => Feeling {
            warmth: 0.0,
            hostility: 0.0,
            fear: 0.0,
        },
    };
    if same_clan(rel) {
        result.warmth = js_max(result.warmth, CLANMATE_WARMTH);
    }
    result
}

#[inline]
pub fn are_friendly(ab: &RelationAssess, ba: &RelationAssess) -> bool {
    js_min(relation_feeling(ab).warmth, relation_feeling(ba).warmth) >= CLANMATE_WARMTH
}

#[inline]
pub fn discipline_restraint(traits: &PersonaTraits, stage: DisciplineStage) -> f64 {
    1.0 - stage.restraint_weight() * (traits.commitment + traits.empathy) / 2.0
}

#[inline]
pub fn required_threshold(traits: &PersonaTraits, fear_of: f64, pvp_aggression: f64) -> f64 {
    (0.9 + 0.55 * traits.caution - 0.35 * traits.assertiveness)
        * (1.0 + clamp_01(fear_of))
        * retreat_multiplier(pvp_aggression)
}

pub fn can_win_chance(
    own: VisibleSide,
    other: VisibleSide,
    traits: &PersonaTraits,
    fear_of: f64,
    pvp_aggression: f64,
    estimated_other_strength: Option<f64>,
) -> f64 {
    let verdict = verdict_of(own, other);
    let est = estimated_other_strength.unwrap_or(other.strength);
    let ratio = own.strength / js_max(0.25, est);
    let need = required_threshold(traits, fear_of, pvp_aggression);
    let raw = match verdict {
        StrengthVerdict::Stronger => 1.0,
        StrengthVerdict::Weaker => 0.0,
        StrengthVerdict::Even => 0.5 + VISIBLE_SLOPE * (ratio - need),
    };
    tendency_chance(raw)
}

pub fn escalation_chance(
    traits: &PersonaTraits,
    toward_opponent: &RelationAssess,
    own_karma: f64,
    target_karma: f64,
    target_flagged: bool,
    war: bool,
    pvp_aggression: f64,
) -> f64 {
    if !toward_opponent.ready {
        return 0.0;
    }
    let rel = relation_feeling(toward_opponent);
    let base = clamp_range(
        0.45 + traits.assertiveness * 0.4 + rel.hostility * 0.6
            - traits.caution * 0.15
            - traits.resilience * 0.1
            - traits.empathy * 0.22
            - js_max(0.0, rel.warmth) * 0.7
            - rel.fear * 0.5,
        0.0,
        0.8,
    ) * discipline_restraint(traits, toward_opponent.self_discipline_stage)
        * (1.0 - karma_cost(traits.caution, own_karma, target_karma, target_flagged, war));
    scale_chance(base, pvp_aggression)
}

#[inline]
pub fn tolerance(traits: &PersonaTraits) -> f64 {
    1.0 + (TOLERANCE_MAX - 1.0)
        * clamp_01((traits.sociability + traits.empathy + 1.0 - traits.ambition) / 3.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompetitionAction {
    Coexist,
    OfferParty,
    Avoid,
    Contest,
    Yield,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompetitionOutcome {
    pub action: CompetitionAction,
    pub pvp_intent: bool,
    pub reason: &'static str,
    pub willing: Option<[bool; 2]>,
    pub accepted: Option<bool>,
}

#[derive(Debug, Clone, Copy)]
pub struct CompetitionUnitView {
    pub party_present: bool,
    pub size: f64,
    pub level: f64,
    pub own: VisibleSide,
    pub seen: VisibleSide,
    pub karma: f64,
    pub flagged: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn decide_competition<FRng, FWilling>(
    pressure: f64,
    actor: CompetitionUnitView,
    peer: CompetitionUnitView,
    actor_traits: &PersonaTraits,
    peer_traits: &PersonaTraits,
    toward_peer: &RelationAssess,
    toward_actor: &RelationAssess,
    pvp_aggression: f64,
    actor_est_other_strength: Option<f64>,
    peer_est_other_strength: Option<f64>,
    mut rng: FRng,
    mut roll_willing: FWilling,
) -> CompetitionOutcome
where
    FRng: FnMut() -> f64,
    FWilling: FnMut(usize, f64) -> bool,
{
    let shortage = clamp_01((pressure - 1.0) / 2.0).sqrt();
    if !(shortage > 0.0) {
        return CompetitionOutcome {
            action: CompetitionAction::Coexist,
            pvp_intent: false,
            reason: "resource_available",
            willing: None,
            accepted: None,
        };
    }

    let ab = relation_feeling(toward_peer);
    let ba = relation_feeling(toward_actor);
    let friendly_val = js_min(ab.warmth, ba.warmth);
    let hostile = js_max(
        js_max(ab.hostility, ba.hostility),
        js_max(-ab.warmth, -ba.warmth),
    );
    let can_group = (!actor.party_present || !peer.party_present)
        && (actor.level - peer.level).abs() <= 4.0
        && (actor.size + peer.size <= 5.0);

    let c0 = can_win_chance(
        actor.own,
        peer.seen,
        actor_traits,
        ab.fear,
        pvp_aggression,
        actor_est_other_strength,
    );
    let w0 = roll_willing(0, c0);
    let c1 = can_win_chance(
        peer.own,
        actor.seen,
        peer_traits,
        ba.fear,
        pvp_aggression,
        peer_est_other_strength,
    );
    let w1 = roll_willing(1, c1);
    let sides = [w0, w1];

    let cooperate = clamp_range(
        0.1 + (actor_traits.sociability + peer_traits.sociability) * 0.2
            + friendly_val * 0.35
            - hostile * 0.6,
        0.0,
        0.8,
    );
    if can_group && rng() < cooperate {
        let accept_threshold = clamp_range(
            0.15 + peer_traits.sociability * 0.35 + peer_traits.empathy * 0.15 + ba.warmth * 0.3
                - ba.hostility * 0.5,
            0.0,
            0.85,
        );
        let accepted = rng() < accept_threshold;
        return CompetitionOutcome {
            action: CompetitionAction::OfferParty,
            pvp_intent: false,
            reason: "shared_target",
            willing: Some(sides),
            accepted: Some(accepted),
        };
    }

    let outmatched = !sides[0];
    let retreat = clamp_range(
        actor_traits.caution * if outmatched { 0.65 } else { 0.15 }
            + ab.fear * 0.4
            + hostile * actor_traits.caution * 0.2,
        0.0,
        0.85,
    );
    if rng() < retreat_chance(retreat, pvp_aggression) {
        return CompetitionOutcome {
            action: CompetitionAction::Avoid,
            pvp_intent: false,
            reason: if outmatched {
                "outmatched"
            } else {
                "avoid_conflict"
            },
            willing: Some(sides),
            accepted: None,
        };
    }

    let contest = clamp_range(
        shortage
            * (0.3
                + actor_traits.ambition * 0.35
                + actor_traits.assertiveness * 0.4
                + ab.hostility * 0.25
                - actor_traits.empathy * 0.12
                - actor_traits.caution * 0.1
                - js_max(0.0, ab.warmth) * 0.6),
        0.0,
        0.85,
    ) * discipline_restraint(actor_traits, toward_peer.self_discipline_stage);

    if rng() < contest {
        let esc = escalation_chance(
            peer_traits,
            toward_actor,
            peer.karma,
            actor.karma,
            actor.flagged,
            toward_actor.war_mutual,
            pvp_aggression,
        );
        return CompetitionOutcome {
            action: CompetitionAction::Contest,
            pvp_intent: rng() < esc,
            reason: "resource_dispute",
            willing: Some(sides),
            accepted: None,
        };
    }

    CompetitionOutcome {
        action: CompetitionAction::Yield,
        pvp_intent: false,
        reason: "tolerate_competition",
        willing: Some(sides),
        accepted: None,
    }
}

#[inline]
pub fn starts_no_fight(own_karma: f64, war: bool) -> bool {
    !war && own_karma > 0.0
}

#[derive(Debug, Clone, PartialEq)]
pub struct RevengeEvaluation {
    pub chance: f64,
    pub reason: &'static str,
    pub hostility: f64,
    pub fear: f64,
}

pub fn evaluate_revenge(
    relation: &RelationAssess,
    traits: &PersonaTraits,
    own_karma: f64,
    target_karma: f64,
    target_flagged: bool,
    war: bool,
    pvp_aggression: f64,
) -> RevengeEvaluation {
    let no = |reason: &'static str| RevengeEvaluation {
        chance: 0.0,
        reason,
        hostility: 0.0,
        fear: 0.0,
    };
    if !relation.ready {
        return no("memory_unloaded");
    }
    if relation.affiliation.is_protected() {
        return no("protected_affiliation");
    }
    if starts_no_fight(own_karma, war) {
        return no("own_karma");
    }
    let personal = relation.personal;
    let feeling = relation.effective.or(personal);
    let remembered = matches!(personal, Some(p) if p.hostility >= 12.0 && p.trust <= -5.0);
    let grievance = remembered
        && matches!(feeling, Some(f) if f.hostility >= 24.0 && f.trust <= -5.0 && f.affinity <= 0.0);
    if !war && !remembered {
        return no("no_personal_grievance");
    }
    if !war && !grievance {
        return no("grievance_cooled");
    }
    if war && matches!(feeling, Some(f) if f.trust >= 5.0 && f.affinity > 0.0) {
        return no("friend");
    }
    let feeling_val = feeling.unwrap_or_default();
    let hostility = js_max(
        if war { WAR_HOSTILITY } else { 0.0 },
        clamp_01((feeling_val.hostility - 12.0) / 48.0),
    );
    let resentment = clamp_01(-(feeling_val.affinity + feeling_val.trust) / 60.0);
    let fear = relation_fear(relation);
    let restraint = discipline_restraint(traits, relation.self_discipline_stage);
    let base_chance = clamp_range(
        0.04 + hostility * 0.22 + resentment * 0.1 + traits.assertiveness * 0.18
            - traits.caution * 0.12
            - traits.empathy * 0.1
            - traits.resilience * 0.08
            - fear * 0.25,
        0.0,
        0.35,
    ) * restraint
        * (1.0 - karma_cost(traits.caution, own_karma, target_karma, target_flagged, war));
    let chance = scale_chance(base_chance, pvp_aggression);
    RevengeEvaluation {
        chance,
        reason: if chance > 0.0 {
            if grievance {
                "personal_grievance"
            } else {
                "clan_war"
            }
        } else {
            "restraint"
        },
        hostility: feeling_val.hostility,
        fear: feeling_val.fear,
    }
}

// ---------------------------------------------------------------------------
// SpotContest Engine (`bot_spot_contest_*`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct NpcSpawnEntry {
    pub self_id: f64,
    pub count: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetPressureResult {
    pub pressure: f64,
    pub capacity: f64,
    pub fraction: f64,
}

pub fn target_spawn_share(entries: &[NpcSpawnEntry], npc_id: f64) -> (f64, f64) {
    let mut count = 0.0;
    let mut total = 0.0;
    for entry in entries {
        let w = js_max(
            1.0,
            if entry.count.is_nan() || entry.count == 0.0 {
                1.0
            } else {
                entry.count
            },
        );
        total += w;
        if entry.self_id == npc_id {
            count += w;
        }
    }
    (count, total)
}

pub fn target_pressure_from_share(
    count: f64,
    total: f64,
    spot_capacity: f64,
    demand: f64,
    untargeted: f64,
) -> TargetPressureResult {
    if count == 0.0 || count.is_nan() || total == 0.0 || total.is_nan() {
        return TargetPressureResult {
            pressure: 0.0,
            capacity: 0.0,
            fraction: 0.0,
        };
    }
    let fraction = count / total;
    let capacity = js_max(1.0, spot_capacity * fraction);
    TargetPressureResult {
        pressure: (demand + untargeted * fraction) / capacity,
        capacity,
        fraction,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GrievanceRecord {
    pub key: String,
    pub source_id: f64,
    pub target_id: f64,
    pub kind: &'static str,
    pub event_type: &'static str,
    pub at: f64,
}

pub fn build_grievance(victim: f64, by: f64, step: f64, at: f64) -> GrievanceRecord {
    GrievanceRecord {
        key: format!(
            "spot:{}:{}:{}",
            format_js_number(victim),
            format_js_number(by),
            format_js_number(step)
        ),
        source_id: victim,
        target_id: by,
        kind: "character",
        event_type: "mob_contested",
        at,
    }
}

#[derive(Debug, Clone)]
pub struct ContestUnitSpec {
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
    pub members: Vec<ContestMemberSpec>,
}

#[derive(Debug, Clone)]
pub struct ContestParticipantOut {
    pub id: f64,
    pub name: String,
    pub size: f64,
    pub active_size: f64,
    pub party_id: Option<String>,
    pub party_revision: Option<f64>,
    pub revision: f64,
    pub memory_revision: f64,
}

#[derive(Debug, Clone)]
pub struct ContestEventOut {
    pub at: f64,
    pub key: String,
    pub spot_id: String,
    pub npc_id: f64,
    pub context_version: u32,
    pub decision_rolls: Vec<f64>,
    pub demand: f64,
    pub capacity: f64,
    pub pressure: f64,
    pub actor: ContestParticipantOut,
    pub peer: ContestParticipantOut,
    pub relationship: [String; 2],
    pub action: &'static str,
    pub pvp_intent: bool,
    pub reason: &'static str,
    pub willing: Vec<bool>,
}

#[derive(Debug, Clone)]
pub struct SpotContestOutcome {
    pub action: &'static str,
    pub pressure: f64,
    pub reason: Option<String>,
    pub spot_id: Option<String>,
    pub displaced: Option<Vec<f64>>,
    pub peer_idx: Option<usize>,
    pub event: Option<ContestEventOut>,
    pub notes: Vec<String>,
    pub trace_displaced: u32,
    pub trace_target_id: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReplyAnswer {
    Leave,
    Share,
    Dispute,
}

#[allow(clippy::too_many_arguments)]
pub fn run_spot_contest<FAssess, FPersona, FOwnSide, FUncertainty, FRoll>(
    spot_id: &str,
    npc_id: f64,
    untargeted: f64,
    at: f64,
    step: f64,
    pvp: bool,
    pvp_aggression: f64,
    spawn_count: f64,
    spawn_total: f64,
    spot_capacity: Option<f64>,
    arriving: &ContestUnitSpec,
    standing: &[ContestUnitSpec],
    mut assess_pair: FAssess,
    mut persona_for: FPersona,
    mut own_side_fn: FOwnSide,
    mut uncertainty_fn: FUncertainty,
    mut roll_fn: FRoll,
) -> SpotContestOutcome
where
    FAssess: FnMut(f64, f64) -> Option<(RelationAssess, RelationAssess)>,
    FPersona: FnMut(isize) -> PersonaTraits,
    FOwnSide: FnMut(isize) -> VisibleSide,
    FUncertainty: FnMut(isize) -> f64,
    FRoll: FnMut(&[RollPart<'_>]) -> f64,
{
    let mut notes = Vec::new();
    let mut peer_indices = Vec::new();
    let mut peer_hunters = 0.0;
    for (idx, u) in standing.iter().enumerate() {
        if u.npc_id == npc_id && u.key != arriving.key {
            peer_indices.push(idx);
            peer_hunters += u.hunters;
        }
    }
    let demand = arriving.hunters + peer_hunters;
    let tp = match spot_capacity {
        Some(cap) => target_pressure_from_share(spawn_count, spawn_total, cap, demand, untargeted),
        None => TargetPressureResult {
            pressure: 0.0,
            capacity: 0.0,
            fraction: 0.0,
        },
    };
    notes.push("spot:arrival:checked".to_string());
    if !(tp.pressure > 1.0) {
        return SpotContestOutcome {
            action: "coexist",
            pressure: tp.pressure,
            reason: None,
            spot_id: None,
            displaced: None,
            peer_idx: None,
            event: None,
            notes,
            trace_displaced: 0,
            trace_target_id: None,
        };
    }
    notes.push("spot:arrival:over".to_string());

    let step_str = format_js_number(step);
    let base_key = format!("spot_contest:{spot_id}:{}:{step_str}", arriving.key);
    let arriving_persona = persona_for(-1);
    let own = own_side_fn(-1);

    struct SideEntry {
        standing_idx: usize,
        side: VisibleSide,
        verdict: StrengthVerdict,
    }

    let mut sides = Vec::new();
    for &idx in &peer_indices {
        let unit = &standing[idx];
        if unit.hot {
            notes.push("spot:contest:hot_peer".to_string());
            continue;
        }
        let side = compute_state_side(&unit.members, at);
        let verdict = verdict_of(own, side);
        sides.push(SideEntry {
            standing_idx: idx,
            side,
            verdict,
        });
    }

    let mut capped = false;
    let mut relations_cache: HashMap<String, Option<(RelationAssess, RelationAssess, bool)>> =
        HashMap::new();
    let mut persona_cache: HashMap<isize, PersonaTraits> = HashMap::new();
    persona_cache.insert(-1, arriving_persona);

    let mut get_persona = |unit_idx: isize, pfn: &mut FPersona| -> PersonaTraits {
        if let Some(&t) = persona_cache.get(&unit_idx) {
            t
        } else {
            let t = pfn(unit_idx);
            persona_cache.insert(unit_idx, t);
            t
        }
    };

    let mut get_relation = |unit: &ContestUnitSpec,
                            assess: &mut FAssess,
                            notes: &mut Vec<String>|
     -> Option<(RelationAssess, RelationAssess, bool)> {
        if let Some(cached) = relations_cache.get(&unit.key) {
            return cached.clone();
        }
        let read = match assess(arriving.id, unit.id) {
            Some((ab, ba)) if ab.ready && ba.ready => {
                let is_friendly = are_friendly(&ab, &ba);
                Some((ab, ba, is_friendly))
            }
            _ => {
                notes.push("spot:contest:memory".to_string());
                None
            }
        };
        relations_cache.insert(unit.key.clone(), read.clone());
        read
    };

    let estimate_strength = |unit_idx: isize,
                             unit_id: f64,
                             seen_strength: f64,
                             sub_key: &str,
                             unc_fn: &mut FUncertainty,
                             r_fn: &mut FRoll|
     -> Option<f64> {
        let err = unc_fn(unit_idx);
        if !(err > 0.0) {
            return None;
        }
        let roll = r_fn(&[
            RollPart::Str("people_estimate"),
            RollPart::Num(unit_id),
            RollPart::Str(sub_key),
        ]);
        Some(seen_strength * (1.0 + (roll * 2.0 - 1.0) * err))
    };

    let finalize = |action: &'static str,
                    reason: &str,
                    displaced: Option<Vec<f64>>,
                    peer_idx: Option<usize>,
                    event: Option<ContestEventOut>,
                    spot_id_out: Option<String>,
                    capped_flag: bool,
                    mut notes: Vec<String>|
     -> SpotContestOutcome {
        if capped_flag {
            notes.push("spot:contest:capped".to_string());
        }
        let (final_action, final_reason, final_displaced, final_peer, final_event, final_spot_id) =
            if action == "avoid" {
                if let Some(ref holds_reason) = arriving.holds {
                    (
                        "stay",
                        holds_reason.clone(),
                        Some(displaced.unwrap_or_default()),
                        None,
                        None,
                        None,
                    )
                } else {
                    (
                        "avoid",
                        reason.to_string(),
                        displaced,
                        peer_idx,
                        event,
                        spot_id_out,
                    )
                }
            } else {
                (
                    action,
                    reason.to_string(),
                    displaced,
                    peer_idx,
                    event,
                    spot_id_out,
                )
            };
        notes.push(format!("spot:contest:{final_reason}"));
        let trace_displaced = final_displaced.as_ref().map(|d| d.len() as u32).unwrap_or(0);
        let trace_target_id = final_peer.map(|idx| standing[idx].id);
        SpotContestOutcome {
            action: final_action,
            pressure: tp.pressure,
            reason: Some(final_reason),
            spot_id: final_spot_id,
            displaced: final_displaced,
            peer_idx: final_peer,
            event: final_event,
            notes,
            trace_displaced,
            trace_target_id,
        }
    };

    // Nobody else hunts its species here: the first come holds it.
    if peer_indices.is_empty() && !(untargeted > 0.0) {
        return finalize(
            "stay",
            "first_come",
            Some(Vec::new()),
            None,
            None,
            None,
            capped,
            notes,
        );
    }

    let make_participant = |unit: &ContestUnitSpec, rel: &RelationAssess| ContestParticipantOut {
        id: unit.id,
        name: unit.name.clone(),
        size: unit.size,
        active_size: unit.hunters,
        party_id: unit.party_id.clone(),
        party_revision: unit.party_revision,
        revision: unit.revision,
        memory_revision: rel.revision,
    };

    #[allow(clippy::too_many_arguments)]
    let mut reply = |unit_idx: isize,
                     other_idx: isize,
                     ab: &RelationAssess,
                     ba: &RelationAssess,
                     at_pressure: f64,
                     peer_key: &str,
                     notes: &mut Vec<String>,
                     unc_fn: &mut FUncertainty,
                     r_fn: &mut FRoll|
     -> (ReplyAnswer, Option<ContestEventOut>) {
        let unit = if unit_idx < 0 {
            arriving
        } else {
            &standing[unit_idx as usize]
        };
        let other = if other_idx < 0 {
            arriving
        } else {
            &standing[other_idx as usize]
        };
        let sub_key = format!("{base_key}:{peer_key}");
        let mut rolls = Vec::with_capacity(CONTEST_ROLLS);
        for i in 0..CONTEST_ROLLS {
            rolls.push(r_fn(&[
                RollPart::Str("spot_contest_decision"),
                RollPart::Str(&sub_key),
                RollPart::Num(i as f64),
            ]));
        }
        let mut roll_idx = 0usize;
        let u_traits = get_persona(unit_idx, &mut persona_for);
        let o_traits = get_persona(other_idx, &mut persona_for);
        let u_own = own_side_fn(unit_idx);
        let u_seen = compute_state_side(&unit.members, at);
        let o_own = own_side_fn(other_idx);
        let o_seen = compute_state_side(&other.members, at);

        let k0 = format!("{sub_key}:0");
        let k1 = format!("{sub_key}:1");
        let u_est = estimate_strength(
            unit_idx,
            unit.id,
            o_seen.strength,
            &k0,
            unc_fn,
            r_fn,
        );
        let o_est = estimate_strength(
            other_idx,
            other.id,
            u_seen.strength,
            &k1,
            unc_fn,
            r_fn,
        );

        let u_view = CompetitionUnitView {
            party_present: unit.party_id.is_some(),
            size: unit.size,
            level: unit.level,
            own: u_own,
            seen: u_seen,
            karma: js_num_or_zero(unit.karma),
            flagged: js_num_or_zero(unit.flag_until) > at,
        };
        let o_view = CompetitionUnitView {
            party_present: other.party_id.is_some(),
            size: other.size,
            level: other.level,
            own: o_own,
            seen: o_seen,
            karma: js_num_or_zero(other.karma),
            flagged: js_num_or_zero(other.flag_until) > at,
        };

        let outcome = decide_competition(
            at_pressure,
            u_view,
            o_view,
            &u_traits,
            &o_traits,
            ab,
            ba,
            pvp_aggression,
            u_est,
            o_est,
            || {
                let v = rolls.get(roll_idx).copied().unwrap_or(0.0);
                roll_idx += 1;
                v
            },
            |idx, chance| {
                r_fn(&[
                    RollPart::Str(&sub_key),
                    RollPart::Str("can_win"),
                    RollPart::Num(idx as f64),
                ]) < chance
            },
        );

        if outcome.action == CompetitionAction::Avoid {
            return (ReplyAnswer::Leave, None);
        }
        if outcome.action == CompetitionAction::Contest && outcome.pvp_intent && pvp {
            let evt = ContestEventOut {
                at,
                key: sub_key,
                spot_id: spot_id.to_string(),
                npc_id,
                context_version: 1,
                decision_rolls: rolls,
                demand,
                capacity: tp.capacity,
                pressure: at_pressure,
                actor: make_participant(unit, ab),
                peer: make_participant(other, ba),
                relationship: [ab.disposition.clone(), ba.disposition.clone()],
                action: outcome.reason_action_str(),
                pvp_intent: true,
                reason: outcome.reason,
                willing: outcome.willing.map(|w| vec![w[0], w[1]]).unwrap_or_default(),
            };
            return (ReplyAnswer::Dispute, Some(evt));
        }
        if at_pressure <= tolerance(&u_traits) {
            return (ReplyAnswer::Share, None);
        }
        notes.push("spot:contest:past_tolerance".to_string());
        (ReplyAnswer::Leave, None)
    };

    // 1. A stranger that looks stronger holds the spot: answer the strongest one.
    let stronger: Vec<&SideEntry> = sides
        .iter()
        .filter(|e| e.verdict == StrengthVerdict::Weaker)
        .collect();
    if stronger.len() > MAX_PEERS {
        capped = true;
        return finalize(
            "avoid",
            "outmatched",
            None,
            None,
            None,
            Some(spot_id.to_string()),
            capped,
            notes,
        );
    }

    let mut holders: Vec<&SideEntry> = Vec::new();
    for &entry in &stronger {
        let unit = &standing[entry.standing_idx];
        let read = get_relation(unit, &mut assess_pair, &mut notes);
        if !read.as_ref().is_some_and(|r| r.2) {
            holders.push(entry);
        }
    }
    holders.sort_by(|a, b| {
        f64_cmp_desc(a.side.people, b.side.people)
            .then_with(|| look_rank(b.side.look).cmp(&look_rank(a.side.look)))
            .then_with(|| {
                cmp_key(
                    &standing[a.standing_idx].key,
                    &standing[b.standing_idx].key,
                )
            })
    });

    if let Some(&holder_entry) = holders.first() {
        let holder_idx = holder_entry.standing_idx;
        let holder = &standing[holder_idx];
        let read = get_relation(holder, &mut assess_pair, &mut notes);
        let (ans, evt) = match read {
            Some((ab, ba, _)) => reply(
                -1,
                holder_idx as isize,
                &ab,
                &ba,
                tp.pressure,
                &holder.key,
                &mut notes,
                &mut uncertainty_fn,
                &mut roll_fn,
            ),
            None => (ReplyAnswer::Leave, None),
        };
        return match ans {
            ReplyAnswer::Share => finalize(
                "stay",
                "tolerated",
                Some(Vec::new()),
                Some(holder_idx),
                None,
                None,
                capped,
                notes,
            ),
            ReplyAnswer::Dispute => finalize(
                "stay",
                "pvp",
                Some(Vec::new()),
                Some(holder_idx),
                evt,
                None,
                capped,
                notes,
            ),
            ReplyAnswer::Leave => finalize(
                "avoid",
                "outmatched",
                None,
                None,
                None,
                Some(spot_id.to_string()),
                capped,
                notes,
            ),
        };
    }

    // 2. Weakest strangers it looks stronger than make room, weakest first.
    let mut weaker: Vec<&SideEntry> = sides
        .iter()
        .filter(|e| {
            e.verdict == StrengthVerdict::Stronger && standing[e.standing_idx].party_id.is_none()
        })
        .collect();
    weaker.sort_by(|a, b| {
        f64_cmp_asc(a.side.people, b.side.people)
            .then_with(|| look_rank(a.side.look).cmp(&look_rank(b.side.look)))
            .then_with(|| {
                cmp_key(
                    &standing[a.standing_idx].key,
                    &standing[b.standing_idx].key,
                )
            })
    });

    let mut displaced = Vec::new();
    let mut left = demand + untargeted * tp.fraction;
    let mut freed = 0.0;
    let mut reads = 0usize;
    let mut answered = false;
    let mut stood = false;
    let mut dispute: Option<(usize, Option<ContestEventOut>)> = None;

    for entry in weaker {
        if !(left > tp.capacity) || displaced.len() >= MAX_DISPLACED {
            break;
        }
        if reads >= MAX_DISPLACED {
            capped = true;
            break;
        }
        reads += 1;
        let peer_idx = entry.standing_idx;
        let peer = &standing[peer_idx];
        let Some((ab, ba, is_friendly)) = get_relation(peer, &mut assess_pair, &mut notes) else {
            continue;
        };
        if is_friendly {
            continue;
        }
        let est = estimate_strength(
            -1,
            arriving.id,
            entry.side.strength,
            &format!("{base_key}:{}", peer.key),
            &mut uncertainty_fn,
            &mut roll_fn,
        );
        let chance = can_win_chance(
            own,
            entry.side,
            &arriving_persona,
            relation_fear(&ab),
            pvp_aggression,
            est,
        );
        let willing = roll_fn(&[
            RollPart::Str(&base_key),
            RollPart::Str("displace"),
            RollPart::Str(&peer.key),
        ]) < chance;
        if !willing {
            continue;
        }
        let (said, evt) = reply(
            peer_idx as isize,
            -1,
            &ba,
            &ab,
            left / tp.capacity,
            &peer.key,
            &mut notes,
            &mut uncertainty_fn,
            &mut roll_fn,
        );
        answered = true;
        if said == ReplyAnswer::Leave {
            displaced.push(peer.id);
            left -= peer.hunters;
            freed += peer.hunters;
            continue;
        }
        stood = true;
        if said == ReplyAnswer::Dispute {
            dispute = Some((peer_idx, evt));
            break;
        }
        notes.push("spot:contest:tolerated_standing".to_string());
    }

    if answered {
        let after = left / tp.capacity;
        if !(freed >= arriving.hunters
            || after <= tolerance(&arriving_persona)
            || (stood && after < CROWDED))
        {
            return finalize(
                "avoid",
                "outmatched",
                None,
                None,
                None,
                Some(spot_id.to_string()),
                capped,
                notes,
            );
        }
        if let Some((d_idx, d_evt)) = dispute {
            return finalize(
                "stay",
                "pvp",
                Some(displaced),
                Some(d_idx),
                d_evt,
                None,
                capped,
                notes,
            );
        }
        return finalize(
            "stay",
            "stronger",
            Some(displaced),
            None,
            None,
            None,
            capped,
            notes,
        );
    }

    // 3. Even: friends share under CROWDED, else answer the first met stranger.
    let mut met: Vec<(f64, usize)> = sides
        .iter()
        .map(|entry| {
            let u = &standing[entry.standing_idx];
            let r = roll_fn(&[
                RollPart::Str("spot_contest"),
                RollPart::Str(spot_id),
                RollPart::Str(&arriving.key),
                RollPart::Num(step),
                RollPart::Str(&u.key),
            ]);
            (r, entry.standing_idx)
        })
        .collect();
    met.sort_by(|a, b| {
        f64_cmp_asc(a.0, b.0).then_with(|| cmp_key(&standing[a.1].key, &standing[b.1].key))
    });
    if met.len() > MAX_PEERS {
        capped = true;
    }
    let crowded = tp.pressure >= CROWDED;
    let even_reason = if crowded { "crowded" } else { "even" };
    let mut readable = Vec::new();
    for &(_, idx) in met.iter().take(MAX_PEERS) {
        if let Some(read) = get_relation(&standing[idx], &mut assess_pair, &mut notes) {
            readable.push((idx, read));
        }
    }
    if !crowded && readable.iter().any(|(_, r)| r.2) {
        return finalize(
            "stay",
            "friendly_share",
            Some(Vec::new()),
            None,
            None,
            None,
            capped,
            notes,
        );
    }
    let Some((first_idx, (ab, ba, _))) = readable.into_iter().find(|(_, r)| !r.2) else {
        return finalize(
            "avoid",
            even_reason,
            None,
            None,
            None,
            Some(spot_id.to_string()),
            capped,
            notes,
        );
    };
    let first_peer = &standing[first_idx];
    let (said, evt) = reply(
        -1,
        first_idx as isize,
        &ab,
        &ba,
        tp.pressure,
        &first_peer.key,
        &mut notes,
        &mut uncertainty_fn,
        &mut roll_fn,
    );
    match said {
        ReplyAnswer::Share => finalize(
            "stay",
            "shared",
            Some(Vec::new()),
            None,
            None,
            None,
            capped,
            notes,
        ),
        ReplyAnswer::Dispute => finalize(
            "stay",
            "pvp",
            Some(Vec::new()),
            Some(first_idx),
            evt,
            None,
            capped,
            notes,
        ),
        ReplyAnswer::Leave => finalize(
            "avoid",
            even_reason,
            None,
            None,
            None,
            Some(spot_id.to_string()),
            capped,
            notes,
        ),
    }
}

impl CompetitionOutcome {
    fn reason_action_str(&self) -> &'static str {
        match self.action {
            CompetitionAction::Coexist => "coexist",
            CompetitionAction::OfferParty => "offer_party",
            CompetitionAction::Avoid => "avoid",
            CompetitionAction::Contest => "contest",
            CompetitionAction::Yield => "yield",
        }
    }
}

// ---------------------------------------------------------------------------
// ColdPartyConflict Engine (`bot_party_conflict_*`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictRole {
    Initiator,
    Target,
    Deescalate,
    Support,
    StandAside,
}

impl ConflictRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Initiator => "initiator",
            Self::Target => "target",
            Self::Deescalate => "deescalate",
            Self::Support => "support",
            Self::StandAside => "stand_aside",
        }
    }
}

pub fn conflict_reaction<FRng>(
    traits: &PersonaTraits,
    toward_principal: &RelationAssess,
    toward_opponent: &RelationAssess,
    can_participate: bool,
    mut rng: FRng,
) -> ConflictRole
where
    FRng: FnMut() -> f64,
{
    if !toward_principal.ready || !toward_opponent.ready || !can_participate {
        return ConflictRole::StandAside;
    }
    let warmth_of = |rel: &RelationAssess| -> f64 {
        let f = rel.effective.or(rel.personal).unwrap_or_default();
        clamp_range((f.affinity + f.trust) / 40.0, -1.0, 1.0)
    };
    let opp_f = toward_opponent
        .effective
        .or(toward_opponent.personal)
        .unwrap_or_default();
    let hostility = clamp_01(opp_f.hostility / 30.0);
    let opp_warmth = warmth_of(toward_opponent);
    let calm = clamp_range(
        0.1 + traits.empathy * 0.35 + js_max(0.0, opp_warmth) * 0.3 - traits.assertiveness * 0.25
            - hostility * 0.35,
        0.0,
        0.7,
    );
    if rng() < calm {
        return ConflictRole::Deescalate;
    }
    let own_bonus = if toward_principal.affiliation == Affiliation::Own {
        traits.commitment * 0.15
    } else {
        0.0
    };
    let disc_penalty = if toward_principal.individual_discipline_stage.is_severe() {
        0.15
    } else {
        0.0
    };
    let support = clamp_range(
        0.2 + traits.commitment * 0.4
            + traits.sociability * 0.1
            + warmth_of(toward_principal) * 0.3
            + hostility * 0.2
            - traits.caution * 0.2
            - js_max(0.0, opp_warmth) * 0.3
            + own_bonus
            - disc_penalty,
        0.0,
        0.9,
    );
    if rng() < support {
        ConflictRole::Support
    } else {
        ConflictRole::StandAside
    }
}

#[derive(Debug, Clone)]
pub struct ConflictSideInput {
    pub principal_id: f64,
    pub party_leader_id: Option<f64>,
    pub member_ids: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct ConflictSelectionOut {
    pub roles: Vec<(f64, ConflictRole)>,
    pub deescalated: bool,
}

pub fn select_conflict_roles<FEval, FRng>(
    sides: &[ConflictSideInput; 2],
    war: bool,
    mut eval_member: FEval,
    mut rng: FRng,
) -> Result<ConflictSelectionOut, &'static str>
where
    FEval: FnMut(usize, f64) -> Option<(PersonaTraits, RelationAssess, RelationAssess, bool, bool)>,
    FRng: FnMut() -> f64,
{
    let mut seen_ids = Vec::new();
    for side in sides {
        if side.member_ids.is_empty() || side.member_ids.len() > 9 {
            return Err("invalid conflict participants");
        }
        if !side.member_ids.contains(&side.principal_id) {
            return Err("invalid conflict participants");
        }
        for &id in &side.member_ids {
            let k = crate::f64_key(id);
            if seen_ids.contains(&k) {
                return Err("invalid conflict participants");
            }
            seen_ids.push(k);
        }
    }

    let mut roles = Vec::with_capacity(seen_ids.len());
    let mut side_deescalated = [false, false];

    for (side_idx, side) in sides.iter().enumerate() {
        let mut sorted_ids = side.member_ids.clone();
        sorted_ids.sort_by(|&a, &b| f64_cmp_asc(a, b));
        let mut deesc_count = 0usize;
        let mut leader_deesc = false;

        for id in sorted_ids {
            let role = if id == side.principal_id {
                if side_idx == 0 {
                    ConflictRole::Initiator
                } else {
                    ConflictRole::Target
                }
            } else if war {
                match eval_member(side_idx, id) {
                    Some((_, _, _, _, true)) => ConflictRole::Support,
                    _ => ConflictRole::StandAside,
                }
            } else {
                match eval_member(side_idx, id) {
                    Some((traits, tp, to, can_part, _)) => {
                        conflict_reaction(&traits, &tp, &to, can_part, &mut rng)
                    }
                    None => ConflictRole::StandAside,
                }
            };
            if role == ConflictRole::Deescalate {
                deesc_count += 1;
                if side.party_leader_id == Some(id) {
                    leader_deesc = true;
                }
            }
            roles.push((id, role));
        }

        if side.party_leader_id.is_some()
            && (leader_deesc || (deesc_count as f64) > (side.member_ids.len() as f64) / 2.0)
        {
            side_deescalated[side_idx] = true;
        }
    }

    Ok(ConflictSelectionOut {
        roles,
        deescalated: !war && (side_deescalated[0] || side_deescalated[1]),
    })
}

#[inline]
pub fn is_nearby(ax: f64, ay: f64, az: f64, bx: f64, by: f64, bz: f64) -> bool {
    let dist_xy = (ax - bx).hypot(ay - by);
    let dist_z = (az - bz).abs();
    dist_xy <= NEARBY_XY_MAX && dist_z <= NEARBY_Z_MAX
}

#[derive(Debug, Clone, Copy)]
pub struct MemberCoord {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn revenge_allowed_check(
    war: bool,
    revenge: bool,
    has_resume: bool,
    war_mutual: bool,
    relation: &RelationAssess,
    traits: &PersonaTraits,
    own_karma: f64,
    target_karma: f64,
    target_flagged: bool,
    pvp_aggression: f64,
    revenge_roll: f64,
    all_available: bool,
    side0_may_start: bool,
    same_spot: bool,
    side0_principal: MemberCoord,
    side0_members: &[MemberCoord],
    side1_principal: MemberCoord,
    side1_members: &[MemberCoord],
) -> bool {
    if war {
        return war_mutual;
    }
    if !revenge || has_resume {
        return true;
    }
    let social = evaluate_revenge(
        relation,
        traits,
        own_karma,
        target_karma,
        target_flagged,
        relation.war_mutual,
        pvp_aggression,
    );
    if !revenge_roll.is_finite() || revenge_roll < 0.0 || !(revenge_roll < social.chance) {
        return false;
    }
    if !all_available || !side0_may_start || !same_spot {
        return false;
    }
    let s0_ok = side0_members.iter().all(|m| {
        is_nearby(
            m.x,
            m.y,
            m.z,
            side0_principal.x,
            side0_principal.y,
            side0_principal.z,
        )
    });
    let s1_ok = side1_members.iter().all(|m| {
        is_nearby(
            m.x,
            m.y,
            m.z,
            side1_principal.x,
            side1_principal.y,
            side1_principal.z,
        )
    });
    s0_ok && s1_ok
}

#[derive(Debug, Clone)]
pub struct ConflictScoreIn {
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
    pub pvp_losing_side: usize,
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

#[derive(Debug, Clone)]
pub struct ConflictScoreOut {
    pub opener: u8,
    pub push_chance: f64,
    pub displaced: bool,
    pub losing_index: usize,
    pub outcome: String,
    pub wait_start: f64,
    pub wait_until: f64,
    pub wait_combat: bool,
    pub episode_at: f64,
    pub episode_action: &'static str,
    pub party_delayed: [bool; 2],
    pub party_next_resolve_at: [f64; 2],
    pub matchup: &'static str,
    pub extension_ms: f64,
    pub duration_ms: f64,
}

pub fn matchup_label(side0_party: bool, side1_party: bool) -> &'static str {
    match (side0_party, side1_party) {
        (true, true) => "party_vs_party",
        (true, false) => "party_vs_solo",
        (false, true) => "solo_vs_party",
        (false, false) => "solo_vs_solo",
    }
}

pub fn score_conflict<FRng>(input: &ConflictScoreIn, mut rng: FRng) -> ConflictScoreOut
where
    FRng: FnMut() -> f64,
{
    let opener = if input.revenge { 0 } else { 1 };
    let push_chance = if input.willing_0 == input.willing_1 {
        0.5
    } else if input.willing_0 {
        0.9
    } else {
        0.1
    };
    let threshold = if input.pvp_started { 0.5 } else { push_chance };
    let displaced = !input.deescalated && rng() < threshold;
    let losing_index = if input.pvp_started {
        input.pvp_losing_side.min(1)
    } else if displaced {
        1
    } else {
        0
    };
    let outcome = if input.pvp_started {
        format!("pvp_{}", input.pvp_outcome)
    } else if input.deescalated {
        "deescalated".to_string()
    } else if displaced {
        "displaced".to_string()
    } else {
        "held_ground".to_string()
    };

    let wait_until = if input.pvp_ongoing {
        input.timestamp + STEP_MS
    } else if input.pvp_started {
        js_max(input.timestamp, input.pvp_until)
    } else {
        input.timestamp + input.wait_ms
    };

    let delay_for_side = |idx: usize, cur_next: f64| -> (bool, f64) {
        let delayed = input.pvp_started || (!input.deescalated && idx == losing_index);
        if !delayed {
            return (false, cur_next);
        }
        let next = if input.pvp_started {
            js_max(wait_until, cur_next)
        } else {
            js_max(input.timestamp, cur_next) + input.wait_ms
        };
        (true, next)
    };

    let (d0, nr0) = delay_for_side(0, input.side0_party_next_resolve_at);
    let (d1, nr1) = delay_for_side(1, input.side1_party_next_resolve_at);

    let started_at = input.resume_started_at.unwrap_or(input.timestamp);
    let extension_ms = if input.pvp_started && input.has_encounter_expires_at && input.has_step_expires_at
    {
        js_max(0.0, input.encounter_expires_at - input.step_expires_at)
    } else {
        0.0
    };
    let duration_cap = if input.has_step_expires_at {
        input.step_expires_at
    } else {
        f64::INFINITY
    };
    let duration_ms = if input.pvp_started && !input.pvp_ongoing {
        js_min(input.combat_at + input.pvp_duration_ms, duration_cap) - started_at
    } else {
        0.0
    };

    ConflictScoreOut {
        opener,
        push_chance,
        displaced,
        losing_index,
        outcome,
        wait_start: input.timestamp,
        wait_until,
        wait_combat: input.pvp_started,
        episode_at: started_at,
        episode_action: if input.revenge { "revenge" } else { "contest" },
        party_delayed: [d0, d1],
        party_next_resolve_at: [nr0, nr1],
        matchup: matchup_label(input.side0_has_party, input.side1_has_party),
        extension_ms,
        duration_ms,
    }
}

#[derive(Debug, Clone)]
pub struct ConflictIncidentIn {
    pub source_id: f64,
    pub target_id: f64,
    pub killed: bool,
}

#[derive(Debug, Clone)]
pub struct ConflictHelpIn {
    pub source_id: f64,
    pub target_id: f64,
    pub help_type: String,
}

#[derive(Debug, Clone)]
pub struct ConflictBuiltEvent {
    pub key: String,
    pub incident_id: Option<String>,
    pub source_id: f64,
    pub target_id: f64,
    pub event_type: String,
    pub at: f64,
    pub perspective: &'static str,
    pub positive_or_aided: bool,
    pub help_idx: Option<usize>,
}

pub fn is_combat_help_type(t: &str) -> bool {
    matches!(t, "healed" | "resurrected" | "helped_in_combat")
}

#[allow(clippy::too_many_arguments)]
pub fn build_conflict_events(
    event_key: &str,
    timestamp: f64,
    resume_started_at: Option<f64>,
    has_resume: bool,
    revenge: bool,
    deescalated: bool,
    pvp_started: bool,
    side0_principal_id: f64,
    side1_principal_id: f64,
    side0_involved_ids: &[f64],
    side1_involved_ids: &[f64],
    side0_all_ids: &[f64],
    side1_all_ids: &[f64],
    incidents: &[ConflictIncidentIn],
    helps: &[ConflictHelpIn],
    resume_seen: &[String],
) -> (Vec<ConflictBuiltEvent>, Vec<String>) {
    let mut events = Vec::new();
    let mut pushed_seen = Vec::new();
    let event_at = resume_started_at.unwrap_or(timestamp);

    let classify = |target_id: f64, event_type: &str| -> (&'static str, bool) {
        let positive = is_combat_help_type(event_type);
        let aggressor_side = if revenge { side0_all_ids } else { side1_all_ids };
        let aggressor = aggressor_side.contains(&target_id);
        let perspective = if positive {
            "cooperation"
        } else if event_type == "mob_contested" {
            "aggression"
        } else if aggressor {
            if revenge {
                "aggression"
            } else {
                "provoked"
            }
        } else {
            "defense"
        };
        (perspective, positive || event_type == "aided_opponent")
    };

    if !deescalated && !has_resume && !revenge {
        for &s_id in side0_involved_ids {
            let (perspective, pos) = classify(s_id, "mob_contested");
            events.push(ConflictBuiltEvent {
                key: format!(
                    "{event_key}:{}:{}",
                    format_js_number(side1_principal_id),
                    format_js_number(s_id)
                ),
                incident_id: None,
                source_id: side1_principal_id,
                target_id: s_id,
                event_type: "mob_contested".to_string(),
                at: timestamp,
                perspective,
                positive_or_aided: pos,
                help_idx: None,
            });
        }
        for &s_id in side1_involved_ids {
            if s_id == side1_principal_id {
                continue;
            }
            let (perspective, pos) = classify(side0_principal_id, "mob_contested");
            events.push(ConflictBuiltEvent {
                key: format!(
                    "{event_key}:{}:{}",
                    format_js_number(s_id),
                    format_js_number(side0_principal_id)
                ),
                incident_id: None,
                source_id: s_id,
                target_id: side0_principal_id,
                event_type: "mob_contested".to_string(),
                at: timestamp,
                perspective,
                positive_or_aided: pos,
                help_idx: None,
            });
        }
    }

    if pvp_started {
        for inc in incidents {
            let types: &[&str] = if inc.killed {
                &["attacked", "killed"]
            } else {
                &["attacked"]
            };
            for &t in types {
                let incident_id = format!(
                    "{}:{}:{t}",
                    format_js_number(inc.source_id),
                    format_js_number(inc.target_id)
                );
                if resume_seen.contains(&incident_id) {
                    continue;
                }
                pushed_seen.push(incident_id.clone());
                let (perspective, pos) = classify(inc.target_id, t);
                events.push(ConflictBuiltEvent {
                    key: format!("{event_key}:{incident_id}"),
                    incident_id: Some(incident_id),
                    source_id: inc.source_id,
                    target_id: inc.target_id,
                    event_type: t.to_string(),
                    at: event_at,
                    perspective,
                    positive_or_aided: pos,
                    help_idx: None,
                });
            }
        }
    }

    for (h_idx, helped) in helps.iter().enumerate() {
        if events.len() >= MAX_CONFLICT_EVENTS {
            break;
        }
        let incident_id = format!(
            "{}:{}:{}",
            format_js_number(helped.source_id),
            format_js_number(helped.target_id),
            helped.help_type
        );
        if resume_seen.contains(&incident_id) {
            continue;
        }
        pushed_seen.push(incident_id.clone());
        let (perspective, pos) = classify(helped.target_id, &helped.help_type);
        events.push(ConflictBuiltEvent {
            key: format!("{event_key}:{incident_id}"),
            incident_id: Some(incident_id),
            source_id: helped.source_id,
            target_id: helped.target_id,
            event_type: helped.help_type.clone(),
            at: event_at,
            perspective,
            positive_or_aided: pos,
            help_idx: Some(h_idx),
        });
    }

    (events, pushed_seen)
}

// ---------------------------------------------------------------------------
// ColdCompetitionActions Engine (`bot_competition_*`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct CompetitionEventMeta {
    pub at: f64,
    pub action: String,
    pub pvp_intent: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompetitionSelection {
    pub next_last_scan_at: f64,
    pub selected_indices: Vec<u32>,
}

#[inline]
pub fn competition_priority(action: &str, pvp_intent: bool) -> i32 {
    if action == "revenge" || pvp_intent {
        3
    } else if action == "contest" {
        1
    } else {
        0
    }
}

pub fn competition_select_candidates(
    events: &[CompetitionEventMeta],
    forecast_at: f64,
    last_scan_at: f64,
    framed: bool,
    conflicts_enabled: bool,
    pvp_enabled: bool,
) -> CompetitionSelection {
    let next_last_scan_at = if framed {
        js_max(last_scan_at, forecast_at)
    } else {
        forecast_at
    };
    let mut matched: Vec<(u32, i32)> = Vec::new();
    for (idx, e) in events.iter().enumerate() {
        if e.at != forecast_at {
            continue;
        }
        let allowed = match e.action.as_str() {
            "contest" => conflicts_enabled,
            "revenge" => conflicts_enabled && pvp_enabled,
            "clan_war" => pvp_enabled,
            _ => false,
        };
        if allowed {
            matched.push((idx as u32, competition_priority(&e.action, e.pvp_intent)));
        }
    }
    matched.sort_by(|a, b| b.1.cmp(&a.1));
    CompetitionSelection {
        next_last_scan_at,
        selected_indices: matched.into_iter().map(|(i, _)| i).collect(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompetitionApplyCheck {
    pub valid: bool,
    pub needs_refresh: bool,
}

#[inline]
pub fn is_meeting_action(action: &str) -> bool {
    action == "revenge" || action == "clan_war"
}

pub fn competition_validate_apply(
    has_key: bool,
    at: f64,
    now: f64,
    actor_id: f64,
    peer_id: f64,
    action: &str,
    pressure: f64,
) -> CompetitionApplyCheck {
    let invalid = !has_key
        || !at.is_finite()
        || !now.is_finite()
        || at > now
        || (now - at) > EVENT_TTL_MS
        || actor_id == peer_id
        || (!is_meeting_action(action) && !(pressure > 1.0));
    if invalid {
        return CompetitionApplyCheck {
            valid: false,
            needs_refresh: false,
        };
    }
    CompetitionApplyCheck {
        valid: true,
        needs_refresh: action == "contest" || is_meeting_action(action),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompetitionRoute {
    pub dispatch: bool,
    pub wait_ms: f64,
}

pub fn competition_route_action(
    action: &str,
    any_party: bool,
    pvp_intent: bool,
    conflicts_enabled: bool,
    pvp_enabled: bool,
) -> CompetitionRoute {
    match action {
        "clan_war" if pvp_enabled => CompetitionRoute {
            dispatch: true,
            wait_ms: CLAN_WAR_WAIT_MS,
        },
        "revenge" if conflicts_enabled && pvp_enabled => CompetitionRoute {
            dispatch: true,
            wait_ms: WAIT_MS,
        },
        "contest" if (any_party || (pvp_intent && pvp_enabled)) && conflicts_enabled => {
            CompetitionRoute {
                dispatch: true,
                wait_ms: WAIT_MS,
            }
        }
        _ => CompetitionRoute {
            dispatch: false,
            wait_ms: 0.0,
        },
    }
}

#[inline]
pub fn competition_loop_gate(
    applied: u32,
    attempted: u32,
    stopping: bool,
    can_run: bool,
    elapsed_ms: f64,
) -> bool {
    applied < COMPETITION_MAX_APPLIED
        && attempted < COMPETITION_MAX_ATTEMPTS
        && !stopping
        && can_run
        && elapsed_ms.is_finite()
        && elapsed_ms < COMPETITION_BUDGET_MS
}

#[inline]
pub fn competition_mode(conflicts_enabled: bool, pvp_enabled: bool) -> &'static str {
    if conflicts_enabled {
        if pvp_enabled {
            "resource_pvp"
        } else {
            "resource_conflicts"
        }
    } else {
        "cooperation"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompetitionOutcomeTags {
    pub rejected_reason_key: Option<String>,
    pub pvp_rejected_key: Option<String>,
    pub pvp_suppressed_key: Option<String>,
    pub kind_counter: Option<&'static str>,
    pub record_spot_contest: bool,
    pub pvp_completed: bool,
    pub pvp_outcome_key: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn competition_classify_outcome(
    ok: bool,
    deescalated: bool,
    pvp: bool,
    has_encounter: bool,
    action: &str,
    pvp_intent: bool,
    reason: &str,
    detail: &str,
    pvp_reason: &str,
    outcome: &str,
) -> CompetitionOutcomeTags {
    let err_key = || {
        if !detail.is_empty() {
            detail.to_string()
        } else if !reason.is_empty() {
            reason.to_string()
        } else {
            "unknown".to_string()
        }
    };
    let rejected_reason_key = if !ok { Some(err_key()) } else { None };
    let is_pvp_tracked = pvp_intent || action == "revenge";
    let pvp_rejected_key = if is_pvp_tracked && !ok {
        Some(err_key())
    } else {
        None
    };
    let pvp_suppressed_key = if is_pvp_tracked && ok && !pvp {
        Some(if deescalated {
            "deescalated".to_string()
        } else if !pvp_reason.is_empty() {
            pvp_reason.to_string()
        } else {
            "not_started".to_string()
        })
    } else {
        None
    };
    let kind_counter = if ok {
        Some(if deescalated {
            "deescalated"
        } else if action == "revenge" {
            "revenges"
        } else if action == "contest" {
            "contests"
        } else {
            "clanWars"
        })
    } else {
        None
    };
    let record_spot_contest = ok && action == "contest" && !deescalated;
    let pvp_completed = ok && pvp && !has_encounter;
    let pvp_outcome_key = if pvp_completed {
        Some(if outcome.is_empty() {
            "finished".to_string()
        } else {
            outcome.to_string()
        })
    } else {
        None
    };
    CompetitionOutcomeTags {
        rejected_reason_key,
        pvp_rejected_key,
        pvp_suppressed_key,
        kind_counter,
        record_spot_contest,
        pvp_completed,
        pvp_outcome_key,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpotActivityRow {
    pub spot_id: String,
    pub since: f64,
    pub applied: u32,
    pub contests: u32,
    pub pvp_fights: u32,
    pub last_at: f64,
    pub last_pvp_at: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct SpotActivityLru {
    rows: VecDeque<SpotActivityRow>,
    evicted: u32,
}

impl SpotActivityLru {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, spot_id: &str, now: f64, is_contest: bool, is_pvp: bool) {
        let mut entry = if let Some(pos) = self.rows.iter().position(|r| r.spot_id == spot_id) {
            self.rows.remove(pos).unwrap()
        } else {
            SpotActivityRow {
                spot_id: spot_id.to_string(),
                since: now,
                applied: 0,
                contests: 0,
                pvp_fights: 0,
                last_at: now,
                last_pvp_at: None,
            }
        };
        entry.applied += 1;
        if is_contest {
            entry.contests += 1;
        }
        if is_pvp {
            entry.pvp_fights += 1;
            entry.last_pvp_at = Some(now);
        }
        entry.last_at = now;
        self.rows.push_back(entry);
        if self.rows.len() > COMPETITION_SPOT_ACTIVITY_CAP {
            self.rows.pop_front();
            self.evicted += 1;
        }
    }

    pub fn snapshot(&self) -> (&VecDeque<SpotActivityRow>, u32) {
        (&self.rows, self.evicted)
    }
}

// ---------------------------------------------------------------------------
// EnemyMet Engine (`bot_enemy_met_*`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct EnemyStateSpec {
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

#[inline]
pub fn enemy_met_available(state: &EnemyStateSpec, at: f64) -> bool {
    state.phase == "cold"
        && (state.activity == "hunting" || state.activity == "grouped")
        && state.hp > 0.0
        && state.has_spot_id
        && !state.has_travel
        && !state.has_wait
        && !state.has_supply_errand
        && !state.has_warehouse_workflow
        && !state.has_market_return
        && !(js_num_or_zero(state.pvp_expires_at) > at)
}

#[inline]
pub fn enemy_met_may_start(karma: f64, has_mutual_war: bool) -> bool {
    !starts_no_fight(karma, has_mutual_war)
}

#[inline]
fn enemy_takes_part(state: &EnemyStateSpec, at: f64) -> bool {
    state.phase == "hot" || enemy_met_available(state, at)
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnemyPlayerMeeting {
    pub reason: &'static str,
    pub roll: f64,
    pub chance: f64,
}

pub fn enemy_met_player<FRoll>(
    bot_id: f64,
    player_id: f64,
    stay: f64,
    social_chance: f64,
    social_reason: &str,
    mut roll_fn: FRoll,
) -> Option<EnemyPlayerMeeting>
where
    FRoll: FnMut(&[RollPart<'_>]) -> f64,
{
    if !(social_chance > 0.0) {
        return None;
    }
    let stay_num = js_num_or_zero(stay);
    let roll = roll_fn(&[
        RollPart::Str("enemy_met"),
        RollPart::Num(bot_id),
        RollPart::Num(player_id),
        RollPart::Num(stay_num),
    ]);
    if roll < social_chance {
        Some(EnemyPlayerMeeting {
            reason: if social_reason == "clan_war" {
                "clan_war"
            } else {
                "revenge"
            },
            roll,
            chance: social_chance,
        })
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnemyTraceRecord {
    pub holder_id: f64,
    pub peer_id: f64,
    pub reason: &'static str,
    pub outcome: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnemyMetResult {
    pub holder_is_arriving: bool,
    pub holder_idx: usize,
    pub peer_is_arriving: bool,
    pub peer_idx: usize,
    pub reason: &'static str,
    pub roll: f64,
    pub chance: f64,
    pub kind: &'static str,
    pub notes: Vec<String>,
    pub traces: Vec<EnemyTraceRecord>,
}

#[allow(clippy::too_many_arguments)]
pub fn enemy_met_meet<FWar, FAssess, FPersona, FRoll>(
    arriving: &[EnemyStateSpec],
    standing: &[EnemyStateSpec],
    spot_id_str: &str,
    at: f64,
    step: f64,
    pvp_aggression: f64,
    mut at_war_fn: FWar,
    mut assess_fn: FAssess,
    mut persona_fn: FPersona,
    mut roll_fn: FRoll,
) -> (Option<EnemyMetResult>, Vec<String>, Vec<EnemyTraceRecord>)
where
    FWar: FnMut(f64, f64) -> bool,
    FAssess: FnMut(bool, usize, bool, usize) -> RelationAssess,
    FPersona: FnMut(bool, usize) -> PersonaTraits,
    FRoll: FnMut(&[RollPart<'_>]) -> f64,
{
    let mut notes = Vec::new();
    let mut traces = Vec::new();

    let mut others: Vec<usize> = standing
        .iter()
        .enumerate()
        .filter(|(_, s)| enemy_takes_part(s, at))
        .map(|(i, _)| i)
        .collect();

    if others.len() > ENEMY_MET_MAX_STANDING {
        notes.push("enemy_met:capped".to_string());
        let first = arriving.first().map(|s| s.character_id).unwrap_or(0.0);
        let mut scored: Vec<(f64, usize)> = others
            .into_iter()
            .map(|idx| {
                let r = roll_fn(&[
                    RollPart::Str("enemy_met_pick"),
                    RollPart::Str(spot_id_str),
                    RollPart::Num(first),
                    RollPart::Num(step),
                    RollPart::Num(standing[idx].character_id),
                ]);
                (r, idx)
            })
            .collect();
        scored.sort_by(|a, b| {
            f64_cmp_asc(a.0, b.0).then_with(|| {
                f64_cmp_asc(
                    standing[a.1].character_id,
                    standing[b.1].character_id,
                )
            })
        });
        others = scored
            .into_iter()
            .take(ENEMY_MET_MAX_STANDING)
            .map(|(_, i)| i)
            .collect();
    }

    for (a_idx, a) in arriving.iter().enumerate() {
        if !enemy_takes_part(a, at) {
            continue;
        }
        for &b_idx in &others {
            let b = &standing[b_idx];
            if a.party_id.is_some() && a.party_id == b.party_id {
                continue;
            }
            for (h_arr, h_idx, h, p_arr, p_idx, p) in [
                (true, a_idx, a, false, b_idx, b),
                (false, b_idx, b, true, a_idx, a),
            ] {
                let remembered = h.remembered_ids.contains(&p.character_id);
                let at_war = if h.clan_id > 0.0 && p.clan_id > 0.0 {
                    at_war_fn(h.clan_id, p.clan_id)
                } else {
                    false
                };
                if !remembered && !at_war {
                    continue;
                }
                if !enemy_met_may_start(h.karma, h.has_mutual_war) {
                    continue;
                }
                let relation = assess_fn(h_arr, h_idx, p_arr, p_idx);
                let war = relation.war_mutual;
                let traits = persona_fn(h_arr, h_idx);
                let target_flagged = js_num_or_zero(p.flag_until) > at;
                let social = evaluate_revenge(
                    &relation,
                    &traits,
                    h.karma,
                    p.karma,
                    target_flagged,
                    war,
                    pvp_aggression,
                );
                if !(social.chance > 0.0) {
                    continue;
                }
                let roll = roll_fn(&[
                    RollPart::Str("enemy_met"),
                    RollPart::Num(h.character_id),
                    RollPart::Num(p.character_id),
                    RollPart::Num(step),
                ]);
                if !(roll < social.chance) {
                    continue;
                }
                let reason = if social.reason == "clan_war" {
                    "clan_war"
                } else {
                    "revenge"
                };
                let kind = if h.phase == "hot" && p.phase == "hot" {
                    "hot"
                } else if h.phase != "hot" && p.phase != "hot" {
                    "cold"
                } else {
                    "mixed"
                };
                traces.push(EnemyTraceRecord {
                    holder_id: h.character_id,
                    peer_id: p.character_id,
                    reason,
                    outcome: kind,
                });
                if kind == "mixed" {
                    notes.push("enemy_met:mixed".to_string());
                    continue;
                }
                notes.push(format!("enemy_met:{reason}"));
                return (
                    Some(EnemyMetResult {
                        holder_is_arriving: h_arr,
                        holder_idx: h_idx,
                        peer_is_arriving: p_arr,
                        peer_idx: p_idx,
                        reason,
                        roll,
                        chance: social.chance,
                        kind,
                        notes: notes.clone(),
                        traces: traces.clone(),
                    }),
                    notes,
                    traces,
                );
            }
        }
    }

    (None, notes, traces)
}

pub fn enemy_met_event_key(spot_id: &str, holder_id: f64, peer_id: f64, step: f64) -> String {
    format!(
        "enemy_met:{spot_id}:{}:{}:{}",
        format_js_number(holder_id),
        format_js_number(peer_id),
        format_js_number(step)
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnemyHotCommand {
    pub kind: &'static str,
    pub key: String,
    pub at: f64,
    pub reason: String,
    pub actor_id: f64,
    pub peer_id: f64,
    pub roll: f64,
    pub chance: f64,
}

pub fn enemy_met_hot_command(
    spot_id: &str,
    at: f64,
    step: f64,
    reason: &str,
    holder_id: f64,
    peer_id: f64,
    roll: f64,
    chance: f64,
) -> EnemyHotCommand {
    EnemyHotCommand {
        kind: "enemy_met",
        key: enemy_met_event_key(spot_id, holder_id, peer_id, step),
        at,
        reason: reason.to_string(),
        actor_id: holder_id,
        peer_id,
        roll,
        chance,
    }
}

// ---------------------------------------------------------------------------
// Comprehensive Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn neutral_traits() -> PersonaTraits {
        PersonaTraits::default()
    }

    fn member_with_grade(id: f64, grade: &str) -> ContestMemberSpec {
        ContestMemberSpec {
            character_id: id,
            activity: "hunting".to_string(),
            has_spot_id: true,
            hp: 100.0,
            max_hp: 100.0,
            cold_pvp_until: 0.0,
            summon_active: false,
            summon_expires_at: 0.0,
            inventory: if grade == "none" {
                Vec::new()
            } else {
                vec![
                    EquippedItemSpec {
                        slots: vec![7],
                        rank: grade.to_string(),
                        enchant: 0.0,
                        has_worn_weapon_enchant: false,
                        worn_weapon_enchant: 0.0,
                    },
                    EquippedItemSpec {
                        slots: vec![10],
                        rank: grade.to_string(),
                        enchant: 0.0,
                        has_worn_weapon_enchant: false,
                        worn_weapon_enchant: 0.0,
                    },
                ]
            },
        }
    }

    fn unit(id: f64, grade: &str, party_id: Option<&str>, hot: bool) -> ContestUnitSpec {
        ContestUnitSpec {
            key: party_id
                .map(|p| p.to_string())
                .unwrap_or_else(|| format!("solo:{}", format_js_number(id))),
            id,
            name: format!("Bot{}", format_js_number(id)),
            party_id: party_id.map(|p| p.to_string()),
            party_revision: None,
            size: 1.0,
            level: 20.0,
            hunters: 1.0,
            holds: None,
            npc_id: 20001.0,
            hot,
            revision: 1.0,
            karma: 0.0,
            flag_until: 0.0,
            members: vec![member_with_grade(id, grade)],
        }
    }

    fn ready_stranger_rel(src_clan: f64, tgt_clan: f64) -> RelationAssess {
        RelationAssess {
            ready: true,
            revision: 1.0,
            affiliation: Affiliation::Stranger,
            source_clan_id: src_clan,
            target_clan_id: tgt_clan,
            disposition: "neutral".to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn tendency_roll_deterministic_and_range() {
        let r1 = tendency_roll(&[
            RollPart::Str("enemy_met"),
            RollPart::Num(1.0),
            RollPart::Num(2.0),
            RollPart::Num(7.0),
        ]);
        let r2 = tendency_roll(&[
            RollPart::Str("enemy_met"),
            RollPart::Str("1"),
            RollPart::Str("2"),
            RollPart::Str("7"),
        ]);
        assert_eq!(r1, r2);
        assert!((0.0..1.0).contains(&r1));
        assert_ne!(
            r1,
            tendency_roll(&[
                RollPart::Str("enemy_met"),
                RollPart::Num(1.0),
                RollPart::Num(2.0),
                RollPart::Num(8.0),
            ])
        );
        assert_eq!(tendency_chance(f64::NAN), TENDENCY_MIN);
        assert_eq!(tendency_chance(1.5), TENDENCY_MAX);
        assert_eq!(tendency_chance(0.42), 0.42);
    }

    #[test]
    fn target_pressure_and_grievance() {
        let entries = [
            NpcSpawnEntry {
                self_id: 20001.0,
                count: 1.0,
            },
            NpcSpawnEntry {
                self_id: 20002.0,
                count: 1.0,
            },
        ];
        let (cnt, tot) = target_spawn_share(&entries, 20001.0);
        assert_eq!((cnt, tot), (1.0, 2.0));
        let tp = target_pressure_from_share(cnt, tot, 4.0, 3.0, 2.0);
        assert_eq!(tp.fraction, 0.5);
        assert_eq!(tp.capacity, 2.0);
        assert_eq!(tp.pressure, 2.0);

        let missing = target_pressure_from_share(0.0, 2.0, 4.0, 3.0, 2.0);
        assert_eq!(missing.pressure, 0.0);

        let g = build_grievance(5.0, 1.0, 3.0, 12345.0);
        assert_eq!(g.key, "spot:5:1:3");
        assert_eq!(g.event_type, "mob_contested");
    }

    #[test]
    fn visible_strength_and_glow() {
        assert_eq!(weapon_glow(0.0), 0);
        assert_eq!(weapon_glow(4.0), 1);
        assert_eq!(weapon_glow(7.0), 2);
        assert_eq!(weapon_glow(16.0), 3);
        assert_eq!(weapon_glow(f64::NAN), 0);

        let d = build_look(Some("d"), 0.0, Some("d"));
        let c = build_look(Some("c"), 0.0, Some("c"));
        let d_plus = build_look(Some("d"), 7.0, Some("d"));
        assert_eq!(compare_looks(c, d), 1);
        assert_eq!(compare_looks(d, c), -1);
        assert_eq!(compare_looks(d_plus, d), 1);

        let mixed_a = build_look(Some("c"), 0.0, Some("none"));
        let mixed_b = build_look(Some("none"), 0.0, Some("c"));
        assert_eq!(compare_looks(mixed_a, mixed_b), 0);
    }

    #[test]
    fn spot_contest_coexist_first_come_and_displacement() {
        let arriving_d = unit(1.0, "d", None, false);
        let standing_one = vec![unit(2.0, "none", None, false)];
        let coexist = run_spot_contest(
            "pure-spot",
            20001.0,
            0.0,
            1000.0,
            7.0,
            false,
            0.5,
            1.0,
            2.0,
            Some(4.0),
            &arriving_d,
            &standing_one,
            |a, b| Some((ready_stranger_rel(a, b), ready_stranger_rel(b, a))),
            |_| neutral_traits(),
            |idx| {
                let u = if idx < 0 {
                    &arriving_d
                } else {
                    &standing_one[idx as usize]
                };
                compute_state_side(&u.members, 1000.0)
            },
            |_| 0.0,
            |_| 0.0,
        );
        assert_eq!(coexist.action, "coexist");
        assert!(coexist.notes.contains(&"spot:arrival:checked".to_string()));

        // Stronger D-grade displaces weaker no-grade down to room
        let standing_four = vec![
            unit(2.0, "none", None, false),
            unit(3.0, "none", None, false),
            unit(4.0, "none", None, false),
            unit(5.0, "none", None, false),
        ];
        let win = run_spot_contest(
            "pure-spot",
            20001.0,
            0.0,
            1000.0,
            7.0,
            false,
            0.5,
            1.0,
            2.0,
            Some(4.0),
            &arriving_d,
            &standing_four,
            |_, _| Some((ready_stranger_rel(0.0, 0.0), ready_stranger_rel(0.0, 0.0))),
            |_| neutral_traits(),
            |idx| {
                let u = if idx < 0 {
                    &arriving_d
                } else {
                    &standing_four[idx as usize]
                };
                compute_state_side(&u.members, 1000.0)
            },
            |_| 0.0,
            |_| 0.0,
        );
        assert_eq!(win.action, "stay");
        assert_eq!(win.reason.as_deref(), Some("stronger"));
        assert_eq!(win.displaced, Some(vec![2.0, 3.0, 4.0]));
    }

    #[test]
    fn spot_contest_clan_share_and_holds_override() {
        let arriving_none = unit(1.0, "none", None, false);
        let standing_two = vec![
            unit(2.0, "d", None, false),
            unit(3.0, "none", None, false),
        ];
        // Clanmates share even when standing peer is stronger
        let share = run_spot_contest(
            "pure-spot",
            20001.0,
            0.0,
            1000.0,
            7.0,
            false,
            0.5,
            1.0,
            2.0,
            Some(4.0),
            &arriving_none,
            &standing_two,
            |_, b| {
                if b == 2.0 {
                    Some((ready_stranger_rel(7.0, 7.0), ready_stranger_rel(7.0, 7.0)))
                } else {
                    Some((ready_stranger_rel(0.0, 0.0), ready_stranger_rel(0.0, 0.0)))
                }
            },
            |_| neutral_traits(),
            |idx| {
                let u = if idx < 0 {
                    &arriving_none
                } else {
                    &standing_two[idx as usize]
                };
                compute_state_side(&u.members, 1000.0)
            },
            |_| 0.0,
            |_| 0.0,
        );
        assert_eq!(share.action, "stay");
        assert_eq!(share.reason.as_deref(), Some("friendly_share"));

        // Commanded unit never avoids
        let mut commanded = unit(1.0, "none", None, false);
        commanded.holds = Some("commanded".to_string());
        let hold = run_spot_contest(
            "pure-spot",
            20001.0,
            0.0,
            1000.0,
            7.0,
            false,
            0.5,
            1.0,
            2.0,
            Some(4.0),
            &commanded,
            &standing_two,
            |_, _| Some((ready_stranger_rel(0.0, 0.0), ready_stranger_rel(0.0, 0.0))),
            |_| neutral_traits(),
            |idx| {
                let u = if idx < 0 {
                    &commanded
                } else {
                    &standing_two[idx as usize]
                };
                compute_state_side(&u.members, 1000.0)
            },
            |_| 0.0,
            |_| 0.0,
        );
        assert_eq!(hold.action, "stay");
        assert_eq!(hold.reason.as_deref(), Some("commanded"));
    }

    #[test]
    fn spot_contest_nan_safety_and_sort() {
        let mut arriving = unit(1.0, "none", None, false);
        arriving.hunters = f64::NAN;
        let out = run_spot_contest(
            "nan-spot",
            20001.0,
            f64::NAN,
            1000.0,
            1.0,
            false,
            f64::NAN,
            1.0,
            2.0,
            Some(4.0),
            &arriving,
            &[],
            |_, _| None,
            |_| neutral_traits(),
            |_| compute_state_side(&arriving.members, 1000.0),
            |_| 0.0,
            |_| 0.0,
        );
        assert_eq!(out.action, "coexist");
        assert!(out.pressure.is_nan());
    }

    #[test]
    fn party_conflict_scoring_roles_and_events() {
        let sides = [
            ConflictSideInput {
                principal_id: 1.0,
                party_leader_id: Some(1.0),
                member_ids: vec![1.0, 2.0, 3.0],
            },
            ConflictSideInput {
                principal_id: 4.0,
                party_leader_id: None,
                member_ids: vec![4.0],
            },
        ];
        let sel = select_conflict_roles(
            &sides,
            false,
            |_, _| {
                Some((
                    PersonaTraits::from_raw(
                        Some(1.0),
                        Some(1.0),
                        Some(0.0),
                        None,
                        Some(1.0),
                        Some(0.0),
                        None,
                    ),
                    ready_stranger_rel(0.0, 0.0),
                    ready_stranger_rel(0.0, 0.0),
                    true,
                    false,
                ))
            },
            || 0.2,
        )
        .unwrap();
        assert!(!sel.deescalated);
        assert_eq!(sel.roles.len(), 4);

        assert!(is_nearby(0.0, 0.0, 0.0, 1800.0, 0.0, 500.0));
        assert!(!is_nearby(0.0, 0.0, 0.0, 1801.0, 0.0, 0.0));
        assert!(!is_nearby(f64::NAN, 0.0, 0.0, 0.0, 0.0, 0.0));

        let score = score_conflict(
            &ConflictScoreIn {
                event_at: 1000.0,
                timestamp: 1000.0,
                wait_ms: WAIT_MS,
                revenge: false,
                deescalated: false,
                willing_0: true,
                willing_1: false,
                pvp_started: false,
                pvp_ongoing: false,
                pvp_outcome: String::new(),
                pvp_losing_side: 1,
                pvp_until: 0.0,
                pvp_duration_ms: 0.0,
                combat_at: 1000.0,
                has_step_expires_at: false,
                step_expires_at: 0.0,
                has_encounter_expires_at: false,
                encounter_expires_at: 0.0,
                resume_started_at: None,
                side0_has_party: true,
                side1_has_party: false,
                side0_party_next_resolve_at: 5000.0,
                side1_party_next_resolve_at: 0.0,
            },
            || 0.5,
        );
        assert_eq!(score.push_chance, 0.9);
        assert!(score.displaced);
        assert_eq!(score.losing_index, 1);
        assert_eq!(score.outcome, "displaced");
        assert_eq!(score.matchup, "party_vs_solo");
        assert_eq!(score.party_delayed, [false, true]);

        let (events, seen) = build_conflict_events(
            "k",
            1000.0,
            None,
            false,
            false,
            false,
            false,
            1.0,
            4.0,
            &[1.0, 2.0, 3.0],
            &[4.0],
            &[1.0, 2.0, 3.0],
            &[4.0],
            &[],
            &[],
            &[],
        );
        assert_eq!(events.len(), 3);
        assert!(seen.is_empty());
        assert_eq!(events[0].perspective, "aggression");
    }

    #[test]
    fn competition_selection_routing_and_lru() {
        let events = vec![
            CompetitionEventMeta {
                at: 100.0,
                action: "contest".to_string(),
                pvp_intent: false,
            },
            CompetitionEventMeta {
                at: 100.0,
                action: "avoid".to_string(),
                pvp_intent: false,
            },
            CompetitionEventMeta {
                at: 100.0,
                action: "contest".to_string(),
                pvp_intent: true,
            },
            CompetitionEventMeta {
                at: 100.0,
                action: "revenge".to_string(),
                pvp_intent: false,
            },
        ];
        let sel = competition_select_candidates(&events, 100.0, 50.0, false, true, true);
        assert_eq!(sel.next_last_scan_at, 100.0);
        assert_eq!(sel.selected_indices, vec![2, 3, 0]);

        assert!(!competition_validate_apply(false, 100.0, 100.0, 1.0, 2.0, "contest", 2.0).valid);
        assert!(!competition_validate_apply(true, 100.0, 100.0, 1.0, 1.0, "contest", 2.0).valid);
        assert!(competition_validate_apply(true, 100.0, 100.0, 1.0, 2.0, "revenge", 0.0).valid);
        assert!(!competition_validate_apply(true, 100.0, 100.0, 1.0, 2.0, "contest", 1.0).valid);

        assert_eq!(
            competition_route_action("clan_war", false, false, false, true),
            CompetitionRoute {
                dispatch: true,
                wait_ms: CLAN_WAR_WAIT_MS
            }
        );
        assert_eq!(
            competition_route_action("contest", false, false, true, false),
            CompetitionRoute {
                dispatch: false,
                wait_ms: 0.0
            }
        );
        assert!(!competition_loop_gate(4, 0, false, true, 0.0));
        assert!(!competition_loop_gate(0, 8, false, true, 0.0));
        assert!(!competition_loop_gate(0, 0, false, true, 75.0));
        assert!(!competition_loop_gate(0, 0, false, true, f64::NAN));
        assert!(competition_loop_gate(3, 7, false, true, 74.9));

        let mut lru = SpotActivityLru::new();
        for i in 0..129 {
            lru.record(&format!("ground-{i}"), i as f64, true, false);
        }
        let (rows, evicted) = lru.snapshot();
        assert_eq!(rows.len(), 128);
        assert_eq!(evicted, 1);
        assert_eq!(rows.front().unwrap().spot_id, "ground-1");
    }

    #[test]
    fn enemy_met_availability_meet_and_player() {
        let mut s1 = EnemyStateSpec {
            character_id: 1.0,
            phase: "cold".to_string(),
            activity: "hunting".to_string(),
            hp: 100.0,
            has_spot_id: true,
            has_travel: false,
            has_wait: false,
            has_supply_errand: false,
            has_warehouse_workflow: false,
            has_market_return: false,
            pvp_expires_at: 0.0,
            clan_id: 10.0,
            party_id: None,
            karma: 0.0,
            flag_until: 0.0,
            has_mutual_war: true,
            remembered_ids: vec![2.0],
        };
        let mut s2 = s1.clone();
        s2.character_id = 2.0;
        s2.clan_id = 20.0;
        s2.remembered_ids = Vec::new();

        assert!(enemy_met_available(&s1, 1000.0));
        s1.has_travel = true;
        assert!(!enemy_met_available(&s1, 1000.0));
        s1.has_travel = false;

        let rel = RelationAssess {
            ready: true,
            revision: 1.0,
            affiliation: Affiliation::Stranger,
            source_clan_id: 10.0,
            target_clan_id: 20.0,
            war_mutual: true,
            ..Default::default()
        };
        let (res, notes, _) = enemy_met_meet(
            &[s1.clone()],
            &[s2.clone()],
            "spot",
            1000.0,
            7.0,
            0.5,
            |c1, c2| c1 == 10.0 && c2 == 20.0,
            |_, _, _, _| rel.clone(),
            |_, _| neutral_traits(),
            |_| 0.0,
        );
        let found = res.expect("mutual war enemies must meet");
        assert_eq!(found.reason, "clan_war");
        assert_eq!(found.kind, "cold");
        assert!(notes.contains(&"enemy_met:clan_war".to_string()));

        // Mixed cold + hot is counted & skipped
        let mut s2_hot = s2.clone();
        s2_hot.phase = "hot".to_string();
        let (mixed_res, mixed_notes, _) = enemy_met_meet(
            &[s1],
            &[s2_hot],
            "spot",
            1000.0,
            7.0,
            0.5,
            |c1, c2| c1 == 10.0 && c2 == 20.0,
            |_, _, _, _| rel.clone(),
            |_, _| neutral_traits(),
            |_| 0.0,
        );
        assert!(mixed_res.is_none());
        assert!(mixed_notes.contains(&"enemy_met:mixed".to_string()));

        let player_hit = enemy_met_player(1.0, 2.0, 3.0, 0.2, "personal_grievance", |_| 0.0);
        assert_eq!(player_hit.unwrap().reason, "revenge");
        assert!(enemy_met_player(1.0, 2.0, 3.0, 0.0, "revenge", |_| 0.0).is_none());
    }

    #[test]
    fn spot_contest_phase2_dispute_emits_post_displacement_pressure() {
        let arriving = unit(1.0, "c", None, false);
        let mut peer3 = unit(3.0, "d", None, false);
        peer3.level = 30.0;
        let standing = vec![unit(2.0, "d", None, false), peer3];
        // Aggressive traits on standing peers so we can steer peer 2 to leave and peer 3 to dispute.
        let aggressive = PersonaTraits {
            sociability: 0.2,
            commitment: 0.2,
            caution: 0.1,
            ambition: 0.9,
            assertiveness: 0.95,
            empathy: 0.1,
            resilience: 0.8,
        };
        let mut rel = ready_stranger_rel(10.0, 20.0);
        rel.personal = Some(FeelingRaw {
            affinity: -30.0,
            trust: -30.0,
            hostility: 40.0,
            fear: 0.0,
        });
        rel.effective = rel.personal;

        let out = run_spot_contest(
            "phase2-spot",
            20001.0,
            0.0,
            1000.0,
            11.0,
            true,
            1.0,
            1.0,
            1.0,
            Some(1.0),
            &arriving,
            &standing,
            |_, _| Some((rel.clone(), rel.clone())),
            |_| aggressive,
            |idx| {
                let u = if idx < 0 {
                    &arriving
                } else {
                    &standing[idx as usize]
                };
                compute_state_side(&u.members, 1000.0)
            },
            |_| 0.0,
            |parts| {
                // Make peer 2 avoid (low roll 0.0 on retreat check) and peer 3 skip retreat (0.99 on i=0) then contest/dispute (0.0 on i>=1).
                if let [RollPart::Str("spot_contest_decision"), RollPart::Str(sub_key), RollPart::Num(i)] = parts {
                    if sub_key.ends_with(":solo:3") && *i == 0.0 {
                        return 0.99;
                    }
                    return 0.0;
                }
                0.0
            },
        );
        assert_eq!(out.action, "stay");
        assert_eq!(out.reason.as_deref(), Some("pvp"));
        assert_eq!(out.pressure, 3.0);
        assert_eq!(out.displaced, Some(vec![2.0]));
        let evt = out.event.expect("phase-2 dispute must emit event");
        assert_eq!(evt.pressure, 2.0);
        assert_eq!(evt.actor.id, 3.0);
    }

    #[test]
    fn enemy_met_mutual_war_triggers_even_when_has_mutual_war_false() {
        let mut s1 = EnemyStateSpec {
            character_id: 1.0,
            phase: "cold".to_string(),
            activity: "hunting".to_string(),
            hp: 100.0,
            has_spot_id: true,
            has_travel: false,
            has_wait: false,
            has_supply_errand: false,
            has_warehouse_workflow: false,
            has_market_return: false,
            pvp_expires_at: 0.0,
            clan_id: 10.0,
            party_id: None,
            karma: 0.0,
            flag_until: 0.0,
            has_mutual_war: false,
            remembered_ids: Vec::new(),
        };
        let mut s2 = s1.clone();
        s2.character_id = 2.0;
        s2.clan_id = 20.0;
        s1.has_mutual_war = false;
        s2.has_mutual_war = false;

        let rel = RelationAssess {
            ready: true,
            revision: 1.0,
            affiliation: Affiliation::Stranger,
            source_clan_id: 10.0,
            target_clan_id: 20.0,
            war_mutual: true,
            ..Default::default()
        };
        let (res, notes, _) = enemy_met_meet(
            &[s1],
            &[s2],
            "spot",
            1000.0,
            7.0,
            0.5,
            |c1, c2| c1 == 10.0 && c2 == 20.0,
            |_, _, _, _| rel.clone(),
            |_, _| neutral_traits(),
            |_| 0.0,
        );
        let found = res.expect("mutual war must trigger even when has_mutual_war is false");
        assert_eq!(found.reason, "clan_war");
        assert!(notes.contains(&"enemy_met:clan_war".to_string()));
    }
}
