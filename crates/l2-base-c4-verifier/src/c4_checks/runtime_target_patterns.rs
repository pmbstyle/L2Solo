#![forbid(unsafe_code)]
//! Text/pattern scanners and forbidden-token guards for the C4 runtime target matrix.
//! Banned substrings are constructed from fragments so this module itself stays clean.

use super::{contains_word, contains_word_ci, contains_word_low, is_word_byte, split_crlf_lines, OVal};

pub const TARGET_CLASSES: [&str; 4] = [
    "C4-canonical-public",
    "C4-canonical-internal",
    "L2Solo-policy",
    "configurable",
];
pub const AUTHORITY_LABELS: [&str; 3] = ["C4-public", "C4-internal-canonical", "L2Solo-policy"];
pub const STATUSES: [&str; 2] = ["resolved", "runtime-handoff"];
pub const CONFIDENCES: [&str; 2] = ["high", "medium-high"];
pub const REFERENCE_PERFECT_ZERO_FIELDS: [&str; 9] = [
    "semanticUnresolved",
    "referenceLimitations",
    "dataGaps",
    "openUnresolvedDivergences",
    "referenceProofDebt",
    "explicitCeiling",
    "C4OutOfScope",
    "mediumConfidenceOpen",
    "modelSyncDebt",
];
pub const RUNTIME_OBLIGATION_SCOPES: [&str; 1] = ["runtime-equivalence"];
pub const UNRESOLVED_DIVERGENCE_CLASSIFICATIONS: [&str; 3] = [
    "data_gap",
    "unresolved_authority",
    "data_audit_pending",
];
pub const ITEM_TEXT_SKIP_KEYS: [&str; 16] = [
    "id",
    "componentId",
    "targetClass",
    "authorityLabel",
    "status",
    "evidenceConfidence",
    "handoffIssue",
    "openIssue",
    "handoffIssues",
    "openIssues",
    "ruleIds",
    "relatedRuleIds",
    "semanticItemIds",
    "signOffRef",
    "issueRefs",
    "",
];
pub const ZERO_SCAN_ITEM_SKIP: [&str; 18] = [
    "id",
    "componentId",
    "targetClass",
    "authorityLabel",
    "status",
    "evidenceConfidence",
    "handoffIssue",
    "openIssue",
    "handoffIssues",
    "openIssues",
    "ruleIds",
    "relatedRuleIds",
    "semanticItemIds",
    "signOffRef",
    "issueRefs",
    "appliedRuleIds",
    "affectedRuleIds",
    "componentCount",
];

/// Builds `(needle, word_bounded, label)` entries without storing literal banned tokens.
pub fn build_forbidden_tokens() -> Vec<(String, bool, &'static str)> {
    let j = |parts: &[&str]| parts.concat();
    vec![
        (j(&["_", "va", "ult"]), false, "private archive path token"),
        (j(&["/", "ho", "me", "/"]), false, "local absolute home path"),
        (j(&["l2", "of", "f"]), false, "private client build token"),
        (j(&["p", "ts"]), true, "private client edition token"),
        (j(&["c4_", "p", "ts"]), false, "private archive token"),
        (j(&["pre", "m_c4"]), false, "private archive prefix token"),
        (j(&["post", "pacific"]), false, "private archive token"),
        (j(&["script", ".7z"]), false, "private archive filename"),
        (j(&["item", "data"]), false, "private script filename"),
        (j(&["skill", "data"]), false, "private script filename"),
        (j(&["pc_", "para", "meter"]), false, "private script filename"),
        (j(&["npc", "data"]), false, "private script filename"),
        (j(&["dye", "data"]), false, "private script filename"),
        (j(&["pet", "data"]), false, "private script filename"),
        (j(&["multi", "sell"]), false, "private script filename"),
        (j(&["skill", "acquire"]), false, "private script filename"),
        (j(&["setting", ".txt"]), false, "private script filename"),
        (j(&["castle", "data"]), false, "private script filename"),
        (j(&["door", "data"]), false, "private script filename"),
        (j(&["deco", "data"]), false, "private script filename"),
        (j(&["npc", "pos"]), false, "private script filename"),
        (j(&["manor", "data.txt"]), false, "private script filename"),
        (j(&["ai", ".obj"]), false, "private compiled script filename"),
        (j(&["tax_", "sysget_rate"]), false, "private reference script key"),
        (j(&["tribute_", "rate"]), false, "private reference script key"),
        (j(&["+0x", "87c"]), true, "private reference struct offset"),
        (j(&["hu", "zaro"]), false, "forbidden reference token"),
    ]
}

