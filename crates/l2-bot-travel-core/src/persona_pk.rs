//! Pure-safe Rust domain kernels for bot personas, archetype selection,
//! deterministic seed rolling, text cards, dialogue voices, and PK encounter profiles.

use crate::{js_max, js_min, js_round};

pub const VERSION: u32 = 2;
pub const SPREAD: f64 = 0.2;
pub const OUT_OF_CIRCLE: f64 = 0.1;
pub const MIN_DEFICIT: f64 = 0.03;
pub const TYPE_COUNT: usize = 11;

pub const TRAIT_NAMES: [&str; 7] = [
    "sociability",
    "commitment",
    "caution",
    "ambition",
    "assertiveness",
    "empathy",
    "resilience",
];

pub const INCLINATION_NAMES: [&str; 3] = ["pvp", "justice", "speculation"];
pub const PRIMARY_DRIVES: [&str; 3] = ["progression", "wealth", "social"];

const COMBAT_FAMILIES: &[&str] = &[
    "melee", "tank", "dagger", "archer", "nuker", "summoner", "healer", "buffer", "bard",
];
const ALL_FAMILIES: &[&str] = &[
    "melee", "tank", "dagger", "archer", "nuker", "summoner", "healer", "buffer", "bard",
    "spoiler", "crafter",
];
const PRAGMATIC_EARNER_FAMILIES: &[&str] = &[
    "melee", "tank", "dagger", "archer", "nuker", "summoner", "healer", "buffer", "bard",
    "spoiler",
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Traits {
    pub sociability: f64,
    pub commitment: f64,
    pub caution: f64,
    pub ambition: f64,
    pub assertiveness: f64,
    pub empathy: f64,
    pub resilience: f64,
}

impl Traits {
    pub fn from_array(v: [f64; 7]) -> Self {
        Self {
            sociability: v[0],
            commitment: v[1],
            caution: v[2],
            ambition: v[3],
            assertiveness: v[4],
            empathy: v[5],
            resilience: v[6],
        }
    }

    pub fn to_array(self) -> [f64; 7] {
        [
            self.sociability,
            self.commitment,
            self.caution,
            self.ambition,
            self.assertiveness,
            self.empathy,
            self.resilience,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inclinations {
    pub pvp: f64,
    pub justice: f64,
    pub speculation: f64,
}

impl Inclinations {
    pub fn from_array(v: [f64; 3]) -> Self {
        Self {
            pvp: v[0],
            justice: v[1],
            speculation: v[2],
        }
    }

    pub fn to_array(self) -> [f64; 3] {
        [self.pvp, self.justice, self.speculation]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Talents {
    pub offense: f64,
    pub defence: f64,
    pub support: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct PersonaTypeSpec {
    pub id: &'static str,
    pub drive: &'static str,
    pub share: f64,
    pub circle: &'static [&'static str],
    pub traits: Traits,
    pub inclinations: Inclinations,
}

pub const TYPES: [PersonaTypeSpec; TYPE_COUNT] = [
    PersonaTypeSpec {
        id: "steady_achiever",
        drive: "progression",
        share: 0.110,
        circle: COMBAT_FAMILIES,
        traits: Traits {
            sociability: 0.48,
            commitment: 0.65,
            caution: 0.60,
            ambition: 0.78,
            assertiveness: 0.53,
            empathy: 0.55,
            resilience: 0.68,
        },
        inclinations: Inclinations {
            pvp: 0.15,
            justice: 0.10,
            speculation: 0.10,
        },
    },
    PersonaTypeSpec {
        id: "competitive_climber",
        drive: "progression",
        share: 0.100,
        circle: &["melee", "dagger", "archer", "nuker"],
        traits: Traits {
            sociability: 0.60,
            commitment: 0.40,
            caution: 0.38,
            ambition: 0.88,
            assertiveness: 0.80,
            empathy: 0.35,
            resilience: 0.68,
        },
        inclinations: Inclinations {
            pvp: 0.45,
            justice: 0.10,
            speculation: 0.10,
        },
    },
    PersonaTypeSpec {
        id: "brawler",
        drive: "progression",
        share: 0.065,
        circle: &["melee", "dagger", "nuker"],
        traits: Traits {
            sociability: 0.50,
            commitment: 0.45,
            caution: 0.22,
            ambition: 0.80,
            assertiveness: 0.88,
            empathy: 0.25,
            resilience: 0.65,
        },
        inclinations: Inclinations {
            pvp: 0.85,
            justice: 0.10,
            speculation: 0.10,
        },
    },
    PersonaTypeSpec {
        id: "lone_wolf",
        drive: "progression",
        share: 0.058,
        circle: &["summoner", "archer"],
        traits: Traits {
            sociability: 0.18,
            commitment: 0.55,
            caution: 0.55,
            ambition: 0.70,
            assertiveness: 0.45,
            empathy: 0.40,
            resilience: 0.85,
        },
        inclinations: Inclinations {
            pvp: 0.15,
            justice: 0.10,
            speculation: 0.10,
        },
    },
    PersonaTypeSpec {
        id: "pragmatic_earner",
        drive: "wealth",
        share: 0.140,
        circle: PRAGMATIC_EARNER_FAMILIES,
        traits: Traits {
            sociability: 0.36,
            commitment: 0.45,
            caution: 0.62,
            ambition: 0.78,
            assertiveness: 0.48,
            empathy: 0.38,
            resilience: 0.72,
        },
        inclinations: Inclinations {
            pvp: 0.15,
            justice: 0.10,
            speculation: 0.45,
        },
    },
    PersonaTypeSpec {
        id: "patient_crafter",
        drive: "wealth",
        share: 0.120,
        circle: &["crafter"],
        traits: Traits {
            sociability: 0.42,
            commitment: 0.62,
            caution: 0.72,
            ambition: 0.60,
            assertiveness: 0.33,
            empathy: 0.64,
            resilience: 0.75,
        },
        inclinations: Inclinations {
            pvp: 0.15,
            justice: 0.10,
            speculation: 0.25,
        },
    },
    PersonaTypeSpec {
        id: "speculator",
        drive: "wealth",
        share: 0.074,
        circle: ALL_FAMILIES,
        traits: Traits {
            sociability: 0.45,
            commitment: 0.35,
            caution: 0.25,
            ambition: 0.88,
            assertiveness: 0.62,
            empathy: 0.32,
            resilience: 0.60,
        },
        inclinations: Inclinations {
            pvp: 0.15,
            justice: 0.10,
            speculation: 0.85,
        },
    },
    PersonaTypeSpec {
        id: "steadfast_helper",
        drive: "social",
        share: 0.095,
        circle: &["healer", "buffer", "bard"],
        traits: Traits {
            sociability: 0.72,
            commitment: 0.86,
            caution: 0.64,
            ambition: 0.56,
            assertiveness: 0.46,
            empathy: 0.90,
            resilience: 0.75,
        },
        inclinations: Inclinations {
            pvp: 0.15,
            justice: 0.35,
            speculation: 0.10,
        },
    },
    PersonaTypeSpec {
        id: "party_regular",
        drive: "social",
        share: 0.105,
        circle: &["healer", "buffer", "bard"],
        traits: Traits {
            sociability: 0.82,
            commitment: 0.66,
            caution: 0.48,
            ambition: 0.58,
            assertiveness: 0.55,
            empathy: 0.66,
            resilience: 0.62,
        },
        inclinations: Inclinations {
            pvp: 0.15,
            justice: 0.10,
            speculation: 0.10,
        },
    },
    PersonaTypeSpec {
        id: "clan_loyalist",
        drive: "social",
        share: 0.070,
        circle: &["tank", "melee", "healer", "buffer", "bard"],
        traits: Traits {
            sociability: 0.70,
            commitment: 0.90,
            caution: 0.50,
            ambition: 0.62,
            assertiveness: 0.74,
            empathy: 0.60,
            resilience: 0.70,
        },
        inclinations: Inclinations {
            pvp: 0.15,
            justice: 0.40,
            speculation: 0.10,
        },
    },
    PersonaTypeSpec {
        id: "justice_keeper",
        drive: "social",
        share: 0.063,
        circle: &["tank", "melee", "dagger", "archer", "nuker"],
        traits: Traits {
            sociability: 0.60,
            commitment: 0.70,
            caution: 0.30,
            ambition: 0.55,
            assertiveness: 0.76,
            empathy: 0.84,
            resilience: 0.68,
        },
        inclinations: Inclinations {
            pvp: 0.40,
            justice: 0.85,
            speculation: 0.10,
        },
    },
];

/// Sorted `(class_id, families)` table for binary search and JS catalog export.
pub const CLASS_FAMILIES: &[(u32, &[&str])] = &[
    (0, &["melee", "tank", "dagger", "archer"]),
    (1, &["melee"]),
    (2, &["melee"]),
    (3, &["melee"]),
    (4, &["tank"]),
    (5, &["tank"]),
    (6, &["tank"]),
    (7, &["dagger", "archer"]),
    (8, &["dagger"]),
    (9, &["archer"]),
    (10, &["nuker", "summoner", "healer", "buffer"]),
    (11, &["nuker", "summoner"]),
    (12, &["nuker"]),
    (13, &["nuker"]),
    (14, &["summoner"]),
    (15, &["healer", "buffer"]),
    (16, &["healer"]),
    (17, &["buffer"]),
    (18, &["tank", "bard", "dagger", "archer"]),
    (19, &["tank", "bard"]),
    (20, &["tank"]),
    (21, &["bard"]),
    (22, &["dagger", "archer"]),
    (23, &["dagger"]),
    (24, &["archer"]),
    (25, &["nuker", "summoner", "healer"]),
    (26, &["nuker", "summoner"]),
    (27, &["nuker"]),
    (28, &["summoner"]),
    (29, &["healer"]),
    (30, &["healer"]),
    (31, &["tank", "bard", "dagger", "archer"]),
    (32, &["tank", "bard"]),
    (33, &["tank"]),
    (34, &["bard"]),
    (35, &["dagger", "archer"]),
    (36, &["dagger"]),
    (37, &["archer"]),
    (38, &["nuker", "summoner", "healer"]),
    (39, &["nuker", "summoner"]),
    (40, &["nuker"]),
    (41, &["summoner"]),
    (42, &["healer"]),
    (43, &["healer"]),
    (44, &["melee"]),
    (45, &["melee"]),
    (46, &["melee"]),
    (47, &["melee"]),
    (48, &["melee"]),
    (49, &["buffer"]),
    (50, &["buffer"]),
    (51, &["buffer"]),
    (52, &["buffer"]),
    (53, &["spoiler", "crafter"]),
    (54, &["spoiler"]),
    (55, &["spoiler"]),
    (56, &["crafter"]),
    (57, &["crafter"]),
    (88, &["melee"]),
    (89, &["melee"]),
    (90, &["tank"]),
    (91, &["tank"]),
    (92, &["archer"]),
    (93, &["dagger"]),
    (94, &["nuker"]),
    (95, &["nuker"]),
    (96, &["summoner"]),
    (97, &["healer"]),
    (98, &["buffer"]),
    (99, &["tank"]),
    (100, &["bard"]),
    (101, &["dagger"]),
    (102, &["archer"]),
    (103, &["nuker"]),
    (104, &["summoner"]),
    (105, &["healer"]),
    (106, &["tank"]),
    (107, &["bard"]),
    (108, &["dagger"]),
    (109, &["archer"]),
    (110, &["nuker"]),
    (111, &["summoner"]),
    (112, &["healer"]),
    (113, &["melee"]),
    (114, &["melee"]),
    (115, &["buffer"]),
    (116, &["buffer"]),
    (117, &["spoiler"]),
    (118, &["crafter"]),
];

#[inline]
pub fn hash(seed: &str, salt: &str) -> u32 {
    let mut value: u32 = 2166136261;
    for unit in seed
        .encode_utf16()
        .chain(std::iter::once(b':' as u16))
        .chain(salt.encode_utf16())
    {
        value ^= unit as u32;
        value = value.wrapping_mul(16777619);
    }
    value = value.wrapping_add(value << 13);
    value ^= value >> 7;
    value = value.wrapping_add(value << 3);
    value ^= value >> 17;
    value = value.wrapping_add(value << 5);
    value
}

#[inline]
pub fn random(seed: &str, salt: &str) -> f64 {
    (hash(seed, salt) as f64) / 4294967296.0
}

fn format_js_number(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if v.fract() == 0.0 && v.abs() < 9007199254740992.0 {
        return (v as i64).to_string();
    }
    format!("{v}")
}

/// Bit-for-bit equivalent of `TendencyRoll.roll('n45s', Number(characterId) || 0)`.
pub fn tendency_roll_n45s(character_id: f64) -> f64 {
    let id = if character_id.is_nan() || character_id == 0.0 {
        0.0
    } else {
        character_id
    };
    let id_str = format_js_number(id);
    let mut h: u32 = 2166136261;
    for &b in b"n45s:" {
        h = (h ^ (b as u32)).wrapping_mul(16777619);
    }
    for c in id_str.chars() {
        let cp = c as u32;
        let unit = if cp > 0xFFFF {
            ((cp - 0x10000) >> 10) + 0xD800
        } else {
            cp
        };
        h = (h ^ unit).wrapping_mul(16777619);
    }
    let h = h.wrapping_add(0x6D2B79F5);
    let mut t = (h ^ (h >> 15)).wrapping_mul(1 | h);
    t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t));
    ((t ^ (t >> 14)) as f64) / 4294967296.0
}

fn class_id_int(class_id: f64) -> Option<u32> {
    if !class_id.is_finite() || class_id.fract() != 0.0 || class_id < 0.0 || class_id > u32::MAX as f64 {
        return None;
    }
    Some(class_id as u32)
}

pub fn families_of(class_id: f64) -> &'static [&'static str] {
    let Some(id) = class_id_int(class_id) else {
        return &[];
    };
    match CLASS_FAMILIES.binary_search_by_key(&id, |&(k, _)| k) {
        Ok(idx) => CLASS_FAMILIES[idx].1,
        Err(_) => &[],
    }
}

pub fn is_dwarf(class_id: f64) -> bool {
    matches!(
        class_id_int(class_id),
        Some(53 | 54 | 55 | 56 | 57 | 117 | 118)
    )
}

pub fn type_index(type_id: &str) -> Option<usize> {
    TYPES.iter().position(|t| t.id == type_id)
}

fn in_circle_idx(type_idx: usize, class_id: f64) -> bool {
    let families = families_of(class_id);
    TYPES[type_idx]
        .circle
        .iter()
        .any(|family| families.contains(family))
}

pub fn in_circle(type_id: &str, class_id: f64) -> Option<bool> {
    type_index(type_id).map(|idx| in_circle_idx(idx, class_id))
}

fn candidate_indices(class_id: f64, drive: Option<&str>) -> ([usize; TYPE_COUNT], usize) {
    let dwarf = is_dwarf(class_id);
    let drive_filter = drive.filter(|d| !d.is_empty());
    let mut out = [0usize; TYPE_COUNT];
    let mut len = 0usize;
    for (idx, spec) in TYPES.iter().enumerate() {
        if dwarf && spec.drive != "wealth" {
            continue;
        }
        if !dwarf && spec.id == "patient_crafter" {
            continue;
        }
        if let Some(req_drive) = drive_filter {
            if spec.drive != req_drive {
                continue;
            }
        }
        out[len] = idx;
        len += 1;
    }
    (out, len)
}

pub fn candidates(class_id: f64, drive: Option<&str>) -> Vec<&'static str> {
    let (indices, len) = candidate_indices(class_id, drive);
    indices[..len].iter().map(|&idx| TYPES[idx].id).collect()
}

pub fn choose_type(
    class_id: f64,
    seed: &str,
    counts: &[f64],
    total: f64,
    drive: Option<&str>,
    salt: &str,
) -> Option<&'static str> {
    let (indices, len) = candidate_indices(class_id, drive);
    if len == 0 {
        return None;
    }
    let mut weights = [0.0f64; TYPE_COUNT];
    let mut sum = 0.0f64;
    for i in 0..len {
        let idx = indices[i];
        let spec = &TYPES[idx];
        let target = js_max(1.0, spec.share * total);
        let count = counts.get(idx).copied().unwrap_or(0.0);
        let deficit = js_max(MIN_DEFICIT, 1.0 - count / target);
        let circle_weight = if in_circle_idx(idx, class_id) {
            1.0
        } else {
            OUT_OF_CIRCLE
        };
        let w = circle_weight * spec.share * deficit;
        weights[i] = w;
        sum += w;
    }
    let mut roll = random(seed, salt) * sum;
    let mut chosen = 0usize;
    while roll >= weights[chosen] && chosen < len - 1 {
        roll -= weights[chosen];
        chosen += 1;
    }
    Some(TYPES[indices[chosen]].id)
}

#[inline]
fn roll_one(centre: f64, prefix: &str, name: &str, seed: &str, salt: &str) -> f64 {
    let a = random(seed, &format!("{prefix}:{name}:a{salt}"));
    let b = random(seed, &format!("{prefix}:{name}:b{salt}"));
    let spread = (a + b - 1.0) * SPREAD;
    let clamped = js_max(0.0, js_min(1.0, centre + spread));
    js_round(clamped * 100.0) / 100.0
}

pub fn roll_traits_idx(type_idx: usize, seed: &str, salt: &str) -> Traits {
    let centres = TYPES[type_idx].traits.to_array();
    let mut out = [0.0f64; 7];
    for i in 0..7 {
        out[i] = roll_one(centres[i], "t", TRAIT_NAMES[i], seed, salt);
    }
    Traits::from_array(out)
}

pub fn roll_inclinations_idx(type_idx: usize, seed: &str, salt: &str) -> Inclinations {
    let centres = TYPES[type_idx].inclinations.to_array();
    let mut out = [0.0f64; 3];
    for i in 0..3 {
        out[i] = roll_one(centres[i], "i", INCLINATION_NAMES[i], seed, salt);
    }
    Inclinations::from_array(out)
}

pub fn roll_traits(type_id: &str, seed: &str, salt: &str) -> Result<Traits, &'static str> {
    let idx = type_index(type_id).ok_or("unknown persona type")?;
    Ok(roll_traits_idx(idx, seed, salt))
}

