//! Pure-safe Rust domain kernel for party chat address resolution,
//! deterministic dialogue routing, and bounded dialogue turn state.
//!
//! Zero external dependencies, zero `napi` dependencies, deterministic across
//! main and worker threads.

use crate::{f64_cmp_asc, js_max};

pub const MIN_PREFIX_LENGTH: usize = 4;
pub const MAX_RECENT_TURNS: usize = 8;
pub const MAX_TURN_TEXT_CHARS: usize = 240;
pub const MAX_TURN_CHANNEL_CHARS: usize = 32;
pub const PARTY_CHANNEL_KIND: i32 = 3;
pub const CLAN_CHANNEL_KIND: i32 = 4;
pub const ACTIVE_RESPONDER_TTL_MS: f64 = 5.0 * 60.0 * 1000.0;
pub const HEARING_RADIUS: f64 = 1500.0;

const VOCATIVE_PREFIXES: &[&str] = &["hey", "hi", "yo", "ok", "okay", "please"];

const GROUP_ADDRESS_WORDS: &[&str] = &[
    "bot",
    "bots",
    "guys",
    "party",
    "team",
    "help",
    "everyone",
    "everybody",
    "anyone",
    "somebody",
    "someone",
    "companions",
    "members",
    "all",
    "each",
];

const CONTINUATION_PREFIXES: &[&str] = &[
    "yes",
    "yeah",
    "yep",
    "sure",
    "no",
    "nope",
    "ok",
    "okay",
    "alright",
    "right",
    "exactly",
    "do it",
    "go ahead",
    "continue",
    "sounds good",
    "got it",
    "thanks",
    "thank you",
    "and then",
    "what about",
    "is it",
    "is that",
    "are they",
    "are those",
    "what weapon",
    "what armor",
    "what item",
    "what skill",
    "what buff",
    "what price",
    "which weapon",
    "which armor",
    "which item",
    "which skill",
    "which buff",
    "which price",
];

const CONTINUATION_BOUNDED_PREFIXES: &[&str] = &["can you", "could you", "would you", "but", "and"];

const ROLE_ALIASES: &[(&str, &[&str])] = &[
    ("tank", &["tank", "frontline", "guard"]),
    ("healer", &["healer", "medic", "healing"]),
    ("buffer", &["buffer", "support"]),
    ("puller", &["puller", "pull"]),
    ("dps", &["dps", "damage", "dd"]),
    ("mage", &["mage", "caster"]),
    ("archer", &["archer", "ranged"]),
    ("dagger", &["dagger", "rogue"]),
];

#[inline]
fn is_ascii_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[inline]
fn strip_prefix_ascii_ci<'a>(haystack: &'a str, needle: &str) -> Option<&'a str> {
    if haystack.len() >= needle.len()
        && haystack.is_char_boundary(needle.len())
        && haystack[..needle.len()].eq_ignore_ascii_case(needle)
    {
        Some(&haystack[needle.len()..])
    } else {
        None
    }
}

#[inline]
fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

/// Formats an `f64` identically to JS `String(n)` for `BotId::as_key()`.
fn js_f64_to_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n.is_infinite() {
        return if n.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        };
    }
    let normalized = if n == 0.0 { 0.0 } else { n };
    normalized.to_string()
}

// ---------------------------------------------------------------------------
// PartyAddressResolver
// ---------------------------------------------------------------------------

struct TextToken {
    value: String,
    end_byte: usize,
}

/// Extracts `[A-Za-z0-9_]+` tokens, lowercased, with UTF-8 safe byte end offsets.
fn text_tokens(source: &str) -> Vec<TextToken> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if is_ascii_word_byte(bytes[i]) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_ascii_word_byte(bytes[i]) {
                i += 1;
            }
            // All bytes in `start..i` are ASCII word bytes, so `start` and `i`
            // are guaranteed UTF-8 char boundaries.
            tokens.push(TextToken {
                value: source[start..i].to_ascii_lowercase(),
                end_byte: i,
            });
        } else {
            i += 1;
        }
    }
    tokens
}

/// Returns normalized name variants (`full`, and `full` without leading `bot_`).
pub fn name_variants(name: &str) -> Vec<String> {
    let full = name.trim().to_lowercase();
    if full.is_empty() {
        return Vec::new();
    }
    let mut variants = Vec::with_capacity(2);
    variants.push(full.clone());
    if let Some(stripped) = full.strip_prefix("bot_") {
        if !stripped.is_empty() && stripped != full {
            variants.push(stripped.to_string());
        }
    }
    variants
}

/// UTF-8 safe Levenshtein <= 1 check (matching JS character-by-character check).
pub fn edit_distance_at_most_one(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    let lc: Vec<char> = left.chars().collect();
    let rc: Vec<char> = right.chars().collect();
    if lc.len().abs_diff(rc.len()) > 1 {
        return false;
    }

    let mut li = 0;
    let mut ri = 0;
    let mut edits = 0usize;
    while li < lc.len() && ri < rc.len() {
        if lc[li] == rc[ri] {
            li += 1;
            ri += 1;
            continue;
        }
        edits += 1;
        if edits > 1 {
            return false;
        }
        if lc.len() > rc.len() {
            li += 1;
        } else if rc.len() > lc.len() {
            ri += 1;
        } else {
            li += 1;
            ri += 1;
        }
    }
    if li < lc.len() || ri < rc.len() {
        edits += 1;
    }
    edits <= 1
}

