//! Pure C4 castle siege schedule, territory tax region, and registration side rules.

pub const MINUTE_MS: f64 = 60_000.0;
pub const DAY_MS: f64 = 24.0 * 60.0 * MINUTE_MS;
/// Date.UTC(2026, 1, 15, 20) in epoch milliseconds.
pub const SUNDAY_UTC_MS: f64 = 1_771_185_600_000.0;
pub const MIN_CLAN_LEVEL: i32 = 4;
pub const SEAL: i32 = 246;
pub const HEADQUARTERS: i32 = 247;
pub const ADVANCED_HEADQUARTERS: i32 = 326;
/// C4 Siege Headquarters NPC template ID (`data/Npcs/npcs.json`).
pub const SIEGE_HQ_NPC_ID: u32 = 12024;
/// C4 Siege Headquarters NPC (`12024`) base max HP (`247` = 50,000, `326` = 100,000).
pub const SIEGE_HQ_BASE_MAX_HP: i64 = 50_000;
/// Maximum attacking clans allowed per C4 castle siege.
pub const MAX_SIEGE_ATTACKERS: usize = 256;
/// Maximum defending clans allowed per C4 castle siege.
pub const MAX_SIEGE_DEFENDERS: usize = 255;
pub const SIEGE_SUMMONS: [i32; 2] = [13, 299];
pub const WYVERN_NPC_ID: i32 = 12621;
pub const WYVERN_MIN_STRIDER_LEVEL: i32 = 55;
pub const WYVERN_MOUNT_CRYSTAL_ID: u32 = 1460;
pub const WYVERN_MOUNT_CRYSTAL_COUNT: i64 = 10;
pub const DEFAULT_SIEGE_DOOR_HP_SCALE: f64 = 1.0;

/// Checks canonical C4 castle-lord Wyvern mounting preconditions at a Wyvern Manager NPC:
/// owner clan leader, not already riding a Wyvern, mounted on a Lv55+ Strider, and 10 Crystals (B-Grade).
#[inline]
pub fn check_wyvern_mount(
    is_castle_owner: bool,
    is_leader: bool,
    already_mounted_wyvern: bool,
    is_mounted_strider: bool,
    strider_level: i32,
    crystal_b_count: i64,
) -> Result<(), &'static str> {
    if !is_castle_owner || !is_leader {
        return Err("Only the castle lord may ride a Wyvern.");
    }
    if already_mounted_wyvern {
        return Err("You are already riding a Wyvern.");
    }
    if !is_mounted_strider {
        return Err("You must be mounted on a Strider of level 55 or higher to ride a Wyvern.");
    }
    if strider_level < WYVERN_MIN_STRIDER_LEVEL {
        return Err("Your Strider must be at least level 55 to ride a Wyvern.");
    }
    if crystal_b_count < WYVERN_MOUNT_CRYSTAL_COUNT {
        return Err("You need 10 Crystals (B-Grade) to ride a Wyvern.");
    }
    Ok(())
}

/// Applies `[Sieges] doorHpScale` (default `1.0` preserves exact C4 door HP).
#[inline]
pub fn scale_siege_door_hp(base_hp: i64, scale: f64) -> i64 {
    if base_hp <= 0 {
        return 0;
    }
    if !scale.is_finite() || scale <= 0.0 || (scale - 1.0).abs() <= f64::EPSILON {
        return base_hp;
    }
    ((base_hp as f64) * scale).round().max(1.0).min(i64::MAX as f64) as i64
}

