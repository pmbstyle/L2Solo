//! Pure-safe Rust domain kernels for bot status formatting/classification,
//! brain context summarization/filtering/keyword matching, decision service
//! routing/readiness/ground-look state transitions, and ambient director
//! mood/eligibility/cooldown rules.

use std::cmp::Ordering;

// ---------------------------------------------------------------------------
// Shared JS-parity helpers
// ---------------------------------------------------------------------------

#[inline]
pub fn f64_key(x: f64) -> u64 {
    if x.is_nan() {
        f64::NAN.to_bits()
    } else if x == 0.0 {
        0.0_f64.to_bits()
    } else {
        x.to_bits()
    }
}

#[inline]
fn js_num_to_string(x: f64) -> String {
    if x.is_nan() {
        "NaN".to_string()
    } else if x.is_infinite() {
        if x.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        }
    } else if x == 0.0 {
        "0".to_string()
    } else if x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0 {
        format!("{}", x as i64)
    } else {
        format!("{x}")
    }
}

/// Exact JS `String.prototype.slice(0, max_units)` measured in UTF-16 code units.
fn utf16_slice(s: &str, max_units: usize) -> String {
    if max_units == 0 || s.is_empty() {
        return String::new();
    }
    let mut units = 0usize;
    let mut end_byte = 0usize;
    for (idx, ch) in s.char_indices() {
        let len16 = ch.len_utf16();
        if units + len16 > max_units {
            break;
        }
        units += len16;
        end_byte = idx + ch.len_utf8();
    }
    s[..end_byte].to_string()
}

/// Exact JS `String(value || '').replace(/\s+/g, ' ').trim().slice(0, max)`.
fn clean_ws_utf16(value: &str, max_units: usize) -> String {
    let mut collapsed = String::with_capacity(value.len());
    let mut in_ws = false;
    for ch in value.chars() {
        if ch.is_whitespace() {
            if !collapsed.is_empty() {
                in_ws = true;
            }
        } else {
            if in_ws {
                collapsed.push(' ');
                in_ws = false;
            }
            collapsed.push(ch);
        }
    }
    utf16_slice(&collapsed, max_units)
}

#[inline]
fn js_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Exact JS `/\b(phrase)\b/` matching on a lowercased string where each phrase
/// contains only ASCII lowercase/space characters (so `\b` checks ASCII word chars
/// `[a-z0-9_]` on the immediate neighbors).
fn contains_ascii_word_phrase(lower: &str, phrase: &str) -> bool {
    let hay = lower.as_bytes();
    let pat = phrase.as_bytes();
    if pat.is_empty() || pat.len() > hay.len() {
        return false;
    }
    let mut start = 0usize;
    while let Some(rel) = lower[start..].find(phrase) {
        let idx = start + rel;
        let left_ok = idx == 0 || !js_word_byte(hay[idx - 1]);
        let right = idx + pat.len();
        let right_ok = right == hay.len() || !js_word_byte(hay[right]);
        if left_ok && right_ok {
            return true;
        }
        // Advance by one UTF-8 char boundary.
        let step = lower[idx..].chars().next().map_or(1, char::len_utf8);
        start = idx + step;
    }
    false
}

// ---------------------------------------------------------------------------
// 1. BotStatus (`bot_status_*`)
// ---------------------------------------------------------------------------

#[inline]
pub fn bot_status_ratio(value: f64, max: f64) -> f64 {
    if max.is_nan() || max == 0.0 {
        0.0
    } else {
        crate::clamp(value / max, 0.0, 1.0)
    }
}

#[inline]
pub fn bot_status_distance_xy(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let dx = ax - bx;
    let dy = ay - by;
    (dx * dx + dy * dy).sqrt()
}

#[derive(Debug, Clone, Default)]
pub struct DecisionSummaryInput {
    pub score_text: Option<String>,
    pub reasons: Vec<String>,
    pub reason: Option<String>,
    pub target_name: Option<String>,
    pub target_id: Option<String>,
    pub skill_name: Option<String>,
    pub skill_id: Option<String>,
    pub action: Option<String>,
    pub threat_name: Option<String>,
    pub threat_id: Option<String>,
}

pub fn bot_status_decision_summary(
    decision: Option<&DecisionSummaryInput>,
    kind: &str,
) -> String {
    let Some(d) = decision else {
        return "none".to_string();
    };
    let score = match d.score_text.as_deref() {
        Some(s) => format!(" score {s}"),
        None => String::new(),
    };
    let reasons = if !d.reasons.is_empty() {
        let joined: String = d
            .reasons
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        format!(" / {joined}")
    } else if let Some(ref r) = d.reason {
        if r.is_empty() {
            String::new()
        } else {
            format!(" / {r}")
        }
    } else {
        String::new()
    };

    let head = match kind {
        "target" => non_empty(d.target_name.as_deref())
            .or_else(|| non_empty(d.target_id.as_deref()))
            .unwrap_or("unknown")
            .to_string(),
        "combat" => {
            if let Some(sn) = non_empty(d.skill_name.as_deref()) {
                sn.to_string()
            } else if let Some(sid) = non_empty(d.skill_id.as_deref()) {
                format!("skill {sid}")
            } else {
                non_empty(d.action.as_deref())
                    .unwrap_or("unknown")
                    .to_string()
            }
        }
        "pvp" => {
            let act = non_empty(d.action.as_deref()).unwrap_or("unknown");
            let threat = non_empty(d.threat_name.as_deref())
                .or_else(|| non_empty(d.threat_id.as_deref()))
                .unwrap_or("threat");
            format!("{act} vs {threat}")
        }
        _ => non_empty(d.action.as_deref())
            .unwrap_or("unknown")
            .to_string(),
    };

    format!("{head}{score}{reasons}")
}

#[inline]
fn non_empty(s: Option<&str>) -> Option<&str> {
    s.filter(|v| !v.is_empty())
}

