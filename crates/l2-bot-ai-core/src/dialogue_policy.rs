//! Pure-safe, zero-dependency policy kernels for bot dialogue, chat, voice,
//! chatter budgets, learning curves, party routing, and cooperative dispatch.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};

pub const DEFAULT_LINE_LIMIT: usize = 120;
pub const DEFAULT_MAX_LINES: usize = 3;

pub const AREA_INTERVAL_MS: f64 = 45_000.0;
pub const SPEAKER_INTERVAL_MS: f64 = 120_000.0;
pub const TOPIC_INTERVAL_MS: f64 = 300_000.0;
pub const AUDIBLE_DISTANCE: f64 = 2_000.0;
pub const MAX_CHATTER_HISTORY: usize = 256;

pub const FEEDBACK_RETRY_MS: f64 = 2_000.0;
pub const FEEDBACK_LIMIT: usize = 8;

pub const PARTY_CHAT_RESULT_TIMEOUT_MS: f64 = 35_000.0;
pub const PARTY_CHAT_EVENT_HISTORY_MS: f64 = 180_000.0;

pub const TOWN_DEFAULT_DEDUPE_MS: f64 = 30_000.0;
pub const TOWN_MAX_RECENT_LINES: usize = 8;

pub const STAGE_KILL_FRACTION: f64 = 0.25;
pub const FIRST_ECONOMIC_HALF_LIFE: u32 = 3;
pub const INCOME_ERROR_FLOOR: f64 = 0.03;

pub const ROUTER_MAX_TOKENS: u32 = 512;

static TURN_SEQUENCE: AtomicU64 = AtomicU64::new(0);

// ============================================================================
// Shared String, UTF-16 & Pattern Helpers
// ============================================================================

/// Collapses all whitespace runs to single ASCII spaces and trims ends.
pub fn collapse_ws_trim(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for part in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(part);
    }
    out
}

#[inline]
pub fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// Slices `s` to at most `[start..end]` UTF-16 code units without splitting
/// a multi-byte UTF-8 character or surrogate pair.
pub fn utf16_slice(s: &str, start: usize, end: usize) -> &str {
    if start >= end {
        return "";
    }
    let mut byte_start = s.len();
    let mut byte_end = s.len();
    let mut u16_pos = 0usize;
    let mut found_start = false;
    for (idx, ch) in s.char_indices() {
        if !found_start && u16_pos >= start {
            byte_start = idx;
            found_start = true;
        }
        if u16_pos >= end {
            byte_end = idx;
            break;
        }
        u16_pos += ch.len_utf16();
    }
    if !found_start {
        return "";
    }
    &s[byte_start..byte_end]
}

pub fn utf16_slice_from(s: &str, start: usize) -> &str {
    let mut u16_pos = 0usize;
    for (idx, ch) in s.char_indices() {
        if u16_pos >= start {
            return &s[idx..];
        }
        u16_pos += ch.len_utf16();
    }
    ""
}

#[inline]
fn is_ascii_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Tokenizes ASCII `[A-Za-z0-9_]+` words into `(lower_word, byte_start, byte_end)`.
fn ascii_words(lower: &str) -> Vec<(&str, usize, usize)> {
    let bytes = lower.as_bytes();
    let mut words = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if is_ascii_word_byte(bytes[i]) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_ascii_word_byte(bytes[i]) {
                i += 1;
            }
            if let Some(slice) = lower.get(start..i) {
                words.push((slice, start, i));
            }
        } else {
            i += 1;
        }
    }
    words
}

#[inline]
fn only_ws_between(s: &str, from: usize, to: usize) -> bool {
    s.get(from..to)
        .map(|gap| !gap.is_empty() && gap.chars().all(char::is_whitespace))
        .unwrap_or(false)
}

#[inline]
fn opt_apostrophe_between(s: &str, from: usize, to: usize) -> bool {
    matches!(s.get(from..to), Some("" | "'" | "\u{2019}"))
}

/// Matches `/\b(?:scrolls?\s+of\s+escape|soe|healing\s+potions?)\b/i`.
pub fn mentions_routine_supply(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let words = ascii_words(&lower);
    for (idx, (w, _, _)) in words.iter().enumerate() {
        if *w == "soe" {
            return true;
        }
        if (*w == "scroll" || *w == "scrolls")
            && idx + 2 < words.len()
            && words[idx + 1].0 == "of"
            && words[idx + 2].0 == "escape"
            && only_ws_between(&lower, words[idx].2, words[idx + 1].1)
            && only_ws_between(&lower, words[idx + 1].2, words[idx + 2].1)
        {
            return true;
        }
        if *w == "healing"
            && idx + 1 < words.len()
            && (words[idx + 1].0 == "potion" || words[idx + 1].0 == "potions")
            && only_ws_between(&lower, words[idx].2, words[idx + 1].1)
        {
            return true;
        }
    }
    false
}

#[inline]
fn js_num_or_zero(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v
    }
}

// ============================================================================
// 1. BotChatText
// ============================================================================

fn last_index_of_u16(haystack: &str, needle: &str) -> isize {
    haystack
        .rfind(needle)
        .map(|byte_idx| utf16_len(&haystack[..byte_idx]) as isize)
        .unwrap_or(-1)
}

pub fn chat_text_normalize(text: &str) -> String {
    collapse_ws_trim(text)
}

pub fn chat_text_split_line(text: &str, limit: usize) -> (String, String) {
    let limit = limit.max(1);
    if utf16_len(text) <= limit {
        return (text.to_string(), String::new());
    }
    let window = utf16_slice(text, 0, limit + 1);
    let comma = last_index_of_u16(window, ", ").max(last_index_of_u16(window, "; "));
    let sentence = last_index_of_u16(window, ". ")
        .max(last_index_of_u16(window, "! "))
        .max(last_index_of_u16(window, "? "));
    let space = last_index_of_u16(window, " ");
    let punctuation = comma.max(sentence);
    let preferred_minimum = ((limit as f64) * 0.45).floor() as isize;
    let split_at = if punctuation > preferred_minimum {
        punctuation
    } else {
        space
    };

    if split_at > ((limit as f64) * 0.55).floor() as isize {
        let idx = (split_at + 1) as usize;
        return (
            utf16_slice(text, 0, idx).trim().to_string(),
            utf16_slice_from(text, idx).trim().to_string(),
        );
    }

    (
        utf16_slice(text, 0, limit).trim().to_string(),
        utf16_slice_from(text, limit).trim().to_string(),
    )
}

pub fn chat_text_split_for_tell(
    text: &str,
    limit_opt: Option<f64>,
    max_lines_opt: Option<f64>,
) -> Vec<String> {
    let limit = match limit_opt {
        Some(v) if v.is_finite() && v > 0.0 => (v.trunc() as usize).max(1),
        _ => DEFAULT_LINE_LIMIT,
    };
    let max_lines = match max_lines_opt {
        Some(v) if v.is_finite() && v > 0.0 => (v.trunc() as usize).clamp(1, 1024),
        _ => DEFAULT_MAX_LINES,
    };
    let mut lines = Vec::new();
    let mut rest = chat_text_normalize(text);

    while !rest.is_empty() && lines.len() < max_lines {
        let (line, next) = chat_text_split_line(&rest, limit);
        if line.is_empty() {
            break;
        }
        if !next.is_empty() && lines.len() == max_lines - 1 {
            let suffix = "...";
            let shortened = if utf16_len(&line) + suffix.len() > limit {
                utf16_slice(&line, 0, limit.saturating_sub(suffix.len())).trim_end()
            } else {
                line.as_str()
            };
            lines.push(format!("{shortened}{suffix}"));
            return lines;
        }
        lines.push(line);
        rest = next;
    }
    lines
}

// ============================================================================
// 2. BotDialogueStyle
// ============================================================================

const DIALOGUE_STYLE_SENTENCES: &[&str] = &[
    "Respond with a JSON object matching the supplied schema. Put the in-character chat message in the \"reply\" field. Speak as a simulated Lineage 2 player chatting with another player.",
    "Answer the most recent plain user utterance. JSON snapshots and server tool receipts are reference data. Earlier user/assistant speech is the conversation. Keep its subject instead of greeting again or inventing a different referent for a pronoun.",
    "A greeting can be a few casual words or a brief personal reaction.",
    "Use plain text without emoji or Markdown. For a greeting or social check-in, keep it social and leave out location and activity.",
    "Avoid customer-service language such as How may I assist you, scripted offers of help, and a follow-up question at the end of every reply. Do not turn every conversation into a quest or transaction.",
    "Ordinary conversation may include music, movies, other games, everyday life, opinions, jokes, and disagreement. The supplied game snapshot limits claims about game state and actions, not the topics you can discuss. Admit uncertainty when needed.",
    "Let bot.persona.dialogueVoice, traits, motivations, social memory, and recent events shape your tone. Show personality through wording and reactions rather than announcing your archetype or repeating your goal.",
    "Friendly teasing, rivalry, pride, frustration, and occasional mild swearing can fit the exchange. Do not make every competitive player hostile or every wealth-focused player pleasant; relationships and the current message matter. Do not escalate into threats, slurs, or sustained personal abuse.",
    "Keep your stated tastes and opinions consistent with prior speech. Never invent a real-world biography, people, earlier encounters or a human behind a monitor. Game possessions, achievements and completed actions require server facts. If asked whether you are a bot, answer honestly and briefly.",
    "A player can assume a shared past event that you do not remember. Do not confirm its premise without a conversation or journal record. Current inventory cannot prove a past raid, drop or trade. Say you do not remember when evidence is missing.",
    "Copy C4 item, monster, skill and character names exactly as written in server results, without translating them. Preserve exact quantities. Keep JSON keys, action identifiers and tool arguments in the format required by the schema. Add no unsupported factual extras about rates, rewards, people or previous runs.",
    "For ordinary chat choose say, or the available non-mutating reply action. Only request a game-changing tool for an explicit relevant player request; banter or an off-topic discussion is not authorization.",
];

pub fn dialogue_style(speech_language: Option<&str>) -> String {
    let (language, instruction) = match speech_language {
        Some("pt") => (
            "Brazilian Portuguese",
            "Escreva a mensagem de chat sempre em português do Brasil.",
        ),
        Some("fr") => ("French", "Écris toujours le message de chat en français."),
        Some("es") => ("Spanish", "Escribe siempre el mensaje de chat en español."),
        Some("ru") => ("Russian", "Пиши в игровом чате по-русски."),
        _ => ("English", "Write the chat message in English."),
    };
    let body = DIALOGUE_STYLE_SENTENCES.join(" ");
    format!(
        "{body} Write the \"reply\" field in natural {language}, including whispers, even when the player or earlier chat uses another language. {instruction}"
    )
}

// ============================================================================
// 3. BotServiceIdentity
// ============================================================================

#[derive(Debug, Clone, Default)]
pub struct ServiceIdentityEngine {
    configured_lower: HashSet<String>,
}

impl ServiceIdentityEngine {
    pub fn new(names: &[String]) -> Self {
        let configured_lower = names
            .iter()
            .map(|n| n.trim().to_lowercase())
            .filter(|n| !n.is_empty())
            .collect();
        Self { configured_lower }
    }

