#![forbid(unsafe_code)]
//! Native Rust port of `verification/c4/gen-depth-matrix.mjs`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use super::{escape_md, format_js_json, is_dec_id, is_issue_url, read_ordered_json, write_text, OVal};

const SHARDS: [&str; 9] = ["D1", "D2", "D3a", "D3b", "D4", "D5", "D6", "D7", "D8"];
const LEVELS: [&str; 5] = ["A", "B", "C", "D", "E"];
const PRIORITIES: [&str; 3] = ["P1", "P2", "P3"];
const FORMALIZABILITY: [&str; 6] = [
    "exact",
    "f64-rational-rounding",
    "rng-roll",
    "data-schema",
    "state-pipeline",
    "external-out-of-scope",
];
const ENTRY_KEYS: [&str; 8] = [
    "formalizability",
    "targetLevel",
    "currentLevel",
    "priority",
    "owner",
    "justification",
    "limit",
    "approvalRef",
];
const PLACEHOLDERS: [&str; 10] = [
    "",
    "unassigned",
    "tbd",
    "unknown",
    "none",
    "n/a",
    "na",
    "todo",
    "?",
    " ",
];
const LIMIT_REQUIRED_LEVELS: [&str; 3] = ["B", "C", "D"];

fn shard_domain(shard: &str) -> &'static str {
    match shard {
        "D1" => "D1",
        "D2" => "D2",
        "D3a" | "D3b" => "D3",
        "D4" => "D4",
        "D5" => "D5",
        "D6" => "D6",
        "D7" => "D7",
        "D8" => "D8",
        _ => "",
    }
}

fn target_by_formalizability(f: &str) -> &'static [&'static str] {
    match f {
        "exact" | "state-pipeline" => &["A", "B"],
        "f64-rational-rounding" | "rng-roll" => &["C"],
        "data-schema" => &["D"],
        "external-out-of-scope" => &["E", "B"],
        _ => &[],
    }
}

fn taxonomy_meta(lvl: &str) -> (&'static str, &'static [&'static str], &'static str) {
    match lvl {
        "A" => (
            "proven-full",
            &["proven"],
            "Exact/deterministic semantics: Lean definition plus theorems establish full functional correspondence to the C4 rule (spec, identity, known value, rounding and edge cases) with an explicit scope.",
        ),
        "B" => (
            "proven-component",
            &["proven", "proven-component", "modeled-invariant"],
            "Only invariants, properties or part of the function are proven; the ceiling is stated explicitly in limit. Upgrade to A where tractable, otherwise record why B is the ceiling.",
        ),
        "C" => (
            "math-model",
            &["math-model"],
            "f64/continuous/RNG rule: exact-rational or abstract mathematical model with proven bounds, monotonicity, rounding, clamp and known-value properties. Bit-exact double/RNG behaviour stays tested-only under oracle vectors and is never claimed as proven; limit records what remains vector-pinned.",
        ),
        "D" => (
            "data-invariant",
            &["data-invariant"],
            "Data/record/content rule: Lean schema or integrity predicates with proven invariants plus data-audit evidence; individual data rows are not formalized (recorded in limit).",
        ),
        "E" => (
            "vector-only/out-of-scope",
            &["not-applicable"],
            "No Lean model by explicit approval (DEC or issue): external schedules/scripts, RNG stream, unpinned authority or another unformalizable boundary. Requires approvalRef.",
        ),
        _ => ("", &[], ""),
    }
}

fn formalizability_def(f: &str) -> &'static str {
    match f {
        "exact" => "Deterministic integer/rational/state/predicate semantics; target A (full) or B (component with justification).",
        "f64-rational-rounding" => "Floating-point, continuous or rounding arithmetic; target C (rational/abstract math model + invariants; f64 pinned by vectors).",
        "rng-roll" => "RNG-driven selection/roll rules; model roll semantics, ranges, caps and tie conventions (never the PRNG stream); target C.",
        "data-schema" => "Reference data, record or content integrity rules; target D (Lean predicate/schema + data-audit evidence).",
        "state-pipeline" => "State-machine, context, interaction or pipeline semantics; target A (full) or B (component/parameterised model with explicit limit).",
        "external-out-of-scope" => "External scripts/schedules or unpinned authority boundary; target E with approvalRef, or B with an explicit limit when a meaningful parameterised abstract model exists.",
        _ => "",
    }
}

fn is_text(v: Option<&OVal>) -> bool {
    v.and_then(OVal::as_str).is_some_and(|s| !s.trim().is_empty())
}

fn is_placeholder(v: Option<&OVal>) -> bool {
    let Some(s) = v.and_then(OVal::as_str) else {
        return true;
    };
    let t = s.trim().to_ascii_lowercase();
    t.is_empty()
        || PLACEHOLDERS.contains(&t.as_str())
        || t.starts_with("tbd")
        || t.starts_with("unassigned")
}

fn is_approval_ref(v: Option<&OVal>) -> bool {
    v.and_then(OVal::as_str)
        .is_some_and(|s| !s.trim().is_empty() && (is_issue_url(s) || is_dec_id(s)))
}

