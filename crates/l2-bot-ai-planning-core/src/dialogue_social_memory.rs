//! Pure-safe Rust core for bot dialogue knowledge, clan chat queuing/cooldowns,
//! bounded event journal memory, reactive chat scenes, and multi-language speech
//! normalization/aliases.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};

// ---------------------------------------------------------------------------
// Float & numeric helpers
// ---------------------------------------------------------------------------

#[inline]
fn cmp_f64_asc(a: f64, b: f64) -> Ordering {
    if a == b {
        Ordering::Equal
    } else {
        a.total_cmp(&b)
    }
}

#[inline]
fn cmp_f64_desc(a: f64, b: f64) -> Ordering {
    cmp_f64_asc(b, a)
}

#[inline]
fn valid_positive_id(value: f64) -> Option<i64> {
    if !value.is_finite() || value <= 0.0 || value.fract() != 0.0 {
        return None;
    }
    let id = value as i64;
    if id > 0 {
        Some(id)
    } else {
        None
    }
}

#[inline]
fn collapse_ws_truncate(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = true;
    let mut count = 0usize;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !prev_space && count < max_chars {
                out.push(' ');
                count += 1;
                prev_space = true;
            }
        } else {
            if count >= max_chars {
                break;
            }
            out.push(ch);
            count += 1;
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

#[inline]
fn take_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

// ---------------------------------------------------------------------------
// 1. Speech Language (`BotSpeechLanguage`)
// ---------------------------------------------------------------------------

#[inline]
fn strip_latin_diacritic(ch: char) -> Option<char> {
    if ('\u{0300}'..='\u{036F}').contains(&ch) {
        return None;
    }
    let mapped = match ch {
        'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'Ç' | 'ç' => 'c',
        'È' | 'É' | 'Ê' | 'Ë' | 'è' | 'é' | 'ê' | 'ë' => 'e',
        'Ì' | 'Í' | 'Î' | 'Ï' | 'ì' | 'í' | 'î' | 'ï' => 'i',
        'Ñ' | 'ñ' => 'n',
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'Ù' | 'Ú' | 'Û' | 'Ü' | 'ù' | 'ú' | 'û' | 'ü' => 'u',
        'Ý' | 'Ÿ' | 'ý' | 'ÿ' => 'y',
        '’' => '\'',
        other => other,
    };
    Some(mapped)
}

pub fn normalize_speech_text(text: &str) -> String {
    let mut lowered = String::with_capacity(text.len());
    for ch in text.chars() {
        if let Some(base) = strip_latin_diacritic(ch) {
            for lc in base.to_lowercase() {
                lowered.push(lc);
            }
        }
    }
    let trimmed_start = lowered.trim_start_matches(|c: char| c.is_whitespace() || c == '¿' || c == '¡');
    let trimmed = trimmed_start.trim_end_matches(|c: char| {
        c.is_whitespace() || c == '.' || c == '!' || c == '?'
    });
    trimmed.to_string()
}

const PT_ALIASES: &[(&str, &str)] = &[
    ("oi", "hi"),
    ("ola", "hi"),
    ("bom dia", "hi"),
    ("boa tarde", "hi"),
    ("boa noite", "hi"),
    ("me siga", "follow"),
    ("siga-me", "follow"),
    ("vem comigo", "follow"),
    ("espere", "wait"),
    ("espere aqui", "wait"),
    ("pare", "wait"),
    ("va cacar", "hunt"),
    ("volte a cacar", "hunt"),
    ("me cure", "heal"),
    ("cure-me", "heal"),
    ("me de buffs", "buff"),
    ("onde voce esta", "where"),
    ("onde esta voce", "where"),
    ("venha aqui", "come here"),
    ("vem aqui", "come here"),
    ("entre no meu grupo", "join my party"),
    ("quer entrar no meu grupo", "join my party"),
    ("posso entrar no seu grupo", "can I join your party"),
    ("posso me juntar ao seu grupo", "can I join your party"),
    ("aceito", "accept"),
    ("fechado", "accept"),
    ("sim", "accept"),
    ("recuso", "decline"),
    ("cancelar", "decline"),
    ("nao", "decline"),
    ("mostre sua loja", "update shop"),
    ("atualize a loja", "update shop"),
];

const FR_ALIASES: &[(&str, &str)] = &[
    ("salut", "hi"),
    ("bonjour", "hi"),
    ("bonsoir", "hi"),
    ("coucou", "hi"),
    ("suis-moi", "follow"),
    ("suis moi", "follow"),
    ("attends", "wait"),
    ("attends ici", "wait"),
    ("arrete-toi", "wait"),
    ("va chasser", "hunt"),
    ("retourne chasser", "hunt"),
    ("soigne-moi", "heal"),
    ("soigne moi", "heal"),
    ("buffe-moi", "buff"),
    ("ou es-tu", "where"),
    ("ou es tu", "where"),
    ("tu es ou", "where"),
    ("viens ici", "come here"),
    ("viens me voir", "come here"),
    ("rejoins mon groupe", "join my party"),
    ("veux-tu rejoindre mon groupe", "join my party"),
    ("puis-je rejoindre ton groupe", "can I join your party"),
    ("je peux rejoindre ton groupe", "can I join your party"),
    ("j'accepte", "accept"),
    ("marche conclu", "accept"),
    ("oui", "accept"),
    ("je refuse", "decline"),
    ("annuler", "decline"),
    ("non", "decline"),
    ("montre ta boutique", "update shop"),
    ("actualise ta boutique", "update shop"),
];

const ES_ALIASES: &[(&str, &str)] = &[
    ("hola", "hi"),
    ("buenos dias", "hi"),
    ("buenas tardes", "hi"),
    ("buenas noches", "hi"),
    ("sigueme", "follow"),
    ("ven conmigo", "follow"),
    ("espera", "wait"),
    ("espera aqui", "wait"),
    ("detente", "wait"),
    ("ve a cazar", "hunt"),
    ("vuelve a cazar", "hunt"),
    ("curame", "heal"),
    ("dame buffs", "buff"),
    ("donde estas", "where"),
    ("ven aqui", "come here"),
    ("acercate", "come here"),
    ("unete a mi grupo", "join my party"),
    ("quieres unirte a mi grupo", "join my party"),
    ("puedo unirme a tu grupo", "can I join your party"),
    ("puedo entrar en tu grupo", "can I join your party"),
    ("acepto", "accept"),
    ("trato hecho", "accept"),
    ("si", "accept"),
    ("rechazo", "decline"),
    ("cancelar", "decline"),
    ("no", "decline"),
    ("muestra tu tienda", "update shop"),
    ("actualiza tu tienda", "update shop"),
];

fn lookup_alias<'a>(table: &[(&'a str, &'a str)], phrase: &str) -> Option<&'a str> {
    for &(alias, cmd) in table {
        if alias == phrase {
            return Some(cmd);
        }
    }
    None
}

pub fn speech_intent_text(language: &str, text: &str, addressee: &str) -> String {
    let table = match language {
        "pt" => PT_ALIASES,
        "fr" => FR_ALIASES,
        "es" => ES_ALIASES,
        _ => return text.to_string(),
    };
    let phrase = normalize_speech_text(text);
    if let Some(cmd) = lookup_alias(table, &phrase) {
        return cmd.to_string();
    }
    if addressee.is_empty() {
        return text.to_string();
    }
    let full_name = normalize_speech_text(addressee);
    let stripped = full_name.strip_prefix("bot_").unwrap_or(&full_name);
    for name in [full_name.as_str(), stripped] {
        if !name.is_empty() && phrase.starts_with(name) {
            let rest = &phrase[name.len()..];
            if let Some(first) = rest.chars().next() {
                if first.is_whitespace() || first == ',' || first == ':' {
                    let req = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',' || c == ':');
                    if let Some(cmd) = lookup_alias(table, req) {
                        return cmd.to_string();
                    }
                }
            }
        }
    }
    text.to_string()
}

