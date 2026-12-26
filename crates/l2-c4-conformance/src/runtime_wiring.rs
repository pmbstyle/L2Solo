#![forbid(unsafe_code)]
//! Static runtime-wiring gate for C4 conformance blocking rules.
//! Port of `verification/c4/conformance/check-runtime-wiring.mjs` to native Rust.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::json_util::{cmp_js_str, read_ordered_json, OVal};

const ALLOWED_STATUSES: &[&str] = &["runtime-wired", "core-only", "data-only"];
const ALLOWED_KINDS: &[&str] = &["call", "const"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WiringCounts {
    pub total: usize,
    pub runtime_wired: usize,
    pub core_only: usize,
    pub data_only: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WiringResult {
    pub ok: bool,
    pub counts: WiringCounts,
    pub violations: Vec<String>,
}

impl WiringResult {
    pub fn to_oval(&self) -> OVal {
        OVal::obj_from(vec![
            ("ok", OVal::Bool(self.ok)),
            (
                "counts",
                OVal::obj_from(vec![
                    ("total", OVal::UInt(self.counts.total as u64)),
                    ("runtimeWired", OVal::UInt(self.counts.runtime_wired as u64)),
                    ("coreOnly", OVal::UInt(self.counts.core_only as u64)),
                    ("dataOnly", OVal::UInt(self.counts.data_only as u64)),
                ]),
            ),
            (
                "violations",
                OVal::Arr(self.violations.iter().map(|v| OVal::str(v.as_str())).collect()),
            ),
        ])
    }
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_valid_ident(s: &str) -> bool {
    let bytes = s.as_bytes();
    let Some(&first) = bytes.first() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == b'_') && bytes[1..].iter().copied().all(is_ident_byte)
}

fn is_upper_const(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 2 || !bytes[0].is_ascii_uppercase() {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// Replaces Rust comments (including nested `/* ... */`) and string/char/raw-string
/// literals with ASCII spaces while preserving newlines and exact byte length.
pub fn strip_comments_and_strings(src: &str) -> String {
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut out = vec![b' '; n];
    let mut i = 0;

    while i < n {
        let ch = bytes[i];
        let next = if i + 1 < n { bytes[i + 1] } else { 0 };

        if ch == b'/' && next == b'/' {
            i += 2;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        if ch == b'/' && next == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i < n && depth > 0 {
                if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < n && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    if bytes[i] == b'\n' {
                        out[i] = b'\n';
                    }
                    i += 1;
                }
            }
            continue;
        }

        let prev_is_ident = i > 0 && is_ident_byte(bytes[i - 1]);
        let is_raw_start = !prev_is_ident
            && ((ch == b'r' && (next == b'"' || next == b'#'))
                || ((ch == b'b' || ch == b'c')
                    && next == b'r'
                    && i + 2 < n
                    && (bytes[i + 2] == b'"' || bytes[i + 2] == b'#')));
        if is_raw_start {
            let mut j = if ch == b'r' { i + 1 } else { i + 2 };
            let mut hashes = 0usize;
            while j < n && bytes[j] == b'#' {
                hashes += 1;
                j += 1;
            }
            if j < n && bytes[j] == b'"' {
                j += 1;
                while j < n {
                    if bytes[j] == b'"'
                        && j + 1 + hashes <= n
                        && bytes[j + 1..j + 1 + hashes].iter().all(|&b| b == b'#')
                    {
                        j += 1 + hashes;
                        break;
                    }
                    if bytes[j] == b'\n' {
                        out[j] = b'\n';
                    }
                    j += 1;
                }
                i = j;
                continue;
            }
        }

        let is_str_start = ch == b'"'
            || ((ch == b'b' || ch == b'c') && next == b'"' && !prev_is_ident);
        if is_str_start {
            let mut j = if ch == b'"' { i + 1 } else { i + 2 };
            while j < n {
                if bytes[j] == b'\\' {
                    if j + 1 < n && bytes[j + 1] == b'\n' {
                        out[j + 1] = b'\n';
                    }
                    j += if j + 1 < n { 2 } else { 1 };
                    continue;
                }
                if bytes[j] == b'"' {
                    j += 1;
                    break;
                }
                if bytes[j] == b'\n' {
                    out[j] = b'\n';
                }
                j += 1;
            }
            i = j;
            continue;
        }

        let is_byte_char = ch == b'b' && next == b'\'' && !prev_is_ident;
        if ch == b'\'' || is_byte_char {
            let start = if is_byte_char { i + 1 } else { i };
            if start + 2 < n && bytes[start + 1] == b'\\' {
                if bytes[start + 2] != b'\n' {
                    let esc_len = src[start + 2..]
                        .chars()
                        .next()
                        .map_or(1, char::len_utf8);
                    let mut j = start + 2 + esc_len;
                    while j < n && bytes[j] != b'\'' && bytes[j] != b'\n' && j - start < 24 {
                        j += 1;
                    }
                    if j < n && bytes[j] == b'\'' {
                        i = j + 1;
                        continue;
                    }
                }
            } else if start + 1 < n {
                if let Some(inner) = src[start + 1..].chars().next() {
                    if inner != '\'' && inner != '\n' {
                        let close = start + 1 + inner.len_utf8();
                        if close < n && bytes[close] == b'\'' {
                            i = close + 1;
                            continue;
                        }
                    }
                }
            }
        }

        out[i] = ch;
        i += 1;
    }

    String::from_utf8(out).unwrap_or_default()
}

fn split_top_level_args(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if start <= s.len() {
        parts.push(&s[start..]);
    }
    parts
}

fn cfg_expr_includes_test(expr: &str) -> bool {
    let s: String = expr.chars().filter(|c| !c.is_whitespace()).collect();
    if s == "test" {
        return true;
    }
    if s.starts_with("not(") {
        return false;
    }
    if let Some(inner) = s.strip_prefix("all(").and_then(|t| t.strip_suffix(')')) {
        return split_top_level_args(inner).into_iter().any(cfg_expr_includes_test);
    }
    if let Some(inner) = s.strip_prefix("any(").and_then(|t| t.strip_suffix(')')) {
        let args = split_top_level_args(inner);
        return !args.is_empty() && args.into_iter().all(cfg_expr_includes_test);
    }
    false
}

fn match_cfg_open(s: &str, start: usize, inner_bang: bool) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(start) != Some(&b'#') {
        return None;
    }
    let mut j = start + 1;
    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
        j += 1;
    }
    if inner_bang {
        if bytes.get(j) != Some(&b'!') {
            return None;
        }
        j += 1;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
    }
    if bytes.get(j) != Some(&b'[') {
        return None;
    }
    j += 1;
    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
        j += 1;
    }
    if !bytes[j..].starts_with(b"cfg") {
        return None;
    }
    j += 3;
    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
        j += 1;
    }
    if bytes.get(j) != Some(&b'(') {
        return None;
    }
    Some(j + 1)
}

