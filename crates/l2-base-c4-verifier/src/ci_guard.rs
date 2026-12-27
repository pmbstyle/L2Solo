//! Pure-safe Rust CI static guards (`--ci-guard` and `--clippy-diff`) for GitHub Actions and local verification.
//!
//! Enforces:
//! 1. L2Solo domain static rules & unused-dependency (`cargo-shear`-compatible) audit across all
//!    workspace crates (`--ci-guard`):
//!    - `unused-dependency` / `unused-dev-dependency`: detects declared `[dependencies]` with zero
//!      code references in `src/**` (or only referenced in `tests/**`) and `[dev-dependencies]` with
//!      zero references across `src/**` + `tests/**` + `benches/**` (honoring `[package.metadata.cargo-shear]`).
//!    - `no-wallclock-in-pure-core`: bans `SystemTime::now` / `Instant::now` in pure `l2-*-core` & `l2-*-verified` prod code.
//!    - `no-panic-unwrap-in-protocol`: bans `.unwrap(` / `.expect(` in `l2-c4-protocol` non-test wire codecs.
//!    - `no-unchecked-conditional-debit-sql`: bans discarded `.execute("UPDATE ... SET ... - ... WHERE ... >= ...", ...)?;` row counts.
//!    - `no-todo-dbg-in-prod`: bans `todo!(`, `unimplemented!(`, and `dbg!(` in non-test production code.
//!    - `no-blocking-sleep-in-async`: bans `thread::sleep(` inside `async fn` bodies.
//!    - `no-unconditional-oracle-fail`: bans `ctx.fail(` outside `if`/`else`/`match` branches in `crates/l2-base-c4-verifier/src/oracles/*.rs` (excluding `mod.rs` and `#[cfg(test)]`).
//!    - `no-rw-sqlite-in-oracles`: bans direct `Connection::open*`, `SQLITE_OPEN_READ_WRITE`/`SQLITE_OPEN_CREATE`, and SQL write statements (`INSERT INTO`, `UPDATE ... SET`, `DELETE FROM`, `REPLACE INTO`) in `crates/l2-base-c4-verifier/src/oracles/*.rs` (excluding `mod.rs` and `#[cfg(test)]`) to deterministically enforce zero manual SQL outcome seeding.
//!    - `no-confidential-reference-token`: bans confidential reference archive/binary/path tokens in Rust, JSON, and Markdown files across `crates/` and `verification/`.
//! 2. Diff-scoped Clippy regression guard (`--clippy-diff --base <git-ref>`):
//!    - Runs `cargo clippy --locked --message-format=json` (`-D clippy::correctness` + hard lints) only on
//!      workspace crates with modified `.rs` lines and fails on hard lints (`await_holding_lock`,
//!      `await_holding_refcell_ref`, `panic_in_result_fn`, `dbg_macro`, `todo`, `redundant_clone`,
//!      `clone_on_ref_ptr`, `unwrap_used` in non-test code, `disallowed_methods`, `disallowed_types`,
//!      `mem_forget`, `mut_mutex_lock`, `rc_mutex`, `large_futures`, `lossy_float_literal`,
//!      `undocumented_unsafe_blocks`, `clippy::correctness`, or compile/process errors), honoring `clippy.toml`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::checker::{
    current_env_map, resolve_cargo_target_dir_from, run_command_streaming_stdout_lines,
    run_command_sync, OUTPUT_TRUNCATED_MARKER,
};

const CLIPPY_CMD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const GIT_CMD_TIMEOUT: Duration = Duration::from_secs(60);

const HARD_CLIPPY_LINTS: &[&str] = &[
    "clippy::await_holding_lock",
    "clippy::await_holding_refcell_ref",
    "clippy::panic_in_result_fn",
    "clippy::dbg_macro",
    "clippy::todo",
    "clippy::redundant_clone",
    "clippy::clone_on_ref_ptr",
    "clippy::unwrap_used",
    "clippy::disallowed_methods",
    "clippy::disallowed_types",
    "clippy::mem_forget",
    "clippy::mut_mutex_lock",
    "clippy::rc_mutex",
    "clippy::large_futures",
    "clippy::lossy_float_literal",
    "clippy::undocumented_unsafe_blocks",
];

const WARN_CLIPPY_LINTS: &[&str] = &[
    "clippy::cast_possible_truncation",
    "clippy::cast_sign_loss",
];

const TEST_ALLOWED_CLIPPY_LINTS: &[&str] = &[
    "clippy::unwrap_used",
    "clippy::panic_in_result_fn",
    "clippy::dbg_macro",
];

/// A single domain static lint violation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StaticLintViolation {
    pub rule: String,
    pub file: String,
    pub line: usize,
    pub message: String,
    pub snippet: String,
}

/// Summary report returned by [`run_domain_static_lint`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DomainStaticLintResult {
    pub ok: bool,
    pub scanned_files: usize,
    pub violations: Vec<StaticLintViolation>,
}

/// Classification of a Clippy JSON diagnostic on a changed line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClippyVerdict {
    Error,
    Warn,
}

/// Summary report returned by [`run_clippy_diff`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClippyDiffResult {
    pub ok: bool,
    pub base_ref: String,
    pub checked_crates: Vec<String>,
    pub hard_findings: Vec<String>,
    pub advisory_warnings: Vec<String>,
}

/// Extracted string literal from Rust source with exact 1-based start line and byte span.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractedRustString {
    pub value: String,
    pub line: usize,
    pub start_byte: usize,
    pub end_byte: usize,
}

/// Scrubbed Rust source (comments and string/char literal bodies replaced with `' '`, preserving `'\n'`
/// and all structural delimiters/identifiers at exact 1:1 byte and line positions) plus extracted strings.
#[derive(Clone, Debug)]
pub struct LexedRustSource {
    pub scrubbed: String,
    pub strings: Vec<ExtractedRustString>,
}

/// Returns `true` if `rel_path` is a dedicated test or benchmark file.
pub fn is_test_file_path(rel_path: &str) -> bool {
    let norm = rel_path.replace('\\', "/");
    norm.starts_with("tests/")
        || norm.contains("/tests/")
        || norm.ends_with("_tests.rs")
        || norm.ends_with("/tests.rs")
        || norm.ends_with("/test.rs")
        || norm.starts_with("benches/")
        || norm.contains("/benches/")
}

/// Returns `true` if `pkg_name` or `rel_path` belongs to an Aeneas-extracted `*-verified` crate.
pub fn is_verified_crate(pkg_name: &str, rel_path: &str) -> bool {
    if pkg_name.ends_with("-verified") {
        return true;
    }
    let norm = rel_path.replace('\\', "/");
    if let Some(rest) = norm.strip_prefix("crates/") {
        if let Some((crate_dir, _)) = rest.split_once('/') {
            return crate_dir.ends_with("-verified");
        }
    }
    false
}

fn is_raw_string_prefix(bytes: &[u8], idx: usize) -> Option<(usize, usize)> {
    let len = bytes.len();
    let r_pos = match bytes.get(idx).copied()? {
        b'r' => idx,
        b'b' | b'c' if bytes.get(idx + 1).copied() == Some(b'r') => idx + 1,
        _ => return None,
    };
    if idx > 0 && (bytes[idx - 1].is_ascii_alphanumeric() || bytes[idx - 1] == b'_') {
        return None;
    }
    let mut cur = r_pos + 1;
    let mut hashes = 0usize;
    while cur < len && bytes[cur] == b'#' {
        hashes += 1;
        cur += 1;
    }
    if cur < len && bytes[cur] == b'"' {
        Some((cur, hashes))
    } else {
        None
    }
}

fn try_skip_char_literal(source: &str, quote_idx: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    if quote_idx + 2 >= len || bytes[quote_idx] != b'\'' {
        return None;
    }
    if bytes[quote_idx + 1] == b'\\' {
        let mut i = quote_idx + 2;
        if i >= len {
            return None;
        }
        i += 1;
        let max_end = (quote_idx + 14).min(len);
        while i < max_end {
            if bytes[i] == b'\n' {
                return None;
            }
            if bytes[i] == b'\'' {
                return Some(i + 1);
            }
            i += 1;
        }
        None
    } else {
        // O(1) decode of just the next UTF-8 scalar from already-validated `source: &str`.
        let ch = source.get(quote_idx + 1..)?.chars().next()?;
        if ch == '\'' || ch == '\n' || ch == '\r' {
            return None;
        }
        let next_idx = quote_idx + 1 + ch.len_utf8();
        if bytes.get(next_idx).copied() == Some(b'\'') {
            Some(next_idx + 1)
        } else {
            None
        }
    }
}

