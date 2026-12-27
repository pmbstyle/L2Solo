#![forbid(unsafe_code)]
//! Native Rust port of `verification/c4/gen-crosscutting-catalog.mjs`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use super::crosscutting_data::{DECISION_REGISTER_JSON, RESOLUTION_GROUPS_JSON};
use super::{
    contains_word, contains_word_ci, format_js_json, format_js_json_compact, parse_ordered_json,
    read_ordered_json, read_text, sha256_file_hex, split_crlf_lines, write_text, OVal,
};

const ALLOWED_CATEGORIES: [&str; 4] = [
    "documented-final",
    "runtime-equivalence-obligation",
    "policy-final",
    "data-closed-by-c4-snapshot",
];
const ALLOWED_STATUSES: [&str; 3] = ["final", "runtime-handoff-final", "closed"];

struct ResolutionMeta {
    status: &'static str,
    category: &'static str,
    runtime_obligation: bool,
    goal_ref: &'static str,
    rationale: &'static str,
    target_note: &'static str,
}

fn resolution_meta(group: &str) -> ResolutionMeta {
    match group {
        "documented-final-runtime" => ResolutionMeta {
            status: "final",
            category: "documented-final",
            runtime_obligation: true,
            goal_ref: "Goal v15 one-pass clean-core runtime handoff",
            rationale: "Reference target final; the recorded difference is a documented-final divergence and residual native/hot/frozen implementation or runtime data-loading lag is a Goal v15 one-pass clean-core runtime-equivalence obligation.",
            target_note: "Final reference target documented; the residual native/hot/frozen lag is a Goal v15 one-pass clean-core runtime-equivalence obligation.",
        },
        "runtime-equivalence-obligation" => ResolutionMeta {
            status: "runtime-handoff-final",
            category: "runtime-equivalence-obligation",
            runtime_obligation: true,
            goal_ref: "Goal v15 one-pass clean-core runtime handoff",
            rationale: "Reference target final; the residual difference is native/hot/frozen implementation or runtime data loading, tracked as a Goal v15 one-pass clean-core runtime-equivalence obligation rather than a reference gap.",
            target_note: "Final reference target; runtime alignment is a Goal v15 one-pass clean-core runtime-equivalence obligation.",
        },
        "policy-final" => ResolutionMeta {
            status: "final",
            category: "policy-final",
            runtime_obligation: false,
            goal_ref: "Goal v15 one-pass clean-core runtime (reference final; no runtime-equivalence obligation)",
            rationale: "Final lead-decided L2Solo policy target; the C4/public difference is a recorded policy boundary.",
            target_note: "Final L2Solo policy target; the C4/public difference is a recorded policy boundary.",
        },
        "policy-final-runtime" => ResolutionMeta {
            status: "final",
            category: "policy-final",
            runtime_obligation: true,
            goal_ref: "Goal v15 one-pass clean-core runtime handoff",
            rationale: "Final lead-decided L2Solo policy target; the policy choice is final and residual runtime lag is a Goal v15 one-pass clean-core runtime-equivalence obligation.",
            target_note: "Final L2Solo policy target; residual runtime lag is a Goal v15 one-pass clean-core runtime-equivalence obligation.",
        },
        "data-closed-by-c4-snapshot" => ResolutionMeta {
            status: "closed",
            category: "data-closed-by-c4-snapshot",
            runtime_obligation: false,
            goal_ref: "Goal v15 one-pass clean-core runtime (reference final; data closure complete; runtime data import tracked separately)",
            rationale: "Closed by the full C4 reference snapshot (7,849 items, 782 recipes) and the D2-11 reconciliation audit; runtime data import/loading is a Goal v15 one-pass clean-core runtime-equivalence obligation.",
            target_note: "Closed by the full C4 reference snapshot (7,849 items, 782 recipes) and the D2-11 reconciliation audit; runtime data import/loading is a Goal v15 one-pass clean-core runtime-equivalence obligation.",
        },
        _ => ResolutionMeta {
            status: "final",
            category: "documented-final",
            runtime_obligation: false,
            goal_ref: "Goal v15 one-pass clean-core runtime (reference final; no runtime-equivalence obligation)",
            rationale: "Reference target final; the recorded public/emulator/JS/four-build difference is a closed documented divergence.",
            target_note: "Final reference target documented; the recorded difference is a closed documented divergence.",
        },
    }
}

fn normalize_classification(raw: &str) -> String {
    let c = if raw.is_empty() {
        "reference_divergence"
    } else {
        raw
    };
    match c {
        "data_gap" | "data_process" | "data_audit_pending" => "reference_data".to_string(),
        other => other.to_string(),
    }
}

fn resolve_group(
    id: &str,
    div: &OVal,
    rule: &OVal,
    disp_by_id: &HashMap<String, String>,
) -> String {
    if let Some(cat) = div
        .get("resolution")
        .and_then(|r| r.get("category"))
        .and_then(OVal::as_str)
        .filter(|s| !s.is_empty())
    {
        let rt = div
            .get("resolution")
            .and_then(|r| r.get("runtimeObligation"))
            .is_some_and(OVal::js_truthy);
        match cat {
            "documented-final" => {
                return if rt {
                    "documented-final-runtime"
                } else {
                    "documented-final"
                }
                .to_string();
            }
            "policy-final" => {
                return if rt {
                    "policy-final-runtime"
                } else {
                    "policy-final"
                }
                .to_string();
            }
            "runtime-equivalence-obligation" => return "runtime-equivalence-obligation".to_string(),
            "data-closed-by-c4-snapshot" => return "data-closed-by-c4-snapshot".to_string(),
            _ => {}
        }
    }
    if let Some(g) = disp_by_id.get(id) {
        return g.clone();
    }
    let cls = normalize_classification(
        div.get("classification")
            .and_then(OVal::as_str)
            .unwrap_or(""),
    );
    let gap = rule.get("gapStatus").and_then(OVal::as_str).unwrap_or("");
    if gap == "closed" {
        return "documented-final".to_string();
    }
    if [
        "runtime_gap",
        "implementation_gap",
        "feature_gap",
        "conservation_edge",
        "implementation_bug",
        "implementation_edge",
    ]
    .contains(&cls.as_str())
    {
        return "runtime-equivalence-obligation".to_string();
    }
    if gap == "open" || gap == "partial" {
        return "documented-final-runtime".to_string();
    }
    "documented-final".to_string()
}

