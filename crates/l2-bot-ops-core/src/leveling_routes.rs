//! Pure-safe Rust kernels for `LevelingRoutes` and `EconomicTrip`.
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! main and worker threads.

use std::collections::HashSet;

use crate::{f64_cmp_asc, f64_cmp_desc, js_max, js_min};

// ===========================================================================
// Shared JS numeric helpers
// ===========================================================================

#[inline]
pub(crate) fn js_round(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    if (-0.5..0.0).contains(&x) {
        return -0.0;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

#[inline]
fn js_to_int32(x: f64) -> i32 {
    if !x.is_finite() || x == 0.0 {
        return 0;
    }
    let t = x.trunc();
    let two32 = 4294967296.0_f64;
    let mut rem = t % two32;
    if rem < 0.0 {
        rem += two32;
    }
    if rem >= 2147483648.0 {
        (rem - two32) as i32
    } else {
        rem as i32
    }
}

#[inline]
fn js_str_to_num(s: &str) -> f64 {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return 0.0;
    }
    match trimmed {
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ => trimmed.parse::<f64>().unwrap_or(f64::NAN),
    }
}

// ===========================================================================
// Part 1: LevelingRoutes
// ===========================================================================

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StarterRegionDef {
    pub id: &'static str,
    pub loc_x: f64,
    pub loc_y: f64,
    pub radius: f64,
}

/// Cohort centers mirror PopulationSeedPlanner.STARTER_REGIONS.
pub const STARTER_REGIONS: &[StarterRegionDef] = &[
    StarterRegionDef {
        id: "human",
        loc_x: -80000.0,
        loc_y: 250000.0,
        radius: 42000.0,
    },
    StarterRegionDef {
        id: "elf",
        loc_x: 46000.0,
        loc_y: 40000.0,
        radius: 42000.0,
    },
    StarterRegionDef {
        id: "dark_elf",
        loc_x: 27000.0,
        loc_y: 11000.0,
        radius: 42000.0,
    },
    StarterRegionDef {
        id: "orc",
        loc_x: -57000.0,
        loc_y: -113000.0,
        radius: 42000.0,
    },
    StarterRegionDef {
        id: "dwarf",
        loc_x: 108000.0,
        loc_y: -175000.0,
        radius: 42000.0,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteDef {
    pub id: &'static str,
    pub name: &'static str,
    pub min_level: i32,
    pub max_level: i32,
    pub modes: &'static [&'static str],
    pub roles: &'static [&'static str],
    pub required_skill: Option<u32>,
    pub required_tags: Option<&'static [&'static str]>,
    pub preferred_tags: Option<&'static [&'static str]>,
    pub avoid_tags: Option<&'static [&'static str]>,
    pub preferred_roles: Option<&'static [&'static str]>,
    pub reason: &'static str,
}

const ALL_MODES: &[&str] = &["solo", "duo", "party"];
const SOLO_DUO: &[&str] = &["solo", "duo"];
const DUO_PARTY: &[&str] = &["duo", "party"];
const PARTY_ONLY: &[&str] = &["party"];
const ALL_ROLES: &[&str] = &[
    "dps", "tank", "dagger", "archer", "mage", "healer", "buffer", "spoiler", "crafter",
];

pub const ROUTES: &[RouteDef] = &[
    RouteDef {
        id: "starter_local",
        name: "starter village hunting",
        min_level: 1,
        max_level: 20,
        modes: ALL_MODES,
        roles: ALL_ROLES,
        required_skill: None,
        required_tags: Some(&["starter"]),
        preferred_tags: Some(&["starter", "local"]),
        avoid_tags: None,
        preferred_roles: None,
        reason: "starter_leveling",
    },
    RouteDef {
        id: "ruins_undead_20_30",
        name: "Ruins of Agony/Despair",
        min_level: 18,
        max_level: 30,
        modes: ALL_MODES,
        roles: &["dps", "tank", "dagger", "archer", "healer", "buffer", "spoiler", "crafter"],
        required_skill: None,
        required_tags: None,
        preferred_tags: Some(&["undead", "ruins"]),
        avoid_tags: None,
        preferred_roles: None,
        reason: "early_undead_and_ruins",
    },
    RouteDef {
        id: "execution_wasteland_25_35",
        name: "Execution Ground/Wasteland",
        min_level: 25,
        max_level: 35,
        modes: ALL_MODES,
        roles: ALL_ROLES,
        required_skill: None,
        required_tags: None,
        preferred_tags: Some(&["undead", "lizardman", "insect"]),
        avoid_tags: None,
        preferred_roles: None,
        reason: "mid_d_grade_grind",
    },
    RouteDef {
        id: "spoiler_lizardmen_35_40",
        name: "Plains of the Lizardmen material route",
        min_level: 35,
        max_level: 40,
        modes: SOLO_DUO,
        roles: &["spoiler"],
        required_skill: None,
        required_tags: Some(&["lizardman"]),
        preferred_tags: Some(&["material"]),
        avoid_tags: None,
        preferred_roles: None,
        reason: "spoiler_materials",
    },
    RouteDef {
        id: "cruma_construct_spoil_40_45",
        name: "Cruma construct spoil route",
        min_level: 40,
        max_level: 45,
        modes: ALL_MODES,
        roles: &["spoiler", "crafter"],
        required_skill: None,
        required_tags: Some(&["construct"]),
        preferred_tags: Some(&["material"]),
        avoid_tags: None,
        preferred_roles: None,
        reason: "spoiler_construct_materials",
    },
    RouteDef {
        id: "death_pass_dv_40_52",
        name: "Death Pass/Dragon Valley",
        min_level: 38,
        max_level: 54,
        modes: ALL_MODES,
        roles: &["dps", "tank", "dagger", "archer", "mage", "buffer", "spoiler", "crafter"],
        required_skill: None,
        required_tags: None,
        preferred_tags: Some(&["dragon", "undead", "beast"]),
        avoid_tags: None,
        preferred_roles: None,
        reason: "c_grade_transition",
    },
    RouteDef {
        id: "cleric_undead_40_74",
        name: "cleric undead route",
        min_level: 40,
        max_level: 74,
        modes: ALL_MODES,
        roles: &["healer"],
        required_skill: Some(1028),
        required_tags: Some(&["undead"]),
        preferred_tags: Some(&["cemetery", "forest_dead", "devils_isle"]),
        avoid_tags: None,
        preferred_roles: None,
        reason: "cleric_might_of_heaven",
    },
    RouteDef {
        id: "normal_hp_mage_52_70",
        name: "normal HP mage fields",
        min_level: 52,
        max_level: 70,
        modes: SOLO_DUO,
        roles: &["mage"],
        required_skill: None,
        required_tags: None,
        preferred_tags: Some(&["normal_hp", "forest_dead", "blazing_swamp", "valley_saints"]),
        avoid_tags: Some(&["catacomb", "high_hp"]),
        preferred_roles: None,
        reason: "mage_low_downtime",
    },
    RouteDef {
        id: "fighter_cata_60_75",
        name: "catacomb fighter farm",
        min_level: 58,
        max_level: 75,
        modes: DUO_PARTY,
        roles: &["dps", "tank", "dagger", "archer", "spoiler"],
        required_skill: None,
        required_tags: Some(&["catacomb"]),
        preferred_tags: None,
        avoid_tags: None,
        preferred_roles: Some(&["buffer", "healer"]),
        reason: "fighter_party_catacomb",
    },
    RouteDef {
        id: "mage_party_65_78",
        name: "mage party route",
        min_level: 65,
        max_level: 78,
        modes: PARTY_ONLY,
        roles: &["mage", "buffer", "healer"],
        required_skill: None,
        required_tags: None,
        preferred_tags: Some(&["tower", "wall_argos", "varka", "ketra", "forest_dead"]),
        avoid_tags: Some(&["high_magic_resist"]),
        preferred_roles: None,
        reason: "mage_party_damage",
    },
    RouteDef {
        id: "tank_deep_party_60_78",
        name: "deep dungeon tank route",
        min_level: 60,
        max_level: 78,
        modes: PARTY_ONLY,
        roles: &["tank"],
        required_skill: None,
        required_tags: None,
        preferred_tags: Some(&["dvc", "forbidden_gateway", "imperial_tomb", "lair"]),
        avoid_tags: None,
        preferred_roles: None,
        reason: "tank_needed_deep",
    },
    RouteDef {
        id: "varka_ketra_70_85",
        name: "Varka/Ketra high level route",
        min_level: 70,
        max_level: 85,
        modes: ALL_MODES,
        roles: ALL_ROLES,
        required_skill: None,
        required_tags: None,
        preferred_tags: Some(&["varka", "ketra"]),
        avoid_tags: None,
        preferred_roles: None,
        reason: "high_level_c4_route",
    },
];