#[derive(Debug, Clone)]
pub struct StatusClassifyInput {
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub base_run_spd: f64,
    pub collective_run_spd: f64,
    pub dead: bool,
    pub has_pvp_defense: bool,
    pub pvp_defense_action: Option<String>,
    pub has_clan_hall_visit: bool,
    pub plan: Option<String>,
    pub resume_after_buff_reason: Option<String>,
    pub has_target: bool,
    pub bot_stay: bool,
    pub needs_rest_both: bool,
    pub needs_rest_hp: bool,
    pub needs_rest_mp: bool,
    pub stuck_ticks: f64,
    pub leader_distance: f64,
    pub no_target_ticks: f64,
    pub debuff_remaining_ms: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StatusClassifyOutput {
    pub hp_pct: f64,
    pub mp_pct: f64,
    pub speed_multiplier: f64,
    pub mode: String,
    pub intent: String,
    pub blockers: Vec<String>,
    pub debuff_remaining_secs: Vec<f64>,
}

pub fn bot_status_classify(input: &StatusClassifyInput) -> StatusClassifyOutput {
    let hp_pct = bot_status_ratio(input.hp, input.max_hp);
    let mp_pct = bot_status_ratio(input.mp, input.max_mp);

    let base_run = if input.base_run_spd.is_finite() && input.base_run_spd != 0.0 {
        input.base_run_spd
    } else {
        0.0
    };
    let coll_run = if input.collective_run_spd.is_finite() {
        input.collective_run_spd
    } else {
        0.0
    };
    let speed_multiplier = if base_run > 0.0 {
        coll_run / base_run
    } else {
        1.0
    };

    let plan = non_empty(input.plan.as_deref());
    let mode = if input.dead {
        "dead".to_string()
    } else if input.has_pvp_defense {
        format!(
            "pvp_{}",
            input.pvp_defense_action.as_deref().unwrap_or("undefined")
        )
    } else {
        plan.unwrap_or("hunting").to_string()
    };

    let intent = if input.has_pvp_defense {
        if input.pvp_defense_action.as_deref() == Some("fight") {
            "defend_self_and_party"
        } else {
            "escape_player"
        }
    } else if input.dead {
        "revive"
    } else if input.has_clan_hall_visit {
        "refresh_buffs"
    } else if plan == Some("resting") {
        "recover"
    } else if plan == Some("shopping") {
        "restock"
    } else if plan == Some("getting_buffed") {
        if input.resume_after_buff_reason.as_deref() == Some("party_town_respawn") {
            "return_to_party"
        } else {
            "refresh_buffs"
        }
    } else if plan == Some("fleeing") || plan == Some("pk_fleeing") {
        "escape_threat"
    } else if plan == Some("merchant") {
        "trade"
    } else if plan == Some("following") {
        if input.has_target {
            "assist_leader"
        } else if input.bot_stay {
            "hold_position"
        } else {
            "follow_leader"
        }
    } else if plan == Some("pk_hunting") {
        if input.has_target {
            "hunt_player"
        } else {
            "find_player"
        }
    } else if input.needs_rest_both {
        "recover"
    } else if input.has_target {
        "fight_target"
    } else {
        "find_target"
    }
    .to_string();

    let mut blockers = Vec::new();
    if input.dead {
        blockers.push("dead".to_string());
    }
    if input.needs_rest_hp {
        blockers.push("low_hp".to_string());
    }
    if input.needs_rest_mp {
        blockers.push("low_mp".to_string());
    }
    if input.stuck_ticks >= 3.0 {
        blockers.push("stuck".to_string());
    }
    if input.leader_distance > 1000.0 {
        blockers.push("too_far_from_leader".to_string());
    }
    if plan == Some("hunting") && input.no_target_ticks >= 3.0 {
        blockers.push("no_targets_nearby".to_string());
    }

    let debuff_remaining_secs = input
        .debuff_remaining_ms
        .iter()
        .map(|&ms| crate::js_round(ms / 1000.0))
        .collect();

    StatusClassifyOutput {
        hp_pct,
        mp_pct,
        speed_multiplier,
        mode,
        intent,
        blockers,
        debuff_remaining_secs,
    }
}

#[derive(Debug, Clone, Default)]
pub struct StatusSummarySocial {
    pub player_name: String,
    pub relationship: String,
    pub trust: String,
}

#[derive(Debug, Clone, Default)]
pub struct StatusSummaryAmbient {
    pub mood: String,
    pub intent: String,
}

#[derive(Debug, Clone, Default)]
pub struct StatusSummaryInference {
    pub requests: String,
    pub max_requests: String,
}

#[derive(Debug, Clone, Default)]
pub struct StatusSummaryRoleDecision {
    pub action: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default)]
pub struct StatusSummaryActionScore {
    pub head: String,
    pub score: String,
}

#[derive(Debug, Clone, Default)]
pub struct StatusSummaryBuild {
    pub grade: String,
    pub weapon: String,
    pub armor: String,
}

#[derive(Debug, Clone)]
pub struct StatusSummaryInput {
    pub name: String,
    pub mode: String,
    pub intent: String,
    pub role: String,
    pub hp_pct: f64,
    pub mp_pct: f64,
    pub target_name: Option<String>,
    pub spot_name: Option<String>,
    pub home_region: Option<String>,
    pub home_visitor: bool,
    pub social: Option<StatusSummarySocial>,
    pub ambient: Option<StatusSummaryAmbient>,
    pub inference: Option<StatusSummaryInference>,
    pub role_decision: Option<StatusSummaryRoleDecision>,
    pub target_score: Option<String>,
    pub combat: Option<StatusSummaryActionScore>,
    pub pvp: Option<StatusSummaryActionScore>,
    pub build: Option<StatusSummaryBuild>,
    pub path_town: bool,
    pub buffs_refresh: bool,
    pub blockers: Vec<String>,
}

pub fn bot_status_summarize(input: &StatusSummaryInput) -> String {
    let hp = js_num_to_string(crate::js_round(input.hp_pct * 100.0));
    let mp = js_num_to_string(crate::js_round(input.mp_pct * 100.0));

    let target = match non_empty(input.target_name.as_deref()) {
        Some(n) => format!(" target={n}"),
        None => String::new(),
    };
    let spot = match non_empty(input.spot_name.as_deref()) {
        Some(n) => format!(" spot={n}"),
        None => String::new(),
    };
    let home = match non_empty(input.home_region.as_deref()) {
        Some(r) => format!(
            " home={r}{}",
            if input.home_visitor { ":visitor" } else { "" }
        ),
        None => String::new(),
    };
    let social = match input.social {
        Some(ref s) => format!(" social={}:{}/{}", s.player_name, s.relationship, s.trust),
        None => String::new(),
    };
    let ambient = match input.ambient {
        Some(ref a) => format!(" mood={}/{}", a.mood, a.intent),
        None => String::new(),
    };
    let inference = match input.inference {
        Some(ref i) => format!(" llm={}/{}", i.requests, i.max_requests),
        None => String::new(),
    };
    let role_decision = match input.role_decision {
        Some(ref r) => format!(" decision={}/{}", r.action, r.reason),
        None => String::new(),
    };
    let target_decision = match input.target_score {
        Some(ref ts) => format!(" targetScore={ts}"),
        None => String::new(),
    };
    let combat_decision = match input.combat {
        Some(ref c) => format!(" combat={}/{}", c.head, c.score),
        None => String::new(),
    };
    let pvp_decision = match input.pvp {
        Some(ref p) => format!(" pvp={}/{}", p.head, p.score),
        None => String::new(),
    };
    let build = match input.build {
        Some(ref b) => format!(" build={}/{}/{}", b.grade, b.weapon, b.armor),
        None => String::new(),
    };
    let path = if input.path_town { " path=town" } else { "" };
    let buffs = if input.buffs_refresh {
        " buffs=refresh"
    } else {
        ""
    };
    let blockers = if input.blockers.is_empty() {
        String::new()
    } else {
        format!(" blockers={}", input.blockers.join(","))
    };

    format!(
        "{}: mode={} intent={} role={}{} hp={}% mp={}%{}{}{}{}{}{}{}{}{}{}{}{}{}",
        input.name,
        input.mode,
        input.intent,
        input.role,
        home,
        hp,
        mp,
        target,
        spot,
        ambient,
        inference,
        social,
        role_decision,
        target_decision,
        combat_decision,
        pvp_decision,
        build,
        path,
        buffs,
        blockers
    )
}

