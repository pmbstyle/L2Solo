//! Compiler-exact `syn` AST static reachability scanner for Layer-1 core crates.
//!
//! Replaces the previous line/regex-based lexer scanner with `syn::parse_file` +
//! `syn::visit::Visit` while preserving strict Layer-1 isolation:
//! - Strips `#[test]`, `#[cfg(test)]`, `#[cfg(kani)]` (with full `not`/`all`/`any` boolean algebra).
//! - For Layer-1 `l2-server` files, also strips `#[cfg(feature = "bots")]` and
//!   `#[cfg_attr(not(feature = "bots"), allow(dead_code))]` while keeping
//!   `#[cfg(not(feature = "bots"))]`.
//! - Tracks inline `mod` nesting, intra-crate submodule qualification (preventing leaf collisions),
//!   explicit & glob `pub use` re-exports, lexical `use` imports/aliases, qualified `Type::assoc()`
//!   calls, and method calls on referenced types.
//! - Rejects bare non-call references to free functions (`let _ = fn_name;`, `let _ = (a, b);`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, ImplItem, Item, Meta, Pat, Token, Type, UseTree, Visibility};

/// One Layer-1 core symbol (`pub fn`, `pub const`/`pub static`, or `Type::method`)
/// without a transitive non-test reference in Layer-1 `crates/l2-server/src/`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnwiredRuleFn {
    pub crate_name: String,
    pub name: String,
    pub file: String,
    pub line: usize,
    pub called_internally: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub referenced_by: Vec<String>,
}

/// Secondary-guard disclaimer attached to every static wiring report.
pub const STATIC_WIRING_NOTE: &str =
    "Static call-graph wiring is a secondary guard only; it never substitutes for live end-to-end C4 verification.";

/// Result of scanning `crates/l2-c4-rules-core/src/` AND all oracle-referenced
/// `crates/l2-*-core/src/` domain symbols for transitive runtime wiring in Layer-1 `l2-server`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnwiredRulesScanResult {
    pub ok: bool,
    pub total_pub_fns: usize,
    pub wired_count: usize,
    #[serde(default)]
    pub oracle_refs_checked: usize,
    #[serde(default)]
    pub oracle_refs_wired: usize,
    pub unwired: Vec<UnwiredRuleFn>,
    #[serde(default)]
    pub verification_note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------
// Path & module helpers
// ---------------------------------------------------------------------------

fn file_mod_path(src_dir: &Path, path: &Path) -> String {
    let Ok(rel) = path.strip_prefix(src_dir) else {
        return String::new();
    };
    let mut parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let Some(last) = parts.pop() else {
        return String::new();
    };
    let stem = last.strip_suffix(".rs").unwrap_or(&last);
    if !matches!(stem, "lib" | "main" | "mod") {
        parts.push(stem.to_string());
    }
    parts.join("::")
}

fn join_mod_path(base: &str, seg: &str) -> String {
    if base.is_empty() {
        seg.to_string()
    } else if seg.is_empty() {
        base.to_string()
    } else {
        format!("{base}::{seg}")
    }
}

fn split_mod_and_leaf(qual: &str) -> (&str, &str) {
    match qual.rsplit_once("::") {
        Some((m, leaf)) => (m, leaf),
        None => ("", qual),
    }
}

fn fn_node_key(fn_name: &str, impl_ty: Option<&str>) -> String {
    match impl_ty {
        Some(ty) => format!("{ty}::{fn_name}"),
        None => fn_name.to_string(),
    }
}

fn is_type_like_ident(ident: &str) -> bool {
    ident
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_uppercase())
}

fn is_mod_like_ident(ident: &str) -> bool {
    !ident.is_empty()
        && ident != "self"
        && ident != "*"
        && ident.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && !ident.chars().any(|c| c.is_ascii_uppercase())
}

fn collect_rs_files(
    dir: &Path,
    skip_test_files: bool,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("Directory not found: {}", dir.display()));
    }
    let entries =
        fs::read_dir(dir).map_err(|e| format!("Failed reading {}: {e}", dir.display()))?;
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed reading dir entry in {}: {e}", dir.display()))?;
        paths.push(entry.path());
    }
    paths.sort();
    for path in paths {
        if path.is_dir() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if skip_test_files && (name == "tests" || name == "bots") {
                continue;
            }
            collect_rs_files(&path, skip_test_files, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if skip_test_files
                && (name.ends_with("_tests.rs") || name.ends_with("_test.rs") || name == "tests.rs")
            {
                continue;
            }
            out.push(path);
        }
    }
    Ok(())
}

/// Discovers Layer-1 workspace crates under `<repo_root>/crates/*`, excluding
/// `l2-server`, `l2-c4-conformance`, `l2-base-c4-verifier`, and all 13 `BOT_CRATES`.
fn discover_layer1_core_crates(repo_root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let crates_dir = repo_root.join("crates");
    let entries = fs::read_dir(&crates_dir)
        .map_err(|e| format!("Failed reading {}: {e}", crates_dir.display()))?;
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry
            .map_err(|e| format!("Failed reading dir entry in {}: {e}", crates_dir.display()))?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(dir_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if matches!(
            dir_name,
            "l2-server" | "l2-c4-conformance" | "l2-base-c4-verifier"
        ) || crate::checker::BOT_CRATES.contains(&dir_name)
        {
            continue;
        }
        let src_dir = path.join("src");
        if src_dir.is_dir() {
            out.push((dir_name.replace('-', "_"), src_dir));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(needle) {
        let pos = start + rel;
        let end = pos + needle.len();
        let before_ok = pos == 0
            || haystack.as_bytes()[pos - 1]
                .is_ascii()
                .then(|| haystack.as_bytes()[pos - 1])
                .is_none_or(|b| !b.is_ascii_alphanumeric() && b != b'_');
        let after_ok = haystack
            .as_bytes()
            .get(end)
            .is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_');
        if before_ok && after_ok {
            return true;
        }
        start = pos + needle.len().max(1);
    }
    false
}

fn find_impl_start_line(raw: &str, ty_name: &str, after_line: usize) -> usize {
    for (idx, line) in raw.lines().enumerate() {
        let line_no = idx + 1;
        if line_no <= after_line {
            continue;
        }
        let code = line.split("//").next().unwrap_or("");
        let trimmed = code.trim_start();
        if !trimmed.starts_with("impl")
            || trimmed
                .as_bytes()
                .get(4)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        {
            continue;
        }
        let search = match code.split_once(" for ") {
            Some((_, rhs)) => rhs,
            None => trimmed,
        };
        if contains_word(search, ty_name) {
            return line_no;
        }
    }
    after_line
}

fn find_decl_line(raw: &str, keyword: &str, name: &str, after_line: usize) -> usize {
    let needle_space = format!("{keyword} {name}");
    let mut fallback = None;
    for (idx, line) in raw.lines().enumerate() {
        let line_no = idx + 1;
        if line_no <= after_line {
            continue;
        }
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        if let Some(pos) = line.find(&needle_space) {
            let end = pos + needle_space.len();
            let after_ok = line.as_bytes().get(end).is_none_or(|b| {
                !b.is_ascii_alphanumeric() && *b != b'_'
            });
            if after_ok {
                if line[..pos].contains("pub") {
                    return line_no;
                }
                if fallback.is_none() {
                    fallback = Some(line_no);
                }
            }
        }
    }
    fallback.unwrap_or(1)
}

// ---------------------------------------------------------------------------
// Attribute / `#[cfg(...)]` boolean evaluator
// ---------------------------------------------------------------------------

fn is_feature_bots(meta: &Meta) -> bool {
    if let Meta::NameValue(nv) = meta
        && nv.path.is_ident("feature")
        && let Expr::Lit(el) = &nv.value
        && let syn::Lit::Str(s) = &el.lit
    {
        return s.value() == "bots";
    }
    false
}

fn eval_cfg_meta(meta: &Meta, strip_bots: bool) -> bool {
    match meta {
        Meta::Path(path) => {
            if path.is_ident("test") || path.is_ident("kani") {
                false
            } else {
                true
            }
        }
        Meta::NameValue(_) => {
            if strip_bots && is_feature_bots(meta) {
                false
            } else {
                true
            }
        }
        Meta::List(list) => {
            if list.path.is_ident("not") {
                if let Ok(inner) = list.parse_args::<Meta>() {
                    !eval_cfg_meta(&inner, strip_bots)
                } else {
                    true
                }
            } else if list.path.is_ident("all") {
                if let Ok(items) =
                    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                {
                    items.iter().all(|m| eval_cfg_meta(m, strip_bots))
                } else {
                    true
                }
            } else if list.path.is_ident("any") {
                if let Ok(items) =
                    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                {
                    items.iter().any(|m| eval_cfg_meta(m, strip_bots))
                } else {
                    true
                }
            } else {
                true
            }
        }
    }
}

fn is_meta_not_bots(meta: &Meta) -> bool {
    if let Meta::List(list) = meta
        && list.path.is_ident("not")
        && let Ok(inner) = list.parse_args::<Meta>()
    {
        return is_feature_bots(&inner);
    }
    false
}

fn is_meta_allow_dead_code(meta: &Meta) -> bool {
    if let Meta::List(list) = meta
        && list.path.is_ident("allow")
        && let Ok(items) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
    {
        return items.iter().any(|m| match m {
            Meta::Path(p) => p.is_ident("dead_code"),
            _ => false,
        });
    }
    false
}

fn is_cfg_attr_bots_dead_code(attr: &Attribute) -> bool {
    if !attr.path().is_ident("cfg_attr") {
        return false;
    }
    let Ok(list) = attr.meta.require_list() else {
        return false;
    };
    let Ok(items) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated) else {
        return false;
    };
    let mut it = items.iter();
    let Some(cond) = it.next() else {
        return false;
    };
    is_meta_not_bots(cond) && it.any(is_meta_allow_dead_code)
}

fn attrs_keep(attrs: &[Attribute], strip_bots: bool) -> bool {
    for attr in attrs {
        if attr.path().is_ident("test") {
            return false;
        }
        if attr.path().is_ident("cfg") {
            if let Ok(meta) = attr.parse_args::<Meta>()
                && !eval_cfg_meta(&meta, strip_bots)
            {
                return false;
            }
        }
        if strip_bots && is_cfg_attr_bots_dead_code(attr) {
            return false;
        }
    }
    true
}

// ---------------------------------------------------------------------------
// `use` tree extraction
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct UseBinding {
    /// `None` means current crate; `Some(crate_ident)` means an external workspace crate.
    crate_ident: String,
    /// Crate-relative module/item path.
    orig_path: String,
    /// Local identifier bound in scope.
    local: String,
    is_mod_alias: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct GlobImport {
    crate_ident: String,
    mod_path: String,
}

fn resolve_use_segments(
    segs: &[String],
    current_crate: &str,
    current_mod: &str,
    known_crates: &HashSet<String>,
) -> Option<(String, String)> {
    let first = segs.first()?;
    if first == "std" || first == "core" || first == "alloc" {
        return None;
    }
    if first == "crate" {
        return Some((current_crate.to_string(), segs[1..].join("::")));
    }
    if first == "self" {
        return Some((
            current_crate.to_string(),
            join_mod_path(current_mod, &segs[1..].join("::")),
        ));
    }
    if first == "super" {
        let mut base: Vec<&str> = if current_mod.is_empty() {
            Vec::new()
        } else {
            current_mod.split("::").collect()
        };
        let mut idx = 0usize;
        while segs.get(idx).is_some_and(|s| s == "super") {
            base.pop();
            idx += 1;
        }
        let prefix = base.join("::");
        return Some((
            current_crate.to_string(),
            join_mod_path(&prefix, &segs[idx..].join("::")),
        ));
    }
    if known_crates.contains(first) {
        return Some((first.clone(), segs[1..].join("::")));
    }
    // Relative intra-crate module path (e.g., `use sub::item;`).
    Some((
        current_crate.to_string(),
        join_mod_path(current_mod, &segs.join("::")),
    ))
}

fn flatten_use_tree(
    prefix: &mut Vec<String>,
    tree: &UseTree,
    current_crate: &str,
    current_mod: &str,
    known_crates: &HashSet<String>,
    bindings: &mut Vec<UseBinding>,
    globs: &mut Vec<GlobImport>,
) {
    match tree {
        UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            flatten_use_tree(
                prefix,
                &p.tree,
                current_crate,
                current_mod,
                known_crates,
                bindings,
                globs,
            );
            prefix.pop();
        }
        UseTree::Name(n) => {
            let name = n.ident.to_string();
            if name == "self" {
                if let Some((c, orig)) =
                    resolve_use_segments(prefix, current_crate, current_mod, known_crates)
                {
                    let leaf = split_mod_and_leaf(&orig).1.to_string();
                    if !leaf.is_empty() && is_mod_like_ident(&leaf) {
                        bindings.push(UseBinding {
                            crate_ident: c,
                            orig_path: orig,
                            local: leaf,
                            is_mod_alias: true,
                        });
                    }
                }
            } else {
                prefix.push(name.clone());
                if let Some((c, orig)) =
                    resolve_use_segments(prefix, current_crate, current_mod, known_crates)
                {
                    bindings.push(UseBinding {
                        crate_ident: c,
                        orig_path: orig,
                        local: name.clone(),
                        is_mod_alias: is_mod_like_ident(&name),
                    });
                }
                prefix.pop();
            }
        }
        UseTree::Rename(r) => {
            let orig_name = r.ident.to_string();
            let alias = r.rename.to_string();
            if alias == "_" {
                return;
            }
            if orig_name == "self" {
                if let Some((c, orig)) =
                    resolve_use_segments(prefix, current_crate, current_mod, known_crates)
                {
                    if !orig.is_empty() {
                        bindings.push(UseBinding {
                            crate_ident: c,
                            orig_path: orig,
                            local: alias,
                            is_mod_alias: true,
                        });
                    }
                }
            } else {
                prefix.push(orig_name.clone());
                if let Some((c, orig)) =
                    resolve_use_segments(prefix, current_crate, current_mod, known_crates)
                {
                    bindings.push(UseBinding {
                        crate_ident: c,
                        orig_path: orig,
                        local: alias,
                        is_mod_alias: is_mod_like_ident(&orig_name),
                    });
                }
                prefix.pop();
            }
        }
        UseTree::Glob(_) => {
            if let Some((c, mod_path)) =
                resolve_use_segments(prefix, current_crate, current_mod, known_crates)
            {
                globs.push(GlobImport {
                    crate_ident: c,
                    mod_path,
                });
            }
        }
        UseTree::Group(g) => {
            for item in &g.items {
                flatten_use_tree(
                    prefix,
                    item,
                    current_crate,
                    current_mod,
                    known_crates,
                    bindings,
                    globs,
                );
            }
        }
    }
}

fn collect_use_item(
    u: &syn::ItemUse,
    current_crate: &str,
    current_mod: &str,
    known_crates: &HashSet<String>,
    bindings: &mut Vec<UseBinding>,
    globs: &mut Vec<GlobImport>,
) {
    let mut prefix = Vec::new();
    if u.leading_colon.is_some() {
        // Leading `::crate_name::...` is still resolved by first segment.
    }
    flatten_use_tree(
        &mut prefix,
        &u.tree,
        current_crate,
        current_mod,
        known_crates,
        bindings,
        globs,
    );
}

// ---------------------------------------------------------------------------
// AST Reference Collector
// ---------------------------------------------------------------------------

#[derive(Default)]
struct AstRefs {
    /// Direct calls resolved to `(crate_ident, qual_path)` (free fns or `Type::assoc_fn`).
    called_fns: HashSet<(String, String)>,
    /// Qualified associated calls `(crate_ident, type_path, method_name)`.
    assoc_calls: HashSet<(String, String, String)>,
    /// Non-call identifier/const/static/type references `(crate_ident, qual_path)`.
    ident_refs: HashSet<(String, String)>,
    /// Referenced types `(crate_ident, type_path)`.
    type_refs: HashSet<(String, String)>,
    /// Method names called via `.method(...)` inside this scope.
    method_calls: HashSet<String>,
    /// Bare free-call names (`foo(...)`) inside this scope for glob/same-mod resolution.
    bare_calls: HashSet<String>,
    /// Bare non-call idents referenced inside this scope for glob/same-mod const resolution.
    bare_idents: HashSet<String>,
    /// Glob imports active in this scope.
    globs: Vec<GlobImport>,
}

struct RefVisitor<'a> {
    current_crate: &'a str,
    current_mod: &'a str,
    known_crates: &'a HashSet<String>,
    strip_bots: bool,
    /// Lexical `use` bindings (most recent wins).
    bindings: Vec<UseBinding>,
    globs: Vec<GlobImport>,
    refs: AstRefs,
    /// Local variable/param bindings that shadow same-name module functions/consts.
    locals: Vec<String>,
    /// Enclosing `impl` target type leaf name for resolving `Self::...` paths.
    impl_ty: Option<String>,
}