    pub fn is_configured_merchant(&self, name: &str) -> bool {
        let trimmed = name.trim().to_lowercase();
        !trimmed.is_empty() && self.configured_lower.contains(&trimmed)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn is_static_service(
        &self,
        static_service: bool,
        name: &str,
        has_craft_marker: bool,
        plan: Option<&str>,
        has_cold_market: bool,
        has_cold_craft: bool,
        has_cold_life: bool,
    ) -> bool {
        if static_service || self.is_configured_merchant(name) || has_craft_marker {
            return true;
        }
        plan == Some("merchant") && !has_cold_market && !has_cold_craft && !has_cold_life
    }
}

// ============================================================================
// 4. BotActionFeedback
// ============================================================================

#[derive(Debug, Clone, Copy, Default)]
pub struct FeedbackOutcomeIn {
    pub damage: f64,
    pub heal: f64,
    pub mp_restore: f64,
    pub cp_restore: f64,
    pub cp_damage: f64,
    pub aggro_damage: f64,
    pub aggro_reduction: f64,
    pub sp_reward: f64,
    pub has_effect: bool,
    pub has_self_effect: bool,
    pub has_summon: bool,
    pub resurrected: bool,
    pub pulled: bool,
    pub aggro_removed: bool,
    pub charges: f64,
    pub cancelled_len: u32,
    pub created_items_len: u32,
}

pub fn feedback_is_effective(o: &FeedbackOutcomeIn) -> bool {
    o.damage > 0.0
        || o.heal > 0.0
        || o.mp_restore > 0.0
        || o.cp_restore > 0.0
        || o.cp_damage > 0.0
        || o.aggro_damage > 0.0
        || o.aggro_reduction > 0.0
        || o.sp_reward > 0.0
        || o.has_effect
        || o.has_self_effect
        || o.has_summon
        || o.resurrected
        || o.pulled
        || o.aggro_removed
        || o.charges > 0.0
        || o.cancelled_len > 0
        || o.created_items_len > 0
}

#[derive(Debug, Default)]
pub struct FeedbackEngine {
    actors: HashMap<u32, Vec<(String, f64)>>,
    last_sweep: f64,
}

impl FeedbackEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, actor_token: u32, key: &str, rejected: bool, now: f64) {
        if !now.is_finite() && rejected {
            return;
        }
        if now.is_finite()
            && self.actors.len() > 256
            && (now - self.last_sweep >= 30_000.0 || now < self.last_sweep)
        {
            self.actors.retain(|_, v| {
                v.retain(|(_, until)| *until > now);
                !v.is_empty()
            });
            self.last_sweep = now;
        }
        let entries = self.actors.entry(actor_token).or_default();
        entries.retain(|(_, until)| *until > now);
        entries.retain(|(k, _)| k != key);
        if rejected {
            entries.push((key.to_string(), now + FEEDBACK_RETRY_MS));
            if entries.len() > FEEDBACK_LIMIT {
                entries.remove(0);
            }
        }
        if entries.is_empty() {
            self.actors.remove(&actor_token);
        }
    }

    pub fn has_failures(&self, actor_token: u32) -> bool {
        self.actors
            .get(&actor_token)
            .map(|v| !v.is_empty())
            .unwrap_or(false)
    }

    pub fn blocked(&self, actor_token: u32, key: &str, now: f64) -> bool {
        self.actors
            .get(&actor_token)
            .and_then(|v| v.iter().find(|(k, _)| k == key))
            .map(|(_, until)| *until > now)
            .unwrap_or(false)
    }
}

// ============================================================================
// 5. BotChatterBudget
// ============================================================================

#[derive(Debug, Clone)]
struct BudgetEntry {
    id: String,
    has_point: bool,
    x: f64,
    y: f64,
    key: String,
    at: f64,
    quiet_until: f64,
}

#[derive(Debug, Default)]
pub struct ChatterBudgetEngine {
    recent: VecDeque<BudgetEntry>,
}