pub fn format_speech_template(line: &str, values: &[String]) -> String {
    if values.is_empty() {
        return line.to_string();
    }
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len() + values.len() * 8);
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < bytes.len() && bytes[j] == b'}' {
                if let Ok(idx) = line[i + 1..j].parse::<usize>() {
                    if let Some(val) = values.get(idx) {
                        out.push_str(val);
                    } else {
                        out.push_str("undefined");
                    }
                    i = j + 1;
                    continue;
                }
            }
        }
        if let Some(ch) = line[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 2. Event Journal (`BotEventJournal`)
// ---------------------------------------------------------------------------

pub const JOURNAL_DEFAULT_LIMIT: usize = 12;
pub const JOURNAL_DEFAULT_COALESCE_WINDOW_MS: f64 = 60_000.0;
pub const JOURNAL_MAX_SUMMARY_CHARS: usize = 280;
pub const JOURNAL_MAX_META_CHARS: usize = 1200;
pub const JOURNAL_MAX_MEMORY: usize = 2000;

#[derive(Debug, Clone)]
pub struct JournalRecordInput {
    pub bot_id: f64,
    pub player_id: Option<f64>,
    pub event_type: String,
    pub summary: String,
    pub weight: Option<f64>,
    pub dedupe_key: Option<String>,
    pub coalesce_window_ms: Option<f64>,
    pub created_at: Option<f64>,
    pub now_ms: f64,
    pub meta_json: Option<String>,
    pub participant_ids: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct JournalPreparedRecord {
    pub ok: bool,
    pub reason: Option<String>,
    pub bot_id: i64,
    pub player_id: Option<i64>,
    pub event_type: String,
    pub summary: String,
    pub weight: i64,
    pub dedupe_key: Option<String>,
    pub coalesce_window_ms: f64,
    pub created_at: f64,
    pub meta_json: Option<String>,
    pub db_meta_json: Option<String>,
    pub participant_ids: Vec<i64>,
}

#[derive(Debug, Clone)]
pub struct JournalEvent {
    pub id: i64,
    pub player_id: Option<i64>,
    pub bot_id: i64,
    pub event_type: String,
    pub summary: String,
    pub weight: i64,
    pub dedupe_key: Option<String>,
    pub count: i64,
    pub created_at: f64,
    pub updated_at: f64,
    pub meta_json: Option<String>,
    pub participant_ids: Vec<i64>,
}

#[derive(Debug, Clone)]
pub struct JournalSearchInput {
    pub bot_id: f64,
    pub player_id: Option<f64>,
    pub query: Option<String>,
    pub limit: Option<f64>,
    pub combat_kind: Option<String>,
    pub include_combat: bool,
    pub since: Option<f64>,
    pub before: Option<f64>,
    pub with_participant: Option<f64>,
    pub match_participant_names: bool,
}

#[derive(Debug, Clone)]
pub struct JournalSearchPlan {
    pub bot_id: i64,
    pub player_id: Option<i64>,
    pub count: u32,
    pub needle: String,
    pub escaped_like: String,
    pub participant: Option<i64>,
    pub types: Vec<String>,
    pub include_combat: bool,
    pub has_name_matches: bool,
    pub pvp_event_type: String,
    pub since: f64,
    pub before: f64,
}

#[derive(Debug, Clone, Default)]
pub struct JournalEngine {
    memory: VecDeque<JournalEvent>,
    memory_sequence: i64,
    pending_record: Option<JournalPreparedRecord>,
}

pub fn prepare_journal_record(input: &JournalRecordInput) -> JournalPreparedRecord {
    let Some(bot_id) = valid_positive_id(input.bot_id) else {
        return JournalPreparedRecord {
            ok: false,
            reason: Some("invalid_bot".to_string()),
            bot_id: 0,
            player_id: None,
            event_type: String::new(),
            summary: String::new(),
            weight: 1,
            dedupe_key: None,
            coalesce_window_ms: 0.0,
            created_at: 0.0,
            meta_json: None,
            db_meta_json: None,
            participant_ids: Vec::new(),
        };
    };
    let player_id = input.player_id.and_then(valid_positive_id);
    let event_type = collapse_ws_truncate(&input.event_type, 64);
    let summary = collapse_ws_truncate(&input.summary, JOURNAL_MAX_SUMMARY_CHARS);
    if event_type.is_empty() || summary.is_empty() {
        return JournalPreparedRecord {
            ok: false,
            reason: Some("invalid_event".to_string()),
            bot_id,
            player_id,
            event_type,
            summary,
            weight: 1,
            dedupe_key: None,
            coalesce_window_ms: 0.0,
            created_at: 0.0,
            meta_json: None,
            db_meta_json: None,
            participant_ids: Vec::new(),
        };
    }
    let created_at = input
        .created_at
        .filter(|v| v.is_finite() && *v != 0.0)
        .unwrap_or(input.now_ms);
    let dedupe_key = input
        .dedupe_key
        .as_deref()
        .map(|s| collapse_ws_truncate(s, 96))
        .filter(|s| !s.is_empty());
    let coalesce_window_ms = input
        .coalesce_window_ms
        .filter(|v| v.is_finite())
        .unwrap_or(JOURNAL_DEFAULT_COALESCE_WINDOW_MS)
        .max(0.0);
    let raw_w = input
        .weight
        .filter(|v| v.is_finite() && *v != 0.0)
        .unwrap_or(1.0);
    let weight = (raw_w.max(1.0).min(10.0)) as i64;
    let db_meta_json = input
        .meta_json
        .as_deref()
        .map(|s| take_chars(s, JOURNAL_MAX_META_CHARS));
    let participant_ids = input
        .participant_ids
        .iter()
        .copied()
        .filter_map(valid_positive_id)
        .collect();
    JournalPreparedRecord {
        ok: true,
        reason: None,
        bot_id,
        player_id,
        event_type,
        summary,
        weight,
        dedupe_key,
        coalesce_window_ms,
        created_at,
        meta_json: input.meta_json.clone(),
        db_meta_json,
        participant_ids,
    }
}

pub fn build_journal_search_plan(input: &JournalSearchInput) -> JournalSearchPlan {
    let raw_limit = input.limit.filter(|v| v.is_finite() && *v != 0.0).unwrap_or(6.0);
    let count = (raw_limit.floor().max(1.0).min(12.0)) as u32;
    let needle = take_chars(input.query.as_deref().unwrap_or("").trim(), 100);
    let participant = input.with_participant.and_then(valid_positive_id);
    let combat_kind = input.combat_kind.as_deref().unwrap_or("");
    let types: Vec<String> = match combat_kind {
        "raid" => vec!["raid_defeated".to_string(), "raid_failed".to_string()],
        "pvp" => vec!["pvp_encounter".to_string()],
        _ if !input.include_combat => vec![
            "raid_defeated".to_string(),
            "raid_failed".to_string(),
            "pvp_encounter".to_string(),
        ],
        _ => Vec::new(),
    };
    let mut escaped = String::with_capacity(needle.len() + 4);
    for ch in needle.chars() {
        if ch == '\\' || ch == '%' || ch == '_' {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    let escaped_like = format!("%{escaped}%");
    let has_name_matches =
        input.match_participant_names && input.include_combat && combat_kind != "raid" && !needle.is_empty();
    let bot_id = if input.bot_id.is_finite() {
        input.bot_id as i64
    } else {
        0
    };
    let player_id = input.player_id.and_then(valid_positive_id);
    let since = input.since.filter(|v| v.is_finite()).unwrap_or(0.0);
    let before = input
        .before
        .filter(|v| v.is_finite())
        .unwrap_or(9_007_199_254_740_991.0);
    JournalSearchPlan {
        bot_id,
        player_id,
        count,
        needle,
        escaped_like,
        participant,
        types,
        include_combat: input.include_combat,
        has_name_matches,
        pvp_event_type: "pvp_encounter".to_string(),
        since,
        before,
    }
}

impl JournalEngine {
    pub fn try_coalesce_memory(&mut self, rec: &JournalPreparedRecord) -> Option<JournalEvent> {
        let dk = rec.dedupe_key.as_ref()?;
        for row in self.memory.iter_mut() {
            if row.bot_id == rec.bot_id
                && row.player_id == rec.player_id
                && row.event_type == rec.event_type
                && row.dedupe_key.as_ref() == Some(dk)
                && rec.created_at - row.updated_at <= rec.coalesce_window_ms
            {
                row.count += 1;
                row.summary = rec.summary.clone();
                row.weight = row.weight.max(rec.weight);
                row.updated_at = rec.created_at;
                if rec.meta_json.is_some() {
                    row.meta_json = rec.meta_json.clone();
                    row.participant_ids = rec.participant_ids.clone();
                }
                return Some(row.clone());
            }
        }
        None
    }

    pub fn push_memory(&mut self, rec: &JournalPreparedRecord) -> JournalEvent {
        self.memory_sequence += 1;
        let event = JournalEvent {
            id: self.memory_sequence,
            player_id: rec.player_id,
            bot_id: rec.bot_id,
            event_type: rec.event_type.clone(),
            summary: rec.summary.clone(),
            weight: rec.weight,
            dedupe_key: rec.dedupe_key.clone(),
            count: 1,
            created_at: rec.created_at,
            updated_at: rec.created_at,
            meta_json: rec.meta_json.clone(),
            participant_ids: rec.participant_ids.clone(),
        };
        self.memory.push_back(event.clone());
        while self.memory.len() > JOURNAL_MAX_MEMORY {
            self.memory.pop_front();
        }
        event
    }

    pub fn recent_memory(
        &self,
        bot_id_f: f64,
        player_id_f: Option<f64>,
        limit_f: Option<f64>,
    ) -> Vec<JournalEvent> {
        let Some(bot_id) = valid_positive_id(bot_id_f) else {
            return Vec::new();
        };
        let player_id = player_id_f.and_then(valid_positive_id);
        let raw_limit = limit_f
            .filter(|v| v.is_finite() && *v != 0.0)
            .unwrap_or(JOURNAL_DEFAULT_LIMIT as f64);
        let limit = (raw_limit.max(1.0).min(50.0)) as usize;
        let mut rows: Vec<JournalEvent> = self
            .memory
            .iter()
            .filter(|row| row.bot_id == bot_id && (row.player_id == player_id || row.player_id.is_none()))
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            cmp_f64_desc(a.updated_at, b.updated_at).then_with(|| b.id.cmp(&a.id))
        });
        rows.truncate(limit);
        rows.reverse();
        rows
    }

    pub fn search_memory(&self, input: &JournalSearchInput) -> Vec<JournalEvent> {
        let plan = build_journal_search_plan(input);
        let needle_lower = plan.needle.to_lowercase();
        let mut rows: Vec<JournalEvent> = self
            .memory
            .iter()
            .filter(|event| {
                if event.bot_id != plan.bot_id {
                    return false;
                }
                if !(event.player_id == plan.player_id || event.player_id.is_none()) {
                    return false;
                }
                if event.event_type.starts_with("llm_") || event.event_type.starts_with("ambient_mood") {
                    return false;
                }
                if !plan.types.is_empty()
                    && (plan.types.iter().any(|t| t == &event.event_type) != plan.include_combat)
                {
                    return false;
                }
                if !(event.updated_at >= plan.since && event.updated_at < plan.before) {
                    return false;
                }
                if let Some(pid) = plan.participant {
                    if !event.participant_ids.contains(&pid) {
                        return false;
                    }
                }
                event.summary.to_lowercase().contains(&needle_lower)
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            cmp_f64_asc(a.updated_at, b.updated_at).then_with(|| a.id.cmp(&b.id))
        });
        let keep = plan.count as usize;
        if rows.len() > keep {
            rows.drain(0..rows.len() - keep);
        }
        rows
    }

    pub fn begin_record(
        &mut self,
        input: &JournalRecordInput,
    ) -> (JournalPreparedRecord, Option<JournalEvent>) {
        let prep = prepare_journal_record(input);
        if !prep.ok {
            self.pending_record = None;
            return (prep, None);
        }
        if let Some(ev) = self.try_coalesce_memory(&prep) {
            self.pending_record = None;
            return (prep, Some(ev));
        }
        self.pending_record = Some(prep.clone());
        (prep, None)
    }

    pub fn commit_pending_memory(&mut self) -> Option<JournalEvent> {
        let prep = self.pending_record.take()?;
        Some(self.push_memory(&prep))
    }

    pub fn reset(&mut self) {
        self.memory.clear();
        self.memory_sequence = 0;
        self.pending_record = None;
    }

    pub fn size(&self) -> u32 {
        self.memory.len() as u32
    }
}

pub fn normalize_journal_row_fields(
    event_type: &str,
    summary: &str,
    weight: Option<f64>,
    dedupe_key: Option<&str>,
    count: Option<f64>,
) -> (String, String, i64, Option<String>, i64) {
    let et = collapse_ws_truncate(event_type, 64);
    let sm = collapse_ws_truncate(summary, JOURNAL_MAX_SUMMARY_CHARS);
    let w = weight
        .filter(|v| v.is_finite() && *v != 0.0)
        .unwrap_or(1.0)
        .max(1.0) as i64;
    let dk = dedupe_key
        .map(|s| collapse_ws_truncate(s, 96))
        .filter(|s| !s.is_empty());
    let c = count
        .filter(|v| v.is_finite() && *v != 0.0)
        .unwrap_or(1.0)
        .max(1.0) as i64;
    (et, sm, w, dk, c)
}

// ---------------------------------------------------------------------------
// 3. Chat Reactions (`BotChatReactions`)
// ---------------------------------------------------------------------------

pub const REACTION_RESPONSE_WINDOW_MS: f64 = 20_000.0;
pub const REACTION_MAX_LOCAL_SCENES: usize = 16;
pub const REACTION_LOCAL_RANGE: f64 = 800.0;

#[derive(Debug, Clone)]
pub struct ReactionActorInput {
    pub id: f64,
    pub name: String,
    pub has_actor: bool,
    pub phase: String,
    pub activity: String,
    pub hp: f64,
    pub has_travel: bool,
    pub bot_session: bool,
    pub account_id: String,
    pub ai_active: bool,
    pub is_online: bool,
    pub party_companion: bool,
    pub has_follow_player: bool,
    pub in_conversation: bool,
    pub chat_arrival_active: bool,
    pub active_trade: bool,
    pub active_negotiation: bool,
    pub is_dead: bool,
    pub state_dead: bool,
    pub state_hits: bool,
    pub state_casts: bool,
    pub plan: String,
}

pub fn reaction_eligible_mask(
    id: f64,
    has_name: bool,
    phase: &str,
    activity: &str,
    hp: f64,
    mask: u32,
    account_id: &str,
    plan: &str,
) -> bool {
    let bit = |n: u32| (mask & (1 << n)) != 0;
    reaction_eligible(&ReactionActorInput {
        id,
        name: if has_name { "x".to_string() } else { String::new() },
        has_actor: bit(0),
        phase: phase.to_string(),
        activity: activity.to_string(),
        hp,
        has_travel: bit(1),
        bot_session: bit(2),
        account_id: account_id.to_string(),
        ai_active: bit(3),
        is_online: bit(4),
        party_companion: bit(5),
        has_follow_player: bit(6),
        in_conversation: bit(7),
        chat_arrival_active: bit(8),
        active_trade: bit(9),
        active_negotiation: bit(10),
        is_dead: bit(11),
        state_dead: bit(12),
        state_hits: bit(13),
        state_casts: bit(14),
        plan: plan.to_string(),
    })
}

pub fn reaction_eligible(input: &ReactionActorInput) -> bool {
    if !input.id.is_finite() || input.id == 0.0 || input.name.is_empty() {
        return false;
    }
    if !input.has_actor {
        return input.phase == "cold"
            && matches!(input.activity.as_str(), "hunting" | "resting" | "grouped")
            && input.hp.is_finite()
            && input.hp > 0.0
            && !input.has_travel;
    }
    (input.bot_session || input.account_id.starts_with("bot_"))
        && input.ai_active
        && input.is_online
        && !input.party_companion
        && !input.has_follow_player
        && !input.in_conversation
        && !input.chat_arrival_active
        && !input.active_trade
        && !input.active_negotiation
        && !input.is_dead
        && !input.state_dead
        && !input.state_hits
        && !input.state_casts
        && matches!(input.plan.as_str(), "resting" | "hunting" | "shopping")
}

pub fn reaction_nearby(ax: f64, ay: f64, az: f64, bx: f64, by: f64, bz: f64) -> bool {
    if !(ax.is_finite()
        && ay.is_finite()
        && az.is_finite()
        && bx.is_finite()
        && by.is_finite()
        && bz.is_finite())
    {
        return false;
    }
    (az - bz).abs() <= 256.0 && (ax - bx).hypot(ay - by) <= REACTION_LOCAL_RANGE
}

pub fn reaction_local_topic(key: &str) -> Option<&'static str> {
    match key {
        "npc-gear-purchased" | "market-gear-purchased" => Some("gear"),
        "shots-too-expensive" => Some("price"),
        "rest" => Some("rest"),
        "rested" => Some("rested"),
        "victory" => Some("victory"),
        "revived" => Some("revived"),
        _ => None,
    }
}

fn reaction_is_global_topic(topic: &str) -> bool {
    matches!(topic, "death" | "break" | "roads" | "patience" | "company")
}

#[derive(Debug, Clone)]
pub struct ReactionScene {
    pub scene_id: u32,
    pub channel: String,
    pub topic: String,
    pub opener_id: f64,
    pub opener_name: String,
    pub has_source_actor: bool,
    pub started_at: f64,
    pub due_at: f64,
    pub expires_at: f64,
    pub responder_id: Option<f64>,
    pub has_responder_actor: bool,
    pub close_text: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ReactionsEngine {
    global_scene: Option<ReactionScene>,
    local_scenes: Vec<ReactionScene>,
    next_scene_id: u32,
}

#[inline]
fn reaction_delay_ms(rng: f64) -> f64 {
    let clamped = if rng.is_finite() {
        rng.clamp(0.0, 0.999_999_999)
    } else {
        0.0
    };
    2500.0 + (clamped * 3500.0).floor()
}

impl ReactionsEngine {
    pub fn prune(&mut self, now: f64, enabled: bool) -> Vec<u32> {
        let mut removed = Vec::new();
        if let Some(ref g) = self.global_scene {
            if !enabled || g.expires_at <= now {
                removed.push(g.scene_id);
                self.global_scene = None;
            }
        }
        let mut i = self.local_scenes.len();
        while i > 0 {
            i -= 1;
            if !enabled || self.local_scenes[i].expires_at <= now {
                removed.push(self.local_scenes[i].scene_id);
                self.local_scenes.remove(i);
            }
        }
        removed
    }

    pub fn is_busy(
        &mut self,
        source_id: f64,
        now: f64,
        enabled: bool,
        except_scene_id: Option<u32>,
    ) -> (bool, Vec<u32>) {
        let removed = self.prune(now, enabled);
        let matches = |s: &ReactionScene| {
            except_scene_id != Some(s.scene_id)
                && (s.opener_id == source_id || s.responder_id == Some(source_id))
        };
        let busy = self.global_scene.as_ref().is_some_and(matches)
            || self.local_scenes.iter().any(matches);
        (busy, removed)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_scene(
        &mut self,
        channel: &str,
        topic_or_key: &str,
        opener_id: f64,
        opener_name: &str,
        has_source_actor: bool,
        now: f64,
        enabled: bool,
        chance: f64,
        rng_chance: f64,
        rng_delay: f64,
    ) -> (Option<u32>, Vec<u32>) {
        let removed = self.prune(now, enabled);
        if !enabled || !opener_id.is_finite() || opener_id == 0.0 {
            return (None, removed);
        }
        let topic = if channel == "global" {
            if self.global_scene.is_some() || !reaction_is_global_topic(topic_or_key) {
                return (None, removed);
            }
            topic_or_key
        } else if channel == "local" {
            if self.local_scenes.len() >= REACTION_MAX_LOCAL_SCENES {
                return (None, removed);
            }
            let Some(mapped) = reaction_local_topic(topic_or_key) else {
                return (None, removed);
            };
            mapped
        } else {
            return (None, removed);
        };
        let matches = |s: &ReactionScene| s.opener_id == opener_id || s.responder_id == Some(opener_id);
        let busy = self.global_scene.as_ref().is_some_and(matches)
            || self.local_scenes.iter().any(matches);
        if busy || rng_chance >= chance {
            return (None, removed);
        }
        self.next_scene_id = self.next_scene_id.wrapping_add(1).max(1);
        let scene_id = self.next_scene_id;
        let scene = ReactionScene {
            scene_id,
            channel: channel.to_string(),
            topic: topic.to_string(),
            opener_id,
            opener_name: opener_name.to_string(),
            has_source_actor,
            started_at: now,
            due_at: now + reaction_delay_ms(rng_delay),
            expires_at: now + REACTION_RESPONSE_WINDOW_MS,
            responder_id: None,
            has_responder_actor: false,
            close_text: None,
        };
        if channel == "global" {
            self.global_scene = Some(scene);
        } else {
            self.local_scenes.push(scene);
        }
        (Some(scene_id), removed)
    }

    pub fn peek_global(&mut self, now: f64, enabled: bool) -> (Option<ReactionScene>, Vec<u32>) {
        let removed = self.prune(now, enabled);
        (self.global_scene.clone(), removed)
    }

    pub fn clear_global(&mut self) -> Option<u32> {
        self.global_scene.take().map(|s| s.scene_id)
    }

    pub fn commit_global_reply(
        &mut self,
        scene_id: u32,
        responder_id: f64,
        has_responder_actor: bool,
        close_text: String,
        now: f64,
        keep_open: bool,
        rng_delay: f64,
    ) -> Option<u32> {
        let Some(ref mut scene) = self.global_scene else {
            return None;
        };
        if scene.scene_id != scene_id {
            return None;
        }
        if keep_open {
            scene.responder_id = Some(responder_id);
            scene.has_responder_actor = has_responder_actor;
            scene.close_text = Some(close_text);
            scene.due_at = now + reaction_delay_ms(rng_delay);
            scene.expires_at = now + REACTION_RESPONSE_WINDOW_MS;
            None
        } else {
            self.global_scene.take().map(|s| s.scene_id)
        }
    }

    pub fn list_local(&mut self, now: f64, enabled: bool) -> (Vec<ReactionScene>, Vec<u32>) {
        let removed = self.prune(now, enabled);
        let mut out = self.local_scenes.clone();
        out.reverse();
        (out, removed)
    }

    pub fn remove_local(&mut self, scene_id: u32) -> bool {
        if let Some(pos) = self.local_scenes.iter().position(|s| s.scene_id == scene_id) {
            self.local_scenes.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn commit_local_reply(
        &mut self,
        scene_id: u32,
        responder_id: f64,
        close_text: String,
        now: f64,
        keep_open: bool,
        rng_delay: f64,
    ) -> bool {
        let Some(pos) = self.local_scenes.iter().position(|s| s.scene_id == scene_id) else {
            return false;
        };
        if keep_open {
            let scene = &mut self.local_scenes[pos];
            scene.responder_id = Some(responder_id);
            scene.has_responder_actor = true;
            scene.close_text = Some(close_text);
            scene.due_at = now + reaction_delay_ms(rng_delay);
            scene.expires_at = now + REACTION_RESPONSE_WINDOW_MS;
            false
        } else {
            self.local_scenes.remove(pos);
            true
        }
    }

    pub fn cancel(&mut self, source_id: f64) -> Vec<u32> {
        let mut removed = Vec::new();
        let matches = |s: &ReactionScene| s.opener_id == source_id || s.responder_id == Some(source_id);
        if let Some(ref g) = self.global_scene {
            if matches(g) {
                removed.push(g.scene_id);
                self.global_scene = None;
            }
        }
        let mut i = self.local_scenes.len();
        while i > 0 {
            i -= 1;
            if matches(&self.local_scenes[i]) {
                removed.push(self.local_scenes[i].scene_id);
                self.local_scenes.remove(i);
            }
        }
        removed
    }

    pub fn snapshot(&mut self, now: f64, enabled: bool) -> (bool, u32, Vec<u32>) {
        let removed = self.prune(now, enabled);
        (self.global_scene.is_some(), self.local_scenes.len() as u32, removed)
    }

    pub fn reset(&mut self) {
        self.global_scene = None;
        self.local_scenes.clear();
    }
}

// ---------------------------------------------------------------------------
// 4. Clan Chat (`BotClanChat`)
// ---------------------------------------------------------------------------

pub const CLAN_DEATH_WINDOW_MS: f64 = 20.0 * 60_000.0;
pub const CLAN_EVENT_COOLDOWN_MS: f64 = 10.0 * 60_000.0;
pub const CLAN_QUEUE_TTL_MS: f64 = 2.0 * 60_000.0;
pub const CLAN_MAX_CLANS: usize = 64;
pub const CLAN_MAX_PENDING: usize = 12;
pub const CLAN_HISTORY_LIMIT: usize = 4096;

pub fn clan_sanitize_item_name(raw: Option<&str>, is_routine: bool) -> String {
    if is_routine {
        return String::new();
    }
    let Some(s) = raw else {
        return String::new();
    };
    let collapsed = collapse_ws_truncate(s, 128);
    if collapsed.is_empty() {
        return String::new();
    }
    if collapsed.chars().any(|c| c == '{' || c == '}' || c == '_') {
        return String::new();
    }
    let lower = collapsed.to_lowercase();
    if let Some(rest) = lower.strip_prefix("material ").or_else(|| lower.strip_prefix("item ")) {
        let rest_trimmed = rest.trim();
        if !rest_trimmed.is_empty() && rest_trimmed.chars().all(|c| c.is_ascii_digit()) {
            return String::new();
        }
    }
    collapsed
}

#[derive(Debug, Clone)]
pub struct ClanGoalPlan {
    pub ok: bool,
    pub topic: String,
    pub event_key: String,
    pub goal_key: String,
    pub item: Option<String>,
    pub level: Option<f64>,
}

pub fn clan_plan_goal(
    goal_type: Option<&str>,
    item_id: Option<f64>,
    item_name: Option<&str>,
    level: Option<f64>,
    source_level: f64,
    prev_goal_type: Option<&str>,
    prev_item_id: Option<f64>,
    prev_item_name: Option<&str>,
    prev_level: Option<f64>,
    is_routine: bool,
    prev_is_routine: bool,
    sanitized_item: &str,
) -> ClanGoalPlan {
    let key = clan_goal_key(goal_type, item_id, item_name, level, is_routine);
    let prev_key = clan_goal_key(prev_goal_type, prev_item_id, prev_item_name, prev_level, prev_is_routine);
    if key.is_empty() || key == prev_key {
        return ClanGoalPlan {
            ok: false,
            topic: String::new(),
            event_key: String::new(),
            goal_key: String::new(),
            item: None,
            level: None,
        };
    }
    let gt = goal_type.unwrap_or("");
    if gt == "upgrade_gear" || gt == "buy_craft_material" {
        if sanitized_item.is_empty() {
            return ClanGoalPlan {
                ok: false,
                topic: String::new(),
                event_key: String::new(),
                goal_key: String::new(),
                item: None,
                level: None,
            };
        }
        return ClanGoalPlan {
            ok: true,
            topic: if gt == "upgrade_gear" {
                "goal_gear".to_string()
            } else {
                "goal_material".to_string()
            },
            event_key: format!("goal:{key}"),
            goal_key: key,
            item: Some(sanitized_item.to_string()),
            level: None,
        };
    }
    if gt == "earn_adena" {
        return ClanGoalPlan {
            ok: true,
            topic: "goal_adena".to_string(),
            event_key: format!("goal:{key}"),
            goal_key: key,
            item: None,
            level: None,
        };
    }
    let Some(lvl) = level.filter(|v| v.is_finite() && v.fract() == 0.0) else {
        return ClanGoalPlan {
            ok: false,
            topic: String::new(),
            event_key: String::new(),
            goal_key: String::new(),
            item: None,
            level: None,
        };
    };
    let src_lvl = if source_level.is_finite() { source_level } else { 0.0 };
    if lvl <= src_lvl {
        return ClanGoalPlan {
            ok: false,
            topic: String::new(),
            event_key: String::new(),
            goal_key: String::new(),
            item: None,
            level: None,
        };
    }
    ClanGoalPlan {
        ok: true,
        topic: "goal_level".to_string(),
        event_key: format!("goal:{key}"),
        goal_key: key,
        item: None,
        level: Some(lvl),
    }
}

pub fn clan_pick_weighted_indices(weights: &[f64], rng_count: f64, rng_picks: &[f64]) -> Vec<u32> {
    if weights.is_empty() {
        return Vec::new();
    }
    let count = weights
        .len()
        .min(2 + (rng_count.clamp(0.0, 0.999_999_999) * 4.0).floor() as usize);
    let mut pool: Vec<(u32, f64)> = weights
        .iter()
        .enumerate()
        .map(|(i, &w)| (i as u32, if w.is_finite() && w > 0.0 { w } else { 0.0 }))
        .collect();
    let mut out = Vec::with_capacity(count);
    for step in 0..count {
        let total: f64 = pool.iter().map(|&(_, w)| w).sum();
        let r = rng_picks
            .get(step)
            .copied()
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
            .clamp(0.0, 0.999_999_999);
        let chosen_pos = if total <= 0.0 {
            ((r * pool.len() as f64).floor() as usize).min(pool.len() - 1)
        } else {
            let mut acc = 0.0;
            let threshold = r * total;
            let mut idx = pool.len() - 1;
            for (pos, &(_, w)) in pool.iter().enumerate() {
                acc += w;
                if acc > threshold {
                    idx = pos;
                    break;
                }
            }
            idx
        };
        out.push(pool[chosen_pos].0);
        pool.remove(chosen_pos);
    }
    out
}

pub fn clan_goal_key(
    goal_type: Option<&str>,
    item_id: Option<f64>,
    item_name: Option<&str>,
    level: Option<f64>,
    is_routine: bool,
) -> String {
    if is_routine {
        return String::new();
    }
    match goal_type.unwrap_or("") {
        "upgrade_gear" | "buy_craft_material" => {
            let suffix = if let Some(id) = item_id.filter(|v| v.is_finite() && *v != 0.0) {
                format_js_num(id)
            } else {
                item_name.unwrap_or("").to_string()
            };
            format!("{}:{suffix}", goal_type.unwrap_or(""))
        }
        "progress_level" => {
            let suffix = level
                .filter(|v| v.is_finite() && *v != 0.0)
                .map(format_js_num)
                .unwrap_or_default();
            format!("progress_level:{suffix}")
        }
        "earn_adena" => "earn_adena".to_string(),
        _ => String::new(),
    }
}

fn format_js_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 9_007_199_254_740_991.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

#[derive(Debug, Clone)]
pub struct ClanJoinState {
    pub newcomer_id: f64,
    pub name: String,
    pub replies: VecDeque<f64>,
    pub texts: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ClanHelpState {
    pub helper_id: f64,
    pub requester_id: f64,
    pub party_id: String,
    pub clan_id: f64,
}

#[derive(Debug, Clone)]
pub struct ClanTaskState {
    pub party_id: String,
    pub clan_id: f64,
    pub goal_key: String,
    pub members: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct ClanQueueEntry {
    pub seq: u32,
    pub source_id: f64,
    pub topic: String,
    pub values_item: Option<String>,
    pub values_level: Option<f64>,
    pub values_name: Option<String>,
    pub key: String,
    pub at: f64,
    pub goal: Option<String>,
    pub join: Option<ClanJoinState>,
    pub help: Option<ClanHelpState>,
    pub task: Option<ClanTaskState>,
}

#[derive(Debug, Clone)]
struct ClanQueue {
    pending: VecDeque<ClanQueueEntry>,
    next_at: f64,
}

#[derive(Debug, Clone)]
struct DeathMark {
    token: String,
    at: f64,
}

#[derive(Debug, Clone, Default)]
pub struct ClanChatEngine {
    queue_order: VecDeque<i64>,
    queues: HashMap<i64, ClanQueue>,
    in_flight: HashMap<u32, ClanQueueEntry>,
    history_order: VecDeque<String>,
    history: HashMap<String, f64>,
    death_order: VecDeque<i64>,
    deaths: HashMap<i64, Vec<DeathMark>>,
    next_flush_at: f64,
    next_seq: u32,
}

impl ClanChatEngine {
    fn set_history(&mut self, key: String, now: f64) {
        if !self.history.contains_key(&key) {
            while self.history.len() >= CLAN_HISTORY_LIMIT {
                if let Some(oldest) = self.history_order.pop_front() {
                    self.history.remove(&oldest);
                } else {
                    break;
                }
            }
            self.history_order.push_back(key.clone());
        }
        self.history.insert(key, now);
    }

    fn set_deaths(&mut self, char_id: i64, list: Vec<DeathMark>) {
        if !self.deaths.contains_key(&char_id) {
            while self.deaths.len() >= CLAN_HISTORY_LIMIT {
                if let Some(oldest) = self.death_order.pop_front() {
                    self.deaths.remove(&oldest);
                } else {
                    break;
                }
            }
            self.death_order.push_back(char_id);
        }
        self.deaths.insert(char_id, list);
    }

    pub fn enqueue(
        &mut self,
        clan_id: i64,
        source_id: f64,
        topic: String,
        values_item: Option<String>,
        values_level: Option<f64>,
        values_name: Option<String>,
        event_key: &str,
        now: f64,
        goal: Option<String>,
        join: Option<ClanJoinState>,
        help: Option<ClanHelpState>,
        task: Option<ClanTaskState>,
    ) -> (Option<u32>, Vec<u32>) {
        if clan_id <= 0 || !source_id.is_finite() || source_id <= 0.0 {
            return (None, Vec::new());
        }
        let source_i = source_id as i64;
        let key = format!("{clan_id}:{source_i}:{event_key}");
        if let Some(&last_at) = self.history.get(&key) {
            if now - last_at < CLAN_EVENT_COOLDOWN_MS {
                return (None, Vec::new());
            }
        }

        let mut removed_seqs = Vec::new();
        if let Some(q) = self.queues.get(&clan_id) {
            if q.pending.iter().any(|e| e.key == key) || q.pending.len() >= CLAN_MAX_PENDING {
                return (None, Vec::new());
            }
        }

        if !self.queues.contains_key(&clan_id) {
            while self.queues.len() >= CLAN_MAX_CLANS {
                if let Some(oldest_clan) = self.queue_order.pop_front() {
                    if let Some(evicted) = self.queues.remove(&oldest_clan) {
                        for e in evicted.pending {
                            removed_seqs.push(e.seq);
                        }
                    }
                } else {
                    break;
                }
            }
            self.queue_order.push_back(clan_id);
            self.queues.insert(
                clan_id,
                ClanQueue {
                    pending: VecDeque::new(),
                    next_at: 0.0,
                },
            );
        }

        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        let seq = self.next_seq;
        let entry = ClanQueueEntry {
            seq,
            source_id,
            topic,
            values_item,
            values_level,
            values_name,
            key: key.clone(),
            at: now,
            goal: goal.clone(),
            join,
            help,
            task,
        };

        if let Some(q) = self.queues.get_mut(&clan_id) {
            if goal.is_some() {
                let mut kept = VecDeque::with_capacity(q.pending.len());
                while let Some(existing) = q.pending.pop_front() {
                    if existing.goal.is_some() && existing.source_id == source_id {
                        removed_seqs.push(existing.seq);
                    } else {
                        kept.push_back(existing);
                    }
                }
                q.pending = kept;
            }
            q.pending.push_back(entry);
        }
        self.set_history(key, now);
        (Some(seq), removed_seqs)
    }

    pub fn record_death(&mut self, char_id: i64, token: &str, now: f64) -> bool {
        if char_id <= 0 || token.is_empty() {
            return false;
        }
        let mut previous: Vec<DeathMark> = self
            .deaths
            .get(&char_id)
            .map(|v| {
                v.iter()
                    .filter(|e| now - e.at < CLAN_DEATH_WINDOW_MS)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if previous.iter().any(|e| e.token == token) {
            return false;
        }
        previous.push(DeathMark {
            token: token.to_string(),
            at: now,
        });
        if previous.len() > 12 {
            previous.drain(0..previous.len() - 12);
        }
        let triggered = previous.len() >= 3;
        self.set_deaths(char_id, previous);
        triggered
    }

    pub fn should_flush(&mut self, now: f64, immediate: bool, enabled: bool) -> (bool, Vec<i64>, Vec<u32>) {
        if !immediate && now < self.next_flush_at {
            return (false, Vec::new(), Vec::new());
        }
        self.next_flush_at = now + 1000.0;
        if !enabled {
            let mut cleared = Vec::new();
            for q in self.queues.values() {
                for e in &q.pending {
                    cleared.push(e.seq);
                }
            }
            self.queues.clear();
            self.queue_order.clear();
            return (false, Vec::new(), cleared);
        }
        let clan_ids: Vec<i64> = self
            .queue_order
            .iter()
            .copied()
            .filter(|cid| self.queues.get(cid).is_some_and(|q| now >= q.next_at))
            .collect();
        (true, clan_ids, Vec::new())
    }

    pub fn pop_entry(&mut self, clan_id: i64, now: f64) -> (Option<ClanQueueEntry>, Vec<u32>) {
        let mut expired = Vec::new();
        let Some(q) = self.queues.get_mut(&clan_id) else {
            return (None, expired);
        };
        while let Some(entry) = q.pending.pop_front() {
            if now - entry.at >= CLAN_QUEUE_TTL_MS {
                expired.push(entry.seq);
                continue;
            }
            if self.in_flight.len() >= CLAN_MAX_CLANS * CLAN_MAX_PENDING {
                self.in_flight.clear();
            }
            self.in_flight.insert(entry.seq, entry.clone());
            return (Some(entry), expired);
        }
        (None, expired)
    }

    pub fn finish_in_flight(
        &mut self,
        clan_id: i64,
        seq: u32,
        remaining_replies: Option<Vec<f64>>,
        delivered: bool,
        text: Option<String>,
        min_interval_ms: f64,
        rng: f64,
        now: f64,
    ) -> bool {
        let Some(mut entry) = self.in_flight.remove(&seq) else {
            return false;
        };
        if let Some(replies) = remaining_replies {
            if let Some(ref mut join) = entry.join {
                join.replies = VecDeque::from(replies);
            }
        }
        self.finish_entry(clan_id, entry, delivered, text, min_interval_ms, rng, now)
    }

    pub fn drop_in_flight(&mut self, seq: u32) {
        self.in_flight.remove(&seq);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn finish_entry(
        &mut self,
        clan_id: i64,
        mut entry: ClanQueueEntry,
        delivered: bool,
        text: Option<String>,
        min_interval_ms: f64,
        rng: f64,
        now: f64,
    ) -> bool {
        let Some(q) = self.queues.get_mut(&clan_id) else {
            return false;
        };
        if !delivered {
            return false;
        }
        q.next_at = now + min_interval_ms;
        if let Some(ref mut join) = entry.join {
            if !join.replies.is_empty() {
                if entry.topic == "joined" {
                    entry.at = now;
                }
                if let Some(t) = text {
                    join.texts.push(t);
                }
                entry.topic = "welcome".to_string();
                entry.values_name = Some(join.name.clone());
                entry.values_item = None;
                entry.values_level = None;
                q.pending.push_front(entry);
                let clamped = if rng.is_finite() {
                    rng.clamp(0.0, 0.999_999_999)
                } else {
                    0.0
                };
                q.next_at = now + 4000.0 + (clamped * 4001.0).floor();
                return true;
            }
        }
        false
    }

    pub fn prune_queue(&mut self, clan_id: i64, now: f64) {
        let should_remove = self
            .queues
            .get(&clan_id)
            .is_some_and(|q| q.pending.is_empty() && now >= q.next_at);
        if should_remove {
            self.queues.remove(&clan_id);
            self.queue_order.retain(|&id| id != clan_id);
        }
    }

    pub fn snapshot(&self) -> (u32, u32, u32, u32) {
        let pending: usize = self.queues.values().map(|q| q.pending.len()).sum();
        (
            self.queues.len() as u32,
            pending as u32,
            self.history.len() as u32,
            self.deaths.len() as u32,
        )
    }

    pub fn reset(&mut self) {
        self.queue_order.clear();
        self.queues.clear();
        self.in_flight.clear();
        self.history_order.clear();
        self.history.clear();
        self.death_order.clear();
        self.deaths.clear();
        self.next_flush_at = 0.0;
    }
}

// ---------------------------------------------------------------------------
// 5. Dialogue Knowledge (`BotDialogueKnowledge`)
// ---------------------------------------------------------------------------

pub const KNOWLEDGE_PAGE_SIZE: usize = 6;
pub const KNOWLEDGE_GROUNDING_PROMPT: &str = "Server facts override earlier conversation. Clan and party membership are separate. Read inventory for items in your bag. Use equipment for worn items and never guess grade (none means no-grade). Read relationships for how you know a named character; relationship is only the speaker. Partial memory cannot rule out past encounters. Never mention runtime, snapshots, off-screen, cold/hot state or tools in character.";

pub fn knowledge_remote_actions() -> &'static [&'static str] {
    &["inspect_self", "lookup_game", "find_item_sources", "recall_event"]
}

pub fn knowledge_actions() -> &'static [&'static str] {
    &[
        "inspect_self",
        "lookup_game",
        "find_item_sources",
        "recall_event",
        "look_around",
    ]
}

pub fn knowledge_topics() -> &'static [&'static str] {
    &[
        "inventory",
        "equipment",
        "skills",
        "party",
        "goals",
        "relationship",
        "relationships",
        "recent_events",
        "clan",
        "clan_history",
        "items",
        "item",
        "item_sources",
        "npcs",
        "npc",
        "recipes",
        "recipe",
        "skill",
    ]
}

pub fn knowledge_descriptors() -> &'static [(&'static str, &'static str)] {
    &[
        (
            "inspect_self",
            "Read inventory, equipment, skills, party, goals (progress/blockers), clan (role/goal/task), recent_events or clan_history. relationship is the speaker; relationships takes a character name or friends/enemies in query. Empty query shows all equipment.",
        ),
        (
            "find_item_sources",
            "Find actual drop/spoil mobs for an English item name in query, or its entityId. No preliminary item search is needed for an exact name.",
        ),
        (
            "recall_event",
            "Recall recorded PvP, raids, drops, trades or shared encounters. query is a short keyword or canonical name.",
        ),
        (
            "lookup_game",
            "Search C4 items/npcs/skills by English name; read item, item_sources, npc, skill, recipes (product ID), recipe (recipe ID). Catalog locations are possible spawns, not live sightings.",
        ),
        (
            "look_around",
            "Read visible nearby people, mobs and confirmed threats from your current position. No arguments.",
        ),
    ]
}

#[derive(Debug, Clone)]
pub struct PagedIndices {
    pub page: u32,
    pub total: u32,
    pub has_more: bool,
    pub indices: Vec<u32>,
}

pub fn page_indices(keys: &[(String, String)], query: Option<&str>, page: Option<f64>) -> PagedIndices {
    let needle = query.unwrap_or("").trim().to_lowercase();
    let mut selected: Vec<u32> = Vec::new();
    for (idx, (name, id_str)) in keys.iter().enumerate() {
        if needle.is_empty() || name.to_lowercase().contains(&needle) || id_str == &needle {
            selected.push(idx as u32);
        }
    }
    let raw_page = page.filter(|v| v.is_finite() && *v != 0.0).unwrap_or(1.0);
    let current = (raw_page.floor().max(1.0).min(1000.0)) as usize;
    let total = selected.len();
    let start = (current - 1) * KNOWLEDGE_PAGE_SIZE;
    let end = (current * KNOWLEDGE_PAGE_SIZE).min(total);
    let indices = if start < total {
        selected[start..end].to_vec()
    } else {
        Vec::new()
    };
    PagedIndices {
        page: current as u32,
        total: total as u32,
        has_more: current * KNOWLEDGE_PAGE_SIZE < total,
        indices,
    }
}

#[derive(Debug, Clone)]
pub struct EquipmentRowKey {
    pub name: String,
    pub id_str: String,
    pub slot: Option<f64>,
    pub kind: String,
}

pub fn equipment_page_indices(
    rows: &[EquipmentRowKey],
    query: Option<&str>,
    page: Option<f64>,
) -> (u32, PagedIndices) {
    let raw_q = query.unwrap_or("").trim();
    let mut needle = raw_q.to_lowercase();
    loop {
        let mut stripped = false;
        for prefix in ["my", "your", "current", "equipped", "worn"] {
            if let Some(after) = needle.strip_prefix(prefix) {
                if after.starts_with(char::is_whitespace) {
                    needle = after.trim_start().to_string();
                    stripped = true;
                    break;
                }
            }
        }
        if !stripped {
            break;
        }
    }
    let generic = matches!(
        needle.as_str(),
        "" | "gear" | "equipment" | "loadout" | "items" | "all"
    );
    let kind_filter = match needle.as_str() {
        "weapon" | "weapons" => Some("weapon"),
        "armor" | "armour" | "clothes" => Some("armor"),
        _ => None,
    };

    let mut filtered_indices: Vec<usize> = (0..rows.len())
        .filter(|&i| {
            let row = &rows[i];
            let slot = row.slot.filter(|v| v.is_finite()).map(|v| v as i64);
            match kind_filter {
                Some("weapon") => {
                    matches!(slot, Some(7 | 14)) || row.kind.starts_with("Weapon.")
                }
                Some("armor") => {
                    row.kind.starts_with("Armor.")
                        || matches!(slot, Some(6 | 8 | 9 | 10 | 11 | 12 | 15))
                }
                _ => true,
            }
        })
        .collect();

    const ORDER: [i64; 14] = [7, 14, 10, 15, 11, 8, 6, 9, 12, 3, 1, 2, 4, 5];
    let priority = |idx: usize| -> usize {
        let slot = rows[idx].slot.filter(|v| v.is_finite()).map(|v| v as i64);
        slot.and_then(|s| ORDER.iter().position(|&o| o == s))
            .unwrap_or(99)
    };
    filtered_indices.sort_by_key(|&idx| priority(idx));

    let effective_query = if generic || kind_filter.is_some() {
        ""
    } else {
        raw_q
    };
    let keys: Vec<(String, String)> = filtered_indices
        .iter()
        .map(|&i| (rows[i].name.clone(), rows[i].id_str.clone()))
        .collect();
    let mut paged = page_indices(&keys, Some(effective_query), page);
    paged.indices = paged
        .indices
        .into_iter()
        .map(|pos| filtered_indices[pos as usize] as u32)
        .collect();
    (rows.len() as u32, paged)
}

#[inline]
fn is_word_char_ascii(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn contains_ascii_word(haystack_lower: &str, word: &str) -> bool {
    let bytes = haystack_lower.as_bytes();
    let wbytes = word.as_bytes();
    if wbytes.is_empty() || bytes.len() < wbytes.len() {
        return false;
    }
    let mut i = 0usize;
    while i + wbytes.len() <= bytes.len() {
        if &bytes[i..i + wbytes.len()] == wbytes {
            let left_ok = i == 0 || !is_word_char_ascii(bytes[i - 1]);
            let right_ok =
                i + wbytes.len() == bytes.len() || !is_word_char_ascii(bytes[i + wbytes.len()]);
            if left_ok && right_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn contains_any_ascii_word(lower: &str, words: &[&str]) -> bool {
    words.iter().any(|w| contains_ascii_word(lower, w))
}

pub fn wants_equipment(text: &str) -> bool {
    let lower = text.to_lowercase();
    if contains_any_ascii_word(
        &lower,
        &[
            "gear",
            "equipment",
            "loadout",
            "wear",
            "wearing",
            "equipped",
            "weapon",
            "armor",
            "armour",
            "grade",
        ],
    ) {
        return true;
    }
    ["шмот", "экип", "оруж", "брон", "грейд"]
        .iter()
        .any(|sub| lower.contains(sub))
}

pub fn wants_relationships(text: &str) -> bool {
    let lower = text.to_lowercase();
    if contains_any_ascii_word(
        &lower,
        &[
            "friend",
            "friends",
            "enemy",
            "enemies",
            "rival",
            "rivals",
            "acquaintances",
            "know anyone",
        ],
    ) {
        return true;
    }
    ["друз", "други", "враг", "знаком"]
        .iter()
        .any(|sub| lower.contains(sub))
}

pub fn is_equipment_followup(text: &str, recent_player_turns: &[String]) -> bool {
    let trimmed = text.trim().to_lowercase();
    let starts_followup = ["is it", "is that", "are they", "are those", "what about", "and it", "and that", "and them"]
        .iter()
        .any(|prefix| {
            trimmed.strip_prefix(prefix).is_some_and(|rest| {
                rest.is_empty() || !rest.as_bytes()[0].is_ascii_alphanumeric() && rest.as_bytes()[0] != b'_'
            })
        });
    starts_followup && recent_player_turns.iter().rev().take(4).any(|t| wants_equipment(t))
}

// ---------------------------------------------------------------------------
// Question NLU (`readForQuestion`) & Combat NLP
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadDecision {
    pub action: &'static str,
    pub topic: Option<&'static str>,
    pub query: Option<String>,
    pub direct_answer: bool,
    pub answer_only: bool,
}

#[inline]
fn is_ident_char(ch: char) -> bool {
    ch.is_alphabetic() || ch.is_ascii_digit() || ch == '_' || ch == '\'' || ch == '-'
}

fn strip_addressee_prefix(text: &str) -> &str {
    let trimmed = text.trim();
    let mut count = 0usize;
    let mut comma_byte = None;
    for (idx, ch) in trimmed.char_indices() {
        if ch == ',' && count >= 1 && count <= 24 {
            comma_byte = Some(idx);
            break;
        }
        if !is_ident_char(ch) || count >= 24 {
            break;
        }
        count += 1;
    }
    if let Some(cidx) = comma_byte {
        let after = &trimmed[cidx + 1..];
        let after_ws = after.trim_start();
        if after_ws.len() < after.len() {
            return after_ws;
        }
    }
    trimmed
}

#[inline]
fn find_ascii_ci(haystack: &str, needle: &str, start: usize) -> Option<usize> {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || start > hb.len() || hb.len() - start < nb.len() {
        return None;
    }
    let mut i = start;
    while i + nb.len() <= hb.len() {
        if haystack.is_char_boundary(i) && hb[i..i + nb.len()].eq_ignore_ascii_case(nb) {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn starts_with_word_ci<'a>(s: &'a str, word: &str) -> Option<&'a str> {
    let sb = s.as_bytes();
    let wb = word.as_bytes();
    if sb.len() < wb.len() || !s.is_char_boundary(wb.len()) {
        return None;
    }
    if !sb[..wb.len()].eq_ignore_ascii_case(wb) {
        return None;
    }
    let rest = &s[wb.len()..];
    if rest.is_empty() || !is_word_char_ascii(rest.as_bytes()[0]) {
        Some(rest)
    } else {
        None
    }
}

fn skip_spaces(s: &str) -> Option<&str> {
    let trimmed = s.trim_start();
    if trimmed.len() < s.len() {
        Some(trimmed)
    } else {
        None
    }
}

fn matches_world_command_at(segment: &str) -> bool {
    let mut cur = segment;
    for modal in ["can", "could", "would", "will"] {
        if let Some(after_modal) = starts_with_word_ci(cur, modal) {
            if let Some(s1) = skip_spaces(after_modal) {
                if let Some(after_you) = starts_with_word_ci(s1, "you") {
                    if let Some(s2) = skip_spaces(after_you) {
                        cur = if let Some(after_also) = starts_with_word_ci(s2, "also") {
                            skip_spaces(after_also).unwrap_or("")
                        } else {
                            s2
                        };
                    }
                }
            }
            break;
        }
    }
    if let Some(after_please) = starts_with_word_ci(cur, "please") {
        if let Some(s) = skip_spaces(after_please) {
            cur = s;
        }
    }
    const VERBS: &[&str] = &[
        "attack", "equip", "buy", "sell", "bring", "follow", "invite", "move", "kill", "heal",
        "buff", "trade", "stay", "come", "pick up",
    ];
    VERBS.iter().any(|v| starts_with_word_ci(cur, v).is_some())
}

pub fn matches_world_command(text: &str) -> bool {
    let bytes = text.as_bytes();
    if matches_world_command_at(text) {
        return true;
    }
    for (idx, ch) in text.char_indices() {
        if matches!(ch, '.' | '!' | '?' | ',' | ';') {
            if let Some(rest) = skip_spaces(&text[idx + ch.len_utf8()..]) {
                if matches_world_command_at(rest) {
                    return true;
                }
            }
        }
        if idx > 0 && is_word_char_ascii(bytes[idx - 1]) {
            continue;
        }
        let slice = &text[idx..];
        for conj in ["and", "then"] {
            if let Some(after) = starts_with_word_ci(slice, conj) {
                if let Some(rest) = skip_spaces(after) {
                    if matches_world_command_at(rest) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn contains_cyrillic_prefix(text: &str, prefixes: &[&str], whole_word: bool) -> bool {
    let lower = text.to_lowercase();
    let chars: Vec<(usize, char)> = lower.char_indices().collect();
    for (ci, &(byte_idx, _)) in chars.iter().enumerate() {
        if ci > 0 && chars[ci - 1].1.is_alphabetic() {
            continue;
        }
        let slice = &lower[byte_idx..];
        for p in prefixes {
            if let Some(after) = slice.strip_prefix(p) {
                if !whole_word || !after.chars().next().is_some_and(char::is_alphabetic) {
                    return true;
                }
            }
        }
    }
    false
}

fn contains_ascii_prefix_word(lower: &str, prefixes: &[&str]) -> bool {
    let bytes = lower.as_bytes();
    for (i, _) in bytes.iter().enumerate() {
        if i > 0 && is_word_char_ascii(bytes[i - 1]) {
            continue;
        }
        for p in prefixes {
            if bytes[i..].starts_with(p.as_bytes()) {
                return true;
            }
        }
    }
    false
}

pub fn has_raid_word(text: &str) -> bool {
    let lower = text.to_lowercase();
    contains_any_ascii_word(&lower, &["raid", "raids", "boss", "bosses"])
        || contains_cyrillic_prefix(&lower, &["рейд", "босс"], false)
}

pub fn has_pvp_word(text: &str) -> bool {
    let lower = text.to_lowercase();
    contains_any_ascii_word(&lower, &["pvp", "pk"])
        || contains_ascii_prefix_word(&lower, &["gank", "skirmish", "duel"])
        || contains_cyrillic_prefix(&lower, &["пвп", "пк", "дрались"], true)
        || contains_cyrillic_prefix(&lower, &["ганк", "дуэл", "подрал"], false)
}

fn is_generic_combat_word(word: &str) -> bool {
    let lower = word.to_lowercase();
    if matches!(
        lower.as_str(),
        "raid"
            | "raids"
            | "boss"
            | "bosses"
            | "pvp"
            | "pk"
            | "fight"
            | "fights"
            | "battle"
            | "skirmish"
            | "gank"
            | "duel"
            | "latest"
            | "last"
            | "recent"
            | "today"
            | "today's"
            | "today’s"
            | "yesterday"
            | "yesterday's"
            | "yesterday’s"
            | "бой"
            | "битва"
            | "пвп"
            | "пк"
    ) {
        return true;
    }
    [
        "рейд",
        "босс",
        "ганк",
        "дуэл",
        "последн",
        "недавн",
        "вчера",
        "сегодня",
    ]
    .iter()
    .any(|p| lower.starts_with(p))
}

pub fn combat_query(query: &str) -> String {
    let mut words: Vec<&str> = query
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '.' | '!' | '?'))
        .filter(|w| !w.is_empty())
        .collect();
    let is_mod = |w: &str| {
        is_generic_combat_word(w)
            || matches!(
                w.to_lowercase().as_str(),
                "with" | "against" | "on" | "the" | "me" | "us"
            )
    };
    while words.first().is_some_and(|w| is_mod(w)) {
        words.remove(0);
    }
    while words.last().is_some_and(|w| is_mod(w)) {
        words.pop();
    }
    words.join(" ")
}

pub fn has_latest_combat(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .collect();
    for i in 0..words.len() {
        if matches!(words[i], "last" | "latest")
            || (words[i] == "most" && words.get(i + 1) == Some(&"recent"))
        {
            let mut next = i + if words[i] == "most" { 2 } else { 1 };
            if words.get(next) == Some(&"boss") {
                next += 1;
            }
            if matches!(words.get(next).copied(), Some("raid" | "pvp" | "fight" | "battle" | "duel")) {
                return true;
            }
        }
    }
    false
}

pub fn has_shared_combat(text: &str) -> bool {
    let lower = text.to_lowercase();
    if contains_any_ascii_word(&lower, &["we", "together", "our"]) || lower.contains("with me") {
        return true;
    }
    contains_cyrillic_prefix(&lower, &["мы", "со мной", "наш", "нашего", "нашем", "нашему", "нашим", "наши", "наша", "нашу"], true)
        || contains_cyrillic_prefix(&lower, &["вместе"], false)
}

pub fn asks_about_loot(text: &str) -> bool {
    let lower = text.to_lowercase();
    contains_any_ascii_word(
        &lower,
        &["loot", "reward", "rewards", "drop", "drops", "dropped", "spoil", "spoils"],
    )
}

pub fn asks_about_past(text: &str) -> bool {
    let lower = text.to_lowercase();
    contains_any_ascii_word(
        &lower,
        &["remember", "recall", "last", "previous", "recent", "recently", "ago", "yesterday", "happened", "did", "were"],
    ) || contains_cyrillic_prefix(&lower, &["помн", "вспом", "вчера", "недавн", "прошл"], false)
}

pub fn asks_combat_outcome(text: &str) -> bool {
    if asks_about_loot(text) {
        return false;
    }
    if has_latest_combat(text) {
        return true;
    }
    let lower = text.to_lowercase();
    if [
        "what happened",
        "which side",
        "how did it go",
    ]
    .iter()
    .any(|p| contains_ascii_phrase(&lower, p))
    {
        return true;
    }
    // how did .{1,65} end
    if let Some(pos) = lower.find("how did ") {
        let after = &lower[pos + 8..];
        let end = after.char_indices().nth(69).map(|(b, _)| b).unwrap_or(after.len());
        let window = &after[..end];
        if contains_ascii_word(window, "end") && window.len() > 4 {
            return true;
        }
    }
    // how was ... (raid|pvp|fight|battle|duel)
    for prefix in [
        "how was the ",
        "how was your ",
        "how was our ",
        "how was that ",
        "how was ",
    ] {
        if let Some(pos) = lower.find(prefix) {
            let mut rest = &lower[pos + prefix.len()..];
            for opt in ["last ", "latest "] {
                if let Some(r) = rest.strip_prefix(opt) {
                    rest = r;
                    break;
                }
            }
            if ["raid", "pvp", "fight", "battle", "duel"]
                .iter()
                .any(|w| starts_with_word_ci(rest, w).is_some())
            {
                return true;
            }
        }
    }
    // who (won|lost|retreated|backed off|defeated|killed)
    if let Some(pos) = lower.find("who ") {
        let rest = &lower[pos + 4..];
        if ["won", "lost", "retreated", "backed off", "defeated", "killed"]
            .iter()
            .any(|v| starts_with_word_ci(rest, v).is_some())
        {
            return true;
        }
    }
    // did (you|your group|your party) (win|defeat|beat|kill|finish|retreat|back off|land the kill|get the kill)
    for subj in ["did you ", "did your group ", "did your party "] {
        if let Some(pos) = lower.find(subj) {
            let rest = &lower[pos + subj.len()..];
            if [
                "win",
                "defeat",
                "beat",
                "kill",
                "finish",
                "retreat",
                "back off",
                "land the kill",
                "get the kill",
            ]
            .iter()
            .any(|v| starts_with_word_ci(rest, v).is_some())
            {
                return true;
            }
        }
    }
    // was (he|she|that player) (with|against) (you|us)
    for subj in ["was he ", "was she ", "was that player "] {
        if let Some(pos) = lower.find(subj) {
            let rest = &lower[pos + subj.len()..];
            if ["with you", "with us", "against you", "against us"]
                .iter()
                .any(|p| starts_with_word_ci(rest, p).is_some())
            {
                return true;
            }
        }
    }
    // sharedOutcome
    for subj in ["we ", "our party ", "our group "] {
        if let Some(pos) = lower.find(subj) {
            let rest = &lower[pos + subj.len()..];
            if ["won", "lost", "wiped", "killed", "defeated", "beat", "finished", "retreated"]
                .iter()
                .any(|v| starts_with_word_ci(rest, v).is_some())
            {
                return true;
            }
        }
    }
    for aux in ["did we ", "have we ", "had we ", "did our party ", "have our party ", "had our party ", "did our group ", "have our group ", "had our group "] {
        if let Some(pos) = lower.find(aux) {
            let rest = &lower[pos + aux.len()..];
            if ["win", "lose", "wipe", "kill", "killed", "defeat", "defeated", "beat", "finish", "finished", "retreat", "retreated"]
                .iter()
                .any(|v| starts_with_word_ci(rest, v).is_some())
            {
                return true;
            }
        }
    }
    false
}

fn contains_ascii_phrase(lower: &str, phrase: &str) -> bool {
    let bytes = lower.as_bytes();
    let pbytes = phrase.as_bytes();
    if bytes.len() < pbytes.len() {
        return false;
    }
    let mut i = 0;
    while i + pbytes.len() <= bytes.len() {
        if &bytes[i..i + pbytes.len()] == pbytes {
            let left_ok = i == 0 || !is_word_char_ascii(bytes[i - 1]);
            let right_ok =
                i + pbytes.len() == bytes.len() || !is_word_char_ascii(bytes[i + pbytes.len()]);
            if left_ok && right_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

pub fn read_for_question(message: &str) -> Option<ReadDecision> {
    let text = strip_addressee_prefix(message);
    if matches_world_command(text) {
        return None;
    }
    let lower = text.to_lowercase();
    // 1. Clan opinion
    if [
        "what do you think about your clan",
        "what do you think of your clan",
        "how do you feel about your clan",
        "how do you like your clan",
        "do you like your clan",
    ]
    .iter()
    .any(|p| contains_ascii_phrase(&lower, p))
    {
        return Some(ReadDecision {
            action: "inspect_self",
            topic: Some("clan"),
            query: None,
            direct_answer: false,
            answer_only: true,
        });
    }
    // 2. Known person
    for prefix in [
        "how do you know",
        "how did you know",
        "where did you meet",
        "what's your relationship with",
        "what is your relationship with",
        "are you friends with",
    ] {
        if let Some(after) = starts_with_word_ci(text, prefix) {
            if let Some(rest) = skip_spaces(after) {
                let unquoted = rest.trim_start_matches(|c| c == '"' || c == '\'' || c == '“');
                let end_ident = unquoted
                    .char_indices()
                    .find(|&(_, ch)| !is_ident_char(ch))
                    .map(|(idx, _)| idx)
                    .unwrap_or(unquoted.len());
                if end_ident > 0 {
                    let name = &unquoted[..end_ident];
                    let tail = unquoted[end_ident..].trim_start_matches(|c| c == '"' || c == '\'' || c == '”');
                    if tail.is_empty() || matches!(tail.chars().next(), Some('?' | '.' | '!')) {
                        if !matches!(
                            name.to_lowercase().as_str(),
                            "me" | "him" | "her" | "them" | "that" | "this" | "it"
                        ) {
                            return Some(ReadDecision {
                                action: "inspect_self",
                                topic: Some("relationships"),
                                query: Some(name.to_string()),
                                direct_answer: true,
                                answer_only: false,
                            });
                        }
                    }
                }
            }
        }
    }
    // 3. look_around
    if contains_ascii_phrase(&lower, "look around")
        || [
            "who can you see around",
            "who can you see nearby",
            "who can you see near you",
            "who can you see right now",
            "who can you see here",
            "who do you see around",
            "who do you see nearby",
            "who do you see near you",
            "who do you see right now",
            "who do you see here",
            "what can you see around",
            "what can you see nearby",
            "what can you see near you",
            "what can you see right now",
            "what can you see here",
            "what do you see around",
            "what do you see nearby",
            "what do you see near you",
            "what do you see right now",
            "what do you see here",
            "who's around you",
            "who is around you",
            "who's nearby",
            "who is nearby",
            "what's around you",
            "what is around you",
            "what's nearby",
            "what is nearby",
            "players you can see",
            "players you see",
            "players around you",
            "mobs you can see",
            "mobs you see",
            "mobs around you",
            "danger nearby",
            "danger around you",
            "threat nearby",
            "threat around you",
            "threats nearby",
            "threats around you",
        ]
        .iter()
        .any(|p| contains_ascii_phrase(&lower, p))
    {
        return Some(ReadDecision {
            action: "look_around",
            topic: None,
            query: None,
            direct_answer: true,
            answer_only: false,
        });
    }
    // 4. goals
    if is_goals_question(&lower) {
        return Some(ReadDecision {
            action: "inspect_self",
            topic: Some("goals"),
            query: None,
            direct_answer: true,
            answer_only: false,
        });
    }
    // 5. bag / inventory
    if let Some(q) = extract_bag_query(text, &lower) {
        return Some(ReadDecision {
            action: "inspect_self",
            topic: Some("inventory"),
            query: Some(q),
            direct_answer: true,
            answer_only: false,
        });
    }
    // 6. combat outcome
    let kind = if has_pvp_word(text) {
        Some("pvp")
    } else if has_raid_word(text) {
        Some("raid")
    } else {
        None
    };
    let kind = kind?;
    if !asks_combat_outcome(text) {
        return None;
    }
    let named = extract_combat_named(text, kind);
    let query = match named {
        Some(raw)
            if !matches!(
                raw.to_lowercase().as_str(),
                "me" | "us" | "them" | "you" | "there" | "the" | "anyone"
            ) =>
        {
            combat_query(raw.trim_matches(|c| c == '\'' || c == '"'))
        }
        _ => String::new(),
    };
    Some(ReadDecision {
        action: "recall_event",
        topic: None,
        query: Some(query),
        direct_answer: true,
        answer_only: false,
    })
}

fn is_goals_question(lower: &str) -> bool {
    for prefix in [
        "what are you currently ",
        "what are you right now ",
        "what are you ",
    ] {
        if let Some(pos) = lower.find(prefix) {
            let left_ok = pos == 0 || !is_word_char_ascii(lower.as_bytes()[pos - 1]);
            if left_ok {
                let rest = &lower[pos + prefix.len()..];
                if ["working on", "collecting", "saving for", "crafting"]
                    .iter()
                    .any(|p| starts_with_word_ci(rest, p).is_some())
                {
                    return true;
                }
            }
        }
    }
    if [
        "what's your goal",
        "what's your current goal",
        "what's your personal goal",
        "what is your goal",
        "what is your current goal",
        "what is your personal goal",
        "how far are you on your",
        "how far are you on finishing",
        "how far are you to your",
        "how far are you to finishing",
        "how close are you on your",
        "how close are you on finishing",
        "how close are you to your",
        "how close are you to finishing",
    ]
    .iter()
    .any(|p| contains_ascii_phrase(lower, p))
    {
        return true;
    }
    for prefix in ["how many ", "how much "] {
        if let Some(pos) = lower.find(prefix) {
            if pos == 0 || !is_word_char_ascii(lower.as_bytes()[pos - 1]) {
                let rest = &lower[pos + prefix.len()..];
                let window_len = rest
                    .char_indices()
                    .nth(52)
                    .map(|(b, _)| b)
                    .unwrap_or(rest.len());
                let window = &rest[..window_len];
                if [
                    "do you still need",
                    "are you still missing",
                    "are you missing",
                    "are you still short",
                    "are you short",
                ]
                .iter()
                .any(|p| contains_ascii_phrase(window, p))
                {
                    return true;
                }
            }
        }
    }
    for prefix in [
        "are you currently ",
        "are you ",
        "do you currently ",
        "do you ",
    ] {
        if let Some(pos) = lower.find(prefix) {
            if pos == 0 || !is_word_char_ascii(lower.as_bytes()[pos - 1]) {
                let rest = &lower[pos + prefix.len()..];
                for verb in ["working on ", "collecting on ", "collecting ", "saving up for ", "saving for "] {
                    if let Some(mut after_verb) = rest.strip_prefix(verb) {
                        loop {
                            let mut matched_adj = false;
                            for adj in ["any ", "some ", "new ", "better "] {
                                if let Some(next) = after_verb.strip_prefix(adj) {
                                    after_verb = next;
                                    matched_adj = true;
                                    break;
                                }
                            }
                            if !matched_adj {
                                break;
                            }
                        }
                        if starts_with_word_ci(after_verb, "gear").is_some()
                            || starts_with_word_ci(after_verb, "equipment").is_some()
                        {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

fn extract_bag_query(text: &str, _lower: &str) -> Option<String> {
    let tb = text.as_bytes();
    for prefix in ["do you have ", "have you got "] {
        let mut search_from = 0;
        while let Some(pos) = find_ascii_ci(text, prefix, search_from) {
            search_from = pos + 1;
            if pos > 0 && is_word_char_ascii(tb[pos - 1]) {
                continue;
            }
            let mut rest = text[pos + prefix.len()..].trim_start();
            if let Some(after_any) = starts_with_word_ci(rest, "any") {
                if let Some(trimmed) = skip_spaces(after_any) {
                    rest = trimmed;
                }
            }
            let stop = rest
                .find(|c| matches!(c, '?' | '.' | '!' | ','))
                .unwrap_or(rest.len());
            let bounded = &rest[..stop];
            for container in [" in your backpack", " in your bag", " in your inventory"] {
                if let Some(cpos) = find_ascii_ci(bounded, container, 0) {
                    let after_c = &bounded[cpos + container.len()..];
                    if after_c.is_empty() || !is_word_char_ascii(after_c.as_bytes()[0]) {
                        let candidate = bounded[..cpos].trim();
                        if !candidate.is_empty() && candidate.chars().count() <= 60 {
                            return Some(candidate.to_string());
                        }
                    }
                }
            }
        }
    }
    for prefix in ["how many ", "how much "] {
        let mut search_from = 0;
        while let Some(pos) = find_ascii_ci(text, prefix, search_from) {
            search_from = pos + 1;
            if pos > 0 && is_word_char_ascii(tb[pos - 1]) {
                continue;
            }
            let rest = text[pos + prefix.len()..].trim_start();
            let stop = rest
                .find(|c| matches!(c, '?' | '.' | '!' | ','))
                .unwrap_or(rest.len());
            let bounded = &rest[..stop];
            if let Some(dpos) = find_ascii_ci(bounded, " do you have", 0) {
                let after_dyh = &rest[dpos + " do you have".len()..];
                if after_dyh.is_empty() || after_dyh.starts_with('?') {
                    let candidate = bounded[..dpos].trim();
                    if !candidate.is_empty() && candidate.chars().count() <= 60 {
                        return Some(candidate.to_string());
                    }
                }
            }
        }
    }
    None
}

fn extract_combat_named(text: &str, kind: &str) -> Option<String> {
    let tb = text.as_bytes();
    if kind == "pvp" {
        for kw in ["with", "against", "did you fight"] {
            let mut search_from = 0;
            while let Some(pos) = find_ascii_ci(text, kw, search_from) {
                search_from = pos + 1;
                if pos > 0 && is_word_char_ascii(tb[pos - 1]) {
                    continue;
                }
                if let Some(rest) = skip_spaces(&text[pos + kw.len()..]) {
                    let unq = rest.trim_start_matches(|c| c == '\'' || c == '"');
                    let end = unq
                        .char_indices()
                        .find(|&(_, ch)| !is_ident_char(ch))
                        .map(|(i, _)| i)
                        .unwrap_or(unq.len());
                    if end > 0 {
                        return Some(unq[..end].to_string());
                    }
                }
            }
        }
        return None;
    }
    for kw in ["raids on", "raids against", "raid on", "raid against"] {
        let mut search_from = 0;
        while let Some(pos) = find_ascii_ci(text, kw, search_from) {
            search_from = pos + 1;
            if pos > 0 && is_word_char_ascii(tb[pos - 1]) {
                continue;
            }
            if let Some(rest) = skip_spaces(&text[pos + kw.len()..]) {
                let end = rest
                    .find(|c| matches!(c, '?' | '.' | '!' | ','))
                    .unwrap_or(rest.len());
                let cand = rest[..end].trim();
                if !cand.is_empty() {
                    return Some(cand.to_string());
                }
            }
        }
    }
    for kw in [
        "what happened in ",
        "what happened on ",
        "what happened at ",
        "who won in ",
        "who won on ",
        "who won at ",
    ] {
        let mut search_from = 0;
        while let Some(pos) = find_ascii_ci(text, kw, search_from) {
            search_from = pos + 1;
            if pos > 0 && is_word_char_ascii(tb[pos - 1]) {
                continue;
            }
            let mut rest = &text[pos + kw.len()..];
            for art in ["yesterday's ", "yesterday’s ", "today's ", "today’s ", "the "] {
                if rest.len() >= art.len()
                    && rest.is_char_boundary(art.len())
                    && rest[..art.len()].eq_ignore_ascii_case(art)
                {
                    rest = &rest[art.len()..];
                    break;
                }
            }
            if let Some(rpos) = find_ascii_ci(rest, " raid", 0) {
                let after = &rest[rpos + 5..];
                if after.is_empty() || !after.as_bytes()[0].is_ascii_alphanumeric() {
                    let cand = rest[..rpos].trim();
                    if !cand.is_empty() {
                        return Some(cand.to_string());
                    }
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Knowledge: Clan Goals, Inspect Goals, Relationships, Recall & Reply Builders
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ClanGoalInput {
    pub goal_type: String,
    pub status: String,
    pub progress: f64,
    pub required: f64,
    pub goal_key: Option<String>,
    pub target_item_name: Option<String>,
    pub target_item_id: Option<f64>,
    pub target_level: Option<f64>,
    pub target_npc_id: Option<f64>,
    pub target_npc_name: Option<String>,
    pub target_member_id: Option<f64>,
    pub plan_source_id: Option<f64>,
    pub plan_kind: Option<String>,
    pub plan_beneficiary_id: Option<f64>,
    pub plan_reason_code: Option<String>,
    pub first_reason_code: Option<String>,
    pub assigned_member_ids: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct ClanGoalAssignment {
    pub role: String,
    pub task: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ClanGoalOut {
    pub goal_type: String,
    pub status: String,
    pub progress: f64,
    pub required: f64,
    pub item_name: Option<String>,
    pub item_id: Option<f64>,
    pub target_member_level: Option<f64>,
    pub target_level: Option<f64>,
    pub npc_id: Option<f64>,
    pub npc_name: Option<String>,
    pub approach: Option<String>,
    pub reason: Option<String>,
    pub assignment: Option<ClanGoalAssignment>,
}

pub fn build_clan_goals(
    goals: &[ClanGoalInput],
    clan_id: f64,
    char_id: f64,
    obj_goal_key: Option<&str>,
    obj_clan_id: Option<f64>,
    obj_status: Option<&str>,
    obj_source_kind: Option<&str>,
    gear_goal_key: Option<&str>,
    gear_clan_id: Option<f64>,
    gear_status: Option<&str>,
    gear_strategy: Option<&str>,
) -> Vec<ClanGoalOut> {
    goals
        .iter()
        .filter(|g| g.status != "completed")
        .map(|g| {
            let own_party_task = g.goal_key.as_deref().is_some_and(|k| {
                !k.is_empty()
                    && obj_goal_key == Some(k)
                    && obj_clan_id == Some(clan_id)
                    && obj_status == Some("open")
            });
            let own_gear_task = g.status == "executing"
                && g.goal_key.as_deref().is_some_and(|k| {
                    !k.is_empty()
                        && gear_goal_key == Some(k)
                        && gear_clan_id == Some(clan_id)
                        && matches!(
                            gear_status,
                            Some("active" | "component_ready" | "ready_to_craft")
                        )
                });
            let on_roster = g.assigned_member_ids.iter().any(|&m| m == char_id);
            let assigned = own_gear_task || on_roster;
            let beneficiary = g.target_member_id.or(g.plan_beneficiary_id) == Some(char_id);
            let assignment = if assigned {
                Some(ClanGoalAssignment {
                    role: if beneficiary {
                        "beneficiary".to_string()
                    } else {
                        "participant".to_string()
                    },
                    task: if on_roster && own_party_task {
                        obj_source_kind.map(|s| s.to_string())
                    } else if own_gear_task {
                        gear_strategy.map(|s| s.to_string())
                    } else {
                        None
                    },
                })
            } else {
                None
            };
            ClanGoalOut {
                goal_type: g.goal_type.clone(),
                status: g.status.clone(),
                progress: g.progress,
                required: g.required,
                item_name: g.target_item_name.clone(),
                item_id: g.target_item_id,
                target_member_level: if g.goal_type == "level" {
                    g.target_level
                } else {
                    None
                },
                target_level: if g.goal_type != "level" {
                    g.target_level
                } else {
                    None
                },
                npc_id: g.target_npc_id.or(g.plan_source_id),
                npc_name: g.target_npc_name.clone(),
                approach: g.plan_kind.clone(),
                reason: g
                    .first_reason_code
                    .clone()
                    .or_else(|| g.plan_reason_code.clone()),
                assignment,
            }
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct GoalMaterialItem {
    pub self_id: f64,
    pub required: f64,
    pub in_bag: Option<f64>,
    pub missing_from_bag: Option<f64>,
}

pub fn aggregate_goal_materials(
    materials: &[(f64, f64)],
    bag_entries: &[(f64, f64)],
    has_inventory: bool,
) -> (Vec<GoalMaterialItem>, usize) {
    let mut counts: HashMap<i64, f64> = HashMap::new();
    for &(self_id_f, amount) in bag_entries {
        if let Some(sid) = valid_positive_id(self_id_f) {
            let entry = counts.entry(sid).or_insert(0.0);
            *entry += if amount.is_finite() { amount } else { 0.0 };
        }
    }
    let mut rows: Vec<GoalMaterialItem> = materials
        .iter()
        .filter(|&&(sid, amt)| sid.is_finite() && sid > 0.0 && amt.is_finite() && amt > 0.0)
        .map(|&(sid, amt)| {
            let in_bag = if has_inventory {
                let id_i = sid as i64;
                Some(*counts.get(&id_i).unwrap_or(&0.0))
            } else {
                None
            };
            let missing_from_bag = in_bag.map(|b| (amt - b).max(0.0));
            GoalMaterialItem {
                self_id: sid,
                required: amt,
                in_bag,
                missing_from_bag,
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        let am = a.missing_from_bag.is_some_and(|v| v > 0.0) as u8;
        let bm = b.missing_from_bag.is_some_and(|v| v > 0.0) as u8;
        bm.cmp(&am)
    });
    let total = rows.len();
    rows.truncate(KNOWLEDGE_PAGE_SIZE);
    (rows, total)
}

#[derive(Debug, Clone)]
pub struct RelationInput {
    pub kind: String,
    pub target_id: f64,
    pub affinity: f64,
    pub trust: f64,
    pub hostility: f64,
    pub familiarity: f64,
    pub at: f64,
}

#[derive(Debug, Clone)]
pub struct RelationFilteredItem {
    pub orig_idx: u32,
    pub relationship: &'static str,
}

pub fn filter_sort_relationships(
    relations: &[RelationInput],
    query_lower_trimmed: &str,
    direct_answer: bool,
) -> (Vec<RelationFilteredItem>, bool) {
    let group = if !direct_answer && (query_lower_trimmed == "friends" || query_lower_trimmed == "enemies") {
        Some(query_lower_trimmed)
    } else {
        None
    };
    let mut items: Vec<(u32, &'static str, f64, f64)> = relations
        .iter()
        .enumerate()
        .filter(|(_, r)| r.kind == "character")
        .filter_map(|(idx, r)| {
            let label = if r.hostility >= 3.0 || r.trust <= -3.0 {
                "hostile"
            } else if r.trust >= 3.0 || r.affinity >= 3.0 {
                "friendly"
            } else {
                "familiar"
            };
            let keep = match group {
                Some("friends") => label == "friendly",
                Some("enemies") => label == "hostile",
                _ => true,
            };
            if keep {
                let score = r.affinity.abs() + r.trust.abs() + r.hostility;
                Some((idx as u32, label, score, r.at))
            } else {
                None
            }
        })
        .collect();
    items.sort_by(|a, b| {
        cmp_f64_desc(a.2, b.2).then_with(|| cmp_f64_desc(a.3, b.3))
    });
    let named_search = !query_lower_trimmed.is_empty() && group.is_none();
    let out = items
        .into_iter()
        .map(|(orig_idx, relationship, _, _)| RelationFilteredItem {
            orig_idx,
            relationship,
        })
        .collect();
    (out, named_search)
}

pub fn combat_date_range(text: &str, today_start: f64, yesterday_start: f64) -> Option<(f64, f64)> {
    let lower = text.to_lowercase();
    let is_yesterday = contains_ascii_word(&lower, "yesterday")
        || contains_cyrillic_prefix(&lower, &["вчера"], false);
    if is_yesterday {
        return Some((yesterday_start, today_start));
    }
    let is_today = contains_ascii_word(&lower, "today")
        || contains_cyrillic_prefix(&lower, &["сегодня"], false);
    if is_today {
        return Some((today_start, today_start + 86_400_000.0));
    }
    None
}

pub fn preview_participants(
    participant_ids: &[f64],
    matched_participant_ids: &[f64],
    sides: Option<&[Vec<f64>]>,
    kills: &[(f64, f64)],
    bot_id: f64,
    player_id: Option<f64>,
) -> Vec<f64> {
    let mut ordered = Vec::new();
    let mut seen = HashSet::new();
    let mut push_unique = |id: f64| {
        if id != bot_id && participant_ids.contains(&id) {
            let key = id as i64;
            if seen.insert(key) {
                ordered.push(id);
            }
        }
    };
    for &id in matched_participant_ids {
        push_unique(id);
    }
    if let Some(pid) = player_id {
        push_unique(pid);
    }
    for &(k, v) in kills.iter().take(KNOWLEDGE_PAGE_SIZE) {
        push_unique(k);
        push_unique(v);
    }
    for &id in participant_ids {
        push_unique(id);
    }
    if let Some(side_list) = sides {
        let mut out = Vec::new();
        for side in side_list {
            let mut taken = 0usize;
            for &id in &ordered {
                if side.contains(&id) {
                    out.push(id);
                    taken += 1;
                    if taken >= KNOWLEDGE_PAGE_SIZE {
                        break;
                    }
                }
            }
        }
        out
    } else {
        ordered.truncate(KNOWLEDGE_PAGE_SIZE);
        ordered
    }
}

#[derive(Debug, Clone)]
pub struct ReplySegment {
    pub literal: Option<String>,
    pub template: Option<String>,
    pub args: Vec<String>,
}

fn seg_lit(s: impl Into<String>) -> ReplySegment {
    ReplySegment {
        literal: Some(s.into()),
        template: None,
        args: Vec::new(),
    }
}

fn seg_tpl(tpl: impl Into<String>, args: Vec<String>) -> ReplySegment {
    ReplySegment {
        literal: None,
        template: Some(tpl.into()),
        args,
    }
}

pub fn goal_reply_segments(
    target_name: Option<&str>,
    goal_status: Option<&str>,
    errand_item_name: Option<&str>,
    materials: &[(String, f64, f64, Option<f64>)],
    activity_blocker: Option<&str>,
    message: &str,
) -> Vec<ReplySegment> {
    let mut segs = Vec::new();
    let active_target = target_name.filter(|_| {
        !matches!(goal_status, Some("complete" | "abandoned" | "deferred"))
    });
    if let Some(t) = active_target {
        segs.push(seg_tpl("I'm working on {0}.", vec![t.to_string()]));
    } else if let Some(item) = errand_item_name {
        segs.push(seg_tpl("I'm picking up {0}.", vec![item.to_string()]));
    } else {
        segs.push(seg_tpl("I don't have an active gear goal right now.", vec![]));
    }

    let words = |s: &str| -> String {
        let mut out = String::from(" ");
        let mut prev_space = true;
        for ch in s.to_lowercase().chars() {
            if ch.is_alphabetic() || ch.is_ascii_digit() {
                out.push(ch);
                prev_space = false;
            } else if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        }
        if !prev_space {
            out.push(' ');
        }
        out
    };
    let text = words(message);
    let matched = materials
        .iter()
        .find(|(name, _, _, _)| !name.is_empty() && text.contains(&words(name)));
    if let Some((name, in_bag, required, Some(missing))) = matched {
        if missing.is_finite() {
            segs.push(seg_tpl(
                " I have {0} of the {1} {2} I need. I'm {3} short.",
                vec![
                    format_js_num(*in_bag),
                    format_js_num(*required),
                    name.clone(),
                    format_js_num(*missing),
                ],
            ));
        } else if contains_any_ascii_word(&text, &["how much", "how many"])
            || text.contains(" how much ")
            || text.contains(" how many ")
        {
            segs.push(seg_tpl(" I don't know the count.", vec![]));
        }
    } else if text.contains(" how much ") || text.contains(" how many ") {
        segs.push(seg_tpl(" I don't know the count.", vec![]));
    }
    if activity_blocker == Some("waiting_for_party") {
        segs.push(seg_tpl(" I'm waiting for a party.", vec![]));
    }
    segs
}

pub fn inventory_reply_segments(
    ok: bool,
    has_more: bool,
    rows: &[(String, Option<f64>)],
    query: &str,
) -> Vec<ReplySegment> {
    if !ok {
        return vec![seg_tpl("I can't check my bag right now.", vec![])];
    }
    let ql = query.to_lowercase();
    let exact: Vec<&(String, Option<f64>)> = rows
        .iter()
        .filter(|(name, _)| name.to_lowercase() == ql)
        .collect();
    if exact.is_empty() {
        return if let Some((first_name, _)) = rows.first() {
            vec![seg_tpl("Do you mean {0}?", vec![first_name.clone()])]
        } else {
            vec![seg_tpl("I don't see that in my bag.", vec![])]
        };
    }
    let name = exact[0].0.clone();
    if has_more || exact.iter().any(|(_, c)| !c.is_some_and(|v| v.is_finite())) {
        return vec![seg_tpl("I have {0}, but I'm not sure how many.", vec![name])];
    }
    let total: f64 = exact.iter().filter_map(|(_, c)| *c).sum();
    vec![seg_tpl(
        "I have {0} {1} in my bag.",
        vec![format_js_num(total), name],
    )]
}

pub fn relationship_reply_segments(
    reason: Option<&str>,
    relationship: Option<&str>,
    reason_types: &[String],
    message: &str,
) -> Vec<ReplySegment> {
    if reason == Some("private_memory") {
        return vec![seg_tpl("I'd rather talk about that in private.", vec![])];
    }
    let Some(rel) = relationship else {
        return vec![seg_tpl("I don't remember meeting them.", vec![])];
    };
    let fact = reason_types.iter().find_map(|rt| match rt.as_str() {
        "hunted_together" => Some("We hunted together."),
        "helped_in_combat" => Some("They helped me in a fight."),
        "healed" => Some("They healed me in a fight."),
        "resurrected" => Some("They brought me back after I died."),
        "attacked" => Some("They attacked me."),
        "killed" => Some("They killed me in a fight."),
        "party_formed" => Some("We partied up."),
        "trade_completed" => Some("We traded before."),
        "chat" => Some("We've talked before."),
        _ => None,
    });
    let lower = message.to_lowercase();
    let opening = if contains_ascii_phrase(&lower, "are you friends") {
        if rel == "friendly" {
            Some("We're on good terms. ")
        } else {
            Some("I know them. ")
        }
    } else {
        None
    };
    let Some(fact_tpl) = fact else {
        return match opening {
            Some(op) => vec![seg_tpl(op, vec![])],
            None => vec![seg_tpl("I know them, but I don't remember how we met.", vec![])],
        };
    };
    let mut segs = Vec::new();
    if let Some(op) = opening {
        segs.push(seg_tpl(op, vec![]));
    }
    segs.push(seg_tpl(fact_tpl, vec![]));
    if contains_ascii_phrase(&lower, "where did you meet") {
        segs.push(seg_tpl(" I don't remember where.", vec![]));
    }
    segs
}

#[allow(clippy::too_many_arguments)]
pub fn combat_reply_segments(
    is_raid: bool,
    outcome: Option<&str>,
    boss_name: Option<&str>,
    defeated_by_bot_party: Option<bool>,
    speaker_participation_confirmed: bool,
    allies: &[String],
    opponents: &[String],
    retreating_side: Option<&str>,
    scope: Option<&str>,
    result_for_bot: Option<&str>,
    query: &str,
    public_chat: bool,
) -> Vec<ReplySegment> {
    if is_raid {
        let boss = boss_name.unwrap_or("").to_string();
        if outcome == Some("failed") {
            return vec![seg_tpl("The attempt on {0} failed.", vec![boss])];
        }
        if defeated_by_bot_party == Some(true) {
            return vec![seg_tpl("My party defeated {0}.", vec![boss])];
        }
        if defeated_by_bot_party == Some(false) {
            return vec![seg_tpl(
                "I took part, but another party defeated {0}.",
                vec![boss],
            )];
        }
        let mut segs = vec![seg_tpl("{0} was defeated.", vec![boss])];
        if speaker_participation_confirmed {
            segs.push(seg_tpl(" We were both there.", vec![]));
        }
        return segs;
    }

    let side_q = query.to_lowercase();
    let ally = if !public_chat {
        allies.iter().find(|n| n.to_lowercase() == side_q)
    } else {
        None
    };
    let opponent = if !public_chat && ally.is_none() {
        opponents.iter().find(|n| n.to_lowercase() == side_q)
    } else {
        None
    };
    let mut segs = Vec::new();
    if let Some(a) = ally {
        segs.push(seg_tpl("{0} was on my side. ", vec![a.clone()]));
    } else if let Some(o) = opponent {
        segs.push(seg_tpl("{0} was on the opposing side. ", vec![o.clone()]));
    }

    if outcome == Some("expired") {
        segs.push(seg_tpl(
            "The fight ran out of time. No winner was recorded.",
            vec![],
        ));
    } else if let Some(ret) = retreating_side {
        segs.push(seg_tpl(
            if ret == "my_side" {
                "My side retreated."
            } else {
                "The opposing side retreated."
            },
            vec![],
        ));
    } else if scope == Some("casualty") {
        segs.push(seg_tpl(
            if result_for_bot == Some("was_killed") {
                "I was killed."
            } else {
                "I landed the kill."
            },
            vec![],
        ));
    } else if result_for_bot == Some("won") {
        segs.push(seg_tpl("My side won.", vec![]));
    } else if result_for_bot == Some("lost") {
        segs.push(seg_tpl("My side lost.", vec![]));
    } else {
        segs.push(seg_tpl("The fight ended without a confirmed winner.", vec![]));
    }
    let _ = seg_lit(""); // keep helper linked cleanly
    segs
}

#[derive(Debug, Clone)]
pub struct LookupPrecheck {
    pub current_page: u32,
    pub query: String,
    pub entity_id: Option<f64>,
    pub list_kind: Option<String>,
    pub needs_item_resolve: bool,
    pub error_reason: Option<String>,
}

pub fn lookup_precheck(
    topic: &str,
    entity_id: f64,
    query: Option<&str>,
    page: Option<f64>,
) -> LookupPrecheck {
    let raw_p = page.filter(|v| v.is_finite() && *v != 0.0).unwrap_or(1.0);
    let current_page = (raw_p.floor().max(1.0).min(1000.0)) as u32;
    let q = take_chars(query.unwrap_or("").trim(), 100);
    if matches!(topic, "items" | "npcs" | "skills") {
        return LookupPrecheck {
            current_page,
            query: q,
            entity_id: None,
            list_kind: Some(topic.to_string()),
            needs_item_resolve: false,
            error_reason: None,
        };
    }
    let valid_id = valid_positive_id(entity_id).map(|v| v as f64);
    if valid_id.is_none() && !q.is_empty() && matches!(topic, "item" | "item_sources" | "recipes") {
        return LookupPrecheck {
            current_page,
            query: q,
            entity_id: None,
            list_kind: None,
            needs_item_resolve: true,
            error_reason: None,
        };
    }
    if valid_id.is_none() {
        return LookupPrecheck {
            current_page,
            query: q,
            entity_id: None,
            list_kind: None,
            needs_item_resolve: false,
            error_reason: Some("entity_id_required_search_first".to_string()),
        };
    }
    LookupPrecheck {
        current_page,
        query: q,
        entity_id: valid_id,
        list_kind: None,
        needs_item_resolve: false,
        error_reason: None,
    }
}

pub fn observation_evidence_template(evidence: &str) -> &'static str {
    match evidence {
        "targeting_you" => "is targeting me",
        "targeting_your_party" => "is targeting my party",
        "recently_hit_you" => "just hit me",
        "has_aggro_on_you" => "has aggro on me",
        "recently_attacked_you" => "attacked me recently",
        "recently_attacked_your_party" => "attacked my party recently",
        _ => "",
    }
}

#[derive(Debug, Clone)]
pub struct RecallPlan {
    pub combat_kind: Option<String>,
    pub primary_query: String,
    pub fallback_query: Option<String>,
    pub since: Option<f64>,
    pub before: Option<f64>,
    pub limit: Option<u32>,
    pub with_participant: Option<f64>,
    pub direct: bool,
    pub remember_when_empty: bool,
}

pub fn build_recall_plan(
    decision_query: &str,
    player_message: &str,
    direct_answer: bool,
    player_id: Option<f64>,
    today_start: f64,
    yesterday_start: f64,
) -> RecallPlan {
    let supplied_query = decision_query.trim().to_string();
    let combined = format!("{player_message} {supplied_query}");
    let combat_kind = if has_pvp_word(&combined) {
        Some("pvp".to_string())
    } else if has_raid_word(&combined) {
        Some("raid".to_string())
    } else {
        None
    };
    let normalized = if combat_kind.is_some() {
        combat_query(&supplied_query)
    } else {
        supplied_query.clone()
    };
    let primary_query = if normalized.is_empty() {
        String::new()
    } else {
        supplied_query.clone()
    };
    let fallback_query = if !normalized.is_empty() && normalized != primary_query {
        Some(normalized)
    } else {
        None
    };
    let (since, before) = if combat_kind.is_some() {
        combat_date_range(player_message, today_start, yesterday_start)
            .or_else(|| combat_date_range(&supplied_query, today_start, yesterday_start))
            .map(|(s, b)| (Some(s), Some(b)))
            .unwrap_or((None, None))
    } else {
        (None, None)
    };
    let limit = if combat_kind.is_some() && has_latest_combat(player_message) {
        Some(1)
    } else {
        None
    };
    let with_participant = if combat_kind.is_some() && has_shared_combat(player_message) {
        player_id
    } else {
        None
    };
    let direct = direct_answer
        || (asks_combat_outcome(player_message) && !matches_world_command(player_message));
    let remember_when_empty = player_message.is_empty()
        || direct_answer
        || has_raid_word(player_message)
        || has_pvp_word(player_message)
        || asks_about_past(player_message);
    RecallPlan {
        combat_kind,
        primary_query,
        fallback_query,
        since,
        before,
        limit,
        with_participant,
        direct,
        remember_when_empty,
    }
}

#[derive(Debug, Clone)]
pub struct PvpOutcomeEval {
    pub bot_side: i32,
    pub result_for_bot: &'static str,
    pub retreating_side: Option<&'static str>,
}

pub fn eval_pvp_outcome(
    sides: &[Vec<f64>],
    bot_id: f64,
    scope: &str,
    outcome: &str,
    losing_side: Option<i32>,
) -> PvpOutcomeEval {
    let bot_side = sides
        .iter()
        .position(|s| s.contains(&bot_id))
        .map(|i| i as i32)
        .unwrap_or(-1);
    let result_for_bot = if scope == "casualty" {
        if losing_side == Some(bot_side) {
            "was_killed"
        } else {
            "killed_opponent"
        }
    } else if let Some(ls) = losing_side {
        if bot_side >= 0 {
            if bot_side == ls {
                "lost"
            } else {
                "won"
            }
        } else {
            "no_confirmed_winner"
        }
    } else {
        "no_confirmed_winner"
    };
    let retreating_side = if outcome == "retreated" && bot_side >= 0 && losing_side.is_some() {
        if losing_side == Some(bot_side) {
            Some("my_side")
        } else {
            Some("opposing_side")
        }
    } else {
        None
    };
    PvpOutcomeEval {
        bot_side,
        result_for_bot,
        retreating_side,
    }
}

// ---------------------------------------------------------------------------
// 6. Chat Location (`BotChatLocation`)
// ---------------------------------------------------------------------------

pub fn location_clean_name(raw: Option<&str>) -> String {
    let Some(s) = raw else {
        return String::new();
    };
    let name = collapse_ws_truncate(s, 128);
    if name.is_empty() || name.contains('_') {
        return String::new();
    }
    let lower = name.to_lowercase();
    if matches!(
        lower.as_str(),
        "unknown" | "unknown spot" | "none" | "null" | "hunting ground"
    ) {
        return String::new();
    }
    if contains_any_ascii_word(&lower, &["density", "locx", "locy", "locz"]) {
        return String::new();
    }
    // Check coordinate pattern `[+-]?digits ,|; [+-]?digits`
    for (idx, ch) in name.char_indices() {
        if ch == ',' || ch == ';' {
            let left = name[..idx].trim_end();
            let right = name[idx + 1..].trim_start();
            let left_num = left
                .rsplit(|c: char| c.is_whitespace())
                .next()
                .unwrap_or("")
                .trim_start_matches(['+', '-']);
            let right_num = right
                .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
                .next()
                .unwrap_or("")
                .trim_start_matches(['+', '-']);
            if !left_num.is_empty()
                && left_num.chars().all(|c| c.is_ascii_digit())
                && !right_num.is_empty()
                && right_num.chars().all(|c| c.is_ascii_digit())
            {
                return String::new();
            }
        }
    }
    name
}

pub fn location_landmark_direction(dx: f64, dy: f64) -> Option<&'static str> {
    if !dx.is_finite() || !dy.is_finite() || dx.hypot(dy) < 3500.0 {
        return None;
    }
    const DIRS: [&str; 8] = [
        "east",
        "southeast",
        "south",
        "southwest",
        "west",
        "northwest",
        "north",
        "northeast",
    ];
    let sector = (dy.atan2(dx) / (std::f64::consts::PI / 4.0)).round() as i64;
    let idx = ((sector % 8) + 8) % 8;
    Some(DIRS[idx as usize])
}

pub fn location_parse_cell_center(spot_id: &str, cell_size: f64) -> Option<(f64, f64)> {
    if !cell_size.is_finite() || cell_size <= 0.0 {
        return None;
    }
    let coords_part = spot_id.split(':').next()?;
    let (cx_str, cy_str) = coords_part.split_once('_')?;
    let cx: i64 = cx_str.parse().ok()?;
    let cy: i64 = cy_str.parse().ok()?;
    Some(((cx as f64 + 0.5) * cell_size, (cy as f64 + 0.5) * cell_size))
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_speech_normalization_and_intent() {
        assert_eq!(normalize_speech_text("¿Dónde estás?"), "donde estas");
        assert_eq!(normalize_speech_text("Où es-tu ?"), "ou es-tu");
        assert_eq!(
            speech_intent_text("pt", "Meriel, me siga!", "Bot_Meriel"),
            "follow"
        );
        assert_eq!(
            speech_intent_text("pt", "não me siga", "Bot_Meriel"),
            "não me siga"
        );
        assert_eq!(
            speech_intent_text("fr", "Puis-je rejoindre ton groupe ?", ""),
            "can I join your party"
        );
        assert_eq!(
            speech_intent_text("es", "¿Puedo unirme a tu grupo?", ""),
            "can I join your party"
        );
        assert_eq!(
            format_speech_template("{0} is up on {1}.", &["Wind Walk".into(), "Meriel".into()]),
            "Wind Walk is up on Meriel."
        );
    }

    #[test]
    fn test_journal_engine_coalesce_bounds_and_search() {
        let mut eng = JournalEngine::default();
        let rec = prepare_journal_record(&JournalRecordInput {
            bot_id: 20.0,
            player_id: Some(10.0),
            event_type: "kill_streak".into(),
            summary: "Defeated a goblin.".into(),
            weight: None,
            dedupe_key: Some("spot:goblin".into()),
            coalesce_window_ms: Some(60_000.0),
            created_at: Some(1000.0),
            now_ms: 1000.0,
            meta_json: None,
            participant_ids: vec![],
        });
        assert!(rec.ok);
        let e1 = eng.push_memory(&rec);
        assert_eq!(e1.count, 1);

        let rec2 = prepare_journal_record(&JournalRecordInput {
            bot_id: 20.0,
            player_id: Some(10.0),
            event_type: "kill_streak".into(),
            summary: "Defeated another goblin.".into(),
            weight: None,
            dedupe_key: Some("spot:goblin".into()),
            coalesce_window_ms: Some(60_000.0),
            created_at: Some(2000.0),
            now_ms: 2000.0,
            meta_json: None,
            participant_ids: vec![],
        });
        let e2 = eng.try_coalesce_memory(&rec2).unwrap();
        assert_eq!(e2.count, 2);

        let llm = prepare_journal_record(&JournalRecordInput {
            bot_id: 20.0,
            player_id: Some(10.0),
            event_type: "llm_decision".into(),
            summary: "Goblin defeated.".into(),
            weight: None,
            dedupe_key: None,
            coalesce_window_ms: None,
            created_at: Some(3000.0),
            now_ms: 3000.0,
            meta_json: None,
            participant_ids: vec![],
        });
        eng.push_memory(&llm);
        let hits = eng.search_memory(&JournalSearchInput {
            bot_id: 20.0,
            player_id: Some(10.0),
            query: Some("goblin".into()),
            limit: Some(6.0),
            combat_kind: None,
            include_combat: true,
            since: None,
            before: None,
            with_participant: None,
            match_participant_names: false,
        });
        assert_eq!(hits.len(), 1);

        // Verify memory bound (2000)
        for i in 0..2100 {
            let r = prepare_journal_record(&JournalRecordInput {
                bot_id: 99.0,
                player_id: None,
                event_type: "drop".into(),
                summary: format!("item {i}"),
                weight: None,
                dedupe_key: None,
                coalesce_window_ms: None,
                created_at: Some((4000 + i) as f64),
                now_ms: 4000.0,
                meta_json: None,
                participant_ids: vec![],
            });
            eng.push_memory(&r);
        }
        assert_eq!(eng.size(), 2000);
    }

    #[test]
    fn test_reactions_engine_bounds_and_lifecycle() {
        let mut eng = ReactionsEngine::default();
        for n in 0..30 {
            let (opened, _) = eng.open_scene(
                "local",
                "rest",
                (n * 2 + 1) as f64,
                "Bot",
                true,
                1000.0,
                true,
                1.0,
                0.0,
                0.0,
            );
            if n < 16 {
                assert!(opened.is_some());
            } else {
                assert!(opened.is_none());
            }
        }
        let (has_g, local_cnt, _) = eng.snapshot(1000.0, true);
        assert!(!has_g);
        assert_eq!(local_cnt, 16);
        let (_, expired_cnt, removed) = eng.snapshot(21_000.0, true);
        assert_eq!(expired_cnt, 0);
        assert_eq!(removed.len(), 16);
    }

    #[test]
    fn test_clan_chat_engine_cooldown_deaths_and_bounds() {
        let mut eng = ClanChatEngine::default();
        assert!(!eng.record_death(101, "d1", 1000.0));
        assert!(!eng.record_death(101, "d2", 2000.0));
        assert!(!eng.record_death(101, "d2", 3000.0)); // deduped
        assert!(eng.record_death(101, "d3", 4000.0));

        assert_eq!(
            clan_sanitize_item_name(Some("Item 123"), false),
            ""
        );
        assert_eq!(
            clan_sanitize_item_name(Some("  Sword  of Revolution "), false),
            "Sword of Revolution"
        );
        for i in 0..20 {
            let (seq, _) = eng.enqueue(
                11,
                101.0,
                "warehouse".into(),
                Some("Coal".into()),
                None,
                None,
                &format!("wh:{i}"),
                10_000.0,
                None,
                None,
                None,
                None,
            );
            if i < 12 {
                assert!(seq.is_some());
            } else {
                assert!(seq.is_none());
            }
        }
        assert_eq!(eng.snapshot().1, 12);
    }

    #[test]
    fn test_read_for_question_cases() {
        assert_eq!(read_for_question("Hey! How are you today?"), None);
        assert_eq!(read_for_question("Look around, then attack the wolf."), None);
        assert_eq!(
            read_for_question("What loot dropped from the last boss raid?"),
            None
        );
        assert_eq!(
            read_for_question("sarp what is your goal currently?"),
            Some(ReadDecision {
                action: "inspect_self",
                topic: Some("goals"),
                query: None,
                direct_answer: true,
                answer_only: false,
            })
        );
        assert_eq!(
            read_for_question("do you collecting on some gear?"),
            Some(ReadDecision {
                action: "inspect_self",
                topic: Some("goals"),
                query: None,
                direct_answer: true,
                answer_only: false,
            })
        );
        assert_eq!(
            read_for_question("what do you think about your clan?"),
            Some(ReadDecision {
                action: "inspect_self",
                topic: Some("clan"),
                query: None,
                direct_answer: false,
                answer_only: true,
            })
        );
        assert_eq!(
            read_for_question("How do you know Рюрик?"),
            Some(ReadDecision {
                action: "inspect_self",
                topic: Some("relationships"),
                query: Some("Рюрик".into()),
                direct_answer: true,
                answer_only: false,
            })
        );
        assert_eq!(
            read_for_question("Do you have any Coal in your backpack? How many?"),
            Some(ReadDecision {
                action: "inspect_self",
                topic: Some("inventory"),
                query: Some("Coal".into()),
                direct_answer: true,
                answer_only: false,
            })
        );
        assert_eq!(
            read_for_question("how was the last raid?"),
            Some(ReadDecision {
                action: "recall_event",
                topic: None,
                query: Some("".into()),
                direct_answer: true,
                answer_only: false,
            })
        );
        assert_eq!(
            read_for_question("In the PvP with Giran yesterday, who retreated?"),
            Some(ReadDecision {
                action: "recall_event",
                topic: None,
                query: Some("Giran".into()),
                direct_answer: true,
                answer_only: false,
            })
        );
        assert_eq!(
            read_for_question("how war you last boss raid?"),
            Some(ReadDecision {
                action: "recall_event",
                topic: None,
                query: Some("".into()),
                direct_answer: true,
                answer_only: false,
            })
        );
        assert_eq!(
            read_for_question("we killed the boss?"),
            Some(ReadDecision {
                action: "recall_event",
                topic: None,
                query: Some("".into()),
                direct_answer: true,
                answer_only: false,
            })
        );
        assert_eq!(
            read_for_question("at the raid have we killed the boss?"),
            Some(ReadDecision {
                action: "recall_event",
                topic: None,
                query: Some("".into()),
                direct_answer: true,
                answer_only: false,
            })
        );
        assert_eq!(combat_query("Queen Ant raid yesterday"), "Queen Ant");
        assert_eq!(combat_query("today's PvP"), "");
    }

    #[test]
    fn test_equipment_and_relationships_sorting() {
        let eq = vec![
            EquipmentRowKey {
                name: "Scale Mail".into(),
                id_str: "348".into(),
                slot: Some(10.0),
                kind: "Armor.Chain".into(),
            },
            EquipmentRowKey {
                name: "Scalpel".into(),
                id_str: "167".into(),
                slot: Some(7.0),
                kind: "Weapon.Blunt".into(),
            },
        ];
        let (avail, paged) = equipment_page_indices(&eq, Some("weapon"), None);
        assert_eq!(avail, 2);
        assert_eq!(paged.total, 1);
        assert_eq!(paged.indices, vec![1]);

        let rels = vec![
            RelationInput {
                kind: "character".into(),
                target_id: 1.0,
                affinity: 1.0,
                trust: 1.0,
                hostility: 0.0,
                familiarity: 4.0,
                at: 100.0,
            },
            RelationInput {
                kind: "character".into(),
                target_id: 2.0,
                affinity: 10.0,
                trust: 1.0,
                hostility: 0.0,
                familiarity: 4.0,
                at: 200.0,
            },
        ];
        let (sorted, named) = filter_sort_relationships(&rels, "friends", false);
        assert!(!named);
        assert_eq!(sorted.len(), 1);
        assert_eq!(sorted[0].orig_idx, 1);
        assert_eq!(sorted[0].relationship, "friendly");
    }

    #[test]
    fn test_clan_plan_goal_and_location_helpers() {
        let gp = clan_plan_goal(
            Some("upgrade_gear"),
            Some(1.0),
            Some("Sword of Revolution"),
            Some(21.0),
            20.0,
            None,
            None,
            None,
            None,
            false,
            false,
            "Sword of Revolution",
        );
        assert!(gp.ok);
        assert_eq!(gp.topic, "goal_gear");
        assert_eq!(gp.goal_key, "upgrade_gear:1");
        assert_eq!(gp.item.as_deref(), Some("Sword of Revolution"));

        let picks = clan_pick_weighted_indices(&[1.0, 2.0, 3.0, 4.0], 0.99, &[0.1, 0.2, 0.3, 0.4, 0.5]);
        assert_eq!(picks.len(), 4);

        assert_eq!(location_clean_name(Some("Execution Grounds")), "Execution Grounds");
        assert_eq!(location_clean_name(Some("123,456,-700")), "");
        assert_eq!(location_clean_name(Some("24_14")), "");
        assert_eq!(location_clean_name(Some("unknown spot")), "");
        assert_eq!(location_landmark_direction(0.0, -12000.0), Some("north"));
        assert_eq!(location_landmark_direction(100.0, 100.0), None);
        assert_eq!(location_parse_cell_center("24_14", 1000.0), Some((24500.0, 14500.0)));
        assert_eq!(location_parse_cell_center("2_19:cruma_tower", 1000.0), Some((2500.0, 19500.0)));
    }
}