/// Lexes Rust source into a line-preserving scrubbed code buffer and extracted string literals.
pub fn lex_rust_source(source: &str) -> LexedRustSource {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut scrubbed = Vec::with_capacity(len);
    let mut strings = Vec::new();
    let mut line = 1usize;
    let mut i = 0usize;

    while i < len {
        // 1. Line comment `//...`
        if bytes[i] == b'/' && bytes.get(i + 1).copied() == Some(b'/') {
            while i < len && bytes[i] != b'\n' {
                scrubbed.push(b' ');
                i += 1;
            }
            continue;
        }

        // 2. Nested block comment `/* ... */`
        if bytes[i] == b'/' && bytes.get(i + 1).copied() == Some(b'*') {
            let mut depth = 1usize;
            scrubbed.extend_from_slice(b"  ");
            i += 2;
            while i < len && depth > 0 {
                if bytes[i] == b'/' && bytes.get(i + 1).copied() == Some(b'*') {
                    depth += 1;
                    scrubbed.extend_from_slice(b"  ");
                    i += 2;
                } else if bytes[i] == b'*' && bytes.get(i + 1).copied() == Some(b'/') {
                    depth -= 1;
                    scrubbed.extend_from_slice(b"  ");
                    i += 2;
                } else {
                    if bytes[i] == b'\n' {
                        line += 1;
                        scrubbed.push(b'\n');
                    } else {
                        scrubbed.push(b' ');
                    }
                    i += 1;
                }
            }
            continue;
        }

        // 3. Raw string literal `r#"..."#` / `br#"..."#` / `cr#"..."#`
        if let Some((quote_idx, hashes)) = is_raw_string_prefix(bytes, i) {
            let start_byte = i;
            let start_line = line;
            while i <= quote_idx {
                scrubbed.push(b' ');
                i += 1;
            }
            let content_start = i;
            let mut content_end = len;
            while i < len {
                if bytes[i] == b'"' {
                    let mut matched = 0usize;
                    while matched < hashes && bytes.get(i + 1 + matched).copied() == Some(b'#') {
                        matched += 1;
                    }
                    if matched == hashes {
                        content_end = i;
                        for _ in 0..=hashes {
                            scrubbed.push(b' ');
                            i += 1;
                        }
                        break;
                    }
                }
                if bytes[i] == b'\n' {
                    line += 1;
                    scrubbed.push(b'\n');
                } else {
                    scrubbed.push(b' ');
                }
                i += 1;
            }
            if let Ok(val) = std::str::from_utf8(&bytes[content_start..content_end]) {
                strings.push(ExtractedRustString {
                    value: val.to_string(),
                    line: start_line,
                    start_byte,
                    end_byte: i,
                });
            }
            continue;
        }

        // 4. Byte/C string prefix `b"..."` / `c"..."` or plain string `"..."`
        let is_prefixed_str = (bytes[i] == b'b' || bytes[i] == b'c')
            && bytes.get(i + 1).copied() == Some(b'"')
            && (i == 0 || (!bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_'));
        if is_prefixed_str || bytes[i] == b'"' {
            let start_byte = i;
            let start_line = line;
            if is_prefixed_str {
                scrubbed.push(b' ');
                i += 1;
            }
            scrubbed.push(b' ');
            i += 1;
            let mut unescaped = String::new();
            while i < len {
                if bytes[i] == b'\\' {
                    scrubbed.push(b' ');
                    i += 1;
                    if i < len {
                        match bytes[i] {
                            b'\n' => {
                                line += 1;
                                scrubbed.push(b'\n');
                                i += 1;
                                while i < len && (bytes[i] == b' ' || bytes[i] == b'\t') {
                                    scrubbed.push(b' ');
                                    i += 1;
                                }
                                continue;
                            }
                            b'n' => unescaped.push('\n'),
                            b'r' => unescaped.push('\r'),
                            b't' => unescaped.push('\t'),
                            b'\\' => unescaped.push('\\'),
                            b'"' => unescaped.push('"'),
                            b'\'' => unescaped.push('\''),
                            b'0' => unescaped.push('\0'),
                            other => unescaped.push(char::from(other)),
                        }
                        scrubbed.push(b' ');
                        i += 1;
                    }
                    continue;
                }
                if bytes[i] == b'"' {
                    scrubbed.push(b' ');
                    i += 1;
                    break;
                }
                if bytes[i] == b'\n' {
                    line += 1;
                    scrubbed.push(b'\n');
                    unescaped.push('\n');
                    i += 1;
                } else {
                    // O(1) next-char decode on valid `&str` (avoids O(N^2) tail UTF-8 validation).
                    let ch = source
                        .get(i..)
                        .and_then(|s| s.chars().next())
                        .unwrap_or(' ');
                    let clen = ch.len_utf8();
                    for _ in 0..clen {
                        scrubbed.push(b' ');
                    }
                    unescaped.push(ch);
                    i += clen;
                }
            }
            strings.push(ExtractedRustString {
                value: unescaped,
                line: start_line,
                start_byte,
                end_byte: i,
            });
            continue;
        }

        // 5. Byte char literal `b'x'` or char literal `'x'` (leaving lifetimes `'a` untouched)
        if bytes[i] == b'b'
            && bytes.get(i + 1).copied() == Some(b'\'')
            && (i == 0 || (!bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_'))
        {
            if let Some(end_idx) = try_skip_char_literal(source, i + 1) {
                while i < end_idx {
                    scrubbed.push(b' ');
                    i += 1;
                }
                continue;
            }
        }
        if bytes[i] == b'\'' {
            if let Some(end_idx) = try_skip_char_literal(source, i) {
                while i < end_idx {
                    scrubbed.push(b' ');
                    i += 1;
                }
                continue;
            }
        }

        if bytes[i] == b'\n' {
            line += 1;
        }
        scrubbed.push(bytes[i]);
        i += 1;
    }

    let scrubbed_str = String::from_utf8_lossy(&scrubbed).into_owned();
    LexedRustSource {
        scrubbed: scrubbed_str,
        strings,
    }
}

fn build_line_offsets(text: &str) -> Vec<usize> {
    let mut offsets = vec![0usize];
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\n' {
            offsets.push(idx + 1);
        }
    }
    offsets
}

fn byte_to_line(line_offsets: &[usize], byte_idx: usize) -> usize {
    match line_offsets.binary_search(&byte_idx) {
        Ok(idx) => idx + 1,
        Err(idx) => idx,
    }
}

fn split_top_level_cfg_args(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, b) in s.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                let piece = s[start..idx].trim();
                if !piece.is_empty() {
                    out.push(piece);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = s[start..trim_end_index(s, start)].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn trim_end_index(s: &str, min_idx: usize) -> usize {
    s.len().max(min_idx)
}

/// Evaluates whether a `cfg(...)` predicate is strictly non-production (`test` / `kani` only):
/// - `test` | `kani` -> `true`
/// - `not(...)` -> `false` (negations such as `not(test)` or `not(feature = "bots")` compile in prod)
/// - `all(a, b, ...)` -> `true` iff at least one conjunct is strictly non-prod (e.g. `all(unix, test)`)
/// - `any(a, b, ...)` -> `true` iff every disjunct is strictly non-prod (e.g. `any(test, kani)`, NOT `any(unix, test)`)
fn is_strictly_non_prod_cfg_expr(expr: &str) -> bool {
    let e = expr.trim();
    if e == "test" || e == "kani" {
        return true;
    }
    if e.starts_with("not(") && e.ends_with(')') {
        return false;
    }
    if let Some(inner) = e.strip_prefix("all(").and_then(|s| s.strip_suffix(')')) {
        let args = split_top_level_cfg_args(inner);
        return !args.is_empty() && args.into_iter().any(is_strictly_non_prod_cfg_expr);
    }
    if let Some(inner) = e.strip_prefix("any(").and_then(|s| s.strip_suffix(')')) {
        let args = split_top_level_cfg_args(inner);
        return !args.is_empty() && args.into_iter().all(is_strictly_non_prod_cfg_expr);
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TriBool {
    True,
    False,
    Unknown,
}

/// Strips `//` and nested `/* ... */` comments inside a single attribute body while preserving string literals.
fn strip_comments_preserving_strings(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;
    while i < len {
        if bytes[i] == b'/' && bytes.get(i + 1).copied() == Some(b'/') {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && bytes.get(i + 1).copied() == Some(b'*') {
            let mut depth = 1usize;
            i += 2;
            while i < len && depth > 0 {
                if bytes[i] == b'/' && bytes.get(i + 1).copied() == Some(b'*') {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes.get(i + 1).copied() == Some(b'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if bytes[i] == b'"' {
            out.push('"');
            i += 1;
            while i < len {
                let ch = raw.get(i..).and_then(|s| s.chars().next()).unwrap_or(' ');
                out.push(ch);
                i += ch.len_utf8();
                if ch == '\\' && i < len {
                    let esc = raw.get(i..).and_then(|s| s.chars().next()).unwrap_or(' ');
                    out.push(esc);
                    i += esc.len_utf8();
                } else if ch == '"' {
                    break;
                }
            }
            continue;
        }
        let ch = raw.get(i..).and_then(|s| s.chars().next()).unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Evaluates a compact (whitespace-free) `cfg(...)` predicate in Layer-1 (0-bot, non-test, non-kani) mode.
fn eval_layer1_cfg_expr(expr: &str) -> TriBool {
    let e = expr.trim();
    if e == "test" || e == "kani" || e == "feature=\"bots\"" {
        return TriBool::False;
    }
    if let Some(inner) = e.strip_prefix("not(").and_then(|s| s.strip_suffix(')')) {
        return match eval_layer1_cfg_expr(inner) {
            TriBool::True => TriBool::False,
            TriBool::False => TriBool::True,
            TriBool::Unknown => TriBool::Unknown,
        };
    }
    if let Some(inner) = e.strip_prefix("all(").and_then(|s| s.strip_suffix(')')) {
        let args = split_top_level_cfg_args(inner);
        if args.is_empty() {
            return TriBool::Unknown;
        }
        let mut saw_unknown = false;
        for arg in args {
            match eval_layer1_cfg_expr(arg) {
                TriBool::False => return TriBool::False,
                TriBool::Unknown => saw_unknown = true,
                TriBool::True => {}
            }
        }
        return if saw_unknown {
            TriBool::Unknown
        } else {
            TriBool::True
        };
    }
    if let Some(inner) = e.strip_prefix("any(").and_then(|s| s.strip_suffix(')')) {
        let args = split_top_level_cfg_args(inner);
        if args.is_empty() {
            return TriBool::Unknown;
        }
        let mut saw_unknown = false;
        for arg in args {
            match eval_layer1_cfg_expr(arg) {
                TriBool::True => return TriBool::True,
                TriBool::Unknown => saw_unknown = true,
                TriBool::False => {}
            }
        }
        return if saw_unknown {
            TriBool::Unknown
        } else {
            TriBool::False
        };
    }
    TriBool::Unknown
}

fn is_non_layer1_attr(raw_attr_inner: &str) -> bool {
    let no_comments = strip_comments_preserving_strings(raw_attr_inner);
    let compact: String = no_comments.chars().filter(|c| !c.is_whitespace()).collect();
    if let Some(inner) = compact.strip_prefix("cfg(").and_then(|s| s.strip_suffix(')')) {
        return eval_layer1_cfg_expr(inner) == TriBool::False;
    }
    if let Some(inner) = compact
        .strip_prefix("cfg_attr(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let args = split_top_level_cfg_args(inner);
        if args.len() >= 2 && eval_layer1_cfg_expr(args[0]) == TriBool::True {
            let allows_dead_code = args[1..].iter().any(|a| {
                a.strip_prefix("allow(")
                    .and_then(|s| s.strip_suffix(')'))
                    .is_some_and(|list| {
                        split_top_level_cfg_args(list)
                            .iter()
                            .any(|lint| *lint == "dead_code")
                    })
            });
            if allows_dead_code {
                return true;
            }
        }
    }
    compact == "test"
        || compact.starts_with("test(")
        || compact.ends_with("::test")
        || compact.contains("::test(")
        || compact == "kani::proof"
        || compact.starts_with("kani::proof(")
        || compact.starts_with("kani::unwind(")
}

fn is_test_or_kani_attr(attr_inner: &str) -> bool {
    let compact: String = attr_inner.chars().filter(|c| !c.is_whitespace()).collect();
    if let Some(inner) = compact.strip_prefix("cfg(").and_then(|s| s.strip_suffix(')')) {
        return is_strictly_non_prod_cfg_expr(inner);
    }
    compact == "test"
        || compact.starts_with("test(")
        || compact.ends_with("::test")
        || compact.contains("::test(")
        || compact == "kani::proof"
        || compact.starts_with("kani::proof(")
        || compact.starts_with("kani::unwind(")
}

fn contains_ident_word(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return false;
    }
    for idx in 0..=(h.len() - n.len()) {
        if &h[idx..idx + n.len()] == n {
            let before_ok = idx == 0 || (!h[idx - 1].is_ascii_alphanumeric() && h[idx - 1] != b'_');
            let end = idx + n.len();
            let after_ok = end == h.len() || (!h[end].is_ascii_alphanumeric() && h[end] != b'_');
            if before_ok && after_ok {
                return true;
            }
        }
    }
    false
}

/// Finds 1-based `(start_line, end_line)` ranges of `#[cfg(test)]`, `#[cfg(kani)]`, `#[test]`,
/// `#[tokio::test]`, and `#[kani::proof]` items on a scrubbed Rust buffer.
/// Tracks `paren_depth` and `bracket_depth` so array types like `[u8; 4]` before `{` never
/// prematurely terminate the range on `;`.
pub fn find_non_prod_line_ranges(scrubbed: &str) -> Vec<(usize, usize)> {
    find_attr_line_ranges(scrubbed, |start, end| {
        let inner = std::str::from_utf8(&scrubbed.as_bytes()[start..end]).unwrap_or("");
        is_test_or_kani_attr(inner)
    })
}

/// Finds 1-based `(start_line, end_line)` ranges of non-Layer-1 items in `l2-server`:
/// strips `#[cfg(test)]`, `#[cfg(kani)]`, `#[test]`, `#[kani::proof]`, `#[cfg(feature = "bots")]`,
/// and `#[cfg_attr(not(feature = "bots"), allow(dead_code))]` (while keeping `#[cfg(not(feature = "bots"))]`).
/// Inspects `raw_src` for attribute bodies so string literals like `"bots"` remain visible.
pub fn find_non_layer1_line_ranges(raw_src: &str, scrubbed: &str) -> Vec<(usize, usize)> {
    find_attr_line_ranges(scrubbed, |start, end| {
        let inner = raw_src.get(start..end).unwrap_or("");
        is_non_layer1_attr(inner)
    })
}

fn find_attr_line_ranges(
    scrubbed: &str,
    mut matches_attr: impl FnMut(usize, usize) -> bool,
) -> Vec<(usize, usize)> {
    let bytes = scrubbed.as_bytes();
    let len = bytes.len();
    let line_offsets = build_line_offsets(scrubbed);
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut i = 0usize;

    while i + 2 < len {
        if bytes[i] == b'#' && bytes[i + 1] == b'[' {
            let attr_start = i;
            let mut bracket_depth = 1usize;
            i += 2;
            let inner_start = i;
            let mut closed_at = None;
            while i < len && bracket_depth > 0 {
                if bytes[i] == b'[' {
                    bracket_depth += 1;
                } else if bytes[i] == b']' {
                    bracket_depth -= 1;
                    if bracket_depth == 0 {
                        closed_at = Some(i);
                    }
                }
                i += 1;
            }
            let Some(inner_end) = closed_at else {
                break;
            };
            if matches_attr(inner_start, inner_end) {
                let start_line = byte_to_line(&line_offsets, attr_start);
                let mut cur = i;
                loop {
                    while cur < len && bytes[cur].is_ascii_whitespace() {
                        cur += 1;
                    }
                    if cur + 1 < len && bytes[cur] == b'#' && bytes[cur + 1] == b'[' {
                        let mut d = 1usize;
                        cur += 2;
                        while cur < len && d > 0 {
                            if bytes[cur] == b'[' {
                                d += 1;
                            } else if bytes[cur] == b']' {
                                d -= 1;
                            }
                            cur += 1;
                        }
                    } else {
                        break;
                    }
                }

                let item_head = std::str::from_utf8(&bytes[cur..len]).unwrap_or("").trim_start();
                let stripped_head = {
                    let mut h = item_head;
                    if let Some(after_pub) = h.strip_prefix("pub") {
                        let r = after_pub.trim_start();
                        if r.starts_with('(') {
                            if let Some((_, tail)) = r.split_once(')') {
                                h = tail.trim_start();
                            }
                        } else if after_pub.starts_with(char::is_whitespace) {
                            h = r;
                        }
                    }
                    loop {
                        let next_h = ["default", "async", "unsafe"]
                            .into_iter()
                            .find_map(|kw| {
                                h.strip_prefix(kw)
                                    .filter(|r| r.starts_with(char::is_whitespace))
                                    .map(str::trim_start)
                            });
                        if let Some(nh) = next_h {
                            h = nh;
                            continue;
                        }
                        if let Some(after_const) = h
                            .strip_prefix("const")
                            .filter(|r| r.starts_with(char::is_whitespace))
                            .map(str::trim_start)
                        {
                            if after_const.starts_with("fn ")
                                || after_const.starts_with("fn\t")
                                || after_const.starts_with("unsafe ")
                            {
                                h = after_const;
                                continue;
                            }
                        }
                        if let Some(after_ext) = h
                            .strip_prefix("extern")
                            .filter(|r| r.starts_with(char::is_whitespace))
                            .map(str::trim_start)
                        {
                            h = after_ext;
                            continue;
                        }
                        break;
                    }
                    h
                };
                let is_type_item =
                    stripped_head.starts_with("type ") || stripped_head.starts_with("type\t");
                let is_item_decl = [
                    "fn", "impl", "struct", "enum", "trait", "union", "mod", "type", "const",
                    "static", "use",
                ]
                .into_iter()
                .any(|kw| {
                    stripped_head
                        .strip_prefix(kw)
                        .is_some_and(|r| r.starts_with(|c: char| c.is_whitespace() || c == '<'))
                });

                let mut paren_depth = 0usize;
                let mut sq_depth = 0usize;
                let mut angle_depth = 0usize;
                let mut inner_brace_depth = 0usize;
                let mut brace_depth = 0usize;
                let mut in_expr_rhs = false;
                let mut started = false;
                while cur < len {
                    let prev = if cur > 0 { bytes[cur - 1] } else { b' ' };
                    let next = bytes.get(cur + 1).copied().unwrap_or(b' ');
                    match bytes[cur] {
                        b'(' if !started => paren_depth += 1,
                        b')' if !started && paren_depth > 0 => paren_depth -= 1,
                        // Unmatched `)` before `{`: decorated last fn parameter (`fn f(a: u8, #[cfg(test)] b: bool)`).
                        b')'
                            if !started
                                && paren_depth == 0
                                && sq_depth == 0
                                && angle_depth == 0
                                && inner_brace_depth == 0 =>
                        {
                            let end_line =
                                byte_to_line(&line_offsets, cur.saturating_sub(1)).max(start_line);
                            ranges.push((start_line, end_line));
                            i = cur;
                            break;
                        }
                        b'[' if !started => sq_depth += 1,
                        b']' if !started && sq_depth > 0 => sq_depth -= 1,
                        // Unmatched `]` before `{`: decorated last array/macro element (`vec![a, #[cfg(test)] b]`).
                        b']'
                            if !started
                                && paren_depth == 0
                                && sq_depth == 0
                                && angle_depth == 0
                                && inner_brace_depth == 0 =>
                        {
                            let end_line =
                                byte_to_line(&line_offsets, cur.saturating_sub(1)).max(start_line);
                            ranges.push((start_line, end_line));
                            i = cur;
                            break;
                        }
                        b'='
                            if !started
                                && !is_type_item
                                && paren_depth == 0
                                && sq_depth == 0
                                && angle_depth == 0
                                && inner_brace_depth == 0
                                && !matches!(prev, b'=' | b'!' | b'<' | b'>')
                                && next != b'='
                                && next != b'>' =>
                        {
                            in_expr_rhs = true;
                        }
                        b'<'
                            if !started
                                && !in_expr_rhs
                                && next != b'='
                                && paren_depth == 0
                                && sq_depth == 0
                                && inner_brace_depth == 0 =>
                        {
                            angle_depth += 1;
                        }
                        // Match-arm fat arrow `=>` closes any `<` / `<<` comparison in a `match` guard!
                        b'>'
                            if !started
                                && paren_depth == 0
                                && sq_depth == 0
                                && inner_brace_depth == 0
                                && prev == b'=' =>
                        {
                            angle_depth = 0;
                        }
                        b'>'
                            if !started
                                && !in_expr_rhs
                                && paren_depth == 0
                                && sq_depth == 0
                                && inner_brace_depth == 0
                                && prev != b'-'
                                && prev != b'=' =>
                        {
                            angle_depth = angle_depth.saturating_sub(1);
                        }
                        b'{' if !started && (paren_depth > 0 || sq_depth > 0 || angle_depth > 0) => {
                            inner_brace_depth += 1;
                        }
                        b'}' if !started && inner_brace_depth > 0 => {
                            inner_brace_depth -= 1;
                        }
                        b'{'
                            if paren_depth == 0
                                && sq_depth == 0
                                && angle_depth == 0
                                && inner_brace_depth == 0 =>
                        {
                            brace_depth += 1;
                            started = true;
                        }
                        b'}' if started => {
                            brace_depth -= 1;
                            if brace_depth == 0 {
                                let end_line = byte_to_line(&line_offsets, cur);
                                ranges.push((start_line, end_line));
                                i = cur + 1;
                                break;
                            }
                        }
                        // Unmatched `}` before `{`: decorated struct field / enum variant was the
                        // final member before the enclosing block's closing `}` (no trailing `,`).
                        b'}'
                            if !started
                                && paren_depth == 0
                                && sq_depth == 0
                                && angle_depth == 0
                                && inner_brace_depth == 0 =>
                        {
                            let end_line =
                                byte_to_line(&line_offsets, cur.saturating_sub(1)).max(start_line);
                            ranges.push((start_line, end_line));
                            i = cur;
                            break;
                        }
                        // Top-level `;` always terminates semicolon items (`const`, `static`, `type`, `use`, `mod foo;`).
                        b';'
                            if !started
                                && paren_depth == 0
                                && sq_depth == 0
                                && inner_brace_depth == 0 =>
                        {
                            let end_line = byte_to_line(&line_offsets, cur);
                            ranges.push((start_line, end_line));
                            i = cur + 1;
                            break;
                        }
                        // Top-level `,` terminates a decorated struct field, enum variant, fn param, or match arm
                        // (but never a `where T: Clone, U: Debug` predicate on a full item declaration).
                        b','
                            if !started
                                && !is_item_decl
                                && paren_depth == 0
                                && sq_depth == 0
                                && angle_depth == 0
                                && inner_brace_depth == 0 =>
                        {
                            let end_line = byte_to_line(&line_offsets, cur);
                            ranges.push((start_line, end_line));
                            i = cur + 1;
                            break;
                        }
                        _ => {}
                    }
                    cur += 1;
                }
            }
            continue;
        }
        i += 1;
    }
    ranges
}

fn find_async_fn_ranges(scrubbed: &str) -> Vec<(usize, usize)> {
    let bytes = scrubbed.as_bytes();
    let len = bytes.len();
    let line_offsets = build_line_offsets(scrubbed);
    let mut ranges = Vec::new();
    let mut i = 0usize;

    while i < len {
        if let Some(rel) = scrubbed[i..].find("async") {
            let pos = i + rel;
            let before_ok =
                pos == 0 || (!bytes[pos - 1].is_ascii_alphanumeric() && bytes[pos - 1] != b'_');
            let after_pos = pos + 5;
            let after_ok = after_pos < len && bytes[after_pos].is_ascii_whitespace();
            if before_ok && after_ok {
                let mut cur = after_pos;
                while cur < len && bytes[cur].is_ascii_whitespace() {
                    cur += 1;
                }
                if scrubbed[cur..].starts_with("fn")
                    && bytes
                        .get(cur + 2)
                        .is_some_and(|b| b.is_ascii_whitespace() || *b == b'<')
                {
                    let start_line = byte_to_line(&line_offsets, pos);
                    let mut paren_depth = 0usize;
                    let mut sq_depth = 0usize;
                    let mut brace_depth = 0usize;
                    let mut body_started = false;
                    let mut scan = cur + 2;
                    while scan < len {
                        match bytes[scan] {
                            b'(' if !body_started => paren_depth += 1,
                            b')' if !body_started => paren_depth = paren_depth.saturating_sub(1),
                            b'[' if !body_started => sq_depth += 1,
                            b']' if !body_started => sq_depth = sq_depth.saturating_sub(1),
                            b';' if !body_started && paren_depth == 0 && sq_depth == 0 => break,
                            b'{' if paren_depth == 0 && sq_depth == 0 => {
                                brace_depth += 1;
                                body_started = true;
                            }
                            b'}' if body_started => {
                                brace_depth -= 1;
                                if brace_depth == 0 {
                                    let end_line = byte_to_line(&line_offsets, scan);
                                    ranges.push((start_line, end_line));
                                    i = scan + 1;
                                    break;
                                }
                            }
                            _ => {}
                        }
                        scan += 1;
                    }
                    if body_started && brace_depth == 0 {
                        continue;
                    }
                }
            }
            i = pos + 5;
        } else {
            break;
        }
    }
    ranges
}

fn line_in_ranges(line: usize, ranges: &[(usize, usize)]) -> bool {
    ranges.iter().any(|&(s, e)| line >= s && line <= e)
}

fn looks_like_conditional_sql_debit(sql: &str) -> bool {
    let normalized = sql
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase();
    let Some(upd_pos) = normalized.find("UPDATE ") else {
        return false;
    };
    let after_upd = &normalized[upd_pos..];
    let Some(set_pos) = after_upd.find(" SET ") else {
        return false;
    };
    let after_set = &after_upd[set_pos..];
    let Some(where_pos) = after_set.find(" WHERE ") else {
        return false;
    };
    let set_clause = &after_set[..where_pos];
    let where_clause = &after_set[where_pos..];
    set_clause.contains('-') && (where_clause.contains(">=") || where_clause.contains('>'))
}

fn has_standalone_assignment_eq(head: &str) -> bool {
    let b = head.as_bytes();
    for (idx, &ch) in b.iter().enumerate() {
        if ch == b'=' {
            let prev = if idx > 0 { b[idx - 1] } else { b' ' };
            let next = b.get(idx + 1).copied().unwrap_or(b' ');
            // Exclude `==`, `!=`, `<=`, `>=`, and `=>` (match arm arrow).
            if prev != b'=' && prev != b'!' && prev != b'<' && prev != b'>' && next != b'=' && next != b'>' {
                return true;
            }
        }
    }
    false
}

fn is_non_discarding_head(head: &str, allow_match_scrutinee: bool) -> bool {
    let head = head.trim();
    let is_let_kw = head
        .strip_prefix("let")
        .is_some_and(|r| r.starts_with(char::is_whitespace));
    let is_unused_underscore_let = if is_let_kw {
        let rest = head["let".len()..].trim_start();
        let rest = rest
            .strip_prefix("mut")
            .filter(|r| r.starts_with(char::is_whitespace))
            .map_or(rest, str::trim_start);
        rest.starts_with('_')
    } else {
        false
    };
    let is_wildcard_assign = head
        .strip_prefix('_')
        .map(str::trim_start)
        .is_some_and(|r| r.starts_with('=') && !r.starts_with("==") && !r.starts_with("=>"));

    if is_unused_underscore_let || is_wildcard_assign {
        return false;
    }
    is_let_kw
        || has_standalone_assignment_eq(head)
        || head == "if"
        || head.starts_with("if ")
        || head == "return"
        || head.starts_with("return ")
        || (allow_match_scrutinee && (head == "match" || head.starts_with("match ")))
}

fn is_discarded_execute_statement(scrubbed: &str, str_start: usize, str_end: usize) -> bool {
    let before = &scrubbed[..str_start];
    let boundary_idx = before.rfind([';', '{', '}']);
    let mut stmt_start = boundary_idx.map_or(0, |idx| idx + 1);

    // Check whether this sits inside a `match ... { Arm => tx.execute(...)?, }` whose `match`
    // expression itself is bound (e.g. `let updated = match opt { ... }`).
    let mut enclosing_match_is_bound = false;
    if let Some(b_idx) = boundary_idx {
        if before.as_bytes()[b_idx] == b'{' {
            let enc_start = before[..b_idx].rfind([';', '{', '}']).map_or(0, |idx| idx + 1);
            let enc_head = before[enc_start..b_idx].trim();
            enclosing_match_is_bound = is_non_discarding_head(enc_head, false);
        }
    }

    let mut saw_match_arrow = false;
    if let Some(arrow_rel) = scrubbed[stmt_start..str_start].rfind("=>") {
        stmt_start += arrow_rel + 2;
        saw_match_arrow = true;
    }

    let prefix = scrubbed[stmt_start..str_start].trim();
    let Some(exec_idx) = prefix.rfind(".execute(") else {
        return false;
    };
    let head = prefix[..exec_idx].trim();
    if is_non_discarding_head(head, true) {
        return false;
    }

    // Check tail after closing `)` of `.execute(...)`: strip chained `.map_err(...)`, `.ok()`,
    // `.unwrap()`, or `.expect(...)` before checking statement terminator (`;`, `?;`, `?,`, `,`).
    let after = &scrubbed[str_end..];
    let mut paren_depth = 1usize;
    for (offset, b) in after.bytes().enumerate() {
        match b {
            b'(' => paren_depth += 1,
            b')' => {
                paren_depth -= 1;
                if paren_depth == 0 {
                    let mut tail = after[offset + 1..].trim_start();
                    loop {
                        if let Some(rest) = tail.strip_prefix('?') {
                            let next_t = rest.trim_start();
                            if next_t.starts_with('.') {
                                tail = next_t;
                                continue;
                            }
                            break;
                        }
                        let chained = [
                            ".map_err(",
                            ".expect(",
                            ".unwrap_or_default(",
                            ".unwrap_or(",
                            ".unwrap(",
                            ".ok(",
                            ".map(",
                        ]
                        .into_iter()
                        .find_map(|p| tail.strip_prefix(p));
                        if let Some(after_call) = chained {
                            let mut d = 1usize;
                            let mut end_c = None;
                            for (ci, cb) in after_call.bytes().enumerate() {
                                if cb == b'(' {
                                    d += 1;
                                } else if cb == b')' {
                                    d -= 1;
                                    if d == 0 {
                                        end_c = Some(ci + 1);
                                        break;
                                    }
                                }
                            }
                            if let Some(idx) = end_c {
                                tail = after_call[idx..].trim_start();
                                continue;
                            }
                        }
                        break;
                    }
                    if tail.starts_with(';') || tail.starts_with("?;") {
                        return true;
                    }
                    if (tail.starts_with("?,") || tail.starts_with(',')) && saw_match_arrow {
                        return !enclosing_match_is_bound;
                    }
                    return false;
                }
            }
            _ => {}
        }
    }
    false
}

fn lint_lexed_rust_file(
    norm_rel_path: &str,
    source: &str,
    lexed: &LexedRustSource,
    non_prod_ranges: &[(usize, usize)],
) -> Vec<StaticLintViolation> {
    if is_test_file_path(norm_rel_path) {
        return Vec::new();
    }

    let is_pure_core_or_verified = norm_rel_path
        .strip_prefix("crates/")
        .and_then(|r| r.split_once("/src/"))
        .is_some_and(|(crate_dir, _)| {
            crate_dir.starts_with("l2-")
                && (crate_dir.ends_with("-core") || crate_dir.ends_with("-verified"))
        });
    let is_protocol_prod = norm_rel_path.starts_with("crates/l2-c4-protocol/src/");

    let async_ranges = find_async_fn_ranges(&lexed.scrubbed);
    let raw_lines: Vec<&str> = source.lines().collect();
    let mut violations = Vec::new();

    for (idx, scrubbed_line) in lexed.scrubbed.lines().enumerate() {
        let line_no = idx + 1;
        if line_in_ranges(line_no, non_prod_ranges) {
            continue;
        }
        let compact: String = scrubbed_line.chars().filter(|c| !c.is_whitespace()).collect();
        if compact.is_empty() {
            continue;
        }
        let snippet = raw_lines
            .get(idx)
            .copied()
            .unwrap_or("")
            .trim()
            .chars()
            .take(160)
            .collect::<String>();

        // Rule 1: `no-wallclock-in-pure-core`
        if is_pure_core_or_verified
            && (compact.contains("SystemTime::now(") || compact.contains("Instant::now("))
        {
            violations.push(StaticLintViolation {
                rule: "no-wallclock-in-pure-core".to_string(),
                file: norm_rel_path.to_string(),
                line: line_no,
                message: "OS wallclock (`SystemTime::now` / `Instant::now`) is forbidden in pure `*-core` / `*-verified` crates; pass deterministic timestamps via `l2-sim-clock`.".to_string(),
                snippet: snippet.clone(),
            });
        }

        // Rule 2: `no-panic-unwrap-in-protocol`
        if is_protocol_prod
            && (compact.contains(".unwrap(")
                || compact.contains(".expect(")
                || compact.contains(".unwrap_err(")
                || compact.contains(".expect_err(")
                || compact.contains(".unwrap_unchecked("))
        {
            violations.push(StaticLintViolation {
                rule: "no-panic-unwrap-in-protocol".to_string(),
                file: norm_rel_path.to_string(),
                line: line_no,
                message: "`.unwrap()` / `.expect()` is forbidden in `l2-c4-protocol` production wire codecs; return typed `WireError` / `RequestDecodeError`.".to_string(),
                snippet: snippet.clone(),
            });
        }

        // Rule 4: `no-todo-dbg-in-prod`
        for macro_tok in ["todo!", "unimplemented!", "dbg!"] {
            if contains_macro_call(scrubbed_line, macro_tok) {
                violations.push(StaticLintViolation {
                    rule: "no-todo-dbg-in-prod".to_string(),
                    file: norm_rel_path.to_string(),
                    line: line_no,
                    message: "`todo!()`, `unimplemented!()`, and `dbg!()` are forbidden in non-test production code.".to_string(),
                    snippet: snippet.clone(),
                });
                break;
            }
        }

        // Rule 5: `no-blocking-sleep-in-async`
        if line_in_ranges(line_no, &async_ranges) && compact.contains("thread::sleep(") {
            violations.push(StaticLintViolation {
                rule: "no-blocking-sleep-in-async".to_string(),
                file: norm_rel_path.to_string(),
                line: line_no,
                message: "`std::thread::sleep` inside `async fn` blocks Tokio worker threads; use `tokio::time::sleep`.".to_string(),
                snippet,
            });
        }
    }

    // Rule 3: `no-unchecked-conditional-debit-sql`
    for lit in &lexed.strings {
        if line_in_ranges(lit.line, non_prod_ranges) {
            continue;
        }
        if looks_like_conditional_sql_debit(&lit.value)
            && is_discarded_execute_statement(&lexed.scrubbed, lit.start_byte, lit.end_byte)
        {
            let snippet = raw_lines
                .get(lit.line.saturating_sub(1))
                .copied()
                .unwrap_or("")
                .trim()
                .chars()
                .take(160)
                .collect::<String>();
            violations.push(StaticLintViolation {
                rule: "no-unchecked-conditional-debit-sql".to_string(),
                file: norm_rel_path.to_string(),
                line: lit.line,
                message: "Conditional SQL debit (`UPDATE ... SET x = x - ... WHERE ... >= ...`) discards affected row count; bind `let updated = tx.execute(...)?;` and verify `updated == 1`.".to_string(),
                snippet,
            });
        }
    }

    // Rule 6 & Rule 7: oracle anti-stub & zero-SQL-seeding guards
    if norm_rel_path.starts_with("crates/l2-base-c4-verifier/src/oracles/")
        && norm_rel_path.ends_with(".rs")
        && !norm_rel_path.ends_with("/mod.rs")
    {
        violations.extend(find_unconditional_oracle_fails(
            norm_rel_path,
            &lexed.scrubbed,
            &raw_lines,
            &non_prod_ranges,
        ));
        violations.extend(find_rw_sqlite_in_oracle(
            norm_rel_path,
            lexed,
            &raw_lines,
            &non_prod_ranges,
        ));
    }

    violations
}

fn is_sqlite_conflict_action(tok: &str) -> bool {
    matches!(tok, "ABORT" | "FAIL" | "IGNORE" | "REPLACE" | "ROLLBACK")
}

fn looks_like_sql_mutation(raw: &str) -> bool {
    let tokens: Vec<String> = raw
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_uppercase())
        .collect();
    for i in 0..tokens.len() {
        let t = tokens[i].as_str();
        if t == "INSERT" || t == "REPLACE" {
            let mut j = i + 1;
            if t == "INSERT"
                && tokens.get(j).is_some_and(|n| n == "OR")
                && tokens.get(j + 1).is_some_and(|n| is_sqlite_conflict_action(n))
            {
                j += 2;
            }
            if tokens.get(j).is_some_and(|n| n == "INTO") && tokens.get(j + 1).is_some() {
                return true;
            }
        }
        if t == "DELETE"
            && tokens.get(i + 1).is_some_and(|n| n == "FROM")
            && tokens.get(i + 2).is_some()
        {
            return true;
        }
        if t == "UPDATE" {
            let mut j = i + 1;
            if tokens.get(j).is_some_and(|n| n == "OR")
                && tokens.get(j + 1).is_some_and(|n| is_sqlite_conflict_action(n))
            {
                j += 2;
            }
            // Match `UPDATE tbl SET` OR schema-qualified `UPDATE main.tbl SET` (1 or 2 ident tokens before SET).
            if tokens.get(j).is_some()
                && (tokens.get(j + 1).is_some_and(|n| n == "SET")
                    || (tokens.get(j + 1).is_some()
                        && tokens.get(j + 2).is_some_and(|n| n == "SET")))
            {
                return true;
            }
        }
    }
    false
}

fn find_rw_sqlite_in_oracle(
    norm_rel_path: &str,
    lexed: &LexedRustSource,
    raw_lines: &[&str],
    non_prod_ranges: &[(usize, usize)],
) -> Vec<StaticLintViolation> {
    let mut violations = Vec::new();
    // Build a whitespace-free token stream mapped back to 1-based line numbers so multiline/spaced
    // `Connection::\nopen (p)` and `Connection::open_with_flags_and_vfs(...)` cannot bypass Rule 7.
    let mut compact = String::with_capacity(lexed.scrubbed.len());
    let mut byte_lines: Vec<usize> = Vec::with_capacity(lexed.scrubbed.len());
    let mut cur_line = 1usize;
    for ch in lexed.scrubbed.chars() {
        if ch == '\n' {
            cur_line += 1;
            continue;
        }
        if ch.is_ascii_whitespace() {
            continue;
        }
        if !line_in_ranges(cur_line, non_prod_ranges) {
            let start_len = compact.len();
            compact.push(ch);
            for _ in start_len..compact.len() {
                byte_lines.push(cur_line);
            }
        }
    }
    let mut seen_lines = BTreeSet::new();
    for needle in [
        "Connection::open(",
        "Connection::open_with_flags(",
        "Connection::open_with_flags_and_vfs(",
        "Connection::open_in_memory(",
        "SQLITE_OPEN_READ_WRITE",
        "SQLITE_OPEN_CREATE",
        "smokes::open_db(",
        "smokes::ensure_account(",
        "smokes::set_char_state(",
        "smokes::set_char_location(",
        "smokes::insert_item(",
    ] {
        let mut search_from = 0usize;
        while let Some(rel) = compact[search_from..].find(needle) {
            let pos = search_from + rel;
            let line_no = byte_lines.get(pos).copied().unwrap_or(1);
            if seen_lines.insert(line_no) {
                let snippet = raw_lines
                    .get(line_no.saturating_sub(1))
                    .copied()
                    .unwrap_or("")
                    .trim()
                    .chars()
                    .take(160)
                    .collect::<String>();
                violations.push(StaticLintViolation {
                    rule: "no-rw-sqlite-in-oracles".to_string(),
                    file: norm_rel_path.to_string(),
                    line: line_no,
                    message: format!(
                        "Oracle file uses `{needle}`; use `crate::oracles::open_db_readonly` to uphold zero manual SQL outcome seeding."
                    ),
                    snippet,
                });
            }
            search_from = pos + needle.len();
        }
    }
    for lit in &lexed.strings {
        if line_in_ranges(lit.line, non_prod_ranges) {
            continue;
        }
        if looks_like_sql_mutation(&lit.value) {
            let snippet = raw_lines
                .get(lit.line.saturating_sub(1))
                .copied()
                .unwrap_or("")
                .trim()
                .chars()
                .take(160)
                .collect::<String>();
            violations.push(StaticLintViolation {
                rule: "no-rw-sqlite-in-oracles".to_string(),
                file: norm_rel_path.to_string(),
                line: lit.line,
                message: "Oracle string literal contains SQL mutation (`INSERT [OR ...] INTO`/`UPDATE [OR ...] ... SET`/`DELETE FROM`/`REPLACE INTO`); oracles must never SQL-seed runtime outcomes.".to_string(),
                snippet,
            });
        }
    }
    violations
}

fn brace_opens_header_expr(
    bytes: &[u8],
    scrubbed: &str,
    open_idx: usize,
    is_match: bool,
    last_word: Option<&str>,
) -> bool {
    // Only consider `{` a struct literal / struct pattern inside a conditional header when
    // preceded by an uppercase type/variant identifier (never `if`, `else`, `match`, or lowercase locals).
    let Some(w) = last_word else {
        return false;
    };
    if !w.starts_with(|c: char| c.is_ascii_uppercase()) || w == "Self" {
        return false;
    }
    let len = bytes.len();
    let mut depth = 1usize;
    let mut k = open_idx + 1;
    while k < len && depth > 0 {
        let ch = bytes[k];
        if depth == 1 {
            // A real conditional/match body containing statements or match arms has top-level `;` or `=>`.
            if ch == b';' || (ch == b'=' && k + 1 < len && bytes[k + 1] == b'>') {
                return false;
            }
        }
        match ch {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        k += 1;
    }
    if depth != 0 {
        return false;
    }
    while k < len && bytes[k].is_ascii_whitespace() {
        k += 1;
    }
    if k >= len {
        return false;
    }
    let next = bytes[k];
    if matches!(
        next,
        b'=' | b'|' | b'.' | b',' | b')' | b']' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'^'
    ) {
        return true;
    }
    if next == b'!' && k + 1 < len && bytes[k + 1] == b'=' {
        return true;
    }
    if next == b'&' && k + 1 < len && bytes[k + 1] == b'&' {
        return true;
    }
    if next == b'{' && is_match {
        return true;
    }
    if scrubbed[k..].starts_with("as") {
        let after = k + 2;
        if after >= len || !(bytes[after].is_ascii_alphanumeric() || bytes[after] == b'_') {
            return true;
        }
    }
    false
}

/// Scans `lexed.scrubbed` (comments & strings already blanked, preserving 1:1 byte/line offsets)
/// for `ctx.fail(` calls that are not nested inside any `if`, `else`, or `match` block.
fn find_unconditional_oracle_fails(
    norm_rel_path: &str,
    scrubbed: &str,
    raw_lines: &[&str],
    non_prod_ranges: &[(usize, usize)],
) -> Vec<StaticLintViolation> {
    let mut violations = Vec::new();
    let bytes = scrubbed.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut line = 1usize;
    // Stack of brace frames: `(is_conditional_block, saved_paren_depth, saved_bracket_depth)`.
    let mut cond_stack: Vec<(bool, usize, usize)> = Vec::new();
    let mut cond_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    // Stack of `(brace_depth, paren_depth, bracket_depth, is_match)` for pending `if`/`else`/`match`
    // headers so nested conditionals inside header parens (e.g., `if opt.map(|v| if v { 1 } else { 2 }) {`)
    // and struct patterns/literals (e.g., `if let OracleCheck { status, .. } = chk {`) do not clobber
    // or falsely consume the outer conditional header.
    let mut pending_conds: Vec<(usize, usize, usize, bool)> = Vec::new();
    let mut last_word: Option<&str> = None;
    let mut prev_non_ws: u8 = 0;
    while i < len {
        let b = bytes[i];
        if b == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'(' {
            paren_depth += 1;
            last_word = None;
            prev_non_ws = b;
            i += 1;
            continue;
        }
        if b == b')' {
            paren_depth = paren_depth.saturating_sub(1);
            let bd = cond_stack.len();
            pending_conds.retain(|&(cbd, cpd, _, _)| !(cbd == bd && cpd > paren_depth));
            last_word = None;
            prev_non_ws = b;
            i += 1;
            continue;
        }
        if b == b'[' {
            bracket_depth += 1;
            last_word = None;
            prev_non_ws = b;
            i += 1;
            continue;
        }
        if b == b']' {
            bracket_depth = bracket_depth.saturating_sub(1);
            let bd = cond_stack.len();
            pending_conds.retain(|&(cbd, _, cbrd, _)| !(cbd == bd && cbrd > bracket_depth));
            last_word = None;
            prev_non_ws = b;
            i += 1;
            continue;
        }
        if b == b'{' {
            let is_cond = match pending_conds.last().copied() {
                Some((bd, pd, brd, is_match))
                    if bd == cond_stack.len() && pd == paren_depth && brd == bracket_depth =>
                {
                    !brace_opens_header_expr(bytes, scrubbed, i, is_match, last_word)
                }
                _ => false,
            };
            if is_cond {
                pending_conds.pop();
                cond_depth += 1;
            }
            cond_stack.push((is_cond, paren_depth, bracket_depth));
            paren_depth = 0;
            bracket_depth = 0;
            last_word = None;
            prev_non_ws = b;
            i += 1;
            continue;
        }
        if b == b'}' {
            if let Some((was_cond, saved_paren, saved_bracket)) = cond_stack.pop() {
                if was_cond {
                    cond_depth = cond_depth.saturating_sub(1);
                }
                paren_depth = saved_paren;
                bracket_depth = saved_bracket;
            }
            let cur_bd = cond_stack.len();
            pending_conds.retain(|&(bd, _, _, _)| bd <= cur_bd);
            last_word = None;
            prev_non_ws = b;
            i += 1;
            continue;
        }
        if b == b';' {
            let bd = cond_stack.len();
            pending_conds.retain(|&(cbd, cpd, cbrd, _)| {
                !(cbd == bd && cpd == paren_depth && cbrd == bracket_depth)
            });
            last_word = None;
            prev_non_ws = b;
            i += 1;
            continue;
        }
        // Detect word tokens.
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            let preceded_by_dot = prev_non_ws == b'.';
            let preceded_by_hash = prev_non_ws == b'#';
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &scrubbed[start..i];
            if !preceded_by_dot
                && !preceded_by_hash
                && bracket_depth == 0
                && matches!(word, "if" | "else" | "match")
            {
                let bd = cond_stack.len();
                let entry = (bd, paren_depth, bracket_depth, word == "match");
                if last_word == Some("else")
                    && word != "else"
                    && pending_conds
                        .last()
                        .is_some_and(|&(lbd, lpd, lbrd, _)| lbd == bd && lpd == paren_depth && lbrd == bracket_depth)
                {
                    // `else if` / `else match` at the same nesting level replaces ONLY the preceding `else`.
                    pending_conds.pop();
                }
                pending_conds.push(entry);
            } else if !preceded_by_dot
                && word == "ctx"
                && cond_depth == 0
                && !line_in_ranges(line, non_prod_ranges)
            {
                // Match `ctx . fail (` allowing all ASCII whitespace (incl. `\n`/`\r`) around `.` and `(`.
                let mut j = i;
                while j < len && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < len && bytes[j] == b'.' {
                    j += 1;
                    while j < len && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if scrubbed[j..].starts_with("fail") {
                        let after_fail = j + 4;
                        let mut k = after_fail;
                        while k < len && bytes[k].is_ascii_whitespace() {
                            k += 1;
                        }
                        if k < len
                            && bytes[k] == b'('
                            && (after_fail >= len
                                || !(bytes[after_fail].is_ascii_alphanumeric()
                                    || bytes[after_fail] == b'_'))
                        {
                            let snippet = raw_lines
                                .get(line.saturating_sub(1))
                                .copied()
                                .unwrap_or("")
                                .trim()
                                .chars()
                                .take(160)
                                .collect::<String>();
                            violations.push(StaticLintViolation {
                                rule: "no-unconditional-oracle-fail".to_string(),
                                file: norm_rel_path.to_string(),
                                line,
                                message: "`ctx.fail(...)` outside any `if`/`else`/`match` branch is forbidden in oracle modules; branch dynamically on real probe/vector outcome.".to_string(),
                                snippet,
                            });
                        }
                    }
                }
            }
            last_word = Some(word);
            prev_non_ws = bytes[i - 1];
            continue;
        }
        last_word = None;
        prev_non_ws = b;
        i += 1;
    }
    violations
}

/// Lints a single Rust file's source text against all 6 L2Solo domain static rules.
pub fn lint_rust_file_source(rel_path: &str, source: &str) -> Vec<StaticLintViolation> {
    let norm = rel_path.replace('\\', "/");
    if is_test_file_path(&norm) {
        return Vec::new();
    }
    let lexed = lex_rust_source(source);
    let non_prod_ranges = find_non_prod_line_ranges(&lexed.scrubbed);
    lint_lexed_rust_file(&norm, source, &lexed, &non_prod_ranges)
}

fn contains_macro_call(scrubbed_line: &str, macro_bang: &str) -> bool {
    let bytes = scrubbed_line.as_bytes();
    let mut start = 0usize;
    while let Some(rel) = scrubbed_line[start..].find(macro_bang) {
        let idx = start + rel;
        let before_ok =
            idx == 0 || (!bytes[idx - 1].is_ascii_alphanumeric() && bytes[idx - 1] != b'_');
        let after = scrubbed_line[idx + macro_bang.len()..].trim_start();
        if before_ok && (after.starts_with('(') || after.starts_with('[') || after.starts_with('{')) {
            return true;
        }
        start = idx + macro_bang.len();
    }
    false
}

fn collect_rs_files_under(base: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("Failed to read directory {}: {e}", dir.display()))?;
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let entry =
            entry.map_err(|e| format!("Failed to read dir entry in {}: {e}", dir.display()))?;
        paths.push(entry.path());
    }
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_rs_files_under(base, &path, out)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
            if let Ok(rel) = path.strip_prefix(base) {
                out.push(rel.to_path_buf());
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct ParsedCargoDeps {
    package_name: String,
    deps: Vec<(String, usize)>,
    dev_deps: Vec<(String, usize)>,
    shear_ignored: BTreeSet<String>,
}

fn strip_toml_comment(raw_line: &str) -> String {
    let mut clean = String::with_capacity(raw_line.len());
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for ch in raw_line.chars() {
        if escaped {
            escaped = false;
            clean.push(ch);
            continue;
        }
        if in_double && ch == '\\' {
            escaped = true;
            clean.push(ch);
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
        } else if ch == '\'' && !in_double {
            in_single = !in_single;
        } else if ch == '#' && !in_double && !in_single {
            break;
        }
        clean.push(ch);
    }
    clean
}

fn count_unquoted_delims(s: &str, open: char, close: char) -> isize {
    let mut delta = 0isize;
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for ch in s.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double && ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
        } else if ch == '\'' && !in_double {
            in_single = !in_single;
        } else if !in_double && !in_single {
            if ch == open {
                delta += 1;
            } else if ch == close {
                delta -= 1;
            }
        }
    }
    delta
}

fn parse_crate_cargo_toml_deps(toml_text: &str) -> ParsedCargoDeps {
    let mut out = ParsedCargoDeps::default();
    let mut section = String::new();
    let mut in_ignored_array = false;
    let mut inline_brace_depth = 0isize;

    for (idx, raw_line) in toml_text.lines().enumerate() {
        let line_no = idx + 1;
        let clean = strip_toml_comment(raw_line);
        let trimmed = clean.trim();
        if trimmed.is_empty() {
            continue;
        }

        // If inside a multi-line inline table `{ ... }`, advance brace depth before parsing new keys.
        if inline_brace_depth > 0 {
            inline_brace_depth = (inline_brace_depth + count_unquoted_delims(trimmed, '{', '}')).max(0);
            continue;
        }

        // Handle BOTH `[[array_of_tables]]` (e.g. `[[bin]]`, `[[test]]` after `[dependencies]`)
        // AND `[table]` headers so `section` never stays stuck on `dependencies`.
        if let Some(inner) = trimmed.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
            section = format!("[[{}]]", inner.trim());
            in_ignored_array = false;
            continue;
        }
        if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = inner.trim().to_string();
            in_ignored_array = false;
            continue;
        }

        if section == "package.metadata.cargo-shear" {
            let is_ignored_key = trimmed
                .split_once('=')
                .is_some_and(|(k, _)| k.trim() == "ignored");
            if in_ignored_array || is_ignored_key {
                let sq_delta = count_unquoted_delims(trimmed, '[', ']');
                if sq_delta > 0 {
                    in_ignored_array = true;
                } else if sq_delta < 0 {
                    in_ignored_array = false;
                }
                let mut rest = if is_ignored_key {
                    trimmed.split_once('=').map_or("", |(_, v)| v)
                } else {
                    trimmed
                };
                while let Some(q1) = rest.find('"') {
                    let after_q1 = &rest[q1 + 1..];
                    if let Some(q2) = after_q1.find('"') {
                        let dep = after_q1[..q2].trim();
                        if !dep.is_empty() {
                            out.shear_ignored.insert(dep.to_string());
                        }
                        rest = &after_q1[q2 + 1..];
                    } else {
                        break;
                    }
                }
            }
            continue;
        }

        // Dotted dependency tables: `[dependencies.foo]` / `[dev-dependencies.foo]`
        if let Some(dep_key) = section.strip_prefix("dependencies.") {
            let dep_key = dep_key.trim().trim_matches('"');
            if !dep_key.is_empty() && !out.deps.iter().any(|(d, _)| d == dep_key) {
                out.deps.push((dep_key.to_string(), line_no));
            }
            continue;
        }
        if let Some(dep_key) = section.strip_prefix("dev-dependencies.") {
            let dep_key = dep_key.trim().trim_matches('"');
            if !dep_key.is_empty() && !out.dev_deps.iter().any(|(d, _)| d == dep_key) {
                out.dev_deps.push((dep_key.to_string(), line_no));
            }
            continue;
        }

        if let Some((raw_key, raw_val)) = trimmed.split_once('=') {
            let key = raw_key.trim().trim_matches('"');
            let val = raw_val.trim();
            inline_brace_depth = count_unquoted_delims(val, '{', '}').max(0);

            if section == "package" && key == "name" {
                if let Some(inner) = val.strip_prefix('"').and_then(|s| s.split('"').next()) {
                    out.package_name = inner.to_string();
                }
            } else if (section == "dependencies" || section.ends_with(".dependencies"))
                && !section.contains("dev-dependencies")
                && !section.contains("build-dependencies")
            {
                if !key.is_empty() {
                    out.deps.push((key.to_string(), line_no));
                }
            } else if section == "dev-dependencies" || section.ends_with(".dev-dependencies") {
                if !key.is_empty() {
                    out.dev_deps.push((key.to_string(), line_no));
                }
            }
        }
    }
    out
}

/// Audits a single crate's `Cargo.toml` dependencies against scrubbed identifier tokens in `src/` and tests.
pub fn check_crate_unused_dependencies(
    rel_toml_path: &str,
    toml_text: &str,
    prod_scrubbed_sources: &[&str],
    all_scrubbed_sources: &[&str],
) -> Vec<StaticLintViolation> {
    let parsed = parse_crate_cargo_toml_deps(toml_text);
    let mut violations = Vec::new();

    for (dep_name, line_no) in &parsed.deps {
        if parsed.shear_ignored.contains(dep_name) {
            continue;
        }
        let ident = dep_name.replace('-', "_");
        let used_in_prod = prod_scrubbed_sources
            .iter()
            .any(|src| contains_ident_word(src, &ident));
        if !used_in_prod {
            let used_in_tests = all_scrubbed_sources
                .iter()
                .any(|src| contains_ident_word(src, &ident));
            let msg = if used_in_tests {
                format!(
                    "Dependency `{dep_name}` in `{}` is only referenced in tests; move it to `[dev-dependencies]`.",
                    parsed.package_name
                )
            } else {
                format!(
                    "Unused dependency `{dep_name}` in `{}`; remove it from `[dependencies]`.",
                    parsed.package_name
                )
            };
            violations.push(StaticLintViolation {
                rule: "unused-dependency".to_string(),
                file: rel_toml_path.replace('\\', "/"),
                line: *line_no,
                message: msg,
                snippet: dep_name.clone(),
            });
        }
    }

    for (dep_name, line_no) in &parsed.dev_deps {
        if parsed.shear_ignored.contains(dep_name) {
            continue;
        }
        let ident = dep_name.replace('-', "_");
        let used_anywhere = all_scrubbed_sources
            .iter()
            .any(|src| contains_ident_word(src, &ident));
        if !used_anywhere {
            violations.push(StaticLintViolation {
                rule: "unused-dev-dependency".to_string(),
                file: rel_toml_path.replace('\\', "/"),
                line: *line_no,
                message: format!(
                    "Unused dev-dependency `{dep_name}` in `{}`; remove it from `[dev-dependencies]`.",
                    parsed.package_name
                ),
                snippet: dep_name.clone(),
            });
        }
    }

    violations
}

fn mask_non_prod_lines(scrubbed: &str, non_prod_ranges: &[(usize, usize)]) -> String {
    if non_prod_ranges.is_empty() {
        return scrubbed.to_string();
    }
    let mut out = String::with_capacity(scrubbed.len());
    for (idx, line) in scrubbed.lines().enumerate() {
        let line_no = idx + 1;
        if !line_in_ranges(line_no, non_prod_ranges) {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

struct LeakTokenRule {
    needle: String,
    case_sensitive: bool,
    word_bounded: bool,
    right_word_only: bool,
    verification_only: bool,
    label: &'static str,
}

fn build_confidential_token_rules() -> Vec<LeakTokenRule> {
    let j = |parts: &[&str]| parts.concat();
    let ci_sub = |parts: &[&str], label: &'static str| LeakTokenRule {
        needle: j(parts),
        case_sensitive: false,
        word_bounded: false,
        right_word_only: false,
        verification_only: false,
        label,
    };
    let ver_ci_sub = |parts: &[&str], label: &'static str| LeakTokenRule {
        needle: j(parts),
        case_sensitive: false,
        word_bounded: false,
        right_word_only: false,
        verification_only: true,
        label,
    };
    vec![
        ci_sub(&["_", "va", "ult"], "private archive path token"),
        ci_sub(&["/", "ho", "me", "/"], "local absolute home path"),
        ci_sub(&["l2", "of", "f"], "private client build token"),
        LeakTokenRule {
            needle: j(&["P", "TS"]),
            case_sensitive: true,
            word_bounded: true,
            right_word_only: false,
            verification_only: false,
            label: "private client edition token",
        },
        LeakTokenRule {
            needle: j(&["p", "ts"]),
            case_sensitive: false,
            word_bounded: true,
            right_word_only: false,
            verification_only: true,
            label: "private client edition token",
        },
        ci_sub(&["c4_", "p", "ts"], "private archive token"),
        ci_sub(&["pre", "m_c4"], "private archive prefix token"),
        ci_sub(&["post", "pacific"], "private archive token"),
        ci_sub(&["script", ".7z"], "private archive filename"),
        ci_sub(&["item", "data", ".txt"], "private script filename"),
        ci_sub(&["skill", "data", ".txt"], "private script filename"),
        ci_sub(&["pc_", "para", "meter", ".txt"], "private script filename"),
        ci_sub(&["setting", ".txt"], "private script filename"),
        ci_sub(&["manor", "data.txt"], "private script filename"),
        LeakTokenRule {
            needle: j(&["ai", ".obj"]),
            case_sensitive: false,
            word_bounded: true,
            right_word_only: false,
            verification_only: false,
            label: "private compiled script filename",
        },
        ci_sub(&["l2", "server", "656"], "private binary token"),
        ci_sub(&["l2", "npc", ".exe"], "private binary filename"),
        ci_sub(&["cach", "ed", ".exe"], "private binary filename"),
        ci_sub(&["l2", "auth", "d"], "private binary token"),
        ci_sub(&["rea", "-", "p", "ts"], "private analysis directory token"),
        ci_sub(&["tax_", "sysget_rate"], "private reference script key"),
        ver_ci_sub(&["tribute_", "rate"], "private reference script key"),
        LeakTokenRule {
            needle: j(&["+0x", "87c"]),
            case_sensitive: false,
            word_bounded: false,
            right_word_only: true,
            verification_only: false,
            label: "private reference struct offset",
        },
        ci_sub(&["hu", "zaro"], "forbidden reference token"),
        // Verification-tree filename tokens (kept verification-only so Rust crate identifiers like `multisell` stay valid).
        ver_ci_sub(&["item", "data"], "private script filename"),
        ver_ci_sub(&["skill", "data"], "private script filename"),
        ver_ci_sub(&["pc_", "para", "meter"], "private script filename"),
        ver_ci_sub(&["npc", "data"], "private script filename"),
        ver_ci_sub(&["dye", "data"], "private script filename"),
        ver_ci_sub(&["pet", "data"], "private script filename"),
        ver_ci_sub(&["multi", "sell"], "private script filename"),
        ver_ci_sub(&["skill", "acquire"], "private script filename"),
        ver_ci_sub(&["castle", "data"], "private script filename"),
        ver_ci_sub(&["door", "data"], "private script filename"),
        ver_ci_sub(&["deco", "data"], "private script filename"),
        ver_ci_sub(&["npc", "pos"], "private script filename"),
    ]
}

fn cached_confidential_token_rules() -> &'static [LeakTokenRule] {
    static RULES: std::sync::OnceLock<Vec<LeakTokenRule>> = std::sync::OnceLock::new();
    RULES.get_or_init(build_confidential_token_rules)
}

fn is_leak_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn find_token_match<'a>(line: &'a str, rule: &LeakTokenRule) -> Option<&'a str> {
    let hb = line.as_bytes();
    let nb = rule.needle.as_bytes();
    if nb.is_empty() || nb.len() > hb.len() {
        return None;
    }
    for i in 0..=(hb.len() - nb.len()) {
        let eq = if rule.case_sensitive {
            &hb[i..i + nb.len()] == nb
        } else {
            hb[i..i + nb.len()].eq_ignore_ascii_case(nb)
        };
        if !eq {
            continue;
        }
        if rule.word_bounded {
            let left = i == 0 || !is_leak_word_byte(hb[i - 1]);
            let right = i + nb.len() == hb.len() || !is_leak_word_byte(hb[i + nb.len()]);
            if !left || !right {
                continue;
            }
        } else if rule.right_word_only {
            let right = i + nb.len() == hb.len() || !is_leak_word_byte(hb[i + nb.len()]);
            if !right {
                continue;
            }
        }
        return line.get(i..i + nb.len());
    }
    None
}

/// Scans raw Rust, JSON, or Markdown source text for forbidden confidential reference tokens.
pub fn scan_confidential_reference_tokens(rel_path: &str, content: &str) -> Vec<StaticLintViolation> {
    let norm = rel_path.replace('\\', "/");
    let in_verification = norm.starts_with("verification/");
    let rules = cached_confidential_token_rules();
    let low = content.to_ascii_lowercase();

    let candidate_rules: Vec<&LeakTokenRule> = rules
        .iter()
        .filter(|rule| {
            if rule.verification_only && !in_verification {
                return false;
            }
            if rule.case_sensitive {
                content.contains(rule.needle.as_str())
            } else {
                low.contains(rule.needle.to_ascii_lowercase().as_str())
            }
        })
        .collect();
    if candidate_rules.is_empty() {
        return Vec::new();
    }

    let mut violations = Vec::new();
    for (idx, line) in content.lines().enumerate() {
        for rule in &candidate_rules {
            if let Some(matched) = find_token_match(line, rule) {
                let snippet = line.trim().chars().take(160).collect::<String>();
                violations.push(StaticLintViolation {
                    rule: "no-confidential-reference-token".to_string(),
                    file: norm.clone(),
                    line: idx + 1,
                    message: format!(
                        "Forbidden {} (`{matched}`) detected; public workspace files must stay clean-room.",
                        rule.label
                    ),
                    snippet,
                });
            }
        }
    }
    violations
}

fn collect_leak_guard_files_under(
    base: &Path,
    dir: &Path,
    include_rs: bool,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("Failed to read directory {}: {e}", dir.display()))?;
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let entry =
            entry.map_err(|e| format!("Failed to read dir entry in {}: {e}", dir.display()))?;
        paths.push(entry.path());
    }
    paths.sort();
    for path in paths {
        if path.is_dir() {
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if matches!(name, "target" | ".git" | "__pycache__" | "node_modules") {
                continue;
            }
            collect_leak_guard_files_under(base, &path, include_rs, out)?;
        } else if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
            let keep = matches!(ext, "json" | "md") || (include_rs && ext == "rs");
            if keep {
                if let Ok(rel) = path.strip_prefix(base) {
                    out.push(rel.to_path_buf());
                }
            }
        }
    }
    Ok(())
}

