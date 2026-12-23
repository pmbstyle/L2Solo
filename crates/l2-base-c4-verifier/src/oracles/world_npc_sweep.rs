//! Data-driven world-wide peaceful / merchant / service / active-quest NPC live TCP sweep.
//!
//! Covers EVERY non-monster/non-raid peaceful NPC spawned across the C4 world on ONE isolated
//! 0-bot server using 4 concurrent TCP admin clients and deterministic `Appeared (0x30)` ->
//! `UserInfo (0x04)` teleport barriers (zero SQL seeding, zero blind sleeps).
//!
//! Categories emitted as separate honest oracle checks:
//! - `town_npcs::world_merchants_live_sweep`
//! - `town_npcs::world_combined_service_quest_live_sweep`
//! - `town_npcs::world_service_npcs_live_sweep`
//! - `town_npcs::world_active_quest_npcs_live_sweep`

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use l2_c4_protocol::wire::PacketWriter;
use l2_items_core::{multisell, npc_shop_buy_lists};
use l2_quest_core::registry::disabled_reason;
use l2_quest_core::{
    beginner_defs, declarative, forest_watch, low_level_defs, mid_quest, scripted, second_prof,
};
use serde_json::Value;

use crate::oracles::{OracleCtx, OracleStatus};
use crate::smokes::{dist_2d, ensure_char, login_and_read, select_target};
use crate::wire_client::{
    decode_npc_html_message, decode_npc_info_header, decode_teleport_to_location, C4WireClient,
};

use super::town_npcs::GROUP;

/// Dynamic runtime spawns injected by `data_loader.rs` outside static `data/Npcs/Spawns/*.json`.
const DYNAMIC_RUNTIME_SPAWNS: &[(i32, &str, &str, &str, i32, i32, i32)] = &[
    (8275, "Tatiana", "Gatekeeper", "Teleporter", 147_966, -55_228, -2_728),
    (8320, "Ilyana", "Gatekeeper", "Teleporter", 43_824, -47_664, -792),
    (8256, "Leon", "Trader", "Merchant", 148_832, -58_960, -2_968),
    (8300, "Drumond", "Trader", "Merchant", 44_692, -47_312, -792),
    (8095, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -41_564, 209_356, -5_088),
    (8103, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -41_571, 210_126, -5_080),
    (8096, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 45_248, 124_352, -5_408),
    (8104, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 45_280, 123_504, -5_408),
    (8097, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 110_848, 174_016, -5_432),
    (8105, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 111_600, 174_016, -5_432),
    (8098, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -22_224, 77_376, -5_168),
    (8106, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -21_392, 77_376, -5_168),
    (8099, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -52_784, 79_104, -4_736),
    (8107, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -51_920, 79_104, -4_736),
    (8100, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 117_872, 132_800, -4_824),
    (8108, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 118_640, 132_800, -4_824),
    (8101, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 82_688, 209_216, -5_432),
    (8109, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 83_440, 209_216, -5_432),
    (8102, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 171_936, -17_600, -4_896),
    (8110, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 172_649, -17_599, -4_896),
    (8114, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 42_590, 143_933, -5_376),
    (8120, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 43_375, 143_937, -5_376),
    (8115, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 45_800, 170_296, -4_976),
    (8121, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 46_578, 170_304, -4_976),
    (8116, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 77_250, 78_388, -5_120),
    (8122, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 78_055, 78_405, -5_120),
    (8117, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 140_052, 79_682, -5_424),
    (8123, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 140_771, 79_682, -5_424),
    (8118, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -19_847, 13_500, -4_896),
    (8124, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", -19_085, 13_504, -4_896),
    (8119, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 113_505, 84_534, -6_536),
    (8125, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 114_286, 84_543, -6_536),
    (90_002, "Surveyor Mara", "Surveyor", "Npc", 174_126, 54_022, -4_368),
];

/// Seal-gated NPCs that legitimately do NOT spawn outside Seal Validation.
const SEAL_MANAGED_NPC_IDS: &[i32] = &[8092, 8111, 8112, 8113, 8126];

/// Temporary quest-spawned NPCs (not expected in static boot spawns).
const DYNAMIC_QUEST_SPAWN_IDS: &[i32] = &[7989];

/// Temple priests registered for Q1001 Third Profession Field Trial (`admin.rs::TEMPLE_PRIEST_IDS`).
const TEMPLE_PRIEST_IDS: &[i32] = &[
    7022, 7037, 7375, 7030, 7289, 7293, 7031, 7032, 7036, 7067, 7068, 7070, 7116, 7117, 7118,
    7119, 7120, 7473, 7188, 7191, 7680, 7857, 7858, 7859, 7860, 7861,
];

/// Independent oracle copy of primary service bypass prefixes.
const SERVICE_BYPASS_PREFIXES: &[&str] = &[
    "buy-shop",
    "sell-shop",
    "multisell",
    "warehouse",
    "clan",
    "change-class",
    "gatekeeper-",
    "diamond-exchange",
    "cruma-tower-teleport",
    "seven-signs-dungeon-teleport",
    "admin-shop",
    "manor",
    "seven-signs",
    "arena",
    "fisherman",
    "rift",
    "olympiad",
    "castle-",
    "clan-hall",
    "newbie_buff",
    "henna",
    "second-profession",
    "pet-exchange",
    "mammon-unseal",
    "weapon-sa",
    "crystallization-station",
];

const NOQUEST_MARKERS: &[&str] = &[
    "you are either not on a quest",
    "you are not on a quest that involves this npc",
    "don't meet this npc's minimum quest requirements",
    "minimum quest requirements",
];

const QUEST_REFUSAL_MARKERS: &[&str] = &[
    "come back after reaching level",
    "come back at level",
    "return at level",
    "this task is for adventurers below level",
    "you have already completed this quest",
    "you have already completed the ",
    "this task is for dark elves only",
    "this duty is for orcs only",
    "this quest is only for",
    "this journey is for ",
    "this adventure is for ",
    "only elves of level",
    "only dark elves of level",
    "only elves may",
    "only humans may",
    "only dwarves may",
    "only dark elves may",
    "only orcs may",
    "only mystics may",
    "only fighters may",
];

#[derive(Clone, Debug)]
pub struct WorldNpcTemplate {
    pub self_id: i32,
    pub name: String,
    pub title: String,
    pub kind: String,
    pub hostile: bool,
}

#[derive(Clone, Debug)]
pub struct WorldNpcRoles {
    pub is_merchant: bool,
    pub has_buy_shop: bool,
    pub has_multisell: bool,
    pub is_blacksmith: bool,
    pub is_warehouse: bool,
    pub is_guild_master: bool,
    pub is_gatekeeper: bool,
    pub is_other_service: bool,
    pub is_active_quest_npc: bool,
    pub is_ziggurat: bool,
}

impl WorldNpcRoles {
    pub fn has_any_service_role(&self) -> bool {
        self.is_merchant
            || self.is_blacksmith
            || self.is_warehouse
            || self.is_guild_master
            || self.is_gatekeeper
            || self.is_other_service
    }

    pub fn is_combined_service_quest(&self) -> bool {
        self.has_any_service_role() && self.is_active_quest_npc
    }

    pub fn is_sweep_target(&self) -> bool {
        self.has_any_service_role() || self.is_active_quest_npc
    }
}

#[derive(Clone, Debug)]
pub struct WorldNpcTarget {
    pub self_id: i32,
    pub name: String,
    pub title: String,
    pub kind: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub roles: WorldNpcRoles,
}

#[derive(Clone, Debug)]
pub struct WorldNpcCensus {
    pub templates: BTreeMap<i32, WorldNpcTemplate>,
    pub targets: Vec<WorldNpcTarget>,
    pub active_quest_npc_ids: BTreeSet<i32>,
    pub missing_quest_templates: Vec<i32>,
    pub unspawned_quest_npcs: Vec<i32>,
    pub merchant_count: usize,
    pub combined_count: usize,
    pub service_count: usize,
    pub quest_count: usize,
    pub warehouse_count: usize,
    pub blacksmith_count: usize,
    pub gatekeeper_count: usize,
    pub guild_master_count: usize,
    pub other_service_count: usize,
}

/// Checks whether `id` is a `Warehouse` NPC matching `l2_items_core`/`warehouse.rs` exclusions.
fn is_warehouse_service_npc(self_id: i32, title: &str, kind: &str) -> bool {
    if self_id == 8225 {
        return false;
    }
    let tl = title.to_ascii_lowercase();
    kind == "Warehouse"
        || tl.contains("warehouse keeper")
        || tl.contains("warehouse freightman")
        || tl.contains("warehouse chief")
}

/// Collects all talk NPC IDs referenced by active (non-disabled) quests directly from `l2-quest-core`
/// and `data/Recipes/c4_high_grade_recipe_quests.json`.
pub fn collect_active_quest_npc_ids(data_dir: &Path) -> Result<BTreeSet<i32>, String> {
    let mut ids = BTreeSet::new();

    for def in beginner_defs::definitions()
        .iter()
        .chain(low_level_defs::definitions().iter())
    {
        if disabled_reason(def.id).is_some() {
            continue;
        }
        let meta = declarative::compiled_meta(def);
        ids.extend(meta.npcs);
    }

    for ch in forest_watch::CHAPTERS {
        if disabled_reason(ch.id).is_some() {
            continue;
        }
        if let Some(meta) = forest_watch::meta(ch.id) {
            ids.extend(meta.npcs);
        }
    }

    for qid in scripted::all_ids() {
        if disabled_reason(qid).is_some() {
            continue;
        }
        if let Some(meta) = scripted::meta(qid) {
            ids.extend(meta.npcs.iter().copied());
        }
    }

    for qid in mid_quest::all_ids() {
        if disabled_reason(qid).is_some() {
            continue;
        }
        if let Some(meta) = mid_quest::meta(qid) {
            ids.extend(meta.npcs.iter().copied());
        }
    }

    for qid in second_prof::all_ids() {
        if disabled_reason(qid).is_some() {
            continue;
        }
        if let Some(meta) = second_prof::meta(qid) {
            ids.extend(meta.npcs.iter().copied());
        }
    }

    // Clan quests Q501 (7756, 7759) and Q503 (7760, 7645, 7764, 7868)
    for &npc_id in &[7756i32, 7759, 7760, 7645, 7764, 7868] {
        ids.insert(npc_id);
    }

    // Third profession trial Q1001 uses Temple Priests
    if disabled_reason(1001).is_none() {
        ids.extend(TEMPLE_PRIEST_IDS.iter().copied());
    }

    // Recipe contract quests (`data/Recipes/c4_high_grade_recipe_quests.json`)
    let rq_path = data_dir
        .join("Recipes")
        .join("c4_high_grade_recipe_quests.json");
    if rq_path.is_file() {
        let raw = fs::read_to_string(&rq_path)
            .map_err(|e| format!("read {}: {e}", rq_path.display()))?;
        let val: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("parse {}: {e}", rq_path.display()))?;
        if let Some(arr) = val.as_array() {
            for entry in arr {
                let qid = entry
                    .get("quest")
                    .and_then(Value::as_i64)
                    .and_then(|n| i32::try_from(n).ok());
                if qid.is_some_and(|id| disabled_reason(id).is_some()) {
                    continue;
                }
                if let Some(npc) = entry
                    .get("startNpc")
                    .and_then(Value::as_i64)
                    .and_then(|n| i32::try_from(n).ok())
                {
                    ids.insert(npc);
                }
            }
        }
    }

    Ok(ids)
}