fn find_ci_substr(hay: &str, needle: &str) -> Option<(usize, usize)> {
    let hb = hay.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || nb.len() > hb.len() {
        return None;
    }
    for i in 0..=(hb.len() - nb.len()) {
        if hb[i..i + nb.len()].eq_ignore_ascii_case(nb) {
            return Some((i, i + nb.len()));
        }
    }
    None
}

fn find_ci_word(hay: &str, needle: &str) -> Option<(usize, usize)> {
    let hb = hay.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || nb.len() > hb.len() {
        return None;
    }
    for i in 0..=(hb.len() - nb.len()) {
        if hb[i..i + nb.len()].eq_ignore_ascii_case(nb) {
            let left = i == 0 || !is_word_byte(hb[i - 1]);
            let right = i + nb.len() == hb.len() || !is_word_byte(hb[i + nb.len()]);
            if left && right {
                return Some((i, i + nb.len()));
            }
        }
    }
    None
}

fn cached_forbidden_tokens() -> &'static [(String, bool, &'static str)] {
    static TOKENS: std::sync::OnceLock<Vec<(String, bool, &'static str)>> =
        std::sync::OnceLock::new();
    TOKENS.get_or_init(build_forbidden_tokens)
}

pub fn scan_forbidden_text(text: &str, where_label: &str, errors: &mut Vec<String>) {
    let forbidden = cached_forbidden_tokens();
    let low = text.to_ascii_lowercase();
    let hits: Vec<&(String, bool, &'static str)> = forbidden
        .iter()
        .filter(|(needle, _, _)| low.contains(needle.as_str()))
        .collect();
    if hits.is_empty() {
        return;
    }
    for (idx, line) in split_crlf_lines(text).iter().enumerate() {
        for (needle, word_bounded, label) in &hits {
            let hit = if *word_bounded {
                if needle.starts_with('+') {
                    let hb = line.as_bytes();
                    let nb = needle.as_bytes();
                    (0..=hb.len().saturating_sub(nb.len())).find_map(|i| {
                        if i + nb.len() <= hb.len()
                            && hb[i..i + nb.len()].eq_ignore_ascii_case(nb)
                            && (i + nb.len() == hb.len() || !is_word_byte(hb[i + nb.len()]))
                        {
                            Some((i, i + nb.len()))
                        } else {
                            None
                        }
                    })
                } else {
                    find_ci_word(line, needle)
                }
            } else {
                find_ci_substr(line, needle)
            };
            if let Some((s, e)) = hit {
                errors.push(format!(
                    "{where_label}:{}: forbidden {label} (\"{}\")",
                    idx + 1,
                    &line[s..e]
                ));
            }
        }
    }
}

/// Checks `/\bGoal (?:v)?1[23]\b/` (case-sensitive, matching JS).
fn has_goal_stale_re(s: &str) -> bool {
    for tok in ["Goal v12", "Goal v13", "Goal 12", "Goal 13"] {
        if contains_word(s, tok) {
            return true;
        }
    }
    false
}

fn has_goal_v14_lean_context(s: &str) -> bool {
    let terms = [
        "Lean",
        "lean",
        "completeness",
        "Aeneas",
        "bridge maximization",
        "bridge-maximization",
        "historical",
        "history",
    ];
    terms.iter().any(|t| contains_word(s, t))
}

pub fn goal_wording_reasons(text: &str) -> Vec<&'static str> {
    let mut reasons = Vec::new();
    if has_goal_stale_re(text) {
        reasons.push("still targets Goal v12/Goal v13 (use Goal v14 Lean completeness + Goal v15 one-pass clean-core runtime)");
    }
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let mut next_match: Option<(usize, usize)> = None;
        for tok in ["Goal v14", "Goal 14"] {
            if let Some((s, e)) = find_word_from(text, tok, pos) {
                if next_match.is_none_or(|(cs, _)| s < cs) {
                    next_match = Some((s, e));
                }
            }
        }
        let Some((s, e)) = next_match else { break };
        let win_start = floor_char_boundary(text, s.saturating_sub(70));
        let win_end = ceil_char_boundary(text, (s + 110).min(bytes.len()));
        let window = format!("{} {}", &text[win_start..s], &text[s..win_end]);
        if !has_goal_v14_lean_context(&window) {
            reasons.push("mentions Goal v14 in runtime context (runtime work is Goal v15 one-pass clean-core runtime; Goal v14 is Lean completeness only)");
        }
        pos = e;
    }
    reasons
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn ceil_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

fn find_word_from(hay: &str, needle: &str, start: usize) -> Option<(usize, usize)> {
    let hb = hay.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || start + nb.len() > hb.len() {
        return None;
    }
    for i in start..=(hb.len() - nb.len()) {
        if &hb[i..i + nb.len()] == nb {
            let left = i == 0 || !is_word_byte(hb[i - 1]);
            let right = i + nb.len() == hb.len() || !is_word_byte(hb[i + nb.len()]);
            if left && right {
                return Some((i, i + nb.len()));
            }
        }
    }
    None
}

pub fn runtime_field_goal_reasons(text: &str, where_label: &str) -> Vec<String> {
    let mut reasons: Vec<String> = goal_wording_reasons(text)
        .into_iter()
        .map(|r| format!("{where_label} {r}"))
        .collect();
    if !contains_word_ci(text, "goal v15") {
        reasons.push(format!(
            "{where_label} must name Goal v15 one-pass clean-core runtime"
        ));
    }
    reasons
}

pub fn names_v14_lean_and_v15_runtime(text: &str) -> bool {
    contains_word(text, "Goal v14")
        && contains_word(text, "Lean")
        && contains_word(text, "Aeneas")
        && contains_word_ci(text, "goal v15")
        && text.to_ascii_lowercase().contains("one-pass clean-core runtime")
}

/// Replaces negated phrases with spaces so scans allow "no open/TBD targets", "zero data gaps", etc.
pub fn strip_negated_unresolved(text: &str) -> String {
    let mut out = text.to_string();
    let neg_words = ["no", "not", "without", "zero", "none"];
    let nouns = [
        "explicit-ceilings/default",
        "explicit-ceiling/default",
        "explicit ceilings/default",
        "explicit ceiling/default",
        "explicit-ceilings",
        "explicit-ceiling",
        "explicit ceilings",
        "explicit ceiling",
        "out-of-scope",
        "out-of-target",
        "reference limitations",
        "reference limitation",
        "limitations",
        "limitation",
        "data-snapshot gaps",
        "data-snapshot gap",
        "data snapshot gaps",
        "data snapshot gap",
        "data-gaps",
        "data-gap",
        "data gaps",
        "data gap",
        "reference-gaps",
        "reference-gap",
        "reference gaps",
        "reference gap",
        "reference proof debt",
        "proof-debt",
        "proof debt",
        "partial-reference-refinement",
        "partial-reference-bridge",
        "partial-refinement",
        "partial-bridge",
        "needs-evidence",
        "need-evidence",
        "needs evidence",
        "need evidence",
        "open/tbd targets",
        "open/tbd target",
        "open/tbd divergences",
        "open/tbd divergence",
        "open/tbd questions",
        "open/tbd question",
        "open/tbd",
        "open or tbd targets",
        "open or tbd target",
        "open and tbd targets",
        "open and tbd target",
        "open, tbd targets",
        "open, tbd target",
        "open targets",
        "open target",
        "open divergences",
        "open divergence",
        "open questions",
        "open question",
        "open",
        "unresolved divergences",
        "unresolved divergence",
        "unresolved questions",
        "unresolved question",
        "unresolved targets",
        "unresolved target",
        "unresolved",
        "provisional",
        "tbd",
        "pending",
        "unknown",
    ];

    // Fast pre-check so clean strings skip 18 full-string scans/allocations.
    let low_init = text.to_ascii_lowercase();
    let has_neg = neg_words.iter().any(|w| low_init.contains(w));
    let has_zero = low_init.contains('0');
    if !has_neg && !has_zero {
        return out;
    }

    // Scan left-to-right for `\b(no|not|without|zero|none)\s+(?:(?:a|an|the)\s+)?<noun>\b`
    if has_neg {
    let mut result = String::with_capacity(out.len());
    let mut i = 0usize;
    let bytes = out.as_bytes();
    while i < bytes.len() {
        let mut matched_end: Option<usize> = None;
        if i == 0 || !is_word_byte(bytes[i - 1]) {
            for nw in neg_words {
                if bytes[i..].len() > nw.len()
                    && bytes[i..i + nw.len()].eq_ignore_ascii_case(nw.as_bytes())
                    && bytes[i + nw.len()].is_ascii_whitespace()
                {
                    let mut j = i + nw.len();
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    // Optional article a|an|the
                    for art in ["the", "an", "a"] {
                        if bytes[j..].len() > art.len()
                            && bytes[j..j + art.len()].eq_ignore_ascii_case(art.as_bytes())
                            && bytes[j + art.len()].is_ascii_whitespace()
                        {
                            let mut k = j + art.len();
                            while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                                k += 1;
                            }
                            j = k;
                            break;
                        }
                    }
                    for noun in nouns {
                        let nb = noun.as_bytes();
                        if bytes[j..].len() >= nb.len()
                            && bytes[j..j + nb.len()].eq_ignore_ascii_case(nb)
                            && (j + nb.len() == bytes.len() || !is_word_byte(bytes[j + nb.len()]))
                        {
                            let end = j + nb.len();
                            if matched_end.is_none_or(|cur| end > cur) {
                                matched_end = Some(end);
                            }
                        }
                    }
                }
            }
        }
        if let Some(end) = matched_end {
            result.push(' ');
            i = end;
        } else {
            let Some(ch) = out[i..].chars().next() else { break; };
            result.push(ch);
            i += ch.len_utf8();
        }
    }
    out = result;
    }

    if !has_zero {
        return out;
    }

    // ZERO_COUNT_RE: `<term> (count|items?|entries?) (is|=|:)? 0`
    let zc_terms = [
        "reference proof debt",
        "proof-debt",
        "proof debt",
        "data-gaps",
        "data-gap",
        "data gaps",
        "data gap",
        "reference-gaps",
        "reference-gap",
        "reference gaps",
        "reference gap",
        "limitations",
        "limitation",
        "unresolved",
        "pending",
        "open",
    ];
    for term in zc_terms {
        if !low_init.contains(term) {
            continue;
        }
        let mut rebuilt = String::with_capacity(out.len());
        let b = out.as_bytes();
        let mut idx = 0;
        while idx < b.len() {
            let mut m_end = None;
            if (idx == 0 || !is_word_byte(b[idx - 1]))
                && b[idx..].len() > term.len()
                && b[idx..idx + term.len()].eq_ignore_ascii_case(term.as_bytes())
                && b[idx + term.len()].is_ascii_whitespace()
            {
                let mut j = idx + term.len();
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                for mid in ["entries", "entry", "items", "item", "count"] {
                    if b[j..].len() >= mid.len()
                        && b[j..j + mid.len()].eq_ignore_ascii_case(mid.as_bytes())
                        && (j + mid.len() == b.len() || !is_word_byte(b[j + mid.len()]))
                    {
                        let mut k = j + mid.len();
                        while k < b.len() && b[k].is_ascii_whitespace() {
                            k += 1;
                        }
                        if b[k..].len() >= 2 && b[k..k + 2].eq_ignore_ascii_case(b"is") && (k + 2 == b.len() || !is_word_byte(b[k + 2])) {
                            k += 2;
                        } else if b.get(k).is_some_and(|c| *c == b'=' || *c == b':') {
                            k += 1;
                        }
                        while k < b.len() && b[k].is_ascii_whitespace() {
                            k += 1;
                        }
                        if b.get(k) == Some(&b'0') && (k + 1 == b.len() || !is_word_byte(b[k + 1])) {
                            m_end = Some(k + 1);
                            break;
                        }
                    }
                }
            }
            if let Some(end) = m_end {
                rebuilt.push(' ');
                idx = end;
            } else {
                let Some(ch) = out[idx..].chars().next() else { break; };
                rebuilt.push(ch);
                idx += ch.len_utf8();
            }
        }
        out = rebuilt;
    }

    // ZERO_LEADING_RE: `\b0\s+(unresolved|open divergences?|reference limitations?|data gaps?|proof debt)\b`
    let zl_terms = [
        "open divergences",
        "open divergence",
        "reference limitations",
        "reference limitation",
        "data gaps",
        "data gap",
        "proof debt",
        "unresolved",
    ];
    let mut rebuilt = String::with_capacity(out.len());
    let b = out.as_bytes();
    let mut idx = 0;
    while idx < b.len() {
        let mut m_end = None;
        if (idx == 0 || !is_word_byte(b[idx - 1]))
            && b[idx] == b'0'
            && idx + 1 < b.len()
            && b[idx + 1].is_ascii_whitespace()
        {
            let mut j = idx + 1;
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            for term in zl_terms {
                if b[j..].len() >= term.len()
                    && b[j..j + term.len()].eq_ignore_ascii_case(term.as_bytes())
                    && (j + term.len() == b.len() || !is_word_byte(b[j + term.len()]))
                {
                    m_end = Some(j + term.len());
                    break;
                }
            }
        }
        if let Some(end) = m_end {
            rebuilt.push(' ');
            idx = end;
        } else {
            let Some(ch) = out[idx..].chars().next() else { break; };
            rebuilt.push(ch);
            idx += ch.len_utf8();
        }
    }
    rebuilt
}