impl ChatterBudgetEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn can_send(
        &mut self,
        speaker_id: &str,
        has_point: bool,
        x: f64,
        y: f64,
        key: &str,
        now: f64,
    ) -> bool {
        let valid_point = has_point && x.is_finite() && y.is_finite();
        while let Some(front) = self.recent.front() {
            if now - front.at >= TOPIC_INTERVAL_MS {
                self.recent.pop_front();
            } else {
                break;
            }
        }
        !self.recent.iter().any(|entry| {
            let same_speaker = entry.id == speaker_id;
            let nearby = valid_point
                && entry.has_point
                && (x - entry.x).hypot(y - entry.y) < AUDIBLE_DISTANCE;
            let age = now - entry.at;
            (same_speaker && age < SPEAKER_INTERVAL_MS)
                || (nearby && now < entry.quiet_until)
                || ((same_speaker || nearby)
                    && key != "conversation"
                    && entry.key == key
                    && age < TOPIC_INTERVAL_MS)
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        speaker_id: &str,
        has_point: bool,
        x: f64,
        y: f64,
        key: &str,
        now: f64,
        reply: bool,
    ) {
        let valid_point = has_point && x.is_finite() && y.is_finite();
        let mut quiet_until = now + AREA_INTERVAL_MS;
        if reply && valid_point {
            for entry in &self.recent {
                if entry.has_point && (x - entry.x).hypot(y - entry.y) < AUDIBLE_DISTANCE {
                    quiet_until = quiet_until.max(entry.quiet_until + AREA_INTERVAL_MS);
                }
            }
        }
        self.recent.push_back(BudgetEntry {
            id: speaker_id.to_string(),
            has_point: valid_point,
            x,
            y,
            key: key.to_string(),
            at: now,
            quiet_until,
        });
        if self.recent.len() > MAX_CHATTER_HISTORY {
            self.recent.pop_front();
        }
    }

    pub fn can_reply(&self, speaker_id: &str, now: f64) -> bool {
        !self
            .recent
            .iter()
            .any(|entry| entry.id == speaker_id && now - entry.at < SPEAKER_INTERVAL_MS)
    }

    pub fn record_speaker(&mut self, speaker_id: &str, now: f64) {
        self.recent.push_back(BudgetEntry {
            id: speaker_id.to_string(),
            has_point: false,
            x: 0.0,
            y: 0.0,
            key: "global".to_string(),
            at: now,
            quiet_until: now,
        });
        if self.recent.len() > MAX_CHATTER_HISTORY {
            self.recent.pop_front();
        }
    }

    pub fn reset(&mut self) {
        self.recent.clear();
    }
}

// ============================================================================
// 6. BotDialogueParty
// ============================================================================

fn has_ascii_word_any(words: &[(&str, usize, usize)], targets: &[&str]) -> bool {
    words.iter().any(|(w, _, _)| targets.contains(w))
}

fn has_party_context(value: &str) -> bool {
    let lower = value.to_lowercase();
    let words = ascii_words(&lower);
    if has_ascii_word_any(&words, &["party", "group", "team"]) {
        return true;
    }
    lower.contains("пати") || lower.contains("групп") || lower.contains("команд")
}

fn other_membership(value: &str) -> bool {
    let lower = value.to_lowercase();
    let words = ascii_words(&lower);
    let has_other = has_ascii_word_any(&words, &["clan", "guild", "alliance"])
        || lower.contains("клан")
        || lower.contains("гильди")
        || lower.contains("альян");
    has_other && !has_party_context(value)
}

fn match_seq(
    lower: &str,
    words: &[(&str, usize, usize)],
    start_idx: usize,
    alts: &[&[&str]],
) -> Option<usize> {
    let mut cur = start_idx;
    for group in alts {
        if cur >= words.len() {
            return None;
        }
        if cur > start_idx && !only_ws_between(lower, words[cur - 1].2, words[cur].1) {
            return None;
        }
        if !group.contains(&words[cur].0) {
            return None;
        }
        cur += 1;
    }
    Some(cur)
}

fn skip_ws_articles(
    lower: &str,
    words: &[(&str, usize, usize)],
    mut idx: usize,
    articles: &[&str],
    max_count: usize,
) -> usize {
    for _ in 0..max_count {
        if idx >= words.len() || !articles.contains(&words[idx].0) {
            break;
        }
        if idx > 0 && !only_ws_between(lower, words[idx - 1].2, words[idx].1) {
            // callers verify gap from preceding token when idx > start
        }
        if idx + 1 >= words.len() || !only_ws_between(lower, words[idx].2, words[idx + 1].1) {
            break;
        }
        idx += 1;
    }
    idx
}

fn other_invitation(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let words = ascii_words(&lower);
    const ART: &[&str] = &["my", "your", "our", "the", "this", "a", "an", "new"];
    const ORG: &[&str] = &["clan", "guild", "alliance"];
    const PARTY: &[&str] = &["party", "group", "team"];

    for i in 0..words.len() {
        let w = words[i].0;
        if w == "join" && i + 1 < words.len() && only_ws_between(&lower, words[i].2, words[i + 1].1)
        {
            let j = skip_ws_articles(&lower, &words, i + 1, ART, 3);
            if j < words.len() && ORG.contains(&words[j].0) {
                let followed_by_party = j + 1 < words.len()
                    && PARTY.contains(&words[j + 1].0)
                    && only_ws_between(&lower, words[j].2, words[j + 1].1);
                if !followed_by_party {
                    return true;
                }
            }
        }
        if w == "invite" && i + 1 < words.len() {
            let mut k = i + 1;
            if !only_ws_between(&lower, words[i].2, words[k].1) {
                continue;
            }
            if ["me", "you", "us", "them"].contains(&words[k].0) {
                if k + 1 >= words.len() || !only_ws_between(&lower, words[k].2, words[k + 1].1) {
                    continue;
                }
                k += 1;
            }
            if ["to", "into"].contains(&words[k].0)
                && k + 1 < words.len()
                && only_ws_between(&lower, words[k].2, words[k + 1].1)
            {
                let j = skip_ws_articles(&lower, &words, k + 1, ART, 3);
                if j < words.len() && ORG.contains(&words[j].0) {
                    return true;
                }
            }
        }
        if ORG.contains(&w)
            && i + 1 < words.len()
            && ["invite", "invitation"].contains(&words[i + 1].0)
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
        {
            return true;
        }
    }
    false
}

fn membership_text(text: &str) -> String {
    let mut kept = Vec::new();
    for clause in text.split(['.', '!', '?', ';', ',']) {
        let trimmed = clause.trim();
        if !trimmed.is_empty() && !other_membership(trimmed) {
            kept.push(trimmed);
        }
    }
    kept.join(". ")
}

fn is_clause_boundary_before(s: &str, byte_start: usize) -> bool {
    let prefix = &s[..byte_start];
    let trimmed = prefix.trim_end_matches(char::is_whitespace);
    trimmed.is_empty() || trimmed.ends_with(['.', '!', '?', ';'])
}

fn direct_request_on_cleaned(value: &str) -> bool {
    if other_membership(value) {
        return false;
    }
    let lower = value.to_ascii_lowercase();
    let words = ascii_words(&lower);
    const PARTY: &[&str] = &["party", "group", "team"];

    for i in 0..words.len() {
        let w = words[i].0;
        // (can|could|would|will|may) you (please )?(join (me|us|((my|our|the|this) )?(party|group|team))|(party|group|team)( up)? with (me|us))
        if ["can", "could", "would", "will", "may"].contains(&w)
            && i + 1 < words.len()
            && words[i + 1].0 == "you"
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
        {
            let mut k = i + 2;
            if k < words.len()
                && words[k].0 == "please"
                && only_ws_between(&lower, words[k - 1].2, words[k].1)
            {
                k += 1;
            }
            if k < words.len() && only_ws_between(&lower, words[k - 1].2, words[k].1) {
                if words[k].0 == "join"
                    && k + 1 < words.len()
                    && only_ws_between(&lower, words[k].2, words[k + 1].1)
                {
                    let n = words[k + 1].0;
                    if n == "me" || n == "us" || PARTY.contains(&n) {
                        return true;
                    }
                    if ["my", "our", "the", "this"].contains(&n)
                        && k + 2 < words.len()
                        && PARTY.contains(&words[k + 2].0)
                        && only_ws_between(&lower, words[k + 1].2, words[k + 2].1)
                    {
                        return true;
                    }
                }
                if PARTY.contains(&words[k].0) && k + 1 < words.len() {
                    let mut m = k + 1;
                    if words[m].0 == "up"
                        && only_ws_between(&lower, words[m - 1].2, words[m].1)
                        && m + 1 < words.len()
                    {
                        m += 1;
                    }
                    if words[m].0 == "with"
                        && only_ws_between(&lower, words[m - 1].2, words[m].1)
                        && m + 1 < words.len()
                        && ["me", "us"].contains(&words[m + 1].0)
                        && only_ws_between(&lower, words[m].2, words[m + 1].1)
                    {
                        return true;
                    }
                }
            }
        }

        // (can|could|may) i join (you( guys)?|(your|this) (party|group|team))
        if ["can", "could", "may"].contains(&w)
            && match_seq(&lower, &words, i + 1, &[&["i"], &["join"]]).is_some()
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
        {
            let k = i + 3;
            if k < words.len() && only_ws_between(&lower, words[k - 1].2, words[k].1) {
                if words[k].0 == "you" {
                    return true;
                }
                if ["your", "this"].contains(&words[k].0)
                    && k + 1 < words.len()
                    && PARTY.contains(&words[k + 1].0)
                    && only_ws_between(&lower, words[k].2, words[k + 1].1)
                {
                    return true;
                }
            }
        }

        // (^|[.!?;]\s*)(please )?join (me|us|(my|our) (party|group|team))\b
        if w == "join" {
            let boundary_ok = if is_clause_boundary_before(&lower, words[i].1) {
                true
            } else {
                i > 0
                    && words[i - 1].0 == "please"
                    && only_ws_between(&lower, words[i - 1].2, words[i].1)
                    && is_clause_boundary_before(&lower, words[i - 1].1)
            };
            if boundary_ok && i + 1 < words.len() && only_ws_between(&lower, words[i].2, words[i + 1].1) {
                let n = words[i + 1].0;
                if n == "me" || n == "us" {
                    return true;
                }
                if ["my", "our"].contains(&n)
                    && i + 2 < words.len()
                    && PARTY.contains(&words[i + 2].0)
                    && only_ws_between(&lower, words[i + 1].2, words[i + 2].1)
                {
                    return true;
                }
            }
        }
    }

    if let Some((first_w, first_start, _)) = words.first() {
        if ["who", "anyone", "anybody", "someone", "somebody"].contains(first_w)
            && lower[..*first_start].chars().all(char::is_whitespace)
        {
            return false;
        }
    }

    for i in 0..words.len() {
        if ["can", "could", "shall", "should"].contains(&words[i].0)
            && i + 1 < words.len()
            && words[i + 1].0 == "we"
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
        {
            let mut k = i + 2;
            if k < words.len()
                && ["form", "make", "start", "create"].contains(&words[k].0)
                && only_ws_between(&lower, words[k - 1].2, words[k].1)
            {
                k += 1;
                if k < words.len()
                    && words[k].0 == "a"
                    && only_ws_between(&lower, words[k - 1].2, words[k].1)
                {
                    k += 1;
                }
            }
            if k < words.len()
                && PARTY.contains(&words[k].0)
                && only_ws_between(&lower, words[k - 1].2, words[k].1)
            {
                return true;
            }
        }
        if words[i].0 == "we"
            && i + 2 < words.len()
            && ["can", "could", "might"].contains(&words[i + 1].0)
            && PARTY.contains(&words[i + 2].0)
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
            && only_ws_between(&lower, words[i + 1].2, words[i + 2].1)
        {
            return true;
        }
    }
    false
}

fn is_candidate_request_on_cleaned(value: &str) -> bool {
    if other_membership(value) || direct_request_on_cleaned(value) {
        return false;
    }
    let lower = value.to_lowercase();
    let words = ascii_words(&lower);
    let has_candidate = has_ascii_word_any(
        &words,
        &[
            "other", "another", "anyone", "anybody", "somebody", "someone", "who",
        ],
    ) || lower.contains("кто")
        || has_russian_other_player(&lower);
    let has_party = has_ascii_word_any(
        &words,
        &[
            "party", "partys", "parties", "group", "groups", "team", "teams", "join", "joins",
            "invite", "invites", "member", "members", "bot", "bots", "player", "players",
        ],
    ) || lower.contains("пати")
        || lower.contains("групп")
        || lower.contains("команд")
        || lower.contains("присоедин")
        || lower.contains("игрок");
    has_candidate && has_party
}

fn has_russian_other_player(lower: &str) -> bool {
    for prefix in ["другие", "других", "друг"] {
        let mut start = 0usize;
        while let Some(pos) = lower[start..].find(prefix) {
            let after = &lower[start + pos + prefix.len()..];
            let rest = after.trim_start_matches(char::is_whitespace);
            if rest.len() < after.len() && (rest.starts_with("бот") || rest.starts_with("игрок"))
            {
                return true;
            }
            start += pos + prefix.len();
        }
    }
    false
}

pub fn party_is_candidate_request(text: &str) -> bool {
    let value = membership_text(text);
    is_candidate_request_on_cleaned(&value)
}

pub fn party_is_request(text: &str) -> bool {
    let value = membership_text(text);
    if other_membership(&value) {
        return false;
    }
    if direct_request_on_cleaned(&value) {
        return true;
    }
    if is_candidate_request_on_cleaned(&value) {
        return false;
    }
    let lower = value.to_lowercase();
    let words = ascii_words(&lower);
    if has_ascii_word_any(&words, &["did", "yesterday"]) {
        return false;
    }
    for i in 0..words.len() {
        if words[i].0 == "used"
            && i + 1 < words.len()
            && words[i + 1].0 == "to"
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
        {
            return false;
        }
        if words[i].0 == "last"
            && i + 1 < words.len()
            && words[i + 1].0 == "time"
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
        {
            return false;
        }
    }

    const PARTY: &[&str] = &["party", "group", "team"];
    const SUBJ: &[&str] = &["we", "you", "i"];

    for i in 0..words.len() {
        let w = words[i].0;
        if ["can", "could", "shall", "should"].contains(&w)
            && i + 1 < words.len()
            && SUBJ.contains(&words[i + 1].0)
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
        {
            let mut k = i + 2;
            if k < words.len()
                && ["form", "make", "start", "create"].contains(&words[k].0)
                && only_ws_between(&lower, words[k - 1].2, words[k].1)
            {
                k += 1;
                if k < words.len()
                    && words[k].0 == "a"
                    && only_ws_between(&lower, words[k - 1].2, words[k].1)
                {
                    k += 1;
                }
                if k < words.len()
                    && PARTY.contains(&words[k].0)
                    && only_ws_between(&lower, words[k - 1].2, words[k].1)
                {
                    return true;
                }
            }
        }

        if ["are", "would"].contains(&w)
            && i + 1 < words.len()
            && words[i + 1].0 == "you"
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
        {
            let mut k = i + 2;
            if k < words.len()
                && words[k].0 == "be"
                && only_ws_between(&lower, words[k - 1].2, words[k].1)
            {
                k += 1;
            }
            if let Some(after_for) = match_seq(&lower, &words, k, &[&["up"], &["for"]]) {
                if only_ws_between(&lower, words[k - 1].2, words[k].1) {
                    let mut p = after_for;
                    if p < words.len()
                        && words[p].0 == "a"
                        && only_ws_between(&lower, words[p - 1].2, words[p].1)
                    {
                        p += 1;
                    }
                    if p < words.len()
                        && PARTY.contains(&words[p].0)
                        && only_ws_between(&lower, words[p - 1].2, words[p].1)
                    {
                        return true;
                    }
                }
            }
        }

        if SUBJ.contains(&w)
            && i + 2 < words.len()
            && ["can", "could", "might"].contains(&words[i + 1].0)
            && PARTY.contains(&words[i + 2].0)
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
            && only_ws_between(&lower, words[i + 1].2, words[i + 2].1)
        {
            return true;
        }

        if ["join", "invite", "add", "take"].contains(&w) && i + 1 < words.len() {
            let mut k = i + 1;
            if !only_ws_between(&lower, words[i].2, words[k].1) {
                continue;
            }
            if ["me", "us", "you"].contains(&words[k].0)
                && k + 1 < words.len()
                && ["to", "into"].contains(&words[k + 1].0)
                && only_ws_between(&lower, words[k].2, words[k + 1].1)
            {
                k += 2;
                if k >= words.len() || !only_ws_between(&lower, words[k - 1].2, words[k].1) {
                    continue;
                }
            }
            if ["your", "my", "our", "the", "this", "a"].contains(&words[k].0) {
                k += 1;
                if k >= words.len() || !only_ws_between(&lower, words[k - 1].2, words[k].1) {
                    continue;
                }
            }
            if PARTY.contains(&words[k].0) {
                return true;
            }
        }

        if ["party", "group"].contains(&w)
            && i + 1 < words.len()
            && words[i + 1].0 == "up"
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
        {
            return true;
        }

        if (w == "wanna" || w == "want" || w == "looking") && i + 1 < words.len() {
            let mut k = i + 1;
            if !only_ws_between(&lower, words[i].2, words[k].1) {
                continue;
            }
            if ((w == "want" || w == "looking") && words[k].0 == "to")
                && k + 1 < words.len()
                && only_ws_between(&lower, words[k].2, words[k + 1].1)
            {
                k += 1;
            } else if w == "looking" {
                continue;
            }
            if PARTY.contains(&words[k].0) {
                return true;
            }
        }

        if w == "let"
            && i + 2 < words.len()
            && words[i + 1].0 == "s"
            && opt_apostrophe_between(&lower, words[i].2, words[i + 1].1)
            && PARTY.contains(&words[i + 2].0)
            && only_ws_between(&lower, words[i + 1].2, words[i + 2].1)
        {
            return true;
        }

        if ["can", "could", "shall", "should", "would", "may", "might"].contains(&w)
            && i + 2 < words.len()
            && SUBJ.contains(&words[i + 1].0)
            && PARTY.contains(&words[i + 2].0)
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
            && only_ws_between(&lower, words[i + 1].2, words[i + 2].1)
        {
            return true;
        }

        if ["party", "group"].contains(&w)
            && i + 2 < words.len()
            && words[i + 1].0 == "with"
            && ["me", "us"].contains(&words[i + 2].0)
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
            && only_ws_between(&lower, words[i + 1].2, words[i + 2].1)
        {
            return true;
        }
    }

    // Russian party request patterns
    if let Some(pos) = lower.find("пати") {
        let rest = lower[pos + "пати".len()..].trim_start_matches(char::is_whitespace);
        if rest.starts_with("вступ")
            || rest.starts_with("присоедин")
            || rest.starts_with("инвайт")
        {
            return true;
        }
    }
    for prefix in ["можем", "давай"] {
        let mut start = 0usize;
        while let Some(pos) = lower[start..].find(prefix) {
            let after = &lower[start + pos + prefix.len()..];
            let mut rest = after.trim_start_matches(char::is_whitespace);
            if rest.len() < after.len() {
                if let Some(after_v) = rest.strip_prefix('в') {
                    let trimmed = after_v.trim_start_matches(char::is_whitespace);
                    if trimmed.len() < after_v.len() {
                        rest = trimmed;
                    }
                }
                if rest.starts_with("пати") || rest.starts_with("групп") {
                    return true;
                }
            }
            start += pos + prefix.len();
        }
    }
    false
}

pub fn party_should_check(text: &str, party_intent: Option<&str>, reply: Option<&str>) -> bool {
    let reply_raw = reply.unwrap_or("");
    let speech = membership_text(reply_raw);
    if party_is_request(text) || party_intent == Some("membership") {
        return true;
    }
    if (other_membership(text) || other_invitation(text)) && !has_party_context(&speech) {
        return false;
    }
    if other_membership(&speech) {
        return false;
    }
    let lower = speech.to_ascii_lowercase();
    let words = ascii_words(&lower);
    if !has_ascii_word_any(&words, &["party", "group", "team", "invite"]) {
        return false;
    }

    const PARTY: &[&str] = &["party", "group", "team"];
    for i in 0..words.len() {
        let w = words[i].0;
        // (i|we)('ll| (will|would|can|could)) ((gladly|happily|also|love to|like to) )?(join|accept ((your|the|that) )?invite|form (a )?(party|group|team))
        if (w == "i" || w == "we") && i + 1 < words.len() {
            let mut k = i + 1;
            let has_modal = if words[k].0 == "ll"
                && matches!(lower.get(words[i].2..words[k].1), Some("'" | "\u{2019}"))
            {
                k += 1;
                true
            } else if ["will", "would", "can", "could"].contains(&words[k].0)
                && only_ws_between(&lower, words[i].2, words[k].1)
            {
                k += 1;
                true
            } else {
                false
            };
            if has_modal && k < words.len() && only_ws_between(&lower, words[k - 1].2, words[k].1) {
                if ["gladly", "happily", "also"].contains(&words[k].0) {
                    k += 1;
                } else if ["love", "like"].contains(&words[k].0)
                    && k + 1 < words.len()
                    && words[k + 1].0 == "to"
                    && only_ws_between(&lower, words[k].2, words[k + 1].1)
                {
                    k += 2;
                }
                if k < words.len() && only_ws_between(&lower, words[k - 1].2, words[k].1) {
                    if words[k].0 == "join" {
                        return true;
                    }
                    if words[k].0 == "accept"
                        && k + 1 < words.len()
                        && only_ws_between(&lower, words[k].2, words[k + 1].1)
                    {
                        let mut m = k + 1;
                        if ["your", "the", "that"].contains(&words[m].0)
                            && m + 1 < words.len()
                            && only_ws_between(&lower, words[m].2, words[m + 1].1)
                        {
                            m += 1;
                        }
                        if words[m].0 == "invite" {
                            return true;
                        }
                    }
                    if words[k].0 == "form"
                        && k + 1 < words.len()
                        && only_ws_between(&lower, words[k].2, words[k + 1].1)
                    {
                        let mut m = k + 1;
                        if words[m].0 == "a"
                            && m + 1 < words.len()
                            && only_ws_between(&lower, words[m].2, words[m + 1].1)
                        {
                            m += 1;
                        }
                        if PARTY.contains(&words[m].0) {
                            return true;
                        }
                    }
                }
            }
        }

        // (i'm|i am|we're|we are) ((down|ready|happy|willing) to (join|group)|(up|down) for ((a|your|the) )?(party|group|team))
        let mut after_be = None;
        if w == "i" && i + 1 < words.len() {
            if words[i + 1].0 == "m"
                && matches!(lower.get(words[i].2..words[i + 1].1), Some("'" | "\u{2019}"))
            {
                after_be = Some(i + 2);
            } else if words[i + 1].0 == "am"
                && only_ws_between(&lower, words[i].2, words[i + 1].1)
            {
                after_be = Some(i + 2);
            }
        } else if w == "we" && i + 1 < words.len() {
            if words[i + 1].0 == "re"
                && matches!(lower.get(words[i].2..words[i + 1].1), Some("'" | "\u{2019}"))
            {
                after_be = Some(i + 2);
            } else if words[i + 1].0 == "are"
                && only_ws_between(&lower, words[i].2, words[i + 1].1)
            {
                after_be = Some(i + 2);
            }
        }
        if let Some(k) = after_be {
            if k < words.len() && only_ws_between(&lower, words[k - 1].2, words[k].1) {
                if ["down", "ready", "happy", "willing"].contains(&words[k].0)
                    && k + 2 < words.len()
                    && words[k + 1].0 == "to"
                    && ["join", "group"].contains(&words[k + 2].0)
                    && only_ws_between(&lower, words[k].2, words[k + 1].1)
                    && only_ws_between(&lower, words[k + 1].2, words[k + 2].1)
                {
                    return true;
                }
                if ["up", "down"].contains(&words[k].0)
                    && k + 2 < words.len()
                    && words[k + 1].0 == "for"
                    && only_ws_between(&lower, words[k].2, words[k + 1].1)
                    && only_ws_between(&lower, words[k + 1].2, words[k + 2].1)
                {
                    let mut m = k + 2;
                    if ["a", "your", "the"].contains(&words[m].0)
                        && m + 1 < words.len()
                        && only_ws_between(&lower, words[m].2, words[m + 1].1)
                    {
                        m += 1;
                    }
                    if PARTY.contains(&words[m].0) {
                        return true;
                    }
                }
            }
        }

        // (send|give|throw) (me )?(a|an )?invite
        if ["send", "give", "throw"].contains(&w) && i + 1 < words.len() {
            let mut k = i + 1;
            if !only_ws_between(&lower, words[i].2, words[k].1) {
                continue;
            }
            if words[k].0 == "me" && k + 1 < words.len() && only_ws_between(&lower, words[k].2, words[k + 1].1) {
                k += 1;
            }
            if ["a", "an"].contains(&words[k].0)
                && k + 1 < words.len()
                && only_ws_between(&lower, words[k].2, words[k + 1].1)
            {
                k += 1;
            }
            if words[k].0 == "invite" {
                return true;
            }
        }

        // let'?s (party|group)
        if w == "let"
            && i + 2 < words.len()
            && words[i + 1].0 == "s"
            && opt_apostrophe_between(&lower, words[i].2, words[i + 1].1)
            && ["party", "group"].contains(&words[i + 2].0)
            && only_ws_between(&lower, words[i + 1].2, words[i + 2].1)
        {
            return true;
        }
    }
    false
}

fn match_movement_at(lower: &str, words: &[(&str, usize, usize)], idx: usize) -> bool {
    if idx + 1 >= words.len() {
        return false;
    }
    const VERBS: &[&str] = &["come", "walk", "run", "move", "head", "get", "teleport"];
    let v = words[idx].0;
    if VERBS.contains(&v) && only_ws_between(lower, words[idx].2, words[idx + 1].1) {
        let next = words[idx + 1].0;
        if ["here", "over", "closer"].contains(&next) {
            return true;
        }
        if ["to", "near"].contains(&next)
            && idx + 2 < words.len()
            && ["me", "us"].contains(&words[idx + 2].0)
            && only_ws_between(lower, words[idx + 1].2, words[idx + 2].1)
        {
            return true;
        }
    }
    if v == "meet"
        && idx + 2 < words.len()
        && ["me", "us"].contains(&words[idx + 1].0)
        && words[idx + 2].0 == "here"
        && only_ws_between(lower, words[idx].2, words[idx + 1].1)
        && only_ws_between(lower, words[idx + 1].2, words[idx + 2].1)
    {
        return true;
    }
    false
}

pub fn party_is_arrival_request(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words = ascii_words(&lower);
    const MOVE_VERBS: &[&str] = &[
        "come", "walk", "run", "move", "head", "get", "teleport", "meet",
    ];
    for i in 0..words.len() {
        let w = words[i].0;
        if w == "don"
            && i + 2 < words.len()
            && words[i + 1].0 == "t"
            && lower.get(words[i].2..words[i + 1].1) == Some("'")
            && MOVE_VERBS.contains(&words[i + 2].0)
            && only_ws_between(&lower, words[i + 1].2, words[i + 2].1)
        {
            return false;
        }
        if ["never", "stop"].contains(&w)
            && i + 1 < words.len()
            && MOVE_VERBS.contains(&words[i + 1].0)
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
        {
            return false;
        }
        if w == "do"
            && i + 2 < words.len()
            && words[i + 1].0 == "not"
            && MOVE_VERBS.contains(&words[i + 2].0)
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
            && only_ws_between(&lower, words[i + 1].2, words[i + 2].1)
        {
            return false;
        }
    }

    for i in 0..words.len() {
        if ["can", "could", "would", "will"].contains(&words[i].0)
            && i + 1 < words.len()
            && words[i + 1].0 == "you"
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
        {
            let mut k = i + 2;
            while k < words.len()
                && ["please", "just"].contains(&words[k].0)
                && only_ws_between(&lower, words[k - 1].2, words[k].1)
            {
                k += 1;
            }
            if k < words.len()
                && only_ws_between(&lower, words[k - 1].2, words[k].1)
                && match_movement_at(&lower, &words, k)
            {
                return true;
            }
        }

        if match_movement_at(&lower, &words, i) {
            let mut start_idx = i;
            while start_idx > 0
                && ["please", "just"].contains(&words[start_idx - 1].0)
                && only_ws_between(&lower, words[start_idx - 1].2, words[start_idx].1)
            {
                start_idx -= 1;
            }
            let prefix = lower[..words[start_idx].1].trim_end_matches(char::is_whitespace);
            if prefix.is_empty() || prefix.ends_with(['.', '!', '?', ',', ';', ':']) {
                return true;
            }
        }
    }

    for clause in lower.split(['.', '!', '?', ',', ';']) {
        let trimmed = clause.trim_start_matches(char::is_whitespace);
        for verb in ["приди", "подойди", "иди"] {
            if let Some(after_v) = trimmed.strip_prefix(verb) {
                let rest = after_v.trim_start_matches(char::is_whitespace);
                if rest.len() < after_v.len() {
                    if rest.starts_with("сюда") {
                        return true;
                    }
                    for prep in ["ко", "к"] {
                        if let Some(after_p) = rest.strip_prefix(prep) {
                            let r2 = after_p.trim_start_matches(char::is_whitespace);
                            if r2.len() < after_p.len() && r2.starts_with("мне") {
                                return true;
                            }
                        }
                    }
                }
            }
        }
    }
    false
}

pub fn party_wants_level(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words = ascii_words(&lower);
    has_ascii_word_any(&words, &["level"])
        || lower.contains("уровень")
        || lower.contains("лвл")
}

// ============================================================================
// 7. BotChatVoice
// ============================================================================

#[derive(Debug, Clone, Copy, Default)]
pub struct VoiceTraits {
    pub sociability: f64,
    pub empathy: f64,
    pub assertiveness: f64,
    pub caution: f64,
    pub ambition: f64,
    pub resilience: f64,
    pub commitment: f64,
}

impl VoiceTraits {
    #[inline]
    fn clamp01(v: f64) -> f64 {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.5
        }
    }

    pub fn normalized(self) -> Self {
        Self {
            sociability: Self::clamp01(self.sociability),
            empathy: Self::clamp01(self.empathy),
            assertiveness: Self::clamp01(self.assertiveness),
            caution: Self::clamp01(self.caution),
            ambition: Self::clamp01(self.ambition),
            resilience: Self::clamp01(self.resilience),
            commitment: Self::clamp01(self.commitment),
        }
    }
}

