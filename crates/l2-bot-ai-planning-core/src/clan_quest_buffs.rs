//! Pure-safe Rust kernels for bot clan command parties, clan quests
//! (`ClanAmbitionQuestAI`, `ClanAllianceQuestAI`), newbie/support buffs
//! (`BotBuffs`), support movement geometry (`PartySupportMovement`), and
//! hot party cast coordination (`HotPartyCastTracker`).

use std::cmp::Ordering;
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Shared Math & Ordering Helpers
// ---------------------------------------------------------------------------

/// JS `Math.round(x)` semantics (`Math.floor(x + 0.5)`), normalizing `-0.0` to `0.0`.
#[inline]
pub fn js_round(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    let r = (x + 0.5).floor();
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

/// Total-order float comparator for `sort_by`.
#[inline]
pub fn total_cmp_f64(a: f64, b: f64) -> Ordering {
    if a == b {
        Ordering::Equal
    } else {
        a.total_cmp(&b)
    }
}

#[inline]
fn dist2d(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    (ax - bx).hypot(ay - by)
}

// ---------------------------------------------------------------------------
// 1. BotBuffs
// ---------------------------------------------------------------------------

pub const BUFF_DURATION_MS: f64 = 20.0 * 60.0 * 1000.0;
pub const REFRESH_THRESHOLD_MS: f64 = 2.0 * 60.0 * 1000.0;
pub const NEWBIE_GUIDE_MAX_LEVEL: u32 = 25;
pub const GUIDE_TOWN_RADIUS: f64 = 7500.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GuideDef {
    pub name: &'static str,
    pub npc_self_id: u32,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub head: u32,
}

pub const GUIDES: [GuideDef; 5] = [
    GuideDef {
        name: "Talking Island",
        npc_self_id: 7598,
        loc_x: -84081.0,
        loc_y: 243227.0,
        loc_z: -3723.0,
        head: 9000,
    },
    GuideDef {
        name: "Elven Village",
        npc_self_id: 7599,
        loc_x: 45475.0,
        loc_y: 48359.0,
        loc_z: -3060.0,
        head: 49152,
    },
    GuideDef {
        name: "Dark Elven Village",
        npc_self_id: 7600,
        loc_x: 12111.0,
        loc_y: 16686.0,
        loc_z: -4582.0,
        head: 63240,
    },
    GuideDef {
        name: "Dwarven Village",
        npc_self_id: 7601,
        loc_x: 115632.0,
        loc_y: -177996.0,
        loc_z: -905.0,
        head: 32768,
    },
    GuideDef {
        name: "Orc Village",
        npc_self_id: 7602,
        loc_x: -45032.0,
        loc_y: -113598.0,
        loc_z: -192.0,
        head: 32768,
    },
];

pub const NEWBIE_BUFF_TYPES: [&str; 3] = ["windwalk", "shield", "haste"];
pub const SUPPORT_BUFF_TYPES: [&str; 4] = ["might", "shield", "haste", "windwalk"];

const REBUFF_FAMILIES: [&str; 20] = [
    "wind_walk",
    "shield",
    "haste",
    "might",
    "blessed_body",
    "magic_barrier",
    "blessed_soul",
    "concentration",
    "berserker_spirit",
    "bless_shield",
    "guidance",
    "vampiric_rage",
    "acumen",
    "empower",
    "focus",
    "death_whisper",
    "agility",
    "mental_shield",
    "resist_shock",
    "wild_magic",
];

const BUFF_ALIASES: [(&str, &str); 30] = [
    ("chant_of_battle", "might"),
    ("power_of_paagrio", "might"),
    ("soul_shield", "shield"),
    ("chant_of_shielding", "shield"),
    ("chant_of_flame", "acumen"),
    ("chant_of_fire", "magic_barrier"),
    ("chant_of_fury", "haste"),
    ("chant_of_rage", "death_whisper"),
    ("chant_of_eagle", "guidance"),
    ("chant_of_vampire", "vampiric_rage"),
    ("chant_of_predator", "focus"),
    ("chant_of_evasion", "agility"),
    ("soul_of_paagrio", "empower"),
    ("wisdom_of_paagrio", "acumen"),
    ("eye_of_paagrio", "death_whisper"),
    ("vision_of_paagrio", "guidance"),
    ("protection_of_paagrio", "bless_shield"),
    ("blessing_of_paagrio", "shield"),
    ("glory_of_paagrio", "magic_barrier"),
    ("tact_of_paagrio", "agility"),
    ("rage_of_paagrio", "berserker_spirit"),
    ("body_of_avatar", "blessed_body"),
    ("prophecy_of_water", "prophecy"),
    ("prophecy_of_fire", "prophecy"),
    ("prophecy_of_wind", "prophecy"),
    ("chant_of_victory", "prophecy"),
    ("warrior_servitor", "prophecy"),
    ("wizard_servitor", "prophecy"),
    ("assassin_servitor", "prophecy"),
    ("final_servitor", "prophecy"),
];

pub fn normalize_buff_key(value: &str) -> String {
    let mut split = String::with_capacity(value.len() + 8);
    let mut prev_alnum = false;
    for ch in value.chars() {
        if prev_alnum && ch.is_ascii_uppercase() {
            split.push('_');
        }
        split.push(ch);
        prev_alnum = ch.is_ascii_lowercase() || ch.is_ascii_digit();
    }
    let trimmed = split.trim().to_lowercase();
    let mut out = String::with_capacity(trimmed.len());
    let mut in_ws = false;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            if !in_ws {
                out.push('_');
                in_ws = true;
            }
        } else {
            out.push(ch);
            in_ws = false;
        }
    }
    out
}

pub fn buff_family_key(key: &str) -> String {
    let norm = normalize_buff_key(key);
    for &(alias, canonical) in &BUFF_ALIASES {
        if alias == norm {
            return canonical.to_string();
        }
    }
    norm
}

pub fn closest_guide_index(loc_x: f64, loc_y: f64) -> usize {
    let mut best_idx = 0usize;
    let mut best_dist = dist2d(loc_x, loc_y, GUIDES[0].loc_x, GUIDES[0].loc_y);
    for (idx, guide) in GUIDES.iter().enumerate().skip(1) {
        let d = dist2d(loc_x, loc_y, guide.loc_x, guide.loc_y);
        if d < best_dist {
            best_dist = d;
            best_idx = idx;
        }
    }
    best_idx
}

pub fn guide_in_reach(loc_x: f64, loc_y: f64, guide: Option<(f64, f64)>) -> bool {
    let (gx, gy) = match guide {
        Some(pos) => pos,
        None => {
            let g = GUIDES[closest_guide_index(loc_x, loc_y)];
            (g.loc_x, g.loc_y)
        }
    };
    dist2d(loc_x, loc_y, gx, gy) <= GUIDE_TOWN_RADIUS
}

pub fn newbie_eligible(level: f64, karma: f64, require_zero_karma: bool) -> bool {
    let level_ok = level <= NEWBIE_GUIDE_MAX_LEVEL as f64;
    let karma_ok = if require_zero_karma {
        karma == 0.0
    } else {
        !(karma > 0.0)
    };
    level_ok && karma_ok
}

pub fn is_buff_rebuffable(
    key: Option<&str>,
    effect_type: Option<&str>,
    toggle: Option<bool>,
) -> bool {
    let Some(k) = key else {
        return false;
    };
    if k.is_empty() || effect_type == Some("debuff") || toggle == Some(true) {
        return false;
    }
    let family = buff_family_key(k);
    REBUFF_FAMILIES.contains(&family.as_str())
}

#[derive(Debug, Clone)]
pub struct BuffEffectEntry {
    pub key: Option<String>,
    pub effect_type: Option<String>,
    pub toggle: Option<bool>,
    pub expires_at: f64,
}