impl<'a> RefVisitor<'a> {
    fn new(
        current_crate: &'a str,
        current_mod: &'a str,
        known_crates: &'a HashSet<String>,
        strip_bots: bool,
        base_bindings: Vec<UseBinding>,
        base_globs: Vec<GlobImport>,
    ) -> Self {
        let mut refs = AstRefs::default();
        refs.globs.extend(base_globs.iter().cloned());
        Self {
            current_crate,
            current_mod,
            known_crates,
            strip_bots,
            bindings: base_bindings,
            globs: base_globs,
            refs,
            locals: Vec::new(),
            impl_ty: None,
        }
    }

    fn is_shadowed(&self, ident: &str) -> bool {
        self.locals.iter().any(|l| l == ident)
    }

    fn lookup_binding(&self, ident: &str) -> Option<&UseBinding> {
        self.bindings.iter().rev().find(|b| b.local == ident)
    }

    fn resolve_path(&self, segs: &[String]) -> Option<(String, String)> {
        let first = segs.first()?;
        if first == "std" || first == "core" || first == "alloc" {
            return None;
        }
        if first == "crate" {
            if segs.len() < 2 {
                return None;
            }
            return Some((self.current_crate.to_string(), segs[1..].join("::")));
        }
        if first == "self" {
            if segs.len() < 2 {
                return None;
            }
            return Some((
                self.current_crate.to_string(),
                join_mod_path(self.current_mod, &segs[1..].join("::")),
            ));
        }
        if first == "super" {
            let mut base: Vec<&str> = if self.current_mod.is_empty() {
                Vec::new()
            } else {
                self.current_mod.split("::").collect()
            };
            let mut idx = 0usize;
            while segs.get(idx).is_some_and(|s| s == "super") {
                base.pop();
                idx += 1;
            }
            if idx >= segs.len() {
                return None;
            }
            let prefix = base.join("::");
            return Some((
                self.current_crate.to_string(),
                join_mod_path(&prefix, &segs[idx..].join("::")),
            ));
        }
        if first == "Self" {
            if segs.len() < 2 {
                return None;
            }
            let ty = self.impl_ty.as_deref()?;
            return Some((
                self.current_crate.to_string(),
                join_mod_path(self.current_mod, &format!("{ty}::{}", segs[1..].join("::"))),
            ));
        }
        if self.known_crates.contains(first) {
            if segs.len() < 2 {
                return None;
            }
            return Some((first.clone(), segs[1..].join("::")));
        }
        if let Some(binding) = self.lookup_binding(first) {
            if segs.len() == 1 {
                return Some((binding.crate_ident.clone(), binding.orig_path.clone()));
            }
            return Some((
                binding.crate_ident.clone(),
                join_mod_path(&binding.orig_path, &segs[1..].join("::")),
            ));
        }
        if segs.len() >= 2 {
            // Could be relative intra-crate module path (`sub::fn_name`) or type (`MyType::assoc`).
            return Some((
                self.current_crate.to_string(),
                join_mod_path(self.current_mod, &segs.join("::")),
            ));
        }
        None
    }

    fn record_path(&mut self, path: &syn::Path, is_call: bool, is_type_pos: bool) {
        let segs: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        if segs.is_empty() {
            return;
        }
        if segs.len() == 1 {
            let leaf = &segs[0];
            if is_call && !self.is_shadowed(leaf) {
                self.refs.bare_calls.insert(leaf.clone());
            } else if !is_call && !self.is_shadowed(leaf) {
                self.refs.bare_idents.insert(leaf.clone());
            }
        }
        if let Some((c, qual)) = self.resolve_path(&segs) {
            if is_call {
                self.refs.called_fns.insert((c.clone(), qual.clone()));
                if let Some((parent, method)) = qual.rsplit_once("::") {
                    let (_, penult) = split_mod_and_leaf(parent);
                    if is_type_like_ident(penult) {
                        self.refs
                            .assoc_calls
                            .insert((c.clone(), parent.to_string(), method.to_string()));
                        self.refs.type_refs.insert((c.clone(), parent.to_string()));
                    }
                }
            }
            let (_, leaf) = split_mod_and_leaf(&qual);
            if is_type_pos || is_type_like_ident(leaf) {
                self.refs.type_refs.insert((c.clone(), qual.clone()));
            }
            if !is_call {
                self.refs.ident_refs.insert((c.clone(), qual.clone()));
            }
            if let Some((parent, _)) = qual.rsplit_once("::") {
                let (_, penult) = split_mod_and_leaf(parent);
                if is_type_like_ident(penult) {
                    self.refs.type_refs.insert((c, parent.to_string()));
                }
            }
        }
        // Visit generic arguments in path segments (e.g. `foo::<Type::bar>`).
        for seg in &path.segments {
            visit::visit_path_arguments(self, &seg.arguments);
        }
    }

    fn collect_pat_locals(&mut self, pat: &Pat) {
        match pat {
            Pat::Ident(pi) => {
                self.locals.push(pi.ident.to_string());
                if let Some((_, sub)) = &pi.subpat {
                    self.collect_pat_locals(sub);
                }
            }
            Pat::Reference(pr) => self.collect_pat_locals(&pr.pat),
            Pat::Tuple(pt) => {
                for el in &pt.elems {
                    self.collect_pat_locals(el);
                }
            }
            Pat::TupleStruct(pts) => {
                for el in &pts.elems {
                    self.collect_pat_locals(el);
                }
            }
            Pat::Slice(ps) => {
                for el in &ps.elems {
                    self.collect_pat_locals(el);
                }
            }
            Pat::Struct(ps) => {
                for f in &ps.fields {
                    self.collect_pat_locals(&f.pat);
                }
            }
            Pat::Type(pt) => self.collect_pat_locals(&pt.pat),
            Pat::Or(po) => {
                for case in &po.cases {
                    self.collect_pat_locals(case);
                }
            }
            _ => {}
        }
    }
}

fn peel_parens(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Paren(p) => expr = &p.expr,
            Expr::Group(g) => expr = &g.expr,
            _ => return expr,
        }
    }
}