pub fn voice_style_weight(
    traits: VoiceTraits,
    primary_drive: Option<&str>,
    style: &str,
) -> f64 {
    let t = traits.normalized();
    let score = match style {
        "social" => t.sociability,
        "reserved" => 1.0 - t.sociability,
        "warm" => t.empathy,
        "direct" => t.assertiveness * (1.0 - 0.4 * t.empathy),
        "careful" => t.caution,
        "daring" => 1.0 - t.caution,
        "driven" => t.ambition,
        "calm" => t.resilience,
        "weary" => 1.0 - t.resilience,
        "loyal" => t.commitment,
        "thrifty" => {
            if primary_drive == Some("wealth") {
                1.0
            } else {
                0.35
            }
        }
        _ => 0.5,
    };
    0.08 + 6.0 * score.powi(3)
}

pub fn voice_topic_weight(
    traits: VoiceTraits,
    primary_drive: Option<&str>,
    topic: &str,
) -> f64 {
    let t = traits.normalized();
    match topic {
        "company" | "party" => {
            0.5 + 2.0 * t.sociability
                + t.commitment
                + if primary_drive == Some("social") {
                    3.0
                } else {
                    0.0
                }
        }
        "patience" | "gear" | "trade" => {
            0.5 + t.ambition
                + match primary_drive {
                    Some("wealth") => 3.0,
                    Some("progression") => 2.0,
                    _ => 0.0,
                }
        }
        "hunting" => {
            0.5 + t.ambition
                + if primary_drive == Some("progression") {
                    3.0
                } else {
                    0.0
                }
        }
        "rest" | "break" | "recovery" => 0.5 + t.caution + (1.0 - t.resilience),
        "roads" => {
            0.5 + t.resilience
                + if primary_drive == Some("wealth") {
                    1.0
                } else {
                    0.0
                }
        }
        _ => 1.0,
    }
}

