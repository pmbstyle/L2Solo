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
use l2_cold_world_core::rewards::{calc_acquired_exp, calc_strong_type_kill_rewards};
use l2_quest_core::declarative::{compiled_meta, NameLookup, QuestStatus};
use l2_quest_core::registry::DISABLED_QUEST_REASONS;
use l2_quest_core::runtime_rules::evaluate_quest_spawn_ownership;
use l2_quest_core::scripted::{self, QuestAction, ScriptedContext};
use l2_quest_core::second_prof::{self, SecondProfAction, SecondProfContext};
use l2_quest_core::{
    beginner_defs, forest_watch, low_level_defs, mid_quest, recipe_quests_a, recipe_quests_s,
    third_profession,
};
use l2_server::data_loader::{
    apply_grand_boss_npc_overlay, apply_raid_boss_balance_to_templates,
    collect_npc_skill_bindings, load_dynamic_world_extra_spawns, load_npc_ai_types,
    load_npc_combat_skills, load_npc_spawns, load_npc_strong_type_data, load_npc_templates,
    load_raid_minion_ids, load_random_spawn_chests, load_rift_room_spawns, load_sepulcher_spawns,
    load_seven_signs_npcs, load_ssq_dynamic_spawns, synthetic_late_town_npc_ids,
    synthetic_ziggurat_npc_ids, LoadedWorldData, NpcTemplate, SpawnPeriod,
};
use l2_server::game_server::{
    probe_quest_family_context_fields, registered_handles_npc_for_quest, registered_has_quest,
    registered_npc_ids_for_quest, registered_quest_summary, resolve_quest_action_item_give,
};
use serde_json::{json, Map, Value};

use super::d7::{d7_repo_root, d7_resolve_repo_file, finish_d7_json, parts};
use crate::{arr, cmp_b, finish, i, s, Outcome};

// ---------------------------------------------------------------------------
// Cached real-world loaders (initialized once per process)
// ---------------------------------------------------------------------------