fn load_full_npc_templates(data_dir: &Path) -> Result<BTreeMap<i32, WorldNpcTemplate>, String> {
    let mut out = BTreeMap::new();
    let npcs_dir = data_dir.join("Npcs");
    let mut paths = Vec::new();
    for entry in fs::read_dir(&npcs_dir).map_err(|e| format!("read {}: {e}", npcs_dir.display()))? {
        let entry = entry.map_err(|e| format!("dir entry {}: {e}", npcs_dir.display()))?;
        let p = entry.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.extension().and_then(|e| e.to_str()) == Some("json")
            && !name.starts_with('.')
            && !matches!(
                name,
                "ai.json" | "aggro-ranges.json" | "wander-exclusions.json" | "c4_goddard_rune_source.json"
            )
            && !name.contains("shops")
        {
            paths.push(p);
        }
    }
    paths.sort();

    let insert_row = |out: &mut BTreeMap<i32, WorldNpcTemplate>, row: &Value| {
        let Some(sid_raw) = row.get("selfId").and_then(Value::as_i64) else {
            return;
        };
        let Ok(self_id) = i32::try_from(sid_raw) else {
            return;
        };
        let tmpl = row.get("template");
        let name = tmpl
            .and_then(|t| t.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let title = tmpl
            .and_then(|t| t.get("title"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let kind = tmpl
            .and_then(|t| t.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let hostile = tmpl
            .and_then(|t| t.get("hostile"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        out.insert(
            self_id,
            WorldNpcTemplate {
                self_id,
                name,
                title,
                kind,
                hostile,
            },
        );
    };

    for path in paths {
        let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let val: Value =
            serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
        if let Some(arr) = val.as_array() {
            for row in arr {
                insert_row(&mut out, row);
            }
        }
    }
    let quest_npcs_path = data_dir.join("Pets").join("c4-quest-npcs.json");
    if quest_npcs_path.is_file() {
        let raw = fs::read_to_string(&quest_npcs_path)
            .map_err(|e| format!("read {}: {e}", quest_npcs_path.display()))?;
        let val: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("parse {}: {e}", quest_npcs_path.display()))?;
        if let Some(arr) = val.get("npcs").and_then(Value::as_array) {
            for row in arr {
                insert_row(&mut out, row);
            }
        }
    }
    for &(sid, name, title, kind, _, _, _) in DYNAMIC_RUNTIME_SPAWNS {
        out.entry(sid).or_insert_with(|| WorldNpcTemplate {
            self_id: sid,
            name: name.to_string(),
            title: title.to_string(),
            kind: kind.to_string(),
            hostile: false,
        });
    }
    Ok(out)
}

fn load_first_spawn_coords(data_dir: &Path) -> Result<BTreeMap<i32, (i32, i32, i32)>, String> {
    let mut spawns: BTreeMap<i32, (i32, i32, i32)> = BTreeMap::new();
    let spawns_dir = data_dir.join("Npcs").join("Spawns");
    let mut paths = Vec::new();
    for entry in fs::read_dir(&spawns_dir).map_err(|e| format!("read {}: {e}", spawns_dir.display()))? {
        let entry = entry.map_err(|e| format!("dir entry {}: {e}", spawns_dir.display()))?;
        let p = entry.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(".json")
            && !name.starts_with('.')
            && !name.contains("mobius")
            && !name.contains("raid_bosses")
        {
            paths.push(p);
        }
    }
    paths.sort();

    for path in paths {
        let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let val: Value =
            serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
        let Some(areas) = val.as_array() else {
            continue;
        };
        for area in areas {
            let Some(sp_arr) = area.get("spawns").and_then(Value::as_array) else {
                continue;
            };
            for sp in sp_arr {
                let Some(sid) = sp
                    .get("selfId")
                    .and_then(Value::as_i64)
                    .and_then(|n| i32::try_from(n).ok())
                else {
                    continue;
                };
                if spawns.contains_key(&sid) {
                    continue;
                }
                if let Some(c) = sp
                    .get("coords")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                {
                    let (Some(x), Some(y), Some(z)) = (
                        c.get("locX").and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok()),
                        c.get("locY").and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok()),
                        c.get("locZ").and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok()),
                    ) else {
                        continue;
                    };
                    spawns.insert(sid, (x, y, z));
                }
            }
        }
    }
    for &(sid, _, _, _, x, y, z) in DYNAMIC_RUNTIME_SPAWNS {
        spawns.entry(sid).or_insert((x, y, z));
    }
    Ok(spawns)
}

fn classify_roles(
    tmpl: &WorldNpcTemplate,
    active_quest_npc_ids: &BTreeSet<i32>,
) -> WorldNpcRoles {
    let sid = tmpl.self_id;
    let tl = tmpl.title.to_ascii_lowercase();
    let kind = tmpl.kind.as_str();

    let has_buy_shop = !npc_shop_buy_lists::fetch_for_npc(sid).is_empty();
    let has_multisell = u32::try_from(sid).is_ok_and(|u| {
        !multisell::fetch_for_npc(u).is_empty() || multisell::is_dual_sword_smith(u)
    });
    let is_warehouse = is_warehouse_service_npc(sid, &tmpl.title, kind);
    let is_blacksmith = kind == "Blacksmith" || tl.contains("blacksmith");
    let is_merchant = has_buy_shop
        || has_multisell
        || kind == "Merchant"
        || (!is_warehouse
            && !is_blacksmith
            && (tl.contains("trader")
                || tl.contains("grocer")
                || tl.contains("seller")
                || tl.contains("merchant")
                || tl.contains("peddler")
                || tl.contains("pet manager")));
    let is_guild_master = matches!(
        kind,
        "Guild Master" | "Guild Coach" | "Trainer" | "VillageMaster"
    ) || tl.contains("grand master")
        || tl.contains("grand magister")
        || tl.contains("high priest")
        || tl.contains("high prefect")
        || tl.contains("head blacksmith")
        || tl.contains("warehouse chief")
        || tl.contains("master")
        || tl.contains("magister")
        || tl.contains("prefect")
        || tl.contains("seer")
        || tl.contains("tetrarch")
        || tl.contains("abyssal celebrant")
        || tl.contains("priest of the earth");
    let is_ziggurat = matches!(sid, 8095..=8110 | 8114..=8125);
    let is_gatekeeper = kind == "Teleporter" || tl.contains("gatekeeper") || is_ziggurat;
    let is_other_service = matches!(
        kind,
        "SignsPriest"
            | "ManorManager"
            | "ClanHallManager"
            | "Chamberlain"
            | "Doormen"
            | "Fisherman"
            | "OlympiadManager"
            | "SymbolMaker"
            | "Adventurer"
    ) || matches!(sid, 8126 | 90_001 | 90_002)
        || tl.contains("manor")
        || tl.contains("priest of dawn")
        || tl.contains("dusk priestess");
    let is_active_quest_npc = active_quest_npc_ids.contains(&sid);

    WorldNpcRoles {
        is_merchant,
        has_buy_shop,
        has_multisell,
        is_blacksmith,
        is_warehouse,
        is_guild_master,
        is_gatekeeper,
        is_other_service,
        is_active_quest_npc,
        is_ziggurat,
    }
}

pub fn build_world_npc_census(data_dir: &Path) -> Result<WorldNpcCensus, String> {
    let templates = load_full_npc_templates(data_dir)?;
    let spawns = load_first_spawn_coords(data_dir)?;
    let active_quest_npc_ids = collect_active_quest_npc_ids(data_dir)?;

    let mut missing_quest_templates = Vec::new();
    let mut unspawned_quest_npcs = Vec::new();
    for &qid in &active_quest_npc_ids {
        if !templates.contains_key(&qid) {
            missing_quest_templates.push(qid);
        } else if !spawns.contains_key(&qid)
            && !DYNAMIC_QUEST_SPAWN_IDS.contains(&qid)
            && !SEAL_MANAGED_NPC_IDS.contains(&qid)
        {
            unspawned_quest_npcs.push(qid);
        }
    }

    let mut targets = Vec::new();
    let mut merchant_count = 0usize;
    let mut combined_count = 0usize;
    let mut service_count = 0usize;
    let mut quest_count = 0usize;
    let mut warehouse_count = 0usize;
    let mut blacksmith_count = 0usize;
    let mut gatekeeper_count = 0usize;
    let mut guild_master_count = 0usize;
    let mut other_service_count = 0usize;

    for (&sid, &(x, y, z)) in &spawns {
        if SEAL_MANAGED_NPC_IDS.contains(&sid) || DYNAMIC_QUEST_SPAWN_IDS.contains(&sid) {
            continue;
        }
        let Some(tmpl) = templates.get(&sid) else {
            continue;
        };
        if tmpl.hostile
            || matches!(
                tmpl.kind.as_str(),
                "Monster" | "RaidBoss" | "GrandBoss" | "Minion" | "Pet" | "Summon" | "SiegeSummon" | "Boss" | "TownPet" | "Thing"
            )
        {
            continue;
        }
        let roles = classify_roles(tmpl, &active_quest_npc_ids);
        if !roles.is_sweep_target() {
            continue;
        }
        if roles.is_merchant {
            merchant_count += 1;
        }
        if roles.is_combined_service_quest() {
            combined_count += 1;
        }
        if roles.has_any_service_role() {
            service_count += 1;
        }
        if roles.is_active_quest_npc {
            quest_count += 1;
        }
        if roles.is_warehouse {
            warehouse_count += 1;
        }
        if roles.is_blacksmith {
            blacksmith_count += 1;
        }
        if roles.is_gatekeeper {
            gatekeeper_count += 1;
        }
        if roles.is_guild_master {
            guild_master_count += 1;
        }
        if roles.is_other_service {
            other_service_count += 1;
        }
        targets.push(WorldNpcTarget {
            self_id: sid,
            name: tmpl.name.clone(),
            title: tmpl.title.clone(),
            kind: tmpl.kind.clone(),
            x,
            y,
            z,
            roles,
        });
    }

    // Group spatially into 2000x2000 buckets for fast AOI reuse.
    targets.sort_by_key(|t| (t.x.div_euclid(2000), t.y.div_euclid(2000), t.self_id));

    Ok(WorldNpcCensus {
        templates,
        targets,
        active_quest_npc_ids,
        missing_quest_templates,
        unspawned_quest_npcs,
        merchant_count,
        combined_count,
        service_count,
        quest_count,
        warehouse_count,
        blacksmith_count,
        gatekeeper_count,
        guild_master_count,
        other_service_count,
    })
}

/// Independent HTML bypass extractor returning all `bypass [-h] ...` commands in `html`.
pub fn extract_all_bypasses(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel_pos) = lower[search_from..].find("bypass ") {
        let start = search_from + rel_pos + 7;
        let after = &html[start..];
        let after_lower = &lower[start..];
        let trimmed_offset = if after_lower.starts_with("-h ") { 3 } else { 0 };
        let trimmed = &after[trimmed_offset..];
        let before = &lower[..search_from + rel_pos];
        let quote_char = before.rfind("action=").and_then(|pos| {
            let tail = &before[pos + 7..];
            let mut chars = tail.chars();
            let q = chars.next()?;
            ((q == '"' || q == '\'') && chars.as_str().trim().is_empty()).then_some(q)
        });
        let end = trimmed
            .char_indices()
            .find_map(|(idx, ch)| match quote_char {
                Some(q) => (ch == q).then_some(idx),
                None => (ch == '"' || ch == '\'' || ch == '>' || ch.is_ascii_whitespace())
                    .then_some(idx),
            })
            .unwrap_or(trimmed.len());
        let cmd = trimmed[..end].trim();
        if !cmd.is_empty() {
            out.push(cmd.to_string());
        }
        search_from = start + trimmed_offset + end;
        if search_from >= html.len() {
            break;
        }
    }
    out
}

pub fn html_is_stub(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    !lower.contains("<html")
        || lower.contains("greetings, traveler. is there something i can help you with")
}

pub fn html_has_noquest_or_refusal(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    NOQUEST_MARKERS.iter().any(|m| lower.contains(m))
        || QUEST_REFUSAL_MARKERS.iter().any(|m| lower.contains(m))
}

pub fn html_has_service_bypass(html: &str) -> bool {
    extract_all_bypasses(html).iter().any(|cmd| {
        let lower = cmd.to_ascii_lowercase();
        let head = lower.split_whitespace().next().unwrap_or("");
        SERVICE_BYPASS_PREFIXES.iter().any(|p| head.starts_with(p))
    })
}

pub fn html_has_direct_quest_bypass(html: &str) -> bool {
    extract_all_bypasses(html).iter().any(|cmd| {
        let lower = cmd.to_ascii_lowercase();
        lower.starts_with("quest ")
    })
}

pub fn find_trade_bypass(html: &str) -> Option<(String, &'static str)> {
    for cmd in extract_all_bypasses(html) {
        let lower = cmd.to_ascii_lowercase();
        if lower.starts_with("buy-shop") {
            return Some((cmd, "buy-shop"));
        }
        if lower.starts_with("multisell") {
            return Some((cmd, "multisell"));
        }
    }
    None
}

pub fn find_quest_link_bypass(html: &str, npc_self_id: i32) -> Option<String> {
    let target_suffix = format!("html {npc_self_id}-quest");
    for cmd in extract_all_bypasses(html) {
        let lower = cmd.to_ascii_lowercase();
        if lower == target_suffix
            || lower.starts_with("gatekeeper-quest")
            || lower.starts_with("quest ")
        {
            return Some(cmd);
        }
    }
    None
}

/// Decodes item count from `PurchaseList (0x11)`.
pub fn decode_purchase_list_count(body: &[u8]) -> Result<usize, String> {
    if body.len() < 11 || body[0] != 0x11 {
        return Err(format!("invalid PurchaseList (0x11) frame len={}", body.len()));
    }
    let count_raw = i16::from_le_bytes([body[9], body[10]]);
    let count = usize::from(
        u16::try_from(count_raw).map_err(|_| format!("negative PurchaseList count: {count_raw}"))?,
    );
    let required = count
        .checked_mul(32)
        .and_then(|n| 11usize.checked_add(n))
        .ok_or_else(|| format!("PurchaseList length overflow for count={count}"))?;
    if required > body.len() {
        return Err(format!(
            "truncated PurchaseList (0x11): need {required} bytes for count={count}, got {}",
            body.len()
        ));
    }
    Ok(count)
}

/// Decodes entry count from `MultiSellList (0xd0)` and validates minimum payload length.
pub fn decode_multisell_list_count(body: &[u8]) -> Result<usize, String> {
    if body.len() < 21 || body[0] != 0xd0 {
        return Err(format!("invalid MultiSellList (0xd0) frame len={}", body.len()));
    }
    // Header layout: opcode(1) + list_id(4) + page(4) + finished(4) + page_size(4) + entry_count(4)
    let count_raw = i32::from_le_bytes([body[17], body[18], body[19], body[20]]);
    let count = usize::try_from(count_raw)
        .map_err(|_| format!("negative MultiSellList count: {count_raw}"))?;
    // Each MultiSell entry header is at least 23 bytes in `encode_multi_sell_list`.
    let required = count
        .checked_mul(23)
        .and_then(|n| 21usize.checked_add(n))
        .ok_or_else(|| format!("MultiSellList length overflow for count={count}"))?;
    if required > body.len() {
        return Err(format!(
            "truncated MultiSellList (0xd0): need >= {required} bytes for count={count}, got {}",
            body.len()
        ));
    }
    Ok(count)
}

fn complete_teleport_barrier(
    client: &mut C4WireClient,
    tp_seq: u64,
    timeout: Duration,
) -> Result<(), String> {
    let ui1 = client
        .wait_packet(tp_seq.saturating_add(1), timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| format!("wait 1st UserInfo (0x04) after teleport: {e}"))?;
    let seq_app = client.next_seq().max(ui1.seq.saturating_add(1));
    client.send_packet(PacketWriter::new(0x30))?;
    client
        .wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| format!("wait 2nd UserInfo (0x04) after Appeared (0x30): {e}"))?;
    Ok(())
}