impl<'ast> Visit<'ast> for RefVisitor<'_> {
    fn visit_block(&mut self, node: &'ast syn::Block) {
        let saved_b = self.bindings.len();
        let saved_g = self.globs.len();
        let saved_rg = self.refs.globs.len();
        let saved_l = self.locals.len();
        for stmt in &node.stmts {
            if let syn::Stmt::Item(Item::Use(u)) = stmt
                && attrs_keep(&u.attrs, self.strip_bots)
            {
                let mut new_b = Vec::new();
                let mut new_g = Vec::new();
                collect_use_item(
                    u,
                    self.current_crate,
                    self.current_mod,
                    self.known_crates,
                    &mut new_b,
                    &mut new_g,
                );
                self.bindings.extend(new_b);
                for g in new_g {
                    self.refs.globs.push(g.clone());
                    self.globs.push(g);
                }
            }
        }
        for stmt in &node.stmts {
            self.visit_stmt(stmt);
        }
        self.bindings.truncate(saved_b);
        self.globs.truncate(saved_g);
        self.refs.globs.truncate(saved_rg);
        self.locals.truncate(saved_l);
    }

    fn visit_stmt(&mut self, node: &'ast syn::Stmt) {
        match node {
            syn::Stmt::Local(local) => {
                if !attrs_keep(&local.attrs, self.strip_bots) {
                    return;
                }
                if let Some(init) = &local.init {
                    self.visit_expr(&init.expr);
                    if let Some((_, div)) = &init.diverge {
                        self.visit_expr(div);
                    }
                }
                self.visit_pat(&local.pat);
                self.collect_pat_locals(&local.pat);
            }
            syn::Stmt::Item(item) => {
                // Skip inner test/bot modules and non-production items.
                if !item_attrs_keep(item, self.strip_bots) {
                    return;
                }
                if matches!(item, Item::Use(_)) {
                    return;
                }
                visit::visit_stmt(self, node);
            }
            syn::Stmt::Expr(expr, _) => {
                if expr_attrs_keep(expr, self.strip_bots) {
                    self.visit_expr(expr);
                }
            }
            syn::Stmt::Macro(m) => {
                if attrs_keep(&m.attrs, self.strip_bots) {
                    self.visit_macro(&m.mac);
                }
            }
        }
    }

    fn visit_item(&mut self, node: &'ast Item) {
        if !item_attrs_keep(node, self.strip_bots) {
            return;
        }
        visit::visit_item(self, node);
    }

    fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
        if !attrs_keep(&node.attrs, self.strip_bots) {
            return;
        }
        let saved = self.impl_ty.clone();
        self.impl_ty = impl_self_type_leaf(&node.self_ty);
        visit::visit_item_impl(self, node);
        self.impl_ty = saved;
    }

    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if !attrs_keep(&node.attrs, self.strip_bots) {
            return;
        }
        let saved = self.impl_ty.take();
        visit::visit_item_mod(self, node);
        self.impl_ty = saved;
    }

    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        if !attrs_keep(&node.attrs, self.strip_bots) {
            return;
        }
        let saved = self.impl_ty.take();
        visit::visit_item_fn(self, node);
        self.impl_ty = saved;
    }

    fn visit_item_trait(&mut self, node: &'ast syn::ItemTrait) {
        if !attrs_keep(&node.attrs, self.strip_bots) {
            return;
        }
        let saved = self.impl_ty.take();
        visit::visit_item_trait(self, node);
        self.impl_ty = saved;
    }

    fn visit_expr(&mut self, node: &'ast Expr) {
        if !expr_attrs_keep(node, self.strip_bots) {
            return;
        }
        visit::visit_expr(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        if !attrs_keep(&node.attrs, self.strip_bots) {
            return;
        }
        let inner = peel_parens(&node.func);
        if let Expr::Path(ep) = inner
            && ep.qself.is_none()
        {
            self.record_path(&ep.path, true, false);
        } else {
            self.visit_expr(&node.func);
        }
        for arg in &node.args {
            self.visit_expr(arg);
        }
    }

    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        if !attrs_keep(&node.attrs, self.strip_bots) {
            return;
        }
        self.refs.method_calls.insert(node.method.to_string());
        self.visit_expr(&node.receiver);
        if let Some(turbo) = &node.turbofish {
            visit::visit_angle_bracketed_generic_arguments(self, turbo);
        }
        let is_init_callback = node.method == "get_or_init" || node.method == "get_or_try_init";
        for (idx, arg) in node.args.iter().enumerate() {
            if idx == 0 && is_init_callback {
                let inner = peel_parens(arg);
                if let Expr::Path(ep) = inner
                    && ep.qself.is_none()
                {
                    self.record_path(&ep.path, true, false);
                    continue;
                }
            }
            self.visit_expr(arg);
        }
    }

    fn visit_expr_path(&mut self, node: &'ast syn::ExprPath) {
        if !attrs_keep(&node.attrs, self.strip_bots) {
            return;
        }
        if let Some(qself) = &node.qself {
            self.visit_type(&qself.ty);
        }
        self.record_path(&node.path, false, false);
    }

    fn visit_expr_struct(&mut self, node: &'ast syn::ExprStruct) {
        if !attrs_keep(&node.attrs, self.strip_bots) {
            return;
        }
        if let Some(qself) = &node.qself {
            self.visit_type(&qself.ty);
        }
        self.record_path(&node.path, false, true);
        for f in &node.fields {
            if attrs_keep(&f.attrs, self.strip_bots) {
                self.visit_expr(&f.expr);
            }
        }
        if let Some(rest) = &node.rest {
            self.visit_expr(rest);
        }
    }

    fn visit_type_path(&mut self, node: &'ast syn::TypePath) {
        if let Some(qself) = &node.qself {
            self.visit_type(&qself.ty);
        }
        self.record_path(&node.path, false, true);
    }

    fn visit_pat_struct(&mut self, node: &'ast syn::PatStruct) {
        if let Some(qself) = &node.qself {
            self.visit_type(&qself.ty);
        }
        self.record_path(&node.path, false, true);
        for f in &node.fields {
            if attrs_keep(&f.attrs, self.strip_bots) {
                self.visit_pat(&f.pat);
            }
        }
    }

    fn visit_pat_tuple_struct(&mut self, node: &'ast syn::PatTupleStruct) {
        if let Some(qself) = &node.qself {
            self.visit_type(&qself.ty);
        }
        self.record_path(&node.path, false, true);
        for el in &node.elems {
            self.visit_pat(el);
        }
    }

    fn visit_expr_closure(&mut self, node: &'ast syn::ExprClosure) {
        if !attrs_keep(&node.attrs, self.strip_bots) {
            return;
        }
        let saved = self.locals.len();
        for p in &node.inputs {
            self.visit_pat(p);
            self.collect_pat_locals(p);
        }
        visit::visit_return_type(self, &node.output);
        self.visit_expr(&node.body);
        self.locals.truncate(saved);
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        let last = node.path.segments.last().map(|s| s.ident.to_string());
        if matches!(
            last.as_deref(),
            Some(
                "cfg"
                    | "stringify"
                    | "include_str"
                    | "include_bytes"
                    | "file"
                    | "module_path"
                    | "line"
                    | "column"
                    | "env"
                    | "option_env"
                    | "concat"
            )
        ) {
            return;
        }
        if let Ok(exprs) = node.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated) {
            for e in &exprs {
                self.visit_expr(e);
            }
        }
    }
}

fn item_attrs_keep(item: &Item, strip_bots: bool) -> bool {
    let attrs = match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => return true,
    };
    attrs_keep(attrs, strip_bots)
}

fn expr_attrs_keep(expr: &Expr, strip_bots: bool) -> bool {
    let attrs = match expr {
        Expr::Array(e) => &e.attrs,
        Expr::Assign(e) => &e.attrs,
        Expr::Async(e) => &e.attrs,
        Expr::Await(e) => &e.attrs,
        Expr::Binary(e) => &e.attrs,
        Expr::Block(e) => &e.attrs,
        Expr::Break(e) => &e.attrs,
        Expr::Call(e) => &e.attrs,
        Expr::Cast(e) => &e.attrs,
        Expr::Closure(e) => &e.attrs,
        Expr::Const(e) => &e.attrs,
        Expr::Continue(e) => &e.attrs,
        Expr::Field(e) => &e.attrs,
        Expr::ForLoop(e) => &e.attrs,
        Expr::Group(e) => &e.attrs,
        Expr::If(e) => &e.attrs,
        Expr::Index(e) => &e.attrs,
        Expr::Let(e) => &e.attrs,
        Expr::Lit(e) => &e.attrs,
        Expr::Loop(e) => &e.attrs,
        Expr::Macro(e) => &e.attrs,
        Expr::Match(e) => &e.attrs,
        Expr::MethodCall(e) => &e.attrs,
        Expr::Paren(e) => &e.attrs,
        Expr::Path(e) => &e.attrs,
        Expr::Range(e) => &e.attrs,
        Expr::RawAddr(e) => &e.attrs,
        Expr::Reference(e) => &e.attrs,
        Expr::Repeat(e) => &e.attrs,
        Expr::Return(e) => &e.attrs,
        Expr::Struct(e) => &e.attrs,
        Expr::Try(e) => &e.attrs,
        Expr::TryBlock(e) => &e.attrs,
        Expr::Tuple(e) => &e.attrs,
        Expr::Unary(e) => &e.attrs,
        Expr::Unsafe(e) => &e.attrs,
        Expr::While(e) => &e.attrs,
        Expr::Yield(e) => &e.attrs,
        _ => return true,
    };
    attrs_keep(attrs, strip_bots)
}

fn impl_self_type_leaf(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(tp) => tp.path.segments.last().map(|s| s.ident.to_string()),
        Type::Reference(tr) => impl_self_type_leaf(&tr.elem),
        Type::Paren(tp) => impl_self_type_leaf(&tp.elem),
        Type::Group(tg) => impl_self_type_leaf(&tg.elem),
        _ => None,
    }
}

fn fn_param_locals(sig: &syn::Signature) -> Vec<String> {
    let mut locals = Vec::new();
    for input in &sig.inputs {
        if let syn::FnArg::Typed(pt) = input
            && let Pat::Ident(pi) = pt.pat.as_ref()
        {
            locals.push(pi.ident.to_string());
        }
    }
    locals
}

// ---------------------------------------------------------------------------
// Module indexing for core crates, server, and oracles
// ---------------------------------------------------------------------------

struct FnRecord {
    crate_ident: String,
    caller_key: String,
    mod_path: String,
    refs: AstRefs,
}

struct CrateIndex {
    declared_rules_fns: Vec<(String, String, usize)>,
    defined_free_fns: HashMap<String, HashSet<String>>,
    defined_consts: HashMap<String, HashSet<String>>,
    type_methods: HashMap<String, HashMap<String, HashSet<String>>>,
    type_instance_methods: HashMap<String, HashMap<String, HashSet<String>>>,
    symbol_locs: HashMap<(String, String), (String, usize)>,
    reexport_edges: HashMap<(String, String), Vec<(String, String)>>,
    glob_reexports: HashMap<(String, String), Vec<(String, String)>>,
    /// All internal callable/ident references recorded inside core crates (for `called_internally`).
    crate_internal_refs: HashMap<String, HashSet<String>>,
    fn_records: Vec<FnRecord>,
}

impl CrateIndex {
    fn new() -> Self {
        Self {
            declared_rules_fns: Vec::new(),
            defined_free_fns: HashMap::new(),
            defined_consts: HashMap::new(),
            type_methods: HashMap::new(),
            type_instance_methods: HashMap::new(),
            symbol_locs: HashMap::new(),
            reexport_edges: HashMap::new(),
            glob_reexports: HashMap::new(),
            crate_internal_refs: HashMap::new(),
            fn_records: Vec::new(),
        }
    }