fn has_exact_variant(tokens: &[TextToken], variant: &str) -> bool {
    let variant_tokens: Vec<&str> = variant.split_whitespace().collect();
    if variant_tokens.is_empty() {
        return false;
    }
    tokens.windows(variant_tokens.len()).any(|window| {
        window
            .iter()
            .zip(variant_tokens.iter())
            .all(|(tok, &expected)| tok.value == expected)
    })
}

fn is_vocative_token(tokens: &[TextToken], index: usize, source: &str) -> bool {
    if index == 0 {
        return true;
    }
    if VOCATIVE_PREFIXES.contains(&tokens[index - 1].value.as_str()) {
        return true;
    }
    let after = &source[tokens[index].end_byte..];
    matches!(after.chars().find(|c| !c.is_whitespace()), Some(',' | '!' | ':'))
}

#[derive(Debug, Clone)]
pub struct AddrCandidate<'a> {
    pub id_key: &'a str,
    pub name: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddrStatus {
    Matched,
    Ambiguous,
    None,
}

impl AddrStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Matched => "matched",
            Self::Ambiguous => "ambiguous",
            Self::None => "none",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddrResolveOutcome {
    pub status: AddrStatus,
    pub candidate_index: Option<usize>,
    pub match_indices: Vec<usize>,
    pub alias: Option<String>,
    pub match_type: Option<&'static str>,
}

struct NormalizedAddrEntry<'a> {
    orig_index: usize,
    id_key: &'a str,
    name: &'a str,
    variants: Vec<String>,
}

pub fn resolve_address(
    source: &str,
    candidates: &[AddrCandidate<'_>],
    min_prefix_length: Option<f64>,
) -> AddrResolveOutcome {
    let tokens = text_tokens(source);
    let normalized: Vec<NormalizedAddrEntry<'_>> = candidates
        .iter()
        .enumerate()
        .filter_map(|(orig_index, cand)| {
            let variants = name_variants(cand.name);
            if variants.is_empty() {
                None
            } else {
                Some(NormalizedAddrEntry {
                    orig_index,
                    id_key: cand.id_key,
                    name: cand.name,
                    variants,
                })
            }
        })
        .collect();

    let exact_matches: Vec<&NormalizedAddrEntry<'_>> = normalized
        .iter()
        .filter(|entry| entry.variants.iter().any(|v| has_exact_variant(&tokens, v)))
        .collect();
    if exact_matches.len() == 1 {
        let hit = exact_matches[0];
        return AddrResolveOutcome {
            status: AddrStatus::Matched,
            candidate_index: Some(hit.orig_index),
            match_indices: vec![hit.orig_index],
            alias: Some(hit.name.to_string()),
            match_type: Some("full_name"),
        };
    }
    if exact_matches.len() > 1 {
        return AddrResolveOutcome {
            status: AddrStatus::Ambiguous,
            candidate_index: None,
            match_indices: exact_matches.iter().map(|e| e.orig_index).collect(),
            alias: None,
            match_type: Some("full_name"),
        };
    }

    let min_prefix_len = js_max(
        MIN_PREFIX_LENGTH as f64,
        min_prefix_length.unwrap_or(MIN_PREFIX_LENGTH as f64),
    );

    let mut prefix_matches: Vec<&NormalizedAddrEntry<'_>> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if (token.value.len() as f64) < min_prefix_len || !is_vocative_token(&tokens, index, source) {
            continue;
        }
        for entry in &normalized {
            let matches_prefix = entry.variants.iter().any(|variant| {
                let variant_token = variant.split_whitespace().next().unwrap_or("");
                variant_token.chars().count() > token.value.len()
                    && variant_token.starts_with(&token.value)
            });
            if matches_prefix && !prefix_matches.iter().any(|m| m.id_key == entry.id_key) {
                prefix_matches.push(entry);
            }
        }
    }
    if prefix_matches.len() == 1 {
        let hit = prefix_matches[0];
        return AddrResolveOutcome {
            status: AddrStatus::Matched,
            candidate_index: Some(hit.orig_index),
            match_indices: vec![hit.orig_index],
            alias: Some(hit.name.to_string()),
            match_type: Some("unique_prefix"),
        };
    }
    if prefix_matches.len() > 1 {
        return AddrResolveOutcome {
            status: AddrStatus::Ambiguous,
            candidate_index: None,
            match_indices: prefix_matches.iter().map(|e| e.orig_index).collect(),
            alias: None,
            match_type: Some("ambiguous_prefix"),
        };
    }

    let mut fuzzy_matches: Vec<&NormalizedAddrEntry<'_>> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if (token.value.len() as f64) < min_prefix_len || !is_vocative_token(&tokens, index, source) {
            continue;
        }
        for entry in &normalized {
            let matches_fuzzy = entry.variants.iter().any(|variant| {
                let variant_token = variant.split_whitespace().next().unwrap_or("");
                edit_distance_at_most_one(&token.value, variant_token)
            });
            if matches_fuzzy && !fuzzy_matches.iter().any(|m| m.id_key == entry.id_key) {
                fuzzy_matches.push(entry);
            }
        }
    }
    if fuzzy_matches.len() == 1 {
        let hit = fuzzy_matches[0];
        return AddrResolveOutcome {
            status: AddrStatus::Matched,
            candidate_index: Some(hit.orig_index),
            match_indices: vec![hit.orig_index],
            alias: Some(hit.name.to_string()),
            match_type: Some("fuzzy_name"),
        };
    }
    if fuzzy_matches.len() > 1 {
        return AddrResolveOutcome {
            status: AddrStatus::Ambiguous,
            candidate_index: None,
            match_indices: fuzzy_matches.iter().map(|e| e.orig_index).collect(),
            alias: None,
            match_type: Some("ambiguous_fuzzy_name"),
        };
    }

    AddrResolveOutcome {
        status: AddrStatus::None,
        candidate_index: None,
        match_indices: Vec::new(),
        alias: None,
        match_type: None,
    }
}