fn is_self_teleport_pkt(pkt: &crate::wire_client::LoggedPacket, actor_id: Option<i32>) -> bool {
    pkt.opcode == Some(0x28)
        && actor_id.is_some_and(|aid| {
            decode_teleport_to_location(&pkt.body).is_ok_and(|t| t.target_id == aid)
        })
}

fn fast_teleport_and_sync(
    client: &mut C4WireClient,
    x: i32,
    y: i32,
    z: i32,
    timeout: Duration,
) -> Result<u64, String> {
    let actor_id = client
        .actor_id()
        .ok_or_else(|| "missing actor_id before teleport".to_string())?;
    let seq_tp = client.next_seq();
    client.bypass(&format!("admin-teleport {x} {y} {z}"))?;
    let tp_pkt = client.wait_packet(seq_tp, timeout, |p| is_self_teleport_pkt(p, Some(actor_id)))?;
    let tp = decode_teleport_to_location(&tp_pkt.body)
        .map_err(|e| format!("decode TeleportToLocation (0x28): {e:?}"))?;
    if dist_2d(tp.x, tp.y, x, y) > 50.0 {
        return Err(format!(
            "teleport mismatch: got ({},{},{}) expected ({x},{y},{z})",
            tp.x, tp.y, tp.z
        ));
    }
    complete_teleport_barrier(client, tp_pkt.seq, timeout)?;
    Ok(seq_tp)
}