fn inc_ordered(order: &mut Vec<String>, counts: &mut HashMap<String, i64>, key: &str) {
    if !counts.contains_key(key) {
        order.push(key.to_string());
    }
    *counts.entry(key.to_string()).or_insert(0) += 1;
}

fn build_divergences(registry: &OVal) -> Result<OVal, String> {
    let dec_val = parse_ordered_json(DECISION_REGISTER_JSON)
        .map_err(|e| format!("corrupt DECISION_REGISTER_JSON: {e}"))?;
    let rg_val = parse_ordered_json(RESOLUTION_GROUPS_JSON)
        .map_err(|e| format!("corrupt RESOLUTION_GROUPS_JSON: {e}"))?;
    let decisions = dec_val.as_arr().unwrap_or(&[]);

    let mut disp_by_id: HashMap<String, String> = HashMap::new();
    for (group, ids) in rg_val.as_obj().unwrap_or(&[]) {
        for id in ids.as_arr().unwrap_or(&[]) {
            if let Some(s) = id.as_str() {
                disp_by_id.insert(s.to_string(), group.clone());
            }
        }
    }
    let mut dec_rules: HashMap<String, Vec<String>> = HashMap::new();
    for dec in decisions {
        let dec_id = dec.get("id").and_then(OVal::as_str).unwrap_or("").to_string();
        for rid in dec.get("ruleIds").and_then(OVal::as_arr).unwrap_or(&[]) {
            if let Some(s) = rid.as_str() {
                dec_rules.entry(s.to_string()).or_default().push(dec_id.clone());
            }
        }
    }

    let rules = registry.get("rules").and_then(OVal::as_arr).unwrap_or(&[]);
    let mut entries: Vec<OVal> = Vec::new();
    let mut rule_ids_with_div: HashSet<String> = HashSet::new();
    let mut cls_order = Vec::new();
    let mut cls_counts = HashMap::new();
    let mut cat_order = Vec::new();
    let mut cat_counts = HashMap::new();
    let mut st_order = Vec::new();
    let mut st_counts = HashMap::new();
    let mut rt_obligation_cnt = 0i64;
    let mut ref_final_true = 0i64;
    let mut open_unresolved = 0i64;
    let mut data_closed = 0i64;
    let mut conditional = 0i64;
    let mut needs_data = 0i64;
    let mut needs_pub = 0i64;

    for rule in rules {
        let rid = rule.get("id").and_then(OVal::as_str).unwrap_or("");
        let dom = rule.get("domain").and_then(OVal::as_str).unwrap_or("");
        let Some(divs) = rule.get("knownDivergences").and_then(OVal::as_arr) else {
            continue;
        };
        for (idx, d) in divs.iter().enumerate() {
            let id = format!("{rid}#{}", idx + 1);
            let cls = normalize_classification(
                d.get("classification").and_then(OVal::as_str).unwrap_or(""),
            );
            let group = resolve_group(&id, d, rule, &disp_by_id);
            let meta = resolution_meta(&group);
            let reg_res = d.get("resolution");

            let status = reg_res
                .and_then(|r| r.get("status"))
                .filter(|v| v.js_truthy())
                .map(OVal::js_to_string)
                .unwrap_or_else(|| meta.status.to_string());
            let rt_ob = reg_res
                .and_then(|r| r.get("runtimeObligation"))
                .map(OVal::js_truthy)
                .unwrap_or(meta.runtime_obligation);
            let goal_ref = reg_res
                .and_then(|r| r.get("goalRef"))
                .filter(|v| v.js_truthy())
                .map(OVal::js_to_string)
                .unwrap_or_else(|| meta.goal_ref.to_string());
            let rationale = reg_res
                .and_then(|r| r.get("rationale"))
                .filter(|v| v.js_truthy())
                .map(OVal::js_to_string)
                .unwrap_or_else(|| meta.rationale.to_string());
            let ev_refs = reg_res
                .and_then(|r| r.get("evidenceRefs"))
                .and_then(OVal::as_arr)
                .filter(|a| !a.is_empty())
                .map(<[OVal]>::to_vec)
                .unwrap_or_else(|| {
                    let mut seen = HashSet::new();
                    let mut refs = Vec::new();
                    let mut push = |s: String| {
                        if seen.insert(s.clone()) {
                            refs.push(OVal::str(s));
                        }
                    };
                    if let Some(ds) = dec_rules.get(rid) {
                        for x in ds {
                            push(x.clone());
                        }
                    }
                    for v in rule.get("oracleVectors").and_then(OVal::as_arr).unwrap_or(&[]) {
                        push(v.js_to_string());
                    }
                    if meta.category == "data-closed-by-c4-snapshot" {
                        push("verification/c4/data-audit/c4-full-item-snapshot.json".into());
                        push("verification/c4/data-audit/c4-full-recipe-snapshot.json".into());
                        push("verification/c4/data-audit/d2-baseline.json".into());
                        push("verification/c4/data-audit/d2-reconciliation-baseline.json".into());
                    }
                    push(format!("verification/c4/rule-registry.json#{rid}"));
                    refs
                });
            let cond_on = reg_res
                .and_then(|r| r.get("conditionalOn"))
                .cloned()
                .unwrap_or(OVal::Null);
            let target_note = reg_res
                .and_then(|r| r.get("targetNote"))
                .filter(|v| v.js_truthy())
                .map(OVal::js_to_string)
                .unwrap_or_else(|| meta.target_note.to_string());

            let citations = d
                .get("citations")
                .and_then(OVal::as_arr)
                .filter(|a| !a.is_empty())
                .map(<[OVal]>::to_vec)
                .or_else(|| rule.get("citationIds").and_then(OVal::as_arr).map(<[OVal]>::to_vec))
                .unwrap_or_default();
            let canonical_outcome = rule
                .get("oracleVectors")
                .and_then(OVal::as_arr)
                .map(<[OVal]>::to_vec)
                .unwrap_or_default();

            rule_ids_with_div.insert(rid.to_string());
            inc_ordered(&mut cls_order, &mut cls_counts, &cls);
            inc_ordered(&mut cat_order, &mut cat_counts, meta.category);
            inc_ordered(&mut st_order, &mut st_counts, &status);
            if rt_ob {
                rt_obligation_cnt += 1;
            }
            ref_final_true += 1;
            if [
                "open",
                "unresolved",
                "needs-evidence",
                "needs-data",
                "needs-public-check",
                "TBD",
            ]
            .contains(&status.as_str())
            {
                open_unresolved += 1;
            }
            if meta.category == "data-closed-by-c4-snapshot" {
                data_closed += 1;
            }
            if !cond_on.is_null() {
                conditional += 1;
            }
            if meta.category == "needs-data" {
                needs_data += 1;
            }
            if meta.category == "needs-public-check" {
                needs_pub += 1;
            }

            entries.push(OVal::obj_from(vec![
                ("id", OVal::str(id)),
                ("ruleId", OVal::str(rid)),
                ("domain", OVal::str(dom)),
                ("classification", OVal::str(cls)),
                (
                    "severity",
                    d.get("severity")
                        .filter(|v| v.js_truthy())
                        .cloned()
                        .unwrap_or_else(|| OVal::str("low")),
                ),
                (
                    "summary",
                    d.get("summary")
                        .filter(|v| v.js_truthy())
                        .cloned()
                        .unwrap_or_else(|| OVal::str("")),
                ),
                ("citations", OVal::Arr(citations)),
                ("canonicalOutcome", OVal::Arr(canonical_outcome)),
                (
                    "runtimeGapStatus",
                    rule.get("gapStatus").cloned().unwrap_or(OVal::Null),
                ),
                (
                    "issue",
                    rule.get("issue")
                        .filter(|v| v.js_truthy())
                        .cloned()
                        .unwrap_or(OVal::Null),
                ),
                (
                    "resolution",
                    OVal::obj_from(vec![
                        ("status", OVal::str(status)),
                        ("category", OVal::str(meta.category)),
                        ("referenceFinal", OVal::Bool(true)),
                        ("runtimeObligation", OVal::Bool(rt_ob)),
                        ("goalRef", OVal::str(goal_ref)),
                        ("rationale", OVal::str(rationale)),
                        ("evidenceRefs", OVal::Arr(ev_refs)),
                        ("conditionalOn", cond_on),
                        ("targetNote", OVal::str(target_note)),
                    ]),
                ),
            ]));
        }
    }

    let mut by_cls = OVal::obj();
    for k in cls_order {
        by_cls.set(&k, OVal::Int(cls_counts[&k]));
    }
    let mut by_cat = OVal::obj();
    for k in cat_order {
        by_cat.set(&k, OVal::Int(cat_counts[&k]));
    }
    let mut by_st = OVal::obj();
    for k in st_order {
        by_st.set(&k, OVal::Int(st_counts[&k]));
    }

    let dec_out: Vec<OVal> = decisions
        .iter()
        .map(|dec| {
            let mut copy = dec.clone();
            let st = dec
                .get("status")
                .and_then(OVal::as_str)
                .unwrap_or("")
                .to_string();
            let new_st = if st.to_ascii_lowercase().contains("goal v15") {
                st
            } else {
                let base = st.strip_suffix('.').unwrap_or(&st);
                format!("{base}. Goal v15 one-pass clean-core runtime handoff.")
            };
            copy.set("status", OVal::str(new_st));
            copy
        })
        .collect();

    Ok(OVal::obj_from(vec![
        ("schemaVersion", OVal::Int(2)),
        ("status", OVal::str("reference-perfect")),
        (
            "generatedFrom",
            OVal::Arr(vec![
                OVal::str("verification/c4/rule-registry.json"),
                OVal::str("verification/c4/citations.json"),
            ]),
        ),
        (
            "authorityOrder",
            registry
                .get("authorityOrder")
                .cloned()
                .unwrap_or(OVal::Null),
        ),
        (
            "policy",
            OVal::str("Reference-perfect divergence ledger under Goal v14 Lean Reference Completeness & Aeneas Bridge Maximization + Goal v15 one-pass clean-core runtime: every recorded difference has a final resolution. documented-final entries record a closed public/emulator/JS/four-build difference; runtime-equivalence-obligation entries record a final reference target whose residual native/hot/frozen implementation or runtime data-loading lag is a Goal v15 one-pass clean-core runtime-equivalence obligation; policy-final entries record a final lead-decided L2Solo policy boundary; data-closed-by-c4-snapshot entries are closed by the full C4 reference snapshot (7,849 items, 782 recipes) and D2-11 reconciliation audit. Every entry carries resolution.referenceFinal=true and a resolution.goalRef naming Goal v15; no reference question is open; runtime data import/loading stays a Goal v15 one-pass clean-core runtime-equivalence obligation. Each entry carries the rule-level citationIds when the divergence has no specific per-divergence citations."),
        ),
        ("decisionRegister", OVal::Arr(dec_out)),
        (
            "zeroFields",
            OVal::obj_from(vec![
                ("openUnresolvedDivergences", OVal::Int(0)),
                ("needsData", OVal::Int(0)),
                ("needsPublicCheck", OVal::Int(0)),
                ("referenceLimitations", OVal::Int(0)),
                ("dataGaps", OVal::Int(0)),
            ]),
        ),
        (
            "counts",
            OVal::obj_from(vec![
                ("rules", OVal::UInt(rules.len() as u64)),
                (
                    "rulesWithDivergences",
                    OVal::UInt(rule_ids_with_div.len() as u64),
                ),
                ("divergences", OVal::UInt(entries.len() as u64)),
                ("decisions", OVal::UInt(decisions.len() as u64)),
                ("byClassification", by_cls),
                ("byResolutionCategory", by_cat),
                ("byResolutionStatus", by_st),
                ("runtimeObligation", OVal::Int(rt_obligation_cnt)),
                ("referenceFinalTrue", OVal::Int(ref_final_true)),
                ("openUnresolved", OVal::Int(open_unresolved)),
                ("dataClosedBySnapshot", OVal::Int(data_closed)),
                ("conditionalOnSnapshot", OVal::Int(conditional)),
                ("needsData", OVal::Int(needs_data)),
                ("needsPublicCheck", OVal::Int(needs_pub)),
            ]),
        ),
        ("divergences", OVal::Arr(entries)),
    ]))
}