// ---------------------------------------------------------------------------
// 2. BotBrainContext (`bot_brain_ctx_*`)
// ---------------------------------------------------------------------------

const INVENTORY_EN_WORDS: [&str; 23] = [
    "item",
    "items",
    "inventory",
    "gear",
    "weapon",
    "armor",
    "adena",
    "shot",
    "shots",
    "soulshot",
    "soulshots",
    "spiritshot",
    "spiritshots",
    "trade",
    "loot",
    "sell",
    "buy",
    "equip",
    "equipped",
    "upgrade",
    "potion",
    "potions",
    "resources",
];

const INVENTORY_RU_STEMS: [&str; 14] = [
    "\u{0438}\u{043d}\u{0432}\u{0435}\u{043d}\u{0442}",
    "\u{0448}\u{043c}\u{043e}\u{0442}",
    "\u{043e}\u{0440}\u{0443}\u{0436}",
    "\u{0431}\u{0440}\u{043e}\u{043d}",
    "\u{0430}\u{0434}\u{0435}\u{043d}",
    "\u{0441}\u{043e}\u{0441}\u{043a}\u{0438}",
    "\u{0448}\u{043e}\u{0442}\u{044b}",
    "\u{0448}\u{043e}\u{0442}",
    "\u{0442}\u{0440}\u{0435}\u{0439}\u{0434}",
    "\u{043b}\u{0443}\u{0442}",
    "\u{0437}\u{0435}\u{043b}\u{044c}",
    "\u{0440}\u{0435}\u{0441}\u{0443}\u{0440}\u{0441}",
    "\u{044d}\u{043a}\u{0438}\u{043f}",
    "\u{043d}\u{0430}\u{0434}\u{0435}\u{0442}",
];

const SKILLS_EN_WORDS: [&str; 11] = [
    "skill",
    "skills",
    "heal",
    "buff",
    "haste",
    "shield",
    "might",
    "wind walk",
    "windwalk",
    "spoil",
    "sweep",
];

const SKILLS_RU_STEMS: [&str; 9] = [
    "\u{0441}\u{043a}\u{0438}\u{043b}\u{043b}",
    "\u{0445}\u{0438}\u{043b}",
    "\u{0431}\u{0430}\u{0444}",
    "\u{0445}\u{0430}\u{0441}\u{0442}",
    "\u{0449}\u{0438}\u{0442}",
    "\u{043c}\u{0430}\u{0439}\u{0442}",
    "\u{0432}\u{0438}\u{043d}\u{0434}",
    "\u{0441}\u{043f}\u{043e}\u{0439}\u{043b}",
    "\u{0441}\u{0432}\u{0438}\u{043f}",
];

pub fn bot_brain_ctx_text_requests_inventory(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let lower = text.to_lowercase();
    for word in INVENTORY_EN_WORDS {
        if contains_ascii_word_phrase(&lower, word) {
            return true;
        }
    }
    INVENTORY_RU_STEMS
        .iter()
        .any(|stem| lower.contains(stem))
}

pub fn bot_brain_ctx_text_requests_skills(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let lower = text.to_lowercase();
    for word in SKILLS_EN_WORDS {
        if contains_ascii_word_phrase(&lower, word) {
            return true;
        }
    }
    SKILLS_RU_STEMS.iter().any(|stem| lower.contains(stem))
}

pub fn bot_brain_ctx_slot_name(slot_id: f64) -> Option<&'static str> {
    if !slot_id.is_finite() || slot_id.fract() != 0.0 {
        return None;
    }
    match slot_id as i64 {
        1 => Some("right_ear"),
        2 => Some("left_ear"),
        3 => Some("neck"),
        4 => Some("right_finger"),
        5 => Some("left_finger"),
        6 => Some("head"),
        7 => Some("weapon"),
        8 => Some("shield"),
        9 => Some("hands"),
        10 => Some("chest"),
        11 => Some("pants"),
        12 => Some("feet"),
        14 => Some("dual"),
        15 => Some("armor"),
        _ => None,
    }
}

#[inline]
pub fn bot_brain_ctx_pct(value: f64) -> f64 {
    let v = if value.is_nan() || value == 0.0 {
        0.0
    } else {
        value
    };
    crate::js_round(v * 100.0)
}

#[inline]
pub fn bot_brain_ctx_round_distance(distance: f64) -> Option<f64> {
    if distance.is_nan() || distance == 0.0 {
        None
    } else {
        Some(crate::js_round(distance))
    }
}