#[derive(Clone, Debug)]
pub struct DepthMatrixResult {
    pub ok: bool,
    pub summary: String,
    pub errors: Vec<String>,
    pub drift: Vec<String>,
}

#[derive(Clone)]
struct Annotation<'a> {
    shard: &'static str,
    entry: &'a OVal,
}

fn derive_current_level(
    rule: &OVal,
    entry: &OVal,
    where_str: &str,
    errors: &mut Vec<String>,
) -> Option<&'static str> {
    let st = rule.get("leanStatus").and_then(OVal::as_str).unwrap_or("");
    let st_display = rule
        .get("leanStatus")
        .map(OVal::js_to_string)
        .unwrap_or_else(|| "undefined".to_string());
    let proven_like = ["proven", "proven-component", "modeled-invariant"];
    let derived = match st {
        "not-modeled" => None,
        "not-applicable" => Some("E"),
        "math-model" => Some("C"),
        "data-invariant" => Some("D"),
        s if proven_like.contains(&s) => Some("B"),
        _ => None,
    };
    let Some(raw_lvl) = entry.get("currentLevel") else {
        return derived;
    };
    if raw_lvl.is_null() {
        if st != "not-modeled" {
            errors.push(format!(
                "{where_str}: currentLevel null requires leanStatus not-modeled (got {st_display})"
            ));
        }
        return None;
    }
    match raw_lvl.as_str() {
        Some("A") => {
            if st != "proven" {
                errors.push(format!(
                    "{where_str}: currentLevel A requires leanStatus proven (got {st_display})"
                ));
            }
            Some("A")
        }
        Some("B") => {
            if !proven_like.contains(&st) {
                errors.push(format!(
                    "{where_str}: currentLevel B requires leanStatus proven/proven-component/modeled-invariant (got {st_display})"
                ));
            }
            Some("B")
        }
        Some("C") => {
            if st != "math-model" {
                errors.push(format!(
                    "{where_str}: currentLevel C requires leanStatus math-model (got {st_display})"
                ));
            }
            Some("C")
        }
        Some("D") => {
            if st != "data-invariant" {
                errors.push(format!(
                    "{where_str}: currentLevel D requires leanStatus data-invariant (got {st_display})"
                ));
            }
            Some("D")
        }
        Some("E") => {
            if st != "not-applicable" {
                errors.push(format!(
                    "{where_str}: currentLevel E requires leanStatus not-applicable (got {st_display})"
                ));
            }
            Some("E")
        }
        _ => derived,
    }
}

