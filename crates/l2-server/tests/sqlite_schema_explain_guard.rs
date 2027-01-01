#![forbid(unsafe_code)]
//! Authoritative live-`WorldStore` SQLite `EXPLAIN` schema guard for GitHub Actions CI.
//!
//! Opens a fresh temporary SQLite database via `WorldStore::open` with the migrations
//! for the selected features. Runs read-only `EXPLAIN` across non-template SQL literals
//! in `crates/*/src/**/*.rs`, excluding test-only code and disabled persistence modules.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use l2_base_c4_verifier::ci_guard::{find_non_prod_line_ranges, is_test_file_path, lex_rust_source};
use l2_server::persistence::WorldStore;
use rusqlite::{Connection, OpenFlags};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDbGuard(PathBuf);

impl Drop for TempDbGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn collect_rs_files(base: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).expect("read_dir crates/*/src");
    let mut paths: Vec<PathBuf> = entries.map(|e| e.expect("dir entry").path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_rs_files(base, &path, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
            let rel = path.strip_prefix(base).expect("strip_prefix").to_path_buf();
            out.push(rel);
        }
    }
}

// Scanning files directly bypasses Rust's cfg on out-of-line modules. Follow
// the declarations, since even bot_clans has shared code in the base build.
fn disabled_persistence_modules(repo_root: &Path) -> Vec<PathBuf> {
    let mut disabled = Vec::new();
    if cfg!(feature = "bots") {
        return disabled;
    }
    for parent in ["persistence", "persistence/bot_clans"] {
        let dir = Path::new("crates/l2-server/src").join(parent);
        let source = fs::read_to_string(repo_root.join(dir.with_extension("rs")))
            .expect("read persistence module declarations");
        let mut bot_only = false;
        for line in source.lines().map(str::trim).filter(|s| !s.is_empty()) {
            if bot_only {
                let decl = line.strip_prefix("pub(crate) ").unwrap_or(line);
                if let Some(name) = decl.strip_prefix("mod ").and_then(|s| s.strip_suffix(';')) {
                    disabled.push(dir.join(name));
                }
            }
            bot_only = line.starts_with("#[cfg(")
                && line.split_whitespace().collect::<String>() == r#"#[cfg(feature="bots")]"#;
        }
    }
    disabled
}

fn in_disabled_module(file: &Path, disabled: &[PathBuf]) -> bool {
    let module = file.with_extension("");
    disabled.iter().any(|root| module.starts_with(root))
}

#[test]
fn schema_guard_follows_bot_module_boundaries() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let disabled = disabled_persistence_modules(&root);
    let dir = Path::new("crates/l2-server/src/persistence");
    let skipped = |file: &str| in_disabled_module(&dir.join(file), &disabled);
    for file in [
        "bot_market.rs",
        "bot_market/journal.rs",
        "bot_clans/tasks/detail.rs",
    ] {
        assert_eq!(skipped(file), !cfg!(feature = "bots"), "{file}");
    }
    for file in [
        "bot_storage.rs",
        "bot_clans.rs",
        "bot_clans/dues.rs",
        "bot_market_extra.rs",
    ] {
        assert!(!skipped(file), "{file}");
    }
}

fn starts_with_keyword(s: &str, kw: &str) -> bool {
    let sb = s.as_bytes();
    let kb = kw.as_bytes();
    if sb.len() < kb.len() || !sb[..kb.len()].eq_ignore_ascii_case(kb) {
        return false;
    }
    sb.get(kb.len())
        .is_none_or(|b| b.is_ascii_whitespace() || *b == b'(')
}

fn contains_keyword_ci(s: &str, kw: &str) -> bool {
    let sb = s.as_bytes();
    let kb = kw.as_bytes();
    if kb.is_empty() || kb.len() > sb.len() {
        return false;
    }
    for idx in 0..=(sb.len() - kb.len()) {
        if sb[idx..idx + kb.len()].eq_ignore_ascii_case(kb) {
            let before_ok =
                idx == 0 || (!sb[idx - 1].is_ascii_alphanumeric() && sb[idx - 1] != b'_');
            let end = idx + kb.len();
            let after_ok =
                end == sb.len() || (!sb[end].is_ascii_alphanumeric() && sb[end] != b'_');
            if before_ok && after_ok {
                return true;
            }
        }
    }
    false
}