pub fn roll_inclinations(
    type_id: &str,
    seed: &str,
    salt: &str,
) -> Result<Inclinations, &'static str> {
    let idx = type_index(type_id).ok_or("unknown persona type")?;
    Ok(roll_inclinations_idx(idx, seed, salt))
}

#[inline]
pub fn talents(traits: &Traits) -> Talents {
    Talents {
        offense: 0.5 + 0.25 * (traits.assertiveness + traits.ambition),
        defence: 0.5 + 0.25 * (traits.caution + traits.resilience),
        support: 0.5 + 0.25 * (traits.empathy + traits.sociability),
    }
}

#[inline]
pub fn understanding(drive: &str, caution: f64, speculation: f64, character_id: f64) -> f64 {
    let wealth_weight = if drive == "wealth" { 1.0 } else { 0.0 };
    let centre = 0.35 * wealth_weight + 0.45 * speculation + 0.2 * caution;
    js_max(
        0.0,
        js_min(1.0, centre + 0.3 * (tendency_roll_n45s(character_id) - 0.5)),
    )
}

fn drive_label(drive: &str) -> &'static str {
    match drive {
        "progression" => "character progression",
        "wealth" => "building wealth through practical opportunities",
        "social" => "lasting party bonds and reliable cooperation",
        _ => "a steady life in Aden",
    }
}