pub fn voice_initiation(traits: VoiceTraits) -> f64 {
    let t = traits.normalized();
    0.35 + 1.3 * t.sociability + 0.35 * t.assertiveness
}

pub fn voice_close_chance(traits: VoiceTraits) -> f64 {
    let t = traits.normalized();
    0.2 + 0.55 * t.sociability + 0.15 * t.assertiveness
}

pub fn voice_willing_to_reply(
    character_id: f64,
    opener_id: &str,
    started_at: &str,
    channel: &str,
    topic: &str,
    traits: VoiceTraits,
) -> bool {
    let cid = if character_id.is_finite() {
        character_id
    } else {
        0.0
    };
    let cid_str = if cid == 0.0 {
        "0".to_string()
    } else {
        format!("{cid}")
    };
    let seed = format!("{cid_str}:{opener_id}:{started_at}:{channel}:{topic}");
    let mut hash: u32 = 2_166_136_261;
    for unit in seed.encode_utf16() {
        hash = (hash ^ (unit as u32)).wrapping_mul(16_777_619);
    }
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x7feb_352d);
    hash ^= hash >> 15;
    let t = traits.normalized();
    let supportive = matches!(topic, "death" | "revived" | "rest");
    let third = if supportive {
        t.empathy
    } else {
        t.assertiveness
    };
    let chance = 0.12 + 0.48 * t.sociability + 0.25 * third;
    ((hash as f64) / 4_294_967_296.0) < chance
}

#[derive(Debug, Clone)]
pub struct VoiceTemplateIn {
    pub style: String,
    pub raw_template: String,
    pub localized_template: String,
}

fn render_voice_template(template: &str, values: &HashMap<&str, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if ch == '{' {
            let start_name = idx + 1;
            let mut end_name = None;
            let mut valid = true;
            for (n_idx, n_ch) in chars.by_ref() {
                if n_ch == '}' {
                    end_name = Some(n_idx);
                    break;
                }
                if !(n_ch.is_ascii_alphanumeric() || n_ch == '_') {
                    valid = false;
                    break;
                }
            }
            if let Some(end_idx) = end_name {
                let name = &template[start_name..end_idx];
                if valid && !name.is_empty() {
                    let Some(val) = values.get(name) else {
                        return String::new();
                    };
                    if val.is_empty() {
                        return String::new();
                    }
                    out.push_str(&collapse_ws_trim(val));
                    continue;
                }
            }
            out.push('{');
            if let Some(slice) = template.get(start_name..end_name.unwrap_or(template.len())) {
                out.push_str(slice);
                if end_name.is_some() {
                    out.push('}');
                }
            }
        } else {
            out.push(ch);
        }
    }
    utf16_slice(&out, 0, 120).to_string()
}

#[derive(Debug, Default)]
pub struct VoiceEngine {
    recent: HashMap<String, Vec<String>>,
}

impl VoiceEngine {
    pub fn new() -> Self {
        Self::default()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn select_line(
        &mut self,
        key: &str,
        templates: &[VoiceTemplateIn],
        traits: VoiceTraits,
        primary_drive: Option<&str>,
        values: &[(String, String)],
        excluded: &[String],
        roll_unit: f64,
    ) -> String {
        if templates.is_empty() {
            return String::new();
        }
        let val_map: HashMap<&str, String> = values
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect();
        let rendered: Vec<(&str, &str, String)> = templates
            .iter()
            .filter_map(|tpl| {
                let text = render_voice_template(&tpl.localized_template, &val_map);
                if text.is_empty()
                    || excluded.iter().any(|e| e == &text)
                    || mentions_routine_supply(&text)
                {
                    None
                } else {
                    Some((tpl.style.as_str(), tpl.raw_template.as_str(), text))
                }
            })
            .collect();
        if rendered.is_empty() {
            return String::new();
        }
        let previous = self.recent.get(key).cloned().unwrap_or_default();
        let fresh: Vec<&(&str, &str, String)> = rendered
            .iter()
            .filter(|(_, raw, _)| !previous.iter().any(|p| p == raw))
            .collect();
        let pool: Vec<&(&str, &str, String)> = if fresh.is_empty() {
            rendered.iter().collect()
        } else {
            fresh
        };
        let total: f64 = pool
            .iter()
            .map(|(style, _, _)| voice_style_weight(traits, primary_drive, style))
            .sum();
        let unit = if roll_unit.is_finite() {
            roll_unit.clamp(0.0, 1.0 - f64::EPSILON)
        } else {
            0.0
        };
        let mut roll = unit * total;
        let Some(last) = pool.last().copied() else {
            return String::new();
        };
        let mut chosen = last;
        for entry in &pool {
            roll -= voice_style_weight(traits, primary_drive, entry.0);
            if roll < 0.0 {
                chosen = *entry;
                break;
            }
        }
        let cap = 4usize.min(templates.len().saturating_sub(1));
        let mut updated = Vec::with_capacity(cap);
        if cap > 0 {
            updated.push(chosen.1.to_string());
            for item in previous {
                if updated.len() >= cap {
                    break;
                }
                updated.push(item);
            }
        }
        self.recent.insert(key.to_string(), updated);
        chosen.2.clone()
    }

    pub fn snapshot_count(&self) -> u32 {
        self.recent.len().min(u32::MAX as usize) as u32
    }

    pub fn reset(&mut self) {
        self.recent.clear();
    }
}

// ============================================================================
// 8. KnowledgeLearning
// ============================================================================

#[derive(Debug, Clone)]
pub struct LearningNpcIn {
    pub self_id: f64,
    pub level: f64,
    pub is_monster: bool,
    pub raid_boss: bool,
    pub reward: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LearningStageRow {
    pub grade: &'static str,
    pub min_level: u32,
    pub max_level: u32,
    pub kills: u32,
    pub half_life: u32,
}

const LEARNING_STAGES: &[(&str, usize, usize)] = &[
    ("none", 1, 20),
    ("d", 20, 40),
    ("c", 40, 52),
    ("b", 52, 61),
    ("a", 61, 76),
    ("s", 76, 79),
];

pub fn learning_learned_error(
    base: f64,
    floor: f64,
    points: f64,
    half_life: f64,
) -> Result<f64, &'static str> {
    let minimum = js_num_or_zero(floor).max(0.0);
    let initial = js_num_or_zero(base).max(minimum);
    if !initial.is_finite() || !minimum.is_finite() {
        return Err("learning errors must be finite");
    }
    if !half_life.is_finite() || half_life <= 0.0 {
        return Err("learning half-life must be positive");
    }
    let experience = js_num_or_zero(points).max(0.0);
    Ok(minimum + (initial - minimum) * 0.5_f64.powf(experience / half_life))
}

pub fn learning_grade_of_level(level: f64) -> &'static str {
    let value = js_num_or_zero(level).max(1.0);
    for (grade, min_level, _) in LEARNING_STAGES.iter().rev() {
        if value >= *min_level as f64 {
            return grade;
        }
    }
    "none"
}

pub fn learning_compute_stages(
    experience: &[f64],
    npcs: &[LearningNpcIn],
) -> Result<Vec<LearningStageRow>, String> {
    if experience.len() < 79 || npcs.is_empty() {
        return Err("knowledge_game_data_not_ready".to_string());
    }
    let mut seen: HashSet<i64> = HashSet::new();
    let mut rewards: HashMap<usize, Vec<f64>> = HashMap::new();
    for npc in npcs {
        let sid = if npc.self_id.is_finite() {
            npc.self_id.trunc() as i64
        } else {
            continue;
        };
        if !seen.insert(sid) {
            continue;
        }
        if !npc.is_monster || npc.raid_boss {
            continue;
        }
        if !npc.level.is_finite() || npc.level.fract() != 0.0 {
            continue;
        }
        let lvl = npc.level as isize;
        if !(1..=78).contains(&lvl) {
            continue;
        }
        if !npc.reward.is_finite() || npc.reward <= 0.0 {
            continue;
        }
        rewards.entry(lvl as usize).or_default().push(npc.reward);
    }

    let mut per_kill: HashMap<usize, f64> = HashMap::new();
    for (level, mut vals) in rewards {
        vals.sort_by(|a, b| a.total_cmp(b));
        let mid = vals.len() / 2;
        let median = if vals.len() % 2 == 1 {
            vals[mid]
        } else {
            (vals[mid - 1] + vals[mid]) / 2.0
        };
        per_kill.insert(level, median);
    }

    let mut previous_n = 0u32;
    let mut rows = Vec::with_capacity(LEARNING_STAGES.len());
    for &(grade, min_level, end_level) in LEARNING_STAGES {
        let mut kills = 0.0_f64;
        for level in min_level..end_level {
            let exp = experience[level] - experience[level - 1];
            let reward = per_kill.get(&level).copied().unwrap_or(0.0);
            if !exp.is_finite() || exp <= 0.0 || !(reward > 0.0) {
                return Err(format!("knowledge_grade_data_missing:{level}"));
            }
            kills += exp / reward;
        }
        let half_life = (previous_n + 1).max((kills * STAGE_KILL_FRACTION).ceil() as u32);
        previous_n = half_life;
        rows.push(LearningStageRow {
            grade,
            min_level: min_level as u32,
            max_level: (end_level - 1) as u32,
            kills: kills.ceil() as u32,
            half_life,
        });
    }
    Ok(rows)
}

pub fn learning_half_life_of(
    stages: &[LearningStageRow],
    grade: &str,
    domain: &str,
) -> Result<u32, &'static str> {
    let lower = grade.to_lowercase();
    let Some(stage) = stages.iter().find(|r| r.grade == lower) else {
        return Err("unknown_learning_grade");
    };
    match domain {
        "mobs" | "people" => Ok(stage.half_life),
        "market" | "crafting" => Ok(FIRST_ECONOMIC_HALF_LIFE),
        _ => Err("unknown_learning_domain"),
    }
}

// ============================================================================
// 9. TownChatter
// ============================================================================

pub fn town_clean_templates(templates: &[String]) -> Vec<String> {
    templates
        .iter()
        .map(|t| collapse_ws_trim(t))
        .filter(|line| !line.is_empty() && !mentions_routine_supply(line))
        .collect()
}

#[derive(Debug, Clone)]
pub struct TownChooseOut {
    pub selected: String,
    pub next_cursor: Option<u32>,
    pub next_recent: Vec<String>,
}