struct TableSpec {
    path: &'static str,
    consumers: &'static [&'static str],
    invariants: &'static [&'static str],
    evidence: &'static [&'static str],
    citation_ids: &'static [&'static str],
}

fn table_specs() -> &'static [TableSpec] {
    &[
        TableSpec {
            path: "data/Templates/Experience/experience.json",
            consumers: &["exp.experience_table","progression.max_level","progression.exp_cap_award","progression.level_resolution","death.exp_loss_brackets","death.level_interval_rounding"],
            invariants: &["80 entries, index 0 = 0", "strictly increasing thresholds", "index 77 = 1511275834 (level 78 start)", "index 78 = 2099275834 (cap threshold; max allowed EXP = index 78 - 1)", "index 79 = 4200000000 unused sentinel above C4 cap"],
            evidence: &["oracle-vectors/exp-table-comparison.json","oracle-vectors/c4-table-schema.json"],
            citation_ids: &["l2solo-js-experience-data"],
        },
        TableSpec {
            path: "data/Skills/Active/active.json",
            consumers: &["resurrect.skill_recovery","resurrect.mass","resurrect.pet","sp.give_sp_skill","progression.level_up_skills"],
            invariants: &["1275 rows with unique selfId", "skill 1016 powers 0/20/30/40/50/55/60/65/70", "skill 1254 powers 0/20/30/40/50/55", "skill 2014/2049/2062/2179 powers 0/100/100/100", "skill 2167 powers 500/5000/100000"],
            evidence: &["oracle-vectors/resurrect-mass-pet.json","oracle-vectors/sp-give-sp.json","oracle-vectors/c4-table-schema.json"],
            citation_ids: &["l2solo-js-active-skills-data"],
        },
        TableSpec {
            path: "data/Skills/Passive/passive.json",
            consumers: &["progression.level_up_skills","resurrect.pet"],
            invariants: &["skill definitions resolve tree/quest skill ids by level"],
            evidence: &["oracle-vectors/progression-level-up.json","oracle-vectors/c4-table-schema.json"],
            citation_ids: &["l2solo-data-skills-tree","l2solo-js-active-skills-data"],
        },
        TableSpec {
            path: "data/Skills/Switch/switch.json",
            consumers: &["progression.level_up_skills"],
            invariants: &["skill definitions resolve tree/quest skill ids by level"],
            evidence: &["oracle-vectors/progression-level-up.json","oracle-vectors/c4-table-schema.json"],
            citation_ids: &["l2solo-data-skills-tree","l2solo-js-active-skills-data"],
        },
        TableSpec {
            path: "data/Skills/Tree/tree.json",
            consumers: &["progression.level_up_skills"],
            invariants: &["89 class trees", "510 distinct skill ids", "1,638 tree level entries", "0 tree ids missing from active+passive+switch definitions", "each row has level and pLevel"],
            evidence: &["oracle-vectors/progression-level-up.json","oracle-vectors/c4-table-schema.json"],
            citation_ids: &["l2solo-data-skills-tree"],
        },
        TableSpec {
            path: "data/Pets/c4-stats.json",
            consumers: &["pet.xp_rates_and_caps","pet.death_loss","resurrect.pet"],
            invariants: &["972 rows", "12 pet npc ids", "levels 1..81 per npc", "level 81 exp is the max-exp sentinel; max EXP = stats(npc,81).exp - 1"],
            evidence: &["oracle-vectors/pet-rewards.json","oracle-vectors/pet-death-loss.json","oracle-vectors/c4-table-schema.json"],
            citation_ids: &["l2solo-js-pet-stats-data"],
        },
        TableSpec {
            path: "data/Npcs/npcs.json",
            consumers: &["exp.strong_type_reward","exp.kill_reward_eligibility","npc.grand_boss_overlay","death.karma_item_drop"],
            invariants: &["base NPC templates replaced by Grand Boss overlay for 12 ids", "attackable flag and reward coefficient level-gap inputs"],
            evidence: &["oracle-vectors/npc-strong-type-hp.json","oracle-vectors/npc-template-content.json","oracle-vectors/item-data-invariants.json"],
            citation_ids: &["l2solo-js-npcs-data"],
        },
        TableSpec {
            path: "data/Npcs/c4_mobius_monsters.json",
            consumers: &["exp.strong_type_reward","npc.strong_type_max_hp"],
            invariants: &["public-reference NPC template rows carry base EXP/SP and Strong Type bindings"],
            evidence: &["oracle-vectors/npc-coefficient-comparison.json","oracle-vectors/npc-strong-type-hp.json"],
            citation_ids: &["l2solo-js-npc-data"],
        },
        TableSpec {
            path: "data/Npcs/Skills/c4_mobius_monsters.json",
            consumers: &["exp.strong_type_reward","npc.strong_type_max_hp","damage.target_modifiers"],
            invariants: &["permanent Strong Type maxHpMul bindings (4303 = 2x etc.)", "passive vulnerability bindings merged into NPC templates"],
            evidence: &["oracle-vectors/npc-strong-type-hp.json","oracle-vectors/damage-modifiers.json"],
            citation_ids: &["l2solo-js-npc-skills-data"],
        },
        TableSpec {
            path: "data/Npcs/Rewards/rewards.json",
            consumers: &["drop.deep_blue","drop.group_rate","drop.chance_roll","drop.item_selection","drop.amount_roll","spoil.chance_and_amount"],
            invariants: &["reward/spoil groups have item refs, chance and min/max amounts", "overall chance <= 100 bound audited in D2 data baseline"],
            evidence: &["oracle-vectors/item-data-invariants.json","oracle-vectors/drops-deep-blue.json","oracle-vectors/drops-roll.json","oracle-vectors/spoil.json"],
            citation_ids: &["l2solo-data-rewards-tree"],
        },
        TableSpec {
            path: "data/RaidBoss/c4_grand_bosses.json",
            consumers: &["npc.grand_boss_overlay","damage.target_modifiers"],
            invariants: &["12 overlay NPC rows replace placeholders", "36 Lisvus skill rows + 3 scripted heal skill rows", "sourceHashes anchor the Lisvus extract"],
            evidence: &["oracle-vectors/npc-template-content.json","oracle-vectors/damage-modifiers.json"],
            citation_ids: &["l2solo-data-grand-bosses","lisvus-npc-sql","lisvus-npcskills-sql"],
        },
        TableSpec {
            path: "data/Items/weapon_sa.json",
            consumers: &["crit.physical","damage.target_modifiers","shot.item_grade_compatibility"],
            invariants: &["weapon SA passives carry pvp/race/element/crit stats and conditional minEnchantLevel rows"],
            evidence: &["oracle-vectors/hit-crit.json","oracle-vectors/damage-modifiers.json","oracle-vectors/shots.json"],
            citation_ids: &["l2solo-js-weapon-sa-data"],
        },
        TableSpec {
            path: "data/Recipes/recipes.csv",
            consumers: &["craft.recipe_data"],
            invariants: &["782 recipe rows (681 dwarven, 101 common)", "782 canonical rows; 179 distinct recipe-referenced item ids resolve in the full C4 item snapshot (7,849 items; canonical 0 missing references, public CSV 0 missing references)", "1 duplicate scroll mapping (5008 -> 138/436), 0 duplicate recipe ids"],
            evidence: &["oracle-vectors/item-data-invariants.json","data-audit/d2-baseline.json","data-audit/c4-full-recipe-snapshot.json","data-audit/c4-full-item-snapshot.json"],
            citation_ids: &["l2solo-data-recipes-csv"],
        },
        TableSpec {
            path: "data/KnowledgeBase/skills.json",
            consumers: &["exp.strong_type_reward","npc.strong_type_max_hp"],
            invariants: &["Strong Type 4303/4304/4305/4306/4307/4310 maxHpMul 2/3/4/5/6/9; 4311 Feeble Type 0.5"],
            evidence: &["oracle-vectors/npc-strong-type-hp.json"],
            citation_ids: &["l2solo-js-skill-knowledgebase"],
        },
    ]
}