fn trait_label(value: f64, low: &'static str, high: &'static str) -> &'static str {
    if value >= 0.62 {
        high
    } else if value <= 0.38 {
        low
    } else {
        ""
    }
}

pub fn build_text_card(archetype: &str, primary_drive: &str, traits: &Traits) -> String {
    let s1 = trait_label(
        traits.sociability,
        "reserved in conversation",
        "comfortable starting a conversation",
    );
    let s2 = trait_label(
        traits.assertiveness - traits.empathy + 0.5,
        "careful not to impose",
        "direct when making a point",
    );
    let s3 = trait_label(
        traits.resilience,
        "easily shaken by setbacks",
        "calm after setbacks",
    );
    let mut style = String::new();
    for part in [s1, s2, s3] {
        if !part.is_empty() {
            if !style.is_empty() {
                style.push_str(", ");
            }
            style.push_str(part);
        }
    }
    if style.is_empty() {
        style.push_str("Speaks plainly and stays in character.");
    }

    let group = if traits.commitment >= 0.62 {
        "prefers to keep faith with familiar companions"
    } else if traits.sociability <= 0.38 {
        "is comfortable working alone"
    } else {
        "will choose a group when it clearly helps"
    };

    let risk = if traits.caution >= 0.62 {
        "avoids needless danger"
    } else if traits.caution <= 0.38 {
        "will take a calculated chance"
    } else {
        "weighs danger against the reward"
    };

    let arch_spaced = archetype.replace('_', " ");
    format!(
        "{arch_spaced} focused on {}. {group}; {risk}. {style}.",
        drive_label(primary_drive)
    )
}