fn find_cfg_expr_end(bytes: &[u8], expr_start: usize) -> usize {
    let mut j = expr_start;
    let mut depth = 1usize;
    while j < bytes.len() && depth > 0 {
        if bytes[j] == b'(' {
            depth += 1;
        } else if bytes[j] == b')' {
            depth -= 1;
        }
        j += 1;
    }
    j
}

fn cfg_expr_end(bytes: &[u8], expr_start: usize, after_paren: usize) -> usize {
    if after_paren > expr_start && bytes.get(after_paren - 1) == Some(&b')') {
        after_paren - 1
    } else {
        after_paren
    }
}

pub fn has_inner_cfg_test(raw_src: &str) -> bool {
    let cleaned = strip_comments_and_strings(raw_src);
    let bytes = cleaned.as_bytes();
    let mut depth_brace = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                depth_brace += 1;
                i += 1;
            }
            b'}' => {
                depth_brace = depth_brace.saturating_sub(1);
                i += 1;
            }
            b'#' if depth_brace == 0 => {
                if let Some(expr_start) = match_cfg_open(&cleaned, i, true) {
                    let after_paren = find_cfg_expr_end(bytes, expr_start);
                    let expr_end = cfg_expr_end(bytes, expr_start, after_paren);
                    if cfg_expr_includes_test(&cleaned[expr_start..expr_end]) {
                        return true;
                    }
                    i = after_paren;
                    continue;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    false
}

fn extract_path_attr(raw_slice: &str) -> Option<String> {
    let bytes = raw_slice.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if bytes.get(j) == Some(&b'[') {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if bytes[j..].starts_with(b"path") {
                    j += 4;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if bytes.get(j) == Some(&b'=') {
                        j += 1;
                        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                            j += 1;
                        }
                        if bytes.get(j) == Some(&b'"') {
                            j += 1;
                            let start = j;
                            while j < bytes.len() && bytes[j] != b'"' {
                                j += 1;
                            }
                            if j < bytes.len() && j > start {
                                return Some(raw_slice[start..j].to_string());
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn skip_attr(bytes: &[u8], open_bracket: usize) -> usize {
    let mut depth = 0usize;
    let mut j = open_bracket;
    while j < bytes.len() {
        if bytes[j] == b'[' {
            depth += 1;
        } else if bytes[j] == b']' {
            depth -= 1;
            if depth == 0 {
                return j + 1;
            }
        }
        j += 1;
    }
    bytes.len()
}

fn skip_following_attrs(bytes: &[u8], mut j: usize) -> usize {
    while j < bytes.len() {
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b'#' {
            let mut k = j + 1;
            while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                k += 1;
            }
            if k < bytes.len() && bytes[k] == b'[' {
                j = skip_attr(bytes, k);
                continue;
            }
        }
        break;
    }
    j
}

fn parse_optional_pub_prefix(slice: &str) -> usize {
    let bytes = slice.as_bytes();
    if !bytes.starts_with(b"pub") {
        return 0;
    }
    let mut j = 3;
    if j >= bytes.len() {
        return 0;
    }
    if bytes[j].is_ascii_whitespace() {
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        return j;
    }
    let mut k = j;
    while k < bytes.len() && bytes[k].is_ascii_whitespace() {
        k += 1;
    }
    if bytes.get(k) == Some(&b'(') {
        let mut depth = 1usize;
        k += 1;
        while k < bytes.len() && depth > 0 {
            if bytes[k] == b'(' {
                depth += 1;
            } else if bytes[k] == b')' {
                depth -= 1;
            }
            k += 1;
        }
        let ws_start = k;
        while k < bytes.len() && bytes[k].is_ascii_whitespace() {
            k += 1;
        }
        if k > ws_start {
            return k;
        }
    }
    0
}

fn parse_external_mod_decl(slice: &str) -> Option<(String, usize)> {
    let mut j = parse_optional_pub_prefix(slice);
    let bytes = slice.as_bytes();
    if !bytes.get(j..).is_some_and(|rest| rest.starts_with(b"mod")) {
        return None;
    }
    j += 3;
    let ws_start = j;
    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
        j += 1;
    }
    if j == ws_start {
        return None;
    }
    let name_start = j;
    if !bytes
        .get(j)
        .is_some_and(|&b| b.is_ascii_alphabetic() || b == b'_')
    {
        return None;
    }
    while j < bytes.len() && is_ident_byte(bytes[j]) {
        j += 1;
    }
    let name = slice[name_start..j].to_string();
    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
        j += 1;
    }
    if bytes.get(j) == Some(&b';') {
        Some((name, j + 1))
    } else {
        None
    }
}

pub fn strip_cfg_test(cleaned_src: &str) -> String {
    let bytes = cleaned_src.as_bytes();
    let n = bytes.len();
    let mut out = String::with_capacity(n);
    let mut cursor = 0usize;
    let mut i = 0usize;

    while i < n {
        if bytes[i] != b'#' {
            i += 1;
            continue;
        }
        let Some(expr_start) = match_cfg_open(cleaned_src, i, false) else {
            i += 1;
            continue;
        };
        let after_paren = find_cfg_expr_end(bytes, expr_start);
        let expr_end = cfg_expr_end(bytes, expr_start, after_paren);
        if !cfg_expr_includes_test(&cleaned_src[expr_start..expr_end]) {
            out.push_str(&cleaned_src[cursor..after_paren]);
            cursor = after_paren;
            i = after_paren;
            continue;
        }

        let mut j = after_paren;
        while j < n && bytes[j] != b']' {
            j += 1;
        }
        if j < n {
            j += 1;
        }
        out.push_str(&cleaned_src[cursor..i]);
        j = skip_following_attrs(bytes, j);

        if let Some((_name, len)) = parse_external_mod_decl(&cleaned_src[j..]) {
            cursor = j + len;
            i = cursor;
            continue;
        }

        let mut depth_paren = 0usize;
        let mut depth_bracket = 0usize;
        let mut found_end = false;
        while j < n {
            match bytes[j] {
                b'(' => depth_paren += 1,
                b')' => depth_paren = depth_paren.saturating_sub(1),
                b'[' => depth_bracket += 1,
                b']' => depth_bracket = depth_bracket.saturating_sub(1),
                b';' if depth_paren == 0 && depth_bracket == 0 => {
                    cursor = j + 1;
                    found_end = true;
                    break;
                }
                b'{' if depth_paren == 0 && depth_bracket == 0 => {
                    let mut brace = 0usize;
                    while j < n {
                        if bytes[j] == b'{' {
                            brace += 1;
                        } else if bytes[j] == b'}' {
                            brace -= 1;
                            if brace == 0 {
                                j += 1;
                                break;
                            }
                        }
                        j += 1;
                    }
                    cursor = j;
                    found_end = true;
                    break;
                }
                _ => {}
            }
            j += 1;
        }
        if !found_end {
            cursor = n;
            break;
        }
        out.push(' ');
        i = cursor;
    }

    if cursor < n {
        out.push_str(&cleaned_src[cursor..]);
    }
    out
}

fn match_use_prefix(slice: &str) -> Option<usize> {
    let bytes = slice.as_bytes();
    let mut j = 0usize;
    if bytes.starts_with(b"pub") {
        let mut k = 3;
        while k < bytes.len() && bytes[k].is_ascii_whitespace() {
            k += 1;
        }
        if bytes.get(k) == Some(&b'(') {
            let mut depth = 1usize;
            k += 1;
            while k < bytes.len() && depth > 0 {
                if bytes[k] == b'(' {
                    depth += 1;
                } else if bytes[k] == b')' {
                    depth -= 1;
                }
                k += 1;
            }
            while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                k += 1;
            }
            j = k;
        } else if k > 3 {
            j = k;
        } else {
            return None;
        }
    }
    if !bytes.get(j..).is_some_and(|rest| rest.starts_with(b"use")) {
        return None;
    }
    let after = j + 3;
    if bytes.get(after).is_some_and(|&b| is_ident_byte(b)) {
        return None;
    }
    Some(after)
}

pub fn strip_use_statements(code: &str) -> String {
    let bytes = code.as_bytes();
    let n = bytes.len();
    let mut out = String::with_capacity(n);
    let mut i = 0usize;
    let mut chunk_start = 0usize;

    while i < n {
        let prev = if i == 0 { b'\n' } else { bytes[i - 1] };
        let at_boundary = matches!(prev, b'\n' | b';' | b'{' | b'}' | b' ' | b'\t');
        if at_boundary && (bytes[i] == b'u' || bytes[i] == b'p') {
            if let Some(after_use) = match_use_prefix(&code[i..]) {
                out.push_str(&code[chunk_start..i]);
                let mut j = i + after_use;
                let mut depth = 0usize;
                while j < n {
                    match bytes[j] {
                        b'{' => depth += 1,
                        b'}' => depth = depth.saturating_sub(1),
                        b';' if depth == 0 => {
                            j += 1;
                            break;
                        }
                        _ => {}
                    }
                    j += 1;
                }
                out.push(' ');
                i = j;
                chunk_start = i;
                continue;
            }
        }
        i += 1;
    }
    if chunk_start < n {
        out.push_str(&code[chunk_start..]);
    }
    out
}

pub fn extract_executable_code(raw_src: &str) -> String {
    if has_inner_cfg_test(raw_src) {
        return String::new();
    }
    let no_comments = strip_comments_and_strings(raw_src);
    let no_tests = strip_cfg_test(&no_comments);
    strip_use_statements(&no_tests)
}

struct CfgTestModDecl {
    name: String,
    path_override: Option<String>,
}

fn find_cfg_test_mod_decls(raw_src: &str) -> Vec<CfgTestModDecl> {
    let mut decls = Vec::new();
    let cleaned = strip_comments_and_strings(raw_src);
    let bytes = cleaned.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;

    while i < n {
        if bytes[i] != b'#' {
            i += 1;
            continue;
        }
        let Some(expr_start) = match_cfg_open(&cleaned, i, false) else {
            i += 1;
            continue;
        };
        let after_paren = find_cfg_expr_end(bytes, expr_start);
        let expr_end = cfg_expr_end(bytes, expr_start, after_paren);
        if !cfg_expr_includes_test(&cleaned[expr_start..expr_end]) {
            i = after_paren;
            continue;
        }
        let mut j = after_paren;
        while j < n && bytes[j] != b']' {
            j += 1;
        }
        if j < n {
            j += 1;
        }
        let attrs_end = skip_following_attrs(bytes, j);
        if let Some((name, _len)) = parse_external_mod_decl(&cleaned[attrs_end..]) {
            let path_override = extract_path_attr(&raw_src[i..attrs_end]);
            decls.push(CfgTestModDecl {
                name,
                path_override,
            });
        }
        i = after_paren;
    }
    decls
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn discover_cfg_test_files(repo_root: &Path) -> BTreeSet<String> {
    let mut excluded = BTreeSet::new();
    let mut rs_files = Vec::new();
    collect_rs_files(&repo_root.join("crates"), &mut rs_files);
    for rs_file in rs_files {
        let Ok(raw) = fs::read_to_string(&rs_file) else {
            continue;
        };
        let rel_self = rs_file
            .strip_prefix(repo_root)
            .unwrap_or(&rs_file)
            .to_string_lossy()
            .replace('\\', "/");
        if has_inner_cfg_test(&raw) {
            excluded.insert(rel_self);
            continue;
        }
        if !raw.contains("cfg") {
            continue;
        }
        let decls = find_cfg_test_mod_decls(&raw);
        if decls.is_empty() {
            continue;
        }
        let dir = rs_file.parent().unwrap_or(repo_root);
        let stem = rs_file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let search_dirs = if matches!(stem, "mod" | "lib" | "main") {
            vec![dir.to_path_buf()]
        } else {
            vec![dir.to_path_buf(), dir.join(stem)]
        };
        for decl in decls {
            if let Some(ref rel_override) = decl.path_override {
                for base in &search_dirs {
                    let candidate = normalize_path(&base.join(rel_override));
                    if candidate.exists() {
                        if let Ok(rel) = candidate.strip_prefix(repo_root) {
                            excluded.insert(rel.to_string_lossy().replace('\\', "/"));
                        }
                    }
                }
            }
            for base in &search_dirs {
                for candidate in [
                    base.join(format!("{}.rs", decl.name)),
                    base.join(&decl.name).join("mod.rs"),
                ] {
                    if candidate.exists() {
                        if let Ok(rel) = candidate.strip_prefix(repo_root) {
                            excluded.insert(rel.to_string_lossy().replace('\\', "/"));
                        }
                    }
                }
            }
        }
    }
    excluded
}

fn preceding_keyword(code: &str, idx: usize) -> Option<&str> {
    let mut end = idx;
    let bytes = code.as_bytes();
    while end > 0 && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    if end == idx {
        return None;
    }
    let mut start = end;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    if start < end {
        Some(&code[start..end])
    } else {
        None
    }
}

pub fn has_call_site(code: &str, symbol: &str) -> bool {
    let bytes = code.as_bytes();
    let sym_bytes = symbol.as_bytes();
    let n = bytes.len();
    let mut pos = 0usize;
    while let Some(rel) = code[pos..].find(symbol) {
        let idx = pos + rel;
        pos = idx + sym_bytes.len();
        if idx > 0 && is_ident_byte(bytes[idx - 1]) {
            continue;
        }
        let mut j = idx + sym_bytes.len();
        while j < n && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        // Optional turbofish `::<...>` (supports nested `<...>`).
        if bytes.get(j..j + 2) == Some(b"::") {
            let mut k = j + 2;
            while k < n && bytes[k].is_ascii_whitespace() {
                k += 1;
            }
            if bytes.get(k) == Some(&b'<') {
                let mut depth = 1usize;
                k += 1;
                while k < n && depth > 0 {
                    if bytes[k] == b'<' {
                        depth += 1;
                    } else if bytes[k] == b'>' {
                        depth -= 1;
                    }
                    k += 1;
                }
                if depth != 0 {
                    continue;
                }
                j = k;
                while j < n && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
            } else {
                continue;
            }
        }
        let is_call = bytes.get(j) == Some(&b'(')
            || (bytes.get(j) == Some(&b'!') && {
                let mut k = j + 1;
                while k < n && bytes[k].is_ascii_whitespace() {
                    k += 1;
                }
                bytes.get(k) == Some(&b'(')
            });
        if !is_call {
            continue;
        }
        if matches!(
            preceding_keyword(code, idx),
            Some("fn" | "struct" | "enum" | "type" | "trait" | "mod")
        ) {
            continue;
        }
        return true;
    }
    false
}

pub fn has_const_use(code: &str, symbol: &str) -> bool {
    if !is_upper_const(symbol) {
        return false;
    }
    let bytes = code.as_bytes();
    let sym_bytes = symbol.as_bytes();
    let mut pos = 0usize;
    while let Some(rel) = code[pos..].find(symbol) {
        let idx = pos + rel;
        let end = idx + sym_bytes.len();
        pos = end;
        if idx > 0 && is_ident_byte(bytes[idx - 1]) {
            continue;
        }
        if end < bytes.len() && is_ident_byte(bytes[end]) {
            continue;
        }
        let kw = preceding_keyword(code, idx);
        if matches!(kw, Some("const" | "static")) {
            continue;
        }
        if kw == Some("mut") {
            let mut before_mut = idx;
            while before_mut > 0 && bytes[before_mut - 1].is_ascii_whitespace() {
                before_mut -= 1;
            }
            before_mut = before_mut.saturating_sub(3);
            if preceding_keyword(code, before_mut) == Some("static") {
                continue;
            }
        }
        return true;
    }
    false
}

fn is_under_tests_dir(rel_path: &str) -> bool {
    rel_path.split('/').any(|seg| seg == "tests")
}

pub fn verify_runtime_wiring(
    repo_root: &Path,
    wiring_doc: &OVal,
    blocking_ids: &[String],
    registry_ids: Option<&BTreeSet<String>>,
) -> WiringResult {
    let mut violations = Vec::new();
    let mut counts = WiringCounts::default();

    if wiring_doc.as_obj().is_none() {
        return WiringResult {
            ok: false,
            counts,
            violations: vec!["runtime-wiring.json must be a JSON object".to_string()],
        };
    }
    if wiring_doc.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
        violations.push("runtime-wiring.json schemaVersion must be 1".to_string());
    }
    let Some(rules_entries) = wiring_doc.get("rules").and_then(OVal::as_obj) else {
        violations.push("runtime-wiring.json missing rules object".to_string());
        return WiringResult {
            ok: false,
            counts,
            violations,
        };
    };

    let rule_keys: Vec<&str> = rules_entries.iter().map(|(k, _)| k.as_str()).collect();
    let mut sorted_keys = rule_keys.clone();
    sorted_keys.sort_by(|a, b| cmp_js_str(a, b));
    if rule_keys != sorted_keys {
        violations.push("runtime-wiring.json rules keys must be sorted alphabetically".to_string());
    }

    let blocking_set: BTreeSet<&str> = blocking_ids.iter().map(String::as_str).collect();
    let wiring_set: BTreeSet<&str> = rule_keys.iter().copied().collect();

    for id in blocking_ids {
        if !wiring_set.contains(id.as_str()) {
            violations.push(format!("blocking rule missing from runtime-wiring.json: {id}"));
        }
    }
    for &id in &rule_keys {
        if !blocking_set.contains(id) {
            violations.push(format!(
                "runtime-wiring.json rule is not in blocking-rules.json: {id}"
            ));
        }
        if let Some(reg) = registry_ids {
            if !reg.contains(id) {
                violations.push(format!(
                    "runtime-wiring.json rule missing from rule-registry.json: {id}"
                ));
            }
        }
    }

    let cfg_test_files = discover_cfg_test_files(repo_root);
    let mut file_cache: BTreeMap<String, Option<String>> = BTreeMap::new();
    let rule_map: BTreeMap<&str, &OVal> = rules_entries
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .collect();

    for id in sorted_keys {
        let entry = rule_map[id];
        counts.total += 1;
        if entry.as_obj().is_none() {
            violations.push(format!("{id}: entry must be a JSON object"));
            continue;
        }
        let status = entry.get("status").and_then(OVal::as_str).unwrap_or("");
        if !ALLOWED_STATUSES.contains(&status) {
            violations.push(format!(
                "{id}: invalid status \"{status}\" (expected runtime-wired|core-only|data-only)"
            ));
            continue;
        }

        match status {
            "runtime-wired" => {
                counts.runtime_wired += 1;
                let Some(calls) = entry.get("calls").and_then(OVal::as_arr) else {
                    violations.push(format!(
                        "{id}: runtime-wired entry must declare non-empty calls[]"
                    ));
                    continue;
                };
                if calls.is_empty() {
                    violations.push(format!(
                        "{id}: runtime-wired entry must declare non-empty calls[]"
                    ));
                    continue;
                }
                let mut has_server_call = false;
                for call in calls {
                    if call.as_obj().is_none() {
                        violations.push(format!(
                            "{id}: call entry must be an object {{ file, symbol }}"
                        ));
                        continue;
                    }
                    let rel_file = call
                        .get("file")
                        .and_then(OVal::as_str)
                        .map(|s| s.replace('\\', "/"))
                        .unwrap_or_default();
                    let symbol = call
                        .get("symbol")
                        .and_then(OVal::as_str)
                        .map(str::trim)
                        .unwrap_or("");
                    let kind = match call.get("kind") {
                        None => "call",
                        Some(v) => v.as_str().unwrap_or(""),
                    };
                    if !ALLOWED_KINDS.contains(&kind) {
                        violations.push(format!(
                            "{id}: invalid call kind \"{kind}\" (expected call|const)"
                        ));
                        continue;
                    }
                    if rel_file.is_empty() || !rel_file.ends_with(".rs") {
                        violations.push(format!(
                            "{id}: call entry file must be a .rs path (got \"{rel_file}\")"
                        ));
                        continue;
                    }
                    if rel_file.starts_with('/') || rel_file.contains("..") {
                        violations.push(format!(
                            "{id}: call entry file must be repo-relative without '..' (\"{rel_file}\")"
                        ));
                        continue;
                    }
                    if !is_valid_ident(symbol) {
                        violations.push(format!(
                            "{id}: call entry symbol must be a Rust identifier (got \"{symbol}\")"
                        ));
                        continue;
                    }
                    if is_under_tests_dir(&rel_file) {
                        violations.push(format!(
                            "{id}: call entry points into tests/ directory (\"{rel_file}\")"
                        ));
                        continue;
                    }
                    if cfg_test_files.contains(&rel_file) {
                        violations.push(format!(
                            "{id}: call entry points into #[cfg(test)] / #![cfg(test)] module file (\"{rel_file}\")"
                        ));
                        continue;
                    }
                    if rel_file.starts_with("crates/l2-server/src/") {
                        has_server_call = true;
                    }
                    let code_opt = file_cache
                        .entry(rel_file.clone())
                        .or_insert_with(|| {
                            let full = repo_root.join(&rel_file);
                            if !full.is_file() {
                                return None;
                            }
                            fs::read_to_string(&full)
                                .ok()
                                .map(|raw| extract_executable_code(&raw))
                        })
                        .as_deref();
                    let Some(code) = code_opt else {
                        violations.push(format!("{id}: call entry file not found (\"{rel_file}\")"));
                        continue;
                    };
                    let ok = if kind == "const" {
                        has_const_use(code, symbol)
                    } else {
                        has_call_site(code, symbol)
                    };
                    if !ok {
                        if kind == "const" {
                            violations.push(format!(
                                "{id}: constant \"{symbol}\" not referenced in non-test executable code of \"{rel_file}\""
                            ));
                        } else {
                            violations.push(format!(
                                "{id}: call site \"{symbol}(...)\" not found in non-test executable code of \"{rel_file}\""
                            ));
                        }
                    }
                }
                if !has_server_call {
                    violations.push(format!(
                        "{id}: runtime-wired entry must include at least one call under crates/l2-server/src/"
                    ));
                }
            }
            "core-only" => {
                counts.core_only += 1;
                let has_reason = entry
                    .get("reason")
                    .and_then(OVal::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
                if !has_reason {
                    violations.push(format!("{id}: core-only entry requires a non-empty reason"));
                }
            }
            "data-only" => {
                counts.data_only += 1;
                let has_reason = entry
                    .get("reason")
                    .and_then(OVal::as_str)
                    .is_some_and(|s| !s.trim().is_empty());
                if !has_reason {
                    violations.push(format!("{id}: data-only entry requires a non-empty reason"));
                }
            }
            _ => {}
        }
    }

    WiringResult {
        ok: violations.is_empty(),
        counts,
        violations,
    }
}

pub fn run_selftest() -> Result<(), String> {
    struct TempGuard(PathBuf);
    impl Drop for TempGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_base = std::env::temp_dir().join(format!(
        "l2-wiring-selftest-{}-{nonce}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp_base);
    let _guard = TempGuard(tmp_base.clone());

    let server_dir = tmp_base.join("crates/l2-server/src");
    let tests_dir = tmp_base.join("crates/l2-server/tests");
    fs::create_dir_all(&server_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&tests_dir).map_err(|e| e.to_string())?;
    let padding = "x".repeat(700);
    let lib_src = [
        "use l2_core::{only_imported, multiline_a,",
        "    multiline_b};",
        "pub use l2_core::reexported_only;",
        "pub(in crate::some::very::long::module::path::name) use l2_core::long_pub_in_use;",
        "pub const MAX_LIMIT_USED: i64 = 100;",
        "pub const MAX_LIMIT_DECL_ONLY: i64 = 200;",
        "pub fn def_only_stub() {}",
        "pub struct Holder { pub field_only_sym: bool }",
        "// comment_only_sym()",
        "/* block_comment_sym() /* nested */ */",
        "#[cfg( test )]",
        "mod external_tests;",
        "#[cfg(all(test, unix))]",
        "#[path = \"custom_path_t.rs\"]",
        "mod renamed_tests;",
        &format!("/* {padding} */"),
        "#[cfg(test)]",
        "#[path = \"far_comment_path_t.rs\"]",
        "mod far_comment_tests;",
        "#[cfg(any(test, unix))]",
        "pub fn unix_or_test() { unix_or_test_sym(); }",
        "#[cfg(test)]",
        "fn array_ret_test() -> [u8; 4] { leaked_ret_arr(); [0; 4] }",
        "#[cfg(all(test, not(feature = \"x\")))]",
        "fn cfg_all_test() { leaked_cfg_all(); }",
        "pub fn run(h: Holder) -> bool {",
        "    let _url = \"https://example.com/string_literal_sym()\";",
        "    let _raw = r#\"raw_literal_sym()\"#;",
        "    let _c = MAX_LIMIT_USED;",
        "    let _f = h.field_only_sym;",
        "    real_call_sym(1);",
        "    turbofish_sym::<i32>(2);",
        "    h.field_only_sym",
        "}",
        "mod inner_test_file;",
        "mod nested_inner_attr_mod {",
        "    #![cfg(test)]",
        "    fn nested_t() { nested_inner_attr_sym(); }",
        "}",
        "#[cfg(test)]",
        "mod tests {",
        "    fn t() { test_only_sym(); }",
        "}",
    ]
    .join("\n");
    fs::write(server_dir.join("lib.rs"), lib_src).map_err(|e| e.to_string())?;
    fs::write(
        server_dir.join("external_tests.rs"),
        "pub fn helper() { external_test_sym(); }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        server_dir.join("custom_path_t.rs"),
        "pub fn helper() { custom_path_sym(); }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        server_dir.join("far_comment_path_t.rs"),
        "pub fn helper() { far_comment_path_sym(); }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        server_dir.join("inner_test_file.rs"),
        "#![cfg(test)]\npub fn inner() { inner_cfg_test_sym(); }\n",
    )
    .map_err(|e| e.to_string())?;
    fs::write(tests_dir.join("it.rs"), "fn it() { tests_dir_sym(); }\n")
        .map_err(|e| e.to_string())?;

    let blocking = vec!["rule.a".to_string()];
    let mut reg = BTreeSet::new();
    reg.insert("rule.a".to_string());

    let check = |label: &str, wiring_doc: OVal, expect_ok: bool| -> Result<(), String> {
        let res = verify_runtime_wiring(&tmp_base, &wiring_doc, &blocking, Some(&reg));
        if res.ok != expect_ok {
            return Err(format!(
                "{label}: expected ok={expect_ok}, got ok={} violations={:?}",
                res.ok, res.violations
            ));
        }
        Ok(())
    };

    let wired = |file: &str, sym: &str, kind: Option<&str>| -> OVal {
        let mut call = vec![("file", OVal::str(file)), ("symbol", OVal::str(sym))];
        if let Some(k) = kind {
            call.push(("kind", OVal::str(k)));
        }
        OVal::obj_from(vec![
            ("schemaVersion", OVal::Int(1)),
            (
                "rules",
                OVal::obj_from(vec![(
                    "rule.a",
                    OVal::obj_from(vec![
                        ("status", OVal::str("runtime-wired")),
                        ("calls", OVal::Arr(vec![OVal::obj_from(call)])),
                    ]),
                )]),
            ),
        ])
    };

    check("positive real call", wired("crates/l2-server/src/lib.rs", "real_call_sym", None), true)?;
    check("positive turbofish call", wired("crates/l2-server/src/lib.rs", "turbofish_sym", None), true)?;
    check("positive cfg(any(test, unix)) kept", wired("crates/l2-server/src/lib.rs", "unix_or_test_sym", None), true)?;
    check("positive nested #![cfg(test)] does not exclude file", wired("crates/l2-server/src/lib.rs", "real_call_sym", None), true)?;
    check("positive const use", wired("crates/l2-server/src/lib.rs", "MAX_LIMIT_USED", Some("const")), true)?;
    check(
        "positive core-only with reason",
        OVal::obj_from(vec![
            ("schemaVersion", OVal::Int(1)),
            (
                "rules",
                OVal::obj_from(vec![(
                    "rule.a",
                    OVal::obj_from(vec![
                        ("status", OVal::str("core-only")),
                        ("reason", OVal::str("not wired yet")),
                    ]),
                )]),
            ),
        ]),
        true,
    )?;

    for (label, file, sym, kind) in [
        ("use-only single import", "crates/l2-server/src/lib.rs", "only_imported", None),
        ("use-only multiline import", "crates/l2-server/src/lib.rs", "multiline_b", None),
        ("pub use reexport only", "crates/l2-server/src/lib.rs", "reexported_only", None),
        ("long pub(in ...) use", "crates/l2-server/src/lib.rs", "long_pub_in_use", None),
        ("fn definition only", "crates/l2-server/src/lib.rs", "def_only_stub", None),
        ("field access only", "crates/l2-server/src/lib.rs", "field_only_sym", None),
        ("const declaration only", "crates/l2-server/src/lib.rs", "MAX_LIMIT_DECL_ONLY", Some("const")),
        ("line comment only", "crates/l2-server/src/lib.rs", "comment_only_sym", None),
        ("nested block comment only", "crates/l2-server/src/lib.rs", "block_comment_sym", None),
        ("string literal only", "crates/l2-server/src/lib.rs", "string_literal_sym", None),
        ("raw string literal only", "crates/l2-server/src/lib.rs", "raw_literal_sym", None),
        ("inline cfg(test) only", "crates/l2-server/src/lib.rs", "test_only_sym", None),
        ("cfg(test) fn returning [u8; 4]", "crates/l2-server/src/lib.rs", "leaked_ret_arr", None),
        ("cfg(all(test, ...)) fn", "crates/l2-server/src/lib.rs", "leaked_cfg_all", None),
        ("external #[cfg( test )] mod file", "crates/l2-server/src/external_tests.rs", "external_test_sym", None),
        ("external #[path = \"...\"] cfg(test) file", "crates/l2-server/src/custom_path_t.rs", "custom_path_sym", None),
        ("external #[path = \"...\"] after 700-byte comment", "crates/l2-server/src/far_comment_path_t.rs", "far_comment_path_sym", None),
        ("inner #![cfg(test)] file", "crates/l2-server/src/inner_test_file.rs", "inner_cfg_test_sym", None),
        ("tests/ directory file", "crates/l2-server/tests/it.rs", "tests_dir_sym", None),
    ] {
        check(label, wired(file, sym, kind), false)?;
    }

    check(
        "core-only missing reason",
        OVal::obj_from(vec![
            ("schemaVersion", OVal::Int(1)),
            (
                "rules",
                OVal::obj_from(vec![(
                    "rule.a",
                    OVal::obj_from(vec![("status", OVal::str("core-only"))]),
                )]),
            ),
        ]),
        false,
    )?;

    println!("SELFTEST OK: runtime-wiring parser and gate (6 positive, 20 negative controls)");
    Ok(())
}

pub fn check_default(repo_root: &Path) -> Result<WiringResult, String> {
    let here = repo_root.join("verification/c4/conformance");
    check_files(
        repo_root,
        &here.join("runtime-wiring.json"),
        &here.join("blocking-rules.json"),
        &repo_root.join("verification/c4/rule-registry.json"),
    )
}

pub fn check_files(
    repo_root: &Path,
    wiring_path: &Path,
    blocking_path: &Path,
    registry_path: &Path,
) -> Result<WiringResult, String> {
    let (_, wiring_doc) = read_ordered_json(wiring_path)?;
    let (_, blocking_doc) = read_ordered_json(blocking_path)?;
    if blocking_doc.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
        return Err("blocking-rules.json schemaVersion must be 1".to_string());
    }
    let Some(raw_rules) = blocking_doc.get("rules").and_then(OVal::as_arr) else {
        return Err("blocking-rules.json missing rules[]".to_string());
    };
    let mut blocking_set = BTreeSet::new();
    for r in raw_rules {
        if let Some(s) = r.as_str() {
            blocking_set.insert(s.to_string());
        }
    }
    let mut blocking_ids: Vec<String> = blocking_set.into_iter().collect();
    blocking_ids.sort_by(|a, b| cmp_js_str(a, b));

    let registry_ids = if registry_path.is_file() {
        let (_, reg) = read_ordered_json(registry_path)?;
        let mut ids = BTreeSet::new();
        if let Some(arr) = reg.get("rules").and_then(OVal::as_arr) {
            for r in arr {
                let id = r
                    .get("id")
                    .and_then(OVal::as_str)
                    .filter(|s| !s.is_empty())
                    .or_else(|| r.get("ruleId").and_then(OVal::as_str).filter(|s| !s.is_empty()));
                if let Some(id) = id {
                    ids.insert(id.to_string());
                }
            }
        }
        Some(ids)
    } else {
        None
    };

    Ok(verify_runtime_wiring(
        repo_root,
        &wiring_doc,
        &blocking_ids,
        registry_ids.as_ref(),
    ))
}

/// CLI entrypoint for `l2-c4-conformance check-runtime-wiring`.
/// Returns exit code: `0` ok, `1` violation, `2` config/io error.
pub fn cli(repo_root: &Path, args: &[String]) -> u8 {
    let here = repo_root.join("verification/c4/conformance");
    let mut mode = "check";
    let mut wiring_path = here.join("runtime-wiring.json");
    let mut blocking_path = here.join("blocking-rules.json");
    let mut registry_path = repo_root.join("verification/c4/rule-registry.json");

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--check" => mode = "check",
            "--selftest" => mode = "selftest",
            "--summary" => mode = "summary",
            "--wiring" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("ERROR: --wiring needs a path");
                    return 2;
                };
                wiring_path = PathBuf::from(val);
                i += 1;
            }
            "--blocking" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("ERROR: --blocking needs a path");
                    return 2;
                };
                blocking_path = PathBuf::from(val);
                i += 1;
            }
            "--registry" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("ERROR: --registry needs a path");
                    return 2;
                };
                registry_path = PathBuf::from(val);
                i += 1;
            }
            "--help" | "-h" => {
                println!(
                    "Usage: l2-c4-conformance check-runtime-wiring [--check|--selftest|--summary] [--wiring <file>] [--blocking <file>] [--registry <file>]"
                );
                return 0;
            }
            other => {
                eprintln!("ERROR: unknown argument: {other}");
                return 2;
            }
        }
        i += 1;
    }

    if mode == "selftest" {
        return match run_selftest() {
            Ok(()) => 0,
            Err(err) => {
                eprintln!("SELFTEST FAIL: {err}");
                1
            }
        };
    }

    let res = match check_files(repo_root, &wiring_path, &blocking_path, &registry_path) {
        Ok(r) => r,
        Err(err) => {
            eprintln!("ERROR: {err}");
            return 2;
        }
    };

    if mode == "summary" {
        println!("{}", crate::json_util::format_js_json_compact(&res.to_oval()));
        return if res.ok { 0 } else { 1 };
    }

    if !res.ok {
        eprintln!("RUNTIME WIRING: FAIL ({} violation(s))", res.violations.len());
        for v in &res.violations {
            eprintln!("  - {v}");
        }
        return 1;
    }

    let c = &res.counts;
    println!(
        "RUNTIME WIRING: PASS ({} blocking rule(s): runtime-wired={}, core-only={}, data-only={})",
        c.total, c.runtime_wired, c.core_only, c.data_only
    );
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_comments_and_strings_handles_escaped_quotes_and_utf8_chars() {
        let src = concat!(
            "fn demo<'a>(x: &'a str, y: &'a str) {\n",
            "    let arr = ['\\\'', '\"'];\n",
            "    let bq = b'\\\'';\n",
            "    let bs = '\\\\';\n",
            "    let uni = ['\\u{10FFFF}', '\\u{10_FFFF}'];\n",
            "    let chars = ['в', 'À', '’', '“', '😀'];\n",
            "    let hidden = \"secret_call();\";\n",
            "    let _ = (x, y, arr, bq, bs, uni, chars, hidden);\n",
            "    real_call();\n",
            "}\n",
        );
        let cleaned = strip_comments_and_strings(src);
        assert!(has_call_site(&cleaned, "real_call"), "escaped quote must not swallow later code: {cleaned}");
        assert!(!has_call_site(&cleaned, "secret_call"), "string literal must still be stripped: {cleaned}");
        assert!(cleaned.contains("let _ = (x, y,"), "lifetimes must not be stripped across args: {cleaned}");
        assert!(!cleaned.contains('в') && !cleaned.contains('À') && !cleaned.contains('’') && !cleaned.contains('“') && !cleaned.contains('😀'), "UTF-8 char literals must be stripped: {cleaned}");
        assert!(!cleaned.contains('\\'), "escaped single quote backslash must be stripped: {cleaned}");
        assert!(cleaned.contains("let arr = [    ,    ];"), "arr literals must be blanked cleanly: {cleaned}");
        assert!(!cleaned.contains('"'), "quote char literal and string must be stripped: {cleaned}");
        assert!(!cleaned.contains("10FFFF") && !cleaned.contains("10_FFFF"), "unicode escapes must be stripped: {cleaned}");
    }

    #[test]
    fn cfg_test_parsers_handle_utf8_straddling_byte_200() {
        // Place multi-byte UTF-8 character literal AND non-ASCII ident straddling byte offset +200 after #[cfg(test)].
        let prefix = " fn t() { let ";
        let eq_quote = " = '";
        let pad_char = "a".repeat(199usize - prefix.len() - eq_quote.len());
        let src_char = format!("#[cfg(test)]{prefix}{pad_char}{eq_quote}в'; hidden_test_call(); }} fn live() {{ real_call(); }}");
        let after_attr = "#[cfg(test)]".len();
        assert!(!src_char.is_char_boundary(after_attr + 200), "test setup must straddle byte +200");
        let stripped_char = strip_cfg_test(&src_char);
        assert!(has_call_site(&stripped_char, "real_call"));
        assert!(!has_call_site(&stripped_char, "hidden_test_call"));
        assert!(find_cfg_test_mod_decls(&src_char).is_empty());

        let pad_ident = "a".repeat(199usize - prefix.len());
        let src_ident = format!("#[cfg(test)]{prefix}{pad_ident}в = 1; hidden_test_call(); }} fn live() {{ real_call(); }}");
        assert!(!src_ident.is_char_boundary(after_attr + 200), "ident test setup must straddle byte +200");
        let stripped_ident = strip_cfg_test(&src_ident);
        assert!(has_call_site(&stripped_ident, "real_call"));
        assert!(!has_call_site(&stripped_ident, "hidden_test_call"));
        assert!(find_cfg_test_mod_decls(&src_ident).is_empty());

        // Also ensure valid UTF-8 char literal files don't panic through extract_executable_code.
        let src_real_shape = format!(
            "#[cfg(test)]{prefix}{pad_char}{eq_quote}в'; hidden_test_call(); }}\nfn live() {{ real_call(); }}\n"
        );
        let exec = extract_executable_code(&src_real_shape);
        assert!(has_call_site(&exec, "real_call"));
        assert!(!has_call_site(&exec, "hidden_test_call"));
    }

    #[test]
    fn cfg_test_parsers_handle_long_pub_in_external_mod_decl() {
        let long_path = (0..30).map(|i| format!("seg_{i}")).collect::<Vec<_>>().join("::");
        let src = format!("#[cfg(test)] pub(in crate::{long_path}) mod ext_tests; fn live() {{ real_call(); }}");
        let decls = find_cfg_test_mod_decls(&src);
        assert_eq!(decls.len(), 1);
        assert_eq!(decls[0].name, "ext_tests");
        let stripped = strip_cfg_test(&src);
        assert!(has_call_site(&stripped, "real_call"));
        assert!(!stripped.contains("ext_tests"));
    }

    #[test]
    fn cfg_test_parsers_do_not_panic_on_truncated_cfg_attrs() {
        for sample in [
            "#[cfg(",
            "#![cfg(",
            "#[cfg()",
            "#![cfg()",
            "#[cfg(test",
            "#![cfg(test",
            "#[cfg(в",
            "#![cfg(в",
            "#[cfg(all(test)",
            "#![cfg(all(test)",
        ] {
            let _ = has_inner_cfg_test(sample);
            let _ = strip_cfg_test(sample);
            let _ = find_cfg_test_mod_decls(sample);
            let _ = extract_executable_code(sample);
        }
        assert!(has_inner_cfg_test("#![cfg(test"));
        assert!(!has_inner_cfg_test("#![cfg(в"));
        assert!(!has_inner_cfg_test("#![cfg("));
        assert!(has_inner_cfg_test("#![cfg(test)]"));
    }
}