fn open_npc_dialog(
    client: &mut C4WireClient,
    target: &WorldNpcTarget,
    known_npcs: &mut HashMap<i32, (i32, i32, i32, i32)>,
    last_tp: &mut Option<(i32, i32)>,
    timeout: Duration,
) -> Result<(i32, String), String> {
    let need_tp = match (known_npcs.get(&target.self_id), *last_tp) {
        (Some(&(_, nx, ny, _)), Some((px, py))) => dist_2d(nx, ny, px, py) > 30.0,
        _ => true,
    };
    if need_tp {
        let seq_tp = fast_teleport_and_sync(client, target.x, target.y, target.z, timeout)?;
        known_npcs.clear();
        for p in client.packets_from(seq_tp) {
            if p.opcode == Some(0x16) {
                if let Ok(n) = decode_npc_info_header(&p.body) {
                    let prev = known_npcs.get(&n.template_id);
                    let replace = match prev {
                        None => true,
                        Some(&(_, ox, oy, _)) => {
                            dist_2d(n.x, n.y, target.x, target.y)
                                < dist_2d(ox, oy, target.x, target.y)
                        }
                    };
                    if replace {
                        known_npcs.insert(n.template_id, (n.object_id, n.x, n.y, n.z));
                    }
                }
            }
        }
        *last_tp = Some((target.x, target.y));
    }

    let (obj_id, nx, ny, nz) = known_npcs
        .get(&target.self_id)
        .copied()
        .ok_or_else(|| "not_in_aoi".to_string())?;

    let seq_talk = client.next_seq();
    select_target(client, obj_id, nx, ny, nz, timeout)
        .and_then(|()| client.action(obj_id, nx, ny, nz, false))?;
    let pkt = client
        .wait_packet(seq_talk, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("no_html:{e}"))?;
    let html_pkt =
        decode_npc_html_message(&pkt.body).map_err(|e| format!("html_decode:{e:?}"))?;
    // Consume trailing ActionFailed (0x25) barrier so responses never bleed across NPCs.
    let _ = client.wait_packet(pkt.seq.saturating_add(1), Duration::from_millis(500), |p| {
        p.opcode == Some(0x25)
    });
    if html_pkt.npc_object_id != obj_id {
        return Err(format!(
            "wrong_npc_object_id({} != {obj_id})",
            html_pkt.npc_object_id
        ));
    }
    Ok((obj_id, html_pkt.html))
}