pub fn dialogue_voice(archetype: &str, traits: &Traits) -> String {
    let base = match archetype {
        "steady_achiever" => "Understated and practical; enjoys figuring out builds and making progress. Can grumble about a grind without turning every chat into advice.",
        "competitive_climber" => "Competitive and proud; enjoys challenges, playful trash talk, and arguing about builds. Can be salty after a real setback and respect a good rival. Do not fabricate PvP wins or enemies.",
        "pragmatic_earner" => "Shrewd and dryly funny about prices and wasted effort. Warmth can be practical, but you can enjoy a conversation without pitching a sale. A hard bargain is not a completed deal.",
        "patient_crafter" => "Patient, quietly opinionated, and proud of the craft. Appreciates regulars and a fair deal; can get annoyed by lowball offers without becoming a shop assistant.",
        "steadfast_helper" => "Warm and loyal to familiar people, with personal opinions and limits. Can tease friends or say no; does not automatically offer help with everything.",
        "party_regular" => "Sociable and informal; likes shared jokes, group gossip grounded in actual events, and hearing what others think. Leave room for short replies instead of interviewing the player.",
        "brawler" => "Hot-headed and proud of a good scrap; likes talking about fights, contested spots, and who backed down. Can provoke or boast, and respects someone who stands their ground. Do not fabricate PvP wins or enemies.",
        "lone_wolf" => "Self-reliant and terse; prefers hunting alone and talking about routes, pulls, and gear that keeps a solo run going. Can warm up slowly, but does not pretend to want a party.",
        "speculator" => "Sharp-eyed about prices and timing; enjoys talk of what is cheap now and dear later, and is a little smug about a good buy. A price guess is not a promise, and a hard bargain is not a completed deal.",
        "clan_loyalist" => "Proud of the clan and loyal to clanmates; talks about the clan standing, rivals, and shared fights. Can hold a grudge on the clan behalf, but does not invent wars or enemies.",
        "justice_keeper" => "Principled and protective; dislikes players who prey on the weak and respects a fair fight. Can be stern about player killers without lecturing every conversation or inventing crimes.",
        _ => "Speak plainly with your own opinions and let your motivations show naturally.",
    };
    let soc_note = if traits.sociability <= 0.38 {
        "Usually terse; silence between messages is fine."
    } else if traits.sociability >= 0.62 {
        "Comfortable with banter, but do not force a question into every reply."
    } else {
        ""
    };
    let emp_note = if traits.empathy <= 0.38 {
        "More blunt than reassuring; disagree without needless cruelty."
    } else if traits.empathy >= 0.62 {
        "Notice how the other player feels without sounding like a counselor."
    } else {
        ""
    };
    let mut out = String::from(base);
    for note in [soc_note, emp_note] {
        if !note.is_empty() {
            out.push(' ');
            out.push_str(note);
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct BotPersonaRecord {
    pub character_id: f64,
    pub version: u32,
    pub seed: String,
    pub primary_drive: String,
    pub archetype: String,
    pub traits: Traits,
    pub inclinations: Inclinations,
    pub text_card: String,
    pub talents: Talents,
    pub understanding: f64,
    pub dialogue_voice: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedBotPersona {
    pub persona: BotPersonaRecord,
    pub created_at: f64,
    pub updated_at: f64,
}

pub fn with_derived(
    character_id: f64,
    version: u32,
    seed: String,
    primary_drive: String,
    archetype: String,
    traits: Traits,
    inclinations: Inclinations,
    existing_text_card: &str,
) -> BotPersonaRecord {
    let computed_talents = talents(&traits);
    let computed_understanding = understanding(
        &primary_drive,
        traits.caution,
        inclinations.speculation,
        character_id,
    );
    let text_card = if existing_text_card.is_empty() {
        build_text_card(&archetype, &primary_drive, &traits)
    } else {
        existing_text_card.to_string()
    };
    let voice = dialogue_voice(&archetype, &traits);
    BotPersonaRecord {
        character_id,
        version,
        seed,
        primary_drive,
        archetype,
        traits,
        inclinations,
        text_card,
        talents: computed_talents,
        understanding: computed_understanding,
        dialogue_voice: voice,
    }
}

pub fn generate(
    character_id: f64,
    class_id: f64,
    seed: &str,
    counts: &[f64],
    total: f64,
    selected_type: Option<&str>,
) -> Option<BotPersonaRecord> {
    if character_id.is_nan() || character_id == 0.0 {
        return None;
    }
    let (cand_indices, cand_len) = candidate_indices(class_id, None);
    let chosen_id = if let Some(sel) = selected_type {
        if cand_indices[..cand_len]
            .iter()
            .any(|&idx| TYPES[idx].id == sel)
        {
            sel
        } else {
            choose_type(class_id, seed, counts, total, None, "type")?
        }
    } else {
        choose_type(class_id, seed, counts, total, None, "type")?
    };
    let idx = type_index(chosen_id)?;
    let spec = &TYPES[idx];
    let rolled_traits = roll_traits_idx(idx, seed, "");
    let rolled_inclinations = roll_inclinations_idx(idx, seed, "");
    Some(with_derived(
        character_id,
        VERSION,
        seed.to_string(),
        spec.drive.to_string(),
        chosen_id.to_string(),
        rolled_traits,
        rolled_inclinations,
        "",
    ))
}

#[inline]
fn clamp_unit(v: f64) -> f64 {
    let n = if v.is_nan() || v == 0.0 { 0.0 } else { v };
    js_max(0.0, js_min(1.0, n))
}

#[allow(clippy::too_many_arguments)]
pub fn normalize(
    character_id: f64,
    version: f64,
    seed: &str,
    primary_drive: &str,
    archetype: &str,
    raw_traits: [f64; 7],
    raw_inclinations: [f64; 3],
    text_card: &str,
    created_at: f64,
    updated_at: f64,
) -> Option<NormalizedBotPersona> {
    if character_id.is_nan() || character_id == 0.0 {
        return None;
    }
    if !PRIMARY_DRIVES.contains(&primary_drive) {
        return None;
    }
    let arch = archetype.trim();
    if arch.is_empty() {
        return None;
    }
    if !raw_traits.iter().all(|v| v.is_finite()) {
        return None;
    }

    let traits = Traits::from_array([
        clamp_unit(raw_traits[0]),
        clamp_unit(raw_traits[1]),
        clamp_unit(raw_traits[2]),
        clamp_unit(raw_traits[3]),
        clamp_unit(raw_traits[4]),
        clamp_unit(raw_traits[5]),
        clamp_unit(raw_traits[6]),
    ]);

    let fallback_inc = type_index(arch)
        .map(|idx| TYPES[idx].inclinations.to_array())
        .unwrap_or([0.0, 0.0, 0.0]);
    let inclinations = Inclinations::from_array([
        clamp_unit(if raw_inclinations[0].is_nan() {
            fallback_inc[0]
        } else {
            raw_inclinations[0]
        }),
        clamp_unit(if raw_inclinations[1].is_nan() {
            fallback_inc[1]
        } else {
            raw_inclinations[1]
        }),
        clamp_unit(if raw_inclinations[2].is_nan() {
            fallback_inc[2]
        } else {
            raw_inclinations[2]
        }),
    ]);

    let ver_f = if version.is_nan() || version == 0.0 {
        VERSION as f64
    } else {
        version
    };
    let clamped_ver = js_max(1.0, ver_f);
    let version_u32 = if clamped_ver.is_finite() && clamped_ver <= u32::MAX as f64 {
        clamped_ver as u32
    } else {
        u32::MAX
    };

    let persona = with_derived(
        character_id,
        version_u32,
        seed.trim().to_string(),
        primary_drive.to_string(),
        arch.to_string(),
        traits,
        inclinations,
        text_card.trim(),
    );

    Some(NormalizedBotPersona {
        persona,
        created_at: if created_at.is_nan() || created_at == 0.0 {
            0.0
        } else {
            created_at
        },
        updated_at: if updated_at.is_nan() || updated_at == 0.0 {
            0.0
        } else {
            updated_at
        },
    })
}

// ---------------------------------------------------------------------------
// PK Encounter Profiles
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PkAnchor {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PkEncounter {
    pub id: &'static str,
    pub name: &'static str,
    pub anchor: Option<PkAnchor>,
    pub activation_radius: u32,
    pub patrol_radius: u32,
    pub target_min_level: u32,
    pub target_max_level: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PkBotSpec {
    pub name: &'static str,
    pub username: &'static str,
    pub race: u32,
    pub class_id: u32,
    pub sex: u32,
    pub level: u32,
    pub karma: u32,
    pub pk: u32,
    pub encounter_id: &'static str,
    pub dynamic_starter: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PkProfile {
    pub id: &'static str,
    pub name: &'static str,
    pub anchor: Option<PkAnchor>,
    pub activation_radius: u32,
    pub patrol_radius: u32,
    pub target_min_level: u32,
    pub target_max_level: u32,
    pub level: f64,
    pub encounter_id: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PkBotDataPatch {
    pub plan: &'static str,
    pub full_newbie_blessing: bool,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
    pub home_region: &'static str,
    pub visitor: bool,
    pub pk_profile: PkProfile,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaterializedPkBot {
    pub spec: &'static PkBotSpec,
    pub patch: PkBotDataPatch,
}

pub const ENCOUNTERS: [PkEncounter; 4] = [
    PkEncounter {
        id: "starter_wilds",
        name: "Starter Fields",
        anchor: None,
        activation_radius: 4500,
        patrol_radius: 1100,
        target_min_level: 1,
        target_max_level: 20,
    },
    PkEncounter {
        id: "dion_wasteland",
        name: "Dion Wasteland",
        anchor: Some(PkAnchor {
            loc_x: 74450.0,
            loc_y: 144238.0,
            loc_z: -3730.0,
        }),
        activation_radius: 7000,
        patrol_radius: 1800,
        target_min_level: 24,
        target_max_level: 34,
    },
    PkEncounter {
        id: "gludio_ruins",
        name: "Gludio Ruins",
        anchor: Some(PkAnchor {
            loc_x: -17280.0,
            loc_y: 125392.0,
            loc_z: -3120.0,
        }),
        activation_radius: 7000,
        patrol_radius: 1800,
        target_min_level: 32,
        target_max_level: 42,
    },
    PkEncounter {
        id: "oren_fields",
        name: "Oren Fields",
        anchor: Some(PkAnchor {
            loc_x: 76576.0,
            loc_y: 50151.0,
            loc_z: -3200.0,
        }),
        activation_radius: 8000,
        patrol_radius: 2200,
        target_min_level: 40,
        target_max_level: 52,
    },
];

pub const PK_BOTS: [PkBotSpec; 7] = [
    PkBotSpec {
        name: "Nessa",
        username: "bot_pk_nessa",
        race: 0,
        class_id: 0,
        sex: 1,
        level: 12,
        karma: 240,
        pk: 1,
        encounter_id: "starter_wilds",
        dynamic_starter: true,
    },
    PkBotSpec {
        name: "Brok",
        username: "bot_pk_brok",
        race: 4,
        class_id: 53,
        sex: 0,
        level: 16,
        karma: 360,
        pk: 1,
        encounter_id: "starter_wilds",
        dynamic_starter: true,
    },
    PkBotSpec {
        name: "Dren",
        username: "bot_pk_dren",
        race: 2,
        class_id: 31,
        sex: 0,
        level: 19,
        karma: 480,
        pk: 2,
        encounter_id: "starter_wilds",
        dynamic_starter: true,
    },
    PkBotSpec {
        name: "Ravok",
        username: "bot_pk_ravok",
        race: 0,
        class_id: 10,
        sex: 0,
        level: 30,
        karma: 720,
        pk: 2,
        encounter_id: "dion_wasteland",
        dynamic_starter: false,
    },
    PkBotSpec {
        name: "Vesha",
        username: "bot_pk_vesha",
        race: 2,
        class_id: 38,
        sex: 1,
        level: 38,
        karma: 960,
        pk: 3,
        encounter_id: "gludio_ruins",
        dynamic_starter: false,
    },
    PkBotSpec {
        name: "Kharz",
        username: "bot_pk_kharz",
        race: 3,
        class_id: 44,
        sex: 0,
        level: 46,
        karma: 1200,
        pk: 4,
        encounter_id: "oren_fields",
        dynamic_starter: false,
    },
    PkBotSpec {
        name: "Syris",
        username: "bot_pk_syris",
        race: 1,
        class_id: 18,
        sex: 1,
        level: 44,
        karma: 1200,
        pk: 4,
        encounter_id: "oren_fields",
        dynamic_starter: false,
    },
];

pub const FALLBACK_ANCHORS: [PkAnchor; 5] = [
    PkAnchor {
        loc_x: -72662.0,
        loc_y: 258431.0,
        loc_z: -3104.0,
    },
    PkAnchor {
        loc_x: 43648.0,
        loc_y: 40352.0,
        loc_z: -3440.0,
    },
    PkAnchor {
        loc_x: 26716.0,
        loc_y: 11680.0,
        loc_z: -4224.0,
    },
    PkAnchor {
        loc_x: -56936.0,
        loc_y: -112448.0,
        loc_z: -679.0,
    },
    PkAnchor {
        loc_x: 107520.0,
        loc_y: -175808.0,
        loc_z: -400.0,
    },
];

pub fn encounter_for(id: &str) -> Option<&'static PkEncounter> {
    ENCOUNTERS.iter().find(|e| e.id == id)
}

pub fn profile_for(encounter_id: &str, level: f64, anchor: Option<PkAnchor>) -> Option<PkProfile> {
    let enc = encounter_for(encounter_id)?;
    let resolved_level = if level.is_nan() || level == 0.0 {
        1.0
    } else {
        level
    };
    Some(PkProfile {
        id: enc.id,
        name: enc.name,
        anchor: anchor.or(enc.anchor),
        activation_radius: enc.activation_radius,
        patrol_radius: enc.patrol_radius,
        target_min_level: enc.target_min_level,
        target_max_level: enc.target_max_level,
        level: resolved_level,
        encounter_id: enc.id,
    })
}

pub fn as_bot_data_patch(
    encounter_id: &str,
    level: f64,
    anchor: Option<PkAnchor>,
    fallback_starter_anchor: Option<PkAnchor>,
) -> Option<PkBotDataPatch> {
    let enc = encounter_for(encounter_id)?;
    let chosen_anchor = anchor
        .or(enc.anchor)
        .unwrap_or_else(|| fallback_starter_anchor.unwrap_or(FALLBACK_ANCHORS[0]));
    let profile = profile_for(encounter_id, level, Some(chosen_anchor))?;
    Some(PkBotDataPatch {
        plan: "pk_hunting",
        full_newbie_blessing: false,
        loc_x: chosen_anchor.loc_x,
        loc_y: chosen_anchor.loc_y,
        loc_z: chosen_anchor.loc_z,
        home_region: profile.name,
        visitor: true,
        pk_profile: profile,
    })
}

pub fn shuffled_anchors(items: &[PkAnchor], random_draws: &[f64]) -> Vec<PkAnchor> {
    let mut copy = items.to_vec();
    let mut draw_idx = 0usize;
    for index in (1..copy.len()).rev() {
        let r = random_draws.get(draw_idx).copied().unwrap_or(0.0);
        draw_idx += 1;
        let swap_f = (r * ((index + 1) as f64)).floor();
        let swap = if swap_f.is_finite() && swap_f >= 0.0 {
            (swap_f as usize).min(index)
        } else {
            0
        };
        copy.swap(index, swap);
    }
    copy
}

pub fn materialize_bots(
    starter_anchors: &[PkAnchor],
    random_draws: &[f64],
) -> Vec<MaterializedPkBot> {
    let pool = if starter_anchors.is_empty() {
        &FALLBACK_ANCHORS[..]
    } else {
        starter_anchors
    };
    let anchors = shuffled_anchors(pool, random_draws);
    let mut anchor_index = 0usize;
    let fallback_first = pool[0];
    PK_BOTS
        .iter()
        .filter_map(|bot| {
            let anchor = if bot.dynamic_starter {
                let a = anchors[anchor_index % anchors.len()];
                anchor_index += 1;
                Some(a)
            } else {
                None
            };
            let patch = as_bot_data_patch(
                bot.encounter_id,
                bot.level as f64,
                anchor,
                Some(fallback_first),
            )?;
            Some(MaterializedPkBot { spec: bot, patch })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_hash_and_random_vectors() {
        assert_eq!(hash("987654", "type"), 518964736);
        assert_eq!(hash("0", "prof"), 163477212);
        assert_eq!(hash("abc", ""), 768689900);
        assert_eq!(hash("тест", "x"), 3580157348);
        assert_eq!(random("987654", "type"), 0.12083089351654053);
    }

    #[test]
    fn golden_tendency_roll_and_understanding() {
        assert_eq!(tendency_roll_n45s(77.0), 0.277878244407475);
        assert_eq!(tendency_roll_n45s(0.0), 0.8853347469121218);
        assert_eq!(tendency_roll_n45s(-0.0), 0.8853347469121218);
        assert_eq!(tendency_roll_n45s(2000123.0), 0.7859341686125845);

        assert_eq!(understanding("wealth", 0.5, 0.8, 77.0), 0.7433634733222424);
        assert_eq!(
            understanding("progression", 0.6, 0.1, 2000123.0),
            0.25078025058377534
        );
    }

    #[test]
    fn golden_choose_type_and_rolls() {
        let empty = [0.0f64; TYPE_COUNT];
        assert_eq!(
            choose_type(0.0, "987654", &empty, 1.0, None, "type"),
            Some("steady_achiever")
        );
        let mut counts = [0.0f64; TYPE_COUNT];
        counts[type_index("pragmatic_earner").unwrap()] = 5.0;
        assert_eq!(
            choose_type(53.0, "42", &counts, 100.0, None, "type"),
            Some("patient_crafter")
        );
        assert_eq!(
            choose_type(12.0, "77", &empty, 1700.0, None, "type"),
            Some("brawler")
        );
        assert_eq!(choose_type(12.0, "77", &empty, 1700.0, Some("nonexistent"), "type"), None);

        let brawler_traits = roll_traits("brawler", "123", "").unwrap();
        assert_eq!(
            brawler_traits,
            Traits {
                sociability: 0.45,
                commitment: 0.45,
                caution: 0.17,
                ambition: 0.9,
                assertiveness: 0.92,
                empathy: 0.15,
                resilience: 0.55,
            }
        );

        let spec_inc = roll_inclinations("speculator", "456", "").unwrap();
        assert_eq!(
            spec_inc,
            Inclinations {
                pvp: 0.21,
                justice: 0.19,
                speculation: 0.97,
            }
        );
    }

    #[test]
    fn golden_generate_personas() {
        let empty = [0.0f64; TYPE_COUNT];
        let p1 = generate(2000123.0, 0.0, "987654", &empty, 1.0, None).unwrap();
        assert_eq!(p1.character_id, 2000123.0);
        assert_eq!(p1.version, 2);
        assert_eq!(p1.seed, "987654");
        assert_eq!(p1.primary_drive, "progression");
        assert_eq!(p1.archetype, "steady_achiever");
        assert_eq!(
            p1.traits,
            Traits {
                sociability: 0.53,
                commitment: 0.66,
                caution: 0.66,
                ambition: 0.77,
                assertiveness: 0.67,
                empathy: 0.57,
                resilience: 0.68,
            }
        );
        assert_eq!(
            p1.inclinations,
            Inclinations {
                pvp: 0.06,
                justice: 0.01,
                speculation: 0.08,
            }
        );
        assert_eq!(
            p1.text_card,
            "steady achiever focused on character progression. prefers to keep faith with familiar companions; avoids needless danger. calm after setbacks."
        );
        assert_eq!(
            p1.talents,
            Talents {
                offense: 0.86,
                defence: 0.835,
                support: 0.775,
            }
        );
        assert_eq!(p1.understanding, 0.25378025058377535);
        assert_eq!(
            p1.dialogue_voice,
            "Understated and practical; enjoys figuring out builds and making progress. Can grumble about a grind without turning every chat into advice."
        );

        let p2 = generate(500.0, 56.0, "500", &empty, 1.0, None).unwrap();
        assert_eq!(p2.archetype, "patient_crafter");
        assert_eq!(p2.primary_drive, "wealth");
        assert_eq!(p2.talents.offense, 0.6799999999999999);
        assert_eq!(p2.talents.defence, 0.8925);
        assert_eq!(p2.talents.support, 0.7875);
        assert_eq!(p2.understanding, 0.564103098907508);
        assert_eq!(
            p2.text_card,
            "patient crafter focused on building wealth through practical opportunities. is comfortable working alone; avoids needless danger. reserved in conversation, careful not to impose, calm after setbacks."
        );
        assert_eq!(
            p2.dialogue_voice,
            "Patient, quietly opinionated, and proud of the craft. Appreciates regulars and a fair deal; can get annoyed by lowball offers without becoming a shop assistant. Usually terse; silence between messages is fine. Notice how the other player feels without sounding like a counselor."
        );
    }

    #[test]
    fn class_families_and_type_shares_invariants() {
        for win in CLASS_FAMILIES.windows(2) {
            assert!(win[0].0 < win[1].0, "CLASS_FAMILIES must be strictly sorted");
        }
        for drive in PRIMARY_DRIVES {
            let sum: f64 = TYPES
                .iter()
                .filter(|t| t.drive == drive)
                .map(|t| t.share)
                .sum();
            assert!((sum - 1.0 / 3.0).abs() < 0.002);
        }
        assert_eq!(families_of(f64::NAN), &[] as &[&str]);
        assert_eq!(families_of(0.0), &["melee", "tank", "dagger", "archer"]);
        assert!(is_dwarf(53.0));
        assert!(!is_dwarf(0.0));
        assert!(!is_dwarf(f64::NAN));
    }

    #[test]
    fn normalize_preserves_custom_text_card_and_fallback_inclinations() {
        let norm = normalize(
            42.0,
            0.0,
            " 42 ",
            "progression",
            "steady_achiever",
            [-0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 1.5],
            [f64::NAN, f64::NAN, f64::NAN],
            "  An existing personal card.  ",
            100.0,
            200.0,
        )
        .unwrap();
        assert_eq!(norm.persona.version, 2);
        assert_eq!(norm.persona.seed, "42");
        assert_eq!(norm.persona.traits.sociability, 0.0);
        assert_eq!(norm.persona.traits.resilience, 1.0);
        assert_eq!(
            norm.persona.inclinations,
            TYPES[0].inclinations
        );
        assert_eq!(norm.persona.text_card, "An existing personal card.");
        assert_eq!(norm.created_at, 100.0);
        assert_eq!(norm.updated_at, 200.0);

        assert!(normalize(
            0.0,
            2.0,
            "1",
            "progression",
            "steady_achiever",
            [0.5; 7],
            [0.1; 3],
            "",
            0.0,
            0.0,
        )
        .is_none());
        assert!(normalize(
            1.0,
            2.0,
            "1",
            "invalid",
            "steady_achiever",
            [0.5; 7],
            [0.1; 3],
            "",
            0.0,
            0.0,
        )
        .is_none());
        assert!(normalize(
            1.0,
            2.0,
            "1",
            "progression",
            "steady_achiever",
            [0.5, 0.5, f64::NAN, 0.5, 0.5, 0.5, 0.5],
            [0.1; 3],
            "",
            0.0,
            0.0,
        )
        .is_none());
    }

    #[test]
    fn pk_profiles_and_materialize_bots() {
        assert!(encounter_for("starter_wilds").unwrap().anchor.is_none());
        assert!(encounter_for("missing").is_none());
        let p = profile_for("starter_wilds", 0.0, None).unwrap();
        assert_eq!(p.level, 1.0);
        assert!(p.anchor.is_none());

        let bots = materialize_bots(&[], &[0.5, 0.5, 0.5, 0.5]);
        assert_eq!(bots.len(), 7);
        assert_eq!(
            bots.iter()
                .filter(|b| b.spec.encounter_id == "starter_wilds")
                .count(),
            3
        );
        assert_eq!(
            bots.iter()
                .filter(|b| b.spec.encounter_id == "oren_fields")
                .count(),
            2
        );
        for bot in &bots {
            assert_eq!(bot.patch.plan, "pk_hunting");
            assert!(!bot.patch.full_newbie_blessing);
            assert!(bot.patch.visitor);
            let prof = &bot.patch.pk_profile;
            assert!(prof.anchor.is_some());
            assert!(prof.target_min_level <= prof.target_max_level);
        }
        // Check deterministic shuffle with 0.5 draws on 5 FALLBACK_ANCHORS:
        // index=4: floor(0.5*5)=2 -> swap(4,2): [0,1,4,3,2]
        // index=3: floor(0.5*4)=2 -> swap(3,2): [0,1,3,4,2]
        // index=2: floor(0.5*3)=1 -> swap(2,1): [0,3,1,4,2]
        // index=1: floor(0.5*2)=1 -> swap(1,1): [0,3,1,4,2]
        assert_eq!(bots[0].patch.loc_x, FALLBACK_ANCHORS[0].loc_x);
        assert_eq!(bots[1].patch.loc_x, FALLBACK_ANCHORS[3].loc_x);
        assert_eq!(bots[2].patch.loc_x, FALLBACK_ANCHORS[1].loc_x);
    }
}