const DYNAMIC_SPAWN_FILES: [&str; 3] = [
    "c4_dimensional_rift.json",
    "c4_four_sepulchers.json",
    "c4_ssq_dynamic.json",
];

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
    spawn_static_areas: usize,
    spawn_static_defs: usize,
    spawn_static_instances: u64,
    spawn_dyn_areas: usize,
    spawn_dyn_defs: usize,
    spawn_dyn_instances: u64,
    spawn_missing_templates: usize,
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

    let mut ssq_templates = load_npc_templates(&data_dir)
        .map_err(|e| format!("load_npc_templates: {e:?}"))?
        .0;
    load_seven_signs_npcs(&data_dir, &mut ssq_templates, &[])
        .map_err(|e| format!("load_seven_signs_npcs: {e:?}"))?;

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
    let mut spawn_static_areas = 0usize;
    let mut spawn_static_defs = 0usize;
    let mut spawn_static_instances = 0u64;
    let mut spawn_dyn_areas = 0usize;
    let mut spawn_dyn_defs = 0usize;
    let mut spawn_dyn_instances = 0u64;
    let mut spawn_missing_templates = 0usize;
    let mut spawned_dir_ids = BTreeSet::new();
    for entry in spawn_entries {
        let path = entry.path();
        let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let is_dotfile = fname.starts_with('.');
        if is_dotfile || !path.is_file() || path.extension().and_then(|x| x.to_str()) != Some("json")
        {
            continue;
        }
        let file_dynamic = DYNAMIC_SPAWN_FILES.contains(&fname);
        spawn_dir_files += 1;
        let doc = read_json_path(&path)?;
        let Some(areas) = doc.as_array() else {
            continue;
        };
        for area in areas {
            let is_dynamic = file_dynamic
                || area.get("dynamic").and_then(Value::as_bool) == Some(true)
                || area.get("randomSpawn").and_then(Value::as_bool) == Some(true);
            spawn_dir_areas += 1;
            if is_dynamic {
                spawn_dyn_areas += 1;
            } else {
                spawn_static_areas += 1;
            }
            if let Some(spawns) = area.get("spawns").and_then(Value::as_array) {
                for sp in spawns {
                    spawn_dir_defs += 1;
                    if is_dynamic {
                        spawn_dyn_defs += 1;
                    } else {
                        spawn_static_defs += 1;
                    }
                    let sid = sp
                        .get("selfId")
                        .and_then(Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok());
                    if let Some(uid) = sid {
                        spawned_dir_ids.insert(uid);
                        let resolved = if is_dynamic {
                            ssq_templates.contains_key(&uid)
                        } else {
                            raw_npc_ids.contains(&uid)
                        };
                        if !resolved {
                            spawn_missing_templates += 1;
                        }
                    } else {
                        spawn_missing_templates += 1;
                    }
                    let total = sp.get("total").and_then(Value::as_u64).unwrap_or(0);
                    spawn_dir_instances += total;
                    if is_dynamic {
                        spawn_dyn_instances += total;
                    } else {
                        spawn_static_instances += total;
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

    // Matches pre-cutover RaidBossBalance.js and data_loader::load_raid_minion_ids():
    // raid-boss minions + grand-boss minions only (excludes non-raid c4_group_leaders.json).
    let mut minion_ids_all = BTreeSet::new();
    for rel in ["Npcs/Minions/c4_raid_bosses.json"] {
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
    let mut affected_raid_union = BTreeSet::new();
    for &id in &raid_boss_rows {
        if raw_npc_ids.contains(&id) {
            affected_raid_union.insert(id);
        }
    }
    if let Some(arr) = grand_boss_doc.get("npcs").and_then(Value::as_array) {
        for r in arr {
            if r.get("template")
                .and_then(|t| t.get("raidBoss"))
                .and_then(Value::as_bool)
                == Some(true)
            {
                if let Some(id) = r
                    .get("selfId")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                {
                    affected_raid_union.insert(id);
                }
            }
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
        spawn_static_areas,
        spawn_static_defs,
        spawn_static_instances,
        spawn_dyn_areas,
        spawn_dyn_defs,
        spawn_dyn_instances,
        spawn_missing_templates,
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
    m.insert("recipeA", recipe_quests_a::IDS.len());
    m.insert("recipeS", recipe_quests_s::all_ids().len());
    m.insert("thirdProf", 1usize);
    m.insert("clan", 2usize);
    m
}

fn finish_exact_with_metadata(
    expected: &Value,
    actual: &Value,
    allowed_meta_keys: &[&str],
) -> Outcome {
    let (Some(exp_obj), Some(act_obj)) = (expected.as_object(), actual.as_object()) else {
        return Outcome::Unsupported("expected/actual must be JSON objects".into());
    };
    if exp_obj.is_empty() {
        return finish(vec!["expected object must not be empty".into()]);
    }
    let mut diffs = Vec::new();
    let mut checked = 0usize;
    for (k, exp_v) in exp_obj {
        if let Some(act_v) = act_obj.get(k) {
            checked += 1;
            super::d4::cmp_value(k, exp_v, act_v, &mut diffs);
        } else if !allowed_meta_keys.contains(&k.as_str()) {
            diffs.push(format!("{k}: expected key missing from actual"));
        }
    }
    if checked == 0 {
        diffs.push("zero executable expected keys compared".into());
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// 1. npc.template_precedence
// ---------------------------------------------------------------------------

fn compute_expected_npc_winners(data_dir: &Path) -> Result<(BTreeMap<u32, Value>, Vec<String>), String> {
    let npcs_dir = data_dir.join("Npcs");
    let mut winners: BTreeMap<u32, Value> = BTreeMap::new();
    let insert_first = |arr: &[Value],
                        skip_ids: Option<&HashSet<u32>>,
                        skip_135: bool,
                        map: &mut BTreeMap<u32, Value>| {
        for row in arr {
            let Some(id) = row.get("selfId").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()) else {
                continue;
            };
            if row.get("template").is_none() {
                continue;
            }
            if skip_135 && id == 135 {
                continue;
            }
            if skip_ids.is_some_and(|s| s.contains(&id)) {
                continue;
            }
            map.entry(id).or_insert_with(|| row.clone());
        }
    };
    let legacy_path = npcs_dir.join("c4_legacy_monsters.json");
    let legacy_arr = if legacy_path.is_file() {
        read_json_path(&legacy_path)?.as_array().cloned().unwrap_or_default()
    } else {
        Vec::new()
    };
    let legacy_ids: HashSet<u32> = legacy_arr
        .iter()
        .filter_map(|v| v.get("selfId").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()))
        .collect();
    for name in [
        "c4_christmas.json",
        "c4_heine.json",
        "c4_goddard_rune.json",
        "c4_symbol_makers.json",
    ] {
        let p = npcs_dir.join(name);
        if p.is_file() {
            if let Some(arr) = read_json_path(&p)?.as_array() {
                insert_first(arr, None, false, &mut winners);
            }
        }
    }
    let quest_npcs_path = data_dir.join("Pets/c4-quest-npcs.json");
    if quest_npcs_path.is_file() {
        if let Some(arr) = read_json_path(&quest_npcs_path)?.get("npcs").and_then(Value::as_array) {
            insert_first(arr, None, false, &mut winners);
        }
    }
    let base_path = npcs_dir.join("npcs.json");
    if base_path.is_file() {
        if let Some(arr) = read_json_path(&base_path)?.as_array() {
            insert_first(arr, Some(&legacy_ids), true, &mut winners);
        }
    }
    insert_first(&legacy_arr, None, false, &mut winners);
    let summons_path = npcs_dir.join("summons.json");
    if summons_path.is_file() {
        if let Some(arr) = read_json_path(&summons_path)?.as_array() {
            insert_first(arr, None, false, &mut winners);
        }
    }
    let mut entries: Vec<_> = fs::read_dir(&npcs_dir)
        .map_err(|e| format!("read_dir {}: {e}", npcs_dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("read_dir entry {}: {e}", npcs_dir.display()))?;
    entries.sort_by_key(|e| e.file_name());
    let mut excluded_non_template = Vec::new();
    for entry in entries {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !fname.starts_with("c4_") || !fname.ends_with(".json") {
            continue;
        }
        if matches!(
            fname,
            "c4_heine_shops.json" | "c4_goddard_rune_shops.json" | "c4_goddard_rune_source.json"
        ) {
            let doc = read_json_path(&path)?;
            if doc.is_array() || doc.get("npcs").is_some() {
                return Err(format!("excluded file {fname} unexpectedly contains NPC array"));
            }
            excluded_non_template.push(fname.to_string());
            continue;
        }
        if matches!(
            fname,
            "c4_christmas.json"
                | "c4_heine.json"
                | "c4_goddard_rune.json"
                | "c4_symbol_makers.json"
                | "c4_legacy_monsters.json"
                | "c4_mobius_monsters.json"
        ) {
            continue;
        }
        if let Some(arr) = read_json_path(&path)?.as_array() {
            insert_first(arr, None, false, &mut winners);
        }
    }
    for tail in ["c4_mobius_monsters.json", "clan_halls.json"] {
        let p = npcs_dir.join(tail);
        if p.is_file() {
            if let Some(arr) = read_json_path(&p)?.as_array() {
                insert_first(arr, None, false, &mut winners);
            }
        }
    }
    Ok((winners, excluded_non_template))
}

fn count_template_winner_diffs(
    winners: &BTreeMap<u32, Value>,
    loaded: &HashMap<u32, Arc<NpcTemplate>>,
) -> (usize, Vec<String>) {
    let mut diffs = Vec::new();
    for (&id, raw) in winners {
        let Some(got) = loaded.get(&id) else {
            diffs.push(format!("{id}: missing in loaded templates"));
            continue;
        };
        let tmpl = raw.get("template");
        let stats = raw.get("stats");
        let vitals = raw.get("vitals");
        let rewards = raw.get("rewards");
        let exp_name = tmpl.and_then(|t| t.get("name")).and_then(Value::as_str).unwrap_or("");
        let exp_level = tmpl.and_then(|t| t.get("level")).and_then(Value::as_i64).unwrap_or(1) as i32;
        let exp_hp = vitals.and_then(|v| v.get("maxHp")).and_then(Value::as_f64).unwrap_or(0.0);
        let exp_mp = vitals.and_then(|v| v.get("maxMp")).and_then(Value::as_f64).unwrap_or(0.0);
        let exp_patk = stats.and_then(|s| s.get("pAtk")).and_then(Value::as_f64).unwrap_or(0.0);
        let exp_pdef = stats.and_then(|s| s.get("pDef")).and_then(Value::as_f64).unwrap_or(0.0);
        let exp_matk = stats.and_then(|s| s.get("mAtk")).and_then(Value::as_f64).unwrap_or(0.0);
        let exp_mdef = stats.and_then(|s| s.get("mDef")).and_then(Value::as_f64).unwrap_or(0.0);
        let exp_xp = rewards.and_then(|r| r.get("exp")).and_then(Value::as_f64).unwrap_or(0.0);
        let exp_sp = rewards.and_then(|r| r.get("sp")).and_then(Value::as_i64).unwrap_or(0);
        let num_eq = |a: f64, b: f64| (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0);
        if got.name != exp_name
            || got.level != exp_level
            || !num_eq(got.max_hp, exp_hp)
            || !num_eq(got.max_mp, exp_mp)
            || !num_eq(got.p_atk, exp_patk)
            || !num_eq(got.p_def, exp_pdef)
            || !num_eq(got.m_atk, exp_matk)
            || !num_eq(got.m_def, exp_mdef)
            || !num_eq(got.exp, exp_xp)
            || got.sp != exp_sp
        {
            diffs.push(format!(
                "{id}: mismatch (got name={} lv={} hp={} vs exp name={} lv={} hp={})",
                got.name, got.level, got.max_hp, exp_name, exp_level, exp_hp
            ));
        }
    }
    (diffs.len(), diffs)
}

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
            let (winners, excluded_files) = match compute_expected_npc_winners(&snap.data_dir) {
                Ok(res) => res,
                Err(e) => return finish(vec![e]),
            };
            let (winner_diffs, _diff_samples) = count_template_winner_diffs(&winners, &loaded);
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
            let shops_excluded = excluded_files.iter().any(|f| f == "c4_heine_shops.json")
                && excluded_files.iter().any(|f| f == "c4_goddard_rune_shops.json");
            let source_excluded = excluded_files.iter().any(|f| f == "c4_goddard_rune_source.json");
            let mut excluded_labels = Vec::new();
            if shops_excluded {
                excluded_labels.push("c4_*shops");
            }
            if source_excluded {
                excluded_labels.push("c4_goddard_rune_source");
            }
            finish_d7_json(
                expected,
                &json!({
                    "dataUniqueIds": winners.len(),
                    "nativeSynthetic": native_synthetic,
                    "nativeTotal": loaded.len(),
                    "preCutoverTotal": winners.len() + native_synthetic,
                    "winnerDiffs": winner_diffs,
                    "missingIds": missing_ids,
                    "serviceNpcs": service_npcs,
                    "excludedFiles": excluded_labels,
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
            "preCutoverTotal": snap.raw_npc_ids.len() + native_synthetic,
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
            let skills_dir = snap.data_dir.join("Npcs/Skills");
            let legacy_doc = match read_json_path(&skills_dir.join("c4_legacy_monsters.json")) {
                Ok(d) => d,
                Err(e) => return finish(vec![e]),
            };
            let phantom_doc = match read_json_path(&skills_dir.join("c4_phantom_summons.json")) {
                Ok(d) => d,
                Err(e) => return finish(vec![e]),
            };
            let base_doc = match read_json_path(&skills_dir.join("skills.json")) {
                Ok(d) => d,
                Err(e) => return finish(vec![e]),
            };
            let legacy_ids: HashSet<u32> = legacy_doc
                .as_array()
                .map(|a| a.iter().filter_map(|r| r.get("npcId").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok())).collect())
                .unwrap_or_default();
            let phantom_ids: HashSet<u32> = phantom_doc
                .get("rows")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|r| r.get("npcId").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok())).collect())
                .unwrap_or_default();
            let excluded_from_base = base_doc
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter(|r| {
                            r.get("npcId")
                                .and_then(Value::as_u64)
                                .and_then(|n| u32::try_from(n).ok())
                                .is_some_and(|id| legacy_ids.contains(&id) || phantom_ids.contains(&id))
                        })
                        .count()
                })
                .unwrap_or(0);
            let epic_ids: HashSet<u32> = snap
                .grand_boss_doc
                .get("npcs")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|r| r.get("selfId").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok())).collect())
                .unwrap_or_default();
            let mut expected_set = HashSet::new();
            let Ok(entries) = fs::read_dir(&skills_dir) else {
                return finish(vec!["failed to read data/Npcs/Skills".into()]);
            };
            let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().and_then(|x| x.to_str()) == Some("json")).collect();
            files.sort();
            for path in files {
                let is_base = path.file_name().and_then(|s| s.to_str()) == Some("skills.json");
                let Ok(doc) = read_json_path(&path) else {
                    return finish(vec![format!("failed reading {}", path.display())]);
                };
                let rows = doc.as_array().or_else(|| doc.get("rows").and_then(Value::as_array));
                if let Some(arr) = rows {
                    for r in arr {
                        let Some(npc_id) = r.get("npcId").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()) else { continue; };
                        if epic_ids.contains(&npc_id) || (is_base && (legacy_ids.contains(&npc_id) || phantom_ids.contains(&npc_id))) {
                            continue;
                        }
                        let Some(sid) = r.get("skillId").and_then(Value::as_i64).filter(|&v| v > 0 && v <= i64::from(i32::MAX)) else { continue; };
                        let lv = r.get("level").and_then(Value::as_i64).map(|v| v.clamp(1, i64::from(i32::MAX)) as i32).unwrap_or(1);
                        expected_set.insert((npc_id, sid as i32, lv));
                    }
                }
            }
            if let Ok(qn) = read_json_path(&snap.data_dir.join("Pets/c4-quest-npcs.json")) {
                if let Some(arr) = qn.get("skills").and_then(Value::as_array) {
                    for r in arr {
                        let Some(npc_id) = r.get("npcId").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()) else { continue; };
                        if epic_ids.contains(&npc_id) { continue; }
                        let Some(sid) = r.get("skillId").and_then(Value::as_i64).filter(|&v| v > 0 && v <= i64::from(i32::MAX)) else { continue; };
                        let lv = r.get("level").and_then(Value::as_i64).map(|v| v.clamp(1, i64::from(i32::MAX)) as i32).unwrap_or(1);
                        expected_set.insert((npc_id, sid as i32, lv));
                    }
                }
            }
            if let Some(arr) = snap.grand_boss_doc.get("skillRows").and_then(Value::as_array) {
                for r in arr {
                    let Some(npc_id) = r.get("npcId").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()) else { continue; };
                    let Some(sid) = r.get("skillId").and_then(Value::as_i64).filter(|&v| v > 0 && v <= i64::from(i32::MAX)) else { continue; };
                    let lv = r.get("level").and_then(Value::as_i64).map(|v| v.clamp(1, i64::from(i32::MAX)) as i32).unwrap_or(1);
                    expected_set.insert((npc_id, sid as i32, lv));
                }
            }
            let (muls, _) = match load_npc_strong_type_data(&snap.data_dir) {
                Ok(v) => v,
                Err(e) => return Outcome::Unsupported(format!("npc.skill_binding_integrity: {e:?}")),
            };
            // Siege guards and siege summons have native bindings in addition
            // to the regional files. The final set must still match exactly,
            // including deduplication against c4_missing_active_npcs.
            if snap.data_dir.join("Npcs/c4_missing_active_npcs.json").is_file() {
                for row in l2_siege_core::catalog_data::GUARD_SKILLS {
                    if !epic_ids.contains(&row.npc_id) {
                        expected_set.insert((row.npc_id, row.skill_id as i32, row.level as i32));
                    }
                }
            }
            if snap.data_dir.join("Npcs/c4_unspawned_templates.json").is_file() {
                for id in [12725, 12730, 12755, 12760] {
                    expected_set.insert((id, 4027, 1));
                    expected_set.insert((id + 1, 4026, 1));
                }
            }
            let exact_filter_match = seen == expected_set;
            let single_mul_ok = !any_dup && exact_filter_match && muls.get(&794).copied() == Some(2.0);
            finish_d7_json(
                expected,
                &json!({
                    "duplicateTriplesMustNotMultiplyDamage": single_mul_ok,
                    "preCutoverFilteringRequired": exact_filter_match && excluded_from_base == snap.skill_duplicate_triples,
                    "expectedDuplicateTriples": excluded_from_base,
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
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.skill_catalogue_composition: missing inputs/expected".into());
    };
    let snap = match snapshot() {
        Ok(s) => s,
        Err(e) => return Outcome::Unsupported(format!("npc.skill_catalogue_composition: {e}")),
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    match vid {
        "source-composition" => {
            let mut distinct_tpls = snap.skill_template_ids_no_gb.clone();
            let mut gb_skill_templates = 0usize;
            let mut gb_templates_loaded = 0usize;
            let mut overlay_all_loaded = true;
            if let Some(arr) = snap.grand_boss_doc.get("skillTemplates").and_then(Value::as_array) {
                gb_skill_templates = arr.len();
                for t in arr {
                    if let Some(id) = t.get("selfId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                        distinct_tpls.insert(id);
                        if u32::try_from(id).is_ok_and(|uid| snap.world.skill_defs.contains_key(&uid)) {
                            gb_templates_loaded += 1;
                        } else {
                            overlay_all_loaded = false;
                        }
                    }
                }
            }
            let (phantom_templates, phantom_loaded) = match read_json_path(&snap.data_dir.join("Npcs/Skills/c4_phantom_summons.json")) {
                Ok(doc) => {
                    let arr = doc.get("templates").and_then(Value::as_array);
                    let total = arr.map(Vec::len).unwrap_or(0);
                    let loaded = arr
                        .map(|rows| {
                            rows.iter()
                                .filter(|t| {
                                    t.get("selfId")
                                        .and_then(Value::as_u64)
                                        .and_then(|v| u32::try_from(v).ok())
                                        .is_some_and(|uid| snap.world.skill_defs.contains_key(&uid))
                                })
                                .count()
                        })
                        .unwrap_or(0);
                    if loaded != total {
                        overlay_all_loaded = false;
                    }
                    (total, loaded)
                }
                Err(e) => return Outcome::Unsupported(format!("npc.skill_catalogue_composition: {e}")),
            };
            let mut distinct_ids = snap.skill_bound_ids.clone();
            if let Some(arr) = snap.grand_boss_doc.get("skillRows").and_then(Value::as_array) {
                for r in arr {
                    if let Some(id) = r.get("skillId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                        distinct_ids.insert(id);
                    }
                }
            }
            if let Ok(qn_doc) = read_json_path(&snap.data_dir.join("Pets/c4-quest-npcs.json")) {
                if let Some(arr) = qn_doc.get("skills").and_then(Value::as_array) {
                    for r in arr {
                        if let Some(id) = r.get("skillId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                            distinct_ids.insert(id);
                        }
                    }
                }
            }
            let pet_catalog_loaded: Vec<u32> = inputs
                .get("petCatalogSkillIds")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_u64)
                        .filter_map(|v| u32::try_from(v).ok())
                        .filter(|id| snap.world.pet_catalog.skills.contains_key(id))
                        .collect()
                })
                .unwrap_or_default();
            let base_skills_npcs: BTreeSet<u32> = match read_json_path(&snap.data_dir.join("Npcs/Skills/skills.json")) {
                Ok(doc) => doc
                    .as_array()
                    .map(|rows| {
                        rows.iter()
                            .filter_map(|r| r.get("npcId").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()))
                            .collect()
                    })
                    .unwrap_or_default(),
                Err(e) => return Outcome::Unsupported(format!("npc.skill_catalogue_composition: {e}")),
            };
            let mut pet_present = Vec::new();
            let mut pet_absent = Vec::new();
            if let Some(arr) = inputs.get("probePetNpcIds").and_then(Value::as_array) {
                for v in arr {
                    if let Some(id) = v.as_u64().and_then(|n| u32::try_from(n).ok()) {
                        if base_skills_npcs.contains(&id) {
                            pet_present.push(id);
                        } else {
                            pet_absent.push(id);
                        }
                    }
                }
            }
            pet_present.sort_unstable();
            pet_absent.sort_unstable();
            finish_d7_json(
                expected,
                &json!({
                    "distinctSkillTemplates": distinct_tpls.len(),
                    "distinctSkillIds": distinct_ids.len(),
                    "grandBossSkillTemplates": gb_skill_templates,
                    "grandBossTemplatesLoaded": gb_templates_loaded,
                    "phantomSkillTemplates": phantom_templates,
                    "phantomTemplatesLoaded": phantom_loaded,
                    "allOverlayTemplatesInSkillDefs": overlay_all_loaded,
                    "petCatalogSkillsLoaded": pet_catalog_loaded,
                    "petSkillBindingsPresent": pet_present,
                    "babyPetBindingsAbsentFromSkillsJson": pet_absent,
                    "nativeFullCatalogueLoaded": !snap.world.skill_defs.is_empty(),
                }),
            )
        }
        "threat-and-combat-filter" => {
            let Some(not_done_id) = i(inputs, "excludedNotDoneSkillId")
                .or(Some(4125))
                .and_then(|v| i32::try_from(v).ok())
            else {
                return Outcome::Unsupported("npc.skill_catalogue_composition: excludedNotDoneSkillId out of i32".into());
            };
            let friendly_probe = inputs.get("friendlyHealProbe").and_then(Value::as_bool).unwrap_or(false);
            let test_npc = 999_001u32;
            let passive_id = snap
                .world
                .skill_defs
                .iter()
                .find(|(_, d)| d.passive)
                .map(|(&id, _)| id as i32)
                .unwrap_or(134);
            let not_done_def = u32::try_from(not_done_id)
                .ok()
                .and_then(|uid| snap.world.skill_defs.get(&uid));
            let not_used_flag_verified = not_done_def.is_some_and(|def| {
                let lv = def.resolve_level_def(1).map_or((1, 0.0), |l| (l.level, l.power));
                l2_skills_core::skill_rules::resolve_rule(
                    not_done_id,
                    lv.0,
                    &def.name,
                    lv.1,
                    f64::from(def.buff.max(0)),
                    def.spell,
                    f64::from(def.distance),
                )
                .not_used_in_c4
            });
            // Positive control: pick a real active NPC combat skill that must be retained.
            let active_control = snap
                .world
                .npc_combat_skills
                .values()
                .flat_map(|v| v.iter())
                .find(|sk| sk.target_kind == l2_world_data::SKILL_TARGET_ENEMY)
                .and_then(|sk| Some((i32::try_from(sk.self_id).ok()?, i32::try_from(sk.level).ok()?)));
            let Some((pos_id, pos_lv)) = active_control else {
                return Outcome::Fail("no active enemy NPC combat skill found for positive control".into());
            };
            let mut bindings = vec![(test_npc, not_done_id, 1), (test_npc, passive_id, 1), (test_npc, pos_id, pos_lv)];
            let friendly_control = if friendly_probe {
                snap.world
                    .npc_combat_skills
                    .values()
                    .flat_map(|v| v.iter())
                    .find(|sk| sk.target_kind == l2_world_data::SKILL_TARGET_FRIENDLY)
                    .and_then(|sk| Some((i32::try_from(sk.self_id).ok()?, i32::try_from(sk.level).ok()?)))
            } else {
                None
            };
            if let Some((fid, flv)) = friendly_control {
                bindings.push((test_npc, fid, flv));
            }
            let loaded = match load_npc_combat_skills(&bindings, &snap.world.skill_defs) {
                Ok(m) => m,
                Err(e) => return Outcome::Unsupported(format!("npc.skill_catalogue_composition: {e:?}")),
            };
            let list = loaded.get(&test_npc);
            let not_done_filtered = list.is_none_or(|l| l.iter().all(|sk| sk.self_id as i32 != not_done_id));
            let passive_filtered = list.is_none_or(|l| l.iter().all(|sk| sk.self_id as i32 != passive_id));
            let active_retained = list.is_some_and(|l| l.iter().any(|sk| sk.self_id as i32 == pos_id));
            let friendly_heal_allowed = friendly_control.is_some_and(|(fid, _)| {
                list.is_some_and(|l| {
                    l.iter().any(|sk| {
                        sk.self_id as i32 == fid
                            && sk.target_kind == l2_world_data::SKILL_TARGET_FRIENDLY
                    })
                })
            });
            finish_d7_json(
                expected,
                &json!({
                    "notDoneFiltered": not_done_filtered,
                    "notUsedInC4FlagVerified": not_used_flag_verified,
                    "passiveFiltered": passive_filtered,
                    "activeCombatSkillRetained": active_retained,
                    "friendlyTargetAllowedForNpcHeals": friendly_heal_allowed,
                    "nativeNpcCombatSkillsLoaded": !snap.world.npc_combat_skills.is_empty(),
                }),
            )
        }
        _ => Outcome::Unsupported(format!("npc.skill_catalogue_composition: unknown vector '{vid}'")),
    }
}