// ---------------------------------------------------------------------------
// PartyDialogueRouter
// ---------------------------------------------------------------------------

pub fn is_group_address(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if is_ascii_word_byte(bytes[i]) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_ascii_word_byte(bytes[i]) {
                i += 1;
            }
            let word = &text[start..i];
            if GROUP_ADDRESS_WORDS
                .iter()
                .any(|&kw| word.eq_ignore_ascii_case(kw))
            {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}

pub fn is_continuation_message(text: &str) -> bool {
    let value = text.trim().to_lowercase();
    if CONTINUATION_PREFIXES
        .iter()
        .any(|&prefix| value.starts_with(prefix))
    {
        return true;
    }
    CONTINUATION_BOUNDED_PREFIXES.iter().any(|&prefix| {
        if !value.starts_with(prefix) {
            return false;
        }
        value
            .as_bytes()
            .get(prefix.len())
            .is_none_or(|&b| !is_ascii_word_byte(b))
    })
}

fn role_alias_at_start(value: &str, alias: &str) -> bool {
    if let Some(rest) = strip_prefix_ascii_ci(value, alias) {
        if rest.as_bytes().first().is_none_or(|&b| !is_ascii_word_byte(b)) {
            return true;
        }
    }
    for &prefix in VOCATIVE_PREFIXES {
        if let Some(after_prefix) = strip_prefix_ascii_ci(value, prefix) {
            let trimmed = after_prefix.trim_start();
            if trimmed.len() < after_prefix.len() {
                if let Some(rest) = strip_prefix_ascii_ci(trimmed, alias) {
                    if rest.as_bytes().first().is_none_or(|&b| !is_ascii_word_byte(b)) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn matches_delimited_at(slice: &str, alias: &str) -> bool {
    let Some(rest) = strip_prefix_ascii_ci(slice, alias) else {
        return false;
    };
    let after_ws = rest.trim_start();
    matches!(after_ws.as_bytes().first(), Some(b',' | b'!' | b':'))
}

fn role_alias_delimited(value: &str, alias: &str) -> bool {
    if matches_delimited_at(value, alias) {
        return true;
    }
    for (idx, ch) in value.char_indices() {
        if matches!(ch, ',' | '!' | ':') {
            let after_ws = value[idx + 1..].trim_start();
            if matches_delimited_at(after_ws, alias) {
                return true;
            }
        }
    }
    false
}

fn role_alias_is_addressed(text: &str, alias: &str) -> bool {
    let value = text.trim();
    if value.is_empty() || alias.is_empty() {
        return false;
    }
    role_alias_at_start(value, alias) || role_alias_delimited(value, alias)
}

#[derive(Debug, Clone)]
pub struct RoleCandidate<'a> {
    pub role: &'a str,
    pub puller: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleAddressOutcome {
    pub status: &'static str,
    pub role: Option<&'static str>,
    pub match_indices: Vec<usize>,
}

pub fn role_address_matches(text: &str, candidates: &[RoleCandidate<'_>]) -> RoleAddressOutcome {
    let requested_roles: Vec<&'static str> = ROLE_ALIASES
        .iter()
        .filter(|(_, aliases)| aliases.iter().any(|&a| role_alias_is_addressed(text, a)))
        .map(|&(role, _)| role)
        .collect();

    if requested_roles.len() != 1 {
        return RoleAddressOutcome {
            status: if requested_roles.len() > 1 {
                "ambiguous"
            } else {
                "none"
            },
            role: None,
            match_indices: Vec::new(),
        };
    }

    let requested = requested_roles[0];
    let match_indices: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter_map(|(idx, cand)| {
            let matched = if requested == "puller" {
                cand.puller
            } else {
                cand.role == requested
            };
            if matched {
                Some(idx)
            } else {
                None
            }
        })
        .collect();

    let status = if match_indices.len() == 1 {
        "matched"
    } else if match_indices.len() > 1 {
        "ambiguous"
    } else {
        "none"
    };

    RoleAddressOutcome {
        status,
        role: Some(requested),
        match_indices,
    }
}

#[inline]
pub fn distance_3d(has_player: bool, ax: f64, ay: f64, az: f64, px: f64, py: f64, pz: f64) -> f64 {
    if !has_player {
        return f64::INFINITY;
    }
    let dx = ax - px;
    let dy = ay - py;
    let dz = az - pz;
    ((dx * dx) + (dy * dy) + (dz * dz)).sqrt()
}

pub struct RawCandidateEvalIn {
    pub ax: f64,
    pub ay: f64,
    pub az: f64,
    pub companion: bool,
    pub role_lower: String,
    pub party_puller_flag: bool,
    pub id_num: f64,
}

pub struct EvalCandidateOut {
    pub orig_index: usize,
    pub distance: f64,
    pub role: String,
    pub puller: bool,
}

pub fn eval_candidates(
    has_player: bool,
    px: f64,
    py: f64,
    pz: f64,
    party_channel: bool,
    hearing_radius: f64,
    configured_puller_id: f64,
    raw: &[RawCandidateEvalIn],
) -> Vec<EvalCandidateOut> {
    let mut out = Vec::with_capacity(raw.len());
    for (idx, item) in raw.iter().enumerate() {
        let distance = distance_3d(has_player, item.ax, item.ay, item.az, px, py, pz);
        let eligible = if party_channel {
            item.companion
        } else {
            distance <= hearing_radius
        };
        if !eligible {
            continue;
        }
        let puller = item.party_puller_flag
            || item.role_lower == "puller"
            || item.id_num == configured_puller_id;
        out.push(EvalCandidateOut {
            orig_index: idx,
            distance,
            role: item.role_lower.clone(),
            puller,
        });
    }
    out
}

pub struct RouteCandidate {
    pub addr_id_key: String,
    pub id_str: String,
    pub id_num: f64,
    pub name: String,
    pub role: String,
    pub puller: bool,
    pub companion: bool,
    pub selected: bool,
    pub pending_interaction: bool,
    pub has_party_membership: bool,
    pub distance: f64,
}

pub struct SelectRouteInput<'a> {
    pub text: &'a str,
    pub kind: f64,
    pub now: f64,
    pub allow_spokesperson_fallback: bool,
    pub is_join_request: bool,
    pub spokesperson_id: Option<&'a str>,
    pub in_flight_bot_id: Option<&'a str>,
    pub previous_id: Option<&'a str>,
    pub previous_at: f64,
    pub candidates: &'a [RouteCandidate],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectRouteOutcome {
    pub candidate_index: Option<usize>,
    pub status: &'static str,
    pub reason: String,
    pub match_type: Option<&'static str>,
    pub match_indices: Option<Vec<usize>>,
}

fn find_candidate_by_id(candidates: &[RouteCandidate], target_id: Option<&str>) -> Option<usize> {
    let needle = target_id.filter(|s| !s.is_empty())?;
    candidates.iter().position(|c| c.id_str == needle)
}

pub fn select_route(input: &SelectRouteInput<'_>) -> SelectRouteOutcome {
    let clan_channel = input.kind == CLAN_CHANNEL_KIND as f64;
    let party_channel = input.kind == PARTY_CHANNEL_KIND as f64 || clan_channel;
    let candidates = input.candidates;

    let addr_candidates: Vec<AddrCandidate<'_>> = candidates
        .iter()
        .map(|c| AddrCandidate {
            id_key: &c.addr_id_key,
            name: &c.name,
        })
        .collect();
    let explicit = resolve_address(input.text, &addr_candidates, None);

    match explicit.status {
        AddrStatus::Matched => {
            let mt = explicit.match_type.unwrap_or("full_name");
            return SelectRouteOutcome {
                candidate_index: explicit.candidate_index,
                status: "matched",
                reason: format!("explicit_{mt}"),
                match_type: explicit.match_type,
                match_indices: None,
            };
        }
        AddrStatus::Ambiguous => {
            if party_channel && input.allow_spokesperson_fallback {
                let fallback = find_candidate_by_id(candidates, input.spokesperson_id)
                    .or_else(|| candidates.iter().position(|c| clan_channel || c.companion));
                if let Some(idx) = fallback {
                    return SelectRouteOutcome {
                        candidate_index: Some(idx),
                        status: "matched",
                        reason: "party_spokesperson_ambiguous".to_string(),
                        match_type: explicit.match_type,
                        match_indices: Some(explicit.match_indices),
                    };
                }
            }
            return SelectRouteOutcome {
                candidate_index: None,
                status: "ambiguous",
                reason: "explicit_ambiguous".to_string(),
                match_type: explicit.match_type,
                match_indices: Some(explicit.match_indices),
            };
        }
        AddrStatus::None => {}
    }

    let role_candidates: Vec<RoleCandidate<'_>> = candidates
        .iter()
        .map(|c| RoleCandidate {
            role: &c.role,
            puller: c.puller,
        })
        .collect();
    let role_owner = role_address_matches(input.text, &role_candidates);
    if role_owner.status == "matched" {
        let role_name = role_owner.role.unwrap_or("");
        return SelectRouteOutcome {
            candidate_index: Some(role_owner.match_indices[0]),
            status: "matched",
            reason: format!("role_{role_name}"),
            match_type: Some("role"),
            match_indices: None,
        };
    }
    if role_owner.status == "ambiguous" {
        return SelectRouteOutcome {
            candidate_index: None,
            status: "ambiguous",
            reason: "role_ambiguous".to_string(),
            match_type: Some("role"),
            match_indices: Some(role_owner.match_indices),
        };
    }

    if input.is_join_request {
        let mut party_indices: Vec<usize> = candidates
            .iter()
            .enumerate()
            .filter_map(|(idx, c)| if c.has_party_membership { Some(idx) } else { None })
            .collect();
        party_indices.sort_by(|&l, &r| {
            f64_cmp_asc(candidates[l].distance, candidates[r].distance)
                .then_with(|| f64_cmp_asc(candidates[l].id_num, candidates[r].id_num))
                .then_with(|| l.cmp(&r))
        });
        let chosen = party_indices
            .iter()
            .copied()
            .find(|&idx| candidates[idx].selected)
            .or_else(|| party_indices.first().copied());
        if let Some(idx) = chosen {
            return SelectRouteOutcome {
                candidate_index: Some(idx),
                status: "matched",
                reason: if candidates[idx].selected {
                    "selected_party_member"
                } else {
                    "nearby_party_member"
                }
                .to_string(),
                match_type: Some("party_join"),
                match_indices: None,
            };
        }
    }

    if let Some(idx) = candidates.iter().position(|c| c.pending_interaction) {
        return SelectRouteOutcome {
            candidate_index: Some(idx),
            status: "matched",
            reason: "pending_interaction".to_string(),
            match_type: None,
            match_indices: None,
        };
    }

    if let Some(idx) = find_candidate_by_id(candidates, input.in_flight_bot_id) {
        return SelectRouteOutcome {
            candidate_index: Some(idx),
            status: "matched",
            reason: "in_flight".to_string(),
            match_type: None,
            match_indices: None,
        };
    }

    let active_age = if input.previous_at.is_finite() {
        input.now - input.previous_at
    } else {
        f64::INFINITY
    };
    if is_continuation_message(input.text)
        && active_age >= 0.0
        && active_age <= ACTIVE_RESPONDER_TTL_MS
    {
        if let Some(idx) = find_candidate_by_id(candidates, input.previous_id) {
            return SelectRouteOutcome {
                candidate_index: Some(idx),
                status: "matched",
                reason: "active_responder".to_string(),
                match_type: None,
                match_indices: None,
            };
        }
    }

    if let Some(idx) = candidates.iter().position(|c| c.selected) {
        return SelectRouteOutcome {
            candidate_index: Some(idx),
            status: "matched",
            reason: "selected".to_string(),
            match_type: None,
            match_indices: None,
        };
    }

    let spokesperson = find_candidate_by_id(candidates, input.spokesperson_id)
        .or_else(|| candidates.iter().position(|c| clan_channel || c.companion));
    if party_channel && input.allow_spokesperson_fallback {
        if let Some(idx) = spokesperson {
            return SelectRouteOutcome {
                candidate_index: Some(idx),
                status: "matched",
                reason: "party_spokesperson".to_string(),
                match_type: None,
                match_indices: None,
            };
        }
    }

    if party_channel && !input.allow_spokesperson_fallback {
        return SelectRouteOutcome {
            candidate_index: None,
            status: "needs_router",
            reason: "party_ambiguous".to_string(),
            match_type: None,
            match_indices: None,
        };
    }

    if is_group_address(input.text) && !candidates.is_empty() {
        return SelectRouteOutcome {
            candidate_index: Some(0),
            status: "matched",
            reason: "group_spokesperson".to_string(),
            match_type: None,
            match_indices: None,
        };
    }

    SelectRouteOutcome {
        candidate_index: None,
        status: "none",
        reason: "unresolved".to_string(),
        match_type: None,
        match_indices: None,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RouteMetrics {
    pub messages: f64,
    pub deterministic_routes: f64,
    pub router_invocations: f64,
    pub router_bot_routes: f64,
    pub clarified: f64,
    pub unresolved: f64,
    pub dispatches: f64,
    pub multi_dispatch_violations: f64,
}

pub fn record_metric(
    mut current: RouteMetrics,
    source: &str,
    dispatch_count: f64,
    has_candidate: bool,
    route: &str,
    status: &str,
    reason: &str,
) -> RouteMetrics {
    let dc = js_max(0.0, dispatch_count);
    if source == "deterministic" {
        current.messages += 1.0;
        if has_candidate {
            current.deterministic_routes += 1.0;
        }
    }
    if source == "llm_router" {
        current.router_invocations += 1.0;
        if route == "bot" && has_candidate {
            current.router_bot_routes += 1.0;
        }
    }
    if route == "clarify" || reason == "explicit_ambiguous" || reason == "role_ambiguous" {
        current.clarified += 1.0;
    }
    if status == "none" || reason == "unresolved" || route == "none" {
        current.unresolved += 1.0;
    }
    current.dispatches += dc;
    if dc > 1.0 {
        current.multi_dispatch_violations += 1.0;
    }
    current
}

// ---------------------------------------------------------------------------
// PartyDialogueState
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum BotId {
    Num(f64),
    Str(String),
}

impl BotId {
    pub fn as_key(&self) -> String {
        match self {
            Self::Num(n) => js_f64_to_string(*n),
            Self::Str(s) => s.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DialogueTurn {
    pub role: Option<String>,
    pub bot_id: Option<BotId>,
    pub text: String,
    pub channel: Option<String>,
    pub at: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DialogueState {
    pub version: Option<f64>,
    pub active_bot_id: Option<BotId>,
    pub active_since: Option<f64>,
    pub in_flight_bot_id: Option<BotId>,
    pub in_flight_since: Option<f64>,
    pub last_explicit_bot_id: Option<BotId>,
    pub last_explicit_at: Option<f64>,
    pub last_delivered_bot_id: Option<BotId>,
    pub last_delivered_at: Option<f64>,
    pub last_delivered_turn_id: Option<String>,
    pub spokesperson_id: Option<BotId>,
    pub router_in_flight_at: Option<f64>,
    pub recent_turns: Vec<DialogueTurn>,
}

impl Default for DialogueState {
    fn default() -> Self {
        Self::new()
    }
}

impl DialogueState {
    pub fn new() -> Self {
        Self {
            version: Some(1.0),
            active_bot_id: None,
            active_since: Some(0.0),
            in_flight_bot_id: None,
            in_flight_since: Some(0.0),
            last_explicit_bot_id: None,
            last_explicit_at: Some(0.0),
            last_delivered_bot_id: None,
            last_delivered_at: Some(0.0),
            last_delivered_turn_id: None,
            spokesperson_id: None,
            router_in_flight_at: Some(0.0),
            recent_turns: Vec::new(),
        }
    }
}

pub fn compact_turn(
    role: &str,
    bot_id: Option<BotId>,
    text: &str,
    channel: &str,
    at: f64,
) -> Option<DialogueTurn> {
    let collapsed = text.split_whitespace().collect::<Vec<&str>>().join(" ");
    let clean_text = truncate_chars(&collapsed, MAX_TURN_TEXT_CHARS);
    if clean_text.is_empty() {
        return None;
    }
    let clean_channel = truncate_chars(
        if channel.is_empty() {
            "party_chat"
        } else {
            channel
        },
        MAX_TURN_CHANNEL_CHARS,
    );
    Some(DialogueTurn {
        role: Some(if role == "bot" {
            "bot".to_string()
        } else {
            "player".to_string()
        }),
        bot_id,
        text: clean_text,
        channel: Some(clean_channel),
        at: Some(at),
    })
}

fn push_turn(
    state: &mut DialogueState,
    role: &str,
    bot_id: Option<BotId>,
    text: &str,
    channel: &str,
    at: f64,
) {
    let Some(compact) = compact_turn(role, bot_id, text, channel, at) else {
        return;
    };
    state.recent_turns.push(compact);
    if state.recent_turns.len() > MAX_RECENT_TURNS {
        let drop_count = state.recent_turns.len() - MAX_RECENT_TURNS;
        state.recent_turns.drain(0..drop_count);
    }
}

pub fn begin_request(
    state: &mut DialogueState,
    bot_id: Option<BotId>,
    reason: &str,
    text: &str,
    channel: &str,
    spokesperson_id: Option<BotId>,
    at: f64,
) -> Option<BotId> {
    let bid = bot_id?;
    state.in_flight_bot_id = Some(bid.clone());
    state.in_flight_since = Some(at);
    if let Some(sp) = spokesperson_id {
        state.spokesperson_id = Some(sp);
    }
    if reason.starts_with("explicit_") {
        state.last_explicit_bot_id = Some(bid.clone());
        state.last_explicit_at = Some(at);
    }
    push_turn(state, "player", Some(bid.clone()), text, channel, at);
    Some(bid)
}

pub fn clear_in_flight(state: &mut DialogueState, bot_id: Option<&BotId>) {
    let should_clear = match (bot_id, &state.in_flight_bot_id) {
        (None, _) => true,
        (Some(bid), Some(curr)) => bid.as_key() == curr.as_key(),
        (Some(_), None) => false,
    };
    if should_clear {
        state.in_flight_bot_id = None;
        state.in_flight_since = Some(0.0);
    }
}

pub fn begin_router(state: &mut DialogueState, at: f64) -> bool {
    if let Some(curr) = state.router_in_flight_at {
        if curr != 0.0 && !curr.is_nan() {
            return false;
        }
    }
    state.router_in_flight_at = Some(at);
    true
}

pub fn clear_router(state: &mut DialogueState) {
    state.router_in_flight_at = Some(0.0);
}

pub fn record_delivered_reply(
    state: &mut DialogueState,
    bot_id: Option<BotId>,
    text: &str,
    turn_id: Option<&str>,
    channel: &str,
    at: f64,
) -> Option<BotId> {
    let bid = bot_id?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let delivery_key = format!("{}:{}:{}", bid.as_key(), turn_id.unwrap_or(""), trimmed);
    if state.last_delivered_turn_id.as_deref() == Some(delivery_key.as_str()) {
        return None;
    }
    let should_clear_inflight = match &state.in_flight_bot_id {
        None => true,
        Some(curr) => curr.as_key() == bid.as_key(),
    };
    if should_clear_inflight {
        state.in_flight_bot_id = None;
        state.in_flight_since = Some(0.0);
    }
    state.active_bot_id = Some(bid.clone());
    state.active_since = Some(at);
    state.last_delivered_bot_id = Some(bid.clone());
    state.last_delivered_at = Some(at);
    state.last_delivered_turn_id = Some(delivery_key);
    push_turn(state, "bot", Some(bid.clone()), text, channel, at);
    Some(bid)
}

pub fn snapshot_state(state: &DialogueState) -> DialogueState {
    let mut cloned = state.clone();
    cloned.last_delivered_turn_id = None;
    cloned
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn cand<'a>(id_key: &'a str, name: &'a str) -> AddrCandidate<'a> {
        AddrCandidate { id_key, name }
    }

    #[test]
    fn address_resolver_parity_cases() {
        let nice = cand("1", "NiceBot");
        let nico = cand("2", "Nicolas");
        let res = resolve_address("NiceBot, start pulling.", &[nice.clone(), nico.clone()], None);
        assert_eq!(res.status, AddrStatus::Matched);
        assert_eq!(res.candidate_index, Some(0));
        assert_eq!(res.match_type, Some("full_name"));

        let res = resolve_address("Nice, now you are on pull.", &[nice.clone(), nico.clone()], None);
        assert_eq!(res.status, AddrStatus::Matched);
        assert_eq!(res.candidate_index, Some(0));
        assert_eq!(res.match_type, Some("unique_prefix"));

        let res = resolve_address("hey Nico, hold here.", &[nice.clone(), nico.clone()], None);
        assert_eq!(res.status, AddrStatus::Matched);
        assert_eq!(res.candidate_index, Some(1));

        let res = resolve_address("Nic, hold here.", &[nice.clone(), nico.clone()], None);
        assert_eq!(res.status, AddrStatus::None);

        let nimbus = cand("3", "Nimbus");
        let res = resolve_address("Nice, check the spot.", &[nice.clone(), nimbus], None);
        assert_eq!(res.status, AddrStatus::Matched);
        assert_eq!(res.candidate_index, Some(0));

        let arina = cand("4", "Arina");
        let arinor = cand("5", "Arinor");
        let res = resolve_address("Arin, regroup.", &[arina, arinor], None);
        assert_eq!(res.status, AddrStatus::Ambiguous);
        assert_eq!(res.match_indices, vec![0, 1]);

        let res = resolve_address("the weather is nice today", &[nice.clone()], None);
        assert_eq!(res.status, AddrStatus::None);

        let caelan = cand("6", "Caelan");
        let res = resolve_address("Caelar, open trade.", &[caelan, nice.clone()], None);
        assert_eq!(res.status, AddrStatus::Matched);
        assert_eq!(res.candidate_index, Some(0));
        assert_eq!(res.match_type, Some("fuzzy_name"));

        let emrys = cand("7", "Emrys");
        let res = resolve_address("Emris stop pull and come here", &[emrys, nice], None);
        assert_eq!(res.candidate_index, Some(0));
    }

    #[test]
    fn address_resolver_cyrillic_and_utf8_safety() {
        let nice = cand("1", "NiceBot");
        let mira = cand("2", "Mira");
        // Cyrillic text around ASCII bot name must not panic on byte offsets
        let res = resolve_address("Привет, NiceBot! Помоги пожалуйста.", &[nice.clone(), mira.clone()], None);
        assert_eq!(res.status, AddrStatus::Matched);
        assert_eq!(res.candidate_index, Some(0));
        assert_eq!(res.match_type, Some("full_name"));

        // Non-breaking space + Cyrillic around vocative prefix
        let res = resolve_address("Nice\u{00A0}, помогите", &[nice, mira], None);
        assert_eq!(res.status, AddrStatus::Matched);
        assert_eq!(res.candidate_index, Some(0));
        assert_eq!(res.match_type, Some("unique_prefix"));

        // Unicode edit distance safety
        assert!(edit_distance_at_most_one("Николас", "Николай"));
        assert!(edit_distance_at_most_one("Нико", "Ника"));
        assert!(!edit_distance_at_most_one("Привет", "Пока"));
        assert_eq!(name_variants("  bot_Арина  "), vec!["bot_арина", "арина"]);
    }

    #[test]
    fn continuation_and_group_and_role_matching() {
        assert!(is_continuation_message("  Yes, continue. "));
        assert!(is_continuation_message("is it better?"));
        assert!(is_continuation_message("Can you heal?"));
        assert!(is_continuation_message("and what next"));
        assert!(!is_continuation_message("andromeda"));
        assert!(!is_continuation_message("what should we do at the next room?"));
    }

    #[test]
    fn continuation_cyrillic_negative() {
        assert!(!is_continuation_message("привет"));
        assert!(is_continuation_message("and привет"));
        assert!(!is_continuation_message("can your bot pull?"));
        assert!(is_group_address("помогите, guys!"));
        assert!(is_group_address("hey bots"));
        assert!(!is_group_address("bot1 come"));
    }

    #[test]
    fn role_address_cyrillic_and_ambiguity() {
        let cands = vec![
            RoleCandidate { role: "dps", puller: false },
            RoleCandidate { role: "healer", puller: false },
        ];
        let hit = role_address_matches("healer, keep us alive.", &cands);
        assert_eq!(hit.status, "matched");
        assert_eq!(hit.role, Some("healer"));
        assert_eq!(hit.match_indices, vec![1]);

        let miss = role_address_matches("we may need a healer, later in the dungeon", &cands);
        assert_eq!(miss.status, "none");
        assert_eq!(miss.role, None);

        let cyr = role_address_matches("слушай, healer: похиль!", &cands);
        assert_eq!(cyr.status, "matched");
        assert_eq!(cyr.role, Some("healer"));

        let ambig_roles = role_address_matches("tank, healer: go", &cands);
        assert_eq!(ambig_roles.status, "ambiguous");
        assert_eq!(ambig_roles.role, None);
    }

    fn route_cand(id: i32, name: &str, role: &str, distance: f64, has_party: bool, selected: bool) -> RouteCandidate {
        RouteCandidate {
            addr_id_key: format!("n:{id}"),
            id_str: id.to_string(),
            id_num: id as f64,
            name: name.to_string(),
            role: role.to_string(),
            puller: role == "puller",
            companion: true,
            selected,
            pending_interaction: false,
            has_party_membership: has_party,
            distance,
        }
    }

    #[test]
    fn select_route_join_and_nan_distance_safety() {
        let cands = vec![
            route_cand(1, "SoloBot", "dps", 50.0, false, false),
            route_cand(2, "PartyA", "dps", f64::NAN, true, false),
            route_cand(3, "PartyB", "healer", 100.0, true, false),
            route_cand(4, "PartyC", "tank", f64::INFINITY, true, false),
        ];
        let res = select_route(&SelectRouteInput {
            text: "hey guys can I join the party?",
            kind: 0.0,
            now: 1000.0,
            allow_spokesperson_fallback: true,
            is_join_request: true,
            spokesperson_id: None,
            in_flight_bot_id: None,
            previous_id: None,
            previous_at: f64::NAN,
            candidates: &cands,
        });
        assert_eq!(res.status, "matched");
        assert_eq!(res.reason, "nearby_party_member");
        assert_eq!(res.candidate_index, Some(2));
    }

    #[test]
    fn dialogue_state_transitions_and_utf8_truncation() {
        let mut st = DialogueState::new();
        let nice = Some(BotId::Num(1.0));
        let healer = Some(BotId::Num(2.0));

        assert_eq!(
            begin_request(&mut st, nice.clone(), "explicit_unique_prefix", "Nice, pull now.", "party_chat", None, 1000.0),
            nice
        );
        assert_eq!(st.in_flight_bot_id, nice);
        assert_eq!(st.active_bot_id, None);
        assert_eq!(st.recent_turns.len(), 1);

        begin_request(&mut st, healer.clone(), "active_responder", "yes", "party_chat", None, 1100.0);
        assert_eq!(st.in_flight_bot_id, healer);

        // Older bot reply must not clear newer in-flight owner
        assert_eq!(
            record_delivered_reply(&mut st, nice.clone(), "I am on pull.", Some("turn-1"), "party_chat", 1150.0),
            nice
        );
        assert_eq!(st.in_flight_bot_id, healer);

        clear_in_flight(&mut st, healer.as_ref());
        assert_eq!(st.in_flight_bot_id, None);

        // Idempotent duplicate delivery
        assert_eq!(
            record_delivered_reply(&mut st, nice.clone(), "I am on pull.", Some("turn-1"), "party_chat", 1300.0),
            None
        );
        assert_eq!(st.recent_turns.len(), 3);

        // Long Cyrillic text truncation must stay UTF-8 valid and <= 240 chars
        let long_cyrillic = "Привет ".repeat(60);
        for i in 0..20 {
            begin_request(&mut st, nice.clone(), "active_responder", &long_cyrillic, "party_chat", None, 2000.0 + i as f64);
        }
        assert!(st.recent_turns.len() <= MAX_RECENT_TURNS);
        assert_eq!(st.recent_turns.last().unwrap().text.chars().count(), MAX_TURN_TEXT_CHARS);

        assert!(begin_router(&mut st, 3000.0));
        assert!(!begin_router(&mut st, 3001.0));
        clear_router(&mut st);
        assert!(begin_router(&mut st, 3002.0));

        let snap = snapshot_state(&st);
        assert_eq!(snap.last_delivered_turn_id, None);
    }

    #[test]
    fn dialogue_state_preserves_arbitrary_f64_version() {
        let mut st = DialogueState::new();
        st.version = Some(-1.5);
        clear_router(&mut st);
        assert_eq!(st.version, Some(-1.5));
        st.version = Some(f64::NAN);
        let snap = snapshot_state(&st);
        assert!(snap.version.unwrap().is_nan());
    }

    #[test]
    fn metrics_counter_rules() {
        let mut m = RouteMetrics::default();
        m = record_metric(m, "deterministic", 0.0, false, "", "needs_router", "party_ambiguous");
        m = record_metric(m, "llm_router", 1.0, true, "bot", "", "router_chose");
        m = record_metric(m, "deterministic", 2.0, false, "clarify", "ambiguous", "explicit_ambiguous");
        assert_eq!(m.messages, 2.0);
        assert_eq!(m.deterministic_routes, 0.0);
        assert_eq!(m.router_invocations, 1.0);
        assert_eq!(m.router_bot_routes, 1.0);
        assert_eq!(m.clarified, 1.0);
        assert_eq!(m.dispatches, 3.0);
        assert_eq!(m.multi_dispatch_violations, 1.0);
    }
}