    fn expand_reexports(&self, node: &(String, String)) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if let Some(targets) = self.reexport_edges.get(node) {
            out.extend(targets.iter().cloned());
        }
        let (mod_pfx, leaf) = split_mod_and_leaf(&node.1);
        if let Some(gtargets) = self.glob_reexports.get(&(node.0.clone(), mod_pfx.to_string())) {
            for (gcrate, gmod) in gtargets {
                out.push((gcrate.clone(), join_mod_path(gmod, leaf)));
            }
        }
        out
    }

    fn resolves_to_free_fn(&self, start: &(String, String)) -> (bool, bool) {
        let mut is_free = false;
        let mut is_const = false;
        let mut stack = vec![start.clone()];
        let mut seen = HashSet::new();
        seen.insert(start.clone());
        while let Some(cur) = stack.pop() {
            if self
                .defined_consts
                .get(&cur.0)
                .is_some_and(|s| s.contains(&cur.1))
            {
                is_const = true;
            }
            if self
                .defined_free_fns
                .get(&cur.0)
                .is_some_and(|s| s.contains(&cur.1))
            {
                is_free = true;
            }
            for target in self.expand_reexports(&cur) {
                if seen.insert(target.clone()) {
                    stack.push(target);
                }
            }
        }
        (is_free, is_const)
    }

    fn resolve_symbol_location(&self, start: &(String, String)) -> Option<(String, String, String, usize)> {
        let mut stack = vec![start.clone()];
        let mut seen = HashSet::new();
        seen.insert(start.clone());
        while let Some(cur) = stack.pop() {
            if let Some((file, line)) = self.symbol_locs.get(&cur) {
                return Some((cur.0, cur.1, file.clone(), *line));
            }
            for target in self.expand_reexports(&cur) {
                if seen.insert(target.clone()) {
                    stack.push(target);
                }
            }
        }
        None
    }

    fn resolve_type_targets(&self, start: &(String, String)) -> Vec<(String, String)> {
        let mut found = Vec::new();
        let mut stack = vec![start.clone()];
        let mut seen = HashSet::new();
        seen.insert(start.clone());
        while let Some(cur) = stack.pop() {
            if self
                .type_methods
                .get(&cur.0)
                .is_some_and(|tm| tm.contains_key(&cur.1))
            {
                found.push(cur.clone());
            }
            for target in self.expand_reexports(&cur) {
                if seen.insert(target.clone()) {
                    stack.push(target);
                }
            }
        }
        found
    }

    fn is_reachable_via_reexport(&self, start: &(String, String), visited: &HashSet<(String, String)>) -> bool {
        let mut stack = vec![start.clone()];
        let mut seen = HashSet::new();
        seen.insert(start.clone());
        while let Some(cur) = stack.pop() {
            if visited.contains(&cur) {
                return true;
            }
            for target in self.expand_reexports(&cur) {
                if seen.insert(target.clone()) {
                    stack.push(target);
                }
            }
        }
        false
    }

    fn is_defined_node(&self, node: &(String, String)) -> bool {
        let (mod_pfx, _) = split_mod_and_leaf(&node.1);
        self.defined_free_fns
            .get(&node.0)
            .is_some_and(|s| s.contains(&node.1))
            || self
                .defined_consts
                .get(&node.0)
                .is_some_and(|s| s.contains(&node.1))
            || self
                .type_methods
                .get(&node.0)
                .is_some_and(|tm| tm.contains_key(&node.1))
            || self.reexport_edges.contains_key(node)
            || self
                .glob_reexports
                .contains_key(&(node.0.clone(), mod_pfx.to_string()))
    }
}

fn collect_mod_uses(
    items: &[Item],
    current_crate: &str,
    current_mod: &str,
    known_crates: &HashSet<String>,
    strip_bots: bool,
    index_reexports: bool,
    index: &mut CrateIndex,
) -> (Vec<UseBinding>, Vec<GlobImport>) {
    let mut bindings = Vec::new();
    let mut globs = Vec::new();
    for item in items {
        if let Item::Use(u) = item
            && attrs_keep(&u.attrs, strip_bots)
        {
            let mut local_b = Vec::new();
            let mut local_g = Vec::new();
            collect_use_item(
                u,
                current_crate,
                current_mod,
                known_crates,
                &mut local_b,
                &mut local_g,
            );
            if index_reexports && matches!(u.vis, Visibility::Public(_)) {
                for b in &local_b {
                    let exported_key = join_mod_path(current_mod, &b.local);
                    if b.crate_ident == current_crate && b.orig_path == exported_key {
                        continue;
                    }
                    index
                        .reexport_edges
                        .entry((current_crate.to_string(), exported_key))
                        .or_default()
                        .push((b.crate_ident.clone(), b.orig_path.clone()));
                }
                for g in &local_g {
                    let list = index
                        .glob_reexports
                        .entry((current_crate.to_string(), current_mod.to_string()))
                        .or_default();
                    let target = (g.crate_ident.clone(), g.mod_path.clone());
                    if !list.contains(&target) {
                        list.push(target);
                    }
                }
            }
            bindings.extend(local_b);
            globs.extend(local_g);
        }
    }
    (bindings, globs)
}

#[allow(clippy::too_many_arguments)]
fn index_core_items(
    items: &[Item],
    raw: &str,
    rel_file: &str,
    crate_ident: &str,
    current_mod: &str,
    known_crates: &HashSet<String>,
    parent_bindings: &[UseBinding],
    parent_globs: &[GlobImport],
    index: &mut CrateIndex,
) {
    let (mod_b, mod_g) = collect_mod_uses(
        items,
        crate_ident,
        current_mod,
        known_crates,
        false,
        true,
        index,
    );
    let mut bindings = parent_bindings.to_vec();
    bindings.extend(mod_b);
    let mut globs = parent_globs.to_vec();
    globs.extend(mod_g);

    let mut fn_line_cursor = 0usize;
    let mut const_line_cursor = 0usize;
    let mut impl_line_cursors: HashMap<String, usize> = HashMap::new();

    for item in items {
        if !item_attrs_keep(item, false) {
            continue;
        }
        match item {
            Item::Mod(m) => {
                if let Some((_, content)) = &m.content {
                    let sub_mod = join_mod_path(current_mod, &m.ident.to_string());
                    index_core_items(
                        content,
                        raw,
                        rel_file,
                        crate_ident,
                        &sub_mod,
                        known_crates,
                        &bindings,
                        &globs,
                        index,
                    );
                }
            }
            Item::Fn(f) => {
                let name = f.sig.ident.to_string();
                let qual = join_mod_path(current_mod, &name);
                index
                    .defined_free_fns
                    .entry(crate_ident.to_string())
                    .or_default()
                    .insert(qual.clone());
                if matches!(f.vis, Visibility::Public(_)) {
                    let line = find_decl_line(raw, "fn", &name, fn_line_cursor);
                    fn_line_cursor = line;
                    index
                        .symbol_locs
                        .entry((crate_ident.to_string(), qual.clone()))
                        .or_insert_with(|| (rel_file.to_string(), line));
                    if crate_ident == "l2_c4_rules_core" {
                        index
                            .declared_rules_fns
                            .push((qual.clone(), rel_file.to_string(), line));
                    }
                }
                let mut visitor = RefVisitor::new(
                    crate_ident,
                    current_mod,
                    known_crates,
                    false,
                    bindings.clone(),
                    globs.clone(),
                );
                visitor.locals = fn_param_locals(&f.sig);
                visit::visit_signature(&mut visitor, &f.sig);
                visitor.visit_block(&f.block);
                record_internal_refs(index, crate_ident, &visitor.refs);
                index.fn_records.push(FnRecord {
                    crate_ident: crate_ident.to_string(),
                    caller_key: qual,
                    mod_path: current_mod.to_string(),
                    refs: visitor.refs,
                });
            }
            Item::Const(c) => {
                let name = c.ident.to_string();
                let qual = join_mod_path(current_mod, &name);
                if matches!(c.vis, Visibility::Public(_)) {
                    let line = find_decl_line(raw, "const", &name, const_line_cursor);
                    const_line_cursor = line;
                    index
                        .defined_consts
                        .entry(crate_ident.to_string())
                        .or_default()
                        .insert(qual.clone());
                    index
                        .symbol_locs
                        .entry((crate_ident.to_string(), qual.clone()))
                        .or_insert_with(|| (rel_file.to_string(), line));
                }
                let mut visitor = RefVisitor::new(
                    crate_ident,
                    current_mod,
                    known_crates,
                    false,
                    bindings.clone(),
                    globs.clone(),
                );
                visitor.visit_type(&c.ty);
                visitor.visit_expr(&c.expr);
                record_internal_refs(index, crate_ident, &visitor.refs);
                index.fn_records.push(FnRecord {
                    crate_ident: crate_ident.to_string(),
                    caller_key: qual,
                    mod_path: current_mod.to_string(),
                    refs: visitor.refs,
                });
            }
            Item::Static(s) => {
                let name = s.ident.to_string();
                let qual = join_mod_path(current_mod, &name);
                if matches!(s.vis, Visibility::Public(_)) {
                    let line = find_decl_line(raw, "static", &name, const_line_cursor);
                    const_line_cursor = line;
                    index
                        .defined_consts
                        .entry(crate_ident.to_string())
                        .or_default()
                        .insert(qual.clone());
                    index
                        .symbol_locs
                        .entry((crate_ident.to_string(), qual.clone()))
                        .or_insert_with(|| (rel_file.to_string(), line));
                }
                let mut visitor = RefVisitor::new(
                    crate_ident,
                    current_mod,
                    known_crates,
                    false,
                    bindings.clone(),
                    globs.clone(),
                );
                visitor.visit_type(&s.ty);
                visitor.visit_expr(&s.expr);
                record_internal_refs(index, crate_ident, &visitor.refs);
                index.fn_records.push(FnRecord {
                    crate_ident: crate_ident.to_string(),
                    caller_key: qual,
                    mod_path: current_mod.to_string(),
                    refs: visitor.refs,
                });
            }
            Item::Impl(imp) => {
                let ty_leaf = impl_self_type_leaf(&imp.self_ty);
                let ty_key = ty_leaf.as_deref().map(|t| join_mod_path(current_mod, t));
                let mut method_line_cursor = match (ty_leaf.as_deref(), ty_key.as_deref()) {
                    (Some(tl), Some(tk)) => {
                        let prev = impl_line_cursors.get(tk).copied().unwrap_or(0);
                        let start = find_impl_start_line(raw, tl, prev);
                        impl_line_cursors.insert(tk.to_string(), start);
                        start
                    }
                    _ => 0,
                };
                for impl_item in &imp.items {
                    if let ImplItem::Fn(m) = impl_item
                        && attrs_keep(&m.attrs, false)
                    {
                        let mname = m.sig.ident.to_string();
                        if let Some(tk) = &ty_key {
                            index
                                .type_methods
                                .entry(crate_ident.to_string())
                                .or_default()
                                .entry(tk.clone())
                                .or_default()
                                .insert(mname.clone());
                            if m.sig.receiver().is_some() {
                                index
                                    .type_instance_methods
                                    .entry(crate_ident.to_string())
                                    .or_default()
                                    .entry(tk.clone())
                                    .or_default()
                                    .insert(mname.clone());
                            }
                            let line = find_decl_line(raw, "fn", &mname, method_line_cursor);
                            method_line_cursor = line;
                            index
                                .symbol_locs
                                .entry((crate_ident.to_string(), fn_node_key(&mname, Some(tk))))
                                .or_insert_with(|| (rel_file.to_string(), line));
                        }
                        let mut visitor = RefVisitor::new(
                            crate_ident,
                            current_mod,
                            known_crates,
                            false,
                            bindings.clone(),
                            globs.clone(),
                        );
                        visitor.impl_ty = ty_leaf.clone();
                        visitor.locals = fn_param_locals(&m.sig);
                        if let Some(tk) = &ty_key {
                            visitor
                                .refs
                                .type_refs
                                .insert((crate_ident.to_string(), tk.clone()));
                        }
                        visit::visit_signature(&mut visitor, &m.sig);
                        visitor.visit_block(&m.block);
                        record_internal_refs(index, crate_ident, &visitor.refs);
                        let caller_key = fn_node_key(&mname, ty_key.as_deref());
                        index.fn_records.push(FnRecord {
                            crate_ident: crate_ident.to_string(),
                            caller_key,
                            mod_path: current_mod.to_string(),
                            refs: visitor.refs,
                        });
                    }
                }
            }
            _ => {}
        }
    }
}