pub fn town_choose(
    actor_seed: f64,
    has_state: bool,
    cursor_opt: Option<f64>,
    recent: &[String],
    templates: &[String],
) -> TownChooseOut {
    let lines = town_clean_templates(templates);
    if lines.is_empty() {
        return TownChooseOut {
            selected: String::new(),
            next_cursor: None,
            next_recent: recent.to_vec(),
        };
    }
    if !has_state {
        return TownChooseOut {
            selected: lines[0].clone(),
            next_cursor: None,
            next_recent: recent.to_vec(),
        };
    }
    let seed = if actor_seed.is_finite() {
        actor_seed.abs().trunc() as usize
    } else {
        0
    };
    let mut cursor = match cursor_opt {
        Some(v) if v.is_finite() && v >= 0.0 => v.trunc() as usize,
        _ => seed % lines.len(),
    };
    let mut selected = lines[cursor % lines.len()].clone();
    for offset in 0..lines.len() {
        let candidate = &lines[(cursor + offset) % lines.len()];
        if !recent.iter().any(|r| r == candidate) {
            selected = candidate.clone();
            cursor += offset;
            break;
        }
    }
    let mut next_recent = Vec::with_capacity(TOWN_MAX_RECENT_LINES);
    next_recent.push(selected.clone());
    for item in recent {
        if next_recent.len() >= TOWN_MAX_RECENT_LINES {
            break;
        }
        next_recent.push(item.clone());
    }
    TownChooseOut {
        selected,
        next_cursor: Some(((cursor + 1) % (u32::MAX as usize)) as u32),
        next_recent,
    }
}

pub fn town_event_kind(key: &str, has_priority: bool) -> i32 {
    const ROUTINE: &[&str] = &[
        "equipment-market-selected",
        "warehouse-selected",
        "buyer-selected",
        "npc-seller-selected",
        "alternate-warehouse",
        "alternate-equipment-shop",
        "alternate-town-shop",
        "shots-already-stocked",
        "warehouse-deposit",
        "loot-sold",
        "shopping-to-rebuff",
    ];
    const PUBLIC: &[&str] = &[
        "market-gear-purchased",
        "npc-gear-purchased",
        "shots-too-expensive",
    ];
    if ROUTINE.contains(&key) && !has_priority {
        0
    } else if PUBLIC.contains(&key) {
        1
    } else {
        2
    }
}

// ============================================================================
// 10. BotPartyChat
// ============================================================================

pub fn party_chat_clean(text: &str) -> String {
    let cleaned = collapse_ws_trim(text);
    utf16_slice(&cleaned, 0, 120).to_string()
}

pub fn party_chat_did_land(
    effect: bool,
    resurrected: bool,
    heal: f64,
    mp_restore: f64,
    cp_restore: f64,
) -> bool {
    effect || resurrected || heal > 0.0 || mp_restore > 0.0 || cp_restore > 0.0
}

fn priority_limits(priority: &str) -> (f64, f64) {
    match priority {
        "critical" | "direct" => (3_000.0, 0.0),
        "informational" => (30_000.0, 15_000.0),
        "social" => (180_000.0, 180_000.0),
        _ => (12_000.0, 7_000.0),
    }
}

#[derive(Debug, Clone)]
pub struct PartyChatEventIn {
    pub key: String,
    pub at: f64,
}