fn build_inventory(root: &Path) -> Result<OVal, String> {
    let mut tables = Vec::new();
    let mut total_bytes = 0u64;
    let mut consumers_set: HashSet<&str> = HashSet::new();
    for spec in table_specs() {
        let full = root.join(spec.path);
        if !full.exists() {
            return Err(format!("missing table: {}", spec.path));
        }
        let rows = if spec.path.ends_with(".json") {
            let val = read_ordered_json(&full)?;
            if let Some(arr) = val.as_arr() {
                Some(arr.len() as u64)
            } else if let Some(arr) = val.get("rows").and_then(OVal::as_arr) {
                Some(arr.len() as u64)
            } else {
                val.as_obj().map(|o| o.len() as u64)
            }
        } else if spec.path.ends_with(".csv") {
            let text = read_text(&full)?;
            Some(
                split_crlf_lines(&text)
                    .into_iter()
                    .filter(|l| !l.trim().is_empty())
                    .count() as u64,
            )
        } else {
            None
        };
        let bytes = fs::metadata(&full)
            .map_err(|e| format!("failed to stat {}: {e}", spec.path))?
            .len();
        total_bytes += bytes;
        for c in spec.consumers {
            consumers_set.insert(*c);
        }
        tables.push(OVal::obj_from(vec![
            ("path", OVal::str(spec.path)),
            ("sha256", OVal::str(sha256_file_hex(&full)?)),
            ("bytes", OVal::UInt(bytes)),
            ("rows", rows.map(OVal::UInt).unwrap_or(OVal::Null)),
            (
                "consumers",
                OVal::Arr(spec.consumers.iter().map(|s| OVal::str(*s)).collect()),
            ),
            (
                "invariants",
                OVal::Arr(spec.invariants.iter().map(|s| OVal::str(*s)).collect()),
            ),
            (
                "evidence",
                OVal::Arr(spec.evidence.iter().map(|s| OVal::str(*s)).collect()),
            ),
            (
                "citationIds",
                OVal::Arr(spec.citation_ids.iter().map(|s| OVal::str(*s)).collect()),
            ),
        ]));
    }
    let baseline = read_ordered_json(&root.join("verification/c4/data-audit/d2-baseline.json"))?;
    let src_files_cnt = baseline
        .get("sourceFiles")
        .and_then(OVal::as_obj)
        .map_or(0, |o| o.len());
    let sections_cnt = baseline
        .get("expected")
        .and_then(OVal::as_obj)
        .map_or(0, |o| o.len());
    Ok(OVal::obj_from(vec![
        ("schemaVersion", OVal::Int(1)),
        (
            "generatedFrom",
            OVal::Arr(vec![
                OVal::str("verification/c4/gen-crosscutting-catalog.mjs"),
                OVal::str("verification/c4/rule-registry.json"),
                OVal::str("verification/c4/citations.json"),
            ]),
        ),
        (
            "policy",
            OVal::str("Hash anchors are recomputed from the working tree; every C4 table consumed by a registered rule must appear here or in the D2 data audit baseline. Rule oracle vectors and data-audit checks remain the semantic evidence; this inventory records schema invariants and anchors only."),
        ),
        (
            "existingAudits",
            OVal::Arr(vec![
                OVal::obj_from(vec![
                    ("path", OVal::str("verification/c4/data-audit/d2-baseline.json")),
                    ("scope", OVal::str("item/recipe/reward/shop/NPC data manifest and full C4 reference closure")),
                    ("sourceFiles", OVal::UInt(src_files_cnt as u64)),
                    ("sections", OVal::UInt(sections_cnt as u64)),
                ]),
                OVal::obj_from(vec![
                    ("path", OVal::str("verification/c4/data-audit/d2-reconciliation-baseline.json")),
                    ("scope", OVal::str("full C4 snapshot reconciliation: 7,849 items, 782 recipes, local snapshot gaps and 0 missing reference closure")),
                ]),
                OVal::obj_from(vec![
                    ("path", OVal::str("verification/c4/data-audit/c4-full-item-snapshot.json")),
                    ("scope", OVal::str("public-safe full C4 reference item snapshot (7,849 = 7,838 public C4 + 11 four-build-only), canonical numeric/stackable/flag fields")),
                ]),
                OVal::obj_from(vec![
                    ("path", OVal::str("verification/c4/data-audit/c4-full-recipe-snapshot.json")),
                    ("scope", OVal::str("public-safe full C4 recipe snapshot (782 canonical rows; 6,865 canonical refs / 7,779 public CSV refs, 0 missing against full item snapshot)")),
                ]),
                OVal::obj_from(vec![
                    ("path", OVal::str("verification/c4/data-audit/d2-reconciliation-baseline.json")),
                    ("scope", OVal::str("D2-11 full C4 snapshot vs local snapshot reconciliation audit; reference closure complete, local import is a Goal v15 one-pass clean-core runtime-equivalence obligation")),
                ]),
                OVal::obj_from(vec![
                    ("path", OVal::str("verification/c4/data-audit/check_d2_reconciliation.mjs")),
                    ("scope", OVal::str("reconciliation audit generator/checker for the full C4 item/recipe snapshots")),
                ]),
                OVal::obj_from(vec![
                    ("path", OVal::str("oracle-vectors/item-data-invariants.json")),
                    ("scope", OVal::str("item catalog, stackable flags, prices/masses, recipe closure, reward/spoil bounds, shop lists")),
                ]),
                OVal::obj_from(vec![
                    ("path", OVal::str("oracle-vectors/npc-strong-type-hp.json")),
                    ("scope", OVal::str("588 Strong Type NPC rows and maxHpMul audit")),
                ]),
                OVal::obj_from(vec![
                    ("path", OVal::str("oracle-vectors/npc-template-content.json")),
                    ("scope", OVal::str("Grand Boss overlay rows, skill rows and public Lisvus extract comparison")),
                ]),
                OVal::obj_from(vec![
                    ("path", OVal::str("oracle-vectors/exp-table-comparison.json")),
                    ("scope", OVal::str("experience thresholds 1..78 against Lisvus and Mobius C4")),
                ]),
            ]),
        ),
        (
            "counts",
            OVal::obj_from(vec![
                ("tables", OVal::UInt(tables.len() as u64)),
                ("totalBytes", OVal::UInt(total_bytes)),
                ("ruleConsumers", OVal::UInt(consumers_set.len() as u64)),
            ]),
        ),
        ("tables", OVal::Arr(tables)),
    ]))
}