/// Scans all `crates/*/src/**/*.rs` files, `crates/*/Cargo.toml` manifests, and clean-room
/// Rust/JSON/Markdown files under `crates/` and `verification/` across the workspace.
pub fn run_domain_static_lint(repo_root: &Path) -> Result<DomainStaticLintResult, String> {
    let crates_dir = repo_root.join("crates");
    if !crates_dir.is_dir() {
        return Err(format!(
            "Workspace crates directory not found at {}",
            crates_dir.display()
        ));
    }
    let mut crate_dirs = Vec::new();
    for entry in fs::read_dir(&crates_dir)
        .map_err(|e| format!("Failed to read {}: {e}", crates_dir.display()))?
    {
        let entry = entry.map_err(|e| format!("Dir entry error: {e}"))?;
        let path = entry.path();
        if path.is_dir() {
            crate_dirs.push(path);
        }
    }
    crate_dirs.sort();

    let mut total_scanned_files = 0usize;
    let mut violations = Vec::new();

    for crate_dir in &crate_dirs {
        let mut crate_rs_rels = Vec::new();
        collect_rs_files_under(repo_root, crate_dir, &mut crate_rs_rels)?;

        let mut prod_scrubbed_bufs: Vec<String> = Vec::new();
        let mut all_scrubbed_bufs: Vec<String> = Vec::new();

        for rel in &crate_rs_rels {
            let full = repo_root.join(rel);
            let content = fs::read_to_string(&full)
                .map_err(|e| format!("Failed to read {}: {e}", full.display()))?;
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            violations.extend(scan_confidential_reference_tokens(&rel_str, &content));
            let crate_tail = rel_str
                .strip_prefix("crates/")
                .and_then(|r| r.split_once('/'))
                .map(|(_, tail)| tail);
            let in_src_dir = crate_tail.is_some_and(|tail| tail.starts_with("src/"));
            let is_build_rs = crate_tail == Some("build.rs");

            // Lex once per `.rs` file.
            let lexed = lex_rust_source(&content);
            if in_src_dir && !is_test_file_path(&rel_str) {
                total_scanned_files += 1;
                let non_prod = find_non_prod_line_ranges(&lexed.scrubbed);
                violations.extend(lint_lexed_rust_file(&rel_str, &content, &lexed, &non_prod));
                prod_scrubbed_bufs.push(mask_non_prod_lines(&lexed.scrubbed, &non_prod));
            } else if is_build_rs {
                total_scanned_files += 1;
                let non_prod = find_non_prod_line_ranges(&lexed.scrubbed);
                violations.extend(lint_lexed_rust_file(&rel_str, &content, &lexed, &non_prod));
            }
            if !is_build_rs {
                all_scrubbed_bufs.push(lexed.scrubbed);
            }
        }

        let toml_path = crate_dir.join("Cargo.toml");
        if toml_path.is_file() {
            let toml_text = fs::read_to_string(&toml_path)
                .map_err(|e| format!("Failed to read {}: {e}", toml_path.display()))?;
            let rel_toml = toml_path
                .strip_prefix(repo_root)
                .unwrap_or(&toml_path)
                .to_string_lossy();
            let prod_refs: Vec<&str> = prod_scrubbed_bufs.iter().map(String::as_str).collect();
            let all_refs: Vec<&str> = all_scrubbed_bufs.iter().map(String::as_str).collect();
            violations.extend(check_crate_unused_dependencies(
                &rel_toml,
                &toml_text,
                &prod_refs,
                &all_refs,
            ));
        }

        // Scan JSON and Markdown files inside each crate for confidential reference leaks.
        let mut crate_doc_rels = Vec::new();
        collect_leak_guard_files_under(repo_root, crate_dir, false, &mut crate_doc_rels)?;
        for rel in &crate_doc_rels {
            let full = repo_root.join(rel);
            let content = fs::read_to_string(&full)
                .map_err(|e| format!("Failed to read {}: {e}", full.display()))?;
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            total_scanned_files += 1;
            violations.extend(scan_confidential_reference_tokens(&rel_str, &content));
        }
    }

    // Scan Rust, JSON, and Markdown files across `verification/` for confidential reference leaks.
    let verification_dir = repo_root.join("verification");
    if verification_dir.is_dir() {
        let mut ver_rels = Vec::new();
        collect_leak_guard_files_under(repo_root, &verification_dir, true, &mut ver_rels)?;
        for rel in &ver_rels {
            let full = repo_root.join(rel);
            let content = fs::read_to_string(&full)
                .map_err(|e| format!("Failed to read {}: {e}", full.display()))?;
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            total_scanned_files += 1;
            violations.extend(scan_confidential_reference_tokens(&rel_str, &content));
        }
    }

    Ok(DomainStaticLintResult {
        ok: violations.is_empty(),
        scanned_files: total_scanned_files,
        violations,
    })
}