#[derive(Debug, Clone)]
pub struct PartyChatPrepareOut {
    pub allowed: bool,
    pub next_sequence: u32,
    pub chosen_text: String,
    pub expired_keys: Vec<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn party_chat_prepare(
    events: &[PartyChatEventIn],
    last_party_message_at: f64,
    sequence: u32,
    priority: &str,
    dedupe_ms_opt: Option<f64>,
    key: &str,
    text_opt: Option<&str>,
    templates: &[String],
    now: f64,
) -> PartyChatPrepareOut {
    let mut expired_keys = Vec::new();
    let mut previous = 0.0_f64;
    for ev in events {
        if now - ev.at > PARTY_CHAT_EVENT_HISTORY_MS {
            expired_keys.push(ev.key.clone());
        } else if ev.key == key {
            previous = ev.at;
        }
    }
    let (default_dedupe, party_cooldown) = priority_limits(priority);
    let dedupe_ms = match dedupe_ms_opt {
        Some(v) if v.is_finite() => v.max(0.0),
        _ => default_dedupe,
    };
    if (previous != 0.0 && now - previous < dedupe_ms)
        || (party_cooldown > 0.0 && now - last_party_message_at < party_cooldown)
    {
        return PartyChatPrepareOut {
            allowed: false,
            next_sequence: sequence,
            chosen_text: String::new(),
            expired_keys,
        };
    }

    let mut next_sequence = sequence;
    let chosen_text = if let Some(t) = text_opt.filter(|s| !s.is_empty()) {
        party_chat_clean(t)
    } else if templates.is_empty() {
        String::new()
    } else {
        let idx = (sequence as usize) % templates.len();
        next_sequence = sequence.wrapping_add(1);
        party_chat_clean(&templates[idx])
    };

    if chosen_text.is_empty() || mentions_routine_supply(&chosen_text) {
        return PartyChatPrepareOut {
            allowed: false,
            next_sequence,
            chosen_text: String::new(),
            expired_keys,
        };
    }

    PartyChatPrepareOut {
        allowed: true,
        next_sequence,
        chosen_text,
        expired_keys,
    }
}

// ============================================================================
// 11. PartyLLMRouter
// ============================================================================

#[derive(Debug, Clone)]
pub struct RouterTurnIn {
    pub role: String,
    pub bot_id: Option<String>,
    pub name: Option<String>,
    pub text: String,
    pub channel: String,
}

#[derive(Debug, Clone)]
pub struct RouterCandidateIn {
    pub id_num: Option<f64>,
    pub id_str: Option<String>,
    pub name: String,
    pub role: String,
    pub companion: bool,
}

#[derive(Debug, Clone)]
pub struct RouterTurnOut {
    pub role: String,
    pub bot_id: Option<String>,
    pub name: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct RouterCardOut {
    pub id_num: Option<f64>,
    pub id_str: Option<String>,
    pub name: String,
    pub role: String,
    pub companion: bool,
    pub last_spoke: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RouterPromptOut {
    pub group: String,
    pub channel: String,
    pub message: String,
    pub system_prompt: String,
    pub recent_turns: Vec<RouterTurnOut>,
    pub cards: Vec<RouterCardOut>,
}

pub fn router_build_prompt(
    text: &str,
    channel_in: Option<&str>,
    recent_turns: &[RouterTurnIn],
    candidates: &[RouterCandidateIn],
) -> RouterPromptOut {
    let group = if channel_in == Some("clan_chat") {
        "clan"
    } else {
        "party"
    };
    let channel = format!("{group}_chat");
    let matching: Vec<&RouterTurnIn> = recent_turns
        .iter()
        .filter(|t| t.channel == channel)
        .collect();
    let cards = candidates
        .iter()
        .map(|c| {
            let id_key = c.id_str.as_deref().unwrap_or("");
            let last_spoke = matching
                .iter()
                .rev()
                .find(|t| t.role == "bot" && t.bot_id.as_deref() == Some(id_key))
                .and_then(|t| {
                    if t.text.is_empty() {
                        None
                    } else {
                        Some(utf16_slice(&t.text, 0, 120).to_string())
                    }
                });
            RouterCardOut {
                id_num: c.id_num,
                id_str: c.id_str.clone(),
                name: utf16_slice(&c.name, 0, 48).to_string(),
                role: utf16_slice(
                    if c.role.is_empty() { "dps" } else { &c.role },
                    0,
                    24,
                )
                .to_string(),
                companion: c.companion,
                last_spoke,
            }
        })
        .collect();

    let start = matching.len().saturating_sub(6);
    let turns_out = matching[start..]
        .iter()
        .map(|t| RouterTurnOut {
            role: t.role.clone(),
            bot_id: t.bot_id.clone(),
            name: t.name.clone().filter(|n| !n.is_empty()),
            text: utf16_slice(&t.text, 0, 160).to_string(),
        })
        .collect();

    let system_prompt = [
        format!("You are a strict {group}-chat router for an online game."),
        "Choose at most one current candidate bot; never invent IDs.".to_string(),
        format!("Use route={group} only when the message is genuinely for the whole {group}."),
        "Use clarify when a human should clarify an ambiguous addressee.".to_string(),
        "Never use none merely because the addressee is ambiguous; use clarify.".to_string(),
        "Use none only for messages that genuinely need no bot response.".to_string(),
        "For example, \"who should answer this?\" is clarify, not none.".to_string(),
        "Return only the required JSON object. Do not call tools and do not roleplay.".to_string(),
    ]
    .join(" ");

    RouterPromptOut {
        group: group.to_string(),
        channel,
        message: utf16_slice(text, 0, 500).to_string(),
        system_prompt,
        recent_turns: turns_out,
        cards,
    }
}

#[derive(Debug, Clone)]
pub struct RouterNormalizeOut {
    pub ok: bool,
    pub route: String,
    pub candidate_index: Option<u32>,
    pub intent: String,
    pub confidence: f64,
    pub reason: String,
}

fn router_ambiguity_signal(reason: &str) -> bool {
    let lower = reason.to_ascii_lowercase();
    let words = ascii_words(&lower);
    for i in 0..words.len() {
        if words[i].0 == "not"
            && i + 1 < words.len()
            && words[i + 1].0 == "ambiguous"
            && only_ws_between(&lower, words[i].2, words[i + 1].1)
        {
            return false;
        }
    }
    for i in 0..words.len() {
        let w = words[i].0;
        if [
            "ambiguous",
            "ambiguity",
            "clarify",
            "clarification",
            "specify",
            "addressee",
        ]
        .contains(&w)
        {
            return true;
        }
        if w == "which" && i + 1 < words.len() && only_ws_between(&lower, words[i].2, words[i + 1].1)
        {
            if words[i + 1].0 == "bot" {
                return true;
            }
            if ["party", "clan"].contains(&words[i + 1].0)
                && i + 2 < words.len()
                && words[i + 2].0 == "member"
                && only_ws_between(&lower, words[i + 1].2, words[i + 2].1)
            {
                return true;
            }
        }
    }
    false
}

pub fn router_normalize(
    route_in: Option<&str>,
    bot_id: Option<f64>,
    intent_in: Option<&str>,
    confidence_in: Option<f64>,
    reason_in: Option<&str>,
    group: &str,
    candidate_ids: &[f64],
) -> RouterNormalizeOut {
    let mut route = match route_in {
        Some("bot") => "bot",
        Some("clarify") => "clarify",
        Some("none") => "none",
        Some(r) if r == group => group,
        _ => "none",
    };
    let reason = utf16_slice(
        reason_in.filter(|s| !s.is_empty()).unwrap_or("router_decision"),
        0,
        240,
    )
    .to_string();
    if route == "none" && router_ambiguity_signal(&reason) {
        route = "clarify";
    }
    let candidate_index = if route == "bot" {
        bot_id.and_then(|req| {
            candidate_ids
                .iter()
                .position(|cid| *cid == req)
                .map(|idx| idx as u32)
        })
    } else {
        None
    };
    if route == "bot" && candidate_index.is_none() {
        return RouterNormalizeOut {
            ok: false,
            route: "clarify".to_string(),
            candidate_index: None,
            intent: "unknown".to_string(),
            confidence: 0.0,
            reason: "invalid_bot_id".to_string(),
        };
    }
    let confidence = confidence_in
        .map(|c| {
            if c.is_nan() {
                0.0
            } else {
                c.clamp(0.0, 1.0)
            }
        })
        .unwrap_or(0.0);
    let intent = utf16_slice(
        intent_in.filter(|s| !s.is_empty()).unwrap_or("conversation"),
        0,
        80,
    )
    .to_string();
    RouterNormalizeOut {
        ok: true,
        route: route.to_string(),
        candidate_index,
        intent,
        confidence,
        reason,
    }
}

// ============================================================================
// 12. BotConversationService
// ============================================================================

#[derive(Debug, Clone)]
pub struct ConvSessionIn {
    pub has_session: bool,
    pub has_actor: bool,
    pub account_id: Option<String>,
    pub account_name: Option<String>,
    pub actor_id: f64,
    pub actor_name: Option<String>,
}

pub fn conv_is_bot_identity(s: &ConvSessionIn) -> bool {
    if !s.has_session {
        return false;
    }
    let account = s
        .account_id
        .as_deref()
        .filter(|a| !a.is_empty())
        .or(s.account_name.as_deref())
        .unwrap_or("")
        .to_ascii_lowercase();
    if account.starts_with("bot_") {
        return true;
    }
    !s.has_actor
        && s.actor_id > 0.0
        && s.actor_name.as_deref().map(|n| !n.is_empty()).unwrap_or(false)
}

pub fn conv_valid_pair(player: &ConvSessionIn, bot: &ConvSessionIn) -> bool {
    let player_account = player
        .account_id
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    player.has_actor
        && player.actor_id > 0.0
        && bot.actor_id > 0.0
        && !player_account.starts_with("bot_")
        && conv_is_bot_identity(bot)
}

pub fn conv_normalize_channel(value: Option<&str>) -> String {
    let raw = value.filter(|s| !s.is_empty()).unwrap_or("local");
    let mapped: String = raw
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let sliced = utf16_slice(&mapped, 0, 32);
    if sliced.is_empty() {
        "local".to_string()
    } else {
        sliced.to_string()
    }
}

pub fn conv_normalize_text(value: Option<&str>, max_chars: u32) -> String {
    let collapsed = collapse_ws_trim(value.unwrap_or(""));
    utf16_slice(&collapsed, 0, max_chars as usize).to_string()
}

pub fn conv_next_turn_id(
    turn_id: Option<&str>,
    channel: Option<&str>,
    player_id: f64,
    bot_id: f64,
    now: f64,
) -> String {
    if let Some(tid) = turn_id.filter(|s| !s.is_empty()) {
        return utf16_slice(tid, 0, 128).to_string();
    }
    let seq = TURN_SEQUENCE.fetch_add(1, Ordering::Relaxed) + 1;
    let ch = conv_normalize_channel(channel);
    let pid = if player_id.is_finite() {
        format!("{player_id}")
    } else {
        "0".to_string()
    };
    let bid = if bot_id.is_finite() {
        format!("{bot_id}")
    } else {
        "0".to_string()
    };
    let ts = if now.is_finite() {
        format!("{}", now.trunc())
    } else {
        "0".to_string()
    };
    format!("{ch}:{pid}:{bid}:{ts}:{seq}")
}

pub fn conv_reset_sequence() {
    TURN_SEQUENCE.store(0, Ordering::Relaxed);
}

#[derive(Debug, Clone)]
pub struct ConvBeginTurnOut {
    pub player_id: f64,
    pub bot_id: f64,
    pub channel: String,
    pub turn_id: String,
    pub player_text: String,
}

#[allow(clippy::too_many_arguments)]
pub fn conv_prepare_begin_turn(
    player: &ConvSessionIn,
    bot: &ConvSessionIn,
    channel: Option<&str>,
    turn_id: Option<&str>,
    text: Option<&str>,
    max_text_chars: u32,
    now: f64,
) -> Result<ConvBeginTurnOut, &'static str> {
    if !conv_valid_pair(player, bot) {
        return Err("invalid hot dialogue pair");
    }
    let norm_channel = conv_normalize_channel(channel);
    let next_tid = conv_next_turn_id(turn_id, channel, player.actor_id, bot.actor_id, now);
    let player_text = conv_normalize_text(text, max_text_chars);
    if player_text.is_empty() {
        return Err("empty hot dialogue text");
    }
    Ok(ConvBeginTurnOut {
        player_id: player.actor_id,
        bot_id: bot.actor_id,
        channel: norm_channel,
        turn_id: next_tid,
        player_text,
    })
}

#[derive(Debug, Clone)]
pub struct ConvReplyOut {
    pub player_id: f64,
    pub bot_id: f64,
    pub channel: String,
    pub text: String,
}

pub fn conv_prepare_reply(
    player: &ConvSessionIn,
    bot: &ConvSessionIn,
    channel: Option<&str>,
    turn_id: Option<&str>,
    text: Option<&str>,
    max_text_chars: u32,
) -> Option<ConvReplyOut> {
    if !conv_valid_pair(player, bot) {
        return None;
    }
    let norm_text = conv_normalize_text(text, max_text_chars);
    if norm_text.is_empty() || turn_id.map(|t| t.is_empty()).unwrap_or(true) {
        return None;
    }
    Some(ConvReplyOut {
        player_id: player.actor_id,
        bot_id: bot.actor_id,
        channel: conv_normalize_channel(channel),
        text: norm_text,
    })
}

// ============================================================================
// 13. HotAiDispatcher
// ============================================================================

const DISPATCH_SAMPLE_LIMIT: usize = 1024;

#[derive(Debug, Clone)]
struct DispatchPending {
    seq: u64,
    urgent: bool,
    queued_at: Option<f64>,
}

#[derive(Debug, Clone)]
struct DispatchQueueItem {
    id: u32,
    seq: u64,
}

#[derive(Debug, Clone, Default)]
pub struct DispatcherSnapshot {
    pub enabled: bool,
    pub enqueued: u64,
    pub completed: u64,
    pub coalesced: u64,
    pub canceled: u64,
    pub errors: u64,
    pub urgent: u64,
    pub yields: u64,
    pub max_depth: u64,
    pub depth: u32,
    pub urgent_depth: u32,
    pub wait_p95_ms: f64,
    pub wait_max_ms: f64,
    pub run_p95_ms: f64,
    pub run_max_ms: f64,
}

#[derive(Debug, Default)]
pub struct DispatcherEngine {
    urgent_queue: VecDeque<DispatchQueueItem>,
    normal_queue: VecDeque<DispatchQueueItem>,
    pending: HashMap<u32, DispatchPending>,
    wait_samples: VecDeque<f64>,
    run_samples: VecDeque<f64>,
    next_seq: u64,
    enqueued: u64,
    completed: u64,
    coalesced: u64,
    canceled: u64,
    errors: u64,
    urgent: u64,
    yields: u64,
    max_depth: u64,
}

fn push_sample(target: &mut VecDeque<f64>, value: f64) {
    let v = if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    };
    target.push_back(v);
    if target.len() > DISPATCH_SAMPLE_LIMIT {
        target.pop_front();
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn percentile_ms(samples: &VecDeque<f64>, fraction: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut sorted: Vec<f64> = samples.iter().copied().collect();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let idx = ((sorted.len() as f64) * fraction).ceil() as usize;
    let clamped = idx.saturating_sub(1).min(sorted.len() - 1);
    round2(sorted[clamped])
}

fn max_ms(samples: &VecDeque<f64>) -> f64 {
    samples
        .iter()
        .copied()
        .reduce(f64::max)
        .map(round2)
        .unwrap_or(0.0)
}

impl DispatcherEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if a new entry was queued (caller should schedule drain),
    /// `false` if coalesced into an existing pending entry.
    pub fn enqueue(&mut self, id: u32, urgent: bool, now: Option<f64>, diag: bool) -> bool {
        if let Some(existing) = self.pending.get_mut(&id) {
            if diag {
                self.coalesced += 1;
            }
            if urgent && !existing.urgent {
                existing.urgent = true;
                if diag {
                    self.urgent += 1;
                }
                self.urgent_queue.push_back(DispatchQueueItem {
                    id,
                    seq: existing.seq,
                });
            }
            return false;
        }
        self.next_seq += 1;
        let seq = self.next_seq;
        self.pending.insert(
            id,
            DispatchPending {
                seq,
                urgent,
                queued_at: if diag { now } else { None },
            },
        );
        let item = DispatchQueueItem { id, seq };
        if urgent {
            self.urgent_queue.push_back(item);
        } else {
            self.normal_queue.push_back(item);
        }
        if diag {
            self.enqueued += 1;
            if urgent {
                self.urgent += 1;
            }
            self.max_depth = self.max_depth.max(self.pending.len() as u64);
        }
        true
    }

    pub fn pop_next(&mut self, now: Option<f64>, diag: bool) -> Option<u32> {
        loop {
            let item = self
                .urgent_queue
                .pop_front()
                .or_else(|| self.normal_queue.pop_front())?;
            if let Some(entry) = self.pending.get(&item.id) {
                if entry.seq == item.seq {
                    let removed = self.pending.remove(&item.id);
                    if diag {
                        if let (Some(now_val), Some(qa)) =
                            (now, removed.and_then(|e| e.queued_at))
                        {
                            push_sample(&mut self.wait_samples, now_val - qa);
                        }
                    }
                    return Some(item.id);
                }
            }
        }
    }

    pub fn finish_task(&mut self, ok: bool, elapsed_ms: Option<f64>, diag: bool) -> bool {
        if diag {
            if ok {
                self.completed += 1;
            } else {
                self.errors += 1;
            }
            if let Some(ms) = elapsed_ms {
                push_sample(&mut self.run_samples, ms);
            }
        }
        let has_more = !self.pending.is_empty();
        if has_more && diag {
            self.yields += 1;
        }
        has_more
    }

    pub fn cancel(&mut self, id: u32, diag: bool) -> bool {
        if self.pending.remove(&id).is_some() {
            if diag {
                self.canceled += 1;
            }
            true
        } else {
            false
        }
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn snapshot(&self, diag: bool) -> DispatcherSnapshot {
        if !diag {
            return DispatcherSnapshot::default();
        }
        let urgent_depth = self.pending.values().filter(|e| e.urgent).count() as u32;
        DispatcherSnapshot {
            enabled: true,
            enqueued: self.enqueued,
            completed: self.completed,
            coalesced: self.coalesced,
            canceled: self.canceled,
            errors: self.errors,
            urgent: self.urgent,
            yields: self.yields,
            max_depth: self.max_depth,
            depth: self.pending.len() as u32,
            urgent_depth,
            wait_p95_ms: percentile_ms(&self.wait_samples, 0.95),
            wait_max_ms: max_ms(&self.wait_samples),
            run_p95_ms: percentile_ms(&self.run_samples, 0.95),
            run_max_ms: max_ms(&self.run_samples),
        }
    }

    pub fn reset(&mut self) {
        self.urgent_queue.clear();
        self.normal_queue.clear();
        self.pending.clear();
        self.wait_samples.clear();
        self.run_samples.clear();
        self.enqueued = 0;
        self.completed = 0;
        self.coalesced = 0;
        self.canceled = 0;
        self.errors = 0;
        self.urgent = 0;
        self.yields = 0;
        self.max_depth = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_text_split_for_tell_caps_lines_and_breaks_cleanly() {
        let eq = "I have a Staff of Sentinel, Feriotic Tunic, Feriotic Stockings, Leather Cap, Short Gloves, Cotton Shoes, two Earrings of Strength, a Necklace of Knowledge, and two Rings of Anguish.";
        let chunks = chat_text_split_for_tell(eq, None, None);
        assert!(chunks.len() > 1 && chunks.len() <= DEFAULT_MAX_LINES);
        assert!(chunks.iter().all(|l| utf16_len(l) <= DEFAULT_LINE_LIMIT));
        assert!(!chunks.iter().any(|l| l.ends_with(" of")));
        assert_eq!(
            chat_text_split_for_tell("  hello   world  ", Some(f64::NAN), Some(0.0)),
            vec!["hello world"]
        );
        // Unicode UTF-16 safety
        let accented = "Olá ".repeat(40);
        let u_chunks = chat_text_split_for_tell(&accented, Some(20.0), Some(2.0));
        assert_eq!(u_chunks.len(), 2);
        assert!(u_chunks.iter().all(|l| utf16_len(l) <= 20));
    }

    #[test]
    fn dialogue_style_supports_all_locales_with_fallback() {
        assert!(dialogue_style(None).contains("in natural English,"));
        assert!(dialogue_style(Some("unknown")).contains("in natural English,"));
        assert!(dialogue_style(Some("pt")).contains("in natural Brazilian Portuguese,"));
        assert!(dialogue_style(Some("fr")).contains("in natural French,"));
        assert!(dialogue_style(Some("es")).contains("in natural Spanish,"));
    }

    #[test]
    fn service_identity_matches_merchants_markers_and_cold_states() {
        let eng = ServiceIdentityEngine::new(&["Graham".to_string(), "Trader_A".to_string()]);
        assert!(eng.is_configured_merchant(" graham "));
        assert!(!eng.is_configured_merchant("Other"));
        assert!(eng.is_static_service(false, "Normal", false, Some("merchant"), false, false, false));
        assert!(!eng.is_static_service(false, "Normal", false, Some("merchant"), true, false, false));
        assert!(eng.is_static_service(false, "Normal", true, None, false, false, false));
    }

    #[test]
    fn action_feedback_backoff_and_effective_check() {
        let mut eng = FeedbackEngine::new();
        eng.record(1, "2:56:15:Bow", true, 1000.0);
        assert!(eng.has_failures(1));
        assert!(eng.blocked(1, "2:56:15:Bow", 1500.0));
        assert!(!eng.blocked(1, "2:56:15:Bow", 3000.0));
        assert!(!eng.blocked(1, "2:56:15:Blunt", 1500.0));
        eng.record(1, "2:56:15:Bow", false, 1500.0);
        assert!(!eng.has_failures(1));
        let eff = FeedbackOutcomeIn {
            heal: 20.0,
            ..Default::default()
        };
        assert!(feedback_is_effective(&eff));
        assert!(!feedback_is_effective(&FeedbackOutcomeIn::default()));
    }

    #[test]
    fn chatter_budget_enforces_area_speaker_and_topic_windows() {
        let mut b = ChatterBudgetEngine::new();
        assert!(b.can_send("n:1", true, 0.0, 0.0, "rest", 0.0));
        b.record("n:1", true, 0.0, 0.0, "rest", 0.0, false);
        assert!(!b.can_send("n:2", true, 100.0, 0.0, "gear", 1000.0));
        assert!(b.can_send("n:3", true, 10000.0, 0.0, "gear", 1000.0));
        assert!(!b.can_send("n:2", true, 100.0, 0.0, "rest", 60000.0));
        assert!(b.can_send("n:2", true, 100.0, 0.0, "gear", 60000.0));
        assert!(!b.can_send("n:1", true, 0.0, 0.0, "gear", 60000.0));
        assert!(b.can_send("n:1", true, 0.0, 0.0, "rest", 300000.0));
    }

    #[test]
    fn party_dialogue_classifiers_match_english_and_russian() {
        for txt in [
            "I'm not, I'm trying to understand if we can party",
            "maybe we can group",
            "can we party?",
            "could you group with me?",
            "wanna party?",
            "join our group",
            "Can we form a party?",
            "Are you up for a party?",
            "Can you join my clan? Can we group too?",
            "Can you join my party with the other players?",
            "I need someone to party with. Can you join me?",
        ] {
            assert!(party_is_request(txt), "expected request: {txt}");
        }
        for txt in [
            "Can you join my clan?",
            "How do I invite you to my clan?",
            "I am already in a party, can you join my clan?",
            "Can you join my clan? I already have a party.",
            "find a better hunting spot for this party",
            "are you in a party?",
            "who can join our group?",
            "the party is in town",
            "why did you join that party yesterday?",
        ] {
            assert!(!party_is_request(txt), "expected non-request: {txt}");
        }
        for txt in [
            "Who can I group with?",
            "Who can I join for hunting?",
            "Can I join any other party?",
        ] {
            assert!(party_is_candidate_request(txt), "{txt}");
            assert!(!party_is_request(txt), "{txt}");
        }
        assert!(party_is_arrival_request("Come here so I can invite you to my party."));
        assert!(party_is_arrival_request("Can you come to me so we can group?"));
        assert!(party_is_arrival_request("подойди ко мне"));
        assert!(!party_is_arrival_request("Don't come here"));
        assert!(!party_is_arrival_request("We can party when you come here"));
        assert!(!party_should_check(
            "Can you join my clan? I already have a party.",
            Some("none"),
            Some("I can join your clan. I am happy with my party."),
        ));
        assert!(party_should_check(
            "how are you",
            Some("none"),
            Some("Sure, I'll join your party!"),
        ));
    }

    #[test]
    fn voice_engine_and_willing_to_reply_behave_deterministically() {
        let warm = VoiceTraits {
            sociability: 0.95,
            empathy: 0.95,
            caution: 0.8,
            assertiveness: 0.2,
            ..Default::default()
        };
        let blunt = VoiceTraits {
            sociability: 0.1,
            empathy: 0.1,
            caution: 0.2,
            assertiveness: 0.95,
            ..Default::default()
        };
        assert!(voice_initiation(warm) > voice_initiation(blunt));
        assert!(voice_close_chance(warm) > voice_close_chance(blunt));
        assert!(voice_style_weight(warm, Some("social"), "warm") > voice_style_weight(blunt, Some("social"), "warm") * 10.0);

        let mut eng = VoiceEngine::new();
        let tpls = vec![
            VoiceTemplateIn {
                style: "warm".to_string(),
                raw_template: "Hang in there, {name}.".to_string(),
                localized_template: "Hang in there, {name}.".to_string(),
            },
            VoiceTemplateIn {
                style: "direct".to_string(),
                raw_template: "Get up, {name}.".to_string(),
                localized_template: "Get up, {name}.".to_string(),
            },
        ];
        let vals = vec![("name".to_string(), "Aria".to_string())];
        let first = eng.select_line("k", &tpls, warm, Some("social"), &vals, &[], 0.0);
        let second = eng.select_line("k", &tpls, warm, Some("social"), &[("name".to_string(), "Belen".to_string())], &[], 0.0);
        assert!(!first.is_empty() && !second.is_empty());
        assert_ne!(first.replace("Aria", "?"), second.replace("Belen", "?"));
        assert_eq!(eng.select_line("k", &tpls, warm, Some("social"), &[], &[], 0.0), "");
    }

    #[test]
    fn learning_formula_and_edge_cases() {
        assert_eq!(learning_learned_error(0.2, 0.03, 0.0, 10.0).unwrap(), 0.2);
        assert!((learning_learned_error(0.2, 0.03, 10.0, 10.0).unwrap() - 0.115).abs() < 1e-12);
        assert_eq!(learning_learned_error(0.2, 0.03, f64::INFINITY, 10.0).unwrap(), 0.03);
        assert_eq!(learning_learned_error(0.01, 0.03, 0.0, 10.0).unwrap(), 0.03);
        assert!(learning_learned_error(0.2, 0.03, 10.0, 0.0).is_err());
        assert!(learning_learned_error(f64::INFINITY, 0.03, 10.0, 10.0).is_err());
        assert_eq!(learning_grade_of_level(52.0), "b");
        assert_eq!(learning_grade_of_level(f64::NAN), "none");
    }

    #[test]
    fn party_chat_and_town_chatter_dedupe_and_routine_supply() {
        assert!(mentions_routine_supply("Bought 2 Scrolls of Escape"));
        assert!(mentions_routine_supply("Need SoE"));
        assert!(!mentions_routine_supply("Bought Sword of Revolution"));

        let res1 = party_chat_prepare(&[], 0.0, 0, "coordination", None, "pull:1", Some("Pulling!"), &[], 100_000.0);
        assert!(res1.allowed);
        let res2 = party_chat_prepare(
            &[PartyChatEventIn { key: "pull:1".to_string(), at: 100_000.0 }],
            100_000.0, 0, "coordination", None, "rebuff:1", Some("Buff!"), &[], 100_001.0,
        );
        assert!(!res2.allowed);
        let res_expired = party_chat_prepare(
            &[PartyChatEventIn { key: "expired:pull".to_string(), at: 100.0 }],
            100.0, 0, "coordination", None, "pull:2", Some("Pulling 2"), &[], 200_000.0,
        );
        assert!(res_expired.allowed);
        assert_eq!(res_expired.expired_keys, vec!["expired:pull"]);

        let t_out = town_choose(5.0, true, None, &["A".to_string()], &["A".to_string(), "B".to_string()]);
        assert_eq!(t_out.selected, "B");
    }

    #[test]
    fn router_normalization_handles_ambiguity_and_invalid_ids() {
        let invalid = router_normalize(Some("bot"), Some(999.0), Some("bad"), Some(0.9), Some("x"), "party", &[1.0, 2.0]);
        assert!(!invalid.ok);
        assert_eq!(invalid.reason, "invalid_bot_id");

        let self_corr = router_normalize(
            Some("none"), None, Some("clarify"), Some(0.8),
            Some("The addressee is ambiguous; specify which bot."), "party", &[1.0, 2.0],
        );
        assert!(self_corr.ok);
        assert_eq!(self_corr.route, "clarify");

        let not_ambig = router_normalize(
            Some("none"), None, Some("chat"), Some(0.8),
            Some("This is not ambiguous small talk."), "party", &[1.0, 2.0],
        );
        assert_eq!(not_ambig.route, "none");
    }

    #[test]
    fn conversation_and_dispatcher_engines_preserve_semantics() {
        conv_reset_sequence();
        let p = ConvSessionIn {
            has_session: true,
            has_actor: true,
            account_id: Some("player_1".to_string()),
            account_name: None,
            actor_id: 10.0,
            actor_name: Some("Slava".to_string()),
        };
        let b = ConvSessionIn {
            has_session: true,
            has_actor: true,
            account_id: Some("bot_1".to_string()),
            account_name: None,
            actor_id: 20.0,
            actor_name: Some("Aria".to_string()),
        };
        let prep = conv_prepare_begin_turn(&p, &b, Some("client tell!"), None, Some("  hi   there "), 500, 1234.0).unwrap();
        assert_eq!(prep.channel, "client_tell_");
        assert_eq!(prep.player_text, "hi there");
        assert_eq!(prep.turn_id, "client_tell_:10:20:1234:1");

        let mut d = DispatcherEngine::new();
        assert!(d.enqueue(1, false, Some(10.0), true));
        assert!(!d.enqueue(1, true, Some(11.0), true)); // coalesced & promoted
        assert!(d.enqueue(2, false, Some(12.0), true));
        assert_eq!(d.pop_next(Some(15.0), true), Some(1));
        assert!(d.finish_task(true, Some(2.0), true));
        assert_eq!(d.pop_next(Some(18.0), true), Some(2));
        assert!(!d.finish_task(true, Some(1.0), true));
        assert_eq!(d.pop_next(Some(20.0), true), None);
        let snap = d.snapshot(true);
        assert_eq!(snap.completed, 2);
        assert_eq!(snap.coalesced, 1);
        assert_eq!(snap.urgent, 1);
    }
}