#[derive(Debug, Clone)]
pub struct ContextItemInput {
    pub self_id: f64,
    pub equipped: bool,
    pub consumable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextItemFilterOutput {
    pub indices: Vec<u32>,
    pub truncated: bool,
}

pub fn bot_brain_ctx_filter_notable_items(
    items: &[ContextItemInput],
    shot_self_id: f64,
    wants_items: bool,
) -> ContextItemFilterOutput {
    let limit = if wants_items { 24 } else { 12 };
    let mut indices = Vec::with_capacity(limit.min(items.len()));
    for (idx, item) in items.iter().enumerate() {
        let is_shot = item.self_id == shot_self_id && !shot_self_id.is_nan();
        let is_adena = item.self_id == 57.0;
        if item.equipped || item.consumable || is_shot || is_adena {
            indices.push(idx as u32);
            if indices.len() >= limit {
                break;
            }
        }
    }
    let truncated = indices.len() < items.len();
    ContextItemFilterOutput { indices, truncated }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextSkillFilterOutput {
    pub active_indices: Vec<u32>,
    pub passive_count: u32,
    pub truncated: bool,
}

pub fn bot_brain_ctx_filter_skills(
    passives: &[bool],
    wants_skills: bool,
) -> ContextSkillFilterOutput {
    let limit = if wants_skills { 24 } else { 12 };
    let mut active_indices = Vec::with_capacity(limit.min(passives.len()));
    let mut passive_count = 0u32;
    let mut active_total = 0usize;
    for (idx, &is_passive) in passives.iter().enumerate() {
        if is_passive {
            passive_count += 1;
        } else {
            active_total += 1;
            if active_indices.len() < limit {
                active_indices.push(idx as u32);
            }
        }
    }
    let truncated = active_indices.len() < active_total;
    ContextSkillFilterOutput {
        active_indices,
        passive_count,
        truncated,
    }
}

// ---------------------------------------------------------------------------
// 3. BotDecisionService (`bot_decision_svc_*`)
// ---------------------------------------------------------------------------

pub const EMPTY_HUNT_SCANS: f64 = 3.0;

#[derive(Debug, Clone, PartialEq)]
pub enum OccupationVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
}

fn push_json_escaped(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Exact `JSON.stringify([leaf.activity, leaf.rootKey, leaf.kind, leaf.itemId,
/// leaf.npcId, leaf.town, leaf.spotId, leaf.recipeId, leaf.sourceType])`.
pub fn bot_decision_svc_occupation_key(fields: &[OccupationVal; 9]) -> String {
    let mut out = String::from("[");
    for (idx, val) in fields.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        match val {
            OccupationVal::Null => out.push_str("null"),
            OccupationVal::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            OccupationVal::Num(n) => {
                if n.is_finite() {
                    out.push_str(&js_num_to_string(*n));
                } else {
                    out.push_str("null");
                }
            }
            OccupationVal::Str(s) => push_json_escaped(&mut out, s),
        }
    }
    out.push(']');
    out
}

#[derive(Debug, Clone, PartialEq)]
pub enum SeqValue {
    Undefined,
    Null,
    Num(f64),
    Str(String),
    Other,
}

impl SeqValue {
    fn js_strict_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Undefined, Self::Undefined) => true,
            (Self::Null, Self::Null) => true,
            (Self::Num(a), Self::Num(b)) => a == b,
            (Self::Str(a), Self::Str(b)) => a == b,
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct WaitingCheckInput {
    pub retry_at: f64,
    pub now: f64,
    pub leaf_activity: Option<String>,
    pub leaf_key: Option<String>,
    pub wait_activity_key: Option<String>,
    pub decision_seq: SeqValue,
    pub wait_decision_seq: SeqValue,
    pub held_spot_allowed: bool,
}

pub fn bot_decision_svc_waiting_check(input: &WaitingCheckInput) -> bool {
    let retry = if input.retry_at.is_nan() || input.retry_at == 0.0 {
        0.0
    } else {
        input.retry_at
    };
    if retry > 0.0 && input.now >= retry {
        return false;
    }
    if let Some(act) = non_empty(input.leaf_activity.as_deref()) {
        if act != "hunting" {
            let key_same = match (&input.leaf_key, &input.wait_activity_key) {
                (Some(a), Some(b)) => a == b,
                (None, None) => true,
                _ => false,
            };
            let seq_same = input.decision_seq.js_strict_eq(&input.wait_decision_seq);
            if !key_same || !seq_same {
                return false;
            }
        }
    }
    if input.held_spot_allowed {
        return false;
    }
    true
}

pub fn bot_decision_svc_off_ground_verdict(
    held_is_pending: bool,
    has_held_accepted: bool,
    held_id: Option<&str>,
    ground_id: Option<&str>,
) -> &'static str {
    if held_is_pending {
        return "pending";
    }
    if has_held_accepted {
        let h = held_id.unwrap_or("");
        let g = ground_id.unwrap_or("");
        if h == g {
            return "here";
        }
        return "spot";
    }
    "ask"
}

#[derive(Debug, Clone)]
pub struct ReadyLookInput {
    pub has_pet: bool,
    pub pet_rested: bool,
    pub pet_heal_waits: bool,
    pub summon_skill_mp_costs: Vec<f64>,
    pub has_castable_summon: bool,
    pub mp: f64,
    pub max_mp: f64,
    pub rest_waits_for_mana: bool,
}

pub fn bot_decision_svc_ready_look(input: &ReadyLookInput) -> &'static str {
    if input.has_pet {
        if !input.pet_rested {
            return "rest";
        }
        if input.pet_heal_waits {
            return "wait";
        }
        return "";
    }
    if input.summon_skill_mp_costs.is_empty() {
        return "";
    }
    if input.has_castable_summon {
        return "summon";
    }
    let mp = if input.mp.is_nan() || input.mp == 0.0 {
        0.0
    } else {
        input.mp
    };
    let max_mp = if input.max_mp.is_nan() || input.max_mp == 0.0 {
        0.0
    } else {
        input.max_mp
    };
    let all_over_mp = input.summon_skill_mp_costs.iter().all(|&cost| {
        let c = if cost.is_nan() || cost == 0.0 {
            0.0
        } else {
            cost
        };
        c > mp
    });
    if all_over_mp {
        if !input.rest_waits_for_mana {
            return "wait";
        }
        let has_max_mp = max_mp.is_finite() && max_mp > 0.0;
        let any_fits_max = input.summon_skill_mp_costs.iter().any(|&cost| {
            let c = if cost.is_nan() || cost == 0.0 {
                0.0
            } else {
                cost
            };
            c <= max_mp
        });
        if has_max_mp && (mp >= max_mp || !any_fits_max) {
            return "";
        }
        return "rest";
    }
    "wait"
}