fn contains_pair_low(low: &str, left_words: &[&str], right_words: &[&str]) -> bool {
    let bytes = low.as_bytes();
    for lw in left_words {
        let lb = lw.as_bytes();
        let mut start = 0usize;
        while let Some(rel) = low[start..].find(lw) {
            let pos = start + rel;
            if (pos == 0 || !is_word_byte(bytes[pos - 1]))
                && (pos + lb.len() == bytes.len() || !is_word_byte(bytes[pos + lb.len()]))
            {
                let mut j = pos + lb.len();
                if j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    for rw in right_words {
                        let rb = rw.as_bytes();
                        if bytes[j..].len() >= rb.len()
                            && &bytes[j..j + rb.len()] == rb
                            && (j + rb.len() == bytes.len() || !is_word_byte(bytes[j + rb.len()]))
                        {
                            return true;
                        }
                    }
                }
            }
            start = pos + 1;
            while start < bytes.len() && !low.is_char_boundary(start) {
                start += 1;
            }
        }
    }
    false
}

fn has_target_open_marker_low(low: &str) -> bool {
    let t = low.trim();
    if ["open", "tbd", "todo", "pending", "unresolved", "unknown"].contains(&t) {
        return true;
    }
    if contains_word_low(low, "tbd") || contains_word_low(low, "todo") {
        return true;
    }
    if contains_pair_low(
        low,
        &["to be"],
        &["decided", "determined", "confirmed", "defined", "resolved", "announced"],
    ) {
        return true;
    }
    if contains_pair_low(
        low,
        &["remain", "remains"],
        &["open", "undecided", "unresolved", "pending", "tbd"],
    ) {
        return true;
    }
    let nouns = ["target", "decision", "status", "default", "question", "item", "value", "choice"];
    let mods = ["open", "tbd", "unresolved", "pending", "undecided"];
    if contains_pair_low(low, &nouns, &mods)
        || (contains_pair_low(low, &nouns, &["is", "remain", "remains", "still", "currently"])
            && nouns.iter().any(|n| {
                low.contains(n) && mods.iter().any(|m| {
                    low.contains(m) && ["is", "remain", "remains", "still", "currently"].iter().any(|mid| {
                        low.contains(mid) && contains_word_low(low, &format!("{n} {mid} {m}"))
                    })
                })
            }))
    {
        return true;
    }
    if contains_pair_low(low, &["open"], &["target", "question", "item", "decision", "issue"]) {
        return true;
    }
    low.contains("open/tbd")
        || contains_word_low(low, "open-tbd")
        || contains_word_low(low, "open tbd")
        || contains_word_low(low, "currently open")
        || contains_word_low(low, "still open")
        || contains_word_low(low, "not decided")
        || contains_word_low(low, "not yet decided")
        || contains_word_low(low, "no decision yet")
        || contains_word_low(low, "no target yet")
        || contains_pair_low(low, &["pending"], &["decision", "target", "status"])
}