pub const TAG_PATTERNS: &[(&str, &[&str])] = &[
    (
        "undead",
        &[
            "zombie", "skeleton", "ghoul", "ghost", "corpse", "bone", "undead", "doom", "shade",
            "specter", "spirit",
        ],
    ),
    ("ruins", &["ruin", "agony", "despair"]),
    ("lizardman", &["lizard", "leto", "langk", "delu"]),
    ("insect", &["ant", "spider", "scarab", "stakato", "bug", "wasp"]),
    (
        "construct",
        &[
            "porta", "excuro", "catherok", "mordeo", "krator", "golem", "construct", "guardian",
        ],
    ),
    ("dragon", &["drake", "wyrm", "dragon", "malruk"]),
    (
        "beast",
        &[
            "beast", "buffalo", "kookaburra", "cougar", "antelope", "wolf", "bear",
        ],
    ),
    (
        "catacomb",
        &[
            "nephilim",
            "lilim",
            "seal",
            "branded",
            "apostate",
            "witch",
            "forbidden path",
            "catacomb",
            "necropolis",
        ],
    ),
    (
        "forest_dead",
        &["forest of the dead", "bone", "skull", "vampire", "undead"],
    ),
    ("blazing_swamp", &["blazing", "lava", "ash", "swamp"]),
    ("valley_saints", &["saint", "shine", "pilgrim", "judge"]),
    ("tower", &["tower", "angel", "platinum", "toi"]),
    (
        "wall_argos",
        &["argos", "tomb guardian", "guardian of the grave"],
    ),
    ("varka", &["varka", "silenos"]),
    ("ketra", &["ketra", "orc outpost"]),
    ("dvc", &["dvc", "antharas", "karik", "cave servant", "malruk"]),
    ("lair", &["lair", "antharas", "karik"]),
    ("imperial_tomb", &["imperial", "tomb", "scarab"]),
    (
        "forbidden_gateway",
        &["forbidden gateway", "grave", "doom knight"],
    ),
    (
        "material",
        &[
            "lizard", "lizardman", "porta", "excuro", "catherok", "mordeo", "krator", "gargoyle",
            "bone", "ore",
        ],
    ),
    ("starter", &["keltir", "gremlin", "wolf", "orc", "goblin", "imp"]),
    (
        "normal_hp",
        &[
            "alligator", "silenos", "orc", "beast", "buffalo", "antelope", "shine", "bone",
            "vampire",
        ],
    ),
];

#[inline]
fn is_js_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn contains_word_phrase(text: &str, phrase: &str) -> bool {
    if phrase.is_empty() || text.len() < phrase.len() {
        return false;
    }
    let bytes = text.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = text[start..].find(phrase) {
        let pos = start + rel;
        let end = pos + phrase.len();
        let before_ok = pos == 0 || !is_js_word_byte(bytes[pos - 1]);
        let after_ok = end == bytes.len() || !is_js_word_byte(bytes[end]);
        if before_ok && after_ok {
            return true;
        }
        start = pos + 1;
    }
    false
}

fn uniq_strings<I>(iter: I) -> Vec<String>
where
    I: IntoIterator<Item = String>,
{
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for s in iter {
        if !s.is_empty() && seen.insert(s.clone()) {
            out.push(s);
        }
    }
    out
}

pub fn derive_tags(
    spot_id: &str,
    spot_name: &str,
    npc_names: &[String],
    min_level: f64,
    max_level: f64,
    tags_authoritative: bool,
    raw_tags: &[String],
) -> Vec<String> {
    if tags_authoritative {
        return uniq_strings(raw_tags.iter().cloned());
    }
    let mut parts = Vec::with_capacity(2 + npc_names.len());
    parts.push(spot_id);
    parts.push(spot_name);
    for npc in npc_names {
        parts.push(npc.as_str());
    }
    let text = parts.join(" ").to_lowercase();

    let mut tags: Vec<String> = Vec::new();
    for &(tag, phrases) in TAG_PATTERNS {
        if phrases.iter().any(|p| contains_word_phrase(&text, p)) {
            tags.push(tag.to_string());
        }
    }
    if min_level <= 18.0 && max_level <= 20.0 {
        tags.push("starter".to_string());
    }
    if max_level - min_level <= 5.0 {
        tags.push("normal_hp".to_string());
    }
    uniq_strings(tags)
}

pub fn derive_starter_regions(loc_x: f64, loc_y: f64) -> Vec<&'static str> {
    if !loc_x.is_finite() || !loc_y.is_finite() {
        return Vec::new();
    }
    let mut matches: Vec<(&'static str, f64)> = Vec::new();
    for region in STARTER_REGIONS {
        let dx = loc_x - region.loc_x;
        let dy = loc_y - region.loc_y;
        let d2 = dx * dx + dy * dy;
        if d2 <= region.radius * region.radius {
            matches.push((region.id, d2));
        }
    }
    matches.sort_by(|a, b| f64_cmp_asc(a.1, b.1));
    matches.into_iter().map(|(id, _)| id).collect()
}

pub fn capacity_for_spot(explicit_capacity: f64, density: f64) -> f64 {
    if explicit_capacity > 0.0 {
        return explicit_capacity;
    }
    let density_capacity = js_round(density * 0.75);
    js_max(9.0, js_min(36.0, density_capacity))
}

pub fn room_for_spot(explicit_capacity: f64, density: f64) -> f64 {
    js_max(1.0, capacity_for_spot(explicit_capacity, density))
}

pub fn locality_penalty_for_spot(
    starter_region: &str,
    level: f64,
    local_until_level: f64,
    explicit_regions: &[String],
    tags: &[String],
    derived_starter_regions: &[String],
) -> f64 {
    if starter_region.is_empty() || level > local_until_level {
        return 0.0;
    }
    if !explicit_regions.is_empty() {
        return if explicit_regions.iter().any(|r| r == starter_region) {
            0.0
        } else {
            10000.0
        };
    }
    if !tags.iter().any(|t| t == "starter") {
        return 0.0;
    }
    if !derived_starter_regions.is_empty()
        && !derived_starter_regions.iter().any(|r| r == starter_region)
    {
        10000.0
    } else {
        0.0
    }
}