#[derive(Default)]
struct UnifiedZeroDiffAcc {
    cur_file: Option<String>,
    rs_only: bool,
    map: BTreeMap<String, Vec<(usize, usize)>>,
}

impl UnifiedZeroDiffAcc {
    fn push_line(&mut self, line: &str) {
        if let Some(rest) = line.strip_prefix("+++ b/") {
            let file = rest.trim().replace('\\', "/");
            if !self.rs_only || file.ends_with(".rs") {
                self.map.entry(file.clone()).or_default();
                self.cur_file = Some(file);
            } else {
                self.cur_file = None;
            }
            return;
        }
        if line.starts_with("+++ /dev/null") {
            self.cur_file = None;
            return;
        }
        let Some(ref file) = self.cur_file else {
            return;
        };
        if let Some(after_at) = line.strip_prefix("@@ ") {
            if let Some(plus_idx) = after_at.find('+') {
                let plus_part = &after_at[plus_idx + 1..];
                let token = plus_part.split_whitespace().next().unwrap_or("");
                let (start_str, count_opt) = match token.split_once(',') {
                    Some((s, c)) => (s, Some(c)),
                    None => (token, None),
                };
                if let Ok(start) = start_str.parse::<usize>() {
                    let count = match count_opt {
                        Some(c) => c.parse::<usize>().unwrap_or(0),
                        None => 1,
                    };
                    if count > 0 {
                        if let Some(vec) = self.map.get_mut(file) {
                            vec.push((start, start.saturating_add(count - 1)));
                        }
                    }
                }
            }
        }
    }
}