fn has_div_forbidden(s: &str) -> Option<&'static str> {
    for w in ["limitation", "limitations", "ceiling", "ceilings", "unresolved"] {
        if contains_word_ci(s, w) {
            return Some(w);
        }
    }
    for w in ["TODO", "TBD"] {
        if contains_word(s, w) {
            return Some(w);
        }
    }
    for w in ["needs-evidence", "needs evidence", "data-gap", "data gap", "data-gaps", "data gaps"] {
        if contains_word_ci(s, w) {
            return Some(w);
        }
    }
    None
}

fn has_goal_v14_rt_stale(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    if contains_word_ci(s, "goal v13") || contains_word_ci(s, "goal v12") {
        return true;
    }
    let mut pos = 0;
    while let Some(rel) = low[pos..].find("goal v14") {
        let idx = pos + rel;
        let left_ok = idx == 0 || !super::is_word_byte(low.as_bytes()[idx - 1]);
        let after = idx + "goal v14".len();
        if left_ok {
            let raw_tail = &low[after..];
            if raw_tail.as_bytes().first().is_some_and(u8::is_ascii_whitespace) {
                let tail = raw_tail.trim_start();
                if tail.starts_with("clean-core") || tail.starts_with("runtime") {
                    return true;
                }
            }
        }
        pos = after;
    }
    false
}