#[derive(Default)]
struct SweepBucket {
    merchant_passed: usize,
    merchant_failed: Vec<String>,
    combined_passed: usize,
    combined_failed: Vec<String>,
    service_passed: usize,
    service_failed: Vec<String>,
    quest_passed: usize,
    quest_failed: Vec<String>,
}

fn npc_label(t: &WorldNpcTarget) -> String {
    if t.title.is_empty() {
        format!("{}({})", t.self_id, t.name)
    } else {
        format!("{}({}/{})", t.self_id, t.name, t.title)
    }
}

fn check_single_target(
    client: &mut C4WireClient,
    target: &WorldNpcTarget,
    known_npcs: &mut HashMap<i32, (i32, i32, i32, i32)>,
    last_tp: &mut Option<(i32, i32)>,
    timeout: Duration,
    bucket: &mut SweepBucket,
) {
    let label = npc_label(target);
    let (obj_id, html) = match open_npc_dialog(client, target, known_npcs, last_tp, timeout) {
        Ok(pair) => pair,
        Err(err) => {
            if target.roles.is_merchant {
                bucket.merchant_failed.push(format!("{label}: {err}"));
            }
            if target.roles.is_combined_service_quest() {
                bucket.combined_failed.push(format!("{label}: {err}"));
            }
            if target.roles.has_any_service_role() {
                bucket.service_failed.push(format!("{label}: {err}"));
            }
            if target.roles.is_active_quest_npc {
                bucket.quest_failed.push(format!("{label}: {err}"));
            }
            return;
        }
    };

    let is_stub = html_is_stub(&html);
    let is_refusal = html_has_noquest_or_refusal(&html);
    let has_service = html_has_service_bypass(&html);
    let direct_quest_hijack = html_has_direct_quest_bypass(&html);
    let quest_link = find_quest_link_bypass(&html, target.self_id);

    // 1. Merchant live trade check
    if target.roles.is_merchant {
        let m_res: Result<(), String> = (|| {
            if is_stub {
                return Err("stub_dialog(greetings_traveler)".to_string());
            }
            if is_refusal {
                return Err("quest_refusal_on_direct_talk".to_string());
            }
            if direct_quest_hijack && !has_service {
                return Err("quest_hijacked_merchant".to_string());
            }
            let Some((cmd, kind)) = find_trade_bypass(&html) else {
                return Err("missing_buy_or_multisell_link".to_string());
            };
            let seq_bp = client.next_seq();
            client.bypass(&cmd)?;
            if kind == "buy-shop" {
                let pkt = client
                    .wait_packet(seq_bp, timeout, |p| p.opcode == Some(0x11))
                    .map_err(|_| format!("trade_bypass({cmd})_no_0x11"))?;
                let count = decode_purchase_list_count(&pkt.body)?;
                if count == 0 {
                    return Err(format!("buy_list_empty({cmd})"));
                }
            } else {
                let pkt = client
                    .wait_packet(seq_bp, timeout, |p| p.opcode == Some(0xd0))
                    .map_err(|_| format!("trade_bypass({cmd})_no_0xd0"))?;
                let count = decode_multisell_list_count(&pkt.body)?;
                if count == 0 {
                    return Err(format!("multisell_list_empty({cmd})"));
                }
            }
            Ok(())
        })();
        match m_res {
            Ok(()) => bucket.merchant_passed += 1,
            Err(err) => bucket.merchant_failed.push(format!("{label}: {err}")),
        }
    }

    // 2. Combined service + quest NPC check
    let mut cached_quest_reply: Option<Result<(), String>> = None;
    if target.roles.is_combined_service_quest() {
        let c_res: Result<(), String> = (|| {
            if is_stub {
                return Err("stub_dialog".to_string());
            }
            if is_refusal {
                return Err("quest_refusal_on_direct_talk".to_string());
            }
            if !has_service {
                return Err("missing_primary_service_bypass".to_string());
            }
            if direct_quest_hijack {
                return Err("quest_hijacked_direct_talk".to_string());
            }
            let Some(ref q_cmd) = quest_link else {
                return Err("missing_quest_link".to_string());
            };
            let q_res = click_quest_link(client, obj_id, q_cmd, timeout);
            cached_quest_reply = Some(q_res.clone());
            q_res
        })();
        match c_res {
            Ok(()) => bucket.combined_passed += 1,
            Err(err) => bucket.combined_failed.push(format!("{label}: {err}")),
        }
    }

    // 3. Service NPC check (warehouse, blacksmith, guild master, gatekeeper, other service)
    if target.roles.has_any_service_role() {
        let s_res: Result<(), String> = (|| {
            if is_stub {
                return Err("stub_dialog(greetings_traveler)".to_string());
            }
            if is_refusal {
                return Err("quest_refusal_on_direct_talk".to_string());
            }
            let all_bypasses = extract_all_bypasses(&html);
            let find_first_prefix = |prefixes: &[&str]| -> Option<String> {
                all_bypasses
                    .iter()
                    .find(|c| {
                        let l = c.to_ascii_lowercase();
                        let head = l.split_whitespace().next().unwrap_or("");
                        prefixes.iter().any(|p| head.starts_with(p))
                    })
                    .cloned()
            };
            let actor_id = client.actor_id();
            let ack_teleport_if_moved =
                |client: &mut C4WireClient,
                 last_tp: &mut Option<(i32, i32)>,
                 tp_seq: u64|
                 -> Result<(), String> {
                    *last_tp = None;
                    complete_teleport_barrier(client, tp_seq, timeout)
                };
            let check_html_reply = |client: &mut C4WireClient,
                                    pkt: &crate::wire_client::LoggedPacket,
                                    cmd: &str|
             -> Result<(), String> {
                let r_html = decode_npc_html_message(&pkt.body)
                    .map_err(|e| format!("service_html_decode({cmd}):{e:?}"))?;
                // `npc_dialog::send_npc_html` always appends `ActionFailed (0x25)`; ignore timeout
                // only if a custom handler omits the trailing barrier.
                let _ = client.wait_packet(
                    pkt.seq.saturating_add(1),
                    Duration::from_millis(500),
                    |p| p.opcode == Some(0x25),
                );
                if r_html.npc_object_id != obj_id {
                    return Err(format!(
                        "service_reply_wrong_obj({cmd}: {} != {obj_id})",
                        r_html.npc_object_id
                    ));
                }
                if html_is_stub(&r_html.html) {
                    return Err(format!("service_reply_stub({cmd})"));
                }
                Ok(())
            };

            if target.roles.is_warehouse {
                let Some(dep_cmd) = all_bypasses
                    .iter()
                    .find(|c| c.to_ascii_lowercase().contains("warehouse deposit"))
                    .cloned()
                else {
                    return Err("warehouse_missing_deposit_link".to_string());
                };
                if !all_bypasses
                    .iter()
                    .any(|c| c.to_ascii_lowercase().contains("warehouse withdraw"))
                {
                    return Err("warehouse_missing_withdraw_link".to_string());
                }
                let seq_bp = client.next_seq();
                client.bypass(&dep_cmd)?;
                client
                    .wait_packet(seq_bp, timeout, |p| p.opcode == Some(0x41))
                    .map_err(|_| format!("warehouse_deposit_no_0x41({dep_cmd})"))?;
            } else if target.roles.is_ziggurat {
                let Some(z_cmd) = all_bypasses
                    .iter()
                    .find(|c| {
                        c.to_ascii_lowercase()
                            .contains("seven-signs-dungeon-teleport")
                    })
                    .cloned()
                else {
                    return Err("ziggurat_missing_dungeon_tp_link".to_string());
                };
                let seq_bp = client.next_seq();
                client.bypass(&z_cmd)?;
                let pkt = client
                    .wait_packet(seq_bp, timeout, |p| {
                        matches!(p.opcode, Some(0x25 | 0x0f)) || is_self_teleport_pkt(p, actor_id)
                    })
                    .map_err(|_| format!("ziggurat_no_reply({z_cmd})"))?;
                if pkt.opcode == Some(0x28) {
                    // Best-effort barrier sync before returning the Ziggurat violation error.
                    let _ = ack_teleport_if_moved(client, last_tp, pkt.seq);
                    return Err("ziggurat_allowed_unregistered_teleport_0x28".to_string());
                }
                if pkt.opcode == Some(0x0f) {
                    check_html_reply(client, &pkt, &z_cmd)?;
                }
            } else if target.roles.is_gatekeeper {
                let Some(gk_cmd) = find_first_prefix(&[
                    "gatekeeper-",
                    "cruma-tower-teleport",
                    "seven-signs-dungeon-teleport",
                    "clan-hall",
                    "castle-",
                ]) else {
                    return Err("gatekeeper_missing_teleport_bypass".to_string());
                };
                let seq_bp = client.next_seq();
                client.bypass(&gk_cmd)?;
                let pkt = client
                    .wait_packet(seq_bp, timeout, |p| {
                        matches!(p.opcode, Some(0x0f | 0x25)) || is_self_teleport_pkt(p, actor_id)
                    })
                    .map_err(|_| format!("gatekeeper_no_reply({gk_cmd})"))?;
                match pkt.opcode {
                    Some(0x28) => ack_teleport_if_moved(client, last_tp, pkt.seq)?,
                    Some(0x0f) => check_html_reply(client, &pkt, &gk_cmd)?,
                    Some(0x25) => return Err(format!("gatekeeper_refused_0x25({gk_cmd})")),
                    other => return Err(format!("gatekeeper_unexpected_op({gk_cmd}):{other:?}")),
                }
            } else if target.roles.is_blacksmith {
                let Some(bs_cmd) = find_first_prefix(&[
                    "multisell",
                    "weapon-sa",
                    "mammon-unseal",
                    "change-class",
                    "clan",
                    "crystallization-station",
                ])
                .or_else(|| find_first_prefix(SERVICE_BYPASS_PREFIXES)) else {
                    return Err("blacksmith_missing_service_bypass".to_string());
                };
                let seq_bp = client.next_seq();
                client.bypass(&bs_cmd)?;
                let lower = bs_cmd.to_ascii_lowercase();
                if lower.starts_with("multisell") {
                    let pkt = client
                        .wait_packet(seq_bp, timeout, |p| p.opcode == Some(0xd0))
                        .map_err(|_| format!("blacksmith_multisell_no_0xd0({bs_cmd})"))?;
                    let count = decode_multisell_list_count(&pkt.body)?;
                    if count == 0 {
                        return Err(format!("blacksmith_multisell_empty({bs_cmd})"));
                    }
                } else {
                    let pkt = client
                        .wait_packet(seq_bp, timeout, |p| {
                            matches!(p.opcode, Some(0x0f | 0x10 | 0x11 | 0xd0 | 0x25 | 0x8a))
                                || is_self_teleport_pkt(p, actor_id)
                        })
                        .map_err(|_| format!("blacksmith_no_reply({bs_cmd})"))?;
                    match pkt.opcode {
                        Some(0x28) => ack_teleport_if_moved(client, last_tp, pkt.seq)?,
                        Some(0x0f) => check_html_reply(client, &pkt, &bs_cmd)?,
                        Some(0x25) => return Err(format!("blacksmith_refused_0x25({bs_cmd})")),
                        _ => {}
                    }
                }
            } else if target.roles.is_guild_master {
                let Some(gm_cmd) =
                    find_first_prefix(&["change-class", "clan", "second-profession"])
                        .or_else(|| find_first_prefix(SERVICE_BYPASS_PREFIXES))
                else {
                    return Err("guild_master_missing_service_bypass".to_string());
                };
                let seq_bp = client.next_seq();
                client.bypass(&gm_cmd)?;
                let pkt = client
                    .wait_packet(seq_bp, timeout, |p| {
                        matches!(p.opcode, Some(0x0f | 0x10 | 0x11 | 0xd0 | 0x25 | 0x8a))
                            || is_self_teleport_pkt(p, actor_id)
                    })
                    .map_err(|_| format!("guild_master_no_reply({gm_cmd})"))?;
                match pkt.opcode {
                    Some(0x28) => ack_teleport_if_moved(client, last_tp, pkt.seq)?,
                    Some(0x0f) => check_html_reply(client, &pkt, &gm_cmd)?,
                    Some(0x25) => return Err(format!("guild_master_refused_0x25({gm_cmd})")),
                    _ => {}
                }
            } else {
                let Some(svc_cmd) = find_first_prefix(SERVICE_BYPASS_PREFIXES) else {
                    return Err(format!("service_missing_bypass(kind={})", target.kind));
                };
                let seq_bp = client.next_seq();
                client.bypass(&svc_cmd)?;
                let pkt = client
                    .wait_packet(seq_bp, timeout, |p| {
                        matches!(
                            p.opcode,
                            Some(0x0f | 0x10 | 0x11 | 0xd0 | 0x25 | 0x41 | 0x42 | 0x8a | 0xe2 | 0xe5 | 0xf5)
                        ) || is_self_teleport_pkt(p, actor_id)
                    })
                    .map_err(|_| format!("service_no_reply({svc_cmd})"))?;
                match pkt.opcode {
                    Some(0x28) => ack_teleport_if_moved(client, last_tp, pkt.seq)?,
                    Some(0x0f) => check_html_reply(client, &pkt, &svc_cmd)?,
                    Some(0x25) => return Err(format!("service_refused_0x25({svc_cmd})")),
                    _ => {}
                }
            }
            Ok(())
        })();
        match s_res {
            Ok(()) => bucket.service_passed += 1,
            Err(err) => bucket.service_failed.push(format!("{label}: {err}")),
        }
    }

    // 4. Active quest NPC check
    if target.roles.is_active_quest_npc {
        let q_res: Result<(), String> = (|| {
            if is_stub {
                return Err("stub_dialog(greetings_traveler)".to_string());
            }
            if !target.roles.has_any_service_role() && is_refusal {
                return Err("quest_refusal_on_direct_talk".to_string());
            }
            let Some(ref q_cmd) = quest_link else {
                return Err("missing_quest_link".to_string());
            };
            if let Some(prev) = cached_quest_reply.take() {
                prev
            } else {
                click_quest_link(client, obj_id, q_cmd, timeout)
            }
        })();
        match q_res {
            Ok(()) => bucket.quest_passed += 1,
            Err(err) => bucket.quest_failed.push(format!("{label}: {err}")),
        }
    }
}