/// Only treat `{...}` outside SQL single-quoted string literals `'...'` as Rust `format!`
/// placeholders, so literal JSON `'{}'` inside static SQL queries is still EXPLAIN-checked.
fn has_unquoted_format_braces(sql: &str) -> bool {
    let mut in_sq = false;
    let mut saw_open = false;
    for ch in sql.chars() {
        if ch == '\'' {
            in_sq = !in_sq;
        } else if !in_sq {
            if ch == '{' {
                saw_open = true;
            } else if ch == '}' && saw_open {
                return true;
            }
        }
    }
    false
}

/// Single-pass `O(N)` mapper from each string literal's `start_byte` (emitted in ascending
/// byte order by `lex_rust_source`) to its enclosing function/method `{ ... }` block ID so
/// `sqlite_master` table-existence guards remain strictly function-scoped without `O(N * S)` rescans.
fn compute_enclosing_fn_block_ids(
    scrubbed: &str,
    strings: &[l2_base_c4_verifier::ci_guard::ExtractedRustString],
) -> Vec<usize> {
    let bytes = scrubbed.as_bytes();
    let len = bytes.len();
    let mut out = Vec::with_capacity(strings.len());
    let mut idx = 0usize;
    let mut depth = 0usize;
    let mut depth1_open = 0usize;
    let mut depth2_open = 0usize;

    for lit in strings {
        let target = lit.start_byte.min(len);
        while idx < target {
            let b = bytes[idx];
            if b == b'{' {
                depth += 1;
                if depth == 1 {
                    depth1_open = idx + 1;
                } else if depth == 2 {
                    depth2_open = idx + 1;
                }
            } else if b == b'}' {
                if depth == 2 {
                    depth2_open = 0;
                } else if depth == 1 {
                    depth1_open = 0;
                }
                depth = depth.saturating_sub(1);
            }
            idx += 1;
        }
        out.push(if depth2_open > 0 {
            depth2_open
        } else {
            depth1_open
        });
    }
    out
}

/// Mirrors `looksLikeSqlStatement` clause-anchored matching so UI prose like
/// `"Select a Rift Post..."` or `"Update your title..."` never triggers false positives.
fn looks_like_explorable_sql_dml(sql: &str) -> bool {
    let s = sql.trim();
    if starts_with_keyword(s, "SELECT") {
        if contains_keyword_ci(s, "FROM") {
            return true;
        }
        let rest = s["SELECT".len()..].trim_start();
        return starts_with_keyword(rest, "EXISTS") || starts_with_keyword(rest, "COALESCE");
    }
    if starts_with_keyword(s, "INSERT") {
        return contains_keyword_ci(s, "INTO");
    }
    if starts_with_keyword(s, "REPLACE") {
        let rest = s["REPLACE".len()..].trim_start();
        return starts_with_keyword(rest, "INTO");
    }
    if starts_with_keyword(s, "DELETE") {
        let rest = s["DELETE".len()..].trim_start();
        return starts_with_keyword(rest, "FROM");
    }
    if starts_with_keyword(s, "UPDATE") {
        let rest = s["UPDATE".len()..].trim_start();
        let mut chars = rest.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        if !first.is_ascii_alphabetic() && first != '_' {
            return false;
        }
        let ident_len = first.len_utf8()
            + chars
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .map(char::len_utf8)
                .sum::<usize>();
        let after_ident = rest[ident_len..].trim_start();
        return starts_with_keyword(after_ident, "SET");
    }
    if starts_with_keyword(s, "WITH") {
        return contains_keyword_ci(s, "AS") && s.contains('(');
    }
    false
}