fn record_internal_refs(index: &mut CrateIndex, crate_ident: &str, refs: &AstRefs) {
    let set = index
        .crate_internal_refs
        .entry(crate_ident.to_string())
        .or_default();
    for (c, sym) in &refs.called_fns {
        if c == crate_ident {
            let (_, leaf) = split_mod_and_leaf(sym);
            set.insert(leaf.to_string());
        }
    }
    for leaf in &refs.bare_calls {
        set.insert(leaf.clone());
    }
    for (c, sym) in &refs.ident_refs {
        if c == crate_ident {
            let (_, leaf) = split_mod_and_leaf(sym);
            set.insert(leaf.to_string());
        }
    }
}

fn collect_non_core_refs(
    items: &[Item],
    current_crate: &str,
    current_mod: &str,
    known_crates: &HashSet<String>,
    strip_bots: bool,
    parent_bindings: &[UseBinding],
    parent_globs: &[GlobImport],
    out: &mut AstRefs,
) {
    let mut bindings = parent_bindings.to_vec();
    let mut globs = parent_globs.to_vec();
    for item in items {
        if let Item::Use(u) = item
            && attrs_keep(&u.attrs, strip_bots)
        {
            let mut lb = Vec::new();
            let mut lg = Vec::new();
            collect_use_item(u, current_crate, current_mod, known_crates, &mut lb, &mut lg);
            bindings.extend(lb);
            globs.extend(lg);
        }
    }
    out.globs.extend(globs.iter().cloned());

    let mut visitor = RefVisitor::new(
        current_crate,
        current_mod,
        known_crates,
        strip_bots,
        bindings.clone(),
        globs.clone(),
    );
    for item in items {
        if !item_attrs_keep(item, strip_bots) {
            continue;
        }
        match item {
            Item::Mod(m) => {
                if let Some((_, content)) = &m.content {
                    let sub_mod = join_mod_path(current_mod, &m.ident.to_string());
                    collect_non_core_refs(
                        content,
                        current_crate,
                        &sub_mod,
                        known_crates,
                        strip_bots,
                        &bindings,
                        &globs,
                        out,
                    );
                }
            }
            Item::Use(_) => {}
            other => visitor.visit_item(other),
        }
    }
    out.called_fns.extend(visitor.refs.called_fns);
    out.assoc_calls.extend(visitor.refs.assoc_calls);
    out.ident_refs.extend(visitor.refs.ident_refs);
    out.type_refs.extend(visitor.refs.type_refs);
    out.method_calls.extend(visitor.refs.method_calls);
    out.bare_calls.extend(visitor.refs.bare_calls);
    out.bare_idents.extend(visitor.refs.bare_idents);
}

#[allow(clippy::too_many_arguments)]
fn collect_non_core_item_refs(
    items: &[Item],
    current_crate: &str,
    current_mod: &str,
    known_crates: &HashSet<String>,
    strip_bots: bool,
    parent_bindings: &[UseBinding],
    parent_globs: &[GlobImport],
    out: &mut Vec<AstRefs>,
) {
    let mut bindings = parent_bindings.to_vec();
    let mut globs = parent_globs.to_vec();
    for item in items {
        if let Item::Use(u) = item
            && attrs_keep(&u.attrs, strip_bots)
        {
            let mut lb = Vec::new();
            let mut lg = Vec::new();
            collect_use_item(u, current_crate, current_mod, known_crates, &mut lb, &mut lg);
            bindings.extend(lb);
            globs.extend(lg);
        }
    }
    for item in items {
        if !item_attrs_keep(item, strip_bots) {
            continue;
        }
        match item {
            Item::Mod(m) => {
                if let Some((_, content)) = &m.content {
                    let sub_mod = join_mod_path(current_mod, &m.ident.to_string());
                    collect_non_core_item_refs(
                        content,
                        current_crate,
                        &sub_mod,
                        known_crates,
                        strip_bots,
                        &bindings,
                        &globs,
                        out,
                    );
                }
            }
            Item::Use(_) => {}
            other => {
                let mut visitor = RefVisitor::new(
                    current_crate,
                    current_mod,
                    known_crates,
                    strip_bots,
                    bindings.clone(),
                    globs.clone(),
                );
                visitor.visit_item(other);
                out.push(visitor.refs);
            }
        }
    }
}

fn collect_server_reexports(
    items: &[Item],
    current_mod: &str,
    known_crates: &HashSet<String>,
    reexports: &mut HashMap<(String, String), Vec<(String, String)>>,
    glob_reexports: &mut HashMap<(String, String), Vec<(String, String)>>,
) {
    for item in items {
        if !item_attrs_keep(item, true) {
            continue;
        }
        match item {
            Item::Mod(m) => {
                if let Some((_, content)) = &m.content {
                    let sub_mod = join_mod_path(current_mod, &m.ident.to_string());
                    collect_server_reexports(
                        content,
                        &sub_mod,
                        known_crates,
                        reexports,
                        glob_reexports,
                    );
                }
            }
            Item::Use(u) if !matches!(u.vis, Visibility::Inherited) => {
                let mut lb = Vec::new();
                let mut lg = Vec::new();
                collect_use_item(u, "l2_server", current_mod, known_crates, &mut lb, &mut lg);
                for b in lb {
                    let exported_key = join_mod_path(current_mod, &b.local);
                    if b.crate_ident == "l2_server" && b.orig_path == exported_key {
                        continue;
                    }
                    reexports
                        .entry(("l2_server".to_string(), exported_key))
                        .or_default()
                        .push((b.crate_ident, b.orig_path));
                }
                for g in lg {
                    let list = glob_reexports
                        .entry(("l2_server".to_string(), current_mod.to_string()))
                        .or_default();
                    let target = (g.crate_ident, g.mod_path);
                    if !list.contains(&target) {
                        list.push(target);
                    }
                }
            }
            _ => {}
        }
    }
}