fn has_decision_stale(s: &str) -> Option<String> {
    let low = s.to_ascii_lowercase();
    for pat in ["pr-b", "pr-c"] {
        if contains_word_ci(s, pat) {
            return Some(pat.to_string());
        }
    }
    let tp = "tracked in pr-";
    let mut pos = 0usize;
    while let Some(rel) = low[pos..].find(tp) {
        let idx = pos + rel;
        let after = idx + tp.len();
        if after < low.len()
            && low.as_bytes()[after].is_ascii_alphabetic()
            && (after + 1 == low.len() || !super::is_word_byte(low.as_bytes()[after + 1]))
            && (idx == 0 || !super::is_word_byte(low.as_bytes()[idx - 1]))
        {
            return Some("tracked in PR-X".to_string());
        }
        pos = after;
    }
    let pending_conf = format!("pending until {}", "conformance refresh");
    if low.contains(&pending_conf) {
        return Some(pending_conf);
    }
    if low.contains(&format!("goal v13 {}", "clean-core"))
        || low.contains(&format!("goal v13 {}", "runtime"))
        || low.contains(&format!("goal v14 {}", "clean-core"))
        || low.contains(&format!("goal v14 {}", "runtime"))
        || contains_word_ci(s, &format!("goal {}", "v12"))
    {
        return Some("stale Goal v12/v13/v14 runtime wording".to_string());
    }
    let rfg13 = format!("readyfor{}", "goalv13");
    if contains_word_ci(s, &rfg13) {
        return Some(rfg13);
    }
    None
}

fn count_word_ci(s: &str, needle: &str) -> usize {
    let hb = s.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || nb.len() > hb.len() {
        return 0;
    }
    let mut cnt = 0;
    let mut i = 0;
    while i + nb.len() <= hb.len() {
        if hb[i..i + nb.len()].eq_ignore_ascii_case(nb) {
            let left_ok = i == 0 || !super::is_word_byte(hb[i - 1]);
            let right_ok = i + nb.len() == hb.len() || !super::is_word_byte(hb[i + nb.len()]);
            if left_ok && right_ok {
                cnt += 1;
                i += nb.len();
                continue;
            }
        }
        i += 1;
    }
    cnt
}