/// Returns the C4 Siege Headquarters max HP for skill `247` (1x) or `326` (2x).
#[inline]
pub const fn siege_hq_max_hp(skill_id: i32) -> Option<i64> {
    match skill_id {
        HEADQUARTERS => Some(SIEGE_HQ_BASE_MAX_HP),
        ADVANCED_HEADQUARTERS => Some(SIEGE_HQ_BASE_MAX_HP * 2),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct SiegeSettingsInput {
    pub enabled: bool,
    pub first_start_ms: Option<f64>,
    pub schedule_offset_hours: f64,
    pub interval_days: Option<f64>,
    pub registration_lead_minutes: Option<f64>,
    pub bot_assembly_lead_minutes: Option<f64>,
    pub duration_minutes: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SiegeSettings {
    pub enabled: bool,
    pub first_start: Option<f64>,
    pub offset: f64,
    pub interval: f64,
    pub application_lead: f64,
    pub bot_assembly_lead: f64,
    pub duration: f64,
}

/// Sorted `(region_x, region_y, castle_id)` pairs from `c4_castle_services.json`.
const TAX_REGIONS: &[(i32, i32, i32)] = &[
    (15, 23, 1),
    (15, 24, 1),
    (15, 25, 1),
    (16, 20, 1),
    (16, 21, 1),
    (16, 22, 1),
    (16, 23, 1),
    (16, 24, 1),
    (16, 25, 1),
    (17, 19, 4),
    (17, 20, 1),
    (17, 21, 1),
    (17, 22, 1),
    (17, 23, 1),
    (17, 24, 1),
    (17, 25, 1),
    (18, 10, 2),
    (18, 18, 4),
    (18, 19, 4),
    (18, 20, 4),
    (18, 21, 1),
    (18, 22, 1),
    (18, 23, 1),
    (18, 24, 1),
    (18, 25, 1),
    (19, 10, 4),
    (19, 18, 4),
    (19, 19, 4),
    (19, 21, 1),
    (19, 22, 1),
    (19, 23, 1),
    (19, 24, 1),
    (19, 26, 1),
    (20, 10, 5),
    (20, 18, 4),
    (20, 19, 4),
    (20, 20, 4),
    (20, 21, 2),
    (20, 22, 2),
    (20, 23, 2),
    (20, 24, 3),
    (20, 26, 1),
    (21, 18, 4),
    (21, 19, 4),
    (21, 20, 4),
    (21, 21, 2),
    (21, 22, 2),
    (21, 23, 3),
    (21, 24, 3),
    (21, 25, 3),
    (22, 17, 4),
    (22, 18, 4),
    (22, 19, 4),
    (22, 20, 4),
    (22, 21, 3),
    (22, 22, 3),
    (22, 23, 6),
    (22, 24, 6),
    (22, 25, 6),
    (23, 16, 7),
    (23, 17, 4),
    (23, 18, 5),
    (23, 19, 5),
    (23, 20, 5),
    (23, 21, 3),
    (23, 22, 3),
    (23, 23, 6),
    (23, 24, 6),
    (23, 25, 6),
    (24, 14, 7),
    (24, 15, 7),
    (24, 16, 7),
    (24, 17, 5),
    (24, 18, 5),
    (24, 19, 5),
    (24, 20, 5),
    (24, 21, 3),
    (24, 23, 6),
    (25, 14, 7),
    (25, 15, 7),
    (25, 16, 7),
    (25, 17, 5),
    (25, 18, 5),
    (25, 19, 5),
    (25, 20, 5),
    (25, 21, 3),
    (26, 14, 7),
];

pub fn territory_castle_id(loc_x: i32, loc_y: i32) -> Option<i32> {
    let rx = (loc_x >> 15) + 20;
    let ry = (loc_y >> 15) + 18;
    TAX_REGIONS
        .binary_search_by_key(&(rx, ry), |&(x, y, _)| (x, y))
        .ok()
        .map(|idx| TAX_REGIONS[idx].2)
}

pub fn settings(input: &SiegeSettingsInput) -> SiegeSettings {
    let positive = |val: Option<f64>, fallback: f64| -> f64 {
        match val {
            Some(v) if v.is_finite() && v > 0.0 => v,
            _ => fallback,
        }
    };
    let app_lead = match input.registration_lead_minutes {
        Some(0.0) => 0.0,
        Some(v) if v.is_finite() => v.max(0.0),
        None => 1440.0,
        _ => 0.0,
    };
    SiegeSettings {
        enabled: input.enabled,
        first_start: input.first_start_ms.filter(|v| v.is_finite()),
        offset: input.schedule_offset_hours * 60.0 * MINUTE_MS,
        interval: positive(input.interval_days, 14.0) * DAY_MS,
        application_lead: app_lead * MINUTE_MS,
        bot_assembly_lead: positive(input.bot_assembly_lead_minutes, 20.0) * MINUTE_MS,
        duration: positive(input.duration_minutes, 120.0) * MINUTE_MS,
    }
}

pub fn first_window(now: f64, config: &SiegeSettings) -> f64 {
    if let Some(first_start) = config.first_start {
        let steps = ((now - config.duration - first_start + 1.0) / config.interval)
            .ceil()
            .max(0.0);
        return first_start + steps * config.interval;
    }
    let anchor = SUNDAY_UTC_MS + config.offset;
    anchor
        + ((now + config.application_lead + 1.0 - anchor) / config.interval).ceil()
            * config.interval
}

pub fn next_start_at(starts_at: f64, now: f64, interval: f64, application_lead: f64) -> f64 {
    let skipped = (((now + application_lead - starts_at) / interval).floor() + 1.0).max(1.0);
    starts_at + skipped * interval
}

#[derive(Clone, Debug)]
pub struct ZoneArea {
    pub bounds: [f64; 6],
    pub points: Vec<[f64; 2]>,
}

pub fn distance_3d(a: crate::profiles_data::Point3, b: crate::profiles_data::Point3) -> f64 {
    let dx = a.loc_x - b.loc_x;
    let dy = a.loc_y - b.loc_y;
    let dz = a.loc_z - b.loc_z;
    (dx * dx + dy * dy + dz * dz).sqrt()
}

pub fn contains_area_slice(
    point: crate::profiles_data::Point3,
    bounds: [f64; 6],
    points: &[[f64; 2]],
) -> bool {
    let [min_x, min_y, min_z, max_x, max_y, max_z] = bounds;
    if !(point.loc_x >= min_x
        && point.loc_x <= max_x
        && point.loc_y >= min_y
        && point.loc_y <= max_y
        && point.loc_z >= min_z
        && point.loc_z <= max_z)
    {
        return false;
    }
    if points.is_empty() {
        return true;
    }
    let (x, y) = (point.loc_x, point.loc_y);
    let mut inside = false;
    let n = points.len();
    let mut j = n - 1;
    for i in 0..n {
        let [ax, ay] = points[j];
        let [bx, by] = points[i];
        if (ay > y) != (by > y) && x < ax + (bx - ax) * (y - ay) / (by - ay) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub fn contains_areas_slice(point: crate::profiles_data::Point3, areas: &[[f64; 6]]) -> bool {
    areas
        .iter()
        .any(|&bounds| contains_area_slice(point, bounds, &[]))
}

pub fn contains_area(point: crate::profiles_data::Point3, area: &ZoneArea) -> bool {
    contains_area_slice(point, area.bounds, &area.points)
}

pub fn contains_zone(point: crate::profiles_data::Point3, areas: &[ZoneArea]) -> bool {
    areas.iter().any(|area| contains_area(point, area))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiegeSide {
    Defender,
    Attacker,
}

pub fn side(
    owner: i32,
    clan_id: i32,
    registration: Option<&str>,
    has_battle: bool,
    original_owner: i32,
    is_former_owner: bool,
) -> Option<SiegeSide> {
    if clan_id == 0 {
        return None;
    }
    if clan_id == owner {
        return Some(SiegeSide::Defender);
    }
    if registration == Some("attacker") || is_former_owner {
        return Some(SiegeSide::Attacker);
    }
    if registration == Some("defender") && (!has_battle || original_owner == owner) {
        return Some(SiegeSide::Defender);
    }
    if registration == Some("defender") {
        return Some(SiegeSide::Attacker);
    }
    None
}

/// C4 siege `RelationChanged` bitmask constants.
pub const SIEGE_RELATION_PARTICIPANT: i32 = 0x200;
pub const SIEGE_RELATION_ATTACKER: i32 = 0x400;
pub const SIEGE_RELATION_ALLY: i32 = 0x800;
pub const SIEGE_RELATION_ENEMY: i32 = 0x1000;

/// Computes C4 siege `RelationChanged` bits and `auto_attackable` flag for a target/viewer pair.
pub fn siege_relation_bits(
    active: bool,
    participant: bool,
    attacker: bool,
    viewer_active: bool,
    viewer_participant: bool,
    viewer_attacker: bool,
    same_clan: bool,
) -> (i32, bool) {
    if !active || !participant {
        return (0, false);
    }
    let mut bits = SIEGE_RELATION_PARTICIPANT | if attacker { SIEGE_RELATION_ATTACKER } else { 0 };
    let mut auto_attackable = false;
    if viewer_active && viewer_participant {
        let enemies = !same_clan && (attacker || viewer_attacker);
        if enemies {
            bits |= SIEGE_RELATION_ENEMY;
            auto_attackable = true;
        } else {
            bits |= SIEGE_RELATION_ALLY;
        }
    }
    (bits, auto_attackable)
}

/// Result of C4 siege registration / approval / cancel eligibility check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiegeRegistrationCheck {
    pub ok: bool,
    pub code: Option<&'static str>,
    pub registration_open: bool,
    pub pending: Option<bool>,
    pub approved: Option<bool>,
}

/// Checks C4 siege registration eligibility in canonical order.
#[allow(clippy::too_many_arguments)]
pub fn check_siege_registration(
    has_clan: bool,
    is_leader: bool,
    level: i32,
    active: bool,
    now: i64,
    starts_at: i64,
    lead: i64,
    owns_another_castle: bool,
    action: &str,
    has_player_owner: bool,
    is_owner: bool,
) -> SiegeRegistrationCheck {
    let registration_open = !active && now.saturating_add(lead) < starts_at;
    let fail = |code: &'static str| SiegeRegistrationCheck {
        ok: false,
        code: Some(code),
        registration_open,
        pending: None,
        approved: None,
    };
    if !has_clan {
        return fail("no_clan");
    }
    if !is_leader {
        return fail("not_leader");
    }
    if level < MIN_CLAN_LEVEL {
        return fail("level_too_low");
    }
    if active {
        return fail("siege_active");
    }
    if !registration_open {
        return fail("registration_closed");
    }
    match action {
        "attack" => {
            if owns_another_castle {
                return fail("owns_another_castle");
            }
            SiegeRegistrationCheck {
                ok: true,
                code: None,
                registration_open,
                pending: Some(false),
                approved: None,
            }
        }
        "defend" => {
            if !has_player_owner {
                return fail("no_player_owner");
            }
            SiegeRegistrationCheck {
                ok: true,
                code: None,
                registration_open,
                pending: Some(true),
                approved: None,
            }
        }
        "approve" => {
            if !is_owner {
                return fail("not_owner");
            }
            SiegeRegistrationCheck {
                ok: true,
                code: None,
                registration_open,
                pending: None,
                approved: Some(true),
            }
        }
        "cancel" => SiegeRegistrationCheck {
            ok: true,
            code: None,
            registration_open,
            pending: Some(false),
            approved: None,
        },
        _ => fail("invalid_action"),
    }
}

/// Checks C4 siege participant caps (256 attackers / 255 defenders) and the
/// ally-attacker restriction (clans allied with the castle owner cannot attack).
pub fn check_siege_registration_limits(
    action: &str,
    attacker_count: usize,
    defender_count: usize,
    allied_with_owner: bool,
) -> Result<(), &'static str> {
    match action {
        "attack" => {
            if allied_with_owner {
                return Err("allied_with_owner");
            }
            if attacker_count >= MAX_SIEGE_ATTACKERS {
                return Err("attacker_limit_reached");
            }
            Ok(())
        }
        "defend" | "approve" => {
            if defender_count >= MAX_SIEGE_DEFENDERS {
                return Err("defender_limit_reached");
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Checks C4 siege HQ placement eligibility (skill 247 / 326).
#[allow(clippy::too_many_arguments)]
pub fn check_hq_placement(
    active: bool,
    attacker: bool,
    leader: bool,
    level: i32,
    in_hq_field: bool,
    in_no_hq_area: bool,
    in_castle_grounds: bool,
    on_dry_ground: bool,
    existing_hq: bool,
) -> bool {
    active
        && attacker
        && leader
        && level >= MIN_CLAN_LEVEL
        && in_hq_field
        && !in_no_hq_area
        && !in_castle_grounds
        && on_dry_ground
        && !existing_hq
}

/// Classifies a siege skill id (`246`, `247`, `13`, `299`, `4079`, `4230`).
/// Returns `(usable, door_only, consumes_item)`.
pub fn classify_siege_skill(
    skill_id: i32,
    active: bool,
    attacker: bool,
    leader: bool,
    level: i32,
) -> (bool, bool, bool) {
    if !active || !attacker || level < MIN_CLAN_LEVEL {
        return (false, false, false);
    }
    match skill_id {
        SEAL => (leader, false, false),
        HEADQUARTERS | ADVANCED_HEADQUARTERS => (leader, false, true),
        id if SIEGE_SUMMONS.contains(&id) => (true, false, false),
        4079 | 4230 => (true, true, false),
        _ => (false, false, false),
    }
}

/// Result of evaluating whether an actor participates in an active siege battlefield
/// (`siege.side_and_participant`, `zone.siege_battlefield`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiegeParticipantOutcome {
    pub participant: bool,
    pub admitted: bool,
    pub side: Option<&'static str>,
}

/// Derives active siege participation and battlefield admission.
#[inline]
pub fn evaluate_siege_participant(
    active: bool,
    in_zone: bool,
    side: Option<&str>,
    owns_another_castle: bool,
) -> SiegeParticipantOutcome {
    if !active || !in_zone {
        return SiegeParticipantOutcome {
            participant: false,
            admitted: false,
            side: None,
        };
    }
    match side {
        Some("defender") => SiegeParticipantOutcome {
            participant: true,
            admitted: true,
            side: Some("defender"),
        },
        Some("attacker") if !owns_another_castle => SiegeParticipantOutcome {
            participant: true,
            admitted: true,
            side: Some("attacker"),
        },
        _ => SiegeParticipantOutcome {
            participant: false,
            admitted: false,
            side: None,
        },
    }
}

/// Outcome of evaluating castle artifact capture state (`C4Spec/Siege.lean:381-393`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactCaptureOutcome {
    pub complete: bool,
    pub ownership_transferred: bool,
    pub new_owner: i64,
    pub remaining_seals: Vec<i64>,
    pub former_owners_include_previous: Vec<i64>,
    pub seals_cleared_on_capture: bool,
}

/// Evaluates whether `clan_id` holds every castle seal artifact and applies the
/// capture transition only when complete (`C4Spec/Siege.lean:391-393`).
pub fn evaluate_artifact_capture(
    seals: &[i64],
    clan_id: i64,
    previous_owner: i64,
    former_owners: &[i64],
) -> ArtifactCaptureOutcome {
    let complete = !seals.is_empty() && clan_id > 0 && seals.iter().all(|&s| s == clan_id);
    let mut owners = former_owners.to_vec();
    let (new_owner, remaining_seals) = if complete {
        if previous_owner > 0 && !owners.contains(&previous_owner) {
            owners.push(previous_owner);
        }
        (clan_id, Vec::new())
    } else {
        (previous_owner, seals.to_vec())
    };
    let seals_cleared_on_capture = complete && remaining_seals.is_empty();
    ArtifactCaptureOutcome {
        complete,
        ownership_transferred: complete,
        new_owner,
        remaining_seals,
        former_owners_include_previous: owners,
        seals_cleared_on_capture,
    }
}

/// Canonical siege restart destination priority (`siege.death_and_restart`).
pub const SIEGE_RESTART_ORDER: [&str; 4] =
    ["headquarters", "massPlatform", "defenderCastle", "town"];

/// Selects the siege restart destination from active battle state.
#[inline]
pub fn select_siege_restart_destination(
    attacker_hq_alive: bool,
    defender: bool,
    active_siege: bool,
) -> &'static str {
    if attacker_hq_alive {
        "headquarters"
    } else if defender {
        if active_siege {
            "massPlatform"
        } else {
            "defenderCastle"
        }
    } else {
        "town"
    }
}

/// Maximum cast-start distance to begin Seal of Ruler (`siege.artifacts_and_capture`).
pub const SEAL_OF_RULER_MAX_DISTANCE: i64 = 85;
/// Maximum effective distance while completing an active Seal of Ruler cast.
pub const SEAL_OF_RULER_EFFECTIVE_RANGE: i64 = 400;

/// Checks Seal of Ruler preconditions against an explicit maximum distance.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn check_seal_of_ruler_within(
    attacker: bool,
    leader: bool,
    level: i32,
    distance: i64,
    max_distance: i64,
    line_of_sight: bool,
    outer_door_open: bool,
    required_inner_open: bool,
    already_own_seal: bool,
) -> bool {
    attacker
        && leader
        && level >= MIN_CLAN_LEVEL
        && distance >= 0
        && max_distance >= 0
        && distance <= max_distance
        && line_of_sight
        && outer_door_open
        && required_inner_open
        && !already_own_seal
}

/// Checks Seal of Ruler cast-start preconditions (`SEAL_OF_RULER_MAX_DISTANCE`).
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn check_seal_of_ruler(
    attacker: bool,
    leader: bool,
    level: i32,
    distance: i64,
    line_of_sight: bool,
    outer_door_open: bool,
    required_inner_open: bool,
    already_own_seal: bool,
) -> bool {
    check_seal_of_ruler_within(
        attacker,
        leader,
        level,
        distance,
        SEAL_OF_RULER_MAX_DISTANCE,
        line_of_sight,
        outer_door_open,
        required_inner_open,
        already_own_seal,
    )
}

/// Evaluates siege guard respawn gating (`siege.structures_and_guards`).
/// Each door tuple is `(group, hp, open)`.
/// Returns `(outer_breached, guard_respawn_allowed, blocked_by_all_towers_dead)`.
#[inline]
pub fn evaluate_siege_guard_respawn(
    doors: &[(&str, i64, bool)],
    life_tower_alive: bool,
    guard_dead: bool,
) -> (bool, bool, bool) {
    let outer_breached = doors
        .iter()
        .any(|&(group, hp, open)| group == "outer" && (hp <= 0 || open));
    let blocked = !life_tower_alive;
    let allowed = guard_dead && life_tower_alive;
    (outer_breached, allowed, blocked)
}

/// Returns `(hp_multiplier, adena_cost)` for a castle door reinforcement tier
/// (`2` = 200% HP, `3` = 300% HP, `5` = 500% HP).
#[inline]
pub const fn castle_door_upgrade_spec(tier: i32) -> Option<(i64, i64)> {
    match tier {
        2 => Some((2, 3_000_000)),
        3 => Some((3, 4_000_000)),
        5 => Some((5, 5_000_000)),
        _ => None,
    }
}

/// Computes the Adena cost to repair a castle door from `hp` back to `max_hp`.
/// Returns `0` when the door is undamaged or has non-positive `max_hp`.
#[inline]
pub fn castle_door_repair_cost(hp: i64, max_hp: i64) -> i64 {
    if max_hp <= 0 || hp >= max_hp {
        return 0;
    }
    let missing = max_hp.saturating_sub(hp.max(0));
    (((missing as i128) * 1_000_000) / (max_hp as i128))
        .max(1)
        .min(i64::MAX as i128) as i64
}

/// Castle function type IDs persisted in `castle_functions`.
pub const CASTLE_FUNC_TELEPORT: i32 = 1;
pub const CASTLE_FUNC_SUPPORT: i32 = 2;
pub const CASTLE_FUNC_HP_REGEN: i32 = 3;
pub const CASTLE_FUNC_MP_REGEN: i32 = 4;
pub const CASTLE_FUNC_EXP_RESTORE: i32 = 5;

/// `(cost_adena, rate)` for a canonical C4 castle function `(func_type, level)`.
#[inline]
pub const fn castle_function_spec(func_type: i32, level: i32) -> Option<(i64, i64)> {
    match (func_type, level) {
        (CASTLE_FUNC_TELEPORT, 1) => Some((7_000, 1)),
        (CASTLE_FUNC_TELEPORT, 2) => Some((14_000, 2)),
        (CASTLE_FUNC_SUPPORT, 1) => Some((7_000, 1)),
        (CASTLE_FUNC_SUPPORT, 2) => Some((21_000, 2)),
        (CASTLE_FUNC_SUPPORT, 3) => Some((37_000, 3)),
        (CASTLE_FUNC_SUPPORT, 4) => Some((52_000, 4)),
        (CASTLE_FUNC_HP_REGEN, 1) => Some((1_000, 80)),
        (CASTLE_FUNC_HP_REGEN, 2) => Some((1_500, 120)),
        (CASTLE_FUNC_HP_REGEN, 3) => Some((2_250, 180)),
        (CASTLE_FUNC_HP_REGEN, 4) => Some((3_750, 240)),
        (CASTLE_FUNC_HP_REGEN, 5) => Some((5_166, 300)),
        (CASTLE_FUNC_MP_REGEN, 1) => Some((2_000, 5)),
        (CASTLE_FUNC_MP_REGEN, 2) => Some((6_500, 15)),
        (CASTLE_FUNC_MP_REGEN, 3) => Some((13_750, 30)),
        (CASTLE_FUNC_MP_REGEN, 4) => Some((20_000, 40)),
        (CASTLE_FUNC_MP_REGEN, 5) => Some((24_000, 50)),
        (CASTLE_FUNC_EXP_RESTORE, 1) => Some((9_000, 15)),
        (CASTLE_FUNC_EXP_RESTORE, 2) => Some((15_000, 25)),
        (CASTLE_FUNC_EXP_RESTORE, 3) => Some((21_000, 35)),
        (CASTLE_FUNC_EXP_RESTORE, 4) => Some((30_000, 50)),
        (CASTLE_FUNC_EXP_RESTORE, 5) => Some((30_000, 65)),
        _ => None,
    }
}

/// Daily lease duration (ms) for castle support and recovery functions.
pub const CASTLE_FUNC_DAILY_LEASE_MS: i64 = 86_400 * 1_000;
/// Weekly lease duration (ms) for castle teleport functions.
pub const CASTLE_FUNC_WEEKLY_LEASE_MS: i64 = 7 * 86_400 * 1_000;
/// Canonical C4 Lord's Crown item ID (equip/claim restricted to the castle lord).
pub const CASTLE_LORDS_CROWN_ITEM_ID: u32 = 6841;

/// Lease duration (ms) for a canonical C4 castle function type.
#[inline]
pub const fn castle_function_lease_ms(func_type: i32) -> i64 {
    if func_type == CASTLE_FUNC_TELEPORT {
        CASTLE_FUNC_WEEKLY_LEASE_MS
    } else {
        CASTLE_FUNC_DAILY_LEASE_MS
    }
}

/// Canonical C4 recovery scope for a castle recovery function (`"hp"`, `"mp"`, `"exp"`).
#[inline]
pub fn castle_function_recovery_scope(kind: &str) -> Option<&'static str> {
    match kind {
        "hp" | "mp" => Some("castleGrounds"),
        "exp" => Some("territory"),
        _ => None,
    }
}

/// Outcome of evaluating automatic castle-function lease renewal.
/// Unlike clan halls, castles reserve no weekly rent (`weekly_rent_reserve == 0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CastleFunctionRenewalOutcome {
    pub auto_renew: bool,
    pub due_total: i64,
    pub disable: bool,
    pub deleted: bool,
    pub pay_periods: i64,
    pub weekly_rent_reserve: i64,
}

/// Evaluates canonical C4 castle-function auto-renewal across `missed_periods` (clamped >= 1).
#[inline]
pub fn evaluate_castle_function_renewal(
    spendable: i64,
    due_per_period: i64,
    missed_periods: i64,
) -> CastleFunctionRenewalOutcome {
    let periods = missed_periods.max(1);
    let unit = due_per_period.max(0);
    let due_total_i128 = (unit as i128) * (periods as i128);
    let covered = spendable >= 0 && (spendable as i128) >= due_total_i128;
    let due_total = due_total_i128.min(i64::MAX as i128) as i64;
    if covered {
        CastleFunctionRenewalOutcome {
            auto_renew: true,
            due_total,
            disable: false,
            deleted: false,
            pay_periods: periods,
            weekly_rent_reserve: 0,
        }
    } else {
        CastleFunctionRenewalOutcome {
            auto_renew: false,
            due_total,
            disable: true,
            deleted: true,
            pay_periods: 0,
            weekly_rent_reserve: 0,
        }
    }
}

/// Evaluates whether an actor may equip/claim castle regalia (`"goods"` or `"crown"`).
#[inline]
pub fn can_equip_castle_regalia(regalia: &str, owner_member: bool, lord: bool) -> bool {
    match regalia {
        "goods" => owner_member,
        "crown" => owner_member && lord,
        _ => false,
    }
}

/// Evaluates canonical C4 castle mercenary ticket placement preconditions.
#[inline]
pub const fn can_place_castle_mercenary(
    lord: bool,
    in_zone: bool,
    within_60: bool,
    siege_active: bool,
) -> bool {
    lord && in_zone && within_60 && !siege_active
}

/// Evaluates `(cost_adena, regen_multiplier, bonus_pct)` for a castle HP/MP regen
/// function level (`1..=5`), returning `(None, 1.0, 0)` for inactive/unknown levels.
#[inline]
pub fn evaluate_castle_regen(kind: &str, level: i32) -> (Option<i64>, f64, i64) {
    let func_type = match kind {
        "hp" => CASTLE_FUNC_HP_REGEN,
        "mp" => CASTLE_FUNC_MP_REGEN,
        _ => return (None, 1.0, 0),
    };
    match castle_function_spec(func_type, level) {
        Some((cost, pct)) => (Some(cost), 1.0 + (pct as f64) / 100.0, pct),
        None => (None, 1.0, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_capture_and_seal_of_ruler_match_c4() {
        let empty = evaluate_artifact_capture(&[], 1, 3, &[]);
        assert!(!empty.complete && !empty.ownership_transferred && empty.new_owner == 3);
        assert!(empty.former_owners_include_previous.is_empty());

        let partial = evaluate_artifact_capture(&[1, 2], 1, 3, &[]);
        assert!(!partial.complete && partial.remaining_seals == vec![1, 2]);
        assert!(partial.former_owners_include_previous.is_empty());

        let neutral = evaluate_artifact_capture(&[0], 0, 3, &[]);
        assert!(!neutral.complete && neutral.new_owner == 3);

        let cap = evaluate_artifact_capture(&[1, 1], 1, 3, &[9]);
        assert!(cap.complete && cap.ownership_transferred && cap.seals_cleared_on_capture);
        assert!(cap.remaining_seals.is_empty() && cap.new_owner == 1);
        assert_eq!(cap.former_owners_include_previous, vec![9, 3]);

        assert!(check_seal_of_ruler(true, true, 4, 0, true, true, true, false));
        assert!(check_seal_of_ruler(true, true, 4, 85, true, true, true, false));
        assert!(!check_seal_of_ruler(true, true, 4, 86, true, true, true, false));
        assert!(!check_seal_of_ruler(true, true, 4, 120, true, true, true, false));
        assert!(!check_seal_of_ruler(true, true, 4, -1, true, true, true, false));
        assert!(!check_seal_of_ruler(false, true, 4, 80, true, true, true, false));
        assert!(!check_seal_of_ruler(true, false, 4, 80, true, true, true, false));
        assert!(!check_seal_of_ruler(true, true, 3, 80, true, true, true, false));
        assert!(!check_seal_of_ruler(true, true, 4, 80, false, true, true, false));
        assert!(!check_seal_of_ruler(true, true, 4, 80, true, false, true, false));
        assert!(!check_seal_of_ruler(true, true, 4, 80, true, true, false, false));
        assert!(!check_seal_of_ruler(true, true, 4, 80, true, true, true, true));
        assert!(check_seal_of_ruler_within(
            true,
            true,
            4,
            SEAL_OF_RULER_EFFECTIVE_RANGE,
            SEAL_OF_RULER_EFFECTIVE_RANGE,
            true,
            true,
            true,
            false
        ));
        assert!(!check_seal_of_ruler_within(
            true,
            true,
            4,
            SEAL_OF_RULER_EFFECTIVE_RANGE + 1,
            SEAL_OF_RULER_EFFECTIVE_RANGE,
            true,
            true,
            true,
            false
        ));
    }

    #[test]
    fn tax_region_and_side_rules_match() {
        assert_eq!(territory_castle_id(-18_408, 113_250), Some(1));
        assert_eq!(territory_castle_id(147_456, 5_834), Some(5));
        assert_eq!(territory_castle_id(-200_000, -200_000), None);
        assert_eq!(
            side(20, 15, Some("defender"), true, 10, false),
            Some(SiegeSide::Attacker)
        );
    }

    #[test]
    fn siege_relation_registration_and_skills_match_c4() {
        assert_eq!(siege_relation_bits(false, true, false, false, false, false, false), (0, false));
        assert_eq!(siege_relation_bits(true, true, false, true, true, true, false), (4608, true));
        assert_eq!(siege_relation_bits(true, true, true, true, true, true, false), (5632, true));
        assert_eq!(siege_relation_bits(true, true, true, true, true, false, true), (3584, false));

        assert!(check_siege_registration(true, true, 4, false, 100, 1000, 100, false, "attack", true, false).ok);
        assert_eq!(check_siege_registration(true, true, 4, false, 900, 1000, 100, false, "attack", true, false).code, Some("registration_closed"));
        assert!(check_siege_registration(true, true, 4, false, 100, 1000, 100, true, "defend", true, false).ok);

        assert!(check_hq_placement(true, true, true, 4, true, false, false, true, false));
        assert!(!check_hq_placement(true, true, true, 4, true, true, false, true, false));
        assert_eq!(classify_siege_skill(246, true, true, true, 4), (true, false, false));
        assert_eq!(classify_siege_skill(247, true, true, true, 4), (true, false, true));
        assert_eq!(classify_siege_skill(326, true, true, true, 4), (true, false, true));
        assert_eq!(classify_siege_skill(326, true, true, false, 4), (false, false, true));
        assert_eq!(siege_hq_max_hp(247), Some(50_000));
        assert_eq!(siege_hq_max_hp(326), Some(100_000));
        assert_eq!(siege_hq_max_hp(1), None);
        let def_settings = settings(&SiegeSettingsInput {
            enabled: true,
            first_start_ms: None,
            schedule_offset_hours: 0.0,
            interval_days: None,
            registration_lead_minutes: None,
            bot_assembly_lead_minutes: None,
            duration_minutes: None,
        });
        assert_eq!(def_settings.interval, 14.0 * DAY_MS);
        assert_eq!(check_siege_registration_limits("attack", 255, 0, false), Ok(()));
        assert_eq!(check_siege_registration_limits("attack", 256, 0, false), Err("attacker_limit_reached"));
        assert_eq!(check_siege_registration_limits("attack", 0, 0, true), Err("allied_with_owner"));
        assert_eq!(check_siege_registration_limits("defend", 0, 254, false), Ok(()));
        assert_eq!(check_siege_registration_limits("defend", 0, 255, false), Err("defender_limit_reached"));
        assert_eq!(check_siege_registration_limits("approve", 0, 255, false), Err("defender_limit_reached"));
        assert_eq!(classify_siege_skill(4079, true, true, false, 4), (true, true, false));
        assert_eq!(classify_siege_skill(1, true, true, true, 4), (false, false, false));
        assert_eq!(select_siege_restart_destination(true, false, true), "headquarters");
        assert_eq!(select_siege_restart_destination(false, true, true), "massPlatform");
        assert_eq!(select_siege_restart_destination(false, true, false), "defenderCastle");
        assert_eq!(select_siege_restart_destination(false, false, true), "town");
        assert_eq!(evaluate_siege_guard_respawn(&[("outer", 0, true), ("service", 126_600, false)], false, true), (true, false, true));
        assert_eq!(evaluate_siege_guard_respawn(&[("outer", 100, false)], true, true), (false, true, false));
        assert_eq!(evaluate_siege_guard_respawn(&[("outer", 100, true)], true, false), (true, false, false));

        assert_eq!(evaluate_siege_participant(true, true, Some("attacker"), false).participant, true);
        assert_eq!(evaluate_siege_participant(true, true, Some("attacker"), true).participant, false);
        assert_eq!(evaluate_siege_participant(true, true, Some("defender"), true).participant, true);
        assert_eq!(evaluate_siege_participant(false, true, Some("defender"), false).participant, false);
        assert_eq!(evaluate_siege_participant(true, false, Some("attacker"), false).participant, false);
        assert_eq!(crate::seven_signs::strife_door_damage(0, 100), 100);
        assert_eq!(crate::seven_signs::strife_door_damage(1, 100), 125);
        assert_eq!(crate::seven_signs::strife_door_damage(2, 100), 91);
        assert_eq!(crate::seven_signs::strife_door_damage(2, 50), 45);
        assert_eq!(crate::seven_signs::strife_door_damage(2, 1), 1);
        assert_eq!(crate::seven_signs::strife_door_damage(1, 0), 0);
        assert_eq!(crate::seven_signs::strife_door_damage(1, -5), 0);
    }

    #[test]
    fn wyvern_mount_and_door_hp_scale_rules() {
        assert_eq!(check_wyvern_mount(true, true, false, true, 55, 10), Ok(()));
        assert_eq!(check_wyvern_mount(true, true, false, true, 75, 10), Ok(()));
        assert!(check_wyvern_mount(false, true, false, true, 55, 10).is_err());
        assert!(check_wyvern_mount(true, false, false, true, 55, 10).is_err());
        assert!(check_wyvern_mount(true, true, true, false, 55, 10).is_err());
        assert!(check_wyvern_mount(true, true, false, false, 55, 10).is_err());
        assert!(check_wyvern_mount(true, true, false, true, 54, 10).is_err());
        assert!(check_wyvern_mount(true, true, false, true, 0, 10).is_err());
        assert!(check_wyvern_mount(true, true, false, true, 55, 9).is_err());

        assert_eq!(scale_siege_door_hp(253_200, DEFAULT_SIEGE_DOOR_HP_SCALE), 253_200);
        assert_eq!(scale_siege_door_hp(253_200, 0.002), 506);
        assert_eq!(scale_siege_door_hp(253_200, 0.0), 253_200);
        assert_eq!(scale_siege_door_hp(253_200, f64::NAN), 253_200);
        assert_eq!(scale_siege_door_hp(10, 0.0001), 1);
        assert_eq!(scale_siege_door_hp(0, 0.5), 0);

        assert_eq!(castle_function_spec(CASTLE_FUNC_HP_REGEN, 4), Some((3_750, 240)));
        assert_eq!(castle_function_spec(CASTLE_FUNC_HP_REGEN, 5), Some((5_166, 300)));
        assert_eq!(castle_function_spec(CASTLE_FUNC_MP_REGEN, 3), Some((13_750, 30)));
        assert_eq!(castle_function_spec(CASTLE_FUNC_HP_REGEN, 99), None);
        assert_eq!(evaluate_castle_regen("hp", 4), (Some(3_750), 3.4, 240));
        assert_eq!(evaluate_castle_regen("hp", 5), (Some(5_166), 4.0, 300));
        assert_eq!(evaluate_castle_regen("mp", 3), (Some(13_750), 1.3, 30));
        assert_eq!(evaluate_castle_regen("hp", 0), (None, 1.0, 0));
        assert_eq!(castle_function_lease_ms(CASTLE_FUNC_TELEPORT), CASTLE_FUNC_WEEKLY_LEASE_MS);
        assert_eq!(castle_function_lease_ms(CASTLE_FUNC_HP_REGEN), CASTLE_FUNC_DAILY_LEASE_MS);
        assert_eq!(castle_function_recovery_scope("hp"), Some("castleGrounds"));
        assert_eq!(castle_function_recovery_scope("mp"), Some("castleGrounds"));
        assert_eq!(castle_function_recovery_scope("exp"), Some("territory"));
        assert_eq!(castle_function_recovery_scope("unknown"), None);
        assert_eq!(
            evaluate_castle_function_renewal(50_000, 50_000, 1),
            CastleFunctionRenewalOutcome {
                auto_renew: true,
                due_total: 50_000,
                disable: false,
                deleted: false,
                pay_periods: 1,
                weekly_rent_reserve: 0,
            }
        );
        assert_eq!(
            evaluate_castle_function_renewal(149_999, 50_000, 3),
            CastleFunctionRenewalOutcome {
                auto_renew: false,
                due_total: 150_000,
                disable: true,
                deleted: true,
                pay_periods: 0,
                weekly_rent_reserve: 0,
            }
        );
        assert!(can_equip_castle_regalia("goods", true, false));
        assert!(!can_equip_castle_regalia("goods", false, true));
        assert!(can_equip_castle_regalia("crown", true, true));
        assert!(!can_equip_castle_regalia("crown", true, false));
        assert!(!can_equip_castle_regalia("unknown", true, true));
        assert!(can_place_castle_mercenary(true, true, true, false));
        assert!(!can_place_castle_mercenary(false, true, true, false));
        assert!(!can_place_castle_mercenary(true, false, true, false));
        assert!(!can_place_castle_mercenary(true, true, false, false));
        assert!(!can_place_castle_mercenary(true, true, true, true));

        assert_eq!(castle_door_upgrade_spec(2), Some((2, 3_000_000)));
        assert_eq!(castle_door_upgrade_spec(3), Some((3, 4_000_000)));
        assert_eq!(castle_door_upgrade_spec(5), Some((5, 5_000_000)));
        assert_eq!(castle_door_upgrade_spec(1), None);
        assert_eq!(castle_door_upgrade_spec(4), None);
        assert_eq!(castle_door_repair_cost(100, 100), 0);
        assert_eq!(castle_door_repair_cost(120, 100), 0);
        assert_eq!(castle_door_repair_cost(0, 0), 0);
        assert_eq!(castle_door_repair_cost(50, 100), 500_000);
        assert_eq!(castle_door_repair_cost(0, 100), 1_000_000);
        assert_eq!(castle_door_repair_cost(999_999, 1_000_000), 1);
    }
}