fn expand_server_node(
    start: &(String, String),
    known_crates: &HashSet<String>,
    reexports: &HashMap<(String, String), Vec<(String, String)>>,
    glob_reexports: &HashMap<(String, String), Vec<(String, String)>>,
) -> Vec<(String, String)> {
    if start.0 != "l2_server" {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut stack = vec![start.clone()];
    let mut seen = HashSet::new();
    seen.insert(start.clone());
    while let Some(cur) = stack.pop() {
        if known_crates.contains(&cur.0) {
            out.push(cur);
            continue;
        }
        if cur.0 != "l2_server" {
            continue;
        }
        if let Some(targets) = reexports.get(&cur) {
            for t in targets {
                if seen.insert(t.clone()) {
                    stack.push(t.clone());
                }
            }
        }
        let (mod_pfx, leaf) = split_mod_and_leaf(&cur.1);
        if let Some(gtargets) = glob_reexports.get(&("l2_server".to_string(), mod_pfx.to_string())) {
            for (gcrate, gmod) in gtargets {
                let target = (gcrate.clone(), join_mod_path(gmod, leaf));
                if seen.insert(target.clone()) {
                    stack.push(target);
                }
            }
        }
    }
    out
}

fn expand_server_refs(
    refs: &AstRefs,
    known_crates: &HashSet<String>,
    reexports: &HashMap<(String, String), Vec<(String, String)>>,
    glob_reexports: &HashMap<(String, String), Vec<(String, String)>>,
) -> AstRefs {
    let mut out = AstRefs {
        called_fns: refs.called_fns.clone(),
        assoc_calls: refs.assoc_calls.clone(),
        ident_refs: refs.ident_refs.clone(),
        type_refs: refs.type_refs.clone(),
        method_calls: refs.method_calls.clone(),
        bare_calls: refs.bare_calls.clone(),
        bare_idents: refs.bare_idents.clone(),
        globs: refs.globs.clone(),
    };
    for node in &refs.called_fns {
        out.called_fns
            .extend(expand_server_node(node, known_crates, reexports, glob_reexports));
    }
    for node in &refs.ident_refs {
        out.ident_refs
            .extend(expand_server_node(node, known_crates, reexports, glob_reexports));
    }
    for node in &refs.type_refs {
        out.type_refs
            .extend(expand_server_node(node, known_crates, reexports, glob_reexports));
    }
    for (c, ty, m) in &refs.assoc_calls {
        for (tc, tty) in
            expand_server_node(&(c.clone(), ty.clone()), known_crates, reexports, glob_reexports)
        {
            out.assoc_calls.insert((tc.clone(), tty.clone(), m.clone()));
            out.type_refs.insert((tc, tty));
        }
    }
    let mut extra_globs = Vec::new();
    for g in &refs.globs {
        if g.crate_ident == "l2_server" {
            let mut stack = vec![(g.crate_ident.clone(), g.mod_path.clone())];
            let mut seen = HashSet::new();
            seen.insert((g.crate_ident.clone(), g.mod_path.clone()));
            while let Some(cur) = stack.pop() {
                if let Some(gtargets) = glob_reexports.get(&cur) {
                    for (gc, gm) in gtargets {
                        if known_crates.contains(gc) {
                            extra_globs.push(GlobImport {
                                crate_ident: gc.clone(),
                                mod_path: gm.clone(),
                            });
                        } else if gc == "l2_server" && seen.insert((gc.clone(), gm.clone())) {
                            stack.push((gc.clone(), gm.clone()));
                        }
                    }
                }
            }
        }
    }
    out.globs.extend(extra_globs);
    out
}

fn resolve_refs_to_nodes(
    refs: &AstRefs,
    index: &CrateIndex,
    caller_crate: Option<&str>,
    caller_mod: Option<&str>,
    self_key: Option<&str>,
    only_crates: Option<&HashSet<String>>,
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let crate_allowed = |c: &str| only_crates.is_none_or(|set| set.contains(c));

    // 1. Direct calls (free fns and `Type::assoc_fn`).
    for (c, sym) in &refs.called_fns {
        if !crate_allowed(c) {
            continue;
        }
        if caller_crate == Some(c.as_str()) && self_key == Some(sym.as_str()) {
            continue;
        }
        out.push((c.clone(), sym.clone()));
    }
    for (c, ty, m) in &refs.assoc_calls {
        if !crate_allowed(c) {
            continue;
        }
        for (tc, tkey) in index.resolve_type_targets(&(c.clone(), ty.clone())) {
            let k = fn_node_key(m, Some(&tkey));
            if caller_crate == Some(tc.as_str()) && self_key == Some(k.as_str()) {
                continue;
            }
            out.push((tc, k));
        }
    }

    // 2. Non-call identifier refs: ONLY constants/statics!
    // Never seed free functions or uncalled Type::method references (`let _ = fn_or_method;`).
    for (c, sym) in &refs.ident_refs {
        if !crate_allowed(c) {
            continue;
        }
        let node = (c.clone(), sym.clone());
        let (_is_free, is_const) = index.resolves_to_free_fn(&node);
        if is_const {
            if caller_crate == Some(c.as_str()) && self_key == Some(sym.as_str()) {
                continue;
            }
            out.push(node);
        }
    }

    // 3. Same-module bare calls and const refs (for intra-crate edges).
    if let (Some(cc), Some(cm)) = (caller_crate, caller_mod) {
        let same_mod_prefix = if cm.is_empty() {
            String::new()
        } else {
            format!("{cm}::")
        };
        if let Some(defs) = index.defined_free_fns.get(cc) {
            for target in defs {
                let in_same_mod = if cm.is_empty() {
                    !target.contains("::")
                } else {
                    target
                        .strip_prefix(&same_mod_prefix)
                        .is_some_and(|rest| !rest.contains("::"))
                };
                if in_same_mod && self_key != Some(target.as_str()) {
                    let (_, leaf) = split_mod_and_leaf(target);
                    if refs.bare_calls.contains(leaf) {
                        out.push((cc.to_string(), target.clone()));
                    }
                }
            }
        }
        if let Some(cdefs) = index.defined_consts.get(cc) {
            for target in cdefs {
                let (tmod, leaf) = split_mod_and_leaf(target);
                if tmod == cm && self_key != Some(target.as_str()) && refs.bare_idents.contains(leaf) {
                    out.push((cc.to_string(), target.clone()));
                }
            }
        }
    }

    // 4. Glob imports in scope.
    for g in &refs.globs {
        if !crate_allowed(&g.crate_ident) {
            continue;
        }
        if let Some(defs) = index.defined_free_fns.get(&g.crate_ident) {
            for d in defs {
                let (dmod, leaf) = split_mod_and_leaf(d);
                if dmod == g.mod_path && refs.bare_calls.contains(leaf) {
                    out.push((g.crate_ident.clone(), d.clone()));
                }
            }
        }
        if let Some(cdefs) = index.defined_consts.get(&g.crate_ident) {
            for c in cdefs {
                let (cmod, leaf) = split_mod_and_leaf(c);
                if cmod == g.mod_path && refs.bare_idents.contains(leaf)
                {
                    out.push((g.crate_ident.clone(), c.clone()));
                }
            }
        }
        if let Some(gtargets) = index
            .glob_reexports
            .get(&(g.crate_ident.clone(), g.mod_path.clone()))
        {
            for (gcrate, gtarget_mod) in gtargets {
                if let Some(defs) = index.defined_free_fns.get(gcrate) {
                    for d in defs {
                        let (dmod, leaf) = split_mod_and_leaf(d);
                        if dmod == gtarget_mod && refs.bare_calls.contains(leaf) {
                            out.push((gcrate.clone(), d.clone()));
                        }
                    }
                }
                if let Some(cdefs) = index.defined_consts.get(gcrate) {
                    for c in cdefs {
                        let (cmod, leaf) = split_mod_and_leaf(c);
                        if cmod == gtarget_mod && refs.bare_idents.contains(leaf) {
                            out.push((gcrate.clone(), c.clone()));
                        }
                    }
                }
            }
        }
    }

    // 5. Method calls taking `self` on referenced types (`type_refs` x `method_calls`).
    for (c, tsym) in &refs.type_refs {
        if !crate_allowed(c) {
            continue;
        }
        for (tcrate, tkey) in index.resolve_type_targets(&(c.clone(), tsym.clone())) {
            if let Some(methods) = index
                .type_instance_methods
                .get(&tcrate)
                .and_then(|tm| tm.get(&tkey))
            {
                for m in methods {
                    if refs.method_calls.contains(m) {
                        let k = fn_node_key(m, Some(&tkey));
                        if caller_crate == Some(tcrate.as_str()) && self_key == Some(k.as_str()) {
                            continue;
                        }
                        out.push((tcrate.clone(), k));
                    }
                }
            }
        }
    }

    out
}

fn empty_unwired_err(err: String) -> UnwiredRulesScanResult {
    UnwiredRulesScanResult {
        ok: false,
        total_pub_fns: 0,
        wired_count: 0,
        oracle_refs_checked: 0,
        oracle_refs_wired: 0,
        unwired: Vec::new(),
        verification_note: STATIC_WIRING_NOTE.to_string(),
        error: Some(err),
    }
}

/// Returns the subset of `symbols` from `crate_name` that are actually used in non-`use`,
/// non-test, non-bot Layer 1 `crates/l2-server/src/` code (excluding `game_server/bots/`).
/// Free functions require call-site syntax (`ExprCall`), whereas constants, statics, and
/// types may match via non-`use` identifier/type references.
pub fn layer1_server_uses_crate_symbols(
    repo_root: &Path,
    crate_name: &str,
    symbols: &[&str],
) -> Result<HashSet<String>, String> {
    let server_dir = repo_root.join("crates").join("l2-server").join("src");
    let mut server_files = Vec::new();
    collect_rs_files(&server_dir, true, &mut server_files)?;

    let mut known_crates = HashSet::new();
    known_crates.insert(crate_name.to_string());

    let mut index = CrateIndex::new();
    let target_src = repo_root
        .join("crates")
        .join(crate_name.replace('-', "_"))
        .join("src");
    let target_src_hyph = repo_root
        .join("crates")
        .join(crate_name.replace('_', "-"))
        .join("src");
    let resolved_target = if target_src_hyph.is_dir() {
        Some(target_src_hyph)
    } else if target_src.is_dir() {
        Some(target_src)
    } else {
        None
    };
    let mut free_fn_leaves = HashSet::new();
    let mut const_leaves = HashSet::new();
    let has_target_src = resolved_target.is_some();
    if let Some(src_dir) = resolved_target {
        let mut target_files = Vec::new();
        collect_rs_files(&src_dir, true, &mut target_files)?;
        for path in &target_files {
            let raw = fs::read_to_string(path)
                .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
            let parsed = syn::parse_file(&raw)
                .map_err(|e| format!("Failed parsing {}: {e}", path.display()))?;
            let mod_path = file_mod_path(&src_dir, path);
            let rel = path
                .strip_prefix(repo_root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            index_core_items(
                &parsed.items,
                &raw,
                &rel,
                crate_name,
                &mod_path,
                &known_crates,
                &[],
                &[],
                &mut index,
            );
        }
        if let Some(fns) = index.defined_free_fns.get(crate_name) {
            for f in fns {
                free_fn_leaves.insert(split_mod_and_leaf(f).1.to_string());
            }
        }
        if let Some(cs) = index.defined_consts.get(crate_name) {
            for c in cs {
                const_leaves.insert(split_mod_and_leaf(c).1.to_string());
            }
        }
    }

    let mut used = HashSet::new();
    for path in &server_files {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        let parsed = syn::parse_file(&raw)
            .map_err(|e| format!("Failed parsing {}: {e}", path.display()))?;
        let mod_path = file_mod_path(&server_dir, path);
        let mut refs = AstRefs::default();
        collect_non_core_refs(
            &parsed.items,
            "l2_server",
            &mod_path,
            &known_crates,
            true,
            &[],
            &[],
            &mut refs,
        );
        let has_glob = refs.globs.iter().any(|g| g.crate_ident == crate_name);
        for &sym in symbols {
            if used.contains(sym) {
                continue;
            }
            let requires_call = if has_target_src {
                free_fn_leaves.contains(sym) && !const_leaves.contains(sym)
            } else {
                sym.chars()
                    .next()
                    .is_some_and(|c| !c.is_ascii_uppercase())
            };
            let matched = if requires_call {
                refs.called_fns
                    .iter()
                    .any(|(c, s)| c == crate_name && (s == sym || split_mod_and_leaf(s).1 == sym))
                    || (has_glob && refs.bare_calls.contains(sym))
            } else {
                refs.ident_refs
                    .iter()
                    .any(|(c, s)| c == crate_name && (s == sym || split_mod_and_leaf(s).1 == sym))
                    || refs
                        .type_refs
                        .iter()
                        .any(|(c, s)| c == crate_name && (s == sym || split_mod_and_leaf(s).1 == sym))
                    || refs
                        .called_fns
                        .iter()
                        .any(|(c, s)| c == crate_name && (s == sym || split_mod_and_leaf(s).1 == sym))
                    || (has_glob
                        && (refs.bare_idents.contains(sym) || refs.bare_calls.contains(sym)))
            };
            if matched {
                used.insert(sym.to_string());
            }
        }
        if used.len() == symbols.len() {
            break;
        }
    }
    Ok(used)
}

/// Scans `crates/l2-c4-rules-core/src/` for all `pub fn` items AND scans all non-test
/// oracle modules under `crates/l2-base-c4-verifier/src/oracles/` for every referenced
/// Layer-1 core `pub fn`, `pub const`/`pub static`, or `Type::method`, verifying each is
/// transitively reachable via actual call sites from Layer-1 non-test, non-bot
/// `crates/l2-server/src/` code (excluding `game_server/bots/`, `#[cfg(feature = "bots")]`,
/// `#[cfg_attr(not(feature = "bots"), allow(dead_code))]`, bot crates, `l2-c4-conformance`,
/// and `l2-base-c4-verifier`).
pub fn scan_unwired_rules_core(repo_root: &Path) -> UnwiredRulesScanResult {
    let rules_crate = "l2_c4_rules_core";
    let server_dir = repo_root.join("crates").join("l2-server").join("src");
    let oracles_dir = repo_root
        .join("crates")
        .join("l2-base-c4-verifier")
        .join("src")
        .join("oracles");

    let mut server_files = Vec::new();
    if let Err(err) = collect_rs_files(&server_dir, true, &mut server_files) {
        return empty_unwired_err(err);
    }

    let core_crates = match discover_layer1_core_crates(repo_root) {
        Ok(c) => c,
        Err(err) => return empty_unwired_err(err),
    };
    let known_crates: HashSet<String> = core_crates.iter().map(|(c, _)| c.clone()).collect();

    // 1. Parse and index all Layer-1 core crates using `syn`.
    let mut index = CrateIndex::new();
    for (crate_ident, src_dir) in &core_crates {
        let mut files = Vec::new();
        if let Err(err) = collect_rs_files(src_dir, true, &mut files) {
            return empty_unwired_err(err);
        }
        for path in &files {
            let raw = match fs::read_to_string(path) {
                Ok(s) => s,
                Err(e) => {
                    return empty_unwired_err(format!("Failed reading {}: {e}", path.display()));
                }
            };
            let parsed = match syn::parse_file(&raw) {
                Ok(f) => f,
                Err(e) => {
                    return empty_unwired_err(format!("Failed parsing {}: {e}", path.display()));
                }
            };
            let mod_path = file_mod_path(src_dir, path);
            let rel = path
                .strip_prefix(repo_root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            index_core_items(
                &parsed.items,
                &raw,
                &rel,
                crate_ident,
                &mod_path,
                &known_crates,
                &[],
                &[],
                &mut index,
            );
        }
    }

    // 2. Build call graph edges `(caller_crate, caller_key) -> (callee_crate, callee_key)`.
    let mut call_edges: HashMap<(String, String), Vec<(String, String)>> = HashMap::new();
    for rec in &index.fn_records {
        let caller = (rec.crate_ident.clone(), rec.caller_key.clone());
        let callees = resolve_refs_to_nodes(
            &rec.refs,
            &index,
            Some(&rec.crate_ident),
            Some(&rec.mod_path),
            Some(&rec.caller_key),
            Some(&known_crates),
        );
        call_edges.entry(caller).or_default().extend(callees);
    }

    // 3. Seed BFS strictly from Layer-1 non-test, non-bot `crates/l2-server/src/`.
    let mut queue: VecDeque<(String, String)> = VecDeque::new();
    let mut visited: HashSet<(String, String)> = HashSet::new();
    let push_node = |node: (String, String),
                     q: &mut VecDeque<(String, String)>,
                     v: &mut HashSet<(String, String)>| {
        if v.insert(node.clone()) {
            q.push_back(node);
        }
    };

    let mut server_reexports: HashMap<(String, String), Vec<(String, String)>> = HashMap::new();
    let mut server_glob_reexports: HashMap<(String, String), Vec<(String, String)>> =
        HashMap::new();
    let mut server_refs_list: Vec<AstRefs> = Vec::with_capacity(server_files.len());
    for path in &server_files {
        let raw = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                return empty_unwired_err(format!("Failed reading {}: {e}", path.display()));
            }
        };
        let parsed = match syn::parse_file(&raw) {
            Ok(f) => f,
            Err(e) => {
                return empty_unwired_err(format!("Failed parsing {}: {e}", path.display()));
            }
        };
        let mod_path = file_mod_path(&server_dir, path);
        collect_server_reexports(
            &parsed.items,
            &mod_path,
            &known_crates,
            &mut server_reexports,
            &mut server_glob_reexports,
        );
        let mut refs = AstRefs::default();
        collect_non_core_refs(
            &parsed.items,
            "l2_server",
            &mod_path,
            &known_crates,
            true,
            &[],
            &[],
            &mut refs,
        );
        server_refs_list.push(refs);
    }
    for refs in &server_refs_list {
        let expanded = expand_server_refs(
            refs,
            &known_crates,
            &server_reexports,
            &server_glob_reexports,
        );
        for node in resolve_refs_to_nodes(&expanded, &index, None, None, None, Some(&known_crates))
        {
            push_node(node, &mut queue, &mut visited);
        }
    }

    // 4. BFS closure over explicit + module-scoped glob re-exports and call edges.
    while let Some(node) = queue.pop_front() {
        for target in index.expand_reexports(&node) {
            if index.is_defined_node(&target) {
                push_node(target, &mut queue, &mut visited);
            }
        }
        if let Some(callees) = call_edges.get(&node) {
            for callee in callees {
                push_node(callee.clone(), &mut queue, &mut visited);
            }
        }
    }

    // 5. Audit all declared `pub fn` items in `l2-c4-rules-core`.
    let total_pub_fns = index.declared_rules_fns.len();
    let mut wired_count = 0usize;
    let mut unwired = Vec::new();
    let mut unwired_keys: HashMap<(String, String), usize> = HashMap::new();
    for (name, file, line) in &index.declared_rules_fns {
        let key = (rules_crate.to_string(), name.clone());
        if visited.contains(&key) {
            wired_count += 1;
        } else {
            let (_, leaf) = split_mod_and_leaf(name);
            let called_internally = index
                .crate_internal_refs
                .get(rules_crate)
                .is_some_and(|s| s.contains(leaf));
            let idx = unwired.len();
            unwired.push(UnwiredRuleFn {
                crate_name: rules_crate.replace('_', "-"),
                name: name.clone(),
                file: file.clone(),
                line: *line,
                called_internally,
                referenced_by: Vec::new(),
            });
            unwired_keys.insert(key, idx);
        }
    }

    // 6. Audit ALL domain functions, consts/statics, and `Type::method` calls referenced
    // from non-test oracle files in `crates/l2-base-c4-verifier/src/oracles/`.
    let mut oracle_ref_sources: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    let oracle_crates: HashSet<String> = known_crates
        .iter()
        .filter(|c| c.as_str() != "l2_c4_protocol")
        .cloned()
        .collect();
    if oracles_dir.is_dir() {
        let mut oracle_files = Vec::new();
        if let Err(err) = collect_rs_files(&oracles_dir, true, &mut oracle_files) {
            return empty_unwired_err(err);
        }
        for path in &oracle_files {
            let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if matches!(fname, "mod.rs" | "ast_wiring.rs") {
                continue;
            }
            let raw = match fs::read_to_string(path) {
                Ok(s) => s,
                Err(e) => {
                    return empty_unwired_err(format!("Failed reading {}: {e}", path.display()));
                }
            };
            let parsed = match syn::parse_file(&raw) {
                Ok(f) => f,
                Err(e) => {
                    return empty_unwired_err(format!("Failed parsing {}: {e}", path.display()));
                }
            };
            let mut item_refs = Vec::new();
            collect_non_core_item_refs(
                &parsed.items,
                "l2_base_c4_verifier",
                "",
                &oracle_crates,
                false,
                &[],
                &[],
                &mut item_refs,
            );
            for refs in &item_refs {
                for (c, sym) in refs.called_fns.iter().chain(refs.ident_refs.iter()) {
                    if !oracle_crates.contains(c) {
                        continue;
                    }
                    let node = (c.clone(), sym.clone());
                    if index.resolve_symbol_location(&node).is_some() {
                        let (is_free, is_const) = index.resolves_to_free_fn(&node);
                        if !is_free || is_const || refs.called_fns.contains(&node) {
                            oracle_ref_sources
                                .entry(node)
                                .or_default()
                                .insert(fname.to_string());
                        }
                    }
                }
                for (c, ty, m) in &refs.assoc_calls {
                    if !oracle_crates.contains(c) {
                        continue;
                    }
                    for (tcrate, tkey) in index.resolve_type_targets(&(c.clone(), ty.clone())) {
                        if index
                            .type_methods
                            .get(&tcrate)
                            .and_then(|tm| tm.get(&tkey))
                            .is_some_and(|ms| ms.contains(m))
                        {
                            oracle_ref_sources
                                .entry((tcrate, fn_node_key(m, Some(&tkey))))
                                .or_default()
                                .insert(fname.to_string());
                        }
                    }
                }
                for (c, tsym) in &refs.type_refs {
                    if !oracle_crates.contains(c) {
                        continue;
                    }
                    for (tcrate, tkey) in index.resolve_type_targets(&(c.clone(), tsym.clone())) {
                        if let Some(methods) = index
                            .type_instance_methods
                            .get(&tcrate)
                            .and_then(|tm| tm.get(&tkey))
                        {
                            for m in methods {
                                if refs.method_calls.contains(m) {
                                    oracle_ref_sources
                                        .entry((tcrate.clone(), fn_node_key(m, Some(&tkey))))
                                        .or_default()
                                        .insert(fname.to_string());
                                }
                            }
                        }
                    }
                }
                for g in &refs.globs {
                    if !oracle_crates.contains(&g.crate_ident) {
                        continue;
                    }
                    if let Some(defs) = index.defined_free_fns.get(&g.crate_ident) {
                        for d in defs {
                            let (dmod, leaf) = split_mod_and_leaf(d);
                            if dmod == g.mod_path && refs.bare_calls.contains(leaf) {
                                oracle_ref_sources
                                    .entry((g.crate_ident.clone(), d.clone()))
                                    .or_default()
                                    .insert(fname.to_string());
                            }
                        }
                    }
                    if let Some(cdefs) = index.defined_consts.get(&g.crate_ident) {
                        for c in cdefs {
                            let (cmod, leaf) = split_mod_and_leaf(c);
                            if cmod == g.mod_path && refs.bare_idents.contains(leaf) {
                                oracle_ref_sources
                                    .entry((g.crate_ident.clone(), c.clone()))
                                    .or_default()
                                    .insert(fname.to_string());
                            }
                        }
                    }
                }
            }
        }
    }

    let mut oracle_refs_checked = 0usize;
    let mut oracle_refs_wired = 0usize;
    for (node, sources) in oracle_ref_sources {
        let Some((decl_crate, decl_sym, decl_file, decl_line)) =
            index.resolve_symbol_location(&node)
        else {
            continue;
        };
        oracle_refs_checked += 1;
        let is_wired = index.is_reachable_via_reexport(&node, &visited)
            || visited.contains(&(decl_crate.clone(), decl_sym.clone()));
        if is_wired {
            oracle_refs_wired += 1;
            continue;
        }
        let canon_key = (decl_crate.clone(), decl_sym.clone());
        let src_list: Vec<String> = sources.into_iter().collect();
        if let Some(&idx) = unwired_keys.get(&canon_key) {
            unwired[idx].referenced_by = src_list;
        } else {
            let (_, leaf) = split_mod_and_leaf(&decl_sym);
            let called_internally = index
                .crate_internal_refs
                .get(&decl_crate)
                .is_some_and(|s| s.contains(leaf));
            let idx = unwired.len();
            unwired.push(UnwiredRuleFn {
                crate_name: decl_crate.replace('_', "-"),
                name: decl_sym,
                file: decl_file,
                line: decl_line,
                called_internally,
                referenced_by: src_list,
            });
            unwired_keys.insert(canon_key, idx);
        }
    }

    unwired.sort_by(|a, b| {
        a.crate_name
            .cmp(&b.crate_name)
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.name.cmp(&b.name))
    });
    UnwiredRulesScanResult {
        ok: unwired.is_empty(),
        total_pub_fns,
        wired_count,
        oracle_refs_checked,
        oracle_refs_wired,
        unwired,
        verification_note: STATIC_WIRING_NOTE.to_string(),
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extract_for_test(src: &str, crate_name: &str) -> AstRefs {
        let parsed = syn::parse_file(src).expect("valid Rust fixture");
        let mut known = HashSet::new();
        known.insert("l2_clan_core".to_string());
        known.insert("l2_siege_core".to_string());
        known.insert("l2_hot_combat_core".to_string());
        known.insert(crate_name.to_string());
        let mut refs = AstRefs::default();
        collect_non_core_refs(
            &parsed.items,
            "l2_server",
            "",
            &known,
            true,
            &[],
            &[],
            &mut refs,
        );
        refs
    }

    #[test]
    fn ast_extract_distinguishes_used_unused_and_dead_refs() {
        let src = r#"
            use l2_clan_core::lifecycle::{used_fn, unused_fn};
            use l2_clan_core::MyEnum as E;
            use l2_siege_core::seven_signs::{self as ssq_core};
            use l2_siege_core::tax::*;
            pub fn run() {
                let _ = used_fn();
                let _ = glob_called();
                let _ = E::Variant;
                let _ = ssq_core::aliased_fn();
                let _ = l2_clan_core::clan_hall::qualified_fn();
                let _ = l2_clan_core::dead_ref;
                let _ = (l2_clan_core::tuple_dead_a, l2_clan_core::tuple_dead_b);
            }
        "#;
        let refs = extract_for_test(src, "l2_clan_core");
        assert!(refs
            .called_fns
            .contains(&("l2_clan_core".to_string(), "lifecycle::used_fn".to_string())));
        assert!(refs.called_fns.contains(&(
            "l2_clan_core".to_string(),
            "clan_hall::qualified_fn".to_string()
        )));
        assert!(!refs.ident_refs.contains(&(
            "l2_clan_core".to_string(),
            "lifecycle::unused_fn".to_string()
        )));
        assert!(!refs
            .called_fns
            .contains(&("l2_clan_core".to_string(), "dead_ref".to_string())));
        assert!(!refs
            .called_fns
            .contains(&("l2_clan_core".to_string(), "tuple_dead_a".to_string())));
        assert!(!refs
            .called_fns
            .contains(&("l2_clan_core".to_string(), "tuple_dead_b".to_string())));
        assert!(refs.globs.iter().any(|g| g.crate_ident == "l2_siege_core" && g.mod_path == "tax"));
        assert!(refs.called_fns.contains(&(
            "l2_siege_core".to_string(),
            "seven_signs::aliased_fn".to_string()
        )));
        assert!(refs.bare_calls.contains("glob_called"));
        assert!(!refs.bare_idents.contains("unused_fn"));
    }

    #[test]
    fn ast_extract_tracks_qualified_type_assoc_fn_and_method() {
        let src = r#"
            pub fn probe() {
                let mut m = l2_hot_combat_core::effects::EffectStatModifiers::default();
                m.apply_stat("x", 1.0);
            }
        "#;
        let refs = extract_for_test(src, "l2_hot_combat_core");
        assert!(refs.type_refs.contains(&(
            "l2_hot_combat_core".to_string(),
            "effects::EffectStatModifiers".to_string()
        )));
        assert!(refs.assoc_calls.contains(&(
            "l2_hot_combat_core".to_string(),
            "effects::EffectStatModifiers".to_string(),
            "default".to_string()
        )));
        assert!(refs.method_calls.contains("apply_stat"));
    }

    #[test]
    fn ast_cfg_boolean_algebra_and_bots_stripping() {
        let src = r#"
            #[cfg(feature = "bots")]
            fn only_bots() { let _ = l2_clan_core::bot_fn(); }
            #[cfg_attr(not(feature = "bots"), allow(dead_code))]
            fn allow_dead_helper() { let _ = l2_clan_core::helper_fn(); }
            #[cfg(not(feature = "bots"))]
            fn base_only() { let _ = l2_clan_core::base_fn(); }
            #[cfg(all(any(feature = "bots", test), unix))]
            fn dropped_when_bots_stripped() { let _ = l2_clan_core::dropped_fn(); }
            #[cfg(any(test, unix))]
            fn kept_any_unix() { let _ = l2_clan_core::kept_fn(); }
        "#;
        let refs = extract_for_test(src, "l2_clan_core");
        assert!(refs
            .called_fns
            .contains(&("l2_clan_core".to_string(), "base_fn".to_string())));
        assert!(refs
            .called_fns
            .contains(&("l2_clan_core".to_string(), "kept_fn".to_string())));
        assert!(!refs
            .called_fns
            .contains(&("l2_clan_core".to_string(), "bot_fn".to_string())));
        assert!(!refs
            .called_fns
            .contains(&("l2_clan_core".to_string(), "helper_fn".to_string())));
        assert!(!refs
            .called_fns
            .contains(&("l2_clan_core".to_string(), "dropped_fn".to_string())));
    }

    #[test]
    fn ast_block_glob_does_not_leak_and_bare_method_ref_rejected() {
        let src = r#"
            pub fn probe() {
                {
                    use l2_siege_core::inner::*;
                    let _ = inside_glob();
                }
                let _ = l2_siege_core::MyType::dead_method;
                let _ = l2_siege_core::MyType::live_method();
            }
        "#;
        let refs = extract_for_test(src, "l2_siege_core");
        // Block-local glob MUST be truncated on block exit (no leak to file scope).
        assert!(!refs
            .globs
            .iter()
            .any(|g| g.crate_ident == "l2_siege_core" && g.mod_path == "inner"));
        // Called assoc fn IS tracked; bare uncalled Type::dead_method MUST NOT enter called_fns or assoc_calls.
        assert!(refs.assoc_calls.contains(&(
            "l2_siege_core".to_string(),
            "MyType".to_string(),
            "live_method".to_string()
        )));
        assert!(!refs.assoc_calls.contains(&(
            "l2_siege_core".to_string(),
            "MyType".to_string(),
            "dead_method".to_string()
        )));
        assert!(!refs
            .called_fns
            .contains(&("l2_siege_core".to_string(), "MyType::dead_method".to_string())));
    }

    #[test]
    fn ast_tracks_once_lock_get_or_init_fn_path_and_rejects_bare_ref() {
        let src = r#"
            use std::sync::OnceLock;
            static CACHE: OnceLock<i32> = OnceLock::new();
            pub fn init_val() -> i32 { l2_clan_core::via_init() }
            pub fn run() -> i32 {
                let _ = l2_clan_core::not_called;
                *CACHE.get_or_init(init_val)
            }
        "#;
        let refs = extract_for_test(src, "l2_clan_core");
        assert!(refs.bare_calls.contains("init_val"));
        assert!(!refs.bare_calls.contains("not_called"));
        assert!(!refs
            .called_fns
            .contains(&("l2_clan_core".to_string(), "not_called".to_string())));
    }

    #[test]
    fn ast_tracks_server_pub_super_reexports_and_separates_impl_methods() {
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
        let base = std::env::temp_dir().join(format!(
            "l2-ast-wiring-v5a-{}-{nonce}",
            std::process::id()
        ));
        let _guard = TempGuard(base.clone());
        let rules_dir = base.join("crates/l2-c4-rules-core/src");
        let core_dir = base.join("crates/l2-quest-core/src");
        let server_dir = base.join("crates/l2-server/src/game_server");
        let oracle_dir = base.join("crates/l2-base-c4-verifier/src/oracles");
        for d in [&rules_dir, &core_dir, &server_dir, &oracle_dir] {
            fs::create_dir_all(d).expect("mkdir");
        }
        fs::write(rules_dir.join("lib.rs"), "").expect("write rules");
        fs::write(
            core_dir.join("lib.rs"),
            "pub const WIRED_C: u64 = 1;\n\
             pub const DEAD_C: u64 = 2;\n\
             pub fn wired_f() -> u64 { 3 }\n\
             pub fn dead_f() -> u64 { 4 }\n\
             fn build_defs() -> u64 { wired_via_init() }\n\
             pub fn wired_via_init() -> u64 { 5 }\n\
             pub fn defs() -> u64 { static X: std::sync::OnceLock<u64> = std::sync::OnceLock::new(); *X.get_or_init(build_defs) }\n\
             pub struct QuestStatus;\n\
             impl QuestStatus {\n\
               pub fn parse(_s: &str) -> u64 { 1 }\n\
               pub fn as_str(&self) -> &'static str { \"a\" }\n\
             }\n\
             pub enum StageType { A }\n\
             impl StageType {\n\
               pub fn parse(_s: &str) -> u64 { 2 }\n\
               pub fn as_str(&self) -> &'static str { \"b\" }\n\
             }\n",
        )
        .expect("write core");
        fs::write(
            base.join("crates/l2-server/src/lib.rs"),
            "mod game_server;\n",
        )
        .expect("write server lib");
        fs::write(
            server_dir.join("mod.rs"),
            "mod helper;\nmod consumer;\npub fn boot() -> u64 { consumer::run() }\n",
        )
        .expect("write server mod");
        fs::write(
            server_dir.join("helper.rs"),
            "pub(super) use l2_quest_core::{WIRED_C, DEAD_C, wired_f, dead_f};\n",
        )
        .expect("write helper");
        fs::write(
            server_dir.join("consumer.rs"),
            "use super::helper::{WIRED_C, wired_f, dead_f};\n\
             pub fn run() -> u64 {\n\
               let _ = dead_f;\n\
               WIRED_C + wired_f() + l2_quest_core::defs()\n\
             }\n",
        )
        .expect("write consumer");
        fs::write(
            oracle_dir.join("sample.rs"),
            "use l2_quest_core::{WIRED_C, DEAD_C, wired_f, dead_f, wired_via_init, StageType};\n\
             pub fn check_a() -> u64 {\n\
               let _ = StageType::A;\n\
               let _ = \"1\".parse::<u64>();\n\
               WIRED_C + DEAD_C + wired_f() + dead_f() + wired_via_init()\n\
             }\n\
             pub fn check_b(s: String) -> &'static str {\n\
               let _ = s.as_str();\n\
               \"ok\"\n\
             }\n",
        )
        .expect("write oracle");

        let res = scan_unwired_rules_core(&base);
        assert!(res.error.is_none(), "unexpected error: {:?}", res.error);
        let unwired: Vec<&str> = res.unwired.iter().map(|u| u.name.as_str()).collect();
        assert!(!unwired.contains(&"WIRED_C"), "WIRED_C falsely unwired: {unwired:?}");
        assert!(!unwired.contains(&"wired_f"), "wired_f falsely unwired: {unwired:?}");
        assert!(!unwired.contains(&"wired_via_init"), "wired_via_init falsely unwired: {unwired:?}");
        assert!(unwired.contains(&"DEAD_C"), "DEAD_C must stay unwired: {unwired:?}");
        assert!(unwired.contains(&"dead_f"), "dead_f must stay unwired: {unwired:?}");
        assert!(
            !unwired.contains(&"StageType::parse"),
            "static StageType::parse falsely matched str::parse(): {unwired:?}"
        );
        assert!(
            !unwired.contains(&"StageType::as_str"),
            "StageType::as_str falsely cross-matched check_b's s.as_str(): {unwired:?}"
        );
    }

    #[test]
    fn ast_tracks_self_assoc_calls_in_impl_and_trait_impl_blocks() {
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
        let base = std::env::temp_dir().join(format!(
            "l2-ast-wiring-self-{}-{nonce}",
            std::process::id()
        ));
        let _guard = TempGuard(base.clone());
        let rules_dir = base.join("crates/l2-c4-rules-core/src");
        let core_dir = base.join("crates/l2-stat-core/src");
        let hot_dir = base.join("crates/l2-hot-world-core/src");
        let server_dir = base.join("crates/l2-server/src");
        let oracle_dir = base.join("crates/l2-base-c4-verifier/src/oracles");
        for d in [&rules_dir, &core_dir, &hot_dir, &server_dir, &oracle_dir] {
            fs::create_dir_all(d).expect("mkdir");
        }
        fs::write(rules_dir.join("lib.rs"), "").expect("write rules");
        fs::write(
            core_dir.join("lib.rs"),
            "pub fn via_self() -> f64 { 1.5 }\n\
             pub fn via_trait_self() -> f64 { 1.1 }\n\
             pub fn dead_via_self() -> f64 { 0.7 }\n",
        )
        .expect("write stat core");
        fs::write(
            hot_dir.join("lib.rs"),
            "pub trait Stepper { fn run(&self) -> f64; }\n\
             pub struct HotGrid;\n\
             impl HotGrid {\n\
               pub fn step(&self) -> f64 {\n\
                 fn inner() -> f64 { Self::dead_helper() }\n\
                 let _ = inner;\n\
                 Self::live_helper()\n\
               }\n\
               fn live_helper() -> f64 { l2_stat_core::via_self() }\n\
               fn dead_helper() -> f64 { l2_stat_core::dead_via_self() }\n\
               fn trait_helper() -> f64 { l2_stat_core::via_trait_self() }\n\
             }\n\
             impl Stepper for HotGrid {\n\
               fn run(&self) -> f64 { Self::trait_helper() }\n\
             }\n",
        )
        .expect("write hot world core");
        fs::write(
            server_dir.join("lib.rs"),
            "use l2_hot_world_core::{HotGrid, Stepper};\n\
             pub fn boot(g: &HotGrid) -> f64 { g.step() + g.run() }\n",
        )
        .expect("write server");
        fs::write(
            oracle_dir.join("sample.rs"),
            "pub fn check() -> f64 {\n\
               l2_stat_core::via_self() + l2_stat_core::via_trait_self() + l2_stat_core::dead_via_self()\n\
             }\n",
        )
        .expect("write oracle");

        let res = scan_unwired_rules_core(&base);
        assert!(res.error.is_none(), "unexpected error: {:?}", res.error);
        let unwired: Vec<&str> = res.unwired.iter().map(|u| u.name.as_str()).collect();
        assert!(!unwired.contains(&"via_self"), "via_self falsely unwired: {unwired:?}");
        assert!(
            !unwired.contains(&"via_trait_self"),
            "via_trait_self falsely unwired: {unwired:?}"
        );
        assert!(
            unwired.contains(&"dead_via_self"),
            "dead_via_self must stay unwired: {unwired:?}"
        );
    }
}