#[derive(Debug, Clone)]
pub struct GroundLookPreInput {
    pub no_target_ticks: f64,
    pub has_empty_ground: bool,
    pub spot_id: Option<String>,
    pub has_actor: bool,
    pub has_hot_bg_party: bool,
    pub has_follow_player: bool,
    pub party_companion: bool,
    pub hunt_target_scan_pending: bool,
    pub ground_looked_at: Option<String>,
    pub empty_ground: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroundLookPreVerdict {
    ResetAndSkip,
    Skip,
    ProbeMatchup,
}

pub fn bot_decision_svc_ground_look_pre(input: &GroundLookPreInput) -> GroundLookPreVerdict {
    let ticks = if input.no_target_ticks.is_nan() || input.no_target_ticks == 0.0 {
        0.0
    } else {
        input.no_target_ticks
    };
    if ticks < EMPTY_HUNT_SCANS {
        return GroundLookPreVerdict::ResetAndSkip;
    }
    let Some(spot_id) = non_empty(input.spot_id.as_deref()) else {
        return GroundLookPreVerdict::Skip;
    };
    if !input.has_actor
        || input.has_hot_bg_party
        || input.has_follow_player
        || input.party_companion
        || input.hunt_target_scan_pending
    {
        return GroundLookPreVerdict::Skip;
    }
    if input.ground_looked_at.as_deref() == Some(spot_id) {
        return GroundLookPreVerdict::Skip;
    }
    if input.empty_ground.as_deref().unwrap_or("") == spot_id {
        return GroundLookPreVerdict::Skip;
    }
    GroundLookPreVerdict::ProbeMatchup
}

#[derive(Debug, Clone)]
pub struct GroundLookPostInput {
    pub ready_admits: bool,
    pub look: String,
    pub spot_id: String,
    pub tried_spot_id: Option<String>,
    pub tried_look: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroundLookPostOutput {
    pub outcome: String,
    pub clear_readying: bool,
    pub set_readying: bool,
    pub reset_look_state: bool,
    pub raise_empty: bool,
}

pub fn bot_decision_svc_ground_look_post(input: &GroundLookPostInput) -> GroundLookPostOutput {
    if input.ready_admits {
        let again = (input.look == "summon" || input.look == "wait")
            && input.tried_spot_id.as_deref() == Some(input.spot_id.as_str())
            && input.tried_look.as_deref() == Some(input.look.as_str());
        if !input.look.is_empty() && !again {
            let set_readying = input.look != "rest";
            let outcome = if input.look == "wait" {
                String::new()
            } else {
                input.look.clone()
            };
            return GroundLookPostOutput {
                outcome,
                clear_readying: !set_readying,
                set_readying,
                reset_look_state: true,
                raise_empty: false,
            };
        }
    }
    GroundLookPostOutput {
        outcome: "raised".to_string(),
        clear_readying: true,
        set_readying: false,
        reset_look_state: false,
        raise_empty: true,
    }
}

#[derive(Debug, Clone)]
pub struct SuggestPreambleInput {
    pub available: bool,
    pub blockers: Vec<String>,
    pub mode: String,
    pub party_stance: Option<String>,
    pub has_target: bool,
    pub target_dead_is_false: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestPreambleOutput {
    pub resolved: bool,
    pub run_hunting: bool,
    pub action: String,
    pub reason: String,
    pub include_leader: bool,
    pub include_target: bool,
}

pub fn bot_decision_svc_suggest_preamble(input: &SuggestPreambleInput) -> SuggestPreambleOutput {
    let make = |action: &str, reason: &str, include_leader: bool, include_target: bool| {
        SuggestPreambleOutput {
            resolved: true,
            run_hunting: false,
            action: action.to_string(),
            reason: reason.to_string(),
            include_leader,
            include_target,
        }
    };

    if !input.available {
        return make("idle", "missing_status", false, false);
    }
    if input.blockers.iter().any(|b| b == "dead") {
        return make("wait_for_revive", "dead", false, false);
    }
    if input.mode == "resting" {
        return make("recover", "already_resting", false, false);
    }
    let low_hp = input.blockers.iter().any(|b| b == "low_hp");
    let low_mp = input.blockers.iter().any(|b| b == "low_mp");
    if low_hp || low_mp {
        return make(
            "rest",
            if low_hp { "low_hp" } else { "low_mp" },
            false,
            false,
        );
    }
    if input.mode == "following" {
        if input.blockers.iter().any(|b| b == "too_far_from_leader") {
            return make("catch_up_to_leader", "too_far_from_leader", true, false);
        }
        if input.has_target {
            return make("assist_leader", "leader_has_target", false, true);
        }
        let action = if input.party_stance.as_deref() == Some("stay") {
            "hold_position"
        } else {
            "follow_leader"
        };
        return make(action, "party_stance", false, false);
    }
    if input.has_target && input.target_dead_is_false {
        let action = if input.mode == "pk_hunting" {
            "attack_player"
        } else {
            "attack_target"
        };
        return make(action, "active_target", false, true);
    }
    if input.mode == "hunting" {
        return SuggestPreambleOutput {
            resolved: false,
            run_hunting: true,
            action: String::new(),
            reason: String::new(),
            include_leader: false,
            include_target: false,
        };
    }
    make("search_locally", "default", false, false)
}

#[derive(Debug, Clone)]
pub struct HuntingBranchInput {
    pub hunt: bool,
    pub forbidden_spot: bool,
    pub arrived: bool,
    pub has_spot: bool,
    pub same_physical_as_spot: bool,
    pub displaced: bool,
    pub planned_on: bool,
    pub completed_visit: bool,
    pub economy_decided_false: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HuntingBranchVerdict {
    ArrivedOrPlanned,
    Displaced,
    NeedSpotFallback,
    NoSpotAwait,
    NoSpotSelected,
    MoveToSpot,
}

pub fn bot_decision_svc_hunting_branch(input: &HuntingBranchInput) -> HuntingBranchVerdict {
    let at_planned = if input.has_spot {
        input.same_physical_as_spot
    } else {
        !input.displaced && input.planned_on
    };
    if input.hunt && !input.forbidden_spot && (input.arrived || at_planned) {
        return HuntingBranchVerdict::ArrivedOrPlanned;
    }
    if input.displaced {
        return HuntingBranchVerdict::Displaced;
    }
    if (input.completed_visit || input.forbidden_spot) && !input.has_spot {
        return HuntingBranchVerdict::NeedSpotFallback;
    }
    if !input.has_spot {
        return if input.economy_decided_false {
            HuntingBranchVerdict::NoSpotAwait
        } else {
            HuntingBranchVerdict::NoSpotSelected
        };
    }
    HuntingBranchVerdict::MoveToSpot
}

pub fn bot_decision_svc_ground_look_decision(
    look: &str,
    normal_reason: &str,
    raised_reason: &str,
) -> (&'static str, String) {
    match look {
        "rest" => ("rest", "ground_needs_rest".to_string()),
        "summon" => ("summon", "ground_needs_pet".to_string()),
        "raised" => ("search_locally", raised_reason.to_string()),
        _ => ("search_locally", normal_reason.to_string()),
    }
}

// ---------------------------------------------------------------------------
// 4. BotAmbientDirector (`bot_ambient_*`)
// ---------------------------------------------------------------------------

pub const DEFAULT_SCENE_COOLDOWN_MS: f64 = 3.0 * 60.0 * 1000.0;
pub const DEFAULT_PAIR_COOLDOWN_MS: f64 = 90.0 * 1000.0;
pub const DEFAULT_SCENE_TTL_MS: f64 = 8.0 * 1000.0;
pub const DEFAULT_STATE_TTL_MS: f64 = 5.0 * 1000.0;
pub const MAX_REASON_CHARS: u32 = 120;
pub const MOODS: [&str; 6] = ["calm", "focused", "sociable", "restless", "tired", "guarded"];

#[derive(Debug, Clone)]
pub struct AmbientConfigInput {
    pub ambient_scenes_enabled_raw: Option<String>,
    pub ambient_scene_cooldown_ms: f64,
    pub ambient_pair_cooldown_ms: f64,
    pub ambient_scene_ttl_ms: f64,
    pub ambient_state_ttl_ms: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AmbientConfigOutput {
    pub enabled: bool,
    pub scene_cooldown_ms: f64,
    pub pair_cooldown_ms: f64,
    pub scene_ttl_ms: f64,
    pub state_ttl_ms: f64,
}

fn parse_ambient_bool(raw: Option<&str>, fallback: bool) -> bool {
    match raw {
        None | Some("") => fallback,
        Some(s) => {
            let lower = s.to_lowercase();
            matches!(lower.as_str(), "1" | "true" | "yes" | "on")
        }
    }
}

#[inline]
fn num_or_fallback(v: f64, fallback: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

pub fn bot_ambient_config(input: &AmbientConfigInput) -> AmbientConfigOutput {
    let enabled = parse_ambient_bool(input.ambient_scenes_enabled_raw.as_deref(), true);
    let scene_cd = num_or_fallback(input.ambient_scene_cooldown_ms, DEFAULT_SCENE_COOLDOWN_MS);
    let pair_cd = num_or_fallback(input.ambient_pair_cooldown_ms, DEFAULT_PAIR_COOLDOWN_MS);
    let scene_ttl = num_or_fallback(input.ambient_scene_ttl_ms, DEFAULT_SCENE_TTL_MS);
    let state_ttl = num_or_fallback(input.ambient_state_ttl_ms, DEFAULT_STATE_TTL_MS);

    AmbientConfigOutput {
        enabled,
        scene_cooldown_ms: crate::js_max(30_000.0, scene_cd),
        pair_cooldown_ms: crate::js_max(30_000.0, pair_cd),
        scene_ttl_ms: crate::js_max(2_500.0, scene_ttl),
        state_ttl_ms: crate::js_max(1_000.0, state_ttl),
    }
}

pub fn bot_ambient_clean(value: &str, max_chars: u32) -> String {
    clean_ws_utf16(value, max_chars as usize)
}

pub fn bot_ambient_pair_key(a_id: f64, b_id: f64) -> String {
    let a = if a_id.is_finite() { a_id } else { 0.0 };
    let b = if b_id.is_finite() { b_id } else { 0.0 };
    if crate::f64_cmp_asc(a, b) == Ordering::Greater {
        format!("{}:{}", js_num_to_string(b), js_num_to_string(a))
    } else {
        format!("{}:{}", js_num_to_string(a), js_num_to_string(b))
    }
}

#[inline]
fn ambient_ratio(current: f64, max: f64) -> f64 {
    let max_val = num_or_fallback(max, 0.0);
    if max_val <= 0.0 {
        return 1.0;
    }
    let cur_val = num_or_fallback(current, max_val);
    crate::clamp(cur_val / max_val, 0.0, 1.0)
}

#[derive(Debug, Clone)]
pub struct AmbientMoodInput {
    pub has_actor: bool,
    pub dead: bool,
    pub plan: Option<String>,
    pub hp: f64,
    pub max_hp: f64,
    pub mp: f64,
    pub max_mp: f64,
    pub commerce_active: bool,
    pub party_duty: bool,
    pub last_social_event: Option<String>,
    pub primary_drive: Option<String>,
    pub sociability: f64,
    pub restlessness: f64,
    pub no_target_ticks: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmbientMoodOutput {
    pub mood: String,
    pub intent: String,
    pub reason: String,
}

pub fn bot_ambient_derive_mood(input: &AmbientMoodInput) -> AmbientMoodOutput {
    let out = |mood: &str, intent: &str, reason: &str| AmbientMoodOutput {
        mood: mood.to_string(),
        intent: intent.to_string(),
        reason: reason.to_string(),
    };
    if !input.has_actor {
        return out("calm", "keep_ready", "missing_actor");
    }
    let plan = input.plan.as_deref();
    if input.dead || plan == Some("dead") {
        return out("tired", "recover", "dead_or_recovering");
    }
    let hp = ambient_ratio(input.hp, input.max_hp);
    let mp = ambient_ratio(input.mp, input.max_mp);
    if hp < 0.35 || mp < 0.20 || (plan == Some("resting") && (hp < 0.65 || mp < 0.45)) {
        return out("tired", "recover", "low_vitals");
    }
    if input.commerce_active || plan == Some("shopping") || plan == Some("merchant") {
        return out("focused", "complete_errand", "commerce_or_errand");
    }
    if input.party_duty || plan == Some("following") {
        return out("focused", "support_party", "party_duty");
    }
    if matches!(
        input.last_social_event.as_deref(),
        Some("insulted" | "party_kicked" | "party_dismissed")
    ) {
        return out("guarded", "keep_distance", "recent_social_harm");
    }
    let sociability = num_or_fallback(input.sociability, 0.5);
    if input.primary_drive.as_deref() == Some("social") || sociability >= 0.76 {
        return out("sociable", "seek_company", "social_persona");
    }
    let no_target_ticks = if input.no_target_ticks.is_nan() || input.no_target_ticks == 0.0 {
        0.0
    } else {
        input.no_target_ticks
    };
    let restlessness = num_or_fallback(input.restlessness, 0.5);
    if no_target_ticks >= 3.0 || (plan == Some("resting") && restlessness >= 0.68) {
        return out("restless", "look_for_activity", "idle_or_restless");
    }
    if matches!(
        input.primary_drive.as_deref(),
        Some("progression" | "wealth")
    ) {
        return out("focused", "complete_run", "goal_persona");
    }
    out("calm", "keep_ready", "stable_state")
}

#[derive(Debug, Clone)]
pub struct AmbientSnapshotFormatInput {
    pub mood: Option<String>,
    pub intent: Option<String>,
    pub reason: Option<String>,
    pub updated_at: f64,
    pub last_scene_at: f64,
    pub now: f64,
    pub scene_cooldown_ms: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AmbientSnapshotFormatOutput {
    pub mood: String,
    pub intent: String,
    pub reason: String,
    pub updated_at: f64,
    pub cooldown_remaining_ms: f64,
}

pub fn bot_ambient_snapshot_meta(
    input: &AmbientSnapshotFormatInput,
) -> AmbientSnapshotFormatOutput {
    let mood = match input.mood.as_deref() {
        Some(m) if MOODS.contains(&m) => m.to_string(),
        _ => "calm".to_string(),
    };
    let intent = non_empty(input.intent.as_deref())
        .unwrap_or("keep_ready")
        .to_string();
    let reason = non_empty(input.reason.as_deref())
        .unwrap_or("stable_state")
        .to_string();
    let updated_at = if input.updated_at.is_nan() || input.updated_at == 0.0 {
        input.now
    } else {
        input.updated_at
    };
    let last_scene_at = if input.last_scene_at.is_nan() || input.last_scene_at == 0.0 {
        0.0
    } else {
        input.last_scene_at
    };
    let rem = last_scene_at + input.scene_cooldown_ms - input.now;
    let cooldown_remaining_ms = crate::js_max(0.0, rem);
    AmbientSnapshotFormatOutput {
        mood,
        intent,
        reason,
        updated_at,
        cooldown_remaining_ms,
    }
}

#[derive(Debug, Clone)]
pub struct AmbientCandidateInput {
    pub is_bot: bool,
    pub online: bool,
    pub party_companion: bool,
    pub plan: Option<String>,
    pub in_conversation: bool,
    pub has_ambient_scene: bool,
    pub commerce_active: bool,
    pub has_loc: bool,
    pub loc_x: f64,
    pub loc_y: f64,
    pub last_scene_at: f64,
}

#[derive(Debug, Clone)]
pub struct AmbientEligibleInput {
    pub enabled: bool,
    pub same_session: bool,
    pub initiator: AmbientCandidateInput,
    pub responder: AmbientCandidateInput,
    pub conversation_range: f64,
    pub pair_last_scene_at: f64,
    pub pair_cooldown_ms: f64,
    pub scene_cooldown_ms: f64,
    pub now: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AmbientEligibleOutput {
    pub ok: bool,
    pub reason: Option<String>,
    pub distance: Option<f64>,
    pub retry_after_ms: Option<f64>,
}

pub fn bot_ambient_eligible(input: &AmbientEligibleInput) -> AmbientEligibleOutput {
    let fail = |reason: &str, distance: Option<f64>, retry: Option<f64>| AmbientEligibleOutput {
        ok: false,
        reason: Some(reason.to_string()),
        distance,
        retry_after_ms: retry,
    };

    if !input.enabled {
        return fail("ambient_disabled", None, None);
    }
    let a = &input.initiator;
    let b = &input.responder;
    if !a.is_bot || !b.is_bot {
        return fail("bot_only_scene", None, None);
    }
    if !a.online || !b.online {
        return fail("offline", None, None);
    }
    if input.same_session {
        return fail("same_session", None, None);
    }
    if a.party_companion || b.party_companion {
        return fail("player_companion", None, None);
    }
    if a.plan.as_deref() != Some("resting") || b.plan.as_deref() != Some("resting") {
        return fail("not_resting", None, None);
    }
    if a.in_conversation || b.in_conversation || a.has_ambient_scene || b.has_ambient_scene {
        return fail("scene_active", None, None);
    }
    if a.commerce_active || b.commerce_active {
        return fail("commerce_active", None, None);
    }

    let distance = if a.has_loc && b.has_loc {
        let ax = num_or_fallback(a.loc_x, 0.0);
        let ay = num_or_fallback(a.loc_y, 0.0);
        let bx = num_or_fallback(b.loc_x, 0.0);
        let by = num_or_fallback(b.loc_y, 0.0);
        Some(bot_status_distance_xy(ax, ay, bx, by))
    } else {
        None
    };

    if let Some(d) = distance {
        if d > input.conversation_range {
            return fail("too_far", Some(d), None);
        }
    }

    let pair_at = if input.pair_last_scene_at.is_nan() || input.pair_last_scene_at == 0.0 {
        0.0
    } else {
        input.pair_last_scene_at
    };
    if pair_at != 0.0 && input.now - pair_at < input.pair_cooldown_ms {
        return fail(
            "pair_cooldown",
            None,
            Some(input.pair_cooldown_ms - (input.now - pair_at)),
        );
    }

    let bot_cd = [a.last_scene_at, b.last_scene_at].iter().any(|&at| {
        !at.is_nan() && at != 0.0 && input.now - at < input.scene_cooldown_ms
    });
    if bot_cd {
        return fail("bot_cooldown", None, None);
    }

    AmbientEligibleOutput {
        ok: true,
        reason: None,
        distance,
        retry_after_ms: None,
    }
}

#[inline]
pub fn bot_ambient_scene_expired(expires_at: f64, now: f64) -> bool {
    let exp = if expires_at.is_nan() || expires_at == 0.0 {
        0.0
    } else {
        expires_at
    };
    exp <= now
}

pub fn bot_ambient_expired_pair_indices(
    timestamps: &[f64],
    now: f64,
    pair_cooldown_ms: f64,
) -> Vec<u32> {
    let mut out = Vec::new();
    for (idx, &at) in timestamps.iter().enumerate() {
        if now - at >= pair_cooldown_ms {
            out.push(idx as u32);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bot_status_ratio_and_distance() {
        assert_eq!(bot_status_ratio(50.0, 100.0), 0.5);
        assert_eq!(bot_status_ratio(150.0, 100.0), 1.0);
        assert_eq!(bot_status_ratio(-10.0, 100.0), 0.0);
        assert_eq!(bot_status_ratio(50.0, 0.0), 0.0);
        assert_eq!(bot_status_ratio(50.0, f64::NAN), 0.0);
        assert!(bot_status_ratio(f64::NAN, 100.0).is_nan());
        assert_eq!(bot_status_distance_xy(0.0, 0.0, 3.0, 4.0), 5.0);
    }

    #[test]
    fn test_bot_status_decision_summary() {
        assert_eq!(bot_status_decision_summary(None, "decision"), "none");
        let d = DecisionSummaryInput {
            score_text: Some("12.5".to_string()),
            reasons: vec!["a".into(), "b".into(), "c".into(), "d".into()],
            target_name: Some("Gremlin".into()),
            ..Default::default()
        };
        assert_eq!(
            bot_status_decision_summary(Some(&d), "target"),
            "Gremlin score 12.5 / a, b, c"
        );
        let combat = DecisionSummaryInput {
            skill_id: Some("1204".to_string()),
            action: Some("attack".to_string()),
            reason: Some("buff".to_string()),
            ..Default::default()
        };
        assert_eq!(
            bot_status_decision_summary(Some(&combat), "combat"),
            "skill 1204 / buff"
        );
        let pvp = DecisionSummaryInput {
            action: Some("flee".to_string()),
            threat_id: Some("999".to_string()),
            ..Default::default()
        };
        assert_eq!(
            bot_status_decision_summary(Some(&pvp), "pvp"),
            "flee vs 999"
        );
    }

    #[test]
    fn test_bot_status_classify_and_summarize() {
        let out = bot_status_classify(&StatusClassifyInput {
            hp: 50.0,
            max_hp: 100.0,
            mp: 10.0,
            max_mp: 100.0,
            base_run_spd: 120.0,
            collective_run_spd: 153.0,
            dead: false,
            has_pvp_defense: false,
            pvp_defense_action: None,
            has_clan_hall_visit: false,
            plan: Some("hunting".to_string()),
            resume_after_buff_reason: None,
            has_target: true,
            bot_stay: false,
            needs_rest_both: false,
            needs_rest_hp: false,
            needs_rest_mp: true,
            stuck_ticks: 3.0,
            leader_distance: 1500.0,
            no_target_ticks: 3.0,
            debuff_remaining_ms: vec![1500.0, 2499.0],
        });
        assert_eq!(out.hp_pct, 0.5);
        assert_eq!(out.mp_pct, 0.1);
        assert_eq!(out.speed_multiplier, 153.0 / 120.0);
        assert_eq!(out.mode, "hunting");
        assert_eq!(out.intent, "fight_target");
        assert_eq!(
            out.blockers,
            vec!["low_mp", "stuck", "too_far_from_leader", "no_targets_nearby"]
        );
        assert_eq!(out.debuff_remaining_secs, vec![2.0, 2.0]);

        let text = bot_status_summarize(&StatusSummaryInput {
            name: "BotA".into(),
            mode: "hunting".into(),
            intent: "find_target".into(),
            role: "dps".into(),
            hp_pct: 0.874,
            mp_pct: 0.505,
            target_name: Some("Wolf".into()),
            spot_name: None,
            home_region: Some("Gludio".into()),
            home_visitor: true,
            social: None,
            ambient: None,
            inference: None,
            role_decision: None,
            target_score: None,
            combat: Some(StatusSummaryActionScore {
                head: "101".into(),
                score: "na".into(),
            }),
            pvp: None,
            build: None,
            path_town: true,
            buffs_refresh: true,
            blockers: vec!["stuck".into()],
        });
        assert_eq!(
            text,
            "BotA: mode=hunting intent=find_target role=dps home=Gludio:visitor hp=87% mp=51% target=Wolf combat=101/na path=town buffs=refresh blockers=stuck"
        );
    }

    #[test]
    fn test_brain_ctx_keywords_and_filters() {
        assert!(bot_brain_ctx_text_requests_inventory("How many Soulshots do you have?"));
        assert!(bot_brain_ctx_text_requests_inventory("\u{0447}\u{0442}\u{043e} \u{0432} \u{0438}\u{043d}\u{0432}\u{0435}\u{043d}\u{0442}\u{0430}\u{0440}\u{0435}?"));
        assert!(!bot_brain_ctx_text_requests_inventory("itemsList"));
        assert!(bot_brain_ctx_text_requests_skills("cast Wind Walk please"));
        assert!(bot_brain_ctx_text_requests_skills("\u{0435}\u{0441}\u{0442}\u{044c} \u{0441}\u{043f}\u{043e}\u{0439}\u{043b}?"));
        assert!(!bot_brain_ctx_text_requests_skills("skillful"));
        assert_eq!(bot_brain_ctx_slot_name(7.0), Some("weapon"));
        assert_eq!(bot_brain_ctx_slot_name(13.0), None);
        assert_eq!(bot_brain_ctx_pct(f64::NAN), 0.0);
        assert_eq!(bot_brain_ctx_pct(0.555), 56.0);

        let items: Vec<ContextItemInput> = (0..15)
            .map(|i| ContextItemInput {
                self_id: if i == 0 { 57.0 } else { 100.0 + i as f64 },
                equipped: i > 0,
                consumable: false,
            })
            .collect();
        let f1 = bot_brain_ctx_filter_notable_items(&items, 1463.0, false);
        assert_eq!(f1.indices.len(), 12);
        assert!(f1.truncated);
        let f2 = bot_brain_ctx_filter_notable_items(&items, 1463.0, true);
        assert_eq!(f2.indices.len(), 15);
        assert!(!f2.truncated);

        let sk = bot_brain_ctx_filter_skills(&[true, false, false, true], false);
        assert_eq!(sk.active_indices, vec![1, 2]);
        assert_eq!(sk.passive_count, 2);
        assert!(!sk.truncated);
    }

    #[test]
    fn test_decision_svc_rules() {
        let key = bot_decision_svc_occupation_key(&[
            OccupationVal::Str("shopping".into()),
            OccupationVal::Null,
            OccupationVal::Str("buy".into()),
            OccupationVal::Num(1463.0),
            OccupationVal::Null,
            OccupationVal::Str("Giran\n\"East\"".into()),
            OccupationVal::Null,
            OccupationVal::Null,
            OccupationVal::Bool(false),
        ]);
        assert_eq!(
            key,
            r#"["shopping",null,"buy",1463,null,"Giran\n\"East\"",null,null,false]"#
        );

        assert!(bot_decision_svc_waiting_check(&WaitingCheckInput {
            retry_at: 0.0,
            now: 1000.0,
            leaf_activity: Some("shopping".into()),
            leaf_key: Some("k1".into()),
            wait_activity_key: Some("k1".into()),
            decision_seq: SeqValue::Num(10.0),
            wait_decision_seq: SeqValue::Num(10.0),
            held_spot_allowed: false,
        }));
        assert!(!bot_decision_svc_waiting_check(&WaitingCheckInput {
            retry_at: 0.0,
            now: 1000.0,
            leaf_activity: Some("shopping".into()),
            leaf_key: Some("k1".into()),
            wait_activity_key: Some("k1".into()),
            decision_seq: SeqValue::Num(11.0),
            wait_decision_seq: SeqValue::Num(10.0),
            held_spot_allowed: false,
        }));

        // Summoner at full MP unable to afford summon must return "" (not "rest").
        assert_eq!(
            bot_decision_svc_ready_look(&ReadyLookInput {
                has_pet: false,
                pet_rested: false,
                pet_heal_waits: false,
                summon_skill_mp_costs: vec![1200.0],
                has_castable_summon: false,
                mp: 1000.0,
                max_mp: 1000.0,
                rest_waits_for_mana: true,
            }),
            ""
        );
        // Summoner missing MP with maxMp high enough -> "rest".
        assert_eq!(
            bot_decision_svc_ready_look(&ReadyLookInput {
                has_pet: false,
                pet_rested: false,
                pet_heal_waits: false,
                summon_skill_mp_costs: vec![70.0],
                has_castable_summon: false,
                mp: 10.0,
                max_mp: 900.0,
                rest_waits_for_mana: true,
            }),
            "rest"
        );
    }

    #[test]
    fn test_ambient_director_rules() {
        let cfg = bot_ambient_config(&AmbientConfigInput {
            ambient_scenes_enabled_raw: Some("ON".into()),
            ambient_scene_cooldown_ms: 1000.0,
            ambient_pair_cooldown_ms: f64::NAN,
            ambient_scene_ttl_ms: 100.0,
            ambient_state_ttl_ms: f64::NAN,
        });
        assert!(cfg.enabled);
        assert_eq!(cfg.scene_cooldown_ms, 30_000.0);
        assert_eq!(cfg.pair_cooldown_ms, DEFAULT_PAIR_COOLDOWN_MS);
        assert_eq!(cfg.scene_ttl_ms, 2_500.0);
        assert_eq!(cfg.state_ttl_ms, DEFAULT_STATE_TTL_MS);

        assert_eq!(bot_ambient_pair_key(200.0, 100.0), "100:200");
        assert_eq!(bot_ambient_clean("  hello   world \n ", 8), "hello wo");

        let mood = bot_ambient_derive_mood(&AmbientMoodInput {
            has_actor: true,
            dead: false,
            plan: Some("resting".into()),
            hp: 20.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            commerce_active: false,
            party_duty: false,
            last_social_event: None,
            primary_drive: Some("social".into()),
            sociability: 0.9,
            restlessness: 0.2,
            no_target_ticks: 0.0,
        });
        assert_eq!(mood.mood, "tired");
        assert_eq!(mood.reason, "low_vitals");

        let cand = AmbientCandidateInput {
            is_bot: true,
            online: true,
            party_companion: false,
            plan: Some("resting".into()),
            in_conversation: false,
            has_ambient_scene: false,
            commerce_active: false,
            has_loc: true,
            loc_x: 0.0,
            loc_y: 0.0,
            last_scene_at: 0.0,
        };
        let elig = bot_ambient_eligible(&AmbientEligibleInput {
            enabled: true,
            same_session: false,
            initiator: cand.clone(),
            responder: cand,
            conversation_range: 800.0,
            pair_last_scene_at: 1000.0,
            pair_cooldown_ms: 90_000.0,
            scene_cooldown_ms: 180_000.0,
            now: 2000.0,
        });
        assert!(!elig.ok);
        assert_eq!(elig.reason.as_deref(), Some("pair_cooldown"));
        assert_eq!(elig.retry_after_ms, Some(89_000.0));
    }
}
