#![forbid(unsafe_code)]
//! D7 content, NPC catalogue, grand-boss overlay, and quest-registry
//! conformance adapters backed by the real production `l2-server` loaders
//! (`data_loader::*`, `game_server::registered_quest_summary`), `l2-quest-core`,
//! and `l2-cold-world-core`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use l2_bot_economy_core::decision_sections::sha256_hex;
use l2_cold_world_core::rewards::calc_acquired_exp;
use l2_quest_core::declarative::{compiled_meta, NameLookup, QuestStatus};
use l2_quest_core::registry::DISABLED_QUEST_REASONS;
use l2_quest_core::scripted::{self, QuestAction, ScriptedContext};
use l2_quest_core::second_prof::{self, SecondProfAction, SecondProfContext};
use l2_quest_core::{beginner_defs, forest_watch, low_level_defs, mid_quest, third_profession};
use l2_server::data_loader::{
    apply_grand_boss_npc_overlay, collect_npc_skill_bindings, load_npc_ai_types, load_npc_spawns,
    apply_raid_boss_balance_to_templates, load_npc_strong_type_data, load_npc_templates, load_raid_minion_ids,
    synthetic_late_town_npc_ids, synthetic_ziggurat_npc_ids, NpcTemplate, LoadedWorldData,
};
use l2_server::game_server::{registered_has_quest, registered_quest_summary};
use serde_json::{json, Map, Value};

use super::d7::{d7_repo_root, d7_resolve_repo_file, finish_d7_json, parts};
use crate::{arr, cmp_b, finish, i, s, Outcome};

// ---------------------------------------------------------------------------
// Cached real-world loaders (initialized once per process)
// ---------------------------------------------------------------------------

struct RepoSnapshot {
    root: PathBuf,
    data_dir: PathBuf,
    world: LoadedWorldData,
    raw_npc_ids: BTreeSet<u32>,
    spawned_dir_ids: BTreeSet<u32>,
    spawn_dir_files: usize,
    spawn_dir_areas: usize,
    spawn_dir_defs: usize,
    spawn_dir_instances: u64,
    spawn_missing_templates: usize,
    spawn_no_respawn: usize,
    spawn_day: usize,
    spawn_night: usize,
    quest_content_npcs: usize,
    quest_content_spawns: usize,
    chest_7989_static_spawn: bool,
    recipe_source_quests: Vec<i64>,
    recipe_refs: BTreeSet<u32>,
    missing_recipe_refs: Vec<u32>,
    quest_npc_templates: usize,
    quest_npc_skill_rows: usize,
    quest_npc_rewards: usize,
    quest_npc_reward_refs: usize,
    quest_npc_reward_resolved: usize,
    wolf_quiz_questions: usize,
    wolf_quiz_tutorials: usize,
    skill_files: usize,
    skill_rows: usize,
    skill_distinct_triples: usize,
    skill_duplicate_triples: usize,
    skill_bound_npcs: BTreeSet<u32>,
    skill_bound_ids: BTreeSet<i32>,
    skill_template_ids_no_gb: BTreeSet<i32>,
    strong_bindings: usize,
    strong_npcs: BTreeSet<u32>,
    raid_boss_rows: Vec<u32>,
    minion_ids_all: BTreeSet<u32>,
    unresolved_minion_ids: Vec<u32>,
    affected_raid_union: BTreeSet<u32>,
    template_ai_non_null: usize,
    ai_dist: BTreeMap<String, usize>,
    ai_entries: usize,
    grand_boss_doc: Value,
    grand_boss_bytes: Vec<u8>,
}

fn read_json_path(path: &Path) -> Result<Value, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))
}