fn render_markdown(matrix: &OVal) -> String {
    let mut lines: Vec<String> = Vec::new();
    let get_str = |obj: &OVal, k: &str| obj.get(k).map(OVal::js_to_string).unwrap_or_default();
    let get_i64 = |obj: &OVal, k: &str| obj.get(k).and_then(OVal::as_i64).unwrap_or(0);

    lines.push("# C4 Lean Formalization Depth Matrix (Reference Model v2.0)".to_string());
    lines.push(String::new());
    lines.push(
        "> Generated from `rule-registry.json` plus `verification/c4/depth/*.json` by `verification/c4/gen-depth-matrix.mjs --write`. Do not hand-edit; `--check` fails when this file or `lean-depth-matrix.json` is out of sync."
            .to_string(),
    );
    lines.push(String::new());
    let baseline = matrix.get("baseline").unwrap_or(&OVal::Null);
    lines.push(format!(
        "Schema version: {} - Generated: {} - Registry: `{}` - Coverage matrix: `{}` - Baseline commit: `{}`",
        get_i64(matrix, "schemaVersion"),
        get_str(matrix, "generated"),
        get_str(matrix, "registry"),
        get_str(matrix, "coverageMatrix"),
        get_str(baseline, "worktreeCommit")
    ));
    lines.push(String::new());
    lines.push("## Depth taxonomy (A-E)".to_string());
    lines.push(String::new());
    lines.push("| Level | Name | leanStatus | Definition |".to_string());
    lines.push("| --- | --- | --- | --- |".to_string());
    let tax = matrix.get("taxonomy").unwrap_or(&OVal::Null);
    for lvl in LEVELS {
        let t = tax.get(lvl).unwrap_or(&OVal::Null);
        let statuses = t
            .get("leanStatus")
            .and_then(OVal::as_arr)
            .map(|arr| {
                arr.iter()
                    .map(|s| format!("`{}`", s.js_to_string()))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        lines.push(format!(
            "| {lvl} | {} | {statuses} | {} |",
            get_str(t, "name"),
            escape_md(&get_str(t, "summary"))
        ));
    }
    lines.push(String::new());
    let f_defs = matrix
        .get("formalizability")
        .and_then(OVal::as_obj)
        .map(|entries| {
            entries
                .iter()
                .map(|(k, v)| format!("`{k}` - {}", v.js_to_string()))
                .collect::<Vec<_>>()
                .join("; ")
        })
        .unwrap_or_default();
    lines.push(format!("Formalizability categories: {f_defs}."));
    lines.push(String::new());
    lines.push("## Summary".to_string());
    lines.push(String::new());
    let comp = matrix.get("completion").unwrap_or(&OVal::Null);
    let total = get_i64(comp, "totalRules");
    lines.push(format!(
        "- Rules in depth matrix: **{total}** (of {total} registry rules)"
    ));
    lines.push(format!(
        "- Not modeled (current level none): **{}**",
        get_i64(comp, "rulesNotModeled")
    ));
    lines.push(format!(
        "- Rules below target level: **{}**",
        get_i64(comp, "rulesBelowTarget")
    ));
    lines.push(format!(
        "- Rules with missing evidence for the claimed level: **{}**",
        get_i64(comp, "rulesWithMissingEvidence")
    ));
    let full = comp
        .get("fullClosure")
        .and_then(OVal::as_bool)
        .unwrap_or(false);
    lines.push(format!(
        "- Full depth closure: **{}**",
        if full { "yes" } else { "no" }
    ));
    lines.push(String::new());
    let summary = matrix.get("summary").unwrap_or(&OVal::Null);
    let by_cur = summary.get("byCurrentLevel").unwrap_or(&OVal::Null);
    lines.push("### Current level distribution".to_string());
    lines.push(String::new());
    lines.push("| Level | Name | Rules |".to_string());
    lines.push("| --- | --- | --- |".to_string());
    for lvl in ["none", "A", "B", "C", "D", "E"] {
        let name = if lvl == "none" {
            "not-modeled".to_string()
        } else {
            get_str(tax.get(lvl).unwrap_or(&OVal::Null), "name")
        };
        lines.push(format!("| {lvl} | {name} | {} |", get_i64(by_cur, lvl)));
    }
    lines.push(String::new());
    let by_tgt = summary.get("byTargetLevel").unwrap_or(&OVal::Null);
    lines.push("### Target level distribution".to_string());
    lines.push(String::new());
    lines.push("| Level | Name | Rules |".to_string());
    lines.push("| --- | --- | --- |".to_string());
    for lvl in LEVELS {
        let name = get_str(tax.get(lvl).unwrap_or(&OVal::Null), "name");
        lines.push(format!("| {lvl} | {name} | {} |", get_i64(by_tgt, lvl)));
    }
    lines.push(String::new());
    lines.push("### Rules by domain and current level".to_string());
    lines.push(String::new());
    lines.push("| Domain | Rules | A | B | C | D | E | none |".to_string());
    lines.push("| --- | --- | --- | --- | --- | --- | --- | --- |".to_string());
    let mut domains: Vec<String> = summary
        .get("byDomain")
        .and_then(OVal::as_obj)
        .map(|entries| entries.iter().map(|(k, _)| k.clone()).collect())
        .unwrap_or_default();
    domains.sort();
    let by_domain = summary.get("byDomain").unwrap_or(&OVal::Null);
    for d in &domains {
        let row = by_domain.get(d).unwrap_or(&OVal::Null);
        let cur = row.get("current").unwrap_or(&OVal::Null);
        lines.push(format!(
            "| {d} | {} | {} | {} | {} | {} | {} | {} |",
            get_i64(row, "rules"),
            get_i64(cur, "A"),
            get_i64(cur, "B"),
            get_i64(cur, "C"),
            get_i64(cur, "D"),
            get_i64(cur, "E"),
            get_i64(cur, "none")
        ));
    }
    lines.push(String::new());
    lines.push("### Not-modeled rules by formalizability and target level".to_string());
    lines.push(String::new());
    lines.push("| Formalizability | Rules |".to_string());
    lines.push("| --- | --- |".to_string());
    let nm_f = summary
        .get("notModeledByFormalizability")
        .unwrap_or(&OVal::Null);
    for f in FORMALIZABILITY {
        lines.push(format!("| `{f}` | {} |", get_i64(nm_f, f)));
    }
    lines.push(String::new());
    lines.push("| Target level | Rules |".to_string());
    lines.push("| --- | --- |".to_string());
    let nm_t = summary.get("notModeledByTarget").unwrap_or(&OVal::Null);
    for lvl in LEVELS {
        lines.push(format!("| {lvl} | {} |", get_i64(nm_t, lvl)));
    }
    lines.push(String::new());
    lines.push("### Priority distribution".to_string());
    lines.push(String::new());
    lines.push("| Priority | Rules |".to_string());
    lines.push("| --- | --- |".to_string());
    let by_p = summary.get("byPriority").unwrap_or(&OVal::Null);
    for p in PRIORITIES {
        lines.push(format!("| {p} | {} |", get_i64(by_p, p)));
    }
    lines.push(String::new());
    lines.push("## Rules".to_string());
    lines.push(String::new());
    let rules = matrix.get("rules").and_then(OVal::as_arr).unwrap_or(&[]);
    for d in &domains {
        let row = by_domain.get(d).unwrap_or(&OVal::Null);
        lines.push(format!("### {d} ({} rules)", get_i64(row, "rules")));
        lines.push(String::new());
        lines.push(
            "| Rule | leanStatus | Current | Target | Formalizability | Priority | Owner | Justification / limit |"
                .to_string(),
        );
        lines.push("| --- | --- | --- | --- | --- | --- | --- | --- |".to_string());
        for r in rules.iter().filter(|x| get_str(x, "domain") == *d) {
            let mut note = escape_md(&get_str(r, "justification"));
            if let Some(lim) = r.get("limit").filter(|v| v.js_truthy()) {
                note.push_str(&format!(" **Limit:** {}", escape_md(&lim.js_to_string())));
            }
            if let Some(app) = r.get("approvalRef").filter(|v| v.js_truthy()) {
                note.push_str(&format!(
                    " **Approval:** {}",
                    escape_md(&app.js_to_string())
                ));
            }
            let cur_lbl = match r.get("currentLevel") {
                Some(OVal::Null) | None => "none".to_string(),
                Some(v) => v.js_to_string(),
            };
            lines.push(format!(
                "| `{}` | {} | {cur_lbl} | {} | {} | {} | {} | {note} |",
                get_str(r, "ruleId"),
                get_str(r, "currentLeanStatus"),
                get_str(r, "targetLevel"),
                get_str(r, "formalizability"),
                get_str(r, "priority"),
                escape_md(&get_str(r, "owner"))
            ));
        }
        lines.push(String::new());
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

pub fn run_depth_matrix(root: &Path, write_mode: bool) -> DepthMatrixResult {
    let here = root.join("verification").join("c4");
    let reg_path = here.join("rule-registry.json");
    let depth_dir = here.join("depth");
    let out_json = here.join("lean-depth-matrix.json");
    let out_md = here.join("lean-depth-matrix.md");

    let mut errors = Vec::new();
    let registry = match read_ordered_json(&reg_path) {
        Ok(v) => v,
        Err(e) => {
            return DepthMatrixResult {
                ok: false,
                summary: String::new(),
                errors: vec![format!("rule-registry.json missing rules ({e})")],
                drift: Vec::new(),
            };
        }
    };
    let Some(rules) = registry.get("rules").and_then(OVal::as_arr) else {
        return DepthMatrixResult {
            ok: false,
            summary: String::new(),
            errors: vec!["rule-registry.json missing rules".to_string()],
            drift: Vec::new(),
        };
    };
    let mut by_id: HashMap<&str, &OVal> = HashMap::new();
    for r in rules {
        if let Some(id) = r.get("id").and_then(OVal::as_str) {
            by_id.insert(id, r);
        }
    }

    let mut frags: Vec<(&'static str, OVal)> = Vec::new();
    for shard in SHARDS {
        let file = depth_dir.join(format!("{shard}.json"));
        if !file.exists() {
            errors.push(format!("depth/{shard}.json: missing shard fragment"));
            continue;
        }
        match read_ordered_json(&file) {
            Ok(v) => frags.push((shard, v)),
            Err(e) => errors.push(format!("depth/{shard}.json: cannot parse JSON ({e})")),
        }
    }

    let mut annotations: HashMap<&str, Annotation<'_>> = HashMap::new();
    for (shard, frag) in &frags {
        if !frag.is_obj() {
            continue;
        }
        if frag.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
            errors.push(format!("depth/{shard}.json: schemaVersion must be 1"));
        }
        if frag.get("shard").and_then(OVal::as_str) != Some(*shard) {
            errors.push(format!("depth/{shard}.json: shard field must be {shard}"));
        }
        if !is_text(frag.get("notes")) {
            errors.push(format!(
                "depth/{shard}.json: notes must be a non-empty string"
            ));
        }
        let Some(entries) = frag.get("rules").and_then(OVal::as_obj) else {
            errors.push(format!("depth/{shard}.json: rules must be an object"));
            continue;
        };
        for (rule_id, entry) in entries {
            let where_str = format!("depth/{shard}.json rule {rule_id}");
            let Some(rule) = by_id.get(rule_id.as_str()) else {
                errors.push(format!("{where_str}: unknown rule id"));
                continue;
            };
            if annotations.contains_key(rule_id.as_str()) {
                errors.push(format!(
                    "{where_str}: duplicate rule id (also in another shard)"
                ));
                continue;
            }
            let r_dom = rule.get("domain").and_then(OVal::as_str).unwrap_or("");
            if r_dom != shard_domain(shard) {
                errors.push(format!(
                    "{where_str}: rule domain {r_dom} does not match shard {shard} ({})",
                    shard_domain(shard)
                ));
            }
            let Some(entry_obj) = entry.as_obj() else {
                errors.push(format!("{where_str}: entry must be an object"));
                continue;
            };
            for (k, _) in entry_obj {
                if !ENTRY_KEYS.contains(&k.as_str()) {
                    errors.push(format!("{where_str}: unknown field {k}"));
                }
            }
            let f_val = entry
                .get("formalizability")
                .and_then(OVal::as_str)
                .unwrap_or("");
            let f_ok = FORMALIZABILITY.contains(&f_val);
            if !f_ok {
                let disp = entry
                    .get("formalizability")
                    .map(OVal::js_to_string)
                    .unwrap_or_else(|| "undefined".to_string());
                errors.push(format!(
                    "{where_str}: formalizability {disp} not in {}",
                    FORMALIZABILITY.join("|")
                ));
            }
            let t_val = entry
                .get("targetLevel")
                .and_then(OVal::as_str)
                .unwrap_or("");
            let t_ok = LEVELS.contains(&t_val);
            if !t_ok {
                let disp = entry
                    .get("targetLevel")
                    .map(OVal::js_to_string)
                    .unwrap_or_else(|| "undefined".to_string());
                errors.push(format!("{where_str}: targetLevel {disp} not in A-E"));
            }
            if f_ok && t_ok {
                let allowed = target_by_formalizability(f_val);
                if !allowed.contains(&t_val) {
                    errors.push(format!(
                        "{where_str}: formalizability {f_val} cannot target level {t_val} (allowed: {})",
                        allowed.join("/")
                    ));
                }
            }
            if LIMIT_REQUIRED_LEVELS.contains(&t_val) && is_placeholder(entry.get("limit")) {
                errors.push(format!(
                    "{where_str}: targetLevel {t_val} requires a non-empty limit recording the component/data/vector boundary"
                ));
            }
            if entry.has_key("limit") && is_placeholder(entry.get("limit")) {
                errors.push(format!(
                    "{where_str}: limit must be a concrete non-placeholder string"
                ));
            }
            let p_val = entry.get("priority").and_then(OVal::as_str).unwrap_or("");
            if !PRIORITIES.contains(&p_val) {
                let disp = entry
                    .get("priority")
                    .map(OVal::js_to_string)
                    .unwrap_or_else(|| "undefined".to_string());
                errors.push(format!(
                    "{where_str}: priority {disp} not in {}",
                    PRIORITIES.join("|")
                ));
            }
            if is_placeholder(entry.get("owner")) {
                errors.push(format!(
                    "{where_str}: owner must be a concrete non-placeholder string"
                ));
            }
            if is_placeholder(entry.get("justification")) {
                errors.push(format!(
                    "{where_str}: justification must be a concrete non-placeholder string"
                ));
            }
            if entry.has_key("limit") && !is_text(entry.get("limit")) {
                errors.push(format!(
                    "{where_str}: limit must be a non-empty string when present"
                ));
            }
            if t_val == "E" && !is_approval_ref(entry.get("approvalRef")) {
                errors.push(format!(
                    "{where_str}: targetLevel E requires approvalRef (issue URL or DEC id)"
                ));
            }
            if entry.has_key("approvalRef") && !is_approval_ref(entry.get("approvalRef")) {
                errors.push(format!(
                    "{where_str}: approvalRef must be an issue URL or DEC id"
                ));
            }
            if let Some(cl) = entry.get("currentLevel") {
                if !cl.is_null() && !cl.as_str().is_some_and(|s| LEVELS.contains(&s)) {
                    errors.push(format!("{where_str}: currentLevel must be A-E or null"));
                }
            }
            annotations.insert(rule_id.as_str(), Annotation { shard, entry });
        }
    }

    for r in rules {
        if let Some(id) = r.get("id").and_then(OVal::as_str) {
            if !annotations.contains_key(id) {
                errors.push(format!(
                    "depth/*: rule {id} is not annotated in any shard fragment"
                ));
            }
        }
    }

    let mut matrix_rules: Vec<OVal> = Vec::new();
    let mut current_counts: BTreeMap<&str, i64> =
        [("none", 0), ("A", 0), ("B", 0), ("C", 0), ("D", 0), ("E", 0)]
            .into_iter()
            .collect();
    let mut target_counts: BTreeMap<&str, i64> =
        [("A", 0), ("B", 0), ("C", 0), ("D", 0), ("E", 0)]
            .into_iter()
            .collect();
    let mut by_domain_order: Vec<String> = Vec::new();
    let mut by_domain_seen: HashSet<String> = HashSet::new();
    let mut by_domain: HashMap<String, (i64, BTreeMap<&str, i64>, BTreeMap<&str, i64>)> =
        HashMap::new();
    let mut by_form_order: Vec<String> = Vec::new();
    let mut by_form: HashMap<String, i64> = HashMap::new();
    let mut by_prio_order: Vec<String> = Vec::new();
    let mut by_prio: HashMap<String, i64> = HashMap::new();
    let mut nm_form_order: Vec<String> = Vec::new();
    let mut nm_form: HashMap<String, i64> = HashMap::new();
    let mut nm_target_order: Vec<String> = Vec::new();
    let mut nm_target: HashMap<String, i64> = HashMap::new();
    let mut not_modeled_count = 0i64;
    let mut below_target_count = 0i64;
    let mut missing_evidence_count = 0i64;

    for rule in rules {
        let Some(rid) = rule.get("id").and_then(OVal::as_str) else {
            continue;
        };
        let Some(ann) = annotations.get(rid) else {
            continue;
        };
        let where_str = format!("depth/{}.json rule {rid}", ann.shard);
        let lean_theorems = rule
            .get("leanSpec")
            .and_then(|ls| ls.get("theorems"))
            .and_then(OVal::as_arr)
            .map_or(0, |a| a.len() as i64);
        let ref_theorems = rule
            .get("refinementTheorems")
            .and_then(OVal::as_arr)
            .map_or(0, |a| a.len() as i64);
        let cur_lvl = derive_current_level(rule, ann.entry, &where_str, &mut errors);
        let tgt_lvl = ann
            .entry
            .get("targetLevel")
            .and_then(OVal::as_str)
            .unwrap_or("");
        let dom = rule.get("domain").and_then(OVal::as_str).unwrap_or("");
        let form = ann
            .entry
            .get("formalizability")
            .and_then(OVal::as_str)
            .unwrap_or("");
        let prio = ann
            .entry
            .get("priority")
            .and_then(OVal::as_str)
            .unwrap_or("");
        let st = rule.get("leanStatus").and_then(OVal::as_str).unwrap_or("");

        let cur_key = cur_lvl.unwrap_or("none");
        if let Some(slot) = current_counts.get_mut(cur_key) {
            *slot += 1;
        }
        if let Some(slot) = target_counts.get_mut(tgt_lvl) {
            *slot += 1;
        }
        if by_domain_seen.insert(dom.to_string()) {
            by_domain_order.push(dom.to_string());
        }
        let d_entry = by_domain.entry(dom.to_string()).or_insert_with(|| {
            (
                0,
                [("none", 0), ("A", 0), ("B", 0), ("C", 0), ("D", 0), ("E", 0)]
                    .into_iter()
                    .collect(),
                [("A", 0), ("B", 0), ("C", 0), ("D", 0), ("E", 0)]
                    .into_iter()
                    .collect(),
            )
        });
        d_entry.0 += 1;
        if let Some(slot) = d_entry.1.get_mut(cur_key) {
            *slot += 1;
        }
        if let Some(slot) = d_entry.2.get_mut(tgt_lvl) {
            *slot += 1;
        }
        if !by_form.contains_key(form) {
            by_form_order.push(form.to_string());
        }
        *by_form.entry(form.to_string()).or_insert(0) += 1;
        if !by_prio.contains_key(prio) {
            by_prio_order.push(prio.to_string());
        }
        *by_prio.entry(prio.to_string()).or_insert(0) += 1;

        if cur_lvl.is_none() {
            not_modeled_count += 1;
            if !nm_form.contains_key(form) {
                nm_form_order.push(form.to_string());
            }
            *nm_form.entry(form.to_string()).or_insert(0) += 1;
            if !nm_target.contains_key(tgt_lvl) {
                nm_target_order.push(tgt_lvl.to_string());
            }
            *nm_target.entry(tgt_lvl.to_string()).or_insert(0) += 1;
        }
        if cur_lvl != Some(tgt_lvl) {
            below_target_count += 1;
        }
        let miss = match cur_lvl {
            Some("A" | "B") => {
                !["proven", "proven-component", "modeled-invariant"].contains(&st)
                    || lean_theorems == 0
            }
            Some("C") => st != "math-model" || lean_theorems == 0,
            Some("D") => st != "data-invariant" || lean_theorems == 0,
            Some("E") => st != "not-applicable",
            _ => false,
        };
        if miss {
            missing_evidence_count += 1;
        }

        let mut out = OVal::obj_from(vec![
            ("ruleId", OVal::str(rid)),
            ("domain", OVal::str(dom)),
            ("shard", OVal::str(ann.shard)),
            (
                "title",
                rule.get("title").cloned().unwrap_or(OVal::Null),
            ),
            (
                "currentLeanStatus",
                rule.get("leanStatus").cloned().unwrap_or(OVal::Null),
            ),
            (
                "currentClassification",
                rule.get("classification").cloned().unwrap_or(OVal::Null),
            ),
            (
                "currentRefinementStatus",
                rule.get("refinementStatus").cloned().unwrap_or(OVal::Null),
            ),
            (
                "currentGapStatus",
                rule.get("gapStatus").cloned().unwrap_or(OVal::Null),
            ),
            (
                "issue",
                rule.get("issue").cloned().unwrap_or(OVal::Null),
            ),
            ("formalizability", OVal::str(form)),
            ("currentLevel", OVal::opt_str(cur_lvl)),
            ("targetLevel", OVal::str(tgt_lvl)),
            ("priority", OVal::str(prio)),
            (
                "owner",
                ann.entry.get("owner").cloned().unwrap_or(OVal::Null),
            ),
            (
                "justification",
                ann.entry
                    .get("justification")
                    .cloned()
                    .unwrap_or(OVal::Null),
            ),
            (
                "leanSpecModule",
                rule.get("leanSpecModule").cloned().unwrap_or(OVal::Null),
            ),
            ("leanTheoremCount", OVal::Int(lean_theorems)),
            (
                "refinementModule",
                rule.get("refinementModule").cloned().unwrap_or(OVal::Null),
            ),
            ("refinementTheoremCount", OVal::Int(ref_theorems)),
        ]);
        if let Some(lim) = ann.entry.get("limit") {
            out.set("limit", lim.clone());
        }
        if let Some(app) = ann.entry.get("approvalRef") {
            out.set("approvalRef", app.clone());
        }
        matrix_rules.push(out);
    }

    if !errors.is_empty() {
        return DepthMatrixResult {
            ok: false,
            summary: String::new(),
            errors,
            drift: Vec::new(),
        };
    }

    let mut taxonomy_obj = OVal::obj();
    for lvl in LEVELS {
        let (name, statuses, summary) = taxonomy_meta(lvl);
        taxonomy_obj.set(
            lvl,
            OVal::obj_from(vec![
                ("name", OVal::str(name)),
                (
                    "leanStatus",
                    OVal::Arr(statuses.iter().map(|s| OVal::str(*s)).collect()),
                ),
                ("summary", OVal::str(summary)),
            ]),
        );
    }
    let mut form_defs_obj = OVal::obj();
    for f in FORMALIZABILITY {
        form_defs_obj.set(f, OVal::str(formalizability_def(f)));
    }
    let mut target_map_obj = OVal::obj();
    for f in FORMALIZABILITY {
        target_map_obj.set(
            f,
            OVal::Arr(
                target_by_formalizability(f)
                    .iter()
                    .map(|s| OVal::str(*s))
                    .collect(),
            ),
        );
    }
    let mut cur_obj = OVal::obj();
    for k in ["none", "A", "B", "C", "D", "E"] {
        cur_obj.set(k, OVal::Int(*current_counts.get(k).unwrap_or(&0)));
    }
    let mut tgt_obj = OVal::obj();
    for k in LEVELS {
        tgt_obj.set(k, OVal::Int(*target_counts.get(k).unwrap_or(&0)));
    }
    let mut dom_obj = OVal::obj();
    for d in &by_domain_order {
        let (cnt, dc, dt) = &by_domain[d];
        let mut dc_obj = OVal::obj();
        for k in ["none", "A", "B", "C", "D", "E"] {
            dc_obj.set(k, OVal::Int(*dc.get(k).unwrap_or(&0)));
        }
        let mut dt_obj = OVal::obj();
        for k in LEVELS {
            dt_obj.set(k, OVal::Int(*dt.get(k).unwrap_or(&0)));
        }
        dom_obj.set(
            d.as_str(),
            OVal::obj_from(vec![
                ("rules", OVal::Int(*cnt)),
                ("current", dc_obj),
                ("target", dt_obj),
            ]),
        );
    }
    let mut bf_obj = OVal::obj();
    for k in &by_form_order {
        bf_obj.set(k.as_str(), OVal::Int(*by_form.get(k).unwrap_or(&0)));
    }
    let mut bp_obj = OVal::obj();
    for k in &by_prio_order {
        bp_obj.set(k.as_str(), OVal::Int(*by_prio.get(k).unwrap_or(&0)));
    }
    let mut nmf_obj = OVal::obj();
    for k in &nm_form_order {
        nmf_obj.set(k.as_str(), OVal::Int(*nm_form.get(k).unwrap_or(&0)));
    }
    let mut nmt_obj = OVal::obj();
    for k in &nm_target_order {
        nmt_obj.set(k.as_str(), OVal::Int(*nm_target.get(k).unwrap_or(&0)));
    }

    let baseline_val = registry.get("baseline");
    let generated = baseline_val
        .and_then(|b| b.get("generated"))
        .and_then(OVal::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("2026-12-17");

    let matrix = OVal::obj_from(vec![
        ("schemaVersion", OVal::Int(1)),
        (
            "title",
            OVal::str("C4 Lean Formalization Depth Matrix (Reference Model v2.0)"),
        ),
        ("generated", OVal::str(generated)),
        ("registry", OVal::str("rule-registry.json")),
        ("coverageMatrix", OVal::str("coverage-matrix.json")),
        (
            "baseline",
            OVal::obj_from(vec![
                (
                    "worktreeCommit",
                    baseline_val
                        .and_then(|b| b.get("worktreeCommit"))
                        .cloned()
                        .unwrap_or(OVal::Null),
                ),
                (
                    "preCutoverJsCommit",
                    baseline_val
                        .and_then(|b| b.get("preCutoverJsCommit"))
                        .cloned()
                        .unwrap_or(OVal::Null),
                ),
            ]),
        ),
        ("taxonomy", taxonomy_obj),
        ("formalizability", form_defs_obj),
        ("targetMapping", target_map_obj),
        (
            "completion",
            OVal::obj_from(vec![
                ("totalRules", OVal::Int(matrix_rules.len() as i64)),
                ("rulesNotModeled", OVal::Int(not_modeled_count)),
                ("rulesBelowTarget", OVal::Int(below_target_count)),
                ("rulesWithMissingEvidence", OVal::Int(missing_evidence_count)),
                (
                    "fullClosure",
                    OVal::Bool(
                        not_modeled_count == 0
                            && below_target_count == 0
                            && missing_evidence_count == 0,
                    ),
                ),
            ]),
        ),
        (
            "summary",
            OVal::obj_from(vec![
                ("byCurrentLevel", cur_obj),
                ("byTargetLevel", tgt_obj),
                ("byDomain", dom_obj),
                ("byFormalizability", bf_obj),
                ("byPriority", bp_obj),
                ("notModeledByFormalizability", nmf_obj),
                ("notModeledByTarget", nmt_obj),
            ]),
        ),
        ("rules", OVal::Arr(matrix_rules.clone())),
    ]);

    let mut json_text = format_js_json(&matrix);
    json_text.push('\n');
    let md_text = render_markdown(&matrix);

    let mut drift = Vec::new();
    if write_mode {
        if let Err(e) = write_text(&out_json, &json_text) {
            errors.push(e);
        }
        if let Err(e) = write_text(&out_md, &md_text) {
            errors.push(e);
        }
    } else {
        for (file, name, expected) in [
            (&out_json, "lean-depth-matrix.json", &json_text),
            (&out_md, "lean-depth-matrix.md", &md_text),
        ] {
            if !file.exists() {
                drift.push(format!(
                    "DRIFT: {name} missing; run l2-base-c4-verifier --c4-depth-matrix --write"
                ));
                continue;
            }
            match std::fs::read_to_string(file) {
                Ok(actual) if &actual == expected => {}
                Ok(_) => drift.push(format!(
                    "DRIFT: {name} out of sync with registry+depth fragments; run l2-base-c4-verifier --c4-depth-matrix --write"
                )),
                Err(e) => drift.push(format!("DRIFT: failed reading {name}: {e}")),
            }
        }
    }

    let summary = format!(
        "OK: depth matrix {}/{} rules; current levels A {} / B {} / C {} / D {} / E {} / none {}; targets A {} / B {} / C {} / D {} / E {}; below target {}; missing evidence {}",
        matrix_rules.len(),
        rules.len(),
        current_counts["A"],
        current_counts["B"],
        current_counts["C"],
        current_counts["D"],
        current_counts["E"],
        current_counts["none"],
        target_counts["A"],
        target_counts["B"],
        target_counts["C"],
        target_counts["D"],
        target_counts["E"],
        below_target_count,
        missing_evidence_count
    );

    DepthMatrixResult {
        ok: errors.is_empty() && drift.is_empty(),
        summary,
        errors,
        drift,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::c4_checks::create_temp_dir;

    fn write_fixture(root: &Path, shard_d1_extra: &str, lean_status: &str, current_level: &str) {
        let c4 = root.join("verification").join("c4");
        let depth = c4.join("depth");
        std::fs::create_dir_all(&depth).unwrap();
        let reg = format!(
            r#"{{
  "baseline": {{"generated": "2026-12-17", "worktreeCommit": "abc", "preCutoverJsCommit": "def"}},
  "rules": [
    {{
      "id": "r.one",
      "domain": "D1",
      "title": "Rule One",
      "leanStatus": "{lean_status}",
      "classification": "proven",
      "refinementStatus": "refined",
      "gapStatus": "closed",
      "issue": null,
      "leanSpecModule": "C4Spec.One",
      "leanSpec": {{"theorems": ["t1"]}},
      "refinementModule": null,
      "refinementTheorems": []
    }}
  ]
}}"#
        );
        std::fs::write(c4.join("rule-registry.json"), reg).unwrap();
        for s in SHARDS {
            let body = if s == "D1" {
                format!(
                    r#"{{"schemaVersion": 1, "shard": "D1", "notes": "d1 notes", "rules": {{"r.one": {{"formalizability": "exact", "targetLevel": "A", "currentLevel": {current_level}, "priority": "P1", "owner": "lead", "justification": "complete"{shard_d1_extra}}}}}}}"#
                )
            } else {
                format!(
                    r#"{{"schemaVersion": 1, "shard": "{s}", "notes": "{s} notes", "rules": {{}}}}"#
                )
            };
            std::fs::write(depth.join(format!("{s}.json")), body).unwrap();
        }
    }

    #[test]
    fn depth_matrix_write_check_and_drift_negative_control() {
        let dir = create_temp_dir("c4-depth-test").unwrap();
        write_fixture(&dir, "", "proven", "\"A\"");
        let w = run_depth_matrix(&dir, true);
        assert!(w.ok, "write failed: {:?}", w.errors);
        let c = run_depth_matrix(&dir, false);
        assert!(c.ok, "check failed: {:?} {:?}", c.errors, c.drift);
        assert!(c.summary.contains("1/1 rules"));

        // Negative control: corrupt generated markdown -> drift detected.
        std::fs::write(dir.join("verification/c4/lean-depth-matrix.md"), "corrupt\n").unwrap();
        let d = run_depth_matrix(&dir, false);
        assert!(!d.ok && !d.drift.is_empty());

        // Negative control: level A mismatch against not-modeled leanStatus.
        let dir2 = create_temp_dir("c4-depth-bad").unwrap();
        write_fixture(&dir2, "", "not-modeled", "\"A\"");
        let bad = run_depth_matrix(&dir2, false);
        assert!(!bad.ok && bad.errors.iter().any(|e| e.contains("currentLevel A requires")));

        // Negative control: unknown field rejected.
        let dir3 = create_temp_dir("c4-depth-unk").unwrap();
        write_fixture(&dir3, r#", "extraField": true"#, "proven", "\"A\"");
        let bad3 = run_depth_matrix(&dir3, false);
        assert!(!bad3.ok && bad3.errors.iter().any(|e| e.contains("unknown field extraField")));

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
        let _ = std::fs::remove_dir_all(&dir3);
    }
}