fn extract_sqlite_master_guarded_tables(sql: &str, out: &mut BTreeSet<String>) {
    if !contains_keyword_ci(sql, "sqlite_master") {
        return;
    }
    let lower = sql.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find("name") {
        let abs_start = search_from + rel;
        let pos = abs_start + 4;
        let before_ok = abs_start == 0
            || (!lower.as_bytes()[abs_start - 1].is_ascii_alphanumeric()
                && lower.as_bytes()[abs_start - 1] != b'_');
        if before_ok {
            let rest = sql[pos..].trim_start();
            if let Some(after_eq) = rest.strip_prefix('=') {
                let after_eq = after_eq.trim_start();
                if let Some(after_quote) = after_eq.strip_prefix('\'') {
                    if let Some(end_q) = after_quote.find('\'') {
                        let candidate = &after_quote[..end_q];
                        if !candidate.is_empty()
                            && candidate
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        {
                            out.insert(candidate.to_string());
                        }
                    }
                }
            }
        }
        search_from = pos;
    }
}

#[test]
fn all_production_sqlite_queries_pass_explain_against_live_world_store_schema() {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_dir = std::env::temp_dir().join(format!(
        "l2-sql-explain-guard-{}-{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).expect("create temp dir");
    let _guard = TempDbGuard(tmp_dir.clone());
    let db_path = tmp_dir.join("schema_probe.sqlite");

    let (store, _) = WorldStore::open(&db_path).expect("WorldStore::open must initialize schema");
    drop(store);

    let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open initialized SQLite DB read-only");

    // 1. Paired positive + negative controls on the exact same read-only connection & classifiers:
    conn.prepare("EXPLAIN SELECT id, username, locX, locY, locZ FROM characters WHERE id = ?1")
        .expect("positive control: valid characters columns must pass EXPLAIN");
    conn.prepare(
        "EXPLAIN SELECT accountName, selfId, amount FROM account_warehouse_items WHERE accountName = ?1",
    )
    .expect("positive control: camelCase account_warehouse_items columns must pass EXPLAIN");
    assert!(
        conn.prepare("EXPLAIN SELECT account_name FROM account_warehouse_items")
            .is_err(),
        "negative control: snake_case typo `account_name` must fail EXPLAIN"
    );
    assert!(
        conn.prepare("EXPLAIN SELECT id FROM non_existent_c4_table_probe")
            .is_err(),
        "negative control: unknown table must fail EXPLAIN"
    );
    assert!(
        looks_like_explorable_sql_dml("SELECT id FROM characters WHERE id = ?1"),
        "positive control: SELECT ... FROM must classify as SQL"
    );
    assert!(
        !has_unquoted_format_braces("INSERT INTO characters (statsJson) VALUES ('{}')"),
        "positive control: literal JSON '{{}}' inside SQL string literal is not a format! placeholder"
    );
    assert!(
        has_unquoted_format_braces("SELECT id FROM characters WHERE id IN ({placeholders})"),
        "negative control: unquoted Rust format! placeholder must be detected"
    );
    assert!(
        !looks_like_explorable_sql_dml("Select a Rift Post to enter the Dimensional Rift."),
        "negative control: UI prose starting with 'Select' must not classify as SQL"
    );
    assert!(
        !looks_like_explorable_sql_dml("├── l2-c4-protocol v0.1.0"),
        "UTF-8 multi-byte prefix must never panic on non-ASCII char boundaries"
    );
    let mut guard_probe = BTreeSet::new();
    extract_sqlite_master_guarded_tables(
        "SELECT 1 FROM sqlite_master WHERE username = 'must_not_match' AND name = 'legacy_tbl'",
        &mut guard_probe,
    );
    assert_eq!(
        guard_probe,
        BTreeSet::from(["legacy_tbl".to_string()]),
        "word boundary check must reject `username = ...` while accepting `name = ...`"
    );
    let iso_lex = lex_rust_source(
        "fn fn_a() { let _ = \"SELECT name FROM sqlite_master WHERE name = 'old_t'\"; }\nfn fn_b() { let _ = \"SELECT * FROM old_t\"; }\n",
    );
    let iso_ids = compute_enclosing_fn_block_ids(&iso_lex.scrubbed, &iso_lex.strings);
    assert_eq!(iso_ids.len(), 2);
    assert_ne!(
        iso_ids[0], iso_ids[1],
        "sqlite_master guard in fn_a must never share block ID with fn_b"
    );

    // 2. Scan all production `.rs` files across `crates/*/src/`.
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");
    let crates_dir = repo_root.join("crates");

    let mut rel_files = Vec::new();
    let mut crate_entries: Vec<PathBuf> = fs::read_dir(&crates_dir)
        .expect("read crates/")
        .map(|e| e.expect("crate entry").path())
        .filter(|p| p.is_dir())
        .collect();
    crate_entries.sort();
    for crate_dir in crate_entries {
        let src_dir = crate_dir.join("src");
        if src_dir.is_dir() {
            collect_rs_files(repo_root, &src_dir, &mut rel_files);
        }
    }

    let mut explained_count = 0usize;
    let mut guarded_legacy_skipped = 0usize;
    let mut errors = Vec::new();

    let disabled = disabled_persistence_modules(repo_root);
    for rel in &rel_files {
        if in_disabled_module(rel, &disabled) {
            continue;
        }
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if is_test_file_path(&rel_str) || rel_str == "crates/l2-base-c4-verifier/src/selftest.rs" {
            continue;
        }
        let full = repo_root.join(rel);
        let source = fs::read_to_string(&full).expect("read .rs source");
        let lexed = lex_rust_source(&source);
        let non_prod_ranges = find_non_prod_line_ranges(&lexed.scrubbed);
        let fn_block_ids = compute_enclosing_fn_block_ids(&lexed.scrubbed, &lexed.strings);

        let mut guarded_by_fn: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
        for (lit, &fn_id) in lexed.strings.iter().zip(fn_block_ids.iter()) {
            if non_prod_ranges
                .iter()
                .any(|&(s, e)| lit.line >= s && lit.line <= e)
            {
                continue;
            }
            extract_sqlite_master_guarded_tables(
                &lit.value,
                guarded_by_fn.entry(fn_id).or_default(),
            );
        }

        for (lit, &fn_id) in lexed.strings.iter().zip(fn_block_ids.iter()) {
            if non_prod_ranges
                .iter()
                .any(|&(s, e)| lit.line >= s && lit.line <= e)
            {
                continue;
            }
            if has_unquoted_format_braces(&lit.value) || !looks_like_explorable_sql_dml(&lit.value) {
                continue;
            }
            let fn_guarded = guarded_by_fn.get(&fn_id);

            for raw_stmt in lit.value.split(';') {
                let stmt = raw_stmt.trim();
                if stmt.is_empty()
                    || starts_with_keyword(stmt, "PRAGMA")
                    || starts_with_keyword(stmt, "CREATE")
                    || starts_with_keyword(stmt, "ALTER")
                    || starts_with_keyword(stmt, "DROP")
                    || starts_with_keyword(stmt, "BEGIN")
                    || starts_with_keyword(stmt, "COMMIT")
                    || starts_with_keyword(stmt, "ROLLBACK")
                    || !looks_like_explorable_sql_dml(stmt)
                {
                    continue;
                }

                match conn.prepare(&format!("EXPLAIN {stmt}")) {
                    Ok(_) => {
                        explained_count += 1;
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        let is_guarded_legacy = msg
                            .split("no such table:")
                            .nth(1)
                            .map(|t| {
                                t.trim()
                                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                                    .next()
                                    .unwrap_or("")
                            })
                            .is_some_and(|tbl| {
                                fn_guarded.is_some_and(|set| set.contains(tbl))
                            });
                        if is_guarded_legacy {
                            guarded_legacy_skipped += 1;
                        } else {
                            let compact_sql: String = stmt
                                .split_whitespace()
                                .collect::<Vec<_>>()
                                .join(" ")
                                .chars()
                                .take(160)
                                .collect();
                            errors.push(format!("{rel_str}:{} -> {msg} | SQL: {compact_sql}", lit.line));
                        }
                    }
                }
            }
        }
    }

    assert!(
        errors.is_empty(),
        "SQLite EXPLAIN schema guard failed on {} production query literal(s):\n  {}",
        errors.len(),
        errors.join("\n  ")
    );
    assert!(
        explained_count >= 300,
        "non-vacuity check: expected >= 300 production SQL queries EXPLAINed, got {explained_count}"
    );
    assert!(
        guarded_legacy_skipped <= 10,
        "expected at most 10 function-scoped sqlite_master-guarded legacy queries, got {guarded_legacy_skipped}"
    );
}