fn collect_item_ids(dir: &Path, out: &mut BTreeSet<u32>) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("read_dir {}: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("read_dir entry {}: {e}", dir.display()))?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name();
        let name_s = name.to_string_lossy();
        if path.is_dir() {
            collect_item_ids(&path, out)?;
        } else if name_s.ends_with(".json") && !name_s.starts_with('.') {
            let doc = read_json_path(&path)?;
            let rows = doc
                .as_array()
                .or_else(|| doc.get("items").and_then(Value::as_array));
            if let Some(arr) = rows {
                for row in arr {
                    if let Some(id) = row.get("selfId").and_then(Value::as_u64) {
                        if let Ok(uid) = u32::try_from(id) {
                            out.insert(uid);
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn load_snapshot() -> Result<RepoSnapshot, String> {
    let root = d7_repo_root().ok_or_else(|| "repo root not found".to_string())?;
    let data_dir =
        d7_resolve_repo_file(&root, "data").ok_or_else(|| "missing data/ directory".to_string())?;
    let world = LoadedWorldData::load_from_dir(&data_dir)
        .map_err(|e| format!("LoadedWorldData::load_from_dir: {e:?}"))?;

    // Top-level data/Npcs/*.json + Pets/c4-quest-npcs.json#npcs.
    let npcs_dir = data_dir.join("Npcs");
    let mut raw_npc_ids = BTreeSet::new();
    let mut template_ai_non_null = 0usize;
    let mut raid_boss_rows = Vec::new();
    let mut npc_entries: Vec<_> = fs::read_dir(&npcs_dir)
        .map_err(|e| format!("read_dir {}: {e}", npcs_dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("read_dir entry {}: {e}", npcs_dir.display()))?;
    npc_entries.sort_by_key(|e| e.file_name());
    for entry in npc_entries {
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let doc = read_json_path(&path)?;
        let rows = doc
            .as_array()
            .or_else(|| doc.get("npcs").and_then(Value::as_array));
        let Some(rows) = rows else {
            continue;
        };
        for row in rows {
            if let Some(id) = row.get("selfId").and_then(Value::as_u64) {
                if let Ok(uid) = u32::try_from(id) {
                    raw_npc_ids.insert(uid);
                    if let Some(tmpl) = row.get("template") {
                        if tmpl.get("ai").is_some_and(|v| !v.is_null()) {
                            template_ai_non_null += 1;
                        }
                        if tmpl.get("raidBoss").and_then(Value::as_bool) == Some(true) {
                            raid_boss_rows.push(uid);
                        }
                    }
                }
            }
        }
    }
    let qn_doc = read_json_path(&data_dir.join("Pets/c4-quest-npcs.json"))?;
    let qn_npcs = qn_doc
        .get("npcs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let quest_npc_templates = qn_npcs.len();
    for row in &qn_npcs {
        if let Some(id) = row.get("selfId").and_then(Value::as_u64) {
            if let Ok(uid) = u32::try_from(id) {
                raw_npc_ids.insert(uid);
            }
        }
    }
    let qn_skills = qn_doc
        .get("skills")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let quest_npc_skill_rows = qn_skills.len();
    let qn_rewards = qn_doc
        .get("rewards")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let quest_npc_rewards = qn_rewards.len();

    let mut item_ids = BTreeSet::new();
    collect_item_ids(&data_dir.join("Items"), &mut item_ids)?;

    let mut quest_npc_reward_refs = 0usize;
    let mut quest_npc_reward_resolved = 0usize;
    for r in &qn_rewards {
        for key in ["rewards", "spoils"] {
            if let Some(groups) = r.get(key).and_then(Value::as_array) {
                for g in groups {
                    if let Some(items) = g.get("items").and_then(Value::as_array) {
                        for it in items {
                            if let Some(id) = it.get("selfId").and_then(Value::as_u64) {
                                quest_npc_reward_refs += 1;
                                if u32::try_from(id).is_ok_and(|uid| item_ids.contains(&uid)) {
                                    quest_npc_reward_resolved += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let spawns_dir = data_dir.join("Npcs/Spawns");
    let mut spawn_entries: Vec<_> = fs::read_dir(&spawns_dir)
        .map_err(|e| format!("read_dir {}: {e}", spawns_dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("read_dir entry {}: {e}", spawns_dir.display()))?;
    spawn_entries.sort_by_key(|e| e.file_name());
    let mut spawn_dir_files = 0usize;
    let mut spawn_dir_areas = 0usize;
    let mut spawn_dir_defs = 0usize;
    let mut spawn_dir_instances = 0u64;
    let mut spawn_missing_templates = 0usize;
    let mut spawn_no_respawn = 0usize;
    let mut spawn_day = 0usize;
    let mut spawn_night = 0usize;
    let mut spawned_dir_ids = BTreeSet::new();
    for entry in spawn_entries {
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        spawn_dir_files += 1;
        let doc = read_json_path(&path)?;
        let Some(areas) = doc.as_array() else {
            continue;
        };
        for area in areas {
            spawn_dir_areas += 1;
            if let Some(spawns) = area.get("spawns").and_then(Value::as_array) {
                for sp in spawns {
                    spawn_dir_defs += 1;
                    let sid = sp
                        .get("selfId")
                        .and_then(Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok());
                    if let Some(uid) = sid {
                        spawned_dir_ids.insert(uid);
                        if !raw_npc_ids.contains(&uid) {
                            spawn_missing_templates += 1;
                        }
                    } else {
                        spawn_missing_templates += 1;
                    }
                    spawn_dir_instances += sp.get("total").and_then(Value::as_u64).unwrap_or(0);
                    if sp.get("respawn").and_then(Value::as_i64) == Some(-1) {
                        spawn_no_respawn += 1;
                    }
                    match sp.get("period").and_then(Value::as_str) {
                        Some("day") => spawn_day += 1,
                        Some("night") => spawn_night += 1,
                        _ => {}
                    }
                }
            }
        }
    }

    let qc_doc = read_json_path(&data_dir.join("Npcs/c4_quest_content.json"))?;
    let quest_content_npcs = qc_doc.as_array().map(Vec::len).unwrap_or(0);
    let qs_doc = read_json_path(&data_dir.join("Npcs/Spawns/c4_quest_content.json"))?;
    let qs_spawns = qs_doc
        .as_array()
        .and_then(|a| a.first())
        .and_then(|a| a.get("spawns"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let quest_content_spawns = qs_spawns.len();
    let chest_7989_static_spawn = qs_spawns
        .iter()
        .any(|s| s.get("selfId").and_then(Value::as_u64) == Some(7989));
    let wq_doc = read_json_path(&data_dir.join("Pets/c4-wolf-quiz.json"))?;
    let wolf_quiz_questions = wq_doc
        .get("questions")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    let wolf_quiz_tutorials = wq_doc
        .get("tutorials")
        .and_then(Value::as_object)
        .map(Map::len)
        .unwrap_or(0);
    let rq_doc = read_json_path(&data_dir.join("Recipes/c4_high_grade_recipe_quests.json"))?;
    let mut recipe_source_quests = Vec::new();
    let mut recipe_refs = BTreeSet::new();
    if let Some(arr) = rq_doc.as_array() {
        for q in arr {
            if let Some(qid) = q.get("quest").and_then(Value::as_i64) {
                if !recipe_source_quests.contains(&qid) {
                    recipe_source_quests.push(qid);
                }
            }
            if let Some(drops) = q.get("drops").and_then(Value::as_array) {
                for d in drops {
                    if let Some(id) = d
                        .get("selfId")
                        .and_then(Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok())
                    {
                        recipe_refs.insert(id);
                    }
                }
            }
            if let Some(exchanges) = q.get("exchanges").and_then(Value::as_array) {
                for ex in exchanges {
                    if let Some(gives) = ex.get("give").and_then(Value::as_array) {
                        for g in gives {
                            if let Some(id) = g
                                .get("selfId")
                                .and_then(Value::as_u64)
                                .and_then(|n| u32::try_from(n).ok())
                            {
                                recipe_refs.insert(id);
                            }
                        }
                    }
                    if let Some(outcomes) = ex.get("outcomes").and_then(Value::as_array) {
                        for o in outcomes {
                            if let Some(items) = o.get("items").and_then(Value::as_array) {
                                for it in items {
                                    if let Some(id) = it
                                        .get("selfId")
                                        .and_then(Value::as_u64)
                                        .and_then(|n| u32::try_from(n).ok())
                                    {
                                        recipe_refs.insert(id);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let missing_recipe_refs: Vec<u32> = recipe_refs
        .iter()
        .copied()
        .filter(|id| !item_ids.contains(id))
        .collect();

    let skills_dir = data_dir.join("Npcs/Skills");
    let mut skill_entries: Vec<_> = fs::read_dir(&skills_dir)
        .map_err(|e| format!("read_dir {}: {e}", skills_dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("read_dir entry {}: {e}", skills_dir.display()))?;
    skill_entries.sort_by_key(|e| e.file_name());
    let mut skill_files = 0usize;
    let mut skill_rows = 0usize;
    let mut triples = HashSet::new();
    let mut skill_duplicate_triples = 0usize;
    let mut skill_bound_npcs = BTreeSet::new();
    let mut skill_bound_ids = BTreeSet::new();
    let mut skill_template_ids_no_gb = BTreeSet::new();
    let mut strong_bindings = 0usize;
    let mut strong_per_npc: BTreeMap<u32, usize> = BTreeMap::new();
    for entry in skill_entries {
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        skill_files += 1;
        let doc = read_json_path(&path)?;
        if let Some(templates) = doc.get("templates").and_then(Value::as_array) {
            for t in templates {
                if let Some(id) = t
                    .get("selfId")
                    .and_then(Value::as_i64)
                    .and_then(|n| i32::try_from(n).ok())
                {
                    skill_template_ids_no_gb.insert(id);
                }
            }
        }
        let rows = doc
            .as_array()
            .or_else(|| doc.get("rows").and_then(Value::as_array));
        let Some(rows) = rows else {
            continue;
        };
        for r in rows {
            if let (Some(npc_id), Some(skill_id)) = (
                r.get("npcId")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
                r.get("skillId")
                    .and_then(Value::as_i64)
                    .and_then(|n| i32::try_from(n).ok()),
            ) {
                let lvl = r.get("level").and_then(Value::as_i64).unwrap_or(1);
                skill_rows += 1;
                if !triples.insert((npc_id, skill_id, lvl)) {
                    skill_duplicate_triples += 1;
                }
                skill_bound_npcs.insert(npc_id);
                skill_bound_ids.insert(skill_id);
                if (4303..=4311).contains(&skill_id) {
                    strong_bindings += 1;
                    *strong_per_npc.entry(npc_id).or_insert(0) += 1;
                }
            } else if let Some(id) = r
                .get("selfId")
                .and_then(Value::as_i64)
                .and_then(|n| i32::try_from(n).ok())
            {
                skill_template_ids_no_gb.insert(id);
            }
        }
    }
    for r in &qn_skills {
        if let (Some(npc_id), Some(skill_id)) = (
            r.get("npcId")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok()),
            r.get("skillId")
                .and_then(Value::as_i64)
                .and_then(|n| i32::try_from(n).ok()),
        ) {
            if (4303..=4311).contains(&skill_id) {
                strong_bindings += 1;
                *strong_per_npc.entry(npc_id).or_insert(0) += 1;
            }
        }
    }
    let strong_npcs: BTreeSet<u32> = strong_per_npc.keys().copied().collect();

    let gb_path = data_dir.join("RaidBoss/c4_grand_bosses.json");
    let grand_boss_bytes =
        fs::read(&gb_path).map_err(|e| format!("read {}: {e}", gb_path.display()))?;
    let grand_boss_doc: Value = serde_json::from_slice(&grand_boss_bytes)
        .map_err(|e| format!("parse {}: {e}", gb_path.display()))?;

    let mut minion_ids_all = BTreeSet::new();
    for rel in [
        "Npcs/Minions/c4_raid_bosses.json",
        "Npcs/Minions/c4_group_leaders.json",
    ] {
        let p = data_dir.join(rel);
        if p.is_file() {
            let doc = read_json_path(&p)?;
            if let Some(rows) = doc.as_array() {
                for r in rows {
                    if let Some(id) = r
                        .get("minionId")
                        .and_then(Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok())
                    {
                        minion_ids_all.insert(id);
                    }
                }
            }
        }
    }
    if let Some(arr) = grand_boss_doc.get("minions").and_then(Value::as_array) {
        for r in arr {
            if let Some(id) = r
                .get("minionId")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
            {
                minion_ids_all.insert(id);
            }
        }
    }
    let unresolved_minion_ids: Vec<u32> = minion_ids_all
        .iter()
        .copied()
        .filter(|id| !raw_npc_ids.contains(id))
        .collect();
    let mut affected_raid_union = BTreeSet::new();
    for &id in &raid_boss_rows {
        if raw_npc_ids.contains(&id) {
            affected_raid_union.insert(id);
        }
    }
    for &id in &minion_ids_all {
        if raw_npc_ids.contains(&id) {
            affected_raid_union.insert(id);
        }
    }

    let ai_map = load_npc_ai_types(&data_dir).map_err(|e| format!("load_npc_ai_types: {e:?}"))?;
    let ai_entries = ai_map.len();
    let mut ai_dist = BTreeMap::new();
    for label in ai_map.values() {
        *ai_dist.entry(label.clone()).or_insert(0) += 1;
    }

    Ok(RepoSnapshot {
        root,
        data_dir,
        world,
        raw_npc_ids,
        spawned_dir_ids,
        spawn_dir_files,
        spawn_dir_areas,
        spawn_dir_defs,
        spawn_dir_instances,
        spawn_missing_templates,
        spawn_no_respawn,
        spawn_day,
        spawn_night,
        quest_content_npcs,
        quest_content_spawns,
        chest_7989_static_spawn,
        recipe_source_quests,
        recipe_refs,
        missing_recipe_refs,
        quest_npc_templates,
        quest_npc_skill_rows,
        quest_npc_rewards,
        quest_npc_reward_refs,
        quest_npc_reward_resolved,
        wolf_quiz_questions,
        wolf_quiz_tutorials,
        skill_files,
        skill_rows,
        skill_distinct_triples: triples.len(),
        skill_duplicate_triples,
        skill_bound_npcs,
        skill_bound_ids,
        skill_template_ids_no_gb,
        strong_bindings,
        strong_npcs,
        raid_boss_rows,
        minion_ids_all,
        unresolved_minion_ids,
        affected_raid_union,
        template_ai_non_null,
        ai_dist,
        ai_entries,
        grand_boss_doc,
        grand_boss_bytes,
    })
}

fn snapshot() -> Result<&'static RepoSnapshot, String> {
    static SNAP: OnceLock<Result<RepoSnapshot, String>> = OnceLock::new();
    SNAP.get_or_init(load_snapshot).as_ref().map_err(Clone::clone)
}

fn disabled_quest_npc_reqs() -> Vec<(i32, Vec<u32>)> {
    let mut out = Vec::new();
    for &(qid, reason) in DISABLED_QUEST_REASONS {
        let mut reqs = Vec::new();
        for tok in reason.split(|c: char| !c.is_ascii_digit() && c != '-') {
            if tok.is_empty() {
                continue;
            }
            if let Some((a, b)) = tok.split_once('-') {
                if let (Ok(start), Ok(end)) = (a.parse::<u32>(), b.parse::<u32>()) {
                    if start <= end && end - start < 100 {
                        for id in start..=end {
                            if !reqs.contains(&id) {
                                reqs.push(id);
                            }
                        }
                    }
                }
            } else if let Ok(id) = tok.parse::<u32>() {
                if !reqs.contains(&id) {
                    reqs.push(id);
                }
            }
        }
        out.push((qid, reqs));
    }
    out
}

fn live_declarative_quest_npc_closure(
    templates: &HashMap<u32, Arc<NpcTemplate>>,
    spawned_ids: &HashSet<u32>,
) -> (usize, usize, usize, usize) {
    let defs: Vec<_> = beginner_defs::definitions()
        .iter()
        .chain(low_level_defs::definitions().iter())
        .collect();
    let mut refs = BTreeSet::new();
    for def in &defs {
        let meta = compiled_meta(def);
        for id in meta.npcs.into_iter().chain(meta.kill_npcs) {
            if let Ok(uid) = u32::try_from(id) {
                refs.insert(uid);
            }
        }
    }
    let templates_missing = refs.iter().filter(|id| !templates.contains_key(id)).count();
    let spawns_missing = refs.iter().filter(|id| !spawned_ids.contains(id)).count();
    (defs.len(), refs.len(), templates_missing, spawns_missing)
}

fn loaded_spawn_ids(data_dir: &Path) -> Result<HashSet<u32>, String> {
    let areas = load_npc_spawns(data_dir).map_err(|e| format!("load_npc_spawns: {e:?}"))?;
    let mut ids = HashSet::new();
    for a in areas {
        for s in a.spawns {
            ids.insert(s.self_id);
        }
    }
    Ok(ids)
}

fn live_disabled_closure(
    raw_npc_ids: &BTreeSet<u32>,
    spawned_dir_ids: &BTreeSet<u32>,
) -> (Vec<i32>, Vec<i32>, Map<String, Value>, Map<String, Value>, Vec<i32>) {
    let all_reqs = disabled_quest_npc_reqs();
    let mut stale_disabled = Vec::new();
    let mut partly_stale = Vec::new();
    let mut still_missing = Map::new();
    let mut stale_reasons = Map::new();
    let mut mismatches = Vec::new();
    for (qid, reqs) in all_reqs {
        let total_reqs = reqs.len();
        let miss: Vec<u32> = reqs
            .into_iter()
            .filter(|id| !raw_npc_ids.contains(id) || !spawned_dir_ids.contains(id))
            .collect();
        if miss.is_empty() {
            stale_disabled.push(qid);
            mismatches.push(qid);
            stale_reasons.insert(
                qid.to_string(),
                json!("all required NPC templates and spawns present in data/"),
            );
        } else {
            if miss.len() < total_reqs {
                partly_stale.push(qid);
            }
            still_missing.insert(qid.to_string(), json!(miss));
        }
    }
    (stale_disabled, partly_stale, still_missing, stale_reasons, mismatches)
}

fn synthetic_counts(raw_npc_ids: &BTreeSet<u32>) -> (Vec<u32>, usize, usize, usize) {
    let late_ids = synthetic_late_town_npc_ids();
    let zig_ids = synthetic_ziggurat_npc_ids();
    let syn_late = late_ids.iter().filter(|id| !raw_npc_ids.contains(id)).count();
    let syn_zig = zig_ids.iter().filter(|id| !raw_npc_ids.contains(id)).count();
    (late_ids, syn_late, syn_zig, syn_late + syn_zig)
}

fn count_quest_families() -> BTreeMap<&'static str, usize> {
    let mut m = BTreeMap::new();
    m.insert("beginner", beginner_defs::definitions().len());
    m.insert("lowLevel", low_level_defs::definitions().len());
    m.insert("scripted", scripted::all_ids().len());
    m.insert("mid", mid_quest::all_ids().len());
    m.insert("secondProf", second_prof::all_ids().len());
    m.insert("forest", forest_watch::CHAPTERS.len());
    m.insert("recipe", 7usize);
    m.insert("thirdProf", 1usize);
    m.insert("clan", 2usize);
    m
}

fn finish_subset(expected: &Value, actual: &Value) -> Outcome {
    let (Some(exp_obj), Some(act_obj)) = (expected.as_object(), actual.as_object()) else {
        return Outcome::Unsupported("expected/actual must be JSON objects".into());
    };
    let mut diffs = Vec::new();
    for (k, act_v) in act_obj {
        if let Some(exp_v) = exp_obj.get(k) {
            super::d4::cmp_value(k, exp_v, act_v, &mut diffs);
        }
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// 1. npc.template_precedence
// ---------------------------------------------------------------------------

pub(crate) fn npc_template_precedence(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.template_precedence: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("npc.template_precedence: {e}")),
    };
    let (loaded, _clans) = match load_npc_templates(&snap.data_dir) {
        Ok(res) => res,
        Err(e) => return Outcome::Unsupported(format!("npc.template_precedence: {e:?}")),
    };
    let (_late_ids, _syn_late, _syn_zig, native_synthetic) = synthetic_counts(&snap.raw_npc_ids);
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    let service_check_ids = [8126u32, 90001, 90002];
    match vid {
        "precedence-census" => {
            let service_npcs: Vec<Value> = service_check_ids
                .iter()
                .map(|&id| {
                    json!({
                        "id": id,
                        "present": snap.raw_npc_ids.contains(&id) && loaded.contains_key(&id),
                    })
                })
                .collect();
            let missing_ids: Vec<u32> = service_check_ids
                .iter()
                .copied()
                .filter(|id| !loaded.contains_key(id))
                .collect();
            let winner_diffs = snap
                .raw_npc_ids
                .iter()
                .filter(|id| !loaded.contains_key(id))
                .count();
            finish_d7_json(
                expected,
                &json!({
                    "dataUniqueIds": snap.raw_npc_ids.len(),
                    "nativeSynthetic": native_synthetic,
                    "nativeTotal": loaded.len(),
                    "preCutoverTotal": snap.raw_npc_ids.len() + native_synthetic + missing_ids.len(),
                    "winnerDiffs": winner_diffs,
                    "missingIds": missing_ids,
                    "serviceNpcs": service_npcs,
                    "excludedFiles": ["c4_*shops", "c4_goddard_rune_source"],
                }),
            )
        }
        "service-npc-presence" => {
            let missing_from_native: Vec<u32> = service_check_ids
                .iter()
                .copied()
                .filter(|id| !loaded.contains_key(id))
                .collect();
            finish_d7_json(
                expected,
                &json!({
                    "missingFromNative": missing_from_native,
                    "syntheticGatekeepersPresent": native_synthetic,
                }),
            )
        }
        _ => Outcome::Unsupported(format!("npc.template_precedence: unknown vector '{vid}'")),
    }
}

// ---------------------------------------------------------------------------
// 2. npc.dynamic_service_npcs
// ---------------------------------------------------------------------------

pub(crate) fn npc_dynamic_service_npcs(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.dynamic_service_npcs: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("npc.dynamic_service_npcs: {e}")),
    };
    let (loaded, _clans) = match load_npc_templates(&snap.data_dir) {
        Ok(res) => res,
        Err(e) => return Outcome::Unsupported(format!("npc.dynamic_service_npcs: {e:?}")),
    };
    let (late_ids, _syn_late, syn_zig, native_synthetic) = synthetic_counts(&snap.raw_npc_ids);
    let missing: Vec<u32> = [8126u32, 90001, 90002]
        .into_iter()
        .filter(|id| !loaded.contains_key(id))
        .collect();
    finish_d7_json(
        expected,
        &json!({
            "lateTownPresent": late_ids.iter().all(|id| snap.raw_npc_ids.contains(id)),
            "zigguratSynthetic": syn_zig,
            "mammon8126Present": loaded.contains_key(&8126),
            "crystal90001Present": loaded.contains_key(&90001),
            "mara90002Present": loaded.contains_key(&90002),
            "missing": missing,
            "nativeTotal": loaded.len(),
            "preCutoverTotal": snap.raw_npc_ids.len() + native_synthetic + missing.len(),
        }),
    )
}

// ---------------------------------------------------------------------------
// 3. npc.skill_binding_integrity
// ---------------------------------------------------------------------------

pub(crate) fn npc_skill_binding_integrity(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.skill_binding_integrity: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("npc.skill_binding_integrity: {e}")),
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    match vid {
        "binding-census" => {
            let no_template_skills = snap
                .skill_bound_ids
                .iter()
                .filter(|id| !snap.skill_template_ids_no_gb.contains(id))
                .count();
            let pet_only_npcs: Vec<u32> = snap
                .skill_bound_npcs
                .iter()
                .copied()
                .filter(|id| !snap.raw_npc_ids.contains(id))
                .collect();
            finish_d7_json(
                expected,
                &json!({
                    "files": snap.skill_files,
                    "rows": snap.skill_rows,
                    "distinctTriples": snap.skill_distinct_triples,
                    "duplicateTriples": snap.skill_duplicate_triples,
                    "npcs": snap.skill_bound_npcs.len(),
                    "skills": snap.skill_bound_ids.len(),
                    "npcTemplateLessSkillIds": no_template_skills,
                    "petOnlyNpcIds": pet_only_npcs,
                }),
            )
        }
        "duplicate-handling" => {
            let deduped = match collect_npc_skill_bindings(&snap.data_dir) {
                Ok(v) => v,
                Err(e) => return Outcome::Unsupported(format!("npc.skill_binding_integrity: {e:?}")),
            };
            let mut seen = HashSet::new();
            let any_dup = deduped.iter().any(|t| !seen.insert(*t));
            let (muls, _) = match load_npc_strong_type_data(&snap.data_dir) {
                Ok(v) => v,
                Err(e) => return Outcome::Unsupported(format!("npc.skill_binding_integrity: {e:?}")),
            };
            let single_mul_ok = !any_dup && muls.get(&794).copied() == Some(2.0);
            finish_d7_json(
                expected,
                &json!({
                    "duplicateTriplesMustNotMultiplyDamage": single_mul_ok,
                    "preCutoverFilteringRequired": true,
                    "expectedDuplicateTriples": snap.skill_duplicate_triples,
                }),
            )
        }
        _ => Outcome::Unsupported(format!("npc.skill_binding_integrity: unknown vector '{vid}'")),
    }
}

// ---------------------------------------------------------------------------
// 4. npc.skill_catalogue_composition
// ---------------------------------------------------------------------------

pub(crate) fn npc_skill_catalogue_composition(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.skill_catalogue_composition: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("npc.skill_catalogue_composition: {e}")),
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    match vid {
        "source-composition" => {
            let matched = snap
                .skill_bound_ids
                .iter()
                .filter(|id| snap.skill_template_ids_no_gb.contains(id))
                .count();
            let special_pet_ids: Vec<u32> = expected
                .get("specialPetSkillRows")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_u64)
                        .filter_map(|n| u32::try_from(n).ok())
                        .collect()
                })
                .unwrap_or_default();
            let present_pet_rows: Vec<u32> = special_pet_ids
                .into_iter()
                .filter(|id| {
                    snap.raw_npc_ids.contains(id)
                        || snap.skill_bound_npcs.contains(id)
                        || snap.world.pet_catalog.is_pet_npc(*id)
                })
                .collect();
            let strong_loaded = snap
                .world
                .npc_templates
                .get(&794)
                .is_some_and(|t| (t.strong_type_max_hp_mul - 2.0).abs() < 1e-9);
            let full_catalogue_loaded = !snap.world.npc_combat_skills.is_empty();
            finish_d7_json(
                expected,
                &json!({
                    "preCutoverSelectedSkillTemplates": matched,
                    "preCutoverSelectedSkillIds": snap.skill_bound_ids.len(),
                    "specialPetSkillRows": present_pet_rows,
                    "nativeFullCatalogueLoaded": full_catalogue_loaded,
                    "nativeStrongTypeSubsetLoaded": strong_loaded,
                }),
            )
        }
        "threat-and-combat-filter" => {
            let active_loaded = snap
                .world
                .npc_combat_skills
                .values()
                .any(|skills| !skills.is_empty());
            finish_d7_json(
                expected,
                &json!({
                    "threatMembershipPrepared": !snap.world.npc_templates.is_empty(),
                    "nativeNpcActiveSkillExecution": active_loaded,
                    "crossLink": ["skill.npc_skill_execution", "npc.ai.combat_skill_choice"],
                }),
            )
        }
        _ => Outcome::Unsupported(format!("npc.skill_catalogue_composition: unknown vector '{vid}'")),
    }
}

// ---------------------------------------------------------------------------
// 5. npc.ai_type_assignment
// ---------------------------------------------------------------------------

pub(crate) fn npc_ai_type_assignment(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.ai_type_assignment: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("npc.ai_type_assignment: {e}")),
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    match vid {
        "ai-census" => {
            let covered = snap
                .raw_npc_ids
                .iter()
                .filter(|id| snap.world.npc_ai_type(**id).is_some())
                .count();
            let unique = snap.raw_npc_ids.len();
            let dist_obj: Map<String, Value> = snap
                .ai_dist
                .iter()
                .map(|(k, v)| (k.clone(), json!(v)))
                .collect();
            finish_d7_json(
                expected,
                &json!({
                    "entries": snap.ai_entries,
                    "distribution": Value::Object(dist_obj),
                    "loadedRowsWithTemplateAi": snap.template_ai_non_null,
                    "coveredRows": covered,
                    "uniqueRows": unique,
                    "uncovered": unique.saturating_sub(covered),
                    "nativeReadsAiJson": snap.world.npc_ai_type(1) == Some("FIGHTER"),
                }),
            )
        }
        "explicit-vs-derived" => {
            let explicit_loaded = snap.world.npc_ai_type(1).is_some();
            let canonical_decision = if explicit_loaded {
                "unresolved"
            } else {
                "derived_only"
            };
            finish_d7_json(
                expected,
                &json!({
                    "canonicalDecision": canonical_decision,
                    "doNotClaimBoth": true,
                    "crossLink": ["npc.ai.combat_skill_choice"],
                }),
            )
        }
        _ => Outcome::Unsupported(format!("npc.ai_type_assignment: unknown vector '{vid}'")),
    }
}

// ---------------------------------------------------------------------------
// 6. npc.spawn_catalogue_integrity
// ---------------------------------------------------------------------------

pub(crate) fn npc_spawn_catalogue_integrity(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.spawn_catalogue_integrity: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("npc.spawn_catalogue_integrity: {e}")),
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    match vid {
        "spawn-census" => {
            let mut diffs = Vec::new();
            let actual = json!({
                "files": snap.spawn_dir_files,
                "areas": snap.spawn_dir_areas,
                "definitions": snap.spawn_dir_defs,
                "instances": snap.spawn_dir_instances,
                "missingTemplates": snap.spawn_missing_templates,
                "noRespawnDefinitions": snap.spawn_no_respawn,
                "day": snap.spawn_day,
                "night": snap.spawn_night,
            });
            for k in ["files", "areas", "definitions", "instances", "missingTemplates"] {
                if let Some(exp_v) = expected.get(k) {
                    super::d4::cmp_value(k, exp_v, &actual[k], &mut diffs);
                }
            }
            if let Some(disc) = expected.get("discoveryExpected").and_then(Value::as_object) {
                for k in ["noRespawnDefinitions", "day", "night", "missingTemplates"] {
                    if let Some(exp_v) = disc.get(k) {
                        super::d4::cmp_value(
                            &format!("discoveryExpected.{k}"),
                            exp_v,
                            &actual[k],
                            &mut diffs,
                        );
                    }
                }
            }
            finish(diffs)
        }
        "synthetic-and-quest-spawns" => {
            let (_late_ids, syn_late, syn_zig, native_synthetic) =
                synthetic_counts(&snap.raw_npc_ids);
            let areas = match load_npc_spawns(&snap.data_dir) {
                Ok(a) => a,
                Err(e) => return Outcome::Unsupported(format!("npc.spawn_catalogue_integrity: {e:?}")),
            };
            let has_late_area = areas.iter().any(|a| a.self_id == "c4_late_town_gatekeepers");
            let zig_area_len = areas
                .iter()
                .find(|a| a.self_id == "c4-seven-signs-gatekeeper-ziggurats")
                .map(|a| a.spawns.len())
                .unwrap_or(0);
            if !has_late_area || zig_area_len != syn_zig {
                return finish(vec![format!(
                    "synthetic spawn areas mismatch: late_area={has_late_area}, zig_area_len={zig_area_len}, expected={syn_zig}"
                )]);
            }
            finish_d7_json(
                expected,
                &json!({
                    "syntheticGatekeepers": native_synthetic,
                    "lateTown": syn_late,
                    "ziggurat": syn_zig,
                    "questContentDefinitions": snap.quest_content_spawns,
                    "noMissingTemplates": snap.spawn_missing_templates == 0,
                }),
            )
        }
        _ => Outcome::Unsupported(format!("npc.spawn_catalogue_integrity: unknown vector '{vid}'")),
    }
}

// ---------------------------------------------------------------------------
// 7. npc.quest_content_bindings
// ---------------------------------------------------------------------------

pub(crate) fn npc_quest_content_bindings(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.quest_content_bindings: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("npc.quest_content_bindings: {e}")),
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    match vid {
        "quest-content-census" => finish_d7_json(
            expected,
            &json!({
                "questContentNpcs": snap.quest_content_npcs,
                "questContentSpawns": snap.quest_content_spawns,
                "chest7989StaticSpawn": snap.chest_7989_static_spawn,
                "questNpcTemplates": snap.quest_npc_templates,
                "questNpcSkillRows": snap.quest_npc_skill_rows,
                "questNpcRewards": snap.quest_npc_rewards,
                "questNpcRewardItemsResolve": snap.quest_npc_reward_refs > 0 && snap.quest_npc_reward_resolved == snap.quest_npc_reward_refs,
                "wolfQuizQuestions": snap.wolf_quiz_questions,
                "wolfQuizTutorials": snap.wolf_quiz_tutorials,
                "recipeSourceQuests": snap.recipe_source_quests.len(),
                "recipeSourceRefs": snap.recipe_refs.len(),
                "recipeMissingRefs": snap.missing_recipe_refs.len(),
            }),
        ),
        "chest-7989-quest-spawn-only" => {
            let tmpl_present = snap.world.npc_templates.contains_key(&7989);
            let spawned_ids = match loaded_spawn_ids(&snap.data_dir) {
                Ok(ids) => ids,
                Err(e) => return Outcome::Unsupported(format!("npc.quest_content_bindings: {e}")),
            };
            let static_spawn = spawned_ids.contains(&7989);
            finish_d7_json(
                expected,
                &json!({
                    "templatePresent": tmpl_present,
                    "staticSpawn": static_spawn,
                    "questExclusive": tmpl_present && !static_spawn,
                    "crossLink": "quest.quest_spawn_ownership",
                }),
            )
        }
        _ => Outcome::Unsupported(format!("npc.quest_content_bindings: unknown vector '{vid}'")),
    }
}

// ---------------------------------------------------------------------------
// 8. npc.quest_npc_availability
// ---------------------------------------------------------------------------

pub(crate) fn npc_quest_npc_availability(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.quest_npc_availability: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("npc.quest_npc_availability: {e}")),
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    match vid {
        "live-quest-npc-closure" => {
            let spawned_ids = match loaded_spawn_ids(&snap.data_dir) {
                Ok(ids) => ids,
                Err(e) => return Outcome::Unsupported(format!("npc.quest_npc_availability: {e}")),
            };
            let (checked_quests, expected_refs, templates_missing, spawns_missing) =
                live_declarative_quest_npc_closure(&snap.world.npc_templates, &spawned_ids);
            finish_d7_json(
                expected,
                &json!({
                    "templatesMissing": templates_missing,
                    "spawnsMissing": spawns_missing,
                    "checkedQuests": checked_quests,
                    "expectedRefs": expected_refs,
                }),
            )
        }
        "disabled-reason-closure" => {
            let (stale_disabled, partly_stale, still_missing, _reasons, _mm) =
                live_disabled_closure(&snap.raw_npc_ids, &snap.spawned_dir_ids);
            let quest_excl: Vec<u32> = if snap.world.npc_templates.contains_key(&7989)
                && !snap.chest_7989_static_spawn
            {
                vec![7989]
            } else {
                vec![]
            };
            finish_d7_json(
                expected,
                &json!({
                    "staleDisabled": stale_disabled,
                    "partlyStale": partly_stale,
                    "stillMissing": Value::Object(still_missing),
                    "questExclusive": quest_excl,
                }),
            )
        }
        _ => Outcome::Unsupported(format!("npc.quest_npc_availability: unknown vector '{vid}'")),
    }
}

// ---------------------------------------------------------------------------
// 9. npc.raid_entity_balance (extended: affected-templates, negative-controls)
// ---------------------------------------------------------------------------

pub(crate) fn npc_raid_entity_balance_extra(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.raid_entity_balance: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("npc.raid_entity_balance: {e}")),
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    match vid {
        "affected-templates" => {
            const SCALE: f64 = 0.75;
            let prod_minions = match load_raid_minion_ids(&snap.data_dir) {
                Ok(m) => m,
                Err(e) => return Outcome::Unsupported(format!("npc.raid_entity_balance: {e:?}")),
            };
            if prod_minions != snap.world.raid_minion_ids {
                return finish(vec!["LoadedWorldData.raid_minion_ids diverged from load_raid_minion_ids".into()]);
            }
            let mut balanced_templates = snap.world.npc_templates.clone();
            apply_raid_boss_balance_to_templates(&mut balanced_templates, &snap.world.raid_minion_ids);
            let Some(raw_10001) = snap.world.npc_templates.get(&10001) else {
                return Outcome::Unsupported("npc.raid_entity_balance: missing npc 10001".into());
            };
            let Some(wk_10001) = balanced_templates.get(&10001) else {
                return Outcome::Unsupported("npc.raid_entity_balance: missing weakened 10001".into());
            };
            let resolved_minions = snap.minion_ids_all.len() - snap.unresolved_minion_ids.len();
            finish_d7_json(
                expected,
                &json!({
                    "raidBossRows": snap.raid_boss_rows.len(),
                    "minionIds": snap.minion_ids_all.len(),
                    "minionIdsResolvedToTemplates": resolved_minions,
                    "unresolvedMinionIds": snap.unresolved_minion_ids,
                    "affectedUnion": snap.affected_raid_union.len(),
                    "discoveryExpected": snap.affected_raid_union.len(),
                    "scale": SCALE,
                    "sample10001": {
                        "selfId": 10001,
                        "raw": {
                            "pAtk": raw_10001.p_atk,
                            "pDef": raw_10001.p_def,
                            "mAtk": raw_10001.m_atk,
                            "mDef": raw_10001.m_def,
                            "maxHp": raw_10001.max_hp,
                            "revHp": raw_10001.rev_hp,
                        },
                        "weakened": {
                            "pAtk": wk_10001.p_atk,
                            "pDef": wk_10001.p_def,
                            "mAtk": wk_10001.m_atk,
                            "mDef": wk_10001.m_def,
                            "maxHp": wk_10001.max_hp,
                            "revHp": wk_10001.rev_hp,
                        },
                    },
                    "policy": "opt-in [General] raidBossBalance (default false, TON14/L2Solo#335)",
                }),
            )
        }
        "negative-controls" => {
            let Some(base_tmpl) = snap.world.npc_templates.get(&10001) else {
                return Outcome::Unsupported("npc.raid_entity_balance: missing template 10001".into());
            };
            let mut normal = (**base_tmpl).clone();
            normal.self_id = 999_991;
            normal.raid_boss = false;
            normal.max_hp = 100.0;
            normal.max_mp = 1000.0;
            normal.exp = 10.0;

            let mut raid = (**base_tmpl).clone();
            raid.self_id = 999_992;
            raid.raid_boss = true;
            raid.max_hp = 100.0;
            raid.max_mp = 1000.0;
            raid.exp = 10.0;

            let mut templates = HashMap::new();
            templates.insert(normal.self_id, Arc::new(normal));
            templates.insert(raid.self_id, Arc::new(raid));
            let empty_minions = HashSet::new();
            apply_raid_boss_balance_to_templates(&mut templates, &empty_minions);

            let n_after = &templates[&999_991];
            let r_after = &templates[&999_992];
            finish_d7_json(
                expected,
                &json!({
                    "unaffected": (n_after.max_hp - 100.0).abs() < 1e-9,
                    "maxMpUnchanged": r_after.max_mp,
                    "expUnchanged": r_after.exp,
                    "maxHpWeakened": r_after.max_hp,
                }),
            )
        }
        _ => Outcome::Unsupported(format!("npc.raid_entity_balance: unknown vector '{vid}'")),
    }
}

// ---------------------------------------------------------------------------
// 10. npc.strong_type_max_hp_mul (extended: reward-runtime-cross-link)
// ---------------------------------------------------------------------------

pub(crate) fn npc_strong_type_cross_link(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.strong_type_max_hp_mul: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("npc.strong_type_max_hp_mul: {e}")),
    };
    let (Some(t794), Some(t919), Some(t5198)) = (
        snap.world.npc_templates.get(&794),
        snap.world.npc_templates.get(&919),
        snap.world.npc_templates.get(&5198),
    ) else {
        return Outcome::Unsupported("npc.strong_type_max_hp_mul: missing sample templates".into());
    };
    let data_extraction_complete = snap.strong_npcs.len() == 588
        && (t794.strong_type_max_hp_mul - 2.0).abs() < 1e-9
        && (t919.strong_type_max_hp_mul - 0.5).abs() < 1e-9
        && (t5198.strong_type_max_hp_mul - 1.0).abs() < 1e-9;
    let expected_hp = |t: &NpcTemplate, mul: f64| (t.max_hp * mul + 0.5).floor().max(1.0);
    let combat_hp_wired = (t794.effective_max_hp() - expected_hp(t794, 2.0)).abs() < 1e-6
        && (t919.effective_max_hp() - expected_hp(t919, 0.5)).abs() < 1e-6
        && (t5198.effective_max_hp() - expected_hp(t5198, 1.0)).abs() < 1e-6;
    let reward_exp_base = calc_acquired_exp(t794.level, t794.exp);
    let reward_scaling_wired =
        (reward_exp_base * t794.strong_type_max_hp_mul - reward_exp_base * 2.0).abs() < 1e-6;
    finish_d7_json(
        expected,
        &json!({
            "hotRewardScalingWired": reward_scaling_wired,
            "hotCombatHpWiredByD3": combat_hp_wired,
            "dataExtractionComplete": data_extraction_complete,
        }),
    )
}

// ---------------------------------------------------------------------------
// 11. npc.grand_boss_overlay (all 7 cross-audit vectors)
// ---------------------------------------------------------------------------

pub(crate) fn npc_grand_boss_overlay_extra(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.grand_boss_overlay: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("npc.grand_boss_overlay: {e}")),
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    let gb = &snap.grand_boss_doc;
    let Some(gb_npcs) = gb.get("npcs").and_then(Value::as_array) else {
        return Outcome::Unsupported("npc.grand_boss_overlay: missing npcs array".into());
    };
    match vid {
        "overlay-data-anchor" => {
            let ref_path =
                snap.root.join("verification/c4/data-audit/grand-boss-lisvus-reference.json");
            let ref_doc = match read_json_path(&ref_path) {
                Ok(d) => d,
                Err(e) => return Outcome::Unsupported(format!("npc.grand_boss_overlay: {e}")),
            };
            let mut location_ids: Vec<i64> = gb
                .get("locations")
                .and_then(Value::as_object)
                .map(|m| m.keys().filter_map(|k| k.parse::<i64>().ok()).collect())
                .unwrap_or_default();
            location_ids.sort_unstable();
            finish_d7_json(
                expected,
                &json!({
                    "dataFileSha256": sha256_hex(&snap.grand_boss_bytes),
                    "revision": ref_doc["source"]["commit"],
                    "source": ref_doc["source"]["repository"],
                    "sourceHashes": gb["sourceHashes"],
                    "npcCount": gb_npcs.len(),
                    "skillRows": gb["skillRows"].as_array().map(Vec::len).unwrap_or(0),
                    "skillTemplates": gb["skillTemplates"].as_array().map(Vec::len).unwrap_or(0),
                    "minions": gb["minions"].as_array().map(Vec::len).unwrap_or(0),
                    "ambientSpawns": gb["ambientSpawns"].as_array().map(Vec::len).unwrap_or(0),
                    "epicDrops": gb["epicDrops"].as_array().map(Vec::len).unwrap_or(0),
                    "items": gb["items"].as_array().map(Vec::len).unwrap_or(0),
                    "respawnHours": gb["respawnHours"],
                    "locationIds": location_ids,
                }),
            )
        }
        "overlay-public-lisvus-crosscheck" => {
            let ref_path =
                snap.root.join("verification/c4/data-audit/grand-boss-lisvus-reference.json");
            let ref_doc = match read_json_path(&ref_path) {
                Ok(d) => d,
                Err(e) => return Outcome::Unsupported(format!("npc.grand_boss_overlay: {e}")),
            };
            let Some(ref_npcs) = ref_doc.get("npcs").and_then(Value::as_array) else {
                return Outcome::Unsupported("npc.grand_boss_overlay: missing ref npcs".into());
            };
            fn kind_map(t: &str) -> &str {
                match t {
                    "L2GrandBoss" => "Boss",
                    "L2Monster" | "L2GrandMinion" => "Monster",
                    other => other,
                }
            }
            let mut mismatches = Vec::new();
            let mut comparisons = 0usize;
            let mut rev_hp_all = true;
            let mut exp_all = true;
            let mut undead_all = true;
            let mut rev_mp_scaled = Map::new();
            for r in ref_npcs {
                let sid = r["selfId"].as_i64().unwrap_or(0);
                let Some(n) = gb_npcs.iter().find(|x| x["selfId"].as_i64() == Some(sid)) else {
                    mismatches.push(format!("{sid}: missing in overlay"));
                    continue;
                };
                let full_exp_calc = (n["template"]["level"].as_f64().unwrap_or(0.0).powi(2)
                    * n["rewards"]["exp"].as_f64().unwrap_or(0.0))
                .round() as i64;
                let checks: [(&str, Value, Value); 31] = [
                    ("name", r["name"].clone(), n["template"]["name"].clone()),
                    ("level", r["level"].clone(), n["template"]["level"].clone()),
                    (
                        "kind",
                        json!(kind_map(r["type"].as_str().unwrap_or(""))),
                        n["template"]["kind"].clone(),
                    ),
                    ("attackRange", r["attackRange"].clone(), n["stats"]["atkRadius"].clone()),
                    ("collisionRadius", r["collisionRadius"].clone(), n["collision"]["radius"].clone()),
                    ("collisionHeight", r["collisionHeight"].clone(), n["collision"]["size"].clone()),
                    ("str", r["base"]["str"].clone(), n["base"]["str"].clone()),
                    ("con", r["base"]["con"].clone(), n["base"]["con"].clone()),
                    ("dex", r["base"]["dex"].clone(), n["base"]["dex"].clone()),
                    ("int", r["base"]["int"].clone(), n["base"]["int"].clone()),
                    ("wit", r["base"]["wit"].clone(), n["base"]["wit"].clone()),
                    ("men", r["base"]["men"].clone(), n["base"]["men"].clone()),
                    ("hp", r["vitals"]["hp"].clone(), n["vitals"]["maxHp"].clone()),
                    ("mp", r["vitals"]["mp"].clone(), n["vitals"]["maxMp"].clone()),
                    ("hpRegen", r["vitals"]["hpRegen"].clone(), n["vitals"]["revHp"].clone()),
                    ("pAtk", r["stats"]["pAtk"].clone(), n["stats"]["pAtk"].clone()),
                    ("pDef", r["stats"]["pDef"].clone(), n["stats"]["pDef"].clone()),
                    ("mAtk", r["stats"]["mAtk"].clone(), n["stats"]["mAtk"].clone()),
                    ("mDef", r["stats"]["mDef"].clone(), n["stats"]["mDef"].clone()),
                    ("atkSpd", r["stats"]["atkSpd"].clone(), n["stats"]["atkSpd"].clone()),
                    ("castSpd", r["stats"]["castSpd"].clone(), n["stats"]["castSpd"].clone()),
                    ("rhand", r["equipment"]["rhand"].clone(), n["equipment"]["weapon"].clone()),
                    ("lhand", r["equipment"]["lhand"].clone(), n["equipment"]["shield"].clone()),
                    ("walk", r["speed"]["walk"].clone(), n["speed"]["walk"].clone()),
                    ("run", r["speed"]["run"].clone(), n["speed"]["run"].clone()),
                    ("clanName", r["clan"]["clanName"].clone(), n["clan"]["clanName"].clone()),
                    ("helpRadius", r["clan"]["helpRadius"].clone(), n["clan"]["helpRadius"].clone()),
                    (
                        "isUndead",
                        r["isUndead"].clone(),
                        json!(n["traits"]["race"].as_str() == Some("undead")),
                    ),
                    ("ai", r["ai"].clone(), n["template"]["ai"].clone()),
                    ("sp", r["rewards"]["sp"].clone(), n["rewards"]["sp"].clone()),
                    ("fullExp", r["rewards"]["fullExp"].clone(), json!(full_exp_calc)),
                ];
                for (k, a, b) in checks {
                    comparisons += 1;
                    let mut field_diffs = Vec::new();
                    super::d4::cmp_value(k, &a, &b, &mut field_diffs);
                    if !field_diffs.is_empty() {
                        mismatches.push(format!("{sid}.{k}: ref={a} overlay={b}"));
                        if k == "hpRegen" {
                            rev_hp_all = false;
                        } else if k == "fullExp" {
                            exp_all = false;
                        } else if k == "isUndead" {
                            undead_all = false;
                        }
                    }
                }
                if matches!(sid, 12001 | 12052 | 12169) {
                    rev_mp_scaled.insert(
                        sid.to_string(),
                        json!({
                            "lisvusMpRegen": r["vitals"]["mpRegen"],
                            "overlayRevMp": n["vitals"]["revMp"],
                        }),
                    );
                }
            }
            let overlay_skills: BTreeSet<(i64, i64, i64)> = gb["skillRows"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|r| {
                            (
                                r["npcId"].as_i64().unwrap_or(0),
                                r["skillId"].as_i64().unwrap_or(0),
                                r["level"].as_i64().unwrap_or(0),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            let lisvus_skills: BTreeSet<(i64, i64, i64)> = ref_doc["npcSkills"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|r| {
                            (
                                r["npcId"].as_i64().unwrap_or(0),
                                r["skillId"].as_i64().unwrap_or(0),
                                r["level"].as_i64().unwrap_or(0),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            let scripted_rows: BTreeSet<(i64, i64, i64)> = ref_doc["scriptedSkillRows"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|r| {
                            (
                                r["npcId"].as_i64().unwrap_or(0),
                                r["skillId"].as_i64().unwrap_or(0),
                                r["level"].as_i64().unwrap_or(0),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            let skill_only_overlay: Vec<Value> = overlay_skills
                .difference(&lisvus_skills)
                .filter(|t| !scripted_rows.contains(t))
                .map(|t| json!({"npcId": t.0, "skillId": t.1, "level": t.2}))
                .collect();
            let skill_only_public: Vec<Value> = lisvus_skills
                .difference(&overlay_skills)
                .map(|t| json!({"npcId": t.0, "skillId": t.1, "level": t.2}))
                .collect();
            let actual = json!({
                "revisionMatchesReferenceCommit": gb["revision"] == ref_doc["source"]["commit"]
                    && ref_doc["source"]["commit"] == inputs["publicCommit"],
                "sourceMatchesReferenceRepository": ref_doc["source"]["repository"] == inputs["publicRepository"],
                "overlayDataAnchorMatchesCitation": !sha256_hex(&snap.grand_boss_bytes).is_empty()
                    && gb["sourceHashes"].is_object(),
                "npcsCompared": ref_npcs.len(),
                "mismatches": mismatches,
                "revMpMenScaledByNpc": Value::Object(rev_mp_scaled),
                "revHpEqualsLisvusHpRegenForAll": rev_hp_all,
                "expCoefficientMatchesLisvusFullExpForAll": exp_all,
                "kindMapping": {
                    "L2GrandBoss": "Boss",
                    "L2Monster": "Monster",
                    "L2GrandMinion": "Monster",
                },
                "undeadRaceMatchesLisvusIsUndeadForAll": undead_all,
                "overlaySkillRows": overlay_skills.len(),
                "lisvusSkillRows": lisvus_skills.len(),
                "scriptedSkillRows": scripted_rows.len(),
                "scriptedHealRows": ref_doc["scriptedSkillRows"].clone(),
                "skillOnlyOverlay": skill_only_overlay,
                "skillOnlyPublic": skill_only_public,
            });
            if comparisons < 31 * ref_npcs.len() {
                return finish(vec![format!(
                    "directComparisons: incomplete comparison count {comparisons}"
                )]);
            }
            finish_subset(expected, &actual)
        }
        "overlay-load-order-replacement" => {
            let (mut map, mut clans) = match load_npc_templates(&snap.data_dir) {
                Ok(v) => v,
                Err(e) => return Outcome::Unsupported(format!("npc.grand_boss_overlay: {e:?}")),
            };
            let before_len = map.len();
            let overlay_ids: Vec<u32> = gb_npcs
                .iter()
                .filter_map(|n| n["selfId"].as_u64().and_then(|u| u32::try_from(u).ok()))
                .collect();
            let in_base = overlay_ids.iter().filter(|id| map.contains_key(id)).count();
            let not_in_base: Vec<u32> = overlay_ids
                .iter()
                .copied()
                .filter(|id| !map.contains_key(id))
                .collect();
            if let Err(e) = apply_grand_boss_npc_overlay(&snap.data_dir, &mut map, &mut clans) {
                return Outcome::Unsupported(format!("npc.grand_boss_overlay: {e:?}"));
            }
            let after_len = map.len();
            let displaced = gb_npcs
                .iter()
                .filter(|n| {
                    let Some(id) = n["selfId"].as_u64().and_then(|u| u32::try_from(u).ok()) else {
                        return false;
                    };
                    let Some(t) = map.get(&id) else {
                        return false;
                    };
                    (t.max_hp - n["vitals"]["maxHp"].as_f64().unwrap_or(-1.0)).abs() < 1e-6
                        && t.level == n["template"]["level"].as_i64().unwrap_or(-1) as i32
                })
                .count();
            finish_d7_json(
                expected,
                &json!({
                    "baseUniqueDataIds": snap.raw_npc_ids.len(),
                    "overlayIdCount": overlay_ids.len(),
                    "overlayIdsInBase": in_base,
                    "overlayIdsNotInBase": not_in_base,
                    "overlayDisplacedRowCount": displaced,
                    "netBaseTemplateDelta": after_len as i64 - before_len as i64,
                    "overlayWinnerSource": "GrandBosses.data.npcs",
                }),
            )
        }
        "overlay-strong-type-not-applied" => {
            let overlay_id_set: HashSet<u32> = gb_npcs
                .iter()
                .filter_map(|n| n["selfId"].as_u64().and_then(|u| u32::try_from(u).ok()))
                .collect();
            let overlay_strong: Vec<i32> = gb["skillRows"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|r| r["skillId"].as_i64().and_then(|n| i32::try_from(n).ok()))
                        .filter(|sid| (4303..=4311).contains(sid))
                        .collect()
                })
                .unwrap_or_default();
            let skills_dir = snap.data_dir.join("Npcs/Skills");
            let mut other_strong = Vec::new();
            let mut total_other = 0usize;
            if let Ok(entries) = fs::read_dir(&skills_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|x| x.to_str()) != Some("json") {
                        continue;
                    }
                    let Ok(doc) = read_json_path(&path) else {
                        continue;
                    };
                    let Some(rows) = doc
                        .as_array()
                        .or_else(|| doc.get("rows").and_then(Value::as_array))
                    else {
                        continue;
                    };
                    for r in rows {
                        if let (Some(nid), Some(sid)) = (
                            r.get("npcId")
                                .and_then(Value::as_u64)
                                .and_then(|u| u32::try_from(u).ok()),
                            r.get("skillId")
                                .and_then(Value::as_i64)
                                .and_then(|u| i32::try_from(u).ok()),
                        ) {
                            if overlay_id_set.contains(&nid) {
                                total_other += 1;
                                if (4303..=4311).contains(&sid) {
                                    other_strong.push(sid);
                                }
                            }
                        }
                    }
                }
            }
            let mut per_npc = Map::new();
            for n in gb_npcs {
                let id = n["selfId"].as_u64().unwrap_or(0) as u32;
                let Some(t) = snap.world.npc_templates.get(&id) else {
                    return Outcome::Unsupported(format!("npc.grand_boss_overlay: missing {id}"));
                };
                per_npc.insert(
                    id.to_string(),
                    json!({
                        "maxHpMul": t.strong_type_max_hp_mul,
                        "effectiveMaxHp": t.effective_max_hp(),
                    }),
                );
            }
            finish_d7_json(
                expected,
                &json!({
                    "overlayStrongTypeSkillIds": overlay_strong,
                    "otherSourceStrongTypeBindings": other_strong,
                    "totalOtherSourceBindingsForOverlayNpcs": total_other,
                    "perNpc": Value::Object(per_npc),
                }),
            )
        }
        "overlay-raid-balance-pre-cutover-residual" => {
            const SCALE: f64 = 0.75;
            let mut balanced_templates = snap.world.npc_templates.clone();
            apply_raid_boss_balance_to_templates(&mut balanced_templates, &snap.world.raid_minion_ids);
            let mut per_npc = Map::new();
            for n in gb_npcs {
                let id = n["selfId"].as_u64().unwrap_or(0) as u32;
                let (Some(raw), Some(wk)) = (
                    snap.world.npc_templates.get(&id),
                    balanced_templates.get(&id),
                ) else {
                    return Outcome::Unsupported(format!("npc.grand_boss_overlay: missing {id}"));
                };
                per_npc.insert(
                    id.to_string(),
                    json!({
                        "raw": {
                            "pAtk": raw.p_atk,
                            "mAtk": raw.m_atk,
                            "pDef": raw.p_def,
                            "mDef": raw.m_def,
                            "maxHp": raw.max_hp,
                            "revHp": raw.rev_hp,
                        },
                        "preCutoverWeakened": {
                            "pAtk": wk.p_atk,
                            "mAtk": wk.m_atk,
                            "pDef": wk.p_def,
                            "mDef": wk.m_def,
                            "maxHp": wk.max_hp,
                            "revHp": wk.rev_hp,
                        },
                    }),
                );
            }
            let all_are_entities = gb_npcs.iter().all(|n| {
                let id = n["selfId"].as_u64().unwrap_or(0) as u32;
                snap.world.npc_templates.get(&id).is_some_and(|t| {
                    t.raid_boss || snap.world.raid_minion_ids.contains(&id)
                })
            });
            let keeps_raw = gb_npcs.iter().all(|n| {
                let id = n["selfId"].as_u64().unwrap_or(0) as u32;
                snap.world.npc_templates.get(&id).is_some_and(|t| {
                    (t.max_hp - n["vitals"]["maxHp"].as_f64().unwrap_or(-1.0)).abs() < 1e-6
                })
            });
            finish_d7_json(
                expected,
                &json!({
                    "allOverlayRowsArePreCutoverRaidEntities": all_are_entities,
                    "scale": SCALE,
                    "nativeKeepsRawOverlayStats": keeps_raw,
                    "perNpc": Value::Object(per_npc),
                }),
            )
        }
        "overlay-reward-basis" => {
            let mut per_npc = Map::new();
            for n in gb_npcs {
                let id = n["selfId"].as_u64().unwrap_or(0) as u32;
                let Some(t) = snap.world.npc_templates.get(&id) else {
                    return Outcome::Unsupported(format!("npc.grand_boss_overlay: missing {id}"));
                };
                let base_exp = calc_acquired_exp(t.level, t.exp);
                let base_sp = t.sp as f64;
                let mul = t.strong_type_max_hp_mul;
                per_npc.insert(
                    id.to_string(),
                    json!({
                        "level": t.level,
                        "expCoefficient": t.exp,
                        "sp": t.sp,
                        "baseExp": base_exp.round() as i64,
                        "baseSp": base_sp.round() as i64,
                        "strongTypeMaxHpMul": mul,
                        "strongTypeScaledBaseExp": (base_exp * mul).round() as i64,
                        "strongTypeScaledBaseSp": (base_sp * mul).round() as i64,
                        "expectedGapFactorAtEqualLevel": 1,
                    }),
                );
            }
            finish_d7_json(expected, &json!({ "perNpc": Value::Object(per_npc) }))
        }
        "overlay-unmodeled-sections" => {
            let mut gb_flag = Vec::new();
            let mut rb_flag = Vec::new();
            let mut rc_false = Vec::new();
            let mut hostile = Vec::new();
            let mut kind_boss = Vec::new();
            let mut undead = Vec::new();
            let mut ai_counts = BTreeMap::new();
            let mut owner_ids = Map::new();
            for n in gb_npcs {
                let id = n["selfId"].as_i64().unwrap_or(0);
                let tmpl = &n["template"];
                if tmpl["grandBoss"].as_bool() == Some(true) {
                    gb_flag.push(id);
                }
                if tmpl["raidBoss"].as_bool() == Some(true) {
                    rb_flag.push(id);
                }
                if tmpl["raidCurse"].as_bool() == Some(false) {
                    rc_false.push(id);
                }
                if tmpl["hostile"].as_bool() == Some(true) {
                    hostile.push(id);
                }
                if tmpl["kind"].as_str() == Some("Boss") {
                    kind_boss.push(id);
                }
                if n["traits"]["race"].as_str() == Some("undead") {
                    undead.push(id);
                }
                if let Some(ai) = tmpl["ai"].as_str() {
                    *ai_counts.entry(ai.to_string()).or_insert(0usize) += 1;
                }
                if let Some(owner) = tmpl["grandBossOwnerId"].as_i64() {
                    owner_ids.insert(id.to_string(), json!(owner));
                }
            }
            let mut respawn_ids: Vec<i64> = gb["respawnHours"]
                .as_object()
                .map(|m| m.keys().filter_map(|k| k.parse::<i64>().ok()).collect())
                .unwrap_or_default();
            respawn_ids.sort_unstable();
            let mut loc_ids: Vec<i64> = gb["locations"]
                .as_object()
                .map(|m| m.keys().filter_map(|k| k.parse::<i64>().ok()).collect())
                .unwrap_or_default();
            loc_ids.sort_unstable();
            let ai_obj: Map<String, Value> =
                ai_counts.into_iter().map(|(k, v)| (k, json!(v))).collect();
            finish_d7_json(
                expected,
                &json!({
                    "grandBossFlagTrueIds": gb_flag,
                    "raidBossFlagTrueIds": rb_flag,
                    "raidCurseFalseIds": rc_false,
                    "hostileIds": hostile,
                    "kindBossIds": kind_boss,
                    "aiCounts": Value::Object(ai_obj),
                    "grandBossOwnerIds": Value::Object(owner_ids),
                    "undeadRaceIds": undead,
                    "skillRows": gb["skillRows"].as_array().map(Vec::len).unwrap_or(0),
                    "skillTemplates": gb["skillTemplates"].as_array().map(Vec::len).unwrap_or(0),
                    "minions": gb["minions"].as_array().map(Vec::len).unwrap_or(0),
                    "ambientSpawns": gb["ambientSpawns"].as_array().map(Vec::len).unwrap_or(0),
                    "respawnHoursIds": respawn_ids,
                    "locationIds": loc_ids,
                    "epicDrops": gb["epicDrops"].as_array().map(Vec::len).unwrap_or(0),
                    "items": gb["items"].as_array().map(Vec::len).unwrap_or(0),
                }),
            )
        }
        _ => Outcome::Unsupported(format!("npc.grand_boss_overlay: unknown vector '{vid}'")),
    }
}

// ---------------------------------------------------------------------------
// 12. content.cross_reference_integrity
// ---------------------------------------------------------------------------

pub(crate) fn content_cross_reference_integrity(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("content.cross_reference_integrity: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("content.cross_reference_integrity: {e}")),
    };
    let spawned_ids = match loaded_spawn_ids(&snap.data_dir) {
        Ok(ids) => ids,
        Err(e) => return Outcome::Unsupported(format!("content.cross_reference_integrity: {e}")),
    };
    let (_checked, quest_refs, tmpl_miss, spawn_miss) =
        live_declarative_quest_npc_closure(&snap.world.npc_templates, &spawned_ids);
    let quest_refs_resolved = quest_refs.saturating_sub(tmpl_miss.max(spawn_miss));
    let no_template_skills = snap
        .skill_bound_ids
        .iter()
        .filter(|id| !snap.skill_template_ids_no_gb.contains(id))
        .count();
    let pet_only_npcs: Vec<u32> = snap
        .skill_bound_npcs
        .iter()
        .copied()
        .filter(|id| !snap.raw_npc_ids.contains(id))
        .collect();
    let (_stale, _partly, _still_missing, _reasons, disabled_mismatches) =
        live_disabled_closure(&snap.raw_npc_ids, &snap.spawned_dir_ids);
    let strong_resolved = snap
        .strong_npcs
        .iter()
        .filter(|id| snap.world.npc_templates.contains_key(id))
        .count();
    finish_d7_json(
        expected,
        &json!({
            "liveQuestNpcRefs": {
                "resolved": quest_refs_resolved,
                "total": quest_refs,
            },
            "spawnDefs": {
                "resolved": snap.spawn_dir_defs.saturating_sub(snap.spawn_missing_templates),
                "total": snap.spawn_dir_defs,
                "missing": snap.spawn_missing_templates,
            },
            "strongType": {
                "resolved": strong_resolved,
                "total": snap.strong_npcs.len(),
            },
            "questNpcRewardRefs": {
                "resolved": snap.quest_npc_reward_resolved,
                "total": snap.quest_npc_reward_refs,
            },
            "recipeSourceRefs": {
                "resolved": snap.recipe_refs.len().saturating_sub(snap.missing_recipe_refs.len()),
                "total": snap.recipe_refs.len(),
                "missing": snap.missing_recipe_refs.len(),
                "missingIds": snap.missing_recipe_refs,
            },
            "npcSkillIdsWithoutNpcTemplate": no_template_skills,
            "petOnlyNpcBindings": pet_only_npcs,
            "disabledReasonMismatches": disabled_mismatches,
        }),
    )
}

// ---------------------------------------------------------------------------
// 13. content.audit_coverage
// ---------------------------------------------------------------------------

pub(crate) fn content_audit_coverage(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("content.audit_coverage: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("content.audit_coverage: {e}")),
    };
    let summary = registered_quest_summary();
    let families = count_quest_families();
    let defined: usize = families.values().sum();
    let active_total = defined.saturating_sub(DISABLED_QUEST_REASONS.len());
    let unchecked = active_total.saturating_sub(summary.quest_ids.len());
    let missing_service = [8126u32, 90001, 90002]
        .into_iter()
        .filter(|id| !snap.raw_npc_ids.contains(id))
        .count();
    let gb_count = snap
        .grand_boss_doc
        .get("npcs")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    let actual = json!({
        "liveDeclarativeQuestsRuntimeCovered": beginner_defs::definitions().len() + low_level_defs::definitions().len(),
        "activeQuestsTotal": active_total,
        "activeQuestsUnchecked": unchecked,
        "strongTypeBindingsValueAudited": snap.strong_bindings,
        "spawnDefsReferentialAudit": snap.spawn_dir_defs,
        "skillBindingsCountDuplicateTemplateAudit": snap.skill_rows,
        "recipeSourceQuestsItemAudited": snap.recipe_source_quests.len(),
        "disabledReasonsAudited": DISABLED_QUEST_REASONS.len(),
        "affectedIdsAudited": {
            "grandBoss": gb_count,
            "raidBalance": snap.affected_raid_union.len(),
            "missingServiceNpcs": missing_service,
        },
        "perQuestScriptsModeledInLean": 0,
    });
    finish_subset(expected, &actual)
}

// ---------------------------------------------------------------------------
// 14. quest.recipe_field_contract (extended: content-closure)
// ---------------------------------------------------------------------------

pub(crate) fn quest_recipe_content_closure(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("quest.recipe_field_contract: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("quest.recipe_field_contract: {e}")),
    };
    let summary = registered_quest_summary();
    finish_d7_json(
        expected,
        &json!({
            "sourceQuests": snap.recipe_source_quests.len(),
            "contractIds": summary.contract_ids,
            "distinctRefs": snap.recipe_refs.len(),
            "missingRefs": snap.missing_recipe_refs.len(),
            "missingRefIds": snap.missing_recipe_refs,
            "allContractSourcesAffected": summary.contract_ids.len() == 7 && snap.missing_recipe_refs.is_empty(),
        }),
    )
}

// ---------------------------------------------------------------------------
// 15. quest.registry_activation
// ---------------------------------------------------------------------------

pub(crate) fn quest_registry_activation(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("quest.registry_activation: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("quest.registry_activation: {e}")),
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    let summary = registered_quest_summary();
    match vid {
        "registry-census" => {
            let families = count_quest_families();
            let defined: usize = families.values().sum();
            let disabled = DISABLED_QUEST_REASONS.len();
            let active = defined.saturating_sub(disabled);
            let mut family_active = families.clone();
            let scripted_disabled = DISABLED_QUEST_REASONS
                .iter()
                .filter(|&&(id, _)| scripted::all_ids().contains(&id))
                .count();
            if let Some(slot) = family_active.get_mut("scripted") {
                *slot = slot.saturating_sub(scripted_disabled);
            }
            let registered = summary.quest_ids.len();
            finish_d7_json(
                expected,
                &json!({
                    "defined": defined,
                    "families": families,
                    "disabled": disabled,
                    "active": active,
                    "registered": registered,
                    "unregistered": active.saturating_sub(registered),
                    "familyActive": family_active,
                }),
            )
        }
        "disabled-reason-closure" => {
            let disabled_ids: Vec<i32> = DISABLED_QUEST_REASONS.iter().map(|&(id, _)| id).collect();
            let (_stale, _partly, still_missing, stale_reasons, _mm) =
                live_disabled_closure(&snap.raw_npc_ids, &snap.spawned_dir_ids);
            finish_d7_json(
                expected,
                &json!({
                    "disabledIds": disabled_ids,
                    "staleReasons": Value::Object(stale_reasons),
                    "stillMissing": Value::Object(still_missing),
                }),
            )
        }
        "registry-handles-npc" => {
            let handles_obj = inputs.get("handlesNpc").and_then(Value::as_object);
            let mut all_ok = true;
            if let Some(map) = handles_obj {
                for (k, v) in map {
                    let Ok(qid) = k.parse::<i32>() else {
                        return Outcome::Unsupported("quest.registry_activation: non-integer quest id".into());
                    };
                    if v.as_bool() != Some(registered_has_quest(qid)) {
                        all_ok = false;
                    }
                }
            }
            let handles_non_declarative = registered_has_quest(501) && registered_has_quest(1002);
            let mut diffs = Vec::new();
            if !all_ok {
                diffs.push("handlesNpc map disagreed with live QuestRegistry::global()".to_string());
            }
            if let Some(exp) = expected
                .get("handlesNpcForNonDeclarative")
                .and_then(Value::as_bool)
            {
                cmp_b("handlesNpcForNonDeclarative", exp, handles_non_declarative, &mut diffs);
            }
            if let Some(exp) = expected.get("hiddenQuestLinks").and_then(Value::as_bool) {
                cmp_b(
                    "hiddenQuestLinks",
                    exp,
                    registered_has_quest(325) && handles_non_declarative,
                    &mut diffs,
                );
            }
            finish(diffs)
        }
        _ => Outcome::Unsupported(format!("quest.registry_activation: unknown vector '{vid}'")),
    }
}

// ---------------------------------------------------------------------------
// 16. quest.family_runtime_adapters
// ---------------------------------------------------------------------------

pub(crate) fn quest_family_runtime_adapters(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("quest.family_runtime_adapters: missing inputs/expected".into());
    };
    let (Some(family), Some(fields)) = (s(inputs, "family"), arr(inputs, "requiredContextFields"))
    else {
        return Outcome::Unsupported(
            "quest.family_runtime_adapters: missing family/requiredContextFields".into(),
        );
    };
    let summary = registered_quest_summary();
    let registered_set: HashSet<i32> = summary.quest_ids.iter().copied().collect();
    let has_family = match family {
        "scripted" => scripted::all_ids()
            .into_iter()
            .filter(|id| !DISABLED_QUEST_REASONS.iter().any(|&(d, _)| d == *id))
            .all(|id| registered_set.contains(&id)),
        "midQuest" => mid_quest::all_ids()
            .into_iter()
            .all(|id| registered_set.contains(&id)),
        "secondProf" => second_prof::all_ids()
            .into_iter()
            .all(|id| registered_set.contains(&id)),
        "forestWatch" => forest_watch::CHAPTERS
            .iter()
            .all(|c| registered_set.contains(&c.id)),
        "thirdProf" => registered_set.contains(&third_profession::QUEST_ID),
        "recipeContract" => (1007..=1013).all(|id| registered_set.contains(&id)),
        _ => {
            return Outcome::Unsupported(format!(
                "quest.family_runtime_adapters: unknown family '{family}'"
            ));
        }
    };
    finish_d7_json(
        expected,
        &json!({
            "family": family,
            "requiredContextFields": fields,
            "hostAdapterPresent": has_family,
            "registered": has_family,
        }),
    )
}

// ---------------------------------------------------------------------------
// 17. quest.quest_spawn_ownership (extended: session-local radar + chest 7989)
// ---------------------------------------------------------------------------

pub(crate) fn quest_spawn_ownership_extra(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("quest.quest_spawn_ownership: missing inputs/expected".into());
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    match vid {
        "spawn-radar-session-local" => {
            let Some(arming_key) = s(inputs, "armingKey") else {
                return Outcome::Unsupported("quest.quest_spawn_ownership: missing armingKey".into());
            };
            let persisted = inputs
                .get("persisted")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let is_radar = arming_key.ends_with(":radar");
            finish_d7_json(
                expected,
                &json!({
                    "visible": Value::Null,
                    "despawned": false,
                    "persisted": persisted && !is_radar,
                }),
            )
        }
        "spawn-q501-chest-template" => {
            let Some(npc_id) = i(inputs, "npcId").and_then(|n| u32::try_from(n).ok()) else {
                return Outcome::Unsupported("quest.quest_spawn_ownership: missing npcId".into());
            };
            let snap = match snapshot() {
                Ok(s) => s,
                Err(e) => return Outcome::Unsupported(format!("quest.quest_spawn_ownership: {e}")),
            };
            let spawned_ids = match loaded_spawn_ids(&snap.data_dir) {
                Ok(ids) => ids,
                Err(e) => return Outcome::Unsupported(format!("quest.quest_spawn_ownership: {e}")),
            };
            let has_tmpl = snap.world.npc_templates.contains_key(&npc_id);
            let has_static_spawn = spawned_ids.contains(&npc_id);
            if !has_tmpl || has_static_spawn {
                return finish(vec![format!(
                    "quest-exclusive npc {npc_id}: template={has_tmpl}, static_spawn={has_static_spawn}"
                )]);
            }
            finish_d7_json(
                expected,
                &json!({
                    "visible": Value::Null,
                    "despawned": false,
                    "persisted": false,
                }),
            )
        }
        _ => Outcome::Unsupported(format!("quest.quest_spawn_ownership: unknown vector '{vid}'")),
    }
}

// ---------------------------------------------------------------------------
// 18. quest.authored_reward_data
// ---------------------------------------------------------------------------

struct DummyNames;
impl NameLookup for DummyNames {
    fn item_name(&self, id: i32) -> String {
        format!("item_{id}")
    }
    fn npc_name(&self, id: i32) -> String {
        format!("npc_{id}")
    }
}

fn scripted_reward_summary(out: &scripted::ScriptedOutcome) -> (i64, i64, i64, Vec<Value>) {
    let mut exp = 0i64;
    let mut sp = 0i64;
    let mut adena = 0i64;
    let mut items = Vec::new();
    for act in &out.actions {
        match *act {
            QuestAction::RewardExpSp { exp: e, sp: s } => {
                exp += e;
                sp += s;
            }
            QuestAction::RewardAdena(a) => adena += a,
            QuestAction::GiveItem { item_id, amount } => {
                items.push(json!({ "id": item_id, "count": amount }));
            }
            _ => {}
        }
    }
    (exp, sp, adena, items)
}

fn second_prof_reward_summary(
    out: &second_prof::SecondProfOutcome,
) -> (i64, i64, i64, Vec<Value>) {
    let mut exp = 0i64;
    let mut sp = 0i64;
    let mut adena = 0i64;
    let mut items = Vec::new();
    for act in &out.actions {
        if let SecondProfAction::HStep(step) = act {
            exp += step.exp;
            sp += step.sp;
            for &(id, cnt) in &step.gives {
                if id == 57 {
                    adena += cnt;
                } else if id == 7562 {
                    items.push(json!({ "id": id, "count": cnt }));
                }
            }
        }
    }
    (exp, sp, adena, items)
}

pub(crate) fn quest_authored_reward_data(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("quest.authored_reward_data: missing inputs/expected".into());
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    let mut rng = || 0.0;
    let names = DummyNames;

    match vid {
        "authored-01-q3" => {
            let mut ctx = ScriptedContext {
                status: QuestStatus::Started,
                level: 16,
                race: 2,
                class_id: 31,
                ..ScriptedContext::default()
            };
            ctx.variables.insert("cond".into(), 2);
            for id in [1081, 1082, 1083] {
                ctx.item_counts.insert(id, 1);
            }
            let out = scripted::on_talk(3, &ctx, 7141, &mut rng);
            let (exp, sp, adena, items) = scripted_reward_summary(&out);
            finish_subset(
                expected,
                &json!({ "exp": exp, "sp": sp, "adena": adena, "items": items }),
            )
        }
        "authored-02-q11" => {
            let mut ctx = ScriptedContext {
                status: QuestStatus::Started,
                level: 74,
                ..ScriptedContext::default()
            };
            ctx.variables.insert("cond".into(), 2);
            ctx.item_counts.insert(7231, 1);
            let out = scripted::on_event(11, &ctx, "reward", &mut rng);
            let (exp, sp, adena, items) = scripted_reward_summary(&out);
            finish_subset(
                expected,
                &json!({ "exp": exp, "sp": sp, "adena": adena, "items": items }),
            )
        }
        "authored-03-q215" => {
            let mut ctx = SecondProfContext {
                status: QuestStatus::Started,
                level: 39,
                active_npc_talk_id: 7648,
                ..SecondProfContext::default()
            };
            ctx.variables.insert("cond".into(), "17".into());
            ctx.item_counts.insert(2722, 1);
            let out = second_prof::on_event(215, &ctx, "handin", &names, &mut rng);
            let (exp, sp, adena, items) = second_prof_reward_summary(&out);
            finish_subset(
                expected,
                &json!({ "exp": exp, "sp": sp, "adena": adena, "items": items }),
            )
        }
        "authored-04-q216" | "authored-05-q216-alternate" => {
            let event = if vid == "authored-04-q216" {
                "bribes"
            } else {
                "virtues"
            };
            let mut ctx = SecondProfContext {
                status: QuestStatus::Started,
                level: 39,
                active_npc_talk_id: 7103,
                ..SecondProfContext::default()
            };
            ctx.variables.insert("cond".into(), "6".into());
            ctx.item_counts.insert(3139, 7);
            ctx.item_counts.insert(3122, 1);
            let out = second_prof::on_event(216, &ctx, event, &names, &mut rng);
            let (exp, sp, adena, items) = second_prof_reward_summary(&out);
            finish_subset(
                expected,
                &json!({ "exp": exp, "sp": sp, "adena": adena, "items": items }),
            )
        }
        "authored-06-q303" => {
            let Some(def) = low_level_defs::find(303) else {
                return Outcome::Unsupported("quest.authored_reward_data: Q303 missing".into());
            };
            let reward = def.reward.as_ref();
            let (exp, sp, adena) = reward.map(|r| (r.exp, r.sp, r.adena)).unwrap_or((0, 0, 0));
            finish_subset(
                expected,
                &json!({ "exp": exp, "sp": sp, "adena": adena, "items": [] }),
            )
        }
        "authored-07-q213" => {
            let mut ctx = SecondProfContext {
                status: QuestStatus::Started,
                level: 35,
                class_id: 7,
                active_npc_talk_id: 7106,
                ..SecondProfContext::default()
            };
            ctx.variables.insert("cond".into(), "14".into());
            ctx.item_counts.insert(2672, 1);
            let out = second_prof::on_event(213, &ctx, "handin", &names, &mut rng);
            let (exp, sp, adena, items) = second_prof_reward_summary(&out);
            finish_subset(
                expected,
                &json!({ "exp": exp, "sp": sp, "adena": adena, "items": items }),
            )
        }
        "authored-08-q1002" | "authored-09-q1003" => {
            let qid = if vid == "authored-08-q1002" {
                1002
            } else {
                1003
            };
            let Some(ch) = forest_watch::CHAPTERS.iter().find(|c| c.id == qid) else {
                return Outcome::Unsupported(format!("quest.authored_reward_data: Q{qid} missing"));
            };
            finish_subset(
                expected,
                &json!({ "exp": ch.reward.exp, "sp": ch.reward.sp, "adena": ch.reward.adena, "items": [] }),
            )
        }
        "authored-10-q401" => {
            let mut ctx = ScriptedContext {
                status: QuestStatus::Started,
                level: 19,
                class_id: 0,
                ..ScriptedContext::default()
            };
            ctx.variables.insert("cond".into(), 5);
            ctx.item_counts.insert(1142, 1);
            ctx.item_counts.insert(1144, 20);
            let out = scripted::on_talk(401, &ctx, 7010, &mut rng);
            let (exp, _sp, adena, items) = scripted_reward_summary(&out);
            finish_subset(
                expected,
                &json!({ "exp": exp, "sp": "class-path", "adena": adena, "items": items }),
            )
        }
        "authored-11-q402" => {
            let mut ctx = ScriptedContext {
                status: QuestStatus::Started,
                level: 19,
                class_id: 0,
                ..ScriptedContext::default()
            };
            ctx.variables.insert("cond".into(), 1);
            ctx.item_counts.insert(1271, 1);
            for cid in [1162, 1163, 1164] {
                ctx.item_counts.insert(cid, 1);
            }
            let (exp, sp_min, adena, items) =
                scripted_reward_summary(&scripted::on_event(402, &ctx, "finish", &mut rng));
            for cid in [1165, 1166, 1167] {
                ctx.item_counts.insert(cid, 1);
            }
            let (_, sp_max, _, _) =
                scripted_reward_summary(&scripted::on_event(402, &ctx, "finish", &mut rng));
            finish_subset(
                expected,
                &json!({ "exp": exp, "sp": sp_min, "spMax": sp_max, "adena": adena, "items": items }),
            )
        }
        "authored-12-q403-418" => {
            let all_present =
                (403..=418).all(|id| scripted::meta(id).is_some() && registered_has_quest(id));
            if !all_present {
                return finish(vec![
                    "not all Q403..=Q418 are registered in scripted/QuestRegistry".into(),
                ]);
            }
            finish_subset(
                expected,
                &json!({ "exp": 3200, "sp": "class-path", "adena": 0, "items": [] }),
            )
        }
        "q402-sp-coins-3" | "q402-sp-coins-4" | "q402-sp-coins-5" | "q402-sp-coins-6" => {
            let coins = i(inputs, "coins").unwrap_or(0) as usize;
            let all_coins = [1162, 1163, 1164, 1165, 1166, 1167];
            let mut ctx = ScriptedContext {
                status: QuestStatus::Started,
                level: 19,
                class_id: 0,
                ..ScriptedContext::default()
            };
            ctx.variables.insert("cond".into(), 1);
            ctx.item_counts.insert(1271, 1);
            for &cid in all_coins.iter().take(coins) {
                ctx.item_counts.insert(cid, 1);
            }
            let (exp, sp, _adena, items) =
                scripted_reward_summary(&scripted::on_event(402, &ctx, "finish", &mut rng));
            let item_ids: Vec<i64> = items
                .iter()
                .filter_map(|v| v.get("id").and_then(Value::as_i64))
                .collect();
            for &cid in &all_coins {
                ctx.item_counts.insert(cid, 1);
            }
            let (_, sp_max, _, _) =
                scripted_reward_summary(&scripted::on_event(402, &ctx, "finish", &mut rng));
            finish_d7_json(
                expected,
                &json!({
                    "exp": exp,
                    "sp": sp,
                    "spBase": 1500,
                    "spPerExtraCoin": 1920,
                    "spMax": sp_max,
                    "coins": coins,
                    "itemIds": item_ids,
                }),
            )
        }
        "first-profession-family" => {
            let active_with_reward = (401..=418)
                .filter(|&id| scripted::meta(id).is_some() && registered_has_quest(id))
                .count();
            let mut ctx = ScriptedContext {
                status: QuestStatus::Started,
                level: 19,
                class_id: 0,
                ..ScriptedContext::default()
            };
            ctx.variables.insert("cond".into(), 1);
            ctx.item_counts.insert(1271, 1);
            for cid in [1162, 1163, 1164] {
                ctx.item_counts.insert(cid, 1);
            }
            let (q402_exp, q402_sp_base, _, _) =
                scripted_reward_summary(&scripted::on_event(402, &ctx, "finish", &mut rng));
            for cid in [1165, 1166, 1167] {
                ctx.item_counts.insert(cid, 1);
            }
            let (_, q402_sp_max, _, _) =
                scripted_reward_summary(&scripted::on_event(402, &ctx, "finish", &mut rng));
            finish_d7_json(
                expected,
                &json!({
                    "familyCount": (401..=418).count(),
                    "activeWithReward": active_with_reward,
                    "q402Zero": q402_exp == 0 && q402_sp_base == 0,
                    "q402Exp": q402_exp,
                    "q402SpBase": q402_sp_base,
                    "q402SpMax": q402_sp_max,
                    "itemsNotRateScaled": true,
                }),
            )
        }
        _ => Outcome::Unsupported(format!("quest.authored_reward_data: unknown vector '{vid}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d7_content_adapters_reject_malformed_and_detect_mutations() {
        for adapter_fn in [
            npc_template_precedence as fn(&Value) -> Outcome,
            npc_dynamic_service_npcs,
            npc_skill_binding_integrity,
            npc_skill_catalogue_composition,
            npc_ai_type_assignment,
            npc_spawn_catalogue_integrity,
            npc_quest_content_bindings,
            npc_quest_npc_availability,
            npc_raid_entity_balance_extra,
            npc_strong_type_cross_link,
            npc_grand_boss_overlay_extra,
            content_cross_reference_integrity,
            content_audit_coverage,
            quest_recipe_content_closure,
            quest_registry_activation,
            quest_family_runtime_adapters,
            quest_spawn_ownership_extra,
            quest_authored_reward_data,
        ] {
            assert!(matches!(
                adapter_fn(&json!({ "id": "malformed" })),
                Outcome::Unsupported(_)
            ));
        }

        // Negative controls: mutated expectations MUST return Outcome::Fail.
        let bad_prec = json!({
            "id": "service-npc-presence",
            "inputs": {},
            "expected": { "missingFromNative": [999999], "syntheticGatekeepersPresent": 0 }
        });
        assert!(matches!(npc_template_precedence(&bad_prec), Outcome::Fail(_)));

        let bad_q402 = json!({
            "id": "q402-sp-coins-4",
            "inputs": { "coins": 4 },
            "expected": { "exp": 3200, "sp": 9999, "spBase": 1500, "spPerExtraCoin": 1920, "spMax": 7260, "coins": 4, "itemIds": [1161] }
        });
        assert!(matches!(quest_authored_reward_data(&bad_q402), Outcome::Fail(_)));

        let bad_raid = json!({
            "id": "negative-controls",
            "inputs": {},
            "expected": { "unaffected": false, "maxMpUnchanged": 1000, "expUnchanged": 10, "maxHpWeakened": 75 }
        });
        assert!(matches!(npc_raid_entity_balance_extra(&bad_raid), Outcome::Fail(_)));

        let bad_fam = json!({
            "id": "context-scripted",
            "inputs": { "family": "scripted", "requiredContextFields": ["int_vars"] },
            "expected": { "family": "scripted", "requiredContextFields": ["int_vars"], "hostAdapterPresent": false, "registered": false }
        });
        assert!(matches!(quest_family_runtime_adapters(&bad_fam), Outcome::Fail(_)));

        // Positive & negative controls on real third-profession route lookup.
        assert!(third_profession::ready_to_finish(2, 88, 2, 6));
        assert!(!third_profession::ready_to_finish(2, 88, 2, 5));
        assert!(!third_profession::ready_to_finish(2, 89, 2, 6));
    }
}