pub fn buffed_at(effects: &[BuffEffectEntry], at: f64) -> bool {
    effects.iter().any(|effect| {
        effect.expires_at > at
            && is_buff_rebuffable(
                effect.key.as_deref(),
                effect.effect_type.as_deref(),
                effect.toggle,
            )
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct BuffStateEval {
    pub missing_newbie: Vec<String>,
    pub needs_newbie_refresh: bool,
    pub next_support_buff: Option<String>,
    pub needs_support_refresh: bool,
    pub wind_walk_sec: i64,
    pub shield_sec: i64,
    pub haste_sec: i64,
    pub might_sec: i64,
}

pub fn eval_buff_state(
    eligible: bool,
    threshold_ms: f64,
    rem_wind_walk: f64,
    rem_shield: f64,
    rem_haste: f64,
    rem_might: f64,
) -> BuffStateEval {
    let mut missing_newbie = Vec::with_capacity(3);
    if rem_wind_walk <= threshold_ms {
        missing_newbie.push("windWalk".to_string());
    }
    if rem_shield <= threshold_ms {
        missing_newbie.push("shield".to_string());
    }
    if rem_haste <= threshold_ms {
        missing_newbie.push("haste".to_string());
    }
    let needs_newbie_refresh = eligible && !missing_newbie.is_empty();

    let next_support_buff = if rem_might <= threshold_ms {
        Some("might".to_string())
    } else if rem_shield <= threshold_ms {
        Some("shield".to_string())
    } else if rem_haste <= threshold_ms {
        Some("haste".to_string())
    } else if rem_wind_walk <= threshold_ms {
        Some("windwalk".to_string())
    } else {
        None
    };

    let needs_support_refresh = rem_might <= REFRESH_THRESHOLD_MS
        || rem_shield <= REFRESH_THRESHOLD_MS
        || rem_haste <= REFRESH_THRESHOLD_MS
        || rem_wind_walk <= REFRESH_THRESHOLD_MS;

    BuffStateEval {
        missing_newbie,
        needs_newbie_refresh,
        next_support_buff,
        needs_support_refresh,
        wind_walk_sec: js_round(rem_wind_walk / 1000.0) as i64,
        shield_sec: js_round(rem_shield / 1000.0) as i64,
        haste_sec: js_round(rem_haste / 1000.0) as i64,
        might_sec: js_round(rem_might / 1000.0) as i64,
    }
}

// ---------------------------------------------------------------------------
// 2. PartySupportMovement
// ---------------------------------------------------------------------------

pub const PARTY_RADIUS: f64 = 450.0;
pub const TARGET_DRIFT: f64 = 120.0;
pub const ROUTE_TOLERANCE: f64 = 64.0;
pub const REJECTED_ROUTE_TTL_MS: f64 = 5000.0;
pub const CAST_RANGE_MARGIN: f64 = 32.0;
pub const GEODATA_CELL_SIZE: f64 = 16.0;
pub const REJECTION_DUPLICATE_DIST: f64 = 32.0;
pub const MAX_REJECTIONS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point3 {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SupportRejection {
    pub goal: Point3,
    pub anchor: Point3,
    pub at: f64,
}

pub fn closest_point(target: Point3, from: Point3, to: Point3) -> Point3 {
    let dx = to.loc_x - from.loc_x;
    let dy = to.loc_y - from.loc_y;
    let length_squared = dx * dx + dy * dy;
    let ratio = if length_squared == 0.0 {
        0.0
    } else {
        (((target.loc_x - from.loc_x) * dx + (target.loc_y - from.loc_y) * dy) / length_squared)
            .clamp(0.0, 1.0)
    };
    Point3 {
        loc_x: from.loc_x + dx * ratio,
        loc_y: from.loc_y + dy * ratio,
        loc_z: from.loc_z + (to.loc_z - from.loc_z) * ratio,
    }
}

pub fn cast_position(from: Point3, target: Point3, range: f64) -> Point3 {
    let dx = target.loc_x - from.loc_x;
    let dy = target.loc_y - from.loc_y;
    let dz = target.loc_z - from.loc_z;
    let length = (dx * dx + dy * dy + dz * dz).sqrt();
    let fraction = if length > 0.0 {
        (length - range).max(0.0) / length
    } else {
        0.0
    };
    Point3 {
        loc_x: js_round(from.loc_x + dx * fraction),
        loc_y: js_round(from.loc_y + dy * fraction),
        loc_z: js_round(from.loc_z + dz * fraction),
    }
}

pub fn follow_candidates(formation: Point3, anchor: Point3) -> [Point3; 3] {
    let mid = Point3 {
        loc_x: js_round((formation.loc_x + anchor.loc_x) / 2.0),
        loc_y: js_round((formation.loc_y + anchor.loc_y) / 2.0),
        loc_z: anchor.loc_z,
    };
    [formation, mid, anchor]
}

pub fn cast_candidates(from: Point3, target: Point3, anchor: Point3, cast_range: f64) -> [Point3; 2] {
    let range = (cast_range - CAST_RANGE_MARGIN).max(0.0);
    [
        cast_position(from, target, range),
        cast_position(anchor, target, range),
    ]
}

pub fn filter_rejections(
    rejections: &[SupportRejection],
    goal: Point3,
    anchor: Point3,
    now_ms: f64,
) -> (Vec<SupportRejection>, bool) {
    let filtered: Vec<SupportRejection> = rejections
        .iter()
        .copied()
        .filter(|r| {
            now_ms - r.at < REJECTED_ROUTE_TTL_MS
                && dist2d(anchor.loc_x, anchor.loc_y, r.anchor.loc_x, r.anchor.loc_y)
                    <= TARGET_DRIFT
        })
        .collect();
    let rejected = filtered.iter().any(|r| {
        dist2d(goal.loc_x, goal.loc_y, r.goal.loc_x, r.goal.loc_y) < REJECTION_DUPLICATE_DIST
    });
    (filtered, rejected)
}

pub fn push_rejection(
    rejections: &[SupportRejection],
    goal: Point3,
    anchor: Point3,
    now_ms: f64,
) -> Vec<SupportRejection> {
    let mut next = rejections.to_vec();
    next.push(SupportRejection {
        goal,
        anchor,
        at: now_ms,
    });
    if next.len() > MAX_REJECTIONS {
        let drop_count = next.len() - MAX_REJECTIONS;
        next.drain(0..drop_count);
    }
    next
}

pub fn route_precheck(
    from: Point3,
    anchor: Point3,
    route: &[Point3],
    goal: Point3,
    complete: bool,
    max_aggro_radius: f64,
) -> (bool, f64) {
    let mut waypoints = Vec::with_capacity(route.len() + 1);
    waypoints.push(from);
    waypoints.extend_from_slice(route);

    let route_limit =
        PARTY_RADIUS.max(dist2d(from.loc_x, from.loc_y, anchor.loc_x, anchor.loc_y))
            + ROUTE_TOLERANCE;
    if dist2d(goal.loc_x, goal.loc_y, anchor.loc_x, anchor.loc_y) > PARTY_RADIUS {
        return (false, 0.0);
    }
    if complete {
        if let Some(last) = waypoints.last() {
            if dist2d(last.loc_x, last.loc_y, anchor.loc_x, anchor.loc_y) > PARTY_RADIUS {
                return (false, 0.0);
            }
        }
    }
    if waypoints
        .iter()
        .any(|p| dist2d(p.loc_x, p.loc_y, anchor.loc_x, anchor.loc_y) > route_limit)
    {
        return (false, 0.0);
    }
    let max_step = waypoints
        .iter()
        .map(|p| dist2d(from.loc_x, from.loc_y, p.loc_x, p.loc_y))
        .fold(0.0_f64, |acc, d| if d > acc { d } else { acc });
    (true, max_step + max_aggro_radius + ROUTE_TOLERANCE)
}

fn push_segment_samples(
    from: Point3,
    to: Point3,
    hazard: Point3,
    clearance: f64,
    max_z_diff: f64,
    out: &mut Vec<Point3>,
) {
    let nearest = closest_point(hazard, from, to);
    let threshold = clearance - 1e-6;
    if dist2d(nearest.loc_x, nearest.loc_y, hazard.loc_x, hazard.loc_y) >= threshold {
        return;
    }
    if (nearest.loc_z - hazard.loc_z).abs() <= max_z_diff {
        out.push(nearest);
    }

    let dx = to.loc_x - from.loc_x;
    let dy = to.loc_y - from.loc_y;
    let dz = to.loc_z - from.loc_z;
    let length = dist2d(from.loc_x, from.loc_y, to.loc_x, to.loc_y);
    if length == 0.0 {
        return;
    }
    let projection = ((hazard.loc_x - from.loc_x) * dx + (hazard.loc_y - from.loc_y) * dy) / length;
    let from_dist = dist2d(from.loc_x, from.loc_y, hazard.loc_x, hazard.loc_y);
    let perpendicular_sq = (from_dist * from_dist - projection * projection).max(0.0);
    let half_span = (threshold * threshold - perpendicular_sq).max(0.0).sqrt();
    let mut entry = ((projection - half_span) / length).max(0.0);
    let mut exit = ((projection + half_span) / length).min(1.0);
    if dz == 0.0 {
        if (from.loc_z - hazard.loc_z).abs() > max_z_diff {
            return;
        }
    } else {
        let lower = (hazard.loc_z - max_z_diff - from.loc_z) / dz;
        let upper = (hazard.loc_z + max_z_diff - from.loc_z) / dz;
        entry = entry.max(lower.min(upper));
        exit = exit.min(lower.max(upper));
    }
    if entry > exit {
        return;
    }

    let mut boundaries = vec![entry, exit];
    for (from_c, to_c) in [(from.loc_x, to.loc_x), (from.loc_y, to.loc_y)] {
        let change = to_c - from_c;
        if change == 0.0 {
            continue;
        }
        let start = from_c + change * entry;
        let end = from_c + change * exit;
        let first_boundary =
            ((start.min(end) / GEODATA_CELL_SIZE).floor() + 1.0) * GEODATA_CELL_SIZE;
        let limit = start.max(end);
        let mut boundary = first_boundary;
        while boundary < limit {
            boundaries.push((boundary - from_c) / change);
            boundary += GEODATA_CELL_SIZE;
        }
    }
    boundaries.sort_by(|a, b| total_cmp_f64(*a, *b));

    let mut try_push = |fraction: f64| {
        let sample = Point3 {
            loc_x: from.loc_x + dx * fraction,
            loc_y: from.loc_y + dy * fraction,
            loc_z: from.loc_z + dz * fraction,
        };
        if dist2d(sample.loc_x, sample.loc_y, hazard.loc_x, hazard.loc_y) < threshold
            && (sample.loc_z - hazard.loc_z).abs() <= max_z_diff
        {
            out.push(sample);
        }
    };
    try_push(entry);
    try_push(exit);
    for idx in 1..boundaries.len() {
        try_push((boundaries[idx - 1] + boundaries[idx]) / 2.0);
    }
}

pub fn hazard_samples(
    waypoints: &[Point3],
    goal: Point3,
    hazard: Point3,
    clearance: f64,
    max_z_diff: f64,
    endpoint_only: bool,
) -> Vec<Point3> {
    let mut out = Vec::new();
    if endpoint_only {
        if dist2d(goal.loc_x, goal.loc_y, hazard.loc_x, hazard.loc_y) < clearance - 1e-6
            && (goal.loc_z - hazard.loc_z).abs() <= max_z_diff
        {
            out.push(goal);
        }
        return out;
    }
    for idx in 1..waypoints.len() {
        push_segment_samples(
            waypoints[idx - 1],
            waypoints[idx],
            hazard,
            clearance,
            max_z_diff,
            &mut out,
        );
    }
    out
}

// ---------------------------------------------------------------------------
// 3. HotPartyCastTracker
// ---------------------------------------------------------------------------

pub fn cast_effect_key(
    skill_type: Option<&str>,
    effect: Option<&str>,
    stack_family: Option<&str>,
) -> Option<String> {
    if skill_type == Some("aggroDamage") {
        return Some("aggression".to_string());
    }
    let effect_lower = effect.unwrap_or("").to_lowercase();
    if matches!(
        effect_lower.as_str(),
        "root" | "sleep" | "stun" | "paralyze" | "fear"
    ) {
        return Some("control".to_string());
    }
    if let Some(sf) = stack_family {
        if !sf.is_empty() {
            return Some(sf.to_string());
        }
    }
    if !effect_lower.is_empty() {
        Some(effect_lower)
    } else {
        None
    }
}

pub fn is_damage_skill(skill_type: Option<&str>) -> bool {
    matches!(
        skill_type,
        Some("damage" | "damageEffect" | "drain" | "blow" | "deathLink" | "fatal")
    )
}

pub fn is_protected_control(
    scope_dest_id: Option<f64>,
    target_id: Option<f64>,
    effect_keys: &[String],
    pending_effects: &[String],
) -> bool {
    if let (Some(dest), Some(tid)) = (scope_dest_id, target_id) {
        if dest == tid {
            return false;
        }
    }
    if effect_keys.iter().any(|k| k == "sleep" || k == "fear") {
        return true;
    }
    pending_effects.iter().any(|e| e == "sleep" || e == "fear")
}

pub fn is_trackable(
    party_companion: bool,
    has_follow_session: bool,
    has_scope: bool,
    target_attackable: bool,
    target_online: bool,
    is_enemy_skill: bool,
) -> bool {
    ((party_companion && has_follow_session) || has_scope)
        && (target_attackable || (has_scope && target_online))
        && is_enemy_skill
}

#[derive(Debug, Clone)]
pub struct CastEntrySnapshot {
    pub same_scope: bool,
    pub same_actor: bool,
    pub skill_type: Option<String>,
    pub effect: Option<String>,
    pub stack_family: Option<String>,
    pub lands_at: f64,
    pub expected_damage: f64,
}

#[derive(Debug, Clone)]
pub struct MayCastInput {
    pub is_enemy_skill: bool,
    pub party_companion: bool,
    pub can_attack: bool,
    pub has_scope: bool,
    pub can_taunt: bool,
    pub skill_type: Option<String>,
    pub effect: Option<String>,
    pub stack_family: Option<String>,
    pub source_target: Option<String>,
    pub target_hp: f64,
    pub expected_damage: f64,
    pub hit_ms: f64,
    pub now_ms: f64,
    pub target_protected_control: bool,
    pub impairment_disabled: bool,
    pub impairment_rooted: bool,
    pub entries: Vec<CastEntrySnapshot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MayCastDecision {
    pub allowed: bool,
    pub need_area_check: bool,
}

pub fn may_cast(input: &MayCastInput) -> MayCastDecision {
    if !input.is_enemy_skill || !input.party_companion {
        return MayCastDecision {
            allowed: true,
            need_area_check: false,
        };
    }
    if !input.can_attack {
        return MayCastDecision {
            allowed: false,
            need_area_check: false,
        };
    }
    if !input.has_scope {
        return MayCastDecision {
            allowed: true,
            need_area_check: false,
        };
    }

    let key = cast_effect_key(
        input.skill_type.as_deref(),
        input.effect.as_deref(),
        input.stack_family.as_deref(),
    );
    if key.as_deref() == Some("aggression")
        && input.source_target.as_deref() != Some("aura")
        && !input.can_taunt
    {
        return MayCastDecision {
            allowed: false,
            need_area_check: false,
        };
    }

    let peer_entries: Vec<&CastEntrySnapshot> = input
        .entries
        .iter()
        .filter(|e| e.same_scope && !e.same_actor)
        .collect();

    if matches!(input.effect.as_deref(), Some("sleep" | "fear"))
        && peer_entries
            .iter()
            .any(|e| is_damage_skill(e.skill_type.as_deref()))
    {
        return MayCastDecision {
            allowed: false,
            need_area_check: false,
        };
    }

    if let Some(ref k) = key {
        if peer_entries.iter().any(|e| {
            cast_effect_key(
                e.skill_type.as_deref(),
                e.effect.as_deref(),
                e.stack_family.as_deref(),
            )
            .as_deref()
                == Some(k.as_str())
        }) {
            return MayCastDecision {
                allowed: false,
                need_area_check: false,
            };
        }
    }

    if key.as_deref() == Some("control") && (input.impairment_disabled || input.impairment_rooted) {
        return MayCastDecision {
            allowed: false,
            need_area_check: false,
        };
    }

    if input.expected_damage > 0.0 {
        if input.target_protected_control {
            return MayCastDecision {
                allowed: false,
                need_area_check: false,
            };
        }
        let cutoff = input.now_ms + input.hit_ms;
        let incoming: f64 = peer_entries
            .iter()
            .filter(|e| e.lands_at <= cutoff)
            .map(|e| e.expected_damage)
            .sum();
        if incoming >= input.target_hp && incoming > 0.0 {
            return MayCastDecision {
                allowed: false,
                need_area_check: false,
            };
        }
        if matches!(
            input.source_target.as_deref(),
            Some("area" | "front_area" | "aura")
        ) {
            return MayCastDecision {
                allowed: true,
                need_area_check: true,
            };
        }
    }

    MayCastDecision {
        allowed: true,
        need_area_check: false,
    }
}

// ---------------------------------------------------------------------------
// 4. ClanCommandParty
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCommand {
    pub matched: bool,
    pub kind: String,
    pub action: String,
    pub selector: Option<String>,
    pub order: Option<String>,
    pub party_number: Option<u32>,
    pub arg: Option<String>,
}

fn unmatched_command() -> ParsedCommand {
    ParsedCommand {
        matched: false,
        kind: String::new(),
        action: String::new(),
        selector: None,
        order: None,
        party_number: None,
        arg: None,
    }
}

fn parse_positive_u32(s: &str) -> Option<u32> {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes[0] < b'1' || bytes[0] > b'9' {
        return None;
    }
    if !bytes.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u32>().ok()
}

pub fn parse_command(text: &str) -> ParsedCommand {
    let input = text.trim();
    if !input.starts_with('.') {
        return unmatched_command();
    }
    let rest = &input[1..];
    let split_idx = rest.find(char::is_whitespace);
    let (head, tail) = match split_idx {
        Some(idx) => (&rest[..idx], Some(rest[idx..].trim())),
        None => (rest, None),
    };
    let head_lower = head.to_ascii_lowercase();

    if matches!(head_lower.as_str(), "createparty" | "parties") {
        return ParsedCommand {
            matched: true,
            kind: "manage".to_string(),
            action: head_lower,
            selector: None,
            order: None,
            party_number: None,
            arg: tail.map(|s| s.to_string()),
        };
    }

    if let Some((act_raw, num_raw)) = head_lower.split_once("-p") {
        if matches!(
            act_raw,
            "invite" | "intive" | "kick" | "leader" | "dismiss"
        ) {
            if let Some(party_number) = parse_positive_u32(num_raw) {
                let action = if act_raw == "intive" {
                    "invite".to_string()
                } else {
                    act_raw.to_string()
                };
                return ParsedCommand {
                    matched: true,
                    kind: "party_action".to_string(),
                    action,
                    selector: None,
                    order: None,
                    party_number: Some(party_number),
                    arg: tail.map(|s| s.to_string()),
                };
            }
        }
    }

    if let Some(order_raw) = tail {
        let order = order_raw.to_ascii_lowercase();
        if matches!(order.as_str(), "hold" | "follow" | "regroup") {
            let party_number = if let Some(num_str) = head_lower.strip_prefix('p') {
                match parse_positive_u32(num_str) {
                    Some(n) => Some(n),
                    None => return unmatched_command(),
                }
            } else if matches!(head_lower.as_str(), "all" | "main") {
                None
            } else {
                return unmatched_command();
            };
            return ParsedCommand {
                matched: true,
                kind: "movement".to_string(),
                action: String::new(),
                selector: Some(head_lower),
                order: Some(order),
                party_number,
                arg: None,
            };
        }
    }

    unmatched_command()
}

pub fn formation_target(
    commander_x: f64,
    commander_y: f64,
    commander_z: f64,
    commander_head: f64,
    group_number: i32,
    member_index: u32,
) -> Point3 {
    let angle = (commander_head / 65536.0) * std::f64::consts::PI * 2.0;
    let side = if group_number % 2 != 0 { 1.0 } else { -1.0 };
    let idx = member_index as f64;
    let x = -220.0 - (idx / 3.0).floor() * 100.0;
    let y = side * (300.0 + ((group_number as f64 - 1.0) / 2.0).floor() * 300.0)
        + ((member_index % 3) as f64 - 1.0) * 90.0;
    let cos_a = angle.cos();
    let sin_a = angle.sin();
    Point3 {
        loc_x: js_round(commander_x + x * cos_a - y * sin_a),
        loc_y: js_round(commander_y + x * sin_a + y * cos_a),
        loc_z: commander_z,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegroupCheckResult {
    pub active: bool,
    pub expired: bool,
}

pub fn regroup_check(
    movement: &str,
    regroup_until: f64,
    now_ms: f64,
    all_have_targets: bool,
    member_distances: &[f64],
) -> RegroupCheckResult {
    if movement != "regroup" {
        return RegroupCheckResult {
            active: false,
            expired: false,
        };
    }
    let arrived = all_have_targets && member_distances.iter().all(|&d| d <= 120.0);
    if now_ms >= regroup_until || arrived {
        RegroupCheckResult {
            active: false,
            expired: true,
        }
    } else {
        RegroupCheckResult {
            active: true,
            expired: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanAttackOutcome {
    Allow,
    Deny,
    CheckSiegeDefender,
    CheckGuardAttacking,
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate_command_can_attack(
    in_group: bool,
    regrouping: bool,
    bot_siege_party: bool,
    siege_monster_match: bool,
    bot_stay: bool,
    has_stay_location: bool,
    stay_dist_to_target: f64,
    player_siege_castle: bool,
    siege_defense_post: bool,
    focus_match: bool,
    target_is_guard: bool,
) -> CanAttackOutcome {
    if !in_group {
        return CanAttackOutcome::Allow;
    }
    if bot_siege_party && siege_monster_match {
        return CanAttackOutcome::Allow;
    }
    if !regrouping && (!bot_stay || !has_stay_location || stay_dist_to_target <= 900.0) {
        return CanAttackOutcome::Allow;
    }
    if player_siege_castle && siege_defense_post && focus_match {
        return CanAttackOutcome::CheckSiegeDefender;
    }
    if bot_siege_party && target_is_guard {
        return CanAttackOutcome::CheckGuardAttacking;
    }
    CanAttackOutcome::Deny
}

pub fn prepare_raid_decision(
    pending: bool,
    has_action: bool,
    combat: bool,
    provider_is_self: bool,
    waiting_self: bool,
    all_raid_ready: bool,
) -> u8 {
    if pending || has_action {
        return if !combat || provider_is_self || waiting_self {
            1
        } else {
            0
        };
    }
    if !combat && !all_raid_ready {
        return 2;
    }
    3
}

pub fn format_party_line(
    number: i32,
    leader_name: Option<&str>,
    roster_count: usize,
    movement: &str,
    member_names: &[String],
    member_dead: &[bool],
) -> String {
    let leader = leader_name
        .filter(|s| !s.is_empty())
        .unwrap_or("assembling");
    let members: Vec<String> = member_names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            if member_dead.get(i).copied().unwrap_or(false) {
                format!("{name} (dead)")
            } else {
                name.clone()
            }
        })
        .collect();
    format!(
        "p{number}: {leader}; {roster_count}/9; {movement}; {}",
        members.join(", ")
    )
}

// ---------------------------------------------------------------------------
// 5. ClanAmbitionQuestAI
// ---------------------------------------------------------------------------

pub const AMBITION_MANAGER_NPC: u32 = 7191;
pub const AMBITION_SEAL_ITEM: u32 = 3870;
pub const AMBITION_KEY_ITEM: u32 = 3847;
pub const AMBITION_KEYS_REQUIRED: i64 = 6;
pub const AMBITION_BOT_MIN_LEVEL: u32 = 65;
pub const AMBITION_DEATH_BACKOFF_THRESHOLD: u32 = 3;
pub const AMBITION_DEATH_BACKOFF_BASE_MS: f64 = 10.0 * 60.0 * 1000.0;
pub const AMBITION_DEATH_BACKOFF_MAX_MS: f64 = 60.0 * 60.0 * 1000.0;
pub const AMBITION_STATE_LIMIT: usize = 512;

const AMBITION_EGGS: [(u32, i64); 4] = [(3842, 10), (3841, 10), (3840, 10), (3839, 10)];
const AMBITION_GOLEM: [(u32, i64); 2] = [(3846, 10), (3844, 10)];

const TRANSIENT_ACTIVATION_REFUSALS: [&str; 19] = [
    "in_transit",
    "activation_pending",
    "player_invite_pending",
    "cold_pvp_settling",
    "already_grouped",
    "siege_supply_reserved",
    "party_meeting_trip",
    "party_transition_pending",
    "party_not_ready",
    "no_safe_activation_placement",
    "activation_prepare_failed",
    "craft_recipe_sync_failed",
    "encounter_transition_pending",
    "encounter_not_ready",
    "encounter_fence_failed",
    "encounter_changed",
    "encounter_no_safe_placement",
    "encounter_spawn_failed",
    "encounter_expired_during_spawn",
];

pub fn is_transient_activation_refusal(reason: Option<&str>) -> bool {
    let Some(r) = reason else {
        return false;
    };
    TRANSIENT_ACTIVATION_REFUSALS.contains(&r)
}

#[derive(Debug, Clone)]
pub struct AmbitionItemCount {
    pub id: u32,
    pub amount: i64,
}

#[derive(Debug, Clone)]
pub struct AmbitionStateSnapshot {
    pub attempt: Option<String>,
    pub cond: i64,
    pub fritz_kills: Option<u32>,
    pub lutz_kills: Option<u32>,
    pub kurtz_kills: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmbitionActionPlan {
    pub kind: String,
    pub event: Option<String>,
    pub encounter_kind: Option<String>,
    pub npc_id: Option<u32>,
    pub mob_ids: Vec<u32>,
}

fn item_amount(items: &[AmbitionItemCount], id: u32) -> i64 {
    items
        .iter()
        .filter(|e| e.id == id)
        .map(|e| e.amount)
        .sum()
}

pub fn ambition_progress_key(state: &AmbitionStateSnapshot, items: &[AmbitionItemCount]) -> String {
    let attempt = state.attempt.as_deref().unwrap_or("");
    let item_total: i64 = items.iter().map(|e| e.amount).sum();
    let corpse_kills = i64::from(state.fritz_kills.unwrap_or(0))
        + i64::from(state.lutz_kills.unwrap_or(0))
        + i64::from(state.kurtz_kills.unwrap_or(0));
    format!("{attempt}:{}:{item_total}:{corpse_kills}", state.cond)
}

fn npc_step_for_cond(cond: i64) -> Option<(&'static str, u32)> {
    match cond {
        1 => Some(("meet_martien", 7645)),
        3 => Some(("second", 7760)),
        4 => Some(("meet_smith", 7764)),
        6 => Some(("third", 7760)),
        7 => Some(("meet_rodemai", 7868)),
        8 => Some(("riddle", 7766)),
        9 => Some(("cemetery", 7868)),
        11 => Some(("return_scepter", 7868)),
        12 => Some(("finish", 7760)),
        _ => None,
    }
}

pub fn ambition_next_action(
    state: &AmbitionStateSnapshot,
    items: &[AmbitionItemCount],
    bot_sp: f64,
    raise_cost: f64,
) -> Option<AmbitionActionPlan> {
    if item_amount(items, AMBITION_SEAL_ITEM) > 0 {
        return if bot_sp >= raise_cost {
            Some(AmbitionActionPlan {
                kind: "talk".to_string(),
                event: Some("raise".to_string()),
                encounter_kind: None,
                npc_id: Some(AMBITION_MANAGER_NPC),
                mob_ids: Vec::new(),
            })
        } else {
            None
        };
    }

    let cond = state.cond;
    if cond == 13 {
        return Some(AmbitionActionPlan {
            kind: "talk".to_string(),
            event: Some("restore_seal".to_string()),
            encounter_kind: None,
            npc_id: Some(7760),
            mob_ids: Vec::new(),
        });
    }
    if let Some((event, npc_id)) = npc_step_for_cond(cond) {
        return Some(AmbitionActionPlan {
            kind: "talk".to_string(),
            event: Some(event.to_string()),
            encounter_kind: None,
            npc_id: Some(npc_id),
            mob_ids: Vec::new(),
        });
    }
    if cond == 0 {
        return Some(AmbitionActionPlan {
            kind: "talk".to_string(),
            event: Some("start".to_string()),
            encounter_kind: None,
            npc_id: Some(7760),
            mob_ids: Vec::new(),
        });
    }
    if cond == 2 {
        let missing: Vec<u32> = AMBITION_EGGS
            .iter()
            .filter(|&&(id, amt)| item_amount(items, id) < amt)
            .map(|&(id, _)| id)
            .collect();
        if missing.is_empty() {
            return Some(AmbitionActionPlan {
                kind: "talk".to_string(),
                event: Some("eggs".to_string()),
                encounter_kind: None,
                npc_id: Some(7645),
                mob_ids: Vec::new(),
            });
        }
        let mut farming = Vec::new();
        for id in missing {
            if id == 3842 {
                farming.push(243);
            } else if id == 3841 {
                farming.push(137);
            }
        }
        if !farming.is_empty() {
            return Some(AmbitionActionPlan {
                kind: "hunt".to_string(),
                event: None,
                encounter_kind: None,
                npc_id: None,
                mob_ids: farming,
            });
        }
        for (event, npc_id, ambush, kills) in [
            ("fritz", 7761u32, 2u32, state.fritz_kills),
            ("lutz", 7762u32, 2u32, state.lutz_kills),
            ("kurtz", 7763u32, 0u32, state.kurtz_kills),
        ] {
            if kills.is_some_and(|k| k >= ambush) {
                continue;
            }
            return Some(AmbitionActionPlan {
                kind: "encounter_or_talk".to_string(),
                event: Some(event.to_string()),
                encounter_kind: Some(event.to_string()),
                npc_id: Some(npc_id),
                mob_ids: Vec::new(),
            });
        }
        return None;
    }
    if cond == 5 {
        let has_golem = AMBITION_GOLEM
            .iter()
            .all(|&(id, amt)| item_amount(items, id) >= amt);
        return if has_golem {
            Some(AmbitionActionPlan {
                kind: "talk".to_string(),
                event: Some("research".to_string()),
                encounter_kind: None,
                npc_id: Some(7764),
                mob_ids: Vec::new(),
            })
        } else {
            Some(AmbitionActionPlan {
                kind: "hunt".to_string(),
                event: None,
                encounter_kind: None,
                npc_id: None,
                mob_ids: vec![654, 656],
            })
        };
    }
    if cond == 10 {
        return if item_amount(items, AMBITION_KEY_ITEM) < AMBITION_KEYS_REQUIRED {
            Some(AmbitionActionPlan {
                kind: "encounter_or_hunt".to_string(),
                event: None,
                encounter_kind: Some("keymaster".to_string()),
                npc_id: None,
                mob_ids: vec![668],
            })
        } else {
            Some(AmbitionActionPlan {
                kind: "encounter_or_talk_coffer".to_string(),
                event: Some("coffer".to_string()),
                encounter_kind: Some("coffer".to_string()),
                npc_id: None,
                mob_ids: vec![5181],
            })
        };
    }
    None
}

pub fn ambition_eval_recovery(
    threat_present: bool,
    hp_ratio: f64,
    mp_ratio: f64,
    should_rest_mana: bool,
    recovering: bool,
) -> bool {
    if threat_present {
        return false;
    }
    hp_ratio < 0.35
        || (should_rest_mana && mp_ratio < 0.2)
        || (recovering && (hp_ratio < 0.85 || (should_rest_mana && mp_ratio < 0.8)))
}

#[derive(Debug, Clone)]
struct DeathEntry {
    progress_key: String,
    deaths: u32,
    backoff_count: u32,
    backoff_until: f64,
    seq: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeathRecordResult {
    pub should_backoff: bool,
    pub backoff_count: u32,
    pub backoff_until: f64,
}

#[derive(Debug, Default)]
pub struct AmbitionEngine {
    death_state: HashMap<i64, DeathEntry>,
    activation_retry: HashMap<i64, (f64, u64)>,
    next_seq: u64,
}

impl AmbitionEngine {
    pub fn new() -> Self {
        Self::default()
    }

    fn sweep_death_state(&mut self, id: i64, now_ms: f64) {
        if self.death_state.contains_key(&id) || self.death_state.len() < AMBITION_STATE_LIMIT {
            return;
        }
        self.death_state
            .retain(|_, v| !(v.backoff_until > 0.0 && v.backoff_until <= now_ms));
        while self.death_state.len() >= AMBITION_STATE_LIMIT {
            let Some(oldest_id) = self
                .death_state
                .iter()
                .min_by_key(|(_, v)| v.seq)
                .map(|(k, _)| *k)
            else {
                break;
            };
            self.death_state.remove(&oldest_id);
        }
    }

    fn sweep_activation_retry(&mut self, id: i64, now_ms: f64) {
        if self.activation_retry.contains_key(&id)
            || self.activation_retry.len() < AMBITION_STATE_LIMIT
        {
            return;
        }
        self.activation_retry.retain(|_, (due, _)| *due > now_ms);
        while self.activation_retry.len() >= AMBITION_STATE_LIMIT {
            let Some(oldest_id) = self
                .activation_retry
                .iter()
                .min_by_key(|(_, (_, seq))| *seq)
                .map(|(k, _)| *k)
            else {
                break;
            };
            self.activation_retry.remove(&oldest_id);
        }
    }

    pub fn record_death(
        &mut self,
        id: i64,
        state: &AmbitionStateSnapshot,
        items: &[AmbitionItemCount],
        lacks_shots: bool,
        now_ms: f64,
    ) -> DeathRecordResult {
        let key = ambition_progress_key(state, items);
        self.sweep_death_state(id, now_ms);
        self.next_seq = self.next_seq.wrapping_add(1);
        let seq = self.next_seq;
        let mut entry = match self.death_state.get(&id) {
            Some(existing) if existing.progress_key == key => existing.clone(),
            _ => DeathEntry {
                progress_key: key,
                deaths: 0,
                backoff_count: 0,
                backoff_until: 0.0,
                seq,
            },
        };
        entry.seq = seq;
        entry.deaths = entry.deaths.saturating_add(1);
        let should_backoff = entry.deaths >= AMBITION_DEATH_BACKOFF_THRESHOLD || lacks_shots;
        if should_backoff {
            entry.backoff_count = entry.backoff_count.saturating_add(1);
            let exp = entry.backoff_count.saturating_sub(1).min(3) as i32;
            let delay = (AMBITION_DEATH_BACKOFF_BASE_MS * 2.0_f64.powi(exp))
                .min(AMBITION_DEATH_BACKOFF_MAX_MS);
            entry.backoff_until = now_ms + delay;
        }
        let result = DeathRecordResult {
            should_backoff,
            backoff_count: entry.backoff_count,
            backoff_until: entry.backoff_until,
        };
        self.death_state.insert(id, entry);
        result
    }

    pub fn clear_death_state(&mut self, id: i64) {
        self.death_state.remove(&id);
    }

    pub fn check_tick_action(
        &mut self,
        id: Option<i64>,
        eligible: bool,
        state: &AmbitionStateSnapshot,
        items: &[AmbitionItemCount],
        bot_sp: f64,
        raise_cost: f64,
        now_ms: f64,
    ) -> Option<AmbitionActionPlan> {
        if !eligible {
            if let Some(bot_id) = id {
                self.death_state.remove(&bot_id);
            }
            return None;
        }
        let key = ambition_progress_key(state, items);
        if let Some(bot_id) = id {
            if let Some(entry) = self.death_state.get(&bot_id) {
                if entry.progress_key != key {
                    self.death_state.remove(&bot_id);
                } else if entry.backoff_until > now_ms {
                    return None;
                }
            }
        }
        let action = ambition_next_action(state, items, bot_sp, raise_cost);
        if action.is_none() {
            if let Some(bot_id) = id {
                self.death_state.remove(&bot_id);
            }
        }
        action
    }

    pub fn clear_activation_retry(&mut self, id: i64) {
        self.activation_retry.remove(&id);
    }

    pub fn set_activation_retry(&mut self, id: i64, retry_ms: f64, now_ms: f64) -> f64 {
        self.sweep_activation_retry(id, now_ms);
        self.next_seq = self.next_seq.wrapping_add(1);
        let due_at = now_ms + retry_ms;
        self.activation_retry.insert(id, (due_at, self.next_seq));
        due_at
    }

    pub fn check_leader_gate(
        &mut self,
        id: i64,
        is_cold: bool,
        seal_held: bool,
        life_sp: f64,
        raise_cost: f64,
        busy_flags: bool,
        now_ms: f64,
    ) -> (&'static str, Option<f64>) {
        let death_until = self
            .death_state
            .get(&id)
            .map(|e| e.backoff_until)
            .unwrap_or(0.0);
        if !is_cold {
            self.activation_retry.remove(&id);
            return if death_until > now_ms {
                ("defer", Some(death_until))
            } else {
                ("skip", None)
            };
        }
        if seal_held && life_sp < raise_cost {
            return ("skip", None);
        }
        if death_until > now_ms {
            return ("defer", Some(death_until));
        }
        if let Some(&(due_at, _)) = self.activation_retry.get(&id) {
            if due_at > now_ms {
                return ("defer", Some(due_at));
            }
        }
        self.activation_retry.remove(&id);
        if busy_flags {
            return ("retry_later", None);
        }
        ("proceed", None)
    }

    #[cfg(test)]
    pub fn death_state_len(&self) -> usize {
        self.death_state.len()
    }

    #[cfg(test)]
    pub fn activation_retry_len(&self) -> usize {
        self.activation_retry.len()
    }
}

// ---------------------------------------------------------------------------
// 6. ClanAllianceQuestAI
// ---------------------------------------------------------------------------

pub fn alliance_landing_candidates(center_x: f64, center_y: f64, bot_id: f64) -> Vec<(f64, f64)> {
    let start = if bot_id.is_finite() {
        (bot_id as i64).rem_euclid(8) as usize
    } else {
        0
    };
    let mut out = Vec::with_capacity(24);
    for radius in [600.0_f64, 400.0, 240.0] {
        for i in 0..8 {
            let angle = ((start + i) as f64) * std::f64::consts::PI / 4.0;
            out.push((
                js_round(center_x + angle.cos() * radius),
                js_round(center_y + angle.sin() * radius),
            ));
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct AllianceTickInput {
    pub valid_state: bool,
    pub stage: String,
    pub leader_online_alive: bool,
    pub spot_relocation: bool,
    pub member_pledged: bool,
    pub member_loyalty_delivered: bool,
    pub member_herb: bool,
    pub member_blood: bool,
    pub member_delivered: bool,
    pub member_blood_delivered: bool,
    pub ritual_complete: bool,
    pub delivered_count: u32,
    pub blood_obtained: bool,
    pub has_chests: bool,
    pub chest_bingo: u32,
    pub chest_deadline: f64,
    pub chest_token: Option<String>,
    pub prev_action_key: Option<String>,
    pub retry_at: f64,
    pub now_ms: f64,
    pub is_casting: bool,
    pub has_threat: bool,
    pub hp_ratio: f64,
    pub mp_ratio: f64,
    pub needs_mana_for_herb: bool,
    pub recovering: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllianceTickPlan {
    pub kind: String,
    pub next_action_key: Option<String>,
    pub action_changed: bool,
    pub report_code: Option<String>,
    pub report_kind: Option<String>,
    pub needs_delivery: bool,
    pub delivery_return_false: bool,
}

fn alliance_plan_only(kind: &str) -> AllianceTickPlan {
    AllianceTickPlan {
        kind: kind.to_string(),
        next_action_key: None,
        action_changed: false,
        report_code: None,
        report_kind: None,
        needs_delivery: false,
        delivery_return_false: false,
    }
}

pub fn alliance_action_key(
    stage: &str,
    member_pledged: bool,
    member_herb: bool,
    member_blood: bool,
    ritual_complete: bool,
    blood_obtained: bool,
    has_chests: bool,
    chest_bingo: u32,
    chest_deadline: f64,
    chest_token: Option<&str>,
    now_ms: f64,
) -> String {
    if stage == "loyalty" {
        return if !member_pledged {
            "altar"
        } else if ritual_complete {
            "return_loyalty"
        } else {
            "wait_ritual"
        }
        .to_string();
    }
    if !member_herb {
        return "herb".to_string();
    }
    if !member_blood || blood_obtained {
        return "return_ingredients".to_string();
    }
    if has_chests && chest_bingo >= 4 {
        return "claim_blood".to_string();
    }
    if has_chests && chest_deadline > now_ms {
        format!("chests_{}", chest_token.unwrap_or(""))
    } else {
        "start_chests".to_string()
    }
}

pub fn plan_alliance_tick(input: &AllianceTickInput) -> AllianceTickPlan {
    if !input.valid_state {
        return alliance_plan_only("invalid");
    }
    if !input.leader_online_alive {
        return alliance_plan_only("wait_leader");
    }

    let delivery_complete = if input.stage == "loyalty" {
        input.member_loyalty_delivered
    } else {
        input.stage == "gathering"
            && input.member_delivered
            && (!input.member_blood || input.member_blood_delivered)
    };

    if delivery_complete && !input.spot_relocation {
        let mut plan = alliance_plan_only("delivered_done");
        if input.stage == "loyalty" {
            let ready = input.ritual_complete && input.delivered_count == 3;
            let code = if ready {
                "waiting_poison"
            } else {
                "waiting_symbols"
            };
            plan.report_code = Some(code.to_string());
            plan.report_kind = Some(code.to_string());
        }
        return plan;
    }

    let next_action = alliance_action_key(
        &input.stage,
        input.member_pledged,
        input.member_herb,
        input.member_blood,
        input.ritual_complete,
        input.blood_obtained,
        input.has_chests,
        input.chest_bingo,
        input.chest_deadline,
        input.chest_token.as_deref(),
        input.now_ms,
    );
    let action_changed = input
        .prev_action_key
        .as_deref()
        .is_some_and(|prev| !prev.is_empty() && prev != next_action);

    let mut plan = AllianceTickPlan {
        kind: String::new(),
        next_action_key: Some(next_action.clone()),
        action_changed,
        report_code: None,
        report_kind: None,
        needs_delivery: false,
        delivery_return_false: false,
    };

    if input.is_casting {
        plan.kind = "casting".to_string();
        return plan;
    }
    if input.has_threat {
        plan.kind = "defend".to_string();
        return plan;
    }
    if input.retry_at > input.now_ms {
        plan.kind = "retry_wait".to_string();
        return plan;
    }
    if input.stage == "loyalty" && input.member_pledged && !input.ritual_complete {
        plan.kind = "wait_ritual".to_string();
        plan.report_code = Some("waiting_ritual".to_string());
        plan.report_kind = Some("waiting_ritual".to_string());
        return plan;
    }

    let needs_mana = next_action == "herb" && input.needs_mana_for_herb;
    let should_recover = input.hp_ratio < 0.35
        || (needs_mana && input.mp_ratio < 0.2)
        || (input.recovering && (input.hp_ratio < 0.85 || (needs_mana && input.mp_ratio < 0.8)));
    if should_recover {
        plan.kind = "recover".to_string();
        plan.report_code = Some("recovering".to_string());
        plan.report_kind = Some(if needs_mana {
            "recover_hp_mp".to_string()
        } else {
            "recover_hp".to_string()
        });
        return plan;
    }

    if input.stage == "loyalty" && !input.member_pledged {
        plan.kind = "altar".to_string();
        plan.report_code = Some("altar".to_string());
        plan.report_kind = Some("altar".to_string());
        return plan;
    }

    let returning = input.stage == "loyalty"
        || input.stage == "cured"
        || (input.stage == "gathering"
            && input.member_herb
            && (!input.member_blood || input.blood_obtained));
    if returning {
        let delivered = if input.stage == "loyalty" {
            input.member_loyalty_delivered
        } else {
            input.member_delivered && (!input.member_blood || input.member_blood_delivered)
        };
        let needs_delivery = (input.stage == "loyalty" && !input.member_loyalty_delivered)
            || (input.stage == "gathering"
                && (!input.member_delivered || (input.member_blood && !input.member_blood_delivered)));
        plan.kind = "return_leader".to_string();
        plan.needs_delivery = needs_delivery;
        plan.delivery_return_false =
            !needs_delivery && (input.stage == "gathering" || input.stage == "loyalty");
        plan.report_code = Some(if delivered {
            "delivered".to_string()
        } else {
            format!("returning_{}", input.stage)
        });
        plan.report_kind = Some(if input.stage == "loyalty" {
            "returning_loyalty".to_string()
        } else if delivered {
            "delivered".to_string()
        } else {
            "returning_ingredients".to_string()
        });
        return plan;
    }

    if input.stage != "gathering" {
        plan.kind = "noop".to_string();
        return plan;
    }

    if !input.member_herb {
        plan.kind = "hunt_herb".to_string();
        plan.report_code = Some("hunting".to_string());
        plan.report_kind = Some("hunting".to_string());
        return plan;
    }

    if input.member_blood && !input.blood_obtained {
        if input.has_chests && input.chest_bingo >= 4 {
            plan.kind = "claim_blood".to_string();
            plan.report_code = Some("claim_blood".to_string());
            plan.report_kind = Some("claim_blood".to_string());
            return plan;
        }
        if !input.has_chests || input.chest_deadline <= input.now_ms {
            plan.kind = "start_chests".to_string();
            plan.report_code = Some("athrea".to_string());
            plan.report_kind = Some("athrea".to_string());
            return plan;
        }
        plan.kind = "hunt_chests".to_string();
        return plan;
    }

    plan.kind = "noop".to_string();
    plan
}

pub fn pick_nearest_point(bot_x: f64, bot_y: f64, points: &[(f64, f64)]) -> Option<usize> {
    if points.is_empty() {
        return None;
    }
    let mut indices: Vec<usize> = (0..points.len()).collect();
    indices.sort_by(|&a, &b| {
        let da = dist2d(points[a].0, points[a].1, bot_x, bot_y);
        let db = dist2d(points[b].0, points[b].1, bot_x, bot_y);
        total_cmp_f64(da, db)
    });
    Some(indices[0])
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_buffs_guides_and_rebuffable() {
        assert_eq!(closest_guide_index(-84000.0, 243000.0), 0);
        assert_eq!(closest_guide_index(45400.0, 48300.0), 1);
        assert!(guide_in_reach(-84081.0 + 5000.0, 243227.0, None));
        assert!(!guide_in_reach(-84081.0 + 9000.0, 243227.0, None));
        assert!(newbie_eligible(25.0, 0.0, false));
        assert!(!newbie_eligible(26.0, 0.0, false));
        assert!(!newbie_eligible(10.0, 5.0, false));
        assert!(!newbie_eligible(10.0, -1.0, true));
        assert!(newbie_eligible(10.0, -1.0, false));

        assert!(!is_buff_rebuffable(
            Some("dance_of_fury"),
            Some("buff"),
            None
        ));
        assert!(is_buff_rebuffable(Some("might"), Some("buff"), None));
        assert!(is_buff_rebuffable(
            Some("chant_of_battle"),
            Some("buff"),
            None
        ));
        assert!(is_buff_rebuffable(Some("windWalk"), Some("buff"), None));
        assert!(!is_buff_rebuffable(Some("might"), Some("debuff"), None));
        assert!(!is_buff_rebuffable(Some("might"), Some("buff"), Some(true)));

        let eval = eval_buff_state(true, REFRESH_THRESHOLD_MS, 50_000.0, 200_000.0, 0.0, 10_000.0);
        assert_eq!(eval.missing_newbie, vec!["windWalk", "haste"]);
        assert!(eval.needs_newbie_refresh);
        assert_eq!(eval.next_support_buff.as_deref(), Some("might"));
        assert!(eval.needs_support_refresh);
        assert_eq!(eval.wind_walk_sec, 50);
    }

    #[test]
    fn test_support_movement_geometry() {
        let from = Point3 {
            loc_x: 0.0,
            loc_y: 0.0,
            loc_z: 0.0,
        };
        let target = Point3 {
            loc_x: 800.0,
            loc_y: 0.0,
            loc_z: 0.0,
        };
        let pos = cast_position(from, target, 568.0);
        assert_eq!(pos.loc_x, 232.0);
        assert_eq!(pos.loc_y, 0.0);

        let anchor = Point3 {
            loc_x: 0.0,
            loc_y: 0.0,
            loc_z: 0.0,
        };
        let formation = Point3 {
            loc_x: -330.0,
            loc_y: 0.0,
            loc_z: 0.0,
        };
        let cands = follow_candidates(formation, anchor);
        assert_eq!(cands[1].loc_x, -165.0);

        let waypoints = vec![
            Point3 {
                loc_x: 400.0,
                loc_y: 0.0,
                loc_z: 0.0,
            },
            formation,
        ];
        let hazard = Point3 {
            loc_x: 0.0,
            loc_y: 200.0,
            loc_z: 0.0,
        };
        let samples = hazard_samples(&waypoints, formation, hazard, 464.0, 200.0, false);
        assert!(!samples.is_empty());
        assert!(samples
            .iter()
            .any(|p| p.loc_x >= 64.0 && p.loc_x <= 96.0 && p.loc_y == 0.0));

        let rejs = push_rejection(&[], formation, anchor, 1000.0);
        let (kept, hit) = filter_rejections(&rejs, formation, anchor, 2000.0);
        assert_eq!(kept.len(), 1);
        assert!(hit);
        let (expired, hit2) = filter_rejections(&rejs, formation, anchor, 7000.0);
        assert!(expired.is_empty());
        assert!(!hit2);
    }

    #[test]
    fn test_cast_tracker_rules() {
        assert_eq!(
            cast_effect_key(Some("aggroDamage"), None, None).as_deref(),
            Some("aggression")
        );
        assert_eq!(
            cast_effect_key(Some("effect"), Some("Sleep"), None).as_deref(),
            Some("control")
        );
        assert!(is_damage_skill(Some("damage")));
        assert!(!is_damage_skill(Some("effect")));

        let sleep_cast = CastEntrySnapshot {
            same_scope: true,
            same_actor: false,
            skill_type: Some("effect".to_string()),
            effect: Some("sleep".to_string()),
            stack_family: None,
            lands_at: 11_000.0,
            expected_damage: 0.0,
        };
        let nuke_input = MayCastInput {
            is_enemy_skill: true,
            party_companion: true,
            can_attack: true,
            has_scope: true,
            can_taunt: true,
            skill_type: Some("damage".to_string()),
            effect: None,
            stack_family: None,
            source_target: Some("enemy_one".to_string()),
            target_hp: 10000.0,
            expected_damage: 500.0,
            hit_ms: 1000.0,
            now_ms: 10_000.0,
            target_protected_control: true,
            impairment_disabled: false,
            impairment_rooted: false,
            entries: vec![sleep_cast],
        };
        assert!(!may_cast(&nuke_input).allowed);
    }

    #[test]
    fn test_command_party_parsing_and_formation() {
        let p1 = parse_command("  .CreateParty  Alice  ");
        assert!(p1.matched);
        assert_eq!(p1.action, "createparty");
        assert_eq!(p1.arg.as_deref(), Some("Alice"));

        let p2 = parse_command(".intive-p2 Bob");
        assert!(p2.matched);
        assert_eq!(p2.action, "invite");
        assert_eq!(p2.party_number, Some(2));
        assert_eq!(p2.arg.as_deref(), Some("Bob"));

        let p3 = parse_command(".P12 Regroup");
        assert!(p3.matched);
        assert_eq!(p3.kind, "movement");
        assert_eq!(p3.selector.as_deref(), Some("p12"));
        assert_eq!(p3.order.as_deref(), Some("regroup"));

        assert!(!parse_command(".p0 hold").matched);
        assert!(!parse_command(".createpartyfoo").matched);
        assert!(!parse_command("hello").matched);

        let f = formation_target(1000.0, 2000.0, 100.0, 0.0, 1, 0);
        assert_eq!(f.loc_x, 780.0);
        assert_eq!(f.loc_y, 2210.0);
        assert_eq!(f.loc_z, 100.0);

        assert_eq!(prepare_raid_decision(true, false, false, false, false, true), 1);
        assert_eq!(prepare_raid_decision(true, false, true, false, false, true), 0);
        assert_eq!(prepare_raid_decision(false, false, false, false, false, false), 2);
        assert_eq!(prepare_raid_decision(false, false, false, false, false, true), 3);
    }

    #[test]
    fn test_ambition_engine_bounds_and_backoff() {
        let mut engine = AmbitionEngine::new();
        let state = AmbitionStateSnapshot {
            attempt: Some("a1".to_string()),
            cond: 2,
            fritz_kills: None,
            lutz_kills: None,
            kurtz_kills: None,
        };
        let items = vec![AmbitionItemCount {
            id: 3842,
            amount: 10,
        }];
        let d1 = engine.record_death(100, &state, &items, false, 1_000_000.0);
        assert!(!d1.should_backoff);
        let d2 = engine.record_death(100, &state, &items, false, 1_001_000.0);
        assert!(!d2.should_backoff);
        let d3 = engine.record_death(100, &state, &items, false, 1_002_000.0);
        assert!(d3.should_backoff);
        assert_eq!(d3.backoff_count, 1);

        // Advancing cond resets death state in tick check
        let next_state = AmbitionStateSnapshot {
            attempt: Some("a1".to_string()),
            cond: 3,
            fritz_kills: None,
            lutz_kills: None,
            kurtz_kills: None,
        };
        let plan = engine
            .check_tick_action(
                Some(100),
                true,
                &next_state,
                &items,
                0.0,
                3_500_000.0,
                1_003_000.0,
            )
            .expect("cond 3 plan");
        assert_eq!(plan.event.as_deref(), Some("second"));

        // Bound enforcement at 512
        for i in 1..600i64 {
            engine.record_death(i, &state, &items, true, 2_000_000.0 + i as f64);
            engine.set_activation_retry(i, 5000.0, 2_000_000.0 + i as f64);
        }
        assert!(engine.death_state_len() <= AMBITION_STATE_LIMIT);
        assert!(engine.activation_retry_len() <= AMBITION_STATE_LIMIT);

        // Leader gate: hot defers only if death backoff active; cold with seal & low SP skips; busy retries
        engine.record_death(777, &state, &items, true, 100_000.0);
        let (dec, retry) = engine.check_leader_gate(777, false, false, 0.0, 3_500_000.0, false, 101_000.0);
        assert_eq!(dec, "defer");
        assert!(retry.is_some());
        let (dec_cold, _) = engine.check_leader_gate(778, true, true, 100.0, 3_500_000.0, false, 101_000.0);
        assert_eq!(dec_cold, "skip");
        assert!(is_transient_activation_refusal(Some("in_transit")));
        assert!(!is_transient_activation_refusal(Some("permanent_error")));
        assert!(!is_transient_activation_refusal(None));

        // Cond 0, 2 (eggs -> hunt -> blitz), 5 (golem), 10 (keys -> coffer), seal raise
        let c0 = AmbitionStateSnapshot { attempt: None, cond: 0, fritz_kills: None, lutz_kills: None, kurtz_kills: None };
        assert_eq!(ambition_next_action(&c0, &[], 0.0, 3_500_000.0).expect("c0").event.as_deref(), Some("start"));
        let c2_corpse = AmbitionStateSnapshot { attempt: None, cond: 2, fritz_kills: Some(2), lutz_kills: Some(1), kurtz_kills: None };
        let eggs_done = vec![
            AmbitionItemCount { id: 3842, amount: 10 },
            AmbitionItemCount { id: 3841, amount: 10 },
            AmbitionItemCount { id: 3840, amount: 5 },
        ];
        assert_eq!(ambition_next_action(&c2_corpse, &eggs_done, 0.0, 3_500_000.0).expect("lutz").event.as_deref(), Some("lutz"));
        let c10 = AmbitionStateSnapshot { attempt: None, cond: 10, fritz_kills: None, lutz_kills: None, kurtz_kills: None };
        assert_eq!(ambition_next_action(&c10, &[], 0.0, 3_500_000.0).expect("keys").encounter_kind.as_deref(), Some("keymaster"));
        assert_eq!(ambition_next_action(&c10, &[AmbitionItemCount { id: 3847, amount: 6 }], 0.0, 3_500_000.0).expect("coffer").event.as_deref(), Some("coffer"));
        assert!(ambition_next_action(&c10, &[AmbitionItemCount { id: 3870, amount: 1 }], 100.0, 3_500_000.0).is_none());
        assert_eq!(ambition_next_action(&c10, &[AmbitionItemCount { id: 3870, amount: 1 }], 3_500_000.0, 3_500_000.0).expect("raise").event.as_deref(), Some("raise"));
    }

    #[test]
    fn test_alliance_quest_plan_and_landing() {
        let pts = alliance_landing_candidates(1000.0, 2000.0, 5.0);
        assert_eq!(pts.len(), 24);

        let input = AllianceTickInput {
            valid_state: true,
            stage: "gathering".to_string(),
            leader_online_alive: true,
            spot_relocation: false,
            member_pledged: true,
            member_loyalty_delivered: true,
            member_herb: true,
            member_blood: true,
            member_delivered: false,
            member_blood_delivered: false,
            ritual_complete: true,
            delivered_count: 3,
            blood_obtained: false,
            has_chests: true,
            chest_bingo: 4,
            chest_deadline: 20_000.0,
            chest_token: Some("t1".to_string()),
            prev_action_key: Some("chests_t1".to_string()),
            retry_at: 0.0,
            now_ms: 10_000.0,
            is_casting: false,
            has_threat: false,
            hp_ratio: 1.0,
            mp_ratio: 1.0,
            needs_mana_for_herb: false,
            recovering: false,
        };
        let plan = plan_alliance_tick(&input);
        assert_eq!(plan.kind, "claim_blood");
        assert!(plan.action_changed);
        assert_eq!(plan.next_action_key.as_deref(), Some("claim_blood"));

        let nearest = pick_nearest_point(0.0, 0.0, &[(100.0, 0.0), (10.0, 0.0), (50.0, 0.0)]);
        assert_eq!(nearest, Some(1));
        assert_eq!(pick_nearest_point(0.0, 0.0, &[]), None);
    }

    #[test]
    fn test_more_buff_and_command_edges() {
        let effects = vec![
            BuffEffectEntry { key: Some("dance_of_fury".into()), effect_type: Some("buff".into()), toggle: None, expires_at: 5000.0 },
            BuffEffectEntry { key: Some("might".into()), effect_type: Some("buff".into()), toggle: None, expires_at: 4000.0 },
        ];
        assert!(buffed_at(&effects, 3999.0));
        assert!(!buffed_at(&effects, 4000.0));

        assert_eq!(
            evaluate_command_can_attack(true, false, false, false, true, true, 901.0, false, false, false, false),
            CanAttackOutcome::Deny
        );
        assert_eq!(
            evaluate_command_can_attack(true, false, false, false, true, true, 900.0, false, false, false, false),
            CanAttackOutcome::Allow
        );
        assert_eq!(
            regroup_check("regroup", 5000.0, 4000.0, true, &[100.0, 120.0]),
            RegroupCheckResult { active: false, expired: true }
        );
        assert_eq!(
            regroup_check("regroup", 5000.0, 4000.0, true, &[100.0, 121.0]),
            RegroupCheckResult { active: true, expired: false }
        );
        assert_eq!(
            format_party_line(1, None, 2, "follow", &["A".into(), "B".into()], &[false, true]),
            "p1: assembling; 2/9; follow; A, B (dead)"
        );
    }
}