/// Parses `git diff -U0` output into a map of relative file path -> 1-based `(start_line, end_line)` hunks.
pub fn parse_unified_zero_diff(diff_text: &str) -> BTreeMap<String, Vec<(usize, usize)>> {
    let mut acc = UnifiedZeroDiffAcc::default();
    for line in diff_text.lines() {
        acc.push_line(line);
    }
    acc.map
}

fn ranges_overlap(span_start: usize, span_end: usize, ranges: &[(usize, usize)]) -> bool {
    let hi = span_end.max(span_start);
    ranges.iter().any(|&(s, e)| span_start <= e && hi >= s)
}

/// Classifies a Clippy diagnostic against changed line ranges and test/verified exemptions.
pub fn classify_clippy_diagnostic(
    code: &str,
    level: &str,
    rel_file: &str,
    line: usize,
    pkg_name: &str,
    changed_map: &BTreeMap<String, Vec<(usize, usize)>>,
    non_prod_ranges_by_file: &BTreeMap<String, Vec<(usize, usize)>>,
) -> Option<ClippyVerdict> {
    classify_clippy_diagnostic_span(
        code,
        level,
        rel_file,
        line,
        line,
        pkg_name,
        changed_map,
        non_prod_ranges_by_file,
    )
}

/// Span-aware classifier checking whether `[line_start, line_end]` overlaps any modified hunk.
#[allow(clippy::too_many_arguments)]
pub fn classify_clippy_diagnostic_span(
    code: &str,
    level: &str,
    rel_file: &str,
    line_start: usize,
    line_end: usize,
    pkg_name: &str,
    changed_map: &BTreeMap<String, Vec<(usize, usize)>>,
    non_prod_ranges_by_file: &BTreeMap<String, Vec<(usize, usize)>>,
) -> Option<ClippyVerdict> {
    if code.is_empty() || rel_file.is_empty() || line_start == 0 {
        return None;
    }
    let norm = rel_file.replace('\\', "/");
    let ranges = changed_map.get(&norm)?;
    if !ranges_overlap(line_start, line_end, ranges) {
        return None;
    }

    let end_line = line_end.max(line_start);
    let is_test = is_test_file_path(&norm)
        || non_prod_ranges_by_file
            .get(&norm)
            .is_some_and(|r| r.iter().any(|&(s, e)| line_start >= s && end_line <= e));
    let verified = is_verified_crate(pkg_name, &norm);

    if WARN_CLIPPY_LINTS.contains(&code) {
        if verified || is_test {
            return None;
        }
        return Some(ClippyVerdict::Warn);
    }
    if HARD_CLIPPY_LINTS.contains(&code) {
        if is_test && TEST_ALLOWED_CLIPPY_LINTS.contains(&code) {
            return None;
        }
        return Some(ClippyVerdict::Error);
    }
    if code.starts_with("clippy::") && level == "error" {
        return Some(ClippyVerdict::Error);
    }
    None
}