pub fn stable_variation(spot_id: &str, actor_key: &str) -> f64 {
    let mut hash: u32 = 2166136261;
    for unit in spot_id.encode_utf16().chain(std::iter::once(b':' as u16)).chain(actor_key.encode_utf16()) {
        hash ^= unit as u32;
        hash = hash.wrapping_mul(16777619);
    }
    (hash % 25) as f64
}

pub fn resolve_mode(
    explicit_mode: &str,
    has_party_id: bool,
    route_mode: &str,
    activity: &str,
) -> String {
    if !explicit_mode.is_empty() {
        explicit_mode.to_string()
    } else if has_party_id {
        "party".to_string()
    } else if !route_mode.is_empty() {
        route_mode.to_string()
    } else if activity == "grouped" {
        "party".to_string()
    } else {
        "solo".to_string()
    }
}

pub fn resolve_target_level(
    actual_level: f64,
    mode: &str,
    recovery_penalty: f64,
    level_band: &str,
) -> f64 {
    if actual_level > 0.0 && (mode == "party" || mode == "duo") {
        return actual_level;
    }
    if actual_level > 0.0 {
        return js_max(1.0, actual_level - recovery_penalty);
    }
    let parts: Vec<f64> = level_band.split('-').map(js_str_to_num).collect();
    if parts.len() >= 2 && parts[0].is_finite() && parts[1].is_finite() {
        return js_round((parts[0] + parts[1]) / 2.0);
    }
    if !parts.is_empty() && parts[0].is_finite() && parts[0] != 0.0 {
        parts[0]
    } else {
        1.0
    }
}

fn has_all(tags: &[String], required: &[&str]) -> bool {
    required.iter().all(|req| tags.iter().any(|t| t == req))
}

fn overlap_count(tags: &[String], wanted: &[&str]) -> usize {
    wanted.iter().filter(|w| tags.iter().any(|t| t == *w)).count()
}

pub fn route_applies(
    route: &RouteDef,
    level: f64,
    mode: &str,
    role: &str,
    known_skills: &[u32],
    tags: &[String],
) -> bool {
    if level < (route.min_level - 3) as f64 || level > (route.max_level + 3) as f64 {
        return false;
    }
    if !route.modes.contains(&mode) {
        return false;
    }
    if !route.roles.contains(&role) {
        return false;
    }
    if let Some(skill_id) = route.required_skill {
        if !known_skills.contains(&skill_id) {
            return false;
        }
    }
    if let Some(req) = route.required_tags {
        if !has_all(tags, req) {
            return false;
        }
    }
    if let Some(avoid) = route.avoid_tags {
        if overlap_count(tags, avoid) > 0 {
            return false;
        }
    }
    true
}

pub fn score_route(
    route: &RouteDef,
    spot_level: f64,
    level: f64,
    mode: &str,
    role: &str,
    tags: &[String],
) -> f64 {
    let level_gap = (spot_level - level).abs();
    let route_mid = (route.min_level + route.max_level) as f64 / 2.0;
    let route_gap = (route_mid - level).abs();
    let preferred_tag_count = route
        .preferred_tags
        .map(|pt| overlap_count(tags, pt))
        .unwrap_or(0) as f64;
    let mode_bonus = if route.modes.contains(&mode) { 16.0 } else { 0.0 };
    let role_bonus = if route.roles.contains(&role) { 28.0 } else { 0.0 };
    let required_tag_bonus = route
        .required_tags
        .map(|rt| rt.len() as f64 * 30.0)
        .unwrap_or(0.0);
    let narrow_role_bonus = if route.roles.len() <= 3 { 18.0 } else { 0.0 };

    70.0 + mode_bonus
        + role_bonus
        + required_tag_bonus
        + narrow_role_bonus
        + preferred_tag_count * 22.0
        - level_gap * 12.0
        - route_gap * 1.5
}

pub fn match_best_route(
    spot_level: f64,
    level: f64,
    mode: &str,
    role: &str,
    known_skills: &[u32],
    tags: &[String],
) -> Option<(usize, f64)> {
    let mut matches: Vec<(usize, f64)> = ROUTES
        .iter()
        .enumerate()
        .filter(|(_, route)| route_applies(route, level, mode, role, known_skills, tags))
        .map(|(idx, route)| (idx, score_route(route, spot_level, level, mode, role, tags)))
        .collect();
    matches.sort_by(|a, b| f64_cmp_desc(a.1, b.1).then_with(|| a.0.cmp(&b.0)));
    matches.into_iter().next()
}