// ---------------------------------------------------------------------------
// 5. npc.ai_type_assignment
// ---------------------------------------------------------------------------

fn d7_ai_name(code: u8) -> &'static str {
    use l2_world_data::{CHOICE_AI_ARCHER, CHOICE_AI_BALANCED, CHOICE_AI_MAGE};
    match code {
        CHOICE_AI_MAGE => "MAGE",
        CHOICE_AI_BALANCED => "BALANCED",
        CHOICE_AI_ARCHER => "ARCHER",
        _ => "FIGHTER",
    }
}

pub(crate) fn npc_ai_type_assignment(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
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
            let Some(probes) = inputs.get("probes").and_then(Value::as_array) else {
                return Outcome::Unsupported("npc.ai_type_assignment: missing probes".into());
            };
            let mut results = Vec::with_capacity(probes.len());
            for p in probes {
                let (Some(npc_id), Some(atk_radius)) = (
                    p.get("npcId").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()),
                    p.get("atkRadius").and_then(Value::as_f64),
                ) else {
                    return Outcome::Unsupported("npc.ai_type_assignment: invalid probe".into());
                };
                let label = snap.world.npc_ai_type(npc_id);
                let resolved = l2_cold_world_core::npc_choice::ai_type_for(
                    l2_cold_world_core::npc_choice::parse_npc_ai_type(label),
                    &[],
                    atk_radius,
                );
                results.push(json!({
                    "npcId": npc_id,
                    "explicitLabel": label,
                    "resolvedAi": d7_ai_name(resolved),
                }));
            }
            finish_d7_json(
                expected,
                &json!({
                    "probeResults": results,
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
            let prod_areas = match load_npc_spawns(&snap.data_dir) {
                Ok(a) => a,
                Err(e) => return Outcome::Unsupported(format!("npc.spawn_catalogue_integrity: {e:?}")),
            };
            let (prod_templates, _) = match load_npc_templates(&snap.data_dir) {
                Ok(t) => t,
                Err(e) => return Outcome::Unsupported(format!("npc.spawn_catalogue_integrity: {e:?}")),
            };
            let prod_defs: usize = prod_areas.iter().map(|a| a.spawns.len()).sum();
            let prod_instances: u64 = prod_areas
                .iter()
                .flat_map(|a| a.spawns.iter())
                .map(|s| u64::from(s.total))
                .sum();
            let prod_missing: usize = prod_areas
                .iter()
                .flat_map(|a| a.spawns.iter())
                .filter(|s| !prod_templates.contains_key(&s.self_id))
                .count();
            let syn_areas: Vec<_> = prod_areas
                .iter()
                .filter(|a| {
                    matches!(
                        a.self_id.as_str(),
                        "c4_late_town_gatekeepers"
                            | "c4-seven-signs-gatekeeper-ziggurats"
                            | "c4-service-npcs"
                    )
                })
                .collect();
            let syn_defs: usize = syn_areas.iter().map(|a| a.spawns.len()).sum();
            let syn_instances: u64 = syn_areas
                .iter()
                .flat_map(|a| a.spawns.iter())
                .map(|s| u64::from(s.total))
                .sum();
            let mut diffs = Vec::new();
            if prod_areas.len() != snap.spawn_static_areas + syn_areas.len() {
                diffs.push(format!(
                    "load_npc_spawns areas {} != static dir {} + synthetic {}",
                    prod_areas.len(),
                    snap.spawn_static_areas,
                    syn_areas.len()
                ));
            }
            if prod_defs != snap.spawn_static_defs + syn_defs {
                diffs.push(format!(
                    "load_npc_spawns defs {} != static dir {} + synthetic {}",
                    prod_defs, snap.spawn_static_defs, syn_defs
                ));
            }
            if prod_instances != snap.spawn_static_instances + syn_instances {
                diffs.push(format!(
                    "load_npc_spawns instances {} != static dir {} + synthetic {}",
                    prod_instances, snap.spawn_static_instances, syn_instances
                ));
            }
            if prod_missing != 0 {
                diffs.push(format!("load_npc_spawns has {prod_missing} missing templates"));
            }
            let rift_areas = match load_rift_room_spawns(&snap.data_dir) {
                Ok(a) => a,
                Err(e) => return Outcome::Unsupported(format!("npc.spawn_catalogue_integrity: {e:?}")),
            };
            let sep_areas = match load_sepulcher_spawns(&snap.data_dir) {
                Ok(a) => a,
                Err(e) => return Outcome::Unsupported(format!("npc.spawn_catalogue_integrity: {e:?}")),
            };
            let ssq_dyn_areas = match load_ssq_dynamic_spawns(&snap.data_dir) {
                Ok(a) => a,
                Err(e) => return Outcome::Unsupported(format!("npc.spawn_catalogue_integrity: {e:?}")),
            };
            let extra_dyn_areas = match load_dynamic_world_extra_spawns(&snap.data_dir) {
                Ok(a) => a,
                Err(e) => return Outcome::Unsupported(format!("npc.spawn_catalogue_integrity: {e:?}")),
            };
            let random_chests = match load_random_spawn_chests(&snap.data_dir) {
                Ok(a) => a,
                Err(e) => return Outcome::Unsupported(format!("npc.spawn_catalogue_integrity: {e:?}")),
            };
            let mut ssq_templates = prod_templates;
            if let Err(e) = load_seven_signs_npcs(&snap.data_dir, &mut ssq_templates, &[]) {
                return Outcome::Unsupported(format!("npc.spawn_catalogue_integrity: {e:?}"));
            }
            let dyn_areas: Vec<_> = rift_areas
                .iter()
                .chain(sep_areas.iter())
                .chain(ssq_dyn_areas.iter())
                .chain(extra_dyn_areas.iter())
                .collect();
            let dyn_area_count = dyn_areas.len() + random_chests.len();
            let dyn_spawns: Vec<_> = dyn_areas
                .iter()
                .flat_map(|a| a.spawns.iter())
                .chain(random_chests.iter().flat_map(|g| g.candidates.iter()))
                .collect();
            let dyn_defs = dyn_spawns.len();
            let dyn_instances: u64 = dyn_spawns.iter().map(|s| u64::from(s.total)).sum();
            let dyn_missing: usize = dyn_spawns
                .iter()
                .filter(|s| !ssq_templates.contains_key(&s.self_id))
                .count();
            if dyn_area_count != snap.spawn_dyn_areas {
                diffs.push(format!(
                    "dynamic spawn loaders areas {} != dynamic dir {}",
                    dyn_area_count,
                    snap.spawn_dyn_areas
                ));
            }
            if dyn_defs != snap.spawn_dyn_defs {
                diffs.push(format!(
                    "dynamic spawn loaders defs {} != dynamic dir {}",
                    dyn_defs, snap.spawn_dyn_defs
                ));
            }
            if dyn_instances != snap.spawn_dyn_instances {
                diffs.push(format!(
                    "dynamic spawn loaders instances {} != dynamic dir {}",
                    dyn_instances, snap.spawn_dyn_instances
                ));
            }
            if dyn_missing != 0 {
                diffs.push(format!("dynamic spawn loaders have {dyn_missing} missing templates"));
            }
            let prod_no_respawn = prod_areas
                .iter()
                .filter(|a| {
                    !matches!(
                        a.self_id.as_str(),
                        "c4_late_town_gatekeepers"
                            | "c4-seven-signs-gatekeeper-ziggurats"
                            | "c4-service-npcs"
                    )
                })
                .flat_map(|a| a.spawns.iter())
                .filter(|s| s.respawn_sec == 0)
                .count();
            let prod_day = prod_areas
                .iter()
                .flat_map(|a| a.spawns.iter())
                .chain(dyn_spawns.iter().copied())
                .filter(|s| s.period == SpawnPeriod::Day)
                .count();
            let prod_night = prod_areas
                .iter()
                .flat_map(|a| a.spawns.iter())
                .chain(dyn_spawns.iter().copied())
                .filter(|s| s.period == SpawnPeriod::Night)
                .count();
            let actual = json!({
                "files": snap.spawn_dir_files,
                "areas": snap.spawn_dir_areas,
                "definitions": snap.spawn_dir_defs,
                "instances": snap.spawn_dir_instances,
                "missingTemplates": prod_missing + dyn_missing,
                "noRespawnDefinitions": prod_no_respawn,
                "day": prod_day,
                "night": prod_night,
            });
            for k in ["files", "areas", "definitions", "instances", "missingTemplates"] {
                if let Some(exp_v) = expected.get(k) {
                    super::d4::cmp_value(k, exp_v, &actual[k], &mut diffs);
                }
            }
            if let Some(disc) = expected.get("discoveryExpected").and_then(Value::as_object) {
                for k in [
                    "files",
                    "areas",
                    "definitions",
                    "instances",
                    "missingTemplates",
                    "noRespawnDefinitions",
                    "day",
                    "night",
                ] {
                    match disc.get(k) {
                        Some(exp_v) => super::d4::cmp_value(
                            &format!("discoveryExpected.{k}"),
                            exp_v,
                            &actual[k],
                            &mut diffs,
                        ),
                        None => diffs.push(format!("discoveryExpected.{k}: missing")),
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
            apply_raid_boss_balance_to_templates(&mut balanced_templates, &prod_minions);
            let mut unresolved_prod: Vec<u32> = prod_minions
                .iter()
                .copied()
                .filter(|id| !snap.world.npc_templates.contains_key(id))
                .collect();
            unresolved_prod.sort_unstable();
            let resolved_minions = prod_minions.len().saturating_sub(unresolved_prod.len());
            let raid_boss_count = snap
                .world
                .npc_templates
                .values()
                .filter(|t| t.raid_boss)
                .count();
            let weakened_union = snap
                .world
                .npc_templates
                .iter()
                .filter(|(id, raw)| {
                    balanced_templates.get(id).is_some_and(|wk| {
                        (wk.max_hp - raw.max_hp).abs() > 1e-9
                            || (wk.rev_hp - raw.rev_hp).abs() > 1e-9
                            || (wk.p_atk - raw.p_atk).abs() > 1e-9
                            || (wk.m_atk - raw.m_atk).abs() > 1e-9
                            || (wk.p_def - raw.p_def).abs() > 1e-9
                            || (wk.m_def - raw.m_def).abs() > 1e-9
                    })
                })
                .count();
            let Some(raw_10001) = snap.world.npc_templates.get(&10001) else {
                return Outcome::Unsupported("npc.raid_entity_balance: missing npc 10001".into());
            };
            let Some(wk_10001) = balanced_templates.get(&10001) else {
                return Outcome::Unsupported("npc.raid_entity_balance: missing weakened 10001".into());
            };
            finish_d7_json(
                expected,
                &json!({
                    "raidBossRows": raid_boss_count,
                    "minionIds": prod_minions.len(),
                    "minionIdsResolvedToTemplates": resolved_minions,
                    "unresolvedMinionIds": unresolved_prod,
                    "affectedUnion": weakened_union,
                    "discoveryExpected": weakened_union,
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
    let data_extraction_complete = snap.strong_npcs.len() == 953
        && (t794.strong_type_max_hp_mul - 2.0).abs() < 1e-9
        && (t919.strong_type_max_hp_mul - 0.5).abs() < 1e-9
        && (t5198.strong_type_max_hp_mul - 1.0).abs() < 1e-9;
    let expected_hp = |t: &NpcTemplate, mul: f64| (t.max_hp * mul + 0.5).floor().max(1.0);
    let combat_hp_wired = (t794.effective_max_hp() - expected_hp(t794, 2.0)).abs() < 1e-6
        && (t919.effective_max_hp() - expected_hp(t919, 0.5)).abs() < 1e-6
        && (t5198.effective_max_hp() - expected_hp(t5198, 1.0)).abs() < 1e-6;
    let base_exp_794 = calc_acquired_exp(t794.level, t794.exp);
    let (exp_794, sp_794) =
        calc_strong_type_kill_rewards(t794.level, t794.exp, t794.sp, t794.strong_type_max_hp_mul);
    let base_exp_919 = calc_acquired_exp(t919.level, t919.exp);
    let (exp_919, sp_919) =
        calc_strong_type_kill_rewards(t919.level, t919.exp, t919.sp, t919.strong_type_max_hp_mul);
    let base_exp_5198 = calc_acquired_exp(t5198.level, t5198.exp);
    let (exp_5198, sp_5198) = calc_strong_type_kill_rewards(
        t5198.level,
        t5198.exp,
        t5198.sp,
        t5198.strong_type_max_hp_mul,
    );
    let reward_scaling_wired = (exp_794 - base_exp_794 * 2.0).abs() < 1e-6
        && (sp_794 - t794.sp as f64 * 2.0).abs() < 1e-6
        && (exp_919 - base_exp_919 * 0.5).abs() < 1e-6
        && (sp_919 - t919.sp as f64 * 0.5).abs() < 1e-6
        && (exp_5198 - base_exp_5198).abs() < 1e-6
        && (sp_5198 - t5198.sp as f64).abs() < 1e-6;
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
                let checks: [(&str, Value, Value); 32] = [
                    ("selfId", r["selfId"].clone(), n["selfId"].clone()),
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
            for triple in &lisvus_skills {
                comparisons += 1;
                if !overlay_skills.contains(triple) {
                    mismatches.push(format!("skill missing in overlay: {triple:?}"));
                }
            }
            let citations_doc = match read_json_path(&snap.root.join("verification/c4/citations.json")) {
                Ok(c) => c,
                Err(e) => return finish(vec![e]),
            };
            let cited_sha = citations_doc["citations"]["l2solo-data-grand-bosses"]["contentSha256"]
                .as_str()
                .unwrap_or("");
            let actual_sha = sha256_hex(&snap.grand_boss_bytes);
            let actual = json!({
                "revisionMatchesReferenceCommit": gb["revision"] == ref_doc["source"]["commit"]
                    && ref_doc["source"]["commit"] == inputs["publicCommit"],
                "sourceMatchesReferenceRepository": ref_doc["source"]["repository"] == inputs["publicRepository"],
                "overlayDataAnchorMatchesCitation": !cited_sha.is_empty()
                    && actual_sha == cited_sha
                    && gb["sourceHashes"].is_object(),
                "npcsCompared": ref_npcs.len(),
                "directComparisons": comparisons,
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
            finish_exact_with_metadata(expected, &actual, &[])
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
    finish_exact_with_metadata(
        expected,
        &actual,
        &[
            "spawnTemplateRowsCountAudited",
            "representativeRewardRowsCompared",
            "uncheckedLedger",
        ],
    )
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
            let mut diffs = Vec::new();
            let checks_by_npc = |qid: i32| -> bool {
                let npcs = registered_npc_ids_for_quest(qid);
                !npcs.is_empty()
                    && npcs.iter().all(|&nid| registered_handles_npc_for_quest(qid, nid))
                    && !registered_handles_npc_for_quest(qid, 999_999)
            };
            if let Some(map) = handles_obj {
                for (k, v) in map {
                    let Ok(qid) = k.parse::<i32>() else {
                        return Outcome::Unsupported("quest.registry_activation: non-integer quest id".into());
                    };
                    let live_handles = checks_by_npc(qid);
                    if v.as_bool() != Some(live_handles) {
                        diffs.push(format!(
                            "handlesNpc[{qid}]: expected {v}, live by_npc={live_handles}"
                        ));
                    }
                }
            }
            let handles_non_declarative = checks_by_npc(501) && checks_by_npc(1002);
            let hidden_quest_links = !handles_non_declarative;
            if let Some(exp) = expected
                .get("handlesNpcForNonDeclarative")
                .and_then(Value::as_bool)
            {
                cmp_b("handlesNpcForNonDeclarative", exp, handles_non_declarative, &mut diffs);
            }
            if let Some(exp) = expected.get("hiddenQuestLinks").and_then(Value::as_bool) {
                cmp_b("hiddenQuestLinks", exp, hidden_quest_links, &mut diffs);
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
    let live_fields = match probe_quest_family_context_fields(family) {
        Ok(f) => f,
        Err(e) => return finish(vec![format!("quest.family_runtime_adapters({family}): {e}")]),
    };
    let mut verified_fields = Vec::new();
    let mut bad_fields = Vec::new();
    for v in fields {
        let Some(fname) = v.as_str() else {
            bad_fields.push(format!("non-string context field {v}"));
            continue;
        };
        if live_fields.contains(&fname) {
            verified_fields.push(json!(fname));
        } else {
            bad_fields.push(format!(
                "host context builder for '{family}' did not propagate field '{fname}'"
            ));
        }
    }
    if !bad_fields.is_empty() {
        return finish(bad_fields);
    }
    finish_d7_json(
        expected,
        &json!({
            "family": family,
            "requiredContextFields": verified_fields,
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
            let Some(_arming_key) = s(inputs, "armingKey") else {
                return Outcome::Unsupported("quest.quest_spawn_ownership: missing armingKey".into());
            };
            // Verify real scripted (Q414) and second_prof (Q226) radar operations are strictly
            // transient AddRadar/RemoveRadar actions and never write radar state to persistent vars.
            let mut rng = || 0.0;
            let mut q414_ctx = ScriptedContext {
                status: QuestStatus::Started,
                level: 19,
                race: 3,
                class_id: 44,
                ..ScriptedContext::default()
            };
            q414_ctx.item_counts.insert(1579, 1);
            q414_ctx.item_counts.insert(1580, 10);
            let add_out = scripted::on_talk(414, &q414_ctx, 7570, &mut rng);
            let abort_out = scripted::on_abort(414, &q414_ctx);
            let q226_ctx = SecondProfContext {
                status: QuestStatus::Started,
                level: 39,
                ..SecondProfContext::default()
            };
            let q226_abort = second_prof::on_abort(226, &q226_ctx);
            let has_add = add_out
                .actions
                .iter()
                .any(|a| matches!(a, QuestAction::AddRadar { .. }));
            let has_remove = abort_out
                .actions
                .iter()
                .any(|a| matches!(a, QuestAction::RemoveRadar { .. }))
                && q226_abort
                    .actions
                    .iter()
                    .any(|a| matches!(a, SecondProfAction::ClearRadars | SecondProfAction::RemoveRadar(_)));
            let any_radar_var_persisted = add_out
                .actions
                .iter()
                .chain(abort_out.actions.iter())
                .any(|a| match a {
                    QuestAction::SetVar { key, .. } => key.to_ascii_lowercase().contains("radar"),
                    _ => false,
                })
                || q226_abort.actions.iter().any(|a| match a {
                    SecondProfAction::HStep(spec) => {
                        spec.variables_patch.keys().any(|k| k.to_ascii_lowercase().contains("radar"))
                    }
                    SecondProfAction::PetStep(spec) => {
                        spec.variables.keys().any(|k| k.to_ascii_lowercase().contains("radar"))
                    }
                    _ => false,
                });
            let ownership_persisted = evaluate_quest_spawn_ownership(1, 1, 501, 501, Some(60), Some(1))
                .map(|(_, _, p)| p)
                .unwrap_or(true);
            if !has_add || !has_remove {
                return finish(vec![format!(
                    "expected real radar actions (has_add={has_add}, has_remove={has_remove})"
                )]);
            }
            finish_d7_json(
                expected,
                &json!({
                    "visible": Value::Null,
                    "despawned": false,
                    "persisted": any_radar_var_persisted || ownership_persisted,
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
            let (templates, _) = match load_npc_templates(&snap.data_dir) {
                Ok(t) => t,
                Err(e) => return Outcome::Unsupported(format!("quest.quest_spawn_ownership: {e:?}")),
            };
            let spawned_ids = match loaded_spawn_ids(&snap.data_dir) {
                Ok(ids) => ids,
                Err(e) => return Outcome::Unsupported(format!("quest.quest_spawn_ownership: {e}")),
            };
            let has_tmpl = templates.contains_key(&npc_id);
            let has_static_spawn = spawned_ids.contains(&npc_id);
            if !has_tmpl || has_static_spawn {
                return finish(vec![format!(
                    "quest-exclusive npc {npc_id}: template={has_tmpl}, static_spawn={has_static_spawn}"
                )]);
            }
            let Some((owner_vis, owner_desp, owner_pers)) =
                evaluate_quest_spawn_ownership(1, 1, 501, 501, Some(60), Some(1))
            else {
                return finish(vec!["evaluate_quest_spawn_ownership returned None".into()]);
            };
            let other_vis = evaluate_quest_spawn_ownership(1, 2, 501, 501, Some(60), Some(1))
                .map(|(v, _, _)| v)
                .unwrap_or(true);
            if !owner_vis || other_vis {
                return finish(vec![format!(
                    "ownership contract violated: owner_vis={owner_vis}, other_vis={other_vis}"
                )]);
            }
            finish_d7_json(
                expected,
                &json!({
                    "visible": Value::Null,
                    "despawned": owner_desp,
                    "persisted": owner_pers,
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

fn split_expected_second_prof_mark(items: Vec<Value>, expected_mark_id: i64) -> Result<Vec<Value>, String> {
    let mut mark_count = 0usize;
    let mut non_mark = Vec::new();
    for it in items {
        let id = it.get("id").and_then(Value::as_i64).unwrap_or(0);
        let cnt = it.get("count").and_then(Value::as_i64).unwrap_or(0);
        if id == expected_mark_id && cnt == 1 {
            mark_count += 1;
        } else {
            non_mark.push(it);
        }
    }
    if mark_count != 1 {
        return Err(format!(
            "expected exactly one mark item ({expected_mark_id}, count=1), saw {mark_count}"
        ));
    }
    Ok(non_mark)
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
                } else {
                    items.push(json!({ "id": id, "count": cnt }));
                }
            }
        }
    }
    (exp, sp, adena, items)
}

fn exec_q402_finish(coins: usize, rng: &mut impl FnMut() -> f64) -> (i64, i64, i64, Vec<Value>) {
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
    scripted_reward_summary(&scripted::on_event(402, &ctx, "finish", rng))
}

fn exec_first_prof_finish(
    qid: i32,
    rng: &mut impl FnMut() -> f64,
) -> (i64, i64, i64, Vec<Value>) {
    if qid == 402 {
        return exec_q402_finish(3, rng);
    }
    let mut ctx = ScriptedContext {
        status: QuestStatus::Started,
        level: 19,
        ..ScriptedContext::default()
    };
    let (class_id, npc_id, cond, items): (i32, i32, i32, &[i32]) = match qid {
        401 => (0, 7010, 5, &[1142, 1144]),
        403 => (0, 7379, 6, &[1186, 1187, 1188, 1189]),
        404 => (10, 7391, 13, &[1282, 1285, 1288, 1291]),
        405 => (10, 7022, 3, &[1192, 1200]),
        406 => (18, 7327, 6, &[1203]),
        407 => (18, 7328, 10, &[1216]),
        408 => (25, 7414, 1, &[1220, 1221, 1226, 1229]),
        409 => (25, 7293, 1, &[1232, 1233, 1234]),
        410 => (31, 7329, 1, &[1243]),
        411 => (31, 7416, 1, &[1251]),
        412 => (38, 7421, 1, &[1253, 1254, 1255, 1256]),
        413 => (38, 7330, 1, &[1265, 1269]),
        414 => (44, 7501, 3, &[1589, 1591]),
        415 => (44, 7501, 10, &[1603, 1613, 1614]),
        416 => (49, 7502, 8, &[1630]),
        417 => (53, 7316, 9, &[1645]),
        418 => (53, 7317, 6, &[1633, 1634, 1641]),
        _ => return (0, 0, 0, Vec::new()),
    };
    ctx.class_id = class_id;
    ctx.variables.insert("cond".into(), cond);
    for &item_id in items {
        let count = match (qid, item_id) {
            (401, 1144) => 20,
            (414, 1591) => 2,
            _ => 1,
        };
        ctx.item_counts.insert(item_id, count);
    }
    scripted_reward_summary(&scripted::on_talk(qid, &ctx, npc_id, rng))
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
            finish_exact_with_metadata(
                expected,
                &json!({ "exp": exp, "sp": sp, "adena": adena, "items": items }),
                &["referenceDivergence"],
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
            finish_exact_with_metadata(
                expected,
                &json!({ "exp": exp, "sp": sp, "adena": adena, "items": items }),
                &["referenceDivergence"],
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
            let non_mark = match split_expected_second_prof_mark(items, 2721) {
                Ok(v) => v,
                Err(e) => return finish(vec![format!("Q215: {e}")]),
            };
            finish_exact_with_metadata(
                expected,
                &json!({ "exp": exp, "sp": sp, "adena": adena, "items": non_mark }),
                &["referenceDivergence"],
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
            let non_mark = match split_expected_second_prof_mark(items, 3119) {
                Ok(v) => v,
                Err(e) => return finish(vec![format!("Q216({event}): {e}")]),
            };
            finish_exact_with_metadata(
                expected,
                &json!({ "exp": exp, "sp": sp, "adena": adena, "items": non_mark }),
                &["referenceDivergence"],
            )
        }
        "authored-06-q303" => {
            let Some(def) = low_level_defs::definitions().iter().find(|d| d.id == 303) else {
                return Outcome::Unsupported("quest.authored_reward_data: Q303 missing".into());
            };
            let reward = def.reward.as_ref();
            let (exp, sp, adena) = reward.map(|r| (r.exp, r.sp, r.adena)).unwrap_or((0, 0, 0));
            let items: Vec<Value> = reward
                .map(|r| {
                    r.items
                        .iter()
                        .map(|&(id, count)| json!({ "id": id, "count": count }))
                        .collect()
                })
                .unwrap_or_default();
            finish_exact_with_metadata(
                expected,
                &json!({ "exp": exp, "sp": sp, "adena": adena, "items": items }),
                &["referenceDivergence"],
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
            let non_mark = match split_expected_second_prof_mark(items, 2673) {
                Ok(v) => v,
                Err(e) => return finish(vec![format!("Q213: {e}")]),
            };
            finish_exact_with_metadata(
                expected,
                &json!({ "exp": exp, "sp": sp, "adena": adena, "items": non_mark }),
                &["referenceDivergence"],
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
            // ForestReward has only (adena, exp, sp) — no item rewards exist on Forest Watch chapters.
            finish_exact_with_metadata(
                expected,
                &json!({ "exp": ch.reward.exp, "sp": ch.reward.sp, "adena": ch.reward.adena, "items": [] }),
                &["referenceDivergence"],
            )
        }
        "authored-10-q401" => {
            let (exp, sp, adena, items) = exec_first_prof_finish(401, &mut rng);
            if sp <= 0 {
                return finish(vec![format!("Q401 SP reward must be positive class-path SP, got {sp}")]);
            }
            finish_exact_with_metadata(
                expected,
                &json!({ "exp": exp, "sp": "class-path", "adena": adena, "items": items }),
                &["referenceDivergence"],
            )
        }
        "authored-11-q402" => {
            let (exp, sp_min, adena, items) = exec_q402_finish(3, &mut rng);
            let (_, sp_max, _, _) = exec_q402_finish(6, &mut rng);
            finish_exact_with_metadata(
                expected,
                &json!({ "exp": exp, "sp": sp_min, "spMax": sp_max, "adena": adena, "items": items }),
                &["referenceDivergence"],
            )
        }
        "authored-12-q403-418" => {
            let mut exps = BTreeSet::new();
            let mut adenas = BTreeSet::new();
            let mut errs = Vec::new();
            for qid in 403..=418 {
                if scripted::meta(qid).is_none() || !registered_has_quest(qid) {
                    errs.push(format!("Q{qid} missing from scripted/QuestRegistry"));
                    continue;
                }
                let (exp, sp, adena, items) = exec_first_prof_finish(qid, &mut rng);
                if exp <= 0 || sp <= 0 {
                    errs.push(format!("Q{qid} executed with non-positive reward exp={exp} sp={sp}"));
                }
                if items.is_empty() {
                    errs.push(format!("Q{qid} executed without granting its profession mark item"));
                }
                exps.insert(exp);
                adenas.insert(adena);
            }
            if !errs.is_empty() {
                return finish(errs);
            }
            let uniform_exp = if exps.len() == 1 {
                exps.into_iter().next().unwrap_or(0)
            } else {
                -1
            };
            let uniform_adena = if adenas.len() == 1 {
                adenas.into_iter().next().unwrap_or(0)
            } else {
                -1
            };
            finish_exact_with_metadata(
                expected,
                &json!({ "exp": uniform_exp, "sp": "class-path", "adena": uniform_adena, "items": [] }),
                &["referenceDivergence"],
            )
        }
        "q402-sp-coins-3" | "q402-sp-coins-4" | "q402-sp-coins-5" | "q402-sp-coins-6" => {
            let coins = i(inputs, "coins").unwrap_or(0) as usize;
            let (exp, sp, _adena, items) = exec_q402_finish(coins, &mut rng);
            let (_, sp_base, _, _) = exec_q402_finish(3, &mut rng);
            let (_, sp_4, _, _) = exec_q402_finish(4, &mut rng);
            let (_, sp_max, _, _) = exec_q402_finish(6, &mut rng);
            let sp_per_extra = sp_4 - sp_base;
            let item_ids: Vec<i64> = items
                .iter()
                .filter_map(|v| v.get("id").and_then(Value::as_i64))
                .collect();
            finish_d7_json(
                expected,
                &json!({
                    "exp": exp,
                    "sp": sp,
                    "spBase": sp_base,
                    "spPerExtraCoin": sp_per_extra,
                    "spMax": sp_max,
                    "coins": coins,
                    "itemIds": item_ids,
                }),
            )
        }
        "first-profession-family" => {
            let mut active_with_reward = 0usize;
            let mut all_item_counts_one = true;
            for qid in 401..=418 {
                if scripted::meta(qid).is_none() || !registered_has_quest(qid) {
                    continue;
                }
                let (exp, sp, _adena, items) = exec_first_prof_finish(qid, &mut rng);
                if exp > 0 && sp > 0 && !items.is_empty() {
                    active_with_reward += 1;
                }
                if items
                    .iter()
                    .any(|it| it.get("count").and_then(Value::as_i64) != Some(1))
                {
                    all_item_counts_one = false;
                }
            }
            let (q402_exp, q402_sp_base, _, _) = exec_q402_finish(3, &mut rng);
            let (_, q402_sp_max, _, _) = exec_q402_finish(6, &mut rng);
            // Call the real host reward grant helper (quest_adapters.rs::resolve_quest_action_item_give)
            // at 1x and 50x: GiveItem must stay unscaled while RewardAdena scales 50x (positive control).
            let item_action = QuestAction::GiveItem {
                item_id: 1145,
                amount: 1,
            };
            let adena_action = QuestAction::RewardAdena(100);
            let item_at_1x = resolve_quest_action_item_give(&item_action, 1.0);
            let item_at_50x = resolve_quest_action_item_give(&item_action, 50.0);
            let adena_at_1x = resolve_quest_action_item_give(&adena_action, 1.0);
            let adena_at_50x = resolve_quest_action_item_give(&adena_action, 50.0);
            let items_not_rate_scaled = all_item_counts_one
                && item_at_1x == Some((1145, 1))
                && item_at_50x == Some((1145, 1))
                && adena_at_1x == Some((57, 100))
                && adena_at_50x == Some((57, 5000));
            finish_d7_json(
                expected,
                &json!({
                    "familyCount": (401..=418).count(),
                    "activeWithReward": active_with_reward,
                    "q402Zero": q402_exp == 0 && q402_sp_base == 0,
                    "q402Exp": q402_exp,
                    "q402SpBase": q402_sp_base,
                    "q402SpMax": q402_sp_max,
                    "itemsNotRateScaled": items_not_rate_scaled,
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

        // Negative control: finish_exact_with_metadata rejects empty expected and dropped keys.
        assert!(matches!(
            finish_exact_with_metadata(&json!({}), &json!({}), &[]),
            Outcome::Fail(_)
        ));
        assert!(matches!(
            finish_exact_with_metadata(&json!({ "a": 1, "b": 2 }), &json!({ "a": 1 }), &[]),
            Outcome::Fail(_)
        ));
        assert!(matches!(
            finish_exact_with_metadata(&json!({ "a": 1, "meta": 2 }), &json!({ "a": 1 }), &["meta"]),
            Outcome::Pass
        ));
        assert!(matches!(
            finish_exact_with_metadata(&json!({ "meta": 2 }), &json!({}), &["meta"]),
            Outcome::Fail(_)
        ));

        // Negative control: reversing template precedence for Gremlin (ID 1) must yield winnerDiffs > 0.
        let snap = snapshot().expect("snapshot");
        let (winners, _) = compute_expected_npc_winners(&snap.data_dir).expect("winners");
        let (mut loaded, _) = load_npc_templates(&snap.data_dir).expect("load_npc_templates");
        assert_eq!(count_template_winner_diffs(&winners, &loaded).0, 0);
        if let Some(g) = loaded.get_mut(&1) {
            let mut wrong = (**g).clone();
            wrong.max_hp = 41.028;
            *g = Arc::new(wrong);
        }
        assert!(count_template_winner_diffs(&winners, &loaded).0 >= 1);

        // Negative control: non-raid group leader minion 1437 must NOT be weakened by apply_raid_boss_balance_to_templates.
        let mut balanced = snap.world.npc_templates.clone();
        let prod_minions = load_raid_minion_ids(&snap.data_dir).expect("prod_minions");
        assert!(!prod_minions.contains(&1437));
        if let (Some(raw), Some(_)) = (snap.world.npc_templates.get(&1437), balanced.get(&1437)) {
            apply_raid_boss_balance_to_templates(&mut balanced, &prod_minions);
            assert!((balanced[&1437].max_hp - raw.max_hp).abs() < 1e-9);
        }

        // Negative control: bogus requiredContextFields must fail quest_family_runtime_adapters.
        let bad_field = json!({
            "id": "context-scripted",
            "inputs": { "family": "scripted", "requiredContextFields": ["not_a_real_field"] },
            "expected": { "family": "scripted", "requiredContextFields": ["not_a_real_field"], "hostAdapterPresent": true, "registered": true }
        });
        assert!(matches!(quest_family_runtime_adapters(&bad_field), Outcome::Fail(_)));

        // Positive control: all 18 first-profession quests execute with positive EXP, SP, and item mark.
        let mut rng = || 0.0;
        for qid in 401..=418 {
            let (exp, sp, adena, items) = exec_first_prof_finish(qid, &mut rng);
            assert_eq!(exp, 3200, "Q{qid} exp");
            assert!(sp > 0, "Q{qid} sp={sp}");
            assert_eq!(adena, 0, "Q{qid} adena");
            assert!(!items.is_empty(), "Q{qid} must grant profession mark item");
        }

        // Positive & negative controls on real npc.ai_type_assignment explicit-first + derived fallback.
        assert_eq!(
            npc_ai_type_assignment(&json!({
                "id": "explicit-vs-derived",
                "inputs": { "probes": [{ "npcId": 1, "atkRadius": 500 }, { "npcId": 999999, "atkRadius": 500 }] },
                "expected": {
                    "probeResults": [
                        { "npcId": 1, "explicitLabel": "FIGHTER", "resolvedAi": "FIGHTER" },
                        { "npcId": 999999, "explicitLabel": null, "resolvedAi": "ARCHER" }
                    ]
                }
            })),
            Outcome::Pass
        );
        assert!(matches!(
            npc_ai_type_assignment(&json!({
                "id": "explicit-vs-derived",
                "inputs": { "probes": [{ "npcId": 1, "atkRadius": 500 }] },
                "expected": {
                    "probeResults": [{ "npcId": 1, "explicitLabel": "FIGHTER", "resolvedAi": "ARCHER" }]
                }
            })),
            Outcome::Fail(_)
        ));

        // Positive & negative controls for npc.skill_catalogue_composition.
        assert_eq!(
            npc_skill_catalogue_composition(&json!({
                "id": "threat-and-combat-filter",
                "inputs": { "excludedNotDoneSkillId": 4125, "friendlyHealProbe": true },
                "expected": {
                    "notDoneFiltered": true,
                    "notUsedInC4FlagVerified": true,
                    "passiveFiltered": true,
                    "activeCombatSkillRetained": true,
                    "friendlyTargetAllowedForNpcHeals": true,
                    "nativeNpcCombatSkillsLoaded": true
                }
            })),
            Outcome::Pass
        );
        assert!(matches!(
            npc_skill_catalogue_composition(&json!({
                "id": "threat-and-combat-filter",
                "inputs": { "excludedNotDoneSkillId": 4125, "friendlyHealProbe": true },
                "expected": {
                    "notDoneFiltered": false,
                    "notUsedInC4FlagVerified": true,
                    "passiveFiltered": true,
                    "activeCombatSkillRetained": true,
                    "friendlyTargetAllowedForNpcHeals": true,
                    "nativeNpcCombatSkillsLoaded": true
                }
            })),
            Outcome::Fail(_)
        ));

        // Negative controls: split_expected_second_prof_mark rejects missing mark and preserves extra items.
        assert!(split_expected_second_prof_mark(vec![json!({"id": 7562, "count": 8})], 2721).is_err());
        let with_extra = split_expected_second_prof_mark(
            vec![json!({"id": 3119, "count": 1}), json!({"id": 9999, "count": 1})],
            3119,
        )
        .expect("mark present");
        assert_eq!(with_extra, vec![json!({"id": 9999, "count": 1})]);

        // Positive + negative control on real host quest reward rate scaling helper.
        assert_eq!(
            resolve_quest_action_item_give(&QuestAction::GiveItem { item_id: 1145, amount: 1 }, 50.0),
            Some((1145, 1))
        );
        assert_eq!(
            resolve_quest_action_item_give(&QuestAction::RewardAdena(100), 50.0),
            Some((57, 5000))
        );

        // Positive & negative controls on real third-profession route lookup.
        assert!(third_profession::ready_to_finish(2, 88, 2, 6));
        assert!(!third_profession::ready_to_finish(2, 88, 2, 5));
        assert!(!third_profession::ready_to_finish(2, 89, 2, 6));
    }
}