pub fn has_target_open_marker(text: &str) -> bool {
    has_target_open_marker_low(&text.to_ascii_lowercase())
}

pub fn has_limitation_text(text: &str) -> bool {
    let cleaned = strip_negated_unresolved(text);
    has_limitation_text_low(&cleaned.to_ascii_lowercase())
}

fn has_limitation_text_low(low: &str) -> bool {
    for w in [
        "limitation",
        "limitations",
        "recorded limitation",
        "data-gap",
        "data gap",
        "data-gaps",
        "data gaps",
        "data-snapshot gap",
        "data snapshot gap",
        "data-snapshot gaps",
        "data snapshot gaps",
        "reference-gap",
        "reference gap",
        "reference-gaps",
        "reference gaps",
        "proof-debt",
        "proof debt",
        "partial-refinement",
        "partial refinement",
        "partial-bridge",
        "partial bridge",
        "partial-reference-refinement",
        "partial-reference-bridge",
        "partial reference refinement",
        "partial reference bridge",
        "needs-evidence",
        "needs evidence",
        "need-evidence",
        "need evidence",
        "unresolved",
        "open-divergence",
        "open divergence",
        "open-divergences",
        "open divergences",
        "unresolved-divergence",
        "unresolved divergence",
        "unresolved-divergences",
        "unresolved divergences",
        "open question",
        "open reference",
        "open point",
        "retail-unconfirmed",
        "retail unconfirmed",
        "unconfirmed",
        "formalproofdebt",
        "formal proof debt",
    ] {
        if contains_word_low(low, w) {
            return true;
        }
    }
    contains_pair_low(
        low,
        &["unknown"],
        &["target", "default", "behavior", "behaviour", "authority", "value", "answer"],
    )
}