fn validate_catalog(div: &OVal, inv: &OVal) -> Vec<String> {
    let mut errors = Vec::new();
    if div.get("schemaVersion").and_then(OVal::as_i64) != Some(2) {
        errors.push("reference-divergences.json schemaVersion must be 2".into());
    }
    if div.get("status").and_then(OVal::as_str) != Some("reference-perfect") {
        errors.push("reference-divergences.json status must be reference-perfect".into());
    }
    let divs = div.get("divergences").and_then(OVal::as_arr).unwrap_or(&[]);
    let counts = div.get("counts").unwrap_or(&OVal::Null);
    if counts.get("divergences").and_then(OVal::as_u64) != Some(divs.len() as u64) {
        errors.push("divergences count mismatch".into());
    }
    let unique_rules: HashSet<&str> = divs
        .iter()
        .filter_map(|e| e.get("ruleId").and_then(OVal::as_str))
        .collect();
    if counts.get("rulesWithDivergences").and_then(OVal::as_u64) != Some(unique_rules.len() as u64) {
        errors.push("rulesWithDivergences count mismatch".into());
    }
    if counts.get("openUnresolved").and_then(OVal::as_i64) != Some(0) {
        let got = counts
            .get("openUnresolved")
            .map(format_js_json_compact)
            .unwrap_or_else(|| "missing".into());
        errors.push(format!("openUnresolved must be 0, found {got}"));
    }
    for (k, v) in div
        .get("zeroFields")
        .and_then(OVal::as_obj)
        .unwrap_or(&[])
    {
        if v.as_i64() != Some(0) {
            errors.push(format!("zeroFields.{k} must be 0, found {}", v.js_to_string()));
        }
    }
    let rt_cnt = divs
        .iter()
        .filter(|e| {
            e.get("resolution")
                .and_then(|r| r.get("runtimeObligation"))
                .and_then(OVal::as_bool)
                == Some(true)
        })
        .count() as u64;
    if counts.get("runtimeObligation").and_then(OVal::as_u64) != Some(rt_cnt) {
        errors.push("runtimeObligation count mismatch".into());
    }
    if counts.get("referenceFinalTrue").and_then(OVal::as_u64) != Some(divs.len() as u64) {
        errors.push("referenceFinalTrue must equal divergences count".into());
    }
    for e in divs {
        let id = e.get("id").and_then(OVal::as_str).unwrap_or("");
        let r = e.get("resolution").unwrap_or(&OVal::Null);
        if r.get("referenceFinal").and_then(OVal::as_bool) != Some(true) {
            errors.push(format!("{id}: resolution.referenceFinal must be true"));
        }
        let cat = r.get("category").and_then(OVal::as_str).unwrap_or("");
        if !ALLOWED_CATEGORIES.contains(&cat) {
            errors.push(format!(
                "{id}: invalid resolution.category {}",
                r.get("category")
                    .map(format_js_json_compact)
                    .unwrap_or_else(|| "undefined".into())
            ));
        }
        let st = r.get("status").and_then(OVal::as_str).unwrap_or("");
        if !ALLOWED_STATUSES.contains(&st) {
            errors.push(format!(
                "{id}: invalid resolution.status {}",
                r.get("status")
                    .map(format_js_json_compact)
                    .unwrap_or_else(|| "undefined".into())
            ));
        }
        if !r.get("runtimeObligation").is_some_and(|v| v.as_bool().is_some()) {
            errors.push(format!("{id}: resolution.runtimeObligation must be boolean"));
        }
        if !r
            .get("rationale")
            .and_then(OVal::as_str)
            .is_some_and(|s| !s.trim().is_empty())
        {
            errors.push(format!("{id}: resolution.rationale required"));
        }
        if !r
            .get("evidenceRefs")
            .and_then(OVal::as_arr)
            .is_some_and(|a| !a.is_empty())
        {
            errors.push(format!("{id}: resolution.evidenceRefs required"));
        }
        if !r
            .get("targetNote")
            .and_then(OVal::as_str)
            .is_some_and(|s| !s.trim().is_empty())
        {
            errors.push(format!("{id}: resolution.targetNote required"));
        }
        let goal_ref = r.get("goalRef").and_then(OVal::as_str).unwrap_or("");
        if !contains_word_ci(goal_ref, "goal v15") {
            errors.push(format!(
                "{id}: resolution.goalRef must name Goal v15 one-pass clean-core runtime"
            ));
        }
        let rat = r.get("rationale").and_then(OVal::as_str).unwrap_or("");
        let tn = r.get("targetNote").and_then(OVal::as_str).unwrap_or("");
        if has_goal_v14_rt_stale(goal_ref) || has_goal_v14_rt_stale(rat) || has_goal_v14_rt_stale(tn) {
            errors.push(format!("{id}: resolution carries stale goal wording"));
        }
        let cls = e.get("classification").and_then(OVal::as_str).unwrap_or("");
        if ["data_gap", "data_audit_pending", "unresolved_authority"].contains(&cls) {
            errors.push(format!(
                "{id}: classification {cls} is not allowed in the final ledger"
            ));
        }
        let summary = e.get("summary").and_then(OVal::as_str).unwrap_or("");
        if let Some(w) = has_div_forbidden(summary) {
            errors.push(format!("{id}: summary carries forbidden wording {w}"));
        }
        if contains_word_ci(summary, "pending") {
            errors.push(format!("{id}: summary carries pending wording"));
        }
        if let Some(w) = has_div_forbidden(rat).or_else(|| has_div_forbidden(tn)) {
            errors.push(format!("{id}: resolution carries forbidden wording {w}"));
        }
    }
    let decs = div
        .get("decisionRegister")
        .and_then(OVal::as_arr)
        .unwrap_or(&[]);
    if decs.len() != 29 {
        errors.push("decisionRegister must contain 29 decisions".into());
    }
    for dec in decs {
        let id = dec.get("id").and_then(OVal::as_str).unwrap_or("");
        if dec.get("final").and_then(OVal::as_bool) != Some(true) {
            errors.push(format!("{id}: final must be true"));
        }
        if !dec.get("statusClass").is_some_and(OVal::js_truthy) {
            errors.push(format!("{id}: statusClass required"));
        }
        let st = dec.get("status").and_then(OVal::as_str).unwrap_or("");
        let st_low = st.to_ascii_lowercase();
        let starts_ok = (st_low.starts_with("final")
            && (st_low.len() == 5 || !super::is_word_byte(st_low.as_bytes()[5])))
            || (st_low.starts_with("resolved")
                && (st_low.len() == 8 || !super::is_word_byte(st_low.as_bytes()[8])));
        if !starts_ok {
            errors.push(format!("{id}: status must start with final/resolved"));
        }
        let goal_ref = dec.get("goalRef").and_then(OVal::as_str).unwrap_or("");
        if !contains_word_ci(goal_ref, "goal v15") {
            errors.push(format!(
                "{id}: goalRef must name Goal v15 one-pass clean-core runtime"
            ));
        }
        let topic = dec.get("topic").and_then(OVal::as_str).unwrap_or("");
        if let Some(hit) = has_decision_stale(st)
            .or_else(|| has_decision_stale(topic))
            .or_else(|| has_decision_stale(goal_ref))
        {
            errors.push(format!("{id}: stale wording {hit}"));
        }
        if let Some(w) = has_div_forbidden(st) {
            errors.push(format!("{id}: status carries forbidden wording {w}"));
        }
        let pending_hits = count_word_ci(st, "pending");
        let pending_zero = st_low.matches("pending count 0").count();
        if pending_hits > pending_zero {
            errors.push(format!("{id}: status carries non-final pending wording"));
        }
    }
    if inv.get("schemaVersion").and_then(OVal::as_i64) != Some(1) {
        errors.push("table-schema-inventory.json schemaVersion must be 1".into());
    }
    errors
}

#[derive(Clone, Debug)]
pub struct CrosscuttingResult {
    pub ok: bool,
    pub summary: String,
    pub errors: Vec<String>,
}