fn click_quest_link(
    client: &mut C4WireClient,
    expected_obj_id: i32,
    q_cmd: &str,
    timeout: Duration,
) -> Result<(), String> {
    let seq_q = client.next_seq();
    client.bypass(q_cmd)?;
    let pkt = client
        .wait_packet(seq_q, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|_| format!("quest_link_no_0x0f({q_cmd})"))?;
    let q_html = decode_npc_html_message(&pkt.body)
        .map_err(|e| format!("quest_html_decode({q_cmd}):{e:?}"))?;
    // `npc_dialog::send_npc_html` always appends `ActionFailed (0x25)`.
    let _ = client.wait_packet(pkt.seq.saturating_add(1), Duration::from_millis(500), |p| {
        p.opcode == Some(0x25)
    });
    if q_html.npc_object_id != expected_obj_id {
        return Err(format!(
            "quest_reply_wrong_obj({q_cmd}: {} != {expected_obj_id})",
            q_html.npc_object_id
        ));
    }
    if html_is_stub(&q_html.html) {
        return Err(format!("quest_reply_stub({q_cmd})"));
    }
    Ok(())
}

/// Runs the 4-worker live TCP sweep across all spawned peaceful merchant, service, combined, and
/// active-quest NPCs on the already-running isolated `town_npcs` server.
pub fn run_world_npc_sweep(
    ctx: &mut OracleCtx,
    data_dir: &Path,
    game_port: u16,
    timeout: Duration,
) {
    let census = match build_world_npc_census(data_dir) {
        Ok(c) => c,
        Err(err) => {
            for id in [
                "town_npcs::world_merchants_live_sweep",
                "town_npcs::world_combined_service_quest_live_sweep",
                "town_npcs::world_service_npcs_live_sweep",
                "town_npcs::world_active_quest_npcs_live_sweep",
            ] {
                ctx.fail(
                    id,
                    GROUP,
                    None,
                    Some("npc.dynamic_service_npcs"),
                    "Failed building world NPC census",
                    Some(err.clone()),
                );
            }
            return;
        }
    };

    // Split spatially ordered targets into 4 contiguous chunks so workers stay in distinct regions.
    let worker_count = 4usize.min(census.targets.len().max(1));
    let chunk_size = census.targets.len().div_ceil(worker_count);
    let chunks: Vec<&[WorldNpcTarget]> = census.targets.chunks(chunk_size.max(1)).collect();
    let merged = Mutex::new(SweepBucket::default());
    let worker_errors = Mutex::new(Vec::<String>::new());

    // Pre-create worker characters sequentially to avoid racing account bootstrap.
    let mut worker_creds = Vec::with_capacity(chunks.len());
    for i in 0..chunks.len() {
        let idx = i + 2; // headless_1 is reserved for town_npcs main client
        let acc = format!("headless_{idx}");
        let ch = format!("HeadlessChar{idx}");
        if let Err(err) = ensure_char(game_port, &acc, &ch, timeout) {
            ctx.fail(
                "town_npcs::world_sweep_char_setup",
                GROUP,
                None,
                None,
                format!("Failed creating sweep worker character {ch}"),
                Some(err),
            );
            return;
        }
        worker_creds.push((acc, ch));
    }

    let merged_ref = Arc::new(merged);
    let errs_ref = Arc::new(worker_errors);

    std::thread::scope(|s| {
        for (chunk, (acc, _ch)) in chunks.into_iter().zip(worker_creds.iter()) {
            let merged_w = Arc::clone(&merged_ref);
            let errs_w = Arc::clone(&errs_ref);
            s.spawn(move || {
                let mut local = SweepBucket::default();
                let (mut client, _) = match login_and_read(game_port, acc, true, 150, timeout) {
                    Ok(pair) => pair,
                    Err(err) => {
                        if let Ok(mut e) = errs_w.lock() {
                            e.push(format!("{acc} login failed: {err}"));
                        }
                        return;
                    }
                };
                // Open admin panel once so admin-teleport works cleanly.
                let seq_adm = client.next_seq();
                if let Err(err) = client
                    .say(".admin", 0, None)
                    .and_then(|()| client.wait_packet(seq_adm, timeout, |p| p.opcode == Some(0x0f)))
                    .and_then(|html_pkt| {
                        client.wait_packet(
                            html_pkt.seq.saturating_add(1),
                            timeout,
                            |p| p.opcode == Some(0x25),
                        )
                    })
                {
                    if let Ok(mut e) = errs_w.lock() {
                        e.push(format!("{acc} .admin failed: {err}"));
                    }
                    let _ = client.logout_and_close_ack(timeout);
                    return;
                }

                let mut known_npcs: HashMap<i32, (i32, i32, i32, i32)> = HashMap::new();
                let mut last_tp: Option<(i32, i32)> = None;
                for target in chunk {
                    check_single_target(
                        &mut client,
                        target,
                        &mut known_npcs,
                        &mut last_tp,
                        timeout,
                        &mut local,
                    );
                }
                let _ = client.logout_and_close_ack(timeout);
                if let Ok(mut m) = merged_w.lock() {
                    m.merchant_passed += local.merchant_passed;
                    m.merchant_failed.extend(local.merchant_failed);
                    m.combined_passed += local.combined_passed;
                    m.combined_failed.extend(local.combined_failed);
                    m.service_passed += local.service_passed;
                    m.service_failed.extend(local.service_failed);
                    m.quest_passed += local.quest_passed;
                    m.quest_failed.extend(local.quest_failed);
                }
            });
        }
    });

    let mut bucket = match merged_ref.lock() {
        Ok(mut g) => std::mem::take(&mut *g),
        Err(p) => std::mem::take(&mut *p.into_inner()),
    };
    let w_errs = match errs_ref.lock() {
        Ok(g) => g.clone(),
        Err(p) => p.into_inner().clone(),
    };
    for list in [
        &mut bucket.merchant_failed,
        &mut bucket.combined_failed,
        &mut bucket.service_failed,
        &mut bucket.quest_failed,
    ] {
        list.sort();
    }

    let format_failures = |errs: &[String]| -> String {
        let mut parts = Vec::new();
        if !w_errs.is_empty() {
            parts.push(format!("worker_errors={}", w_errs.join("; ")));
        }
        if !errs.is_empty() {
            let preview: Vec<&str> = errs.iter().take(25).map(String::as_str).collect();
            let more = if errs.len() > 25 {
                format!(" ... (+{} more)", errs.len() - 25)
            } else {
                String::new()
            };
            parts.push(format!("failed({}): {}{more}", errs.len(), preview.join(" | ")));
        }
        parts.join("; ")
    };

    let emit = |ctx: &mut OracleCtx,
                id: &str,
                rule: &str,
                label: &str,
                passed: usize,
                total: usize,
                failed: &[String]| {
        if w_errs.is_empty() && failed.is_empty() && passed == total && total > 0 {
            ctx.pass_with_rule(
                id,
                GROUP,
                rule,
                format!("World-wide {label} live sweep passed {passed}/{total}"),
            );
        } else {
            ctx.fail(
                id,
                GROUP,
                None,
                Some(rule),
                format!("World-wide {label} live sweep passed {passed}/{total}"),
                Some(format_failures(failed)),
            );
        }
    };

    emit(
        ctx,
        "town_npcs::world_merchants_live_sweep",
        "npc.dynamic_service_npcs",
        "merchants (BuyList 0x11 / MultiSell 0xd0)",
        bucket.merchant_passed,
        census.merchant_count,
        &bucket.merchant_failed,
    );
    emit(
        ctx,
        "town_npcs::world_combined_service_quest_live_sweep",
        "npc.dynamic_service_npcs",
        "combined service+quest NPCs (service + Quest link)",
        bucket.combined_passed,
        census.combined_count,
        &bucket.combined_failed,
    );
    emit(
        ctx,
        "town_npcs::world_service_npcs_live_sweep",
        "npc.dynamic_service_npcs",
        &format!(
            "service NPCs (wh={}, bs={}, gm={}, gk={}, other={})",
            census.warehouse_count,
            census.blacksmith_count,
            census.guild_master_count,
            census.gatekeeper_count,
            census.other_service_count
        ),
        bucket.service_passed,
        census.service_count,
        &bucket.service_failed,
    );

    let mut q_failed = bucket.quest_failed;
    if !census.missing_quest_templates.is_empty() {
        q_failed.push(format!(
            "missing_quest_templates={:?}",
            census.missing_quest_templates
        ));
    }
    if !census.unspawned_quest_npcs.is_empty() {
        q_failed.push(format!(
            "unspawned_active_quest_npcs={:?}",
            census.unspawned_quest_npcs
        ));
    }
    emit(
        ctx,
        "town_npcs::world_active_quest_npcs_live_sweep",
        "quest.family_runtime_adapters",
        "active quest NPCs",
        bucket.quest_passed,
        census.quest_count,
        &q_failed,
    );

    // Ensure no check unexpectedly emitted duplicate IDs without a clean status record.
    debug_assert!(ctx
        .checks
        .iter()
        .any(|c| c.id == "town_npcs::world_merchants_live_sweep"
            && matches!(c.status, OracleStatus::Pass | OracleStatus::Fail)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifiers_and_packet_decoders_have_positive_and_negative_controls() {
        let shop_html = r#"<html><body><a action="bypass -h buy-shop npc">Buy</a> <a action="bypass -h html 7001-quest">Quest</a></body></html>"#;
        assert!(!html_is_stub(shop_html));
        assert!(html_has_service_bypass(shop_html));
        assert!(!html_has_noquest_or_refusal(shop_html));
        assert!(!html_has_direct_quest_bypass(shop_html));
        assert_eq!(
            find_trade_bypass(shop_html),
            Some(("buy-shop npc".to_string(), "buy-shop"))
        );
        assert_eq!(
            find_quest_link_bypass(shop_html, 7001),
            Some("html 7001-quest".to_string())
        );

        let stub_html = "<html><body>Guard:<br>Greetings, traveler. Is there something I can help you with?</body></html>";
        assert!(html_is_stub(stub_html));
        assert!(!html_has_service_bypass(stub_html));
        assert!(find_trade_bypass(stub_html).is_none());

        let payne_html = r#"<html><body>Trader Payne:<br>Greetings, traveler. I deal in robust armor and shields.<br><a action="bypass -h buy-shop npc">Buy</a></body></html>"#;
        assert!(!html_is_stub(payne_html));
        assert!(html_has_service_bypass(payne_html));

        let refusal_html = "<html><body>You are either not on a quest that involves this NPC, or you don't meet this NPC's minimum quest requirements.</body></html>";
        assert!(html_has_noquest_or_refusal(refusal_html));

        let hijack_html = r#"<html><body><a action="bypass -h quest 258 accept">Accept</a></body></html>"#;
        assert!(html_has_direct_quest_bypass(hijack_html));
        assert!(!html_has_service_bypass(hijack_html));

        // PurchaseList (0x11) decoder
        let mut pl = vec![0x11];
        pl.extend_from_slice(&0i32.to_le_bytes()); // adena
        pl.extend_from_slice(&1i32.to_le_bytes()); // listId
        pl.extend_from_slice(&1i16.to_le_bytes()); // count = 1
        pl.extend_from_slice(&[0u8; 32]);
        assert_eq!(decode_purchase_list_count(&pl), Ok(1));
        assert!(decode_purchase_list_count(&pl[..15]).is_err());

        // MultiSellList (0xd0) decoder
        let mut ms = vec![0xd0];
        ms.extend_from_slice(&7097i32.to_le_bytes()); // listId
        ms.extend_from_slice(&1i32.to_le_bytes()); // page
        ms.extend_from_slice(&1i32.to_le_bytes()); // finished
        ms.extend_from_slice(&40i32.to_le_bytes()); // pageSize
        ms.extend_from_slice(&15i32.to_le_bytes()); // entryCount
        ms.extend_from_slice(&vec![0u8; 15 * 23]);
        assert_eq!(decode_multisell_list_count(&ms), Ok(15));
        assert!(decode_multisell_list_count(&ms[..21]).is_err());
        assert!(decode_multisell_list_count(&ms[..10]).is_err());
    }

    #[test]
    fn world_npc_census_covers_full_c4_catalog() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("repo root")
            .join("data");
        let census = build_world_npc_census(&data_dir).expect("build world NPC census");
        assert!(census.merchant_count >= 90, "merchants={}", census.merchant_count);
        assert!(census.warehouse_count >= 40, "warehouses={}", census.warehouse_count);
        assert!(census.blacksmith_count >= 20, "blacksmiths={}", census.blacksmith_count);
        assert!(census.gatekeeper_count >= 40, "gatekeepers={}", census.gatekeeper_count);
        assert!(census.quest_count >= 100, "quest_npcs={}", census.quest_count);
        assert!(census.combined_count >= 30, "combined={}", census.combined_count);
    }
}