fn has_explicit_ceiling_low(low: &str) -> bool {
    for w in [
        "explicit-ceiling",
        "explicit-ceilings",
        "explicit ceiling",
        "explicit ceilings",
        "explicit-ceiling/default",
        "explicit-ceilings/default",
        "explicit default",
        "explicit defaults",
    ] {
        if contains_word_low(low, w) {
            return true;
        }
    }
    false
}

pub fn has_explicit_ceiling_raw(s: &str) -> bool {
    has_explicit_ceiling_low(&s.to_ascii_lowercase())
}

pub fn has_explicit_ceiling_clean(s: &str) -> bool {
    has_explicit_ceiling_low(&strip_negated_unresolved(s).to_ascii_lowercase())
}

fn has_out_of_scope_low(low: &str) -> bool {
    for w in [
        "out-of-scope",
        "out of scope",
        "out-of-target",
        "out of target",
    ] {
        if contains_word_low(low, w) {
            return true;
        }
    }
    false
}

pub fn has_out_of_scope_raw(s: &str) -> bool {
    has_out_of_scope_low(&s.to_ascii_lowercase())
}

pub fn has_out_of_scope_clean(s: &str) -> bool {
    has_out_of_scope_low(&strip_negated_unresolved(s).to_ascii_lowercase())
}