fn read_package_name(cargo_toml: &Path) -> Result<String, String> {
    let text = fs::read_to_string(cargo_toml)
        .map_err(|e| format!("Failed to read {}: {e}", cargo_toml.display()))?;
    let parsed = parse_crate_cargo_toml_deps(&text);
    if parsed.package_name.is_empty() {
        Err(format!("Missing [package] name in {}", cargo_toml.display()))
    } else {
        Ok(parsed.package_name)
    }
}

/// Runs diff-scoped `cargo clippy --locked --message-format=json` across crates modified vs `base_ref`.
pub fn run_clippy_diff(repo_root: &Path, base_ref: &str) -> Result<ClippyDiffResult, String> {
    if base_ref.starts_with('-') {
        return Err(format!("Invalid --base git ref '{base_ref}': must not start with '-'"));
    }
    let env = current_env_map();
    let merge_base_out = run_command_sync(
        "git",
        &[
            "merge-base".to_string(),
            base_ref.to_string(),
            "HEAD".to_string(),
        ],
        repo_root,
        &env,
        GIT_CMD_TIMEOUT,
    );
    if merge_base_out.exit_code != 0 {
        return Err(format!(
            "git merge-base '{base_ref}' HEAD failed in {} (ensure checkout fetches base branch with fetch-depth: 0): {}",
            repo_root.display(),
            merge_base_out.stderr.trim()
        ));
    }
    let merge_base = merge_base_out.stdout.trim().to_string();
    if merge_base.is_empty() || merge_base.starts_with('-') {
        return Err(format!(
            "git merge-base '{base_ref}' HEAD returned invalid commit '{merge_base}'"
        ));
    }

    let mut changed_map: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    let stream_git_diff = |diff_args: &[String],
                           out_map: &mut BTreeMap<String, Vec<(usize, usize)>>|
     -> Result<(), String> {
        let acc = std::sync::Arc::new(std::sync::Mutex::new(UnifiedZeroDiffAcc {
            cur_file: None,
            rs_only: true,
            map: BTreeMap::new(),
        }));
        let acc_sink = std::sync::Arc::clone(&acc);
        let res = run_command_streaming_stdout_lines(
            "git",
            diff_args,
            repo_root,
            &env,
            GIT_CMD_TIMEOUT,
            move |line| {
                if let Ok(mut g) = acc_sink.lock() {
                    g.push_line(line);
                }
            },
        );
        if res.exit_code != 0 || res.stderr.contains(OUTPUT_TRUNCATED_MARKER) {
            return Err(res.stderr.trim().to_string());
        }
        let parsed = acc
            .lock()
            .map(|g| g.map.clone())
            .map_err(|_| "git diff accumulator lock poisoned".to_string())?;
        for (file, ranges) in parsed {
            out_map.entry(file).or_default().extend(ranges);
        }
        Ok(())
    };

    // Single diff from `merge_base` directly to the working tree so committed, staged, and
    // unstaged changes all use exact working-tree line coordinates matching `cargo clippy` spans.
    stream_git_diff(
        &[
            "-c".to_string(),
            "color.ui=false".to_string(),
            "-c".to_string(),
            "diff.noprefix=false".to_string(),
            "-c".to_string(),
            "diff.mnemonicPrefix=false".to_string(),
            "-c".to_string(),
            "core.quotePath=false".to_string(),
            "diff".to_string(),
            "--no-ext-diff".to_string(),
            "--no-color".to_string(),
            "-U0".to_string(),
            merge_base.clone(),
            "--".to_string(),
            "*.rs".to_string(),
        ],
        &mut changed_map,
    )
    .map_err(|e| format!("git diff {merge_base} failed: {e}"))?;

    let untracked_paths = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let untracked_sink = std::sync::Arc::clone(&untracked_paths);
    let untracked = run_command_streaming_stdout_lines(
        "git",
        &[
            "-c".to_string(),
            "core.quotePath=false".to_string(),
            "ls-files".to_string(),
            "--others".to_string(),
            "--exclude-standard".to_string(),
            "--".to_string(),
            "*.rs".to_string(),
        ],
        repo_root,
        &env,
        GIT_CMD_TIMEOUT,
        move |line| {
            let trimmed = line.trim();
            if trimmed.ends_with(".rs") {
                if let Ok(mut g) = untracked_sink.lock() {
                    g.push(trimmed.to_string());
                }
            }
        },
    );
    if untracked.exit_code != 0 || untracked.stderr.contains(OUTPUT_TRUNCATED_MARKER) {
        return Err(format!(
            "git ls-files --others failed: {}",
            untracked.stderr.trim()
        ));
    }
    let untracked_list = untracked_paths
        .lock()
        .map(|g| g.clone())
        .map_err(|_| "git ls-files accumulator lock poisoned".to_string())?;
    for rel in untracked_list {
        let full = repo_root.join(&rel);
        let content = fs::read_to_string(&full)
            .map_err(|e| format!("Failed to read untracked {}: {e}", full.display()))?;
        let count = content.lines().count().max(1);
        changed_map
            .entry(rel.replace('\\', "/"))
            .or_default()
            .push((1, count));
    }

    if changed_map.is_empty() {
        return Ok(ClippyDiffResult {
            ok: true,
            base_ref: base_ref.to_string(),
            checked_crates: Vec::new(),
            hard_findings: Vec::new(),
            advisory_warnings: Vec::new(),
        });
    }

    let mut pkgs: BTreeMap<String, bool> = BTreeMap::new();
    let mut non_prod_ranges_by_file: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();

    for rel_path in changed_map.keys() {
        let full = repo_root.join(rel_path);
        if full.is_file() && !is_test_file_path(rel_path) {
            let src = fs::read_to_string(&full)
                .map_err(|e| format!("Failed to read {}: {e}", full.display()))?;
            let lexed = lex_rust_source(&src);
            non_prod_ranges_by_file
                .insert(rel_path.clone(), find_non_prod_line_ranges(&lexed.scrubbed));
        }
        if let Some(rest) = rel_path.strip_prefix("crates/") {
            if let Some((crate_dir, _)) = rest.split_once('/') {
                let toml = repo_root.join("crates").join(crate_dir).join("Cargo.toml");
                if toml.is_file() {
                    let pkg_name = read_package_name(&toml)?;
                    let verified = is_verified_crate(&pkg_name, rel_path);
                    pkgs.insert(pkg_name, verified);
                }
            }
        }
    }

    if pkgs.is_empty() {
        return Ok(ClippyDiffResult {
            ok: true,
            base_ref: base_ref.to_string(),
            checked_crates: Vec::new(),
            hard_findings: Vec::new(),
            advisory_warnings: Vec::new(),
        });
    }

    let target_dir = resolve_cargo_target_dir_from(repo_root, &env);
    let mut cargo_env = env;
    cargo_env.insert(
        "CARGO_TARGET_DIR".to_string(),
        target_dir.to_string_lossy().into_owned(),
    );

    let mut hard_findings_set = BTreeSet::new();
    let mut warn_findings_set = BTreeSet::new();
    let checked_crates: Vec<String> = pkgs.keys().cloned().collect();

    for (pkg_name, verified) in &pkgs {
        // Keep `clippy::correctness` at `-D` (`error` level) so deny-by-default correctness bugs
        // are NEVER downgraded to warnings, and stream `json-diagnostic-short` lines in O(1) memory
        // so large crates (`l2-server` > 25 MiB of JSON) never hit a 32 MiB capture ceiling!
        let mut args: Vec<String> = vec![
            "clippy".to_string(),
            "--locked".to_string(),
            "--message-format=json-diagnostic-short".to_string(),
            "-p".to_string(),
            pkg_name.clone(),
            "--all-targets".to_string(),
            "--".to_string(),
            "-D".to_string(),
            "clippy::correctness".to_string(),
        ];
        for lint in HARD_CLIPPY_LINTS {
            args.push("-W".to_string());
            args.push((*lint).to_string());
        }
        if !verified {
            for lint in WARN_CLIPPY_LINTS {
                args.push("-W".to_string());
                args.push((*lint).to_string());
            }
        }

        let pkg_hard_and_warn = std::sync::Arc::new(std::sync::Mutex::new((
            BTreeSet::<String>::new(),
            BTreeSet::<String>::new(),
            false,
        )));
        let sink_state = std::sync::Arc::clone(&pkg_hard_and_warn);
        let pkg_name_owned = pkg_name.clone();
        let changed_clone = changed_map.clone();
        let non_prod_clone = non_prod_ranges_by_file.clone();

        let res = run_command_streaming_stdout_lines(
            "cargo",
            &args,
            repo_root,
            &cargo_env,
            CLIPPY_CMD_TIMEOUT,
            move |raw_line| {
                let trimmed = raw_line.trim();
                if trimmed.is_empty() {
                    return;
                }
                let Ok(obj) = serde_json::from_str::<Value>(trimmed) else {
                    return;
                };
                if obj.get("reason").and_then(Value::as_str) != Some("compiler-message") {
                    return;
                }
                let Some(msg_obj) = obj.get("message") else {
                    return;
                };
                let level = msg_obj.get("level").and_then(Value::as_str).unwrap_or("");
                let code = msg_obj
                    .get("code")
                    .and_then(|c| c.get("code"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let message_txt = msg_obj.get("message").and_then(Value::as_str).unwrap_or("");
                let primary_span = msg_obj
                    .get("spans")
                    .and_then(Value::as_array)
                    .and_then(|arr| {
                        arr.iter()
                            .find(|s| s.get("is_primary").and_then(Value::as_bool) == Some(true))
                    });

                if let Some(span) = primary_span {
                    if let (Some(file_name), Some(line_u64)) = (
                        span.get("file_name").and_then(Value::as_str),
                        span.get("line_start").and_then(Value::as_u64),
                    ) {
                        if let Ok(line_no) = usize::try_from(line_u64) {
                            let line_end = span
                                .get("line_end")
                                .and_then(Value::as_u64)
                                .and_then(|le| usize::try_from(le).ok())
                                .unwrap_or(line_no);
                            if let Some(verdict) = classify_clippy_diagnostic_span(
                                code,
                                level,
                                file_name,
                                line_no,
                                line_end,
                                &pkg_name_owned,
                                &changed_clone,
                                &non_prod_clone,
                            ) {
                                let entry = format!(
                                    "{}:{line_no} [{code}] {message_txt}",
                                    file_name.replace('\\', "/")
                                );
                                if let Ok(mut guard) = sink_state.lock() {
                                    match verdict {
                                        ClippyVerdict::Error => {
                                            guard.0.insert(entry);
                                            guard.2 = true;
                                        }
                                        ClippyVerdict::Warn => {
                                            guard.1.insert(entry);
                                        }
                                    }
                                }
                                return;
                            }
                        }
                    }
                }

                // Never mask any `level == "error"` diagnostic (rustc compile error, macro-expanded error,
                // or deny-level `clippy::correctness` error anywhere in the crate).
                if level == "error" {
                    let tag = if code.is_empty() { "rustc-error" } else { code };
                    let loc = primary_span
                        .and_then(|s| {
                            let f = s.get("file_name")?.as_str()?;
                            let l = s.get("line_start")?.as_u64()?;
                            Some(format!("{}:{l}", f.replace('\\', "/")))
                        })
                        .unwrap_or_else(|| pkg_name_owned.clone());
                    if let Ok(mut guard) = sink_state.lock() {
                        guard.0.insert(format!("{loc} [{tag}] {message_txt}"));
                        guard.2 = true;
                    }
                }
            },
        );

        let (pkg_hard, pkg_warn, saw_pkg_error) = pkg_hard_and_warn
            .lock()
            .map(|g| (g.0.clone(), g.1.clone(), g.2))
            .map_err(|_| format!("clippy diagnostic sink lock poisoned for {pkg_name}"))?;
        hard_findings_set.extend(pkg_hard);
        warn_findings_set.extend(pkg_warn);

        // Per-crate fail-closed exit & truncation guard: any non-zero exit without a recorded error
        // diagnostic, OR any timeout / OOM / 16 MiB line-cap / stderr truncation (even after an
        // earlier hard lint!), MUST return Err immediately so infrastructure failures are never masked.
        let infra_abort = res.exit_code == 124
            || res.exit_code == 137
            || res.stderr.contains("exceeded 16 MiB")
            || res.stderr.contains("Command timed out")
            || res.stderr.contains(OUTPUT_TRUNCATED_MARKER);
        if (res.exit_code != 0 && !saw_pkg_error) || infra_abort {
            return Err(format!(
                "cargo clippy failed or truncated output for {pkg_name} (exit {}): {}",
                res.exit_code,
                res.stderr.trim()
            ));
        }
    }

    let hard_findings: Vec<String> = hard_findings_set.into_iter().collect();
    let advisory_warnings: Vec<String> = warn_findings_set.into_iter().collect();

    Ok(ClippyDiffResult {
        ok: hard_findings.is_empty(),
        base_ref: base_ref.to_string(),
        checked_crates,
        hard_findings,
        advisory_warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confidential_reference_token_guard_positive_and_negative_controls() {
        // Positive controls: constructed leak strings must be caught in Rust, JSON, and Markdown.
        let leak_rs = format!(
            "// derived from {}{} and {} in {}\nconst X: &str = \"{}{}\";\n",
            "_",
            "vault",
            ["l2", "off"].concat(),
            ["item", "data", ".txt"].concat(),
            ["L2", "Server", "656"].concat(),
            ["/", "home", "/user"].concat(),
        );
        let rs_hits = scan_confidential_reference_tokens("crates/l2-server/src/example.rs", &leak_rs);
        assert!(
            rs_hits.len() >= 5,
            "expected >=5 leak violations in Rust sample, got {rs_hits:?}"
        );
        assert!(rs_hits
            .iter()
            .all(|v| v.rule == "no-confidential-reference-token"));

        let leak_upper_edition = format!("// Reference {} formula\n", ["P", "TS"].concat());
        let edition_hits =
            scan_confidential_reference_tokens("crates/l2-stat-core/src/lib.rs", &leak_upper_edition);
        assert_eq!(edition_hits.len(), 1, "expected uppercase edition token hit");

        let leak_bin = format!(
            "check {} and {} and {} and {} and {}\n",
            ["ai", ".obj"].concat(),
            ["L2", "NPC", ".exe"].concat(),
            ["Cach", "ed", ".exe"].concat(),
            ["L2", "Auth", "D"].concat(),
            ["rea", "-", "p", "ts"].concat(),
        );
        let bin_hits = scan_confidential_reference_tokens("verification/c4/notes.md", &leak_bin);
        assert!(
            bin_hits.len() >= 5,
            "expected >=5 binary/script leak violations, got {bin_hits:?}"
        );

        let leak_json = format!(
            "{{\"source\":\"{}\",\"archive\":\"{}\"}}\n",
            ["Post", "pacific"].concat(),
            ["PRE", "M_C4"].concat(),
        );
        let json_hits = scan_confidential_reference_tokens("verification/c4/sample.json", &leak_json);
        assert_eq!(json_hits.len(), 2, "expected 2 archive leak hits in JSON");

        // Negative controls: benign Rust identifiers (`pts`, `kai.object_id`) and public citations pass.
        let clean_rs = "\
            // Verified against https://l2hub.info/c4/items/1\n\
            pub fn score(pts: i64, kai_obj: usize) -> i64 {\n\
                let serv_id = kai.object_id;\n\
                let _ = (serv_id, kai_obj);\n\
                pts + 10\n\
            }\n\
        ";
        let clean_hits =
            scan_confidential_reference_tokens("crates/l2-server/src/clean.rs", clean_rs);
        assert!(
            clean_hits.is_empty(),
            "expected 0 hits on clean Rust code, got {clean_hits:?}"
        );

        // Self-cleanliness control: `ci_guard.rs` itself must have zero hits.
        let self_src = include_str!("ci_guard.rs");
        let self_hits = scan_confidential_reference_tokens(
            "crates/l2-base-c4-verifier/src/ci_guard.rs",
            self_src,
        );
        assert!(
            self_hits.is_empty(),
            "ci_guard.rs itself must remain leak-free, got {self_hits:?}"
        );
    }
}