#[derive(Debug, Clone)]
pub struct ScoreSpotInput {
    pub spot_id: String,
    pub spot_level: f64,
    pub density: f64,
    pub explicit_capacity: f64,
    pub in_peace_zone: bool,
    pub local_until_level: f64,
    pub explicit_regions: Vec<String>,
    pub tags: Vec<String>,
    pub derived_starter_regions: Vec<String>,
    pub level: f64,
    pub mode: String,
    pub role: String,
    pub starter_region: String,
    pub actor_key: String,
    pub known_skills: Vec<u32>,
    pub hunting_ground_allowed: bool,
    pub has_economics: bool,
    pub value_hours: f64,
    pub matchup_penalty: f64,
    pub matchup_eligible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScoreSpotOutcome {
    pub route_index: Option<usize>,
    pub route_score: f64,
    pub base_score: f64,
    pub level_gap: f64,
    pub capacity: f64,
    pub locality_penalty: f64,
    pub hunting_ground_penalty: f64,
    pub efficiency_adjustment: f64,
    pub variation: f64,
    pub score: f64,
}

pub fn score_spot_core(input: &ScoreSpotInput) -> ScoreSpotOutcome {
    let best_route = match_best_route(
        input.spot_level,
        input.level,
        &input.mode,
        &input.role,
        &input.known_skills,
        &input.tags,
    );
    let (route_index, route_score) = match best_route {
        Some((idx, s)) => (Some(idx), s),
        None => (None, 0.0),
    };
    let level_gap = (input.spot_level - input.level).abs();
    let density = js_min(12.0, input.density);
    let peace_penalty = if input.in_peace_zone { 40.0 } else { 0.0 };
    let base_score = density * 3.0 - level_gap * 18.0 - peace_penalty;

    let capacity = capacity_for_spot(input.explicit_capacity, input.density);
    let locality_penalty = locality_penalty_for_spot(
        &input.starter_region,
        input.level,
        input.local_until_level,
        &input.explicit_regions,
        &input.tags,
        &input.derived_starter_regions,
    );
    let hunting_ground_penalty = if input.hunting_ground_allowed {
        0.0
    } else {
        10000.0
    };
    let variation = stable_variation(&input.spot_id, &input.actor_key);
    let efficiency_adjustment = if input.has_economics {
        input.value_hours * 100.0
    } else {
        0.0
    };
    let matchup_ineligible_penalty = if input.matchup_eligible {
        0.0
    } else {
        10000.0
    };
    let score = base_score
        + route_score
        + variation
        + efficiency_adjustment
        - locality_penalty
        - hunting_ground_penalty
        - input.matchup_penalty
        - matchup_ineligible_penalty;

    ScoreSpotOutcome {
        route_index,
        route_score,
        base_score,
        level_gap,
        capacity,
        locality_penalty,
        hunting_ground_penalty,
        efficiency_adjustment,
        variation,
        score,
    }
}

pub fn rank_indices_desc(scores: &[f64]) -> Vec<u32> {
    let mut indices: Vec<usize> = (0..scores.len()).collect();
    indices.sort_by(|&a, &b| f64_cmp_desc(scores[a], scores[b]).then_with(|| a.cmp(&b)));
    indices.into_iter().map(|i| i as u32).collect()
}

// ===========================================================================
// Part 2: EconomicTrip
// ===========================================================================

pub const TOWN_RADIUS: f64 = 6000.0;
pub const HOP_MS: f64 = 5000.0;
pub const RUN_SPEED: f64 = 120.0;
pub const SCROLL_CAST_MS: f64 = 20000.0;
pub const KARMA_TOWN_NAME: &str = "Floran Village";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TownDef {
    pub key: &'static str,
    pub name: &'static str,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub respawn_town: Option<&'static str>,
}

/// Ordered identically to `TownRespawn.js::TOWNS`.
pub const TOWNS: &[TownDef] = &[
    TownDef { key: "aden_town", name: "Aden", loc_x: 146737.0, loc_y: 25807.0, loc_z: -2008.0, respawn_town: None },
    TownDef { key: "de_village", name: "Dark Elven Village", loc_x: 9670.0, loc_y: 15537.0, loc_z: -4576.0, respawn_town: None },
    TownDef { key: "dion_town", name: "Dion", loc_x: 15631.0, loc_y: 142885.0, loc_z: -2704.0, respawn_town: None },
    TownDef { key: "dwarven_village", name: "Dwarven Village", loc_x: 115072.0, loc_y: -178176.0, loc_z: -880.0, respawn_town: None },
    TownDef { key: "elven_village", name: "Elven Village", loc_x: 46926.0, loc_y: 51511.0, loc_z: -2976.0, respawn_town: None },
    TownDef { key: "floran_village", name: "Floran Village", loc_x: 17144.0, loc_y: 170156.0, loc_z: -3504.0, respawn_town: Some("dion_town") },
    TownDef { key: "giran_town", name: "Giran", loc_x: 83396.0, loc_y: 147904.0, loc_z: -3400.0, respawn_town: None },
    TownDef { key: "gludin_village", name: "Gludin", loc_x: -80752.0, loc_y: 149776.0, loc_z: -3040.0, respawn_town: None },
    TownDef { key: "gludio_town", name: "Gludio", loc_x: -12736.0, loc_y: 122816.0, loc_z: -3112.0, respawn_town: None },
    TownDef { key: "goddard_town", name: "Goddard", loc_x: 147966.0, loc_y: -55228.0, loc_z: -2728.0, respawn_town: None },
    TownDef { key: "hunters_village", name: "Hunter's Village", loc_x: 117129.0, loc_y: 76917.0, loc_z: -2688.0, respawn_town: None },
    TownDef { key: "innadril_town", name: "Heine", loc_x: 111386.0, loc_y: 219413.0, loc_z: -3544.0, respawn_town: None },
    TownDef { key: "orc_village", name: "Orc Village", loc_x: -45264.0, loc_y: -112512.0, loc_z: -256.0, respawn_town: None },
    TownDef { key: "oren_town", name: "Oren", loc_x: 82992.0, loc_y: 53171.0, loc_z: -1496.0, respawn_town: None },
    TownDef { key: "rune_town", name: "Rune", loc_x: 43824.0, loc_y: -47664.0, loc_z: -792.0, respawn_town: None },
    TownDef { key: "ti_village", name: "Talking Island", loc_x: -84108.0, loc_y: 244604.0, loc_z: -3728.0, respawn_town: None },
];

const IDX_ADEN: usize = 0;
const IDX_DE: usize = 1;
const IDX_DION: usize = 2;
const IDX_DWARF: usize = 3;
const IDX_ELF: usize = 4;
const IDX_FLORAN: usize = 5;
const IDX_GIRAN: usize = 6;
const IDX_GLUDIN: usize = 7;
const IDX_GLUDIO: usize = 8;
const IDX_GODDARD: usize = 9;
const IDX_HUNTERS: usize = 10;
const IDX_INNADRIL: usize = 11;
const IDX_ORC: usize = 12;
const IDX_OREN: usize = 13;
const IDX_RUNE: usize = 14;
const IDX_TI: usize = 15;

struct DungeonOverride {
    cell_x: i32,
    cell_y: i32,
    below_z: f64,
    town_idx: usize,
}

const DUNGEON_OVERRIDES: &[DungeonOverride] = &[DungeonOverride {
    cell_x: 21,
    cell_y: 25,
    below_z: -3790.0,
    town_idx: IDX_TI,
}];

struct RespawnZone {
    town_idx: usize,
    points: &'static [(f64, f64)],
}

const RESPAWN_ZONES: &[RespawnZone] = &[
    RespawnZone {
        town_idx: IDX_OREN,
        points: &[
            (117258.0, -17696.0),
            (111573.0, -6727.0),
            (104357.0, -204.0),
            (98363.0, -186.0),
            (98372.0, -24720.0),
        ],
    },
    RespawnZone {
        town_idx: IDX_GODDARD,
        points: &[
            (97820.0, -33007.0),
            (130600.0, -33101.0),
            (131029.0, -19205.0),
            (114478.0, -17118.0),
            (113183.0, -18971.0),
            (97723.0, -24594.0),
        ],
    },
    RespawnZone {
        town_idx: IDX_ADEN,
        points: &[
            (130704.0, -21362.0),
            (130886.0, -209.0),
            (112747.0, -173.0),
            (108637.0, -3399.0),
            (115372.0, -13695.0),
        ],
    },
];

/// Exact 121 cells matching `TownRespawn.regionIndex.cells` (`19_16` -> `rune_town`).
const CELL_TO_TOWN: &[(i32, i32, usize)] = &[
    (23, 18, IDX_ADEN), (24, 17, IDX_ADEN), (24, 18, IDX_ADEN), (25, 17, IDX_ADEN),
    (25, 18, IDX_ADEN), (25, 19, IDX_ADEN), (24, 19, IDX_ADEN),
    (20, 18, IDX_DE), (19, 18, IDX_DE), (19, 19, IDX_DE), (18, 19, IDX_DE),
    (18, 18, IDX_DE), (18, 20, IDX_DE), (17, 19, IDX_DE),
    (18, 10, IDX_DION), (20, 21, IDX_DION), (20, 22, IDX_DION), (21, 21, IDX_DION), (21, 22, IDX_DION),
    (23, 10, IDX_DWARF), (23, 11, IDX_DWARF), (23, 12, IDX_DWARF), (24, 10, IDX_DWARF),
    (24, 11, IDX_DWARF), (24, 12, IDX_DWARF), (25, 10, IDX_DWARF), (25, 11, IDX_DWARF), (25, 12, IDX_DWARF),
    (21, 19, IDX_ELF), (21, 20, IDX_ELF), (20, 19, IDX_ELF), (20, 20, IDX_ELF),
    (20, 23, IDX_FLORAN),
    (21, 23, IDX_GIRAN), (22, 21, IDX_GIRAN), (22, 22, IDX_GIRAN), (23, 21, IDX_GIRAN),
    (23, 22, IDX_GIRAN), (24, 21, IDX_GIRAN), (25, 21, IDX_GIRAN), (20, 24, IDX_GIRAN),
    (21, 24, IDX_GIRAN), (21, 25, IDX_GIRAN),
    (16, 20, IDX_GLUDIN), (16, 21, IDX_GLUDIN), (16, 22, IDX_GLUDIN), (17, 20, IDX_GLUDIN),
    (17, 21, IDX_GLUDIN), (17, 22, IDX_GLUDIN), (17, 23, IDX_GLUDIN), (18, 22, IDX_GLUDIN),
    (18, 23, IDX_GLUDIN), (18, 24, IDX_GLUDIN), (19, 24, IDX_GLUDIN),
    (19, 20, IDX_GLUDIO), (18, 21, IDX_GLUDIO), (19, 21, IDX_GLUDIO), (19, 22, IDX_GLUDIO),
    (19, 23, IDX_GLUDIO), (19, 26, IDX_GLUDIO), (20, 26, IDX_GLUDIO),
    (23, 16, IDX_GODDARD), (24, 14, IDX_GODDARD), (24, 15, IDX_GODDARD), (24, 16, IDX_GODDARD),
    (25, 14, IDX_GODDARD), (25, 15, IDX_GODDARD), (25, 16, IDX_GODDARD), (26, 14, IDX_GODDARD),
    (20, 10, IDX_HUNTERS), (23, 20, IDX_HUNTERS), (23, 19, IDX_HUNTERS), (24, 20, IDX_HUNTERS), (25, 20, IDX_HUNTERS),
    (22, 23, IDX_INNADRIL), (22, 24, IDX_INNADRIL), (22, 25, IDX_INNADRIL), (23, 23, IDX_INNADRIL),
    (23, 24, IDX_INNADRIL), (23, 25, IDX_INNADRIL), (24, 23, IDX_INNADRIL),
    (18, 14, IDX_ORC), (19, 13, IDX_ORC), (19, 14, IDX_ORC), (19, 15, IDX_ORC),
    (20, 13, IDX_ORC), (20, 14, IDX_ORC), (20, 15, IDX_ORC), (16, 10, IDX_ORC),
    (19, 10, IDX_OREN), (21, 18, IDX_OREN), (22, 20, IDX_OREN), (22, 19, IDX_OREN),
    (22, 18, IDX_OREN), (22, 17, IDX_OREN), (23, 17, IDX_OREN),
    (21, 15, IDX_RUNE), (21, 16, IDX_RUNE), (21, 17, IDX_RUNE), (22, 15, IDX_RUNE),
    (22, 16, IDX_RUNE), (23, 15, IDX_RUNE), (16, 11, IDX_RUNE), (17, 10, IDX_RUNE),
    (17, 11, IDX_RUNE), (19, 17, IDX_RUNE), (20, 16, IDX_RUNE), (20, 17, IDX_RUNE),
    (19, 16, IDX_RUNE), (15, 10, IDX_RUNE), (15, 11, IDX_RUNE), (15, 12, IDX_RUNE),
    (15, 23, IDX_TI), (15, 24, IDX_TI), (15, 25, IDX_TI), (16, 23, IDX_TI),
    (16, 24, IDX_TI), (16, 25, IDX_TI), (17, 24, IDX_TI), (17, 25, IDX_TI), (18, 25, IDX_TI),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegionalTownOutcome {
    pub town: TownDef,
    pub edges: u32,
}

pub fn regional_town(x: f64, y: f64, z: f64) -> RegionalTownOutcome {
    let cell_x = (js_to_int32(x) >> 15) + 20;
    let cell_y = (js_to_int32(y) >> 15) + 18;
    let mut edges: u32 = 0;

    for dungeon in DUNGEON_OVERRIDES {
        let matches = dungeon.cell_x == cell_x
            && dungeon.cell_y == cell_y
            && z.is_finite()
            && z < dungeon.below_z;
        edges += 1;
        if matches {
            return RegionalTownOutcome {
                town: TOWNS[dungeon.town_idx],
                edges,
            };
        }
    }

    for zone in RESPAWN_ZONES {
        let mut inside = false;
        let len = zone.points.len();
        let mut previous = len - 1;
        for at in 0..len {
            let (px, py) = zone.points[at];
            let (qx, qy) = zone.points[previous];
            if (py > y) != (qy > y) && x < (qx - px) * (y - py) / (qy - py) + px {
                inside = !inside;
            }
            edges += 1;
            previous = at;
        }
        if inside {
            return RegionalTownOutcome {
                town: TOWNS[zone.town_idx],
                edges,
            };
        }
    }

    for &(cx, cy, town_idx) in CELL_TO_TOWN {
        if cx == cell_x && cy == cell_y {
            return RegionalTownOutcome {
                town: TOWNS[town_idx],
                edges,
            };
        }
    }

    let mut closest_idx = 0usize;
    let mut best_dist = f64::INFINITY;
    for (idx, town) in TOWNS.iter().enumerate() {
        let dx = town.loc_x - x;
        let dy = town.loc_y - y;
        let next = dx * dx + dy * dy;
        if next < best_dist {
            closest_idx = idx;
            best_dist = next;
        }
        edges += 1;
    }

    RegionalTownOutcome {
        town: TOWNS[closest_idx],
        edges,
    }
}

#[inline]
pub fn valid_point(x: f64, y: f64) -> bool {
    x.is_finite() && y.is_finite() && (x != 0.0 || y != 0.0)
}

#[inline]
pub fn run_ms(x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    ((x1 - x2).hypot(y1 - y2) / RUN_SPEED * 1000.0).ceil()
}

#[allow(clippy::too_many_arguments)]
pub fn forward_duration_ms(
    from_x: f64,
    from_y: f64,
    start_x: f64,
    start_y: f64,
    gate_x: f64,
    gate_y: f64,
    to_x: f64,
    to_y: f64,
    hops: f64,
    has_scroll: bool,
) -> f64 {
    let in_start = (from_x - start_x).hypot(from_y - start_y) <= TOWN_RADIUS;
    let scroll = !in_start && has_scroll;
    let lead = if scroll {
        SCROLL_CAST_MS
    } else {
        run_ms(from_x, from_y, start_x, start_y)
    };
    lead + hops * HOP_MS + run_ms(gate_x, gate_y, to_x, to_y)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReturnScanOutcome {
    pub best_ms: f64,
    pub min_tele: f64,
    pub edges: u32,
}

#[allow(clippy::too_many_arguments)]
pub fn return_scan(
    from_x: f64,
    from_y: f64,
    start_x: f64,
    start_y: f64,
    to_x: f64,
    to_y: f64,
    tp_x: &[f64],
    tp_y: &[f64],
    tp_hops: &[i32],
) -> ReturnScanOutcome {
    let mut best = run_ms(from_x, from_y, to_x, to_y);
    let lead = if (from_x - start_x).hypot(from_y - start_y) <= TOWN_RADIUS {
        run_ms(from_x, from_y, start_x, start_y)
    } else {
        SCROLL_CAST_MS
    };
    let mut min_tele = f64::INFINITY;
    let n = tp_x.len().min(tp_y.len()).min(tp_hops.len());
    for i in 0..n {
        let hops = tp_hops[i];
        if hops >= 0 {
            let tail = run_ms(tp_x[i], tp_y[i], to_x, to_y);
            let candidate = (hops as f64) * HOP_MS + tail;
            if candidate < min_tele {
                min_tele = candidate;
            }
            let total = lead + candidate;
            if total < best {
                best = total;
            }
        }
    }
    ReturnScanOutcome {
        best_ms: best,
        min_tele,
        edges: n as u32,
    }
}

pub fn return_from_cached(
    from_x: f64,
    from_y: f64,
    start_x: f64,
    start_y: f64,
    to_x: f64,
    to_y: f64,
    cached_min_tele: f64,
) -> f64 {
    let best = run_ms(from_x, from_y, to_x, to_y);
    let lead = if (from_x - start_x).hypot(from_y - start_y) <= TOWN_RADIUS {
        run_ms(from_x, from_y, start_x, start_y)
    } else {
        SCROLL_CAST_MS
    };
    js_min(best, lead + cached_min_tele)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TripDetailsOutcome {
    pub known: bool,
    pub hours: f64,
    pub fees: f64,
}

pub fn finalize_details(
    duration_ms: f64,
    back_ms: f64,
    baseline_ms: f64,
    fee: f64,
) -> TripDetailsOutcome {
    let hours = js_max(0.0, duration_ms + back_ms - baseline_ms) / 3600000.0;
    if hours.is_finite() && fee.is_finite() && fee >= 0.0 {
        TripDetailsOutcome {
            known: true,
            hours,
            fees: fee,
        }
    } else {
        TripDetailsOutcome {
            known: false,
            hours: f64::NAN,
            fees: f64::NAN,
        }
    }
}

pub fn validate_trip_row(known: bool, hours: f64, fees: f64) -> TripDetailsOutcome {
    if known && hours.is_finite() && hours >= 0.0 && fees.is_finite() && fees >= 0.0 {
        TripDetailsOutcome {
            known: true,
            hours,
            fees,
        }
    } else {
        TripDetailsOutcome {
            known: false,
            hours: f64::NAN,
            fees: f64::NAN,
        }
    }
}

pub fn budget_cost(known: bool, hours: f64, fees: f64, hour_adena: f64) -> f64 {
    if known
        && hours.is_finite()
        && hours >= 0.0
        && fees.is_finite()
        && fees >= 0.0
        && hour_adena.is_finite()
        && hour_adena >= 0.0
    {
        js_round(hours * hour_adena) + fees
    } else {
        f64::INFINITY
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point3D {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TripStateInput {
    pub activity: Option<String>,
    pub current_region: Option<String>,
    pub loc: Option<Point3D>,
    pub scroll_amount: f64,
    pub karma: f64,
    pub market_return_loc: Option<Point3D>,
    pub has_travel: bool,
    pub travel_town_name: Option<String>,
    pub travel_spot_id: Option<String>,
    pub travel_arrival_activity: Option<String>,
    pub travel_to: Option<Point3D>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TripFrameTravel {
    pub town_name: Option<String>,
    pub spot_id: Option<String>,
    pub arrival_activity: Option<String>,
    pub to: Option<Point3D>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TripFrame {
    pub activity: String,
    pub current_region: Option<String>,
    pub loc: Option<Point3D>,
    pub scroll_amount: f64,
    pub karma: f64,
    pub market_return_loc: Option<Point3D>,
    pub travel: Option<TripFrameTravel>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TripRouteTravel {
    pub town_name: Option<String>,
    pub arrival_activity: String,
    pub to: Option<Point3D>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TripRouteInputs {
    pub activity: String,
    pub current_region: Option<String>,
    pub loc: Option<Point3D>,
    pub scroll_amount: f64,
    pub karma: f64,
    pub market_return_loc: Option<Point3D>,
    pub travel: Option<TripRouteTravel>,
    pub key: String,
}

#[inline]
fn norm_coord(v: f64) -> f64 {
    if v.is_finite() && v != 0.0 {
        v
    } else {
        0.0
    }
}

#[inline]
fn norm_point(p: Option<Point3D>) -> Option<Point3D> {
    p.map(|pt| Point3D {
        loc_x: norm_coord(pt.loc_x),
        loc_y: norm_coord(pt.loc_y),
        loc_z: norm_coord(pt.loc_z),
    })
}

pub fn build_trip_frame(input: &TripStateInput) -> TripFrame {
    let closes = if input.karma > 0.0 { 1.0 } else { 0.0 };
    let scroll_amt = if input.scroll_amount.is_finite() && input.scroll_amount > 0.0 {
        input.scroll_amount
    } else {
        0.0
    };
    let travel = if input.has_travel {
        Some(TripFrameTravel {
            town_name: input.travel_town_name.clone(),
            spot_id: input.travel_spot_id.clone(),
            arrival_activity: input.travel_arrival_activity.clone(),
            to: norm_point(input.travel_to),
        })
    } else {
        None
    };
    TripFrame {
        activity: input.activity.clone().unwrap_or_default(),
        current_region: input.current_region.clone(),
        loc: norm_point(input.loc),
        scroll_amount: scroll_amt,
        karma: closes,
        market_return_loc: norm_point(input.market_return_loc),
        travel,
    }
}

fn push_json_str(buf: &mut String, s: &str) {
    buf.push('"');
    for ch in s.chars() {
        match ch {
            '"' => buf.push_str("\\\""),
            '\\' => buf.push_str("\\\\"),
            '\x08' => buf.push_str("\\b"),
            '\x0c' => buf.push_str("\\f"),
            '\n' => buf.push_str("\\n"),
            '\r' => buf.push_str("\\r"),
            '\t' => buf.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(buf, "\\u{:04x}", c as u32);
            }
            c => buf.push(c),
        }
    }
    buf.push('"');
}

fn push_json_opt_str(buf: &mut String, opt: Option<&str>) {
    match opt {
        Some(s) => push_json_str(buf, s),
        None => buf.push_str("null"),
    }
}

fn push_json_f64(buf: &mut String, v: f64) {
    if !v.is_finite() {
        buf.push_str("null");
    } else if v == 0.0 {
        buf.push('0');
    } else if v.fract() == 0.0 && v.abs() < 9007199254740992.0 {
        use std::fmt::Write;
        let _ = write!(buf, "{}", v as i64);
    } else {
        use std::fmt::Write;
        let _ = write!(buf, "{v}");
    }
}

fn push_json_point(buf: &mut String, pt: Option<Point3D>) {
    match pt {
        None => buf.push_str("null"),
        Some(p) => {
            buf.push_str("{\"locX\":");
            push_json_f64(buf, p.loc_x);
            buf.push_str(",\"locY\":");
            push_json_f64(buf, p.loc_y);
            buf.push_str(",\"locZ\":");
            push_json_f64(buf, p.loc_z);
            buf.push('}');
        }
    }
}

pub fn build_trip_key(input: &TripStateInput) -> String {
    build_trip_route_inputs(input).key
}

pub fn build_trip_route_inputs(input: &TripStateInput) -> TripRouteInputs {
    let shopping = input.activity.as_deref() == Some("shopping");
    let accepted = input.activity.as_deref() == Some("traveling")
        && input.has_travel
        && input.travel_arrival_activity.as_deref() == Some("shopping");
    let back = norm_point(input.market_return_loc);
    let to = if accepted {
        norm_point(input.travel_to)
    } else {
        None
    };

    let activity = if shopping {
        "shopping".to_string()
    } else if accepted {
        "traveling".to_string()
    } else {
        String::new()
    };
    let current_region = if shopping {
        input.current_region.clone()
    } else {
        None
    };
    let loc = if shopping || (accepted && to.is_none()) || (!shopping && !accepted && back.is_none()) {
        norm_point(input.loc)
    } else {
        None
    };
    let scroll_amount = if input.scroll_amount.is_finite() && input.scroll_amount > 0.0 {
        1.0
    } else {
        0.0
    };
    let karma = if input.karma > 0.0 { 1.0 } else { 0.0 };
    let travel = if accepted {
        Some(TripRouteTravel {
            town_name: input.travel_town_name.clone(),
            arrival_activity: "shopping".to_string(),
            to,
        })
    } else {
        None
    };

    // Canonical JSON string matching JS `JSON.stringify(routeInputs(state))`.
    let mut key = String::with_capacity(192);
    key.push_str("{\"activity\":");
    push_json_str(&mut key, &activity);
    key.push_str(",\"currentRegion\":");
    push_json_opt_str(&mut key, current_region.as_deref());
    key.push_str(",\"loc\":");
    push_json_point(&mut key, loc);
    key.push_str(",\"inventory\":{\"736\":{\"amount\":");
    push_json_f64(&mut key, scroll_amount);
    key.push_str("}},\"stats\":{\"karma\":");
    push_json_f64(&mut key, karma);
    key.push_str(",\"marketReturn\":");
    match back {
        None => key.push_str("null"),
        Some(b) => {
            key.push_str("{\"loc\":");
            push_json_point(&mut key, Some(b));
            key.push('}');
        }
    }
    key.push_str(",\"travel\":");
    match &travel {
        None => key.push_str("null"),
        Some(tr) => {
            key.push_str("{\"townName\":");
            push_json_opt_str(&mut key, tr.town_name.as_deref());
            key.push_str(",\"arrivalActivity\":\"shopping\",\"to\":");
            push_json_point(&mut key, tr.to);
            key.push('}');
        }
    }
    key.push_str("}}");

    TripRouteInputs {
        activity,
        current_region,
        loc,
        scroll_amount,
        karma,
        market_return_loc: back,
        travel,
        key,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TripContextOutcome {
    /// `"unknown"`, `"here"`, or `"plan"`.
    pub status: &'static str,
    pub from: Option<Point3D>,
    pub returning: Option<Point3D>,
    pub continuing_visit: bool,
    pub closes_towns: bool,
    pub has_scroll: bool,
}

pub fn resolve_trip_context(
    has_state: bool,
    town_known: bool,
    target_town: &str,
    input: &TripStateInput,
    origin: Option<Point3D>,
) -> TripContextOutcome {
    let closes_towns = input.karma > 0.0;
    if !has_state || !town_known || (closes_towns && target_town != KARMA_TOWN_NAME) {
        return TripContextOutcome {
            status: "unknown",
            from: None,
            returning: None,
            continuing_visit: false,
            closes_towns,
            has_scroll: false,
        };
    }
    let accepted = input.activity.as_deref() == Some("traveling")
        && input.has_travel
        && input.travel_arrival_activity.as_deref() == Some("shopping");
    let here = if input.activity.as_deref() == Some("shopping") {
        input.current_region.as_deref()
    } else if accepted {
        input.travel_town_name.as_deref()
    } else {
        None
    };
    if here == Some(target_town) {
        return TripContextOutcome {
            status: "here",
            from: None,
            returning: None,
            continuing_visit: false,
            closes_towns,
            has_scroll: false,
        };
    }
    let continuing_visit = input.activity.as_deref() == Some("shopping") || accepted;
    let from = if accepted && input.travel_to.is_some() {
        input.travel_to
    } else if continuing_visit {
        input.loc
    } else {
        origin.or(input.market_return_loc).or(input.loc)
    };
    let Some(from_pt) = from else {
        return TripContextOutcome {
            status: "unknown",
            from: None,
            returning: None,
            continuing_visit,
            closes_towns,
            has_scroll: false,
        };
    };
    if !valid_point(from_pt.loc_x, from_pt.loc_y) {
        return TripContextOutcome {
            status: "unknown",
            from: None,
            returning: None,
            continuing_visit,
            closes_towns,
            has_scroll: false,
        };
    }
    let returning = if continuing_visit {
        input.market_return_loc
    } else {
        Some(from_pt)
    };
    if let Some(ret_pt) = returning {
        if !valid_point(ret_pt.loc_x, ret_pt.loc_y) {
            return TripContextOutcome {
                status: "unknown",
                from: None,
                returning: None,
                continuing_visit,
                closes_towns,
                has_scroll: false,
            };
        }
    }
    TripContextOutcome {
        status: "plan",
        from: Some(from_pt),
        returning,
        continuing_visit,
        closes_towns,
        has_scroll: input.scroll_amount.is_finite() && input.scroll_amount > 0.0,
    }
}

// ===========================================================================
// Unit tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_and_regions_have_expected_counts() {
        assert_eq!(STARTER_REGIONS.len(), 5);
        assert_eq!(ROUTES.len(), 12);
        assert_eq!(TOWNS.len(), 16);
        assert_eq!(CELL_TO_TOWN.len(), 121);
    }

    #[test]
    fn derive_tags_word_boundaries_and_authoritative() {
        let tags = derive_tags(
            "field_undead",
            "Cemetery Bones",
            &[
                "Ghoul".into(),
                "Skeleton Archer".into(),
                "Bone Collector".into(),
            ],
            58.0,
            64.0,
            false,
            &[],
        );
        assert!(tags.contains(&"undead".to_string()));
        assert!(tags.contains(&"forest_dead".to_string()));
        assert!(tags.contains(&"material".to_string()));
        assert!(tags.contains(&"normal_hp".to_string()));
        assert!(!tags.contains(&"starter".to_string()));

        // Authoritative overrides incidental mob names like Orc.
        let auth = derive_tags(
            "7_41",
            "Elven Ruins",
            &["Tunath Orc Warrior".into()],
            9.0,
            22.0,
            true,
            &["dungeon".into(), "undead".into(), "ruins".into(), "undead".into()],
        );
        assert_eq!(auth, vec!["dungeon", "undead", "ruins"]);

        // Multi-word phrase & word boundary checks
        let dead_forest = derive_tags(
            "x",
            "Forest of the Dead",
            &["Backbone".into(), "Vampire".into()],
            60.0,
            70.0,
            false,
            &[],
        );
        assert!(dead_forest.contains(&"forest_dead".to_string()));
        // "Backbone" must not match "bone" alone if not a word boundary; "Forest of the Dead" + "Vampire" match forest_dead.
        let non_word = derive_tags("x", "Backbone", &["SomeOther".into()], 60.0, 70.0, false, &[]);
        assert!(!non_word.contains(&"undead".to_string()));

        // Overlapping prefix mismatch followed by valid boundary match
        let overlap = derive_tags("x", "backbone bone", &[], 60.0, 70.0, false, &[]);
        assert!(overlap.contains(&"undead".to_string()));

        // NaN level bounds must not inject starter/normal_hp
        let nan_levels = derive_tags("x", "Plain", &[], f64::NAN, f64::NAN, false, &[]);
        assert!(!nan_levels.contains(&"starter".to_string()));
        assert!(!nan_levels.contains(&"normal_hp".to_string()));
    }

    #[test]
    fn starter_regions_overlap_and_sorting() {
        assert_eq!(derive_starter_regions(46000.0, 40000.0), vec!["elf", "dark_elf"]);
        assert_eq!(derive_starter_regions(27000.0, 11000.0), vec!["dark_elf", "elf"]);
        assert!(derive_starter_regions(f64::NAN, 40000.0).is_empty());
        assert!(derive_starter_regions(0.0, 200000.0).is_empty());
    }

    #[test]
    fn capacity_room_and_js_round_parity() {
        assert_eq!(js_round(0.49999999999999994), 0.0);
        assert_eq!(js_round(0.5), 1.0);
        assert_eq!(js_round(-1.5), -1.0);
        assert_eq!(js_round(-0.5).to_bits(), (-0.0_f64).to_bits());

        assert_eq!(capacity_for_spot(0.0, 4.0), 9.0);
        assert_eq!(capacity_for_spot(0.0, 40.0), 30.0);
        assert_eq!(capacity_for_spot(0.0, 200.0), 36.0);
        assert_eq!(capacity_for_spot(15.0, 200.0), 15.0);
        assert_eq!(room_for_spot(0.5, 1.0), 1.0);
    }

    #[test]
    fn route_matching_and_ranking_with_nan_safety() {
        let undead_tags = vec!["undead".to_string(), "forest_dead".to_string()];
        // Healer without skill 1028 cannot take cleric_undead_40_74
        let no_skill = match_best_route(61.0, 61.0, "solo", "healer", &[], &undead_tags);
        assert_ne!(no_skill.map(|(i, _)| ROUTES[i].id), Some("cleric_undead_40_74"));

        // Healer with skill 1028 takes cleric_undead_40_74
        let with_skill = match_best_route(61.0, 61.0, "solo", "healer", &[1028], &undead_tags);
        assert_eq!(with_skill.map(|(i, _)| ROUTES[i].id), Some("cleric_undead_40_74"));

        // Ranking handles NaN, -0.0, +0.0 without panicking
        let ranked = rank_indices_desc(&[10.0, f64::NAN, -0.0, 0.0, 25.0]);
        assert_eq!(ranked, vec![4, 0, 2, 3, 1]);
    }

    #[test]
    fn locality_and_stable_variation() {
        let tags = vec!["starter".to_string()];
        let derived = vec!["elf".to_string(), "dark_elf".to_string()];
        assert_eq!(locality_penalty_for_spot("elf", 6.0, 20.0, &[], &tags, &derived), 0.0);
        assert_eq!(locality_penalty_for_spot("dark_elf", 6.0, 20.0, &[], &tags, &derived), 0.0);
        assert_eq!(locality_penalty_for_spot("orc", 6.0, 20.0, &[], &tags, &derived), 10000.0);
        assert_eq!(locality_penalty_for_spot("orc", 21.0, 20.0, &[], &tags, &derived), 0.0);

        let v1 = stable_variation("field_undead", "9301");
        let v2 = stable_variation("field_undead", "9301");
        assert_eq!(v1, v2);
        assert!((0.0..25.0).contains(&v1));
    }

    #[test]
    fn economic_trip_regional_town_and_cost_math() {
        // Dungeon override: cell 21_25 below -3790 -> Talking Island
        let elven_ruins = regional_town(45596.0, 247589.0, -6518.0);
        assert_eq!(elven_ruins.town.key, "ti_village");
        assert_eq!(elven_ruins.edges, 1);

        // Overworld in cell 21_25 (above -3790) -> Giran
        let overworld = regional_town(45596.0, 247589.0, -3000.0);
        assert_eq!(overworld.town.key, "giran_town");

        // Polygon zone: Aden polygon
        let aden = regional_town(120000.0, -10000.0, -3000.0);
        assert_eq!(aden.town.key, "aden_town");

        // Cell 19_16 -> Rune (overwrite of orc_village in TownRespawn)
        let rune_cell = regional_town((-1 << 15) as f64, (-2 << 15) as f64, 0.0);
        assert_eq!(rune_cell.town.key, "rune_town");

        // Forward + return + budget math
        assert!(!valid_point(0.0, 0.0));
        assert!(!valid_point(f64::NAN, 100.0));
        assert!(valid_point(15631.0, 142885.0));

        let fwd = forward_duration_ms(25000.0, 140000.0, 15631.0, 142885.0, 83396.0, 147904.0, 83396.0, 147904.0, 1.0, true);
        assert_eq!(fwd, 25000.0); // 20000 scroll (>6000 from Dion) + 5000 hop + 0 walk

        let details = finalize_details(25000.0, 10000.0, 5000.0, 9800.0);
        assert!(details.known);
        assert!((details.hours - 30000.0 / 3600000.0).abs() < 1e-12);
        assert_eq!(details.fees, 9800.0);

        let cost = budget_cost(details.known, details.hours, details.fees, 120000.0);
        assert_eq!(cost, 1000.0 + 9800.0);
        assert_eq!(budget_cost(false, f64::NAN, f64::NAN, 1000.0), f64::INFINITY);
    }

    #[test]
    fn economic_trip_return_scan_and_route_inputs() {
        let scan = return_scan(
            83396.0,
            147904.0,
            83396.0,
            147904.0,
            20000.0,
            140000.0,
            &[15631.0, 83396.0],
            &[142885.0, 147904.0],
            &[1, -1],
        );
        let direct = run_ms(83396.0, 147904.0, 20000.0, 140000.0);
        let expected_tele = 1.0 * HOP_MS + run_ms(15631.0, 142885.0, 20000.0, 140000.0);
        assert_eq!(scan.min_tele, expected_tele);
        assert_eq!(scan.best_ms, direct.min(expected_tele));
        assert_eq!(scan.edges, 2);

        let cached = return_from_cached(
            83396.0, 147904.0, 83396.0, 147904.0, 20000.0, 140000.0, scan.min_tele,
        );
        assert_eq!(cached, scan.best_ms);

        let base = TripStateInput {
            activity: Some("hunting".into()),
            current_region: Some("Field".into()),
            loc: Some(Point3D { loc_x: 20000.0, loc_y: 140000.0, loc_z: -3000.0 }),
            scroll_amount: 3.0,
            karma: 0.0,
            market_return_loc: None,
            has_travel: false,
            travel_town_name: None,
            travel_spot_id: None,
            travel_arrival_activity: None,
            travel_to: None,
        };
        let rest = TripStateInput { activity: Some("resting".into()), ..base.clone() };
        let one_scroll = TripStateInput { scroll_amount: 1.0, ..base.clone() };
        let no_scroll = TripStateInput { scroll_amount: 0.0, ..base.clone() };
        assert_eq!(build_trip_route_inputs(&base).key, build_trip_route_inputs(&rest).key);
        assert_eq!(build_trip_route_inputs(&base).key, build_trip_route_inputs(&one_scroll).key);
        assert_ne!(build_trip_route_inputs(&base).key, build_trip_route_inputs(&no_scroll).key);

        let ctx_plan = resolve_trip_context(true, true, "Giran", &base, None);
        assert_eq!(ctx_plan.status, "plan");
        assert!(ctx_plan.has_scroll);
        assert_eq!(ctx_plan.returning, base.loc);

        let bad_pt = TripStateInput {
            loc: Some(Point3D { loc_x: f64::NAN, loc_y: 100.0, loc_z: 0.0 }),
            ..base.clone()
        };
        assert_eq!(resolve_trip_context(true, true, "Giran", &bad_pt, None).status, "unknown");

        let shopping_here = TripStateInput {
            activity: Some("shopping".into()),
            current_region: Some("Giran".into()),
            ..base.clone()
        };
        assert_eq!(resolve_trip_context(true, true, "Giran", &shopping_here, None).status, "here");
    }
}