pub fn has_data_gap_clean(s: &str) -> bool {
    let low = strip_negated_unresolved(s).to_ascii_lowercase();
    for w in [
        "data-gap",
        "data gap",
        "data-gaps",
        "data gaps",
        "data-snapshot gap",
        "data snapshot gap",
        "data-snapshot gaps",
        "data snapshot gaps",
        "reference-gap",
        "reference gap",
        "reference-gaps",
        "reference gaps",
    ] {
        if contains_word_low(&low, w) {
            return true;
        }
    }
    false
}

pub fn has_unresolved_text_marker(text: &str) -> bool {
    let low = strip_negated_unresolved(text).to_ascii_lowercase();
    if has_target_open_marker_low(&low)
        || has_explicit_ceiling_low(&low)
        || has_out_of_scope_low(&low)
        || has_limitation_text_low(&low)
    {
        return true;
    }
    if contains_pair_low(&low, &["enforcement"], &["open"])
        || contains_word_low(&low, "provisional")
        || low.trim() == "unknown"
    {
        return true;
    }
    let nouns = ["target", "status", "decision", "classification", "authority"];
    if contains_pair_low(&low, &nouns, &["unknown", "unresolved"]) {
        return true;
    }
    if low.contains("unknown") || low.contains("unresolved") {
        for n in nouns {
            if !low.contains(n) { continue; }
            for m in ["unknown", "unresolved"] {
                if !low.contains(m) { continue; }
                for mid in ["is", "remain", "remains", "still", "currently"] {
                    if low.contains(mid) && contains_word_low(&low, &format!("{n} {mid} {m}")) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

pub fn has_unresolved_divergence_marker(text: &str) -> bool {
    let low = strip_negated_unresolved(text).to_ascii_lowercase();
    for w in [
        "unresolved",
        "open-divergence",
        "open divergence",
        "open-divergences",
        "open divergences",
        "open question",
        "open reference",
        "open point",
        "needs-evidence",
        "needs evidence",
        "need-evidence",
        "need evidence",
        "tbd",
        "currently open",
        "still open",
    ] {
        if contains_word_low(&low, w) {
            return true;
        }
    }
    contains_pair_low(&low, &["to be"], &["decided", "determined", "confirmed", "defined", "resolved"])
        || contains_pair_low(&low, &["remain", "remains"], &["open", "undecided", "unresolved", "pending"])
}

fn sanitize_user_signoff_text(text: &str) -> String {
    let mut low = text.to_ascii_lowercase();
    for p in [
        "no user sign-off required",
        "no user signoff required",
        "no user sign-off needed",
        "no user sign-off pending",
        "no user approval required",
        "no user confirmation required",
        "no user consent required",
        "without user sign-off",
        "without user signoff",
        "without user approval",
        "not user sign-off required",
        "does not require user sign-off",
        "doesn't require user sign-off",
        "do not require user sign-off",
        "don't require user sign-off",
        "not require user sign-off",
        "does not require user approval",
        "doesn't require user approval",
        "no user sign-off is required",
        "no user sign off required",
    ] {
        low = low.replace(p, " ");
    }
    low
}

pub fn has_user_signoff_requirement(text: &str) -> bool {
    let cleaned = sanitize_user_signoff_text(text);
    if !cleaned.contains("user") {
        return false;
    }
    if contains_word_low(&cleaned, "user-required") || contains_word_low(&cleaned, "user required") {
        return true;
    }
    for lead in ["require", "requires", "need", "needs", "pending", "await", "awaiting", "subject to"] {
        if !cleaned.contains(lead) { continue; }
        for noun in ["sign-off", "signoff", "sign off", "approval", "confirmation", "consent"] {
            if cleaned.contains(noun) && cleaned.contains(&format!("{lead} user {noun}")) {
                return true;
            }
        }
    }
    for noun in ["sign-off", "signoff", "sign off", "approval", "confirmation", "consent"] {
        if !cleaned.contains(noun) { continue; }
        for tail in ["required", "needed", "pending", "is required", "is needed", "is pending", "are required"] {
            if cleaned.contains(tail) && cleaned.contains(&format!("user {noun} {tail}")) {
                return true;
            }
        }
    }
    false
}

pub fn collect_text_fields(node: &OVal, path: &str, out: &mut Vec<(String, String)>, skip: &[&str]) {
    match node {
        OVal::Str(s) => out.push((path.to_string(), s.clone())),
        OVal::Arr(arr) => {
            for (i, v) in arr.iter().enumerate() {
                collect_text_fields(v, &format!("{path}[{i}]"), out, skip);
            }
        }
        OVal::Obj(entries) => {
            for (k, v) in entries {
                if !k.is_empty() && skip.contains(&k.as_str()) {
                    continue;
                }
                let child = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                collect_text_fields(v, &child, out, skip);
            }
        }
        _ => {}
    }
}

pub fn row_unresolved_reasons(row: &OVal) -> Vec<String> {
    let mut reasons = Vec::new();
    let tc = row.get("targetClass").and_then(OVal::as_str).unwrap_or("");
    let auth = row.get("authorityLabel").and_then(OVal::as_str).unwrap_or("");
    let st = row.get("status").and_then(OVal::as_str).unwrap_or("");
    if !TARGET_CLASSES.contains(&tc) {
        reasons.push(format!("targetClass={tc} is not final"));
    }
    if !AUTHORITY_LABELS.contains(&auth) {
        reasons.push(format!("authorityLabel={auth} is not final"));
    }
    if !STATUSES.contains(&st) {
        reasons.push(format!("status={st} is not final"));
    }
    for (label, text) in [
        ("title", row.get("title").and_then(OVal::as_str).unwrap_or("")),
        (
            "canonicalRuleOrDefault",
            row.get("canonicalRuleOrDefault").and_then(OVal::as_str).unwrap_or(""),
        ),
        (
            "runtimeExpectation",
            row.get("runtimeExpectation").and_then(OVal::as_str).unwrap_or(""),
        ),
        (
            "publicDivergence.summary",
            row.get("publicDivergence")
                .and_then(|p| p.get("summary"))
                .and_then(OVal::as_str)
                .unwrap_or(""),
        ),
    ] {
        if has_unresolved_text_marker(text) {
            reasons.push(format!("{label} contains unresolved/open/legacy wording"));
        }
    }
    let rt = row.get("runtimeExpectation").and_then(OVal::as_str).unwrap_or("");
    if st == "runtime-handoff" {
        reasons.extend(runtime_field_goal_reasons(rt, "runtimeExpectation"));
    } else {
        for r in goal_wording_reasons(rt) {
            reasons.push(format!("runtimeExpectation {r}"));
        }
    }
    reasons
}

fn check_item_runtime_fields(node: &OVal, path: &str, reasons: &mut Vec<String>) {
    match node {
        OVal::Arr(arr) => {
            for (i, v) in arr.iter().enumerate() {
                check_item_runtime_fields(v, &format!("{path}[{i}]"), reasons);
            }
        }
        OVal::Obj(entries) => {
            for (k, v) in entries {
                let child = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                if k == "runtimeExpectation" {
                    if let Some(s) = v.as_str() {
                        reasons.extend(runtime_field_goal_reasons(s, &child));
                        continue;
                    }
                }
                check_item_runtime_fields(v, &child, reasons);
            }
        }
        _ => {}
    }
}

pub fn item_unresolved_reasons(item: &OVal) -> Vec<String> {
    let mut reasons = Vec::new();
    let tc = item.get("targetClass").and_then(OVal::as_str).unwrap_or("");
    let auth = item.get("authorityLabel").and_then(OVal::as_str).unwrap_or("");
    let st = item.get("status").and_then(OVal::as_str).unwrap_or("");
    if !TARGET_CLASSES.contains(&tc) {
        reasons.push(format!("targetClass={tc} is not final"));
    }
    if !AUTHORITY_LABELS.contains(&auth) {
        reasons.push(format!("authorityLabel={auth} is not final"));
    }
    if !STATUSES.contains(&st) {
        reasons.push(format!("status={st} is not final"));
    }
    for comp in item.get("components").and_then(OVal::as_arr).unwrap_or(&[]) {
        if !comp.is_obj() {
            continue;
        }
        let cid = comp.get("componentId").and_then(OVal::as_str).unwrap_or("?");
        let ctc = comp.get("targetClass").and_then(OVal::as_str).unwrap_or("");
        let cauth = comp.get("authorityLabel").and_then(OVal::as_str).unwrap_or("");
        let cst = comp.get("status").and_then(OVal::as_str).unwrap_or("");
        if !TARGET_CLASSES.contains(&ctc) {
            reasons.push(format!("component[{cid}] targetClass={ctc} is not final"));
        }
        if !AUTHORITY_LABELS.contains(&cauth) {
            reasons.push(format!("component[{cid}] authorityLabel={cauth} is not final"));
        }
        if !STATUSES.contains(&cst) {
            reasons.push(format!("component[{cid}] status={cst} is not final"));
        }
    }
    let mut fields = Vec::new();
    collect_text_fields(item, "", &mut fields, &ITEM_TEXT_SKIP_KEYS);
    for (p, text) in fields {
        if has_unresolved_text_marker(&text) {
            reasons.push(format!("{p} contains unresolved/open/legacy wording"));
        }
    }
    check_item_runtime_fields(item, "", &mut reasons);
    reasons
}

pub fn has_legacy_label_word(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    low.contains("explicit-ceiling")
        || low.contains("explicit ceiling")
        || low.contains("explicit/default")
        || low.contains("explicit-default")
}

pub fn has_out_of_target_label(s: &str) -> bool {
    has_out_of_scope_raw(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negated_phrases_pass_while_real_unresolved_fail() {
        assert!(!has_unresolved_text_marker(
            "no reference limitations, zero data gaps, no open divergences, no open/TBD targets."
        ));
        assert!(has_unresolved_text_marker("recorded limitation remains"));
        assert!(has_unresolved_text_marker("TBD — open target"));
        assert!(!has_user_signoff_requirement("No user sign-off required."));
        assert!(has_user_signoff_requirement("User sign-off is required."));
    }

    #[test]
    fn forbidden_scan_catches_split_constructed_token() {
        let mut errs = Vec::new();
        let bad = ["l2", "of", "f"].concat();
        scan_forbidden_text(&format!("bad {bad} ref"), "test.json", &mut errs);
        assert_eq!(errs.len(), 1);
    }

    #[test]
    fn goal_wording_allows_v14_lean_and_rejects_v14_runtime() {
        assert!(goal_wording_reasons("Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization").is_empty());
        assert!(!goal_wording_reasons("Goal v14 clean-core runtime: do work").is_empty());
        assert!(!goal_wording_reasons("Goal v13 clean-core runtime").is_empty());
    }
}