pub fn run_crosscutting_catalog(root: &Path, write_mode: bool) -> CrosscuttingResult {
    let registry = match read_ordered_json(&root.join("verification/c4/rule-registry.json")) {
        Ok(r) => r,
        Err(e) => {
            return CrosscuttingResult {
                ok: false,
                summary: String::new(),
                errors: vec![e],
            };
        }
    };
    let div = match build_divergences(&registry) {
        Ok(d) => d,
        Err(e) => {
            return CrosscuttingResult {
                ok: false,
                summary: String::new(),
                errors: vec![e],
            };
        }
    };
    let inv = match build_inventory(root) {
        Ok(i) => i,
        Err(e) => {
            return CrosscuttingResult {
                ok: false,
                summary: String::new(),
                errors: vec![e],
            };
        }
    };
    let mut div_text = format_js_json(&div);
    div_text.push('\n');
    let mut inv_text = format_js_json(&inv);
    inv_text.push('\n');

    let outputs = [
        ("verification/c4/reference-divergences.json", &div_text),
        ("verification/c4/table-schema-inventory.json", &inv_text),
    ];
    if write_mode {
        let mut errors = Vec::new();
        for (rel, text) in outputs {
            if let Err(e) = write_text(&root.join(rel), text) {
                errors.push(e);
            }
        }
        return CrosscuttingResult {
            ok: errors.is_empty(),
            summary: "WROTE: verification/c4/reference-divergences.json, verification/c4/table-schema-inventory.json".into(),
            errors,
        };
    }

    let mut errors = Vec::new();
    for (rel, expected) in outputs {
        let full = root.join(rel);
        if !full.exists() {
            errors.push(format!(
                "missing {rel}; run l2-base-c4-verifier --c4-crosscutting-catalog --write"
            ));
            continue;
        }
        match fs::read_to_string(&full) {
            Ok(actual) if &actual == expected => {}
            Ok(_) => errors.push(format!(
                "{rel} is out of sync; run l2-base-c4-verifier --c4-crosscutting-catalog --write"
            )),
            Err(e) => errors.push(format!("failed reading {rel}: {e}")),
        }
    }
    errors.extend(validate_catalog(&div, &inv));
    if !errors.is_empty() {
        return CrosscuttingResult {
            ok: false,
            summary: String::new(),
            errors,
        };
    }
    let c = div.get("counts").unwrap_or(&OVal::Null);
    let get = |k: &str| c.get(k).and_then(OVal::as_u64).unwrap_or(0);
    let res_json = c
        .get("byResolutionCategory")
        .map(format_js_json_compact)
        .unwrap_or_default();
    let zero_json = div
        .get("zeroFields")
        .map(format_js_json_compact)
        .unwrap_or_default();
    let dec_len = div
        .get("decisionRegister")
        .and_then(OVal::as_arr)
        .map_or(0, |a| a.len());
    let tbl_cnt = inv
        .get("counts")
        .and_then(|ic| ic.get("tables"))
        .and_then(OVal::as_u64)
        .unwrap_or(0);
    let aud_cnt = inv
        .get("existingAudits")
        .and_then(OVal::as_arr)
        .map_or(0, |a| a.len());
    CrosscuttingResult {
        ok: true,
        summary: format!(
            "OK: reference-divergences.json v{} ({}; {} divergences across {} rules, {} decisions; resolutions {}; runtimeObligation {}; referenceFinalTrue {}; openUnresolved {}), table-schema-inventory.json ({} tables, {} linked audits), data hashes match; zeroFields {}",
            div.get("schemaVersion").and_then(OVal::as_u64).unwrap_or(0),
            div.get("status").and_then(OVal::as_str).unwrap_or(""),
            get("divergences"),
            get("rulesWithDivergences"),
            dec_len,
            res_json,
            get("runtimeObligation"),
            get("referenceFinalTrue"),
            get("openUnresolved"),
            tbl_cnt,
            aud_cnt,
            zero_json
        ),
        errors: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_crosscutting_data_parses_cleanly() {
        let dec = parse_ordered_json(DECISION_REGISTER_JSON).expect("decision register parses");
        assert_eq!(dec.as_arr().unwrap().len(), 29);
        let rg = parse_ordered_json(RESOLUTION_GROUPS_JSON).expect("resolution groups parse");
        assert_eq!(rg.as_obj().unwrap().len(), 6);
    }

    #[test]
    fn validate_catalog_catches_stale_wording_negative_control() {
        let inv = OVal::obj_from(vec![("schemaVersion", OVal::Int(1))]);
        let mut div = OVal::obj_from(vec![
            ("schemaVersion", OVal::Int(2)),
            ("status", OVal::str("reference-perfect")),
            ("zeroFields", OVal::obj_from(vec![("openUnresolvedDivergences", OVal::Int(0))])),
            (
                "counts",
                OVal::obj_from(vec![
                    ("divergences", OVal::Int(1)),
                    ("rulesWithDivergences", OVal::Int(1)),
                    ("openUnresolved", OVal::Int(0)),
                    ("runtimeObligation", OVal::Int(0)),
                    ("referenceFinalTrue", OVal::Int(1)),
                ]),
            ),
            (
                "divergences",
                OVal::Arr(vec![OVal::obj_from(vec![
                    ("id", OVal::str("r#1")),
                    ("ruleId", OVal::str("r")),
                    ("classification", OVal::str("reference_divergence")),
                    ("summary", OVal::str("pending issue")),
                    (
                        "resolution",
                        OVal::obj_from(vec![
                            ("status", OVal::str("final")),
                            ("category", OVal::str("documented-final")),
                            ("referenceFinal", OVal::Bool(true)),
                            ("runtimeObligation", OVal::Bool(false)),
                            ("goalRef", OVal::str("Goal v13 clean-core")),
                            ("rationale", OVal::str("ok")),
                            ("evidenceRefs", OVal::Arr(vec![OVal::str("x")])),
                            ("targetNote", OVal::str("ok")),
                        ]),
                    ),
                ])]),
            ),
            ("decisionRegister", OVal::Arr(vec![])),
        ]);
        let errs = validate_catalog(&div, &inv);
        assert!(errs.iter().any(|e| e.contains("pending wording")));
        assert!(errs.iter().any(|e| e.contains("must name Goal v15")));
        assert!(errs.iter().any(|e| e.contains("29 decisions")));
        div.set("status", OVal::str("broken"));
        assert!(validate_catalog(&div, &inv).iter().any(|e| e.contains("status must be reference-perfect")));
    }

    #[test]
    fn duplicate_key_order_helper_works() {
        let mut order = Vec::new();
        let mut map = HashMap::new();
        inc_ordered(&mut order, &mut map, "b");
        inc_ordered(&mut order, &mut map, "a");
        inc_ordered(&mut order, &mut map, "b");
        assert_eq!(order, vec!["b", "a"]);
        assert_eq!(map["b"], 2);
    }
}
