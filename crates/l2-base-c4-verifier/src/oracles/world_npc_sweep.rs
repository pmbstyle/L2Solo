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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use l2_c4_protocol::wire::PacketWriter;
use l2_items_core::{multisell, npc_shop_buy_lists};
use l2_quest_core::registry::disabled_reason;
use l2_quest_core::{
    beginner_defs, declarative, forest_watch, low_level_defs, mid_quest, recipe_contract, scripted,
    second_prof,
};
use serde_json::Value;

use crate::oracles::{open_db_readonly, OracleCtx, OracleStatus};
use crate::smokes::{dist_2d, ensure_char, login_and_read, select_target};
use crate::wire_client::{
    decode_items_list, decode_multi_sell_list, decode_npc_html_message, decode_npc_info_header,
    decode_purchase_list, decode_quest_list, decode_teleport_to_location,
    decode_warehouse_withdrawal_header, C4WireClient,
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
    (8101, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 171_936, -17_600, -4_899),
    (8109, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 172_672, -17_600, -4_897),
    (8102, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 82_688, 209_216, -5_437),
    (8110, "Gatekeeper Ziggurat", "Gatekeeper", "Teleporter", 83_440, 209_216, -5_440),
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
const SEAL_MANAGED_NPC_IDS: &[i32] = &[8092, 8093, 8094, 8111, 8112, 8113, 8126];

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
    "adventurer",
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
    pub display_id: Option<i32>,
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
    pub wire_template_id: i32,
    pub name: String,
    pub title: String,
    pub kind: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub territory_spots: Vec<(i32, i32, i32)>,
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

    // Active High-Grade Recipe Field Contracts (`Q1007`–`Q1013`), matching `l2-server` registry.
    let _ = data_dir;
    ids.extend(recipe_contract::ACTIVE_CONTRACT_NPC_IDS.iter().copied());

    Ok(ids)
}

fn load_seven_signs_festival_guide_locations(
    data_dir: &Path,
) -> Result<Vec<(i32, (i32, i32, i32))>, String> {
    let path = data_dir.join("World").join("c4_seven_signs.json");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let val: Value =
        serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display()))?;
    let Some(locations) = val.get("locations").and_then(Value::as_object) else {
        return Ok(Vec::new());
    };
    let mut guides = Vec::new();
    for (key, value) in locations {
        let Ok(id) = key.parse::<i32>() else {
            continue;
        };
        if !((8127..=8131).contains(&id) || (8137..=8141).contains(&id)) {
            continue;
        }
        let Some(points) = value.as_array() else {
            continue;
        };
        let first_coord = points.iter().find_map(|point| {
            let parts = point.as_array()?;
            let x = i32::try_from(parts.first()?.as_i64()?).ok()?;
            let y = i32::try_from(parts.get(1)?.as_i64()?).ok()?;
            let z = i32::try_from(parts.get(2)?.as_i64()?).ok()?;
            Some((x, y, z))
        });
        if let Some(coord) = first_coord {
            guides.push((id, coord));
        }
    }
    guides.sort_by_key(|(id, _)| *id);
    Ok(guides)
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
        let display_id = tmpl
            .and_then(|t| t.get("displayId"))
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok())
            .filter(|&v| v > 0);
        let hostile = tmpl
            .and_then(|t| t.get("hostile"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        out.insert(
            self_id,
            WorldNpcTemplate {
                self_id,
                display_id,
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
            display_id: None,
            name: name.to_string(),
            title: title.to_string(),
            kind: kind.to_string(),
            hostile: false,
        });
    }
    // Seven Signs Festival Guides (Q635 acolytes) are synthesized from c4_seven_signs.json#locations.
    for (sid, _) in load_seven_signs_festival_guide_locations(data_dir)? {
        out.entry(sid).or_insert_with(|| WorldNpcTemplate {
            self_id: sid,
            display_id: None,
            name: "Festival Guide".to_string(),
            title: String::new(),
            kind: "Npc".to_string(),
            hostile: false,
        });
    }
    Ok(out)
}

fn collect_dynamic_quest_spawn_ids() -> (BTreeSet<i32>, BTreeSet<i32>) {
    let mut quest_spawns = BTreeSet::new();
    let mut personal_npcs = BTreeSet::new();
    for qid in scripted::all_ids() {
        if disabled_reason(qid).is_some() {
            continue;
        }
        if let Some(meta) = scripted::meta(qid) {
            quest_spawns.extend(meta.quest_spawns.iter().copied());
        }
    }
    for qid in mid_quest::all_ids() {
        if disabled_reason(qid).is_some() {
            continue;
        }
        if let Some(meta) = mid_quest::meta(qid) {
            quest_spawns.extend(meta.quest_spawns.iter().copied());
        }
    }
    for qid in second_prof::all_ids() {
        if disabled_reason(qid).is_some() {
            continue;
        }
        if let Some(meta) = second_prof::meta(qid) {
            quest_spawns.extend(meta.quest_spawns.iter().copied());
            personal_npcs.extend(meta.personal_npcs.iter().copied());
        }
    }
    quest_spawns.extend(personal_npcs.iter().copied());
    (quest_spawns, personal_npcs)
}

fn area_bounds_centroid(area: &Value) -> Option<(i32, i32, i32)> {
    let bounds = area.get("bounds").and_then(Value::as_array)?;
    if bounds.is_empty() {
        return None;
    }
    let mut sx = 0i64;
    let mut sy = 0i64;
    let mut sz = 0i64;
    let mut n = 0i64;
    for pt in bounds {
        let (Some(x), Some(y), Some(min_z), Some(max_z)) = (
            pt.get("locX").and_then(Value::as_i64),
            pt.get("locY").and_then(Value::as_i64),
            pt.get("minZ").and_then(Value::as_i64),
            pt.get("maxZ").and_then(Value::as_i64),
        ) else {
            return None;
        };
        sx = sx.checked_add(x)?;
        sy = sy.checked_add(y)?;
        sz = sz.checked_add(min_z.checked_add(max_z)? / 2)?;
        n = n.checked_add(1)?;
    }
    Some((
        i32::try_from(sx / n).ok()?,
        i32::try_from(sy / n).ok()?,
        i32::try_from(sz / n).ok()?,
    ))
}

fn area_bounds_area_and_center(area: &Value) -> Option<(i64, (i32, i32, i32))> {
    let bounds = area.get("bounds").and_then(Value::as_array)?;
    if bounds.is_empty() {
        return None;
    }
    let center = area_bounds_centroid(area)?;
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (i64::MAX, i64::MIN, i64::MAX, i64::MIN);
    for pt in bounds {
        let (Some(x), Some(y)) = (
            pt.get("locX").and_then(Value::as_i64),
            pt.get("locY").and_then(Value::as_i64),
        ) else {
            return None;
        };
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    let w = (max_x - min_x).max(1);
    let h = (max_y - min_y).max(1);
    Some((w.saturating_mul(h), center))
}

fn load_first_spawn_coords(
    data_dir: &Path,
) -> Result<(BTreeMap<i32, (i32, i32, i32)>, BTreeMap<i32, Vec<(i32, i32, i32)>>), String> {
    let mut spawns: BTreeMap<i32, (i32, i32, i32)> = BTreeMap::new();
    let mut territory_ranked: BTreeMap<i32, Vec<(f64, (i32, i32, i32))>> = BTreeMap::new();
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
                let has_point = sp
                    .get("coords")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty());
                if has_point {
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
                        territory_ranked.remove(&sid);
                    }
                } else if let Some((bbox_area, center)) = area_bounds_area_and_center(area) {
                    let total = sp.get("total").and_then(Value::as_f64).unwrap_or(1.0);
                    let density = total / (bbox_area as f64).max(1.0);
                    territory_ranked.entry(sid).or_default().push((density, center));
                }
            }
        }
    }
    let mut territory_spots: BTreeMap<i32, Vec<(i32, i32, i32)>> = BTreeMap::new();
    for (sid, mut rows) in territory_ranked {
        if spawns.contains_key(&sid) {
            continue;
        }
        rows.sort_by(|a, b| b.0.total_cmp(&a.0));
        let coords: Vec<(i32, i32, i32)> = rows.into_iter().take(12).map(|(_, p)| p).collect();
        if let Some(&first) = coords.first() {
            spawns.insert(sid, first);
            territory_spots.insert(sid, coords);
        }
    }
    for &(sid, _, _, _, x, y, z) in DYNAMIC_RUNTIME_SPAWNS {
        spawns.entry(sid).or_insert((x, y, z));
    }
    for (sid, coord) in load_seven_signs_festival_guide_locations(data_dir)? {
        spawns.entry(sid).or_insert(coord);
    }
    Ok((spawns, territory_spots))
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
        || tl.contains("priest of the earth")
        || tl.contains("hierarch");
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
    ) || matches!(sid, 8126 | 90_001)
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
    let (spawns, territory_map) = load_first_spawn_coords(data_dir)?;
    let active_quest_npc_ids = collect_active_quest_npc_ids(data_dir)?;
    let (dynamic_quest_spawn_ids, personal_quest_npc_ids) = collect_dynamic_quest_spawn_ids();

    let mut missing_quest_templates = Vec::new();
    let mut unspawned_quest_npcs = Vec::new();
    for &qid in &active_quest_npc_ids {
        if !templates.contains_key(&qid) {
            missing_quest_templates.push(qid);
        } else if !spawns.contains_key(&qid)
            && !dynamic_quest_spawn_ids.contains(&qid)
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
        if SEAL_MANAGED_NPC_IDS.contains(&sid) || personal_quest_npc_ids.contains(&sid) {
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
            wire_template_id: tmpl.display_id.unwrap_or(sid),
            name: tmpl.name.clone(),
            title: tmpl.title.clone(),
            kind: tmpl.kind.clone(),
            x,
            y,
            z,
            territory_spots: territory_map.get(&sid).cloned().unwrap_or_default(),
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
    known_npcs: &mut HashMap<i32, Vec<(i32, i32, i32, i32)>>,
    last_tp: &mut Option<(i32, i32, i32)>,
    timeout: Duration,
) -> Result<(i32, String), String> {
    let pick_closest = |map: &HashMap<i32, Vec<(i32, i32, i32, i32)>>, t: &WorldNpcTarget| {
        map.get(&t.wire_template_id).and_then(|rows| {
            rows.iter()
                .copied()
                .min_by(|a, b| {
                    let da = dist_2d(a.1, a.2, t.x, t.y).powi(2) + f64::from(a.3 - t.z).powi(2);
                    let db = dist_2d(b.1, b.2, t.x, t.y).powi(2) + f64::from(b.3 - t.z).powi(2);
                    da.total_cmp(&db)
                })
        })
    };
    let need_tp = match (pick_closest(known_npcs, target), *last_tp) {
        (Some((_, nx, ny, nz)), Some((px, py, pz))) => {
            dist_2d(nx, ny, px, py) > 30.0 || (nz - pz).abs() > 150
        }
        _ => true,
    };
    if need_tp {
        let seq_tp = fast_teleport_and_sync(client, target.x, target.y, target.z, timeout)?;
        known_npcs.clear();
        for p in client.packets_from(seq_tp) {
            if p.opcode == Some(0x16) {
                if let Ok(n) = decode_npc_info_header(&p.body) {
                    let entries = known_npcs.entry(n.template_id).or_default();
                    if let Some(existing) = entries.iter_mut().find(|e| e.0 == n.object_id) {
                        *existing = (n.object_id, n.x, n.y, n.z);
                    } else {
                        entries.push((n.object_id, n.x, n.y, n.z));
                    }
                }
            }
        }
        *last_tp = Some((target.x, target.y, target.z));
    }

    let found = if target.territory_spots.is_empty() {
        pick_closest(known_npcs, target).filter(|&(_, nx, ny, nz)| {
            dist_2d(nx, ny, target.x, target.y) <= 600.0 && (nz - target.z).abs() <= 400
        })
    } else {
        let mut hit = pick_closest(known_npcs, target);
        if hit.is_none() {
            for &(tx, ty, tz) in target.territory_spots.iter().skip(1) {
                let seq_tp = fast_teleport_and_sync(client, tx, ty, tz, timeout)?;
                known_npcs.clear();
                for p in client.packets_from(seq_tp) {
                    if p.opcode == Some(0x16) {
                        if let Ok(n) = decode_npc_info_header(&p.body) {
                            let entries = known_npcs.entry(n.template_id).or_default();
                            if let Some(existing) = entries.iter_mut().find(|e| e.0 == n.object_id) {
                                *existing = (n.object_id, n.x, n.y, n.z);
                            } else {
                                entries.push((n.object_id, n.x, n.y, n.z));
                            }
                        }
                    }
                }
                *last_tp = Some((tx, ty, tz));
                if let Some(cand) = known_npcs.get(&target.wire_template_id).and_then(|rows| {
                    rows.iter().copied().min_by(|a, b| {
                        dist_2d(a.1, a.2, tx, ty).total_cmp(&dist_2d(b.1, b.2, tx, ty))
                    })
                }) {
                    hit = Some(cand);
                    break;
                }
            }
        }
        hit
    };
    let (obj_id, mut nx, mut ny, mut nz) = found.ok_or_else(|| "not_in_aoi".to_string())?;
    if !target.territory_spots.is_empty()
        && last_tp.is_none_or(|(px, py, pz)| dist_2d(nx, ny, px, py) > 150.0 || (nz - pz).abs() > 150)
    {
        let seq_close = fast_teleport_and_sync(client, nx, ny, nz, timeout)?;
        known_npcs.clear();
        for p in client.packets_from(seq_close) {
            if p.opcode == Some(0x16) {
                if let Ok(n) = decode_npc_info_header(&p.body) {
                    let entries = known_npcs.entry(n.template_id).or_default();
                    if let Some(existing) = entries.iter_mut().find(|e| e.0 == n.object_id) {
                        *existing = (n.object_id, n.x, n.y, n.z);
                    } else {
                        entries.push((n.object_id, n.x, n.y, n.z));
                    }
                }
            }
        }
        *last_tp = Some((nx, ny, nz));
        if let Some(&(_, ux, uy, uz)) = known_npcs
            .get(&target.wire_template_id)
            .and_then(|rows| rows.iter().find(|r| r.0 == obj_id))
        {
            nx = ux;
            ny = uy;
            nz = uz;
        }
    }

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

/// Dynamically loaded authorization/item/alliance gates so the sweep verifies gated NPCs
/// as strict negative controls instead of weakening checks or expecting unauthorized access.
#[derive(Clone, Debug, Default)]
struct SweepGateSets {
    owner_gated_shop_npcs: HashSet<i32>,
    item_gated_tp_npcs: HashSet<i32>,
    alliance_gated_tp_npcs: HashSet<i32>,
}

fn load_sweep_gate_sets(data_dir: &Path) -> Result<SweepGateSets, String> {
    let mut gates = SweepGateSets::default();

    // Castle chamberlains & mercenary managers (matching shop.rs::restrict_restricted_npc_shop).
    let castle_path = data_dir.join("World").join("c4_castle_services.json");
    let castle_raw =
        fs::read_to_string(&castle_path).map_err(|e| format!("read {}: {e}", castle_path.display()))?;
    let castle_doc: Value =
        serde_json::from_str(&castle_raw).map_err(|e| format!("parse {}: {e}", castle_path.display()))?;
    if let Some(castles) = castle_doc.get("castles").and_then(Value::as_array) {
        for c in castles {
            if let Some(npcs) = c.get("npcs").and_then(Value::as_array) {
                for row in npcs {
                    if let Some(arr) = row.as_array() {
                        let kind = arr.first().and_then(Value::as_str).unwrap_or("");
                        if matches!(kind, "chamberlain" | "mercenary") {
                            if let Some(id) = arr.get(1).and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                                gates.owner_gated_shop_npcs.insert(id);
                            }
                        }
                    }
                }
            }
        }
    }
    gates.owner_gated_shop_npcs.insert(12_256);
    gates.owner_gated_shop_npcs.insert(12_321);

    // Clan hall managers & stewards (matching shop.rs clan_halls manager_ids check).
    let ch_path = data_dir.join("ClanHalls").join("catalog.json");
    let ch_raw = fs::read_to_string(&ch_path).map_err(|e| format!("read {}: {e}", ch_path.display()))?;
    let ch_doc: Value =
        serde_json::from_str(&ch_raw).map_err(|e| format!("parse {}: {e}", ch_path.display()))?;
    if let Some(halls) = ch_doc
        .as_array()
        .or_else(|| ch_doc.get("halls").and_then(Value::as_array))
        .or_else(|| ch_doc.get("clanHalls").and_then(Value::as_array))
    {
        for h in halls {
            if let Some(mids) = h.get("managerIds").and_then(Value::as_array) {
                for v in mids {
                    if let Some(id) = v.as_i64().and_then(|n| i32::try_from(n).ok()) {
                        gates.owner_gated_shop_npcs.insert(id);
                    }
                }
            }
        }
    }

    // Item-gated (e.g. Dimension Vertex stones) and alliance-gated (PositionForFriend) teleporters.
    let tp_path = data_dir.join("World").join("c4_teleports.json");
    let tp_raw = fs::read_to_string(&tp_path).map_err(|e| format!("read {}: {e}", tp_path.display()))?;
    let tp_doc: Value =
        serde_json::from_str(&tp_raw).map_err(|e| format!("parse {}: {e}", tp_path.display()))?;
    if let Some(specials) = tp_doc.get("specialTeleporters").and_then(Value::as_array) {
        for s in specials {
            let Some(npc_id) = s.get("npcId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) else {
                continue;
            };
            let list = s.get("list").and_then(Value::as_str).unwrap_or("");
            if list == "PositionForFriend" {
                gates.alliance_gated_tp_npcs.insert(npc_id);
            }
            if let Some(routes) = s.get("routes").and_then(Value::as_array) {
                if !routes.is_empty()
                    && routes
                        .iter()
                        .all(|r| r.get("itemId").and_then(Value::as_i64).is_some_and(|id| id > 0))
                {
                    gates.item_gated_tp_npcs.insert(npc_id);
                }
            }
        }
    }

    Ok(gates)
}

fn send_bypass_assert_absent_opcode(
    client: &mut C4WireClient,
    cmd: &str,
    forbidden_opcode: u8,
    actor_id: Option<i32>,
    timeout: Duration,
) -> Result<(), String> {
    let seq = client.next_seq();
    client.bypass(cmd)?;
    let seq_ql = client.next_seq();
    client.quest_list()?;
    let ql_pkt = client
        .wait_packet(seq_ql, timeout, |p| p.opcode == Some(0x80))
        .map_err(|e| format!("barrier({cmd}) wait 0x80: {e}"))?;
    let hit_forbidden = client
        .packets_from(seq)
        .take_while(|p| p.seq < ql_pkt.seq)
        .any(|p| {
            if forbidden_opcode == 0x28 {
                is_self_teleport_pkt(p, actor_id)
            } else {
                p.opcode == Some(forbidden_opcode)
            }
        });
    if hit_forbidden {
        return Err(format!(
            "bypass({cmd}) unexpectedly emitted forbidden opcode 0x{forbidden_opcode:02x}"
        ));
    }
    Ok(())
}

fn check_single_target(
    client: &mut C4WireClient,
    target: &WorldNpcTarget,
    gates: &SweepGateSets,
    known_npcs: &mut HashMap<i32, Vec<(i32, i32, i32, i32)>>,
    last_tp: &mut Option<(i32, i32, i32)>,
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
            if gates.owner_gated_shop_npcs.contains(&target.self_id) {
                if find_trade_bypass(&html).is_some() {
                    return Err("owner_gated_shop_exposed_to_non_owner".to_string());
                }
                send_bypass_assert_absent_opcode(
                    client,
                    "buy-shop npc",
                    0x11,
                    client.actor_id(),
                    timeout,
                )?;
                return Ok(());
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
                // Consume trailing ActionFailed (0x25) barrier so subsequent steps never read it stale.
                let _ = client.wait_packet(
                    pkt.seq.saturating_add(1),
                    Duration::from_millis(500),
                    |p| p.opcode == Some(0x25),
                );
                let count = decode_purchase_list_count(&pkt.body)?;
                if count == 0 {
                    return Err(format!("buy_list_empty({cmd})"));
                }
            } else {
                let pkt = client
                    .wait_packet(seq_bp, timeout, |p| p.opcode == Some(0xd0))
                    .map_err(|_| format!("trade_bypass({cmd})_no_0xd0"))?;
                let _ = client.wait_packet(
                    pkt.seq.saturating_add(1),
                    Duration::from_millis(500),
                    |p| p.opcode == Some(0x25),
                );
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
                 last_tp: &mut Option<(i32, i32, i32)>,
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
                let is_outside_ziggurat = matches!(target.self_id, 8095..=8102 | 8114..=8119);
                if pkt.opcode == Some(0x28) {
                    // Best-effort barrier sync before returning any violation error.
                    ack_teleport_if_moved(client, last_tp, pkt.seq)?;
                    if is_outside_ziggurat {
                        return Err("ziggurat_allowed_unregistered_teleport_0x28".to_string());
                    }
                } else if !is_outside_ziggurat {
                    return Err(format!("exit_ziggurat_refused_exit(op={:?})", pkt.opcode));
                } else if pkt.opcode == Some(0x0f) {
                    check_html_reply(client, &pkt, &z_cmd)?;
                }
            } else if target.roles.is_gatekeeper {
                if gates.alliance_gated_tp_npcs.contains(&target.self_id) {
                    if find_first_prefix(&["gatekeeper-"]).is_some() {
                        return Err("alliance_gatekeeper_exposed_without_mark".to_string());
                    }
                    send_bypass_assert_absent_opcode(
                        client,
                        "gatekeeper-teleport special-PositionForFriend-1",
                        0x28,
                        actor_id,
                        timeout,
                    )?;
                    return Ok(());
                }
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
                if gates.item_gated_tp_npcs.contains(&target.self_id) {
                    match pkt.opcode {
                        Some(0x25) => {}
                        Some(0x28) => {
                            ack_teleport_if_moved(client, last_tp, pkt.seq)?;
                            return Err(format!("item_gated_gatekeeper_teleported_without_item({gk_cmd})"));
                        }
                        other => {
                            return Err(format!("item_gated_gatekeeper_unexpected_op({gk_cmd}):{other:?}"));
                        }
                    }
                } else {
                    match pkt.opcode {
                        Some(0x28) => ack_teleport_if_moved(client, last_tp, pkt.seq)?,
                        Some(0x0f) => check_html_reply(client, &pkt, &gk_cmd)?,
                        Some(0x25) => return Err(format!("gatekeeper_refused_0x25({gk_cmd})")),
                        other => return Err(format!("gatekeeper_unexpected_op({gk_cmd}):{other:?}")),
                    }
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
                        Some(0x11) => {
                            let _ = decode_purchase_list_count(&pkt.body)?;
                        }
                        Some(0x10) => {
                            let _ = decode_sell_list_entries(&pkt.body)?;
                        }
                        Some(0xd0) => {
                            if decode_multisell_list_count(&pkt.body)? == 0 {
                                return Err(format!("blacksmith_multisell_empty({bs_cmd})"));
                            }
                        }
                        Some(0x25) => return Err(format!("blacksmith_refused_0x25({bs_cmd})")),
                        other => return Err(format!("blacksmith_unexpected_op({bs_cmd}):{other:?}")),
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
                    Some(0x11) => {
                        let _ = decode_purchase_list_count(&pkt.body)?;
                    }
                    Some(0x10) => {
                        let _ = decode_sell_list_entries(&pkt.body)?;
                    }
                    Some(0xd0) => {
                        if decode_multisell_list_count(&pkt.body)? == 0 {
                            return Err(format!("guild_master_multisell_empty({gm_cmd})"));
                        }
                    }
                    Some(0x25) => return Err(format!("guild_master_refused_0x25({gm_cmd})")),
                    other => return Err(format!("guild_master_unexpected_op({gm_cmd}):{other:?}")),
                }
            } else {
                // Keep the sweep character unregistered for Seven Signs so outside Ziggurat
                // access-denial checks stay honest across the entire spatial tour.
                if gates.owner_gated_shop_npcs.contains(&target.self_id)
                    && find_first_prefix(&["castle-", "clan-hall"]).is_none()
                {
                    if find_trade_bypass(&html).is_some() {
                        return Err("owner_gated_service_exposed_to_non_owner".to_string());
                    }
                    send_bypass_assert_absent_opcode(
                        client,
                        "buy-shop npc",
                        0x11,
                        actor_id,
                        timeout,
                    )?;
                    return Ok(());
                }
                let Some(svc_cmd) = all_bypasses
                    .iter()
                    .find(|c| {
                        target.kind == "Adventurer" && c.to_ascii_lowercase().starts_with("adventurer")
                    })
                    .cloned()
                    .or_else(|| {
                        all_bypasses
                            .iter()
                            .find(|c| {
                                let l = c.to_ascii_lowercase();
                                l.starts_with("seven-signs ")
                                    && (l.contains("record") || l.contains("status") || l.contains("info"))
                            })
                            .cloned()
                    })
                    .or_else(|| {
                        all_bypasses
                            .iter()
                            .find(|c| {
                                let l = c.to_ascii_lowercase();
                                let head = l.split_whitespace().next().unwrap_or("");
                                !l.starts_with("seven-signs join")
                                    && SERVICE_BYPASS_PREFIXES.iter().any(|p| head.starts_with(p))
                            })
                            .cloned()
                    })
                    .or_else(|| find_first_prefix(SERVICE_BYPASS_PREFIXES))
                    .or_else(|| (target.self_id == 90_002).then(|| quest_link.clone()).flatten())
                else {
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
                    Some(0x11) => {
                        let _ = decode_purchase_list_count(&pkt.body)?;
                    }
                    Some(0x10) => {
                        let _ = decode_sell_list_entries(&pkt.body)?;
                    }
                    Some(0xd0) => {
                        if decode_multisell_list_count(&pkt.body)? == 0 {
                            return Err(format!("service_multisell_empty({svc_cmd})"));
                        }
                    }
                    Some(0x41 | 0x42) => {
                        let (_, _, count) = decode_wh_header_any(&pkt.body)
                            .map_err(|e| format!("service_wh_decode({svc_cmd}):{e}"))?;
                        if count < 0 {
                            return Err(format!("service_wh_negative_count({svc_cmd}):{count}"));
                        }
                    }
                    Some(0x25) => return Err(format!("service_refused_0x25({svc_cmd})")),
                    Some(0x8a | 0xe2 | 0xe5 | 0xf5) => {
                        if pkt.body.len() < 5 {
                            return Err(format!("service_short_pkt({svc_cmd}):len={}", pkt.body.len()));
                        }
                    }
                    other => return Err(format!("service_unexpected_op({svc_cmd}):{other:?}")),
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

/// Decodes the first `(object_id, self_id, amount, price)` row from `SellList (0x10)`.
fn decode_sell_list_entries(body: &[u8]) -> Result<Vec<(i32, i32, u32, u32)>, String> {
    if body.len() < 11 || body[0] != 0x10 {
        return Err(format!("short or wrong SellList (0x10) len={}", body.len()));
    }
    let count = i16::from_le_bytes([body[9], body[10]]);
    if count < 0 {
        return Err(format!("negative SellList count {count}"));
    }
    let mut off = 11usize;
    let mut out = Vec::with_capacity(count as usize);
    for _ in 0..count {
        if off + 32 > body.len() {
            return Err("truncated SellList (0x10) entry".to_string());
        }
        let obj_id = i32::from_le_bytes([body[off + 2], body[off + 3], body[off + 4], body[off + 5]]);
        let self_id = i32::from_le_bytes([body[off + 6], body[off + 7], body[off + 8], body[off + 9]]);
        let amount = u32::from_le_bytes([body[off + 10], body[off + 11], body[off + 12], body[off + 13]]);
        let price = u32::from_le_bytes([body[off + 28], body[off + 29], body[off + 30], body[off + 31]]);
        out.push((obj_id, self_id, amount, price));
        off += 32;
    }
    Ok(out)
}

fn send_buy_one(client: &mut C4WireClient, list_id: i32, self_id: i32, amount: i32) -> Result<(), String> {
    let mut buf = Vec::with_capacity(17);
    buf.push(0x1f);
    buf.extend_from_slice(&list_id.to_le_bytes());
    buf.extend_from_slice(&1i32.to_le_bytes());
    buf.extend_from_slice(&self_id.to_le_bytes());
    buf.extend_from_slice(&amount.to_le_bytes());
    client.send_raw(&buf)
}

fn send_sell_one(client: &mut C4WireClient, list_id: i32, obj_id: i32, self_id: i32, amount: i32) -> Result<(), String> {
    let mut buf = Vec::with_capacity(21);
    buf.push(0x1e);
    buf.extend_from_slice(&list_id.to_le_bytes());
    buf.extend_from_slice(&1i32.to_le_bytes());
    buf.extend_from_slice(&obj_id.to_le_bytes());
    buf.extend_from_slice(&self_id.to_le_bytes());
    buf.extend_from_slice(&amount.to_le_bytes());
    client.send_raw(&buf)
}

fn send_wh_transfer(client: &mut C4WireClient, opcode: u8, obj_id: i32, amount: i32) -> Result<(), String> {
    let mut buf = Vec::with_capacity(13);
    buf.push(opcode);
    buf.extend_from_slice(&1i32.to_le_bytes());
    buf.extend_from_slice(&obj_id.to_le_bytes());
    buf.extend_from_slice(&amount.to_le_bytes());
    client.send_raw(&buf)
}

fn send_multisell_choose(client: &mut C4WireClient, list_id: i32, entry_id: i32, amount: i32) -> Result<(), String> {
    let mut buf = Vec::with_capacity(13);
    buf.push(0xa7);
    buf.extend_from_slice(&list_id.to_le_bytes());
    buf.extend_from_slice(&entry_id.to_le_bytes());
    buf.extend_from_slice(&amount.to_le_bytes());
    client.send_raw(&buf)
}

pub(super) fn decode_wh_header_any(body: &[u8]) -> Result<(i16, i32, i16), String> {
    if !matches!(body.first().copied(), Some(0x41 | 0x42)) {
        return Err(format!("unexpected warehouse list opcode {:?}", body.first()));
    }
    let mut normalized = body.to_vec();
    normalized[0] = 0x42;
    decode_warehouse_withdrawal_header(&normalized).map_err(|e| format!("decode wh header: {e:?}"))
}

fn lookup_item_base_price(data_dir: &Path, target_self_id: i32) -> Result<i64, String> {
    fn walk(dir: &Path, target_self_id: i32) -> Result<Option<i64>, String> {
        let entries = fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("dir entry: {e}"))?;
            let path = entry.path();
            if path.is_dir() {
                if let Some(p) = walk(&path, target_self_id)? {
                    return Ok(Some(p));
                }
            } else if path.extension().and_then(|e| e.to_str()) == Some("json") {
                let raw = fs::read_to_string(&path)
                    .map_err(|e| format!("read {}: {e}", path.display()))?;
                let Ok(val) = serde_json::from_str::<Value>(&raw) else {
                    continue;
                };
                if let Some(arr) = val.as_array() {
                    for item in arr {
                        let sid = item.get("selfId").and_then(Value::as_i64).unwrap_or(-1);
                        if sid == i64::from(target_self_id) {
                            let price = item
                                .get("template")
                                .and_then(|t| t.get("price"))
                                .and_then(Value::as_f64)
                                .unwrap_or(0.0);
                            return Ok(Some(price.round() as i64));
                        }
                    }
                }
            }
        }
        Ok(None)
    }
    walk(&data_dir.join("Items"), target_self_id)?
        .ok_or_else(|| format!("base price not found in data/Items for selfId={target_self_id}"))
}

fn db_char_adena_and_item(db_path: &Path, char_name: &str, self_id: i32) -> Result<(i64, i64, i64), String> {
    let conn = open_db_readonly(db_path)?;
    let char_id: i64 = conn
        .query_row(
            "SELECT id FROM characters WHERE name = ?1",
            [char_name],
            |r| r.get(0),
        )
        .map_err(|e| format!("db lookup char {char_name}: {e}"))?;
    let adena: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(amount), 0) FROM items WHERE characterId = ?1 AND selfId = 57 AND amount > 0",
            [char_id],
            |r| r.get(0),
        )
        .map_err(|e| format!("db adena {char_name}: {e}"))?;
    let qty: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(amount), 0) FROM items WHERE characterId = ?1 AND selfId = ?2 AND amount > 0",
            rusqlite::params![char_id, self_id],
            |r| r.get(0),
        )
        .map_err(|e| format!("db qty item {self_id}: {e}"))?;
    Ok((char_id, adena, qty))
}

fn db_account_wh_qty(db_path: &Path, account: &str, self_id: i32) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(amount), 0) FROM account_warehouse_items WHERE accountName = ?1 COLLATE NOCASE AND selfId = ?2 AND amount > 0",
        rusqlite::params![account, self_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("db wh qty {self_id}: {e}"))
}

fn talk_known_world_npc(
    client: &mut C4WireClient,
    self_id: i32,
    x: i32,
    y: i32,
    z: i32,
    timeout: Duration,
) -> Result<(i32, String), String> {
    let seq_tp = fast_teleport_and_sync(client, x, y, z, timeout)?;
    let mut best: Option<(f64, i32, i32, i32, i32)> = None;
    for p in client.packets_from(seq_tp) {
        if p.opcode == Some(0x16) {
            if let Ok(n) = decode_npc_info_header(&p.body) {
                if n.template_id == self_id {
                    let d = dist_2d(n.x, n.y, x, y) + f64::from((n.z - z).abs());
                    if best.is_none_or(|b| d < b.0) {
                        best = Some((d, n.object_id, n.x, n.y, n.z));
                    }
                }
            }
        }
    }
    let (_, obj_id, nx, ny, nz) = best.ok_or_else(|| format!("npc {self_id} not_in_aoi"))?;
    let seq_talk = client.next_seq();
    select_target(client, obj_id, nx, ny, nz, timeout)
        .and_then(|()| client.action(obj_id, nx, ny, nz, false))?;
    let pkt = client
        .wait_packet(seq_talk, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("npc {self_id} no_html: {e}"))?;
    let html = decode_npc_html_message(&pkt.body).map_err(|e| format!("html_decode: {e:?}"))?;
    let _ = client.wait_packet(pkt.seq.saturating_add(1), Duration::from_millis(500), |p| {
        p.opcode == Some(0x25)
    });
    if html.npc_object_id != obj_id {
        return Err(format!(
            "npc {self_id} talk wrong obj_id: {} != {obj_id}",
            html.npc_object_id
        ));
    }
    Ok((obj_id, html.html))
}

struct DoubleLockSummary {
    merchant_err: Option<String>,
    combined_err: Option<String>,
    service_err: Option<String>,
}

fn run_double_lock_transactions(
    data_dir: &Path,
    db_path: &Path,
    game_port: u16,
    timeout: Duration,
) -> DoubleLockSummary {
    let acc = "headless_dl";
    let ch = "HeadlessCharDl";
    let mut client = match ensure_char(game_port, acc, ch, timeout)
        .and_then(|()| login_and_read(game_port, acc, true, 150, timeout))
    {
        Ok((c, _)) => c,
        Err(e) => {
            let msg = format!("double_lock setup failed: {e}");
            return DoubleLockSummary {
                merchant_err: Some(msg.clone()),
                combined_err: Some(msg.clone()),
                service_err: Some(msg),
            };
        }
    };
    let seq_adm = client.next_seq();
    if let Err(e) = client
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
        let _ = client.logout_and_close_ack(timeout);
        let msg = format!("double_lock .admin failed: {e}");
        return DoubleLockSummary {
            merchant_err: Some(msg.clone()),
            combined_err: Some(msg.clone()),
            service_err: Some(msg),
        };
    }

    // 1. Merchant Double-Lock: insufficient-Adena refusal + real Buy (0x1f) + Sell (0x1e) + canonical C4 sell price + SQLite DB check.
    let merchant_err = (|| -> Result<(), String> {
        let (_, giran_html) = talk_known_world_npc(&mut client, 7082, 80_518, 147_873, -3_506, timeout)?;
        let (buy_cmd, _) = find_trade_bypass(&giran_html)
            .ok_or_else(|| "giran merchant 7082 missing buy-shop".to_string())?;
        let seq_list = client.next_seq();
        client.bypass(&buy_cmd)?;
        let pl_pkt = client
            .wait_packet(seq_list, timeout, |p| p.opcode == Some(0x11))
            .map_err(|e| format!("7082 no 0x11: {e}"))?;
        let _ = client.wait_packet(pl_pkt.seq.saturating_add(1), Duration::from_millis(500), |p| {
            p.opcode == Some(0x25)
        });
        let pl = decode_purchase_list(&pl_pkt.body).map_err(|e| format!("decode 0x11: {e}"))?;
        let &(item_self_id, unit_price) = pl
            .entries
            .iter()
            .filter(|&&(_, p)| p > 0)
            .min_by_key(|&&(_, p)| p)
            .ok_or_else(|| "7082 purchase list has no positive-price item".to_string())?;

        // Negative control: 0 Adena must emit an explicit refusal (0x25/0x4a/0x64) with no DB mutation.
        let (_, adena_zero, qty_zero) = db_char_adena_and_item(db_path, ch, item_self_id)?;
        if adena_zero >= unit_price {
            return Err(format!("fresh char unexpectedly had {adena_zero} adena >= {unit_price}"));
        }
        let seq_neg = client.next_seq();
        send_buy_one(&mut client, pl.list_id, item_self_id, 1)?;
        client
            .wait_packet(seq_neg, timeout, |p| matches!(p.opcode, Some(0x25 | 0x4a | 0x64)))
            .map_err(|e| format!("7082 0-adena buy did not emit refusal: {e}"))?;
        let (_, adena_after_neg, qty_after_neg) = db_char_adena_and_item(db_path, ch, item_self_id)?;
        if adena_after_neg != adena_zero || qty_after_neg != qty_zero {
            return Err(format!(
                "insufficient-adena buy mutated DB: adena {adena_zero}->{adena_after_neg}, qty {qty_zero}->{qty_after_neg}"
            ));
        }

        // Grant Adena via admin bypass (zero SQL seeding), then buy live and verify exact delta + DB.
        let grant = (unit_price.saturating_mul(4)).max(50_000);
        let seq_g = client.next_seq();
        client.bypass(&format!("admin-give-adena {ch} {grant}"))?;
        let _ = client.wait_packet(seq_g, timeout, |p| p.opcode == Some(0x1b))?;
        let (_, adena_before, qty_before) = db_char_adena_and_item(db_path, ch, item_self_id)?;
        let seq_buy = client.next_seq();
        send_buy_one(&mut client, pl.list_id, item_self_id, 1)?;
        let inv_pkt = client
            .wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("7082 buy no 0x1b: {e}"))?;
        let inv = decode_items_list(&inv_pkt.body).map_err(|e| format!("decode 0x1b: {e}"))?;
        if !inv.items.iter().any(|it| it.item_id == item_self_id && it.amount >= 1) {
            return Err(format!("7082 buy missing item {item_self_id} in ItemsList"));
        }
        let (_, adena_after_buy, qty_after_buy) = db_char_adena_and_item(db_path, ch, item_self_id)?;
        if adena_before - adena_after_buy != unit_price {
            return Err(format!(
                "7082 buy adena delta mismatch: {adena_before} - {adena_after_buy} != {unit_price}"
            ));
        }
        if qty_after_buy != qty_before + 1 {
            return Err(format!("7082 buy DB qty mismatch: {qty_before} -> {qty_after_buy}"));
        }

        // Live Sell (0x1e) back to 7082: verify canonical C4 sell price (floor(base_price / 2)) independently from data/Items.
        let base_price = lookup_item_base_price(data_dir, item_self_id)?;
        let expected_sell_price = base_price / 2;
        let seq_sl = client.next_seq();
        client.bypass("sell-shop")?;
        let sl_pkt = client
            .wait_packet(seq_sl, timeout, |p| p.opcode == Some(0x10))
            .map_err(|e| format!("7082 sell-shop no 0x10: {e}"))?;
        let sell_rows = decode_sell_list_entries(&sl_pkt.body)?;
        let &(obj_id, s_self_id, _, sell_price) = sell_rows
            .iter()
            .find(|r| r.1 == item_self_id && r.2 >= 1)
            .ok_or_else(|| format!("7082 SellList missing bought item {item_self_id}"))?;
        if i64::from(sell_price) != expected_sell_price {
            return Err(format!(
                "7082 sell price diverged from C4 base/2: got {sell_price}, expected {expected_sell_price} (base={base_price})"
            ));
        }
        let seq_sell = client.next_seq();
        send_sell_one(&mut client, 0, obj_id, s_self_id, 1)?;
        let sell_inv_pkt = client
            .wait_packet(seq_sell, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("7082 sell no 0x1b: {e}"))?;
        let sell_inv = decode_items_list(&sell_inv_pkt.body).map_err(|e| format!("7082 sell decode 0x1b: {e}"))?;
        let wire_qty_after_sell: i64 = sell_inv
            .items
            .iter()
            .filter(|it| it.item_id == item_self_id)
            .map(|it| i64::from(it.amount))
            .sum();
        if wire_qty_after_sell != qty_before {
            return Err(format!("7082 sell ItemsList qty mismatch: {wire_qty_after_sell} != {qty_before}"));
        }
        let (_, adena_after_sell, qty_after_sell) = db_char_adena_and_item(db_path, ch, item_self_id)?;
        if adena_after_sell - adena_after_buy != expected_sell_price {
            return Err(format!(
                "7082 sell adena delta mismatch: {adena_after_buy} -> {adena_after_sell} expected +{expected_sell_price}"
            ));
        }
        if qty_after_sell != qty_before {
            return Err(format!("7082 sell DB qty mismatch: {qty_after_sell} != {qty_before}"));
        }

        // Also buy 1 item at starter-town merchant 7001 (Lector) for cross-town coverage.
        let (_, ti_html) = talk_known_world_npc(&mut client, 7001, -86_385, 243_267, -3_717, timeout)?;
        let (ti_buy, _) = find_trade_bypass(&ti_html)
            .ok_or_else(|| "talking island merchant 7001 missing buy-shop".to_string())?;
        let seq_ti_pl = client.next_seq();
        client.bypass(&ti_buy)?;
        let ti_pl_pkt = client
            .wait_packet(seq_ti_pl, timeout, |p| p.opcode == Some(0x11))
            .map_err(|e| format!("7001 no 0x11: {e}"))?;
        let _ = client.wait_packet(ti_pl_pkt.seq.saturating_add(1), Duration::from_millis(500), |p| {
            p.opcode == Some(0x25)
        });
        let ti_pl = decode_purchase_list(&ti_pl_pkt.body).map_err(|e| format!("7001 decode 0x11: {e}"))?;
        let &(ti_item, ti_price) = ti_pl
            .entries
            .iter()
            .filter(|&&(_, p)| p > 0)
            .min_by_key(|&&(_, p)| p)
            .ok_or_else(|| "7001 purchase list empty".to_string())?;
        let (_, ti_ad_b, ti_q_b) = db_char_adena_and_item(db_path, ch, ti_item)?;
        let seq_ti_buy = client.next_seq();
        send_buy_one(&mut client, ti_pl.list_id, ti_item, 1)?;
        let ti_inv_pkt = client
            .wait_packet(seq_ti_buy, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("7001 buy no 0x1b: {e}"))?;
        let ti_inv = decode_items_list(&ti_inv_pkt.body).map_err(|e| format!("7001 decode 0x1b: {e}"))?;
        if !ti_inv.items.iter().any(|it| it.item_id == ti_item && it.amount >= 1) {
            return Err(format!("7001 buy missing item {ti_item} in ItemsList"));
        }
        let (_, ti_ad_a, ti_q_a) = db_char_adena_and_item(db_path, ch, ti_item)?;
        if ti_ad_b - ti_ad_a != ti_price || ti_q_a != ti_q_b + 1 {
            return Err(format!(
                "7001 buy DB mismatch: adena {ti_ad_b}->{ti_ad_a} (price {ti_price}), qty {ti_q_b}->{ti_q_a}"
            ));
        }
        Ok(())
    })()
    .err();

    // 2. Combined Service+Quest Double-Lock: execute real Buy (0x1f) on BOTH 7001 & 7003 plus real Q258 quest accept in DB at 7001.
    let combined_err = (|| -> Result<(), String> {
        let seq_lv3 = client.next_seq();
        client.bypass("admin-set-level 3")?;
        let _ = client.wait_packet(seq_lv3, timeout, |p| p.opcode == Some(0x04))?;
        for &(sid, x, y, z) in &[(7001, -86_385, 243_267, -3_717), (7003, -83_789, 240_799, -3_717)] {
            let (obj_id, html) = talk_known_world_npc(&mut client, sid, x, y, z, timeout)?;
            let (svc_cmd, _) = find_trade_bypass(&html)
                .ok_or_else(|| format!("combined {sid} missing service bypass"))?;
            let seq_s = client.next_seq();
            client.bypass(&svc_cmd)?;
            let s_pkt = client
                .wait_packet(seq_s, timeout, |p| p.opcode == Some(0x11))
                .map_err(|e| format!("combined {sid} service 0x11 failed: {e}"))?;
            let _ = client.wait_packet(s_pkt.seq.saturating_add(1), Duration::from_millis(500), |p| {
                p.opcode == Some(0x25)
            });
            let pl = decode_purchase_list(&s_pkt.body).map_err(|e| format!("combined {sid} decode 0x11: {e}"))?;
            let &(c_item, c_price) = pl
                .entries
                .iter()
                .filter(|&&(_, p)| p > 0)
                .min_by_key(|&&(_, p)| p)
                .ok_or_else(|| format!("combined {sid} returned empty buy list"))?;
            let (_, ad_b, _) = db_char_adena_and_item(db_path, ch, c_item)?;
            if ad_b < c_price {
                let seq_gr = client.next_seq();
                client.bypass(&format!("admin-give-adena {ch} {}", c_price.saturating_mul(2).max(10_000)))?;
                let _ = client.wait_packet(seq_gr, timeout, |p| p.opcode == Some(0x1b))?;
            }
            let (_, ad_b, q_b) = db_char_adena_and_item(db_path, ch, c_item)?;
            let seq_cb = client.next_seq();
            send_buy_one(&mut client, pl.list_id, c_item, 1)?;
            let cb_pkt = client
                .wait_packet(seq_cb, timeout, |p| p.opcode == Some(0x1b))
                .map_err(|e| format!("combined {sid} buy no 0x1b: {e}"))?;
            let cb_inv = decode_items_list(&cb_pkt.body).map_err(|e| format!("combined {sid} decode 0x1b: {e}"))?;
            if !cb_inv.items.iter().any(|it| it.item_id == c_item && it.amount >= 1) {
                return Err(format!("combined {sid} buy missing item {c_item} in ItemsList"));
            }
            let (_, ad_a, q_a) = db_char_adena_and_item(db_path, ch, c_item)?;
            if ad_b - ad_a != c_price || q_a != q_b + 1 {
                return Err(format!(
                    "combined {sid} buy DB mismatch: adena {ad_b}->{ad_a} (price {c_price}), qty {q_b}->{q_a}"
                ));
            }
            let q_cmd = find_quest_link_bypass(&html, sid)
                .ok_or_else(|| format!("combined {sid} missing quest link"))?;
            click_quest_link(&mut client, obj_id, &q_cmd, timeout)?;
            if sid == 7001 {
                let seq_qs = client.next_seq();
                client.bypass("quest 258 start")?;
                let qs_pkt = client
                    .wait_packet(seq_qs, timeout, |p| p.opcode == Some(0x0f))
                    .map_err(|e| format!("7001 Q258 start no 0x0f: {e}"))?;
                let _ = client.wait_packet(qs_pkt.seq.saturating_add(1), Duration::from_millis(500), |p| {
                    p.opcode == Some(0x25)
                });
                let conn = open_db_readonly(db_path)?;
                let q_state: String = conn
                    .query_row(
                        "SELECT cq.state FROM character_quests cq JOIN characters c ON c.id = cq.characterId WHERE c.name = ?1 AND cq.questId = 258",
                        [ch],
                        |r| r.get(0),
                    )
                    .map_err(|e| format!("7001 Q258 not persisted in character_quests: {e}"))?;
                if q_state != "started" {
                    return Err(format!("7001 Q258 unexpected state: {q_state}"));
                }
            }
        }
        Ok(())
    })()
    .err();

    // 3. Service Categories Double-Lock: Warehouse deposit+withdraw+neg, Blacksmith 7300 dual-sword 0xa7,
    //    Grand Master 7109 menu+neg, Doorman 12323 non-owner refusal, Gatekeeper 7080 Lv45 paid TP + DB coords.
    let service_err = (|| -> Result<(), String> {
        // Warehouse 7086 (Taurin, Giran): decode 0x41/0x42, deposit/withdraw Adena=100 + fee=30 + negative over-withdraw.
        let (_, wh_html) = talk_known_world_npc(&mut client, 7086, 80_752, 146_400, -3_533, timeout)?;
        if !wh_html.to_ascii_lowercase().contains("warehouse deposit") {
            return Err("7086 missing warehouse deposit link".to_string());
        }
        let (_, ad_pre_wh, _) = db_char_adena_and_item(db_path, ch, 57)?;
        let wh_pre = db_account_wh_qty(db_path, acc, 57)?;
        let seq_dep_open = client.next_seq();
        client.bypass("warehouse deposit")?;
        let dep_list = client
            .wait_packet(seq_dep_open, timeout, |p| p.opcode == Some(0x41))
            .map_err(|e| format!("7086 deposit open 0x41 failed: {e}"))?;
        let _ = client.wait_packet(dep_list.seq.saturating_add(1), Duration::from_millis(500), |p| {
            p.opcode == Some(0x25)
        });
        let (wh_t_dep, _, wh_cnt_dep) = decode_wh_header_any(&dep_list.body)?;
        if wh_t_dep != 1 || wh_cnt_dep < 1 {
            return Err(format!("7086 unexpected 0x41 header: type={wh_t_dep} count={wh_cnt_dep}"));
        }
        let conn = open_db_readonly(db_path)?;
        let adena_obj_id: i32 = conn
            .query_row(
                "SELECT i.id FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = 57 AND i.amount > 0 LIMIT 1",
                [ch],
                |r| r.get(0),
            )
            .map_err(|e| format!("lookup adena obj_id: {e}"))?;
        drop(conn);
        let seq_dep = client.next_seq();
        send_wh_transfer(&mut client, 0x31, adena_obj_id, 100)?;
        let _ = client
            .wait_packet(seq_dep, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("7086 deposit 0x31 no 0x1b: {e}"))?;
        let wh_mid = db_account_wh_qty(db_path, acc, 57)?;
        let (_, ad_mid_wh, _) = db_char_adena_and_item(db_path, ch, 57)?;
        const WH_DEPOSIT_FEE: i64 = 30;
        if wh_mid != wh_pre + 100 || ad_mid_wh != ad_pre_wh - 100 - WH_DEPOSIT_FEE {
            return Err(format!(
                "7086 deposit DB mismatch: wh {wh_pre}->{wh_mid}, bag adena {ad_pre_wh}->{ad_mid_wh} (expected fee={WH_DEPOSIT_FEE})"
            ));
        }

        let seq_wd_open = client.next_seq();
        client.bypass("warehouse withdraw")?;
        let wd_list = client
            .wait_packet(seq_wd_open, timeout, |p| p.opcode == Some(0x42))
            .map_err(|e| format!("7086 withdraw open 0x42 failed: {e}"))?;
        let _ = client.wait_packet(wd_list.seq.saturating_add(1), Duration::from_millis(500), |p| {
            p.opcode == Some(0x25)
        });
        let (wh_t_wd, _, wh_cnt_wd) = decode_wh_header_any(&wd_list.body)?;
        if wh_t_wd != 1 || wh_cnt_wd < 1 {
            return Err(format!("7086 unexpected 0x42 header: type={wh_t_wd} count={wh_cnt_wd}"));
        }
        let conn = open_db_readonly(db_path)?;
        let wh_obj_id: i32 = conn
            .query_row(
                "SELECT id FROM account_warehouse_items WHERE accountName = ?1 COLLATE NOCASE AND selfId = 57 AND amount > 0 LIMIT 1",
                [acc],
                |r| r.get(0),
            )
            .map_err(|e| format!("lookup wh adena obj_id: {e}"))?;
        drop(conn);
        // Negative control: over-withdraw 999_999 must be refused with DB unchanged.
        let seq_wd_neg = client.next_seq();
        send_wh_transfer(&mut client, 0x32, wh_obj_id, 999_999)?;
        client
            .wait_packet(seq_wd_neg, timeout, |p| matches!(p.opcode, Some(0x25 | 0x64)))
            .map_err(|e| format!("7086 over-withdraw not refused: {e}"))?;
        if db_account_wh_qty(db_path, acc, 57)? != wh_mid {
            return Err("7086 over-withdraw mutated account_warehouse_items".to_string());
        }
        let seq_wd = client.next_seq();
        send_wh_transfer(&mut client, 0x32, wh_obj_id, 100)?;
        let _ = client
            .wait_packet(seq_wd, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("7086 withdraw 0x32 no 0x1b: {e}"))?;
        let wh_post = db_account_wh_qty(db_path, acc, 57)?;
        let (_, ad_post_wh, _) = db_char_adena_and_item(db_path, ch, 57)?;
        if wh_post != wh_pre || ad_post_wh != ad_pre_wh - WH_DEPOSIT_FEE {
            return Err(format!(
                "7086 withdraw DB mismatch: wh {wh_post}!={wh_pre}, bag adena {ad_post_wh}!={}",
                ad_pre_wh - WH_DEPOSIT_FEE
            ));
        }

        // Blacksmith 7300 (Pushkin, Giran): negative 0xa7 refusal, then buy 2x Saber (123) at 7084 and forge Saber*Saber (2516).
        let (_, _) = talk_known_world_npc(&mut client, 7300, 77_458, 148_169, -3_595, timeout)?;
        let seq_ms_neg = client.next_seq();
        client.bypass("multisell 7300")?;
        let ms_neg_pkt = client
            .wait_packet(seq_ms_neg, timeout, |p| p.opcode == Some(0xd0))
            .map_err(|e| format!("7300 multisell no 0xd0: {e}"))?;
        // Drain trailing ActionFailed (0x25) emitted after MultiSellList (0xd0)
        // so the invalid-0xa7 negative control below cannot match a stale 0x25.
        let _ = client.wait_packet(
            ms_neg_pkt.seq.saturating_add(1),
            Duration::from_millis(400),
            |p| p.opcode == Some(0x25),
        );
        let ms_neg = decode_multi_sell_list(&ms_neg_pkt.body).map_err(|e| format!("7300 decode 0xd0: {e:?}"))?;
        if ms_neg.entries.is_empty() {
            return Err("7300 multisell returned 0 entries".to_string());
        }
        let seq_ms_fail = client.next_seq();
        send_multisell_choose(&mut client, 7300, 100_000, 1)?;
        client
            .wait_packet(seq_ms_fail, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("7300 missing-ingredient 0xa7 not refused with 0x25: {e}"))?;
        let (_, _, dual_pre) = db_char_adena_and_item(db_path, ch, 2516)?;
        if dual_pre != 0 {
            return Err(format!("7300 missing-ingredient 0xa7 created 2516: {dual_pre}"));
        }

        // Buy 2x Saber (123) live from Weapon Trader Graham (7084), zero SQL seeding.
        let seq_gr_saber = client.next_seq();
        client.bypass(&format!("admin-give-adena {ch} 2000000"))?;
        let _ = client.wait_packet(seq_gr_saber, timeout, |p| p.opcode == Some(0x1b))?;
        let (_, w_html) = talk_known_world_npc(&mut client, 7084, 79_747, 146_492, -3_518, timeout)?;
        let (w_buy_cmd, _) = find_trade_bypass(&w_html)
            .ok_or_else(|| "7084 missing buy-shop bypass".to_string())?;
        let seq_wpl = client.next_seq();
        client.bypass(&w_buy_cmd)?;
        let wpl_pkt = client
            .wait_packet(seq_wpl, timeout, |p| p.opcode == Some(0x11))
            .map_err(|e| format!("7084 no 0x11: {e}"))?;
        let _ = client.wait_packet(wpl_pkt.seq.saturating_add(1), Duration::from_millis(400), |p| {
            p.opcode == Some(0x25)
        });
        let wpl = decode_purchase_list(&wpl_pkt.body).map_err(|e| format!("7084 decode 0x11: {e}"))?;
        if !wpl.entries.iter().any(|&(id, _)| id == 123) {
            return Err("7084 purchase list missing Saber (123)".to_string());
        }
        let (_, _, saber_pre) = db_char_adena_and_item(db_path, ch, 123)?;
        for _ in 0..2 {
            let seq_sb = client.next_seq();
            send_buy_one(&mut client, wpl.list_id, 123, 1)?;
            let _ = client.wait_packet(seq_sb, timeout, |p| p.opcode == Some(0x1b))
                .map_err(|e| format!("7084 Saber buy no 0x1b: {e}"))?;
        }
        let (_, _, saber_mid) = db_char_adena_and_item(db_path, ch, 123)?;
        if saber_mid != saber_pre + 2 {
            return Err(format!("7084 Saber DB qty mismatch: {saber_pre} -> {saber_mid}"));
        }
        let (_, _, dcry_pre) = db_char_adena_and_item(db_path, ch, 1458)?;
        let seq_adm_dcry = client.next_seq();
        client.say(".admin", 0, None)?;
        let adm_dcry_html = client
            .wait_packet(seq_adm_dcry, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| format!("7300 reopen .admin before D-crystals no 0x0f: {e}"))?;
        client
            .wait_packet(
                adm_dcry_html.seq.saturating_add(1),
                timeout,
                |p| p.opcode == Some(0x25),
            )
            .map_err(|e| format!("7300 reopen .admin trailing 0x25: {e}"))?;
        let seq_dcry = client.next_seq();
        client.bypass(&format!("admin-give-item {ch} 1458 145"))?;
        let _ = client.wait_packet(seq_dcry, timeout, |p| p.opcode == Some(0x1b))?;

        let (_, _) = talk_known_world_npc(&mut client, 7300, 77_458, 148_169, -3_595, timeout)?;
        let seq_ms = client.next_seq();
        client.bypass("multisell 7300")?;
        let _ = client.wait_packet(seq_ms, timeout, |p| p.opcode == Some(0xd0))
            .map_err(|e| format!("7300 reopen multisell no 0xd0: {e}"))?;
        let seq_choose = client.next_seq();
        send_multisell_choose(&mut client, 7300, 100_000, 1)?;
        let ch_inv_pkt = client
            .wait_packet(seq_choose, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("7300 dual-sword 0xa7 no 0x1b: {e}"))?;
        let ch_inv = decode_items_list(&ch_inv_pkt.body).map_err(|e| format!("7300 decode 0x1b: {e}"))?;
        if !ch_inv.items.iter().any(|it| it.item_id == 2516 && it.amount >= 1) {
            return Err("7300 dual-sword 0xa7 missing Saber*Saber (2516) in ItemsList".to_string());
        }
        let (_, _, dual_post) = db_char_adena_and_item(db_path, ch, 2516)?;
        let (_, _, saber_post) = db_char_adena_and_item(db_path, ch, 123)?;
        let (_, _, dcry_post) = db_char_adena_and_item(db_path, ch, 1458)?;
        if dual_post != dual_pre + 1 || saber_post != saber_pre || dcry_post != dcry_pre {
            return Err(format!(
                "7300 0xa7 DB mismatch: 2516 {dual_pre}->{dual_post}, 123 {saber_pre}->{saber_post}, 1458 {dcry_pre}->{dcry_post}"
            ));
        }

        // Grand Master 7109 (Hannavalt, Giran): view-only menu + refuse direct questless transfer (autoClassMaster=false).
        let (gm_obj, _) = talk_known_world_npc(&mut client, 7109, 85_655, 146_471, -3_399, timeout)?;
        let seq_gm = client.next_seq();
        client.bypass("change-class menu")?;
        let gm_pkt = client
            .wait_packet(seq_gm, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| format!("7109 change-class menu no 0x0f: {e}"))?;
        let gm_html = decode_npc_html_message(&gm_pkt.body).map_err(|e| format!("7109 decode: {e:?}"))?;
        if gm_html.npc_object_id != gm_obj || !gm_html.html.to_ascii_lowercase().contains("change-class") {
            return Err("7109 change-class menu missing class transfer links".to_string());
        }
        // Raise to Lv 20 so the FIRST_PROFESSION_MIN_LEVEL gate does not shadow the
        // quest / autoClassMaster=false refusal at Hannavalt (7109).
        let seq_lv20 = client.next_seq();
        client.bypass("admin-set-level 20")?;
        let _ = client
            .wait_packet(seq_lv20, timeout, |p| p.opcode == Some(0x04))
            .map_err(|e| format!("7109 set level 20 no 0x04: {e}"))?;
        let seq_gm_neg = client.next_seq();
        client.bypass("change-class 1")?;
        let gm_ref_pkt = client
            .wait_packet(seq_gm_neg, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| format!("7109 questless change-class 1 no 0x0f refusal: {e}"))?;
        let gm_ref_html = decode_npc_html_message(&gm_ref_pkt.body)
            .map_err(|e| format!("7109 refusal decode: {e:?}"))?;
        let gm_rl = gm_ref_html.html.to_ascii_lowercase();
        if gm_ref_html.npc_object_id != gm_obj
            || gm_rl.contains("at least level")
            || (!gm_rl.contains("profession quest") && !gm_rl.contains("autoclassmaster"))
        {
            return Err(format!(
                "7109 questless change-class 1 returned wrong refusal: obj={} html={}",
                gm_ref_html.npc_object_id,
                gm_ref_html.html.chars().take(160).collect::<String>()
            ));
        }
        let conn = open_db_readonly(db_path)?;
        let gm_cls: i32 = conn
            .query_row("SELECT classId FROM characters WHERE name = ?1", [ch], |r| r.get(0))
            .map_err(|e| format!("7109 db classId: {e}"))?;
        drop(conn);
        if gm_cls != 0 {
            return Err(format!("7109 mutated classId to {gm_cls} with autoClassMaster=false"));
        }

        // Doorman 12323 (Aden Inner Doorman): click door control -> verify explicit non-owner clan refusal.
        let (dm_obj, dm_html) = talk_known_world_npc(&mut client, 12323, 149_208, 4_339, -440, timeout)?;
        if !dm_html.to_ascii_lowercase().contains("castle-chamberlain door") {
            return Err("12323 doorman missing castle door controls".to_string());
        }
        let seq_dm = client.next_seq();
        client.bypass("castle-chamberlain door open all")?;
        let dm_rep = client
            .wait_packet(seq_dm, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| format!("12323 door click no 0x0f non-owner refusal: {e}"))?;
        let dm_txt = decode_npc_html_message(&dm_rep.body)
            .map_err(|e| format!("12323 decode refusal: {e:?}"))?;
        let dl = dm_txt.html.to_ascii_lowercase();
        if dm_txt.npc_object_id != dm_obj
            || dl.contains("opened")
            || dl.contains("doors are now open")
            || !dl.contains("only the castle owner clan")
        {
            return Err(format!(
                "12323 unexpected non-owner reply: obj={} (expected {dm_obj}) html={}",
                dm_txt.npc_object_id, dm_txt.html
            ));
        }

        // Gatekeeper 7080 (Clarissa, Giran): raise to Lv 45 (> Lv 40 newbie free-TP cap) and verify paid teleport fee + coords.
        let seq_lv45 = client.next_seq();
        client.bypass("admin-set-level 45")?;
        let _ = client.wait_packet(seq_lv45, timeout, |p| p.opcode == Some(0x04))?;
        let (_, ad_pre_tp, _) = db_char_adena_and_item(db_path, ch, 57)?;
        let actor_id = client.actor_id();
        let (_, _) = talk_known_world_npc(&mut client, 7080, 83_396, 147_904, -3_404, timeout)?;
        let seq_gk = client.next_seq();
        client.bypass("gatekeeper-teleport 25")?;
        let tp_pkt = client
            .wait_packet(seq_gk, timeout, |p| is_self_teleport_pkt(p, actor_id))
            .map_err(|e| format!("7080 teleport to Dion no 0x28: {e}"))?;
        let tp = decode_teleport_to_location(&tp_pkt.body).map_err(|e| format!("decode 0x28: {e:?}"))?;
        complete_teleport_barrier(&mut client, tp_pkt.seq, timeout)?;
        if dist_2d(tp.x, tp.y, 15_670, 142_983) > 500.0 {
            return Err(format!("7080 teleport coord mismatch: got ({},{},{})", tp.x, tp.y, tp.z));
        }
        let (_, ad_post_tp, _) = db_char_adena_and_item(db_path, ch, 57)?;
        if ad_pre_tp <= ad_post_tp {
            return Err(format!(
                "7080 Lv45 paid teleport did not deduct Adena: {ad_pre_tp} -> {ad_post_tp}"
            ));
        }

        Ok(())
    })()
    .err();

    let _ = client.logout_and_close_ack(timeout);
    let service_err = service_err.or_else(|| {
        let conn = match open_db_readonly(db_path) {
            Ok(c) => c,
            Err(e) => return Some(format!("7080 post-logout DB open failed: {e}")),
        };
        let (lx, ly): (i32, i32) = match conn.query_row(
            "SELECT locX, locY FROM characters WHERE name = ?1",
            [ch],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ) {
            Ok(p) => p,
            Err(e) => return Some(format!("7080 post-logout DB loc lookup failed: {e}")),
        };
        if dist_2d(lx, ly, 15_670, 142_983) > 600.0 {
            return Some(format!("7080 post-logout DB loc ({lx},{ly}) not persisted near Dion"));
        }
        None
    });
    DoubleLockSummary {
        merchant_err,
        combined_err,
        service_err,
    }
}

/// Runs the 4-worker live TCP sweep across all spawned peaceful merchant, service, combined, and
/// active-quest NPCs on the already-running isolated `town_npcs` server, plus Double-Lock E2E
/// transactions (Buy/Sell, Warehouse deposit/withdraw, Multisell, Class dialog, Gatekeeper TP,
/// Doorman, and combined service+quest transitions) verified against read-only SQLite.
fn db_char_exp(db_path: &Path, char_name: &str) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(exp, 0) FROM characters WHERE name = ?1",
        [char_name],
        |r| r.get(0),
    )
    .map_err(|e| format!("db_char_exp({char_name}): {e}"))
}

fn db_quest_row(
    db_path: &Path,
    char_name: &str,
    quest_id: i32,
) -> Result<Option<(String, String)>, String> {
    let conn = open_db_readonly(db_path)?;
    match conn.query_row(
        "SELECT q.state, q.variables FROM character_quests q          JOIN characters c ON c.id = q.characterId          WHERE c.name = ?1 AND q.questId = ?2",
        rusqlite::params![char_name, quest_id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    ) {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("db_quest_row({char_name}, q{quest_id}): {e}")),
    }
}

fn quest_list_ids(client: &mut C4WireClient, timeout: Duration) -> Result<Vec<i32>, String> {
    let seq = client.next_seq();
    client.quest_list()?;
    let pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x80))
        .map_err(|e| format!("wait QuestList (0x80): {e}"))?;
    let entries = decode_quest_list(&pkt.body).map_err(|e| format!("decode 0x80: {e:?}"))?;
    Ok(entries.into_iter().map(|e| e.quest_id).collect())
}

fn quest_var_cond(vars_json: &str) -> i32 {
    serde_json::from_str::<Value>(vars_json)
        .ok()
        .and_then(|v| {
            let c = v.get("cond")?;
            c.as_i64()
                .or_else(|| c.as_str().and_then(|s| s.parse::<i64>().ok()))
        })
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(0)
}

fn talk_and_click_quest_npc(
    client: &mut C4WireClient,
    npc_id: i32,
    x: i32,
    y: i32,
    z: i32,
    timeout: Duration,
) -> Result<(i32, String), String> {
    let (obj_id, html) = talk_known_world_npc(client, npc_id, x, y, z, timeout)?;
    let sub_link = extract_all_bypasses(&html).into_iter().find(|cmd| {
        let lower = cmd.to_ascii_lowercase();
        lower == format!("html {npc_id}-quest") || lower.starts_with("gatekeeper-quest")
    });
    let final_html = if let Some(q_cmd) = sub_link {
        let seq_q = client.next_seq();
        client.bypass(&q_cmd)?;
        let pkt = client
            .wait_packet(seq_q, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| format!("npc {npc_id} quest link no 0x0f({q_cmd}): {e}"))?;
        let _ = client.wait_packet(pkt.seq.saturating_add(1), Duration::from_millis(400), |p| {
            p.opcode == Some(0x25)
        });
        let q_html = decode_npc_html_message(&pkt.body)
            .map_err(|e| format!("npc {npc_id} quest decode 0x0f: {e:?}"))?;
        if q_html.npc_object_id != obj_id {
            return Err(format!(
                "npc {npc_id} quest reply wrong obj_id: {} != {obj_id}",
                q_html.npc_object_id
            ));
        }
        q_html.html
    } else {
        let lower = html.to_ascii_lowercase();
        if !lower.contains("<html")
            || lower.contains("greetings, traveler")
            || lower.contains("what brings you here today")
        {
            let snip: String = html.chars().take(160).collect();
            return Err(format!("npc {npc_id} missing quest link in html={snip:?}"));
        }
        html
    };
    Ok((obj_id, final_html))
}

/// Sends a positive quest bypass and strictly drains the full `[NpcHtmlMessage 0x0f, ActionFailed 0x25]`
/// reply barrier (skipping any preceding `QuestList 0x80` emitted by `handle_bypass_quest`).
fn send_quest_bypass_expect_html(
    client: &mut C4WireClient,
    expected_obj_id: i32,
    cmd: &str,
    timeout: Duration,
) -> Result<String, String> {
    let seq = client.next_seq();
    client.bypass(cmd)?;
    let pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("bypass({cmd}) wait 0x0f: {e}"))?;
    let _ = client
        .wait_packet(pkt.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| format!("bypass({cmd}) wait trailing 0x25: {e}"))?;
    let h = decode_npc_html_message(&pkt.body)
        .map_err(|e| format!("bypass({cmd}) decode 0x0f: {e:?}"))?;
    if h.npc_object_id != expected_obj_id {
        return Err(format!(
            "bypass({cmd}) wrong obj_id: {} != {expected_obj_id}",
            h.npc_object_id
        ));
    }
    Ok(h.html)
}

/// Sends a negative-control quest bypass expected to be silently rejected (`html_opt == None`),
/// then synchronizes deterministically with an ordered `QuestList (0x63 -> 0x80)` round-trip barrier
/// instead of waiting out the full timeout or swallowing socket errors.
fn send_rejected_quest_bypass(
    client: &mut C4WireClient,
    cmd: &str,
    timeout: Duration,
) -> Result<Vec<i32>, String> {
    let seq = client.next_seq();
    client.bypass(cmd)?;
    let seq_ql = client.next_seq();
    client.quest_list()?;
    let ql_pkt = client
        .wait_packet(seq_ql, timeout, |p| p.opcode == Some(0x80))
        .map_err(|e| format!("rejected bypass({cmd}) sync QuestList (0x80): {e}"))?;
    if let Some(bad) = client
        .packets_from(seq)
        .take_while(|p| p.seq < ql_pkt.seq)
        .find(|p| p.opcode == Some(0x0f))
    {
        return Err(format!(
            "rejected bypass({cmd}) unexpectedly emitted NpcHtmlMessage (0x0f, len={})",
            bad.body.len()
        ));
    }
    let entries = decode_quest_list(&ql_pkt.body)
        .map_err(|e| format!("rejected bypass({cmd}) decode 0x80: {e:?}"))?;
    Ok(entries.into_iter().map(|e| e.quest_id).collect())
}

fn run_world_active_quest_e2e(
    db_path: &Path,
    game_port: u16,
    timeout: Duration,
) -> Result<String, String> {
    let acc = "headless_wqdl";
    let ch = "HeadlessWqDl1";
    let (mut client, _) = ensure_char(game_port, acc, ch, timeout)
        .and_then(|()| login_and_read(game_port, acc, true, 150, timeout))?;

    let res = (|| -> Result<String, String> {
        let seq_adm = client.next_seq();
        client.say(".admin", 0, None)?;
        let adm_pkt = client.wait_packet(seq_adm, timeout, |p| p.opcode == Some(0x0f))?;
        let _ = client.wait_packet(adm_pkt.seq.saturating_add(1), timeout, |p| {
            p.opcode == Some(0x25)
        });

        let set_level = |c: &mut C4WireClient, lvl: i32| -> Result<(), String> {
            let seq = c.next_seq();
            c.bypass(&format!("admin-set-level {lvl}"))?;
            let _ = c.wait_packet(seq, timeout, |p| p.opcode == Some(0x04))?;
            let _ = c.wait_packet(seq, Duration::from_millis(300), |p| p.opcode == Some(0x25));
            Ok(())
        };

        // --- Q153 (Deliver Goods — scripted multi-NPC quest, 100% deterministic) ---
        // Negative control 1: Lv1 refused at Arnold (7041).
        let (arnold_lv1_obj, lv1_html) =
            talk_and_click_quest_npc(&mut client, 7041, -82_319, 244_709, -3_727, timeout)?;
        if lv1_html.contains("bypass -h quest 153 start") {
            return Err("q153_lv1_offered_start_link".to_string());
        }
        let lv1_ids = send_rejected_quest_bypass(&mut client, "quest 153 start", timeout)?;
        let _ = arnold_lv1_obj;
        if lv1_ids.contains(&153) || db_quest_row(db_path, ch, 153)?.is_some() {
            return Err("q153_lv1_accepted_illegally".to_string());
        }

        // Accept Q153 at Lv2.
        set_level(&mut client, 2)?;
        let (arnold_obj, offer_html) =
            talk_and_click_quest_npc(&mut client, 7041, -82_319, 244_709, -3_727, timeout)?;
        if !offer_html.contains("quest 153 start") {
            return Err(format!("q153_lv2_missing_start_link: {offer_html:.160}"));
        }
        let _ = send_quest_bypass_expect_html(&mut client, arnold_obj, "quest 153 start", timeout)?;
        if !quest_list_ids(&mut client, timeout)?.contains(&153) {
            return Err("q153_not_in_quest_list_after_start".to_string());
        }
        let (st0, vars0) = db_quest_row(db_path, ch, 153)?
            .ok_or_else(|| "q153_missing_db_row_after_start".to_string())?;
        if !st0.eq_ignore_ascii_case("started") || quest_var_cond(&vars0) != 1 {
            return Err(format!("q153_bad_start_db_state: state={st0} vars={vars0}"));
        }
        for parcel in [1012, 1013, 1014, 1015] {
            let (_, _, q) = db_char_adena_and_item(db_path, ch, parcel)?;
            if q != 1 {
                return Err(format!("q153_missing_start_parcel_{parcel}: qty={q}"));
            }
        }

        // Negative control 2: premature turn-in at Arnold (7041) before deliveries.
        let exp_pre = db_char_exp(db_path, ch)?;
        let _ = talk_and_click_quest_npc(&mut client, 7041, -82_319, 244_709, -3_727, timeout)?;
        let (st_prem, vars_prem) = db_quest_row(db_path, ch, 153)?
            .ok_or_else(|| "q153_row_lost_on_premature_talk".to_string())?;
        let (_, _, rings_prem) = db_char_adena_and_item(db_path, ch, 875)?;
        if !st_prem.eq_ignore_ascii_case("started")
            || quest_var_cond(&vars_prem) != 1
            || rings_prem != 0
            || db_char_exp(db_path, ch)? != exp_pre
        {
            return Err("q153_premature_turnin_mutated_state".to_string());
        }

        // Complete all 3 deliveries: Jackson (7002), Silvia (7003), Rant (7054).
        let (_, _, ss_pre) = db_char_adena_and_item(db_path, ch, 1835)?;
        let _ = talk_and_click_quest_npc(&mut client, 7002, -86_733, 242_918, -3_717, timeout)?;
        let _ = talk_and_click_quest_npc(&mut client, 7003, -83_789, 240_799, -3_717, timeout)?;
        let _ = talk_and_click_quest_npc(&mut client, 7054, -81_895, 243_917, -3_721, timeout)?;
        for receipt in [1016, 1017, 1018] {
            let (_, _, q) = db_char_adena_and_item(db_path, ch, receipt)?;
            if q != 1 {
                return Err(format!("q153_missing_receipt_{receipt}: qty={q}"));
            }
        }
        let (_, _, ss_post) = db_char_adena_and_item(db_path, ch, 1835)?;
        if ss_post - ss_pre != 3 {
            return Err(format!("q153_silvia_soulshot_delta: {ss_pre} -> {ss_post}"));
        }
        let (_, vars_d) = db_quest_row(db_path, ch, 153)?
            .ok_or_else(|| "q153_missing_db_row_after_deliveries".to_string())?;
        if quest_var_cond(&vars_d) != 2 {
            return Err(format!("q153_cond_not_2_after_deliveries: vars={vars_d}"));
        }

        // Final turn-in at Arnold (7041): consume parcels/receipts, grant 2x 875 + 600 EXP, COMPLETED.
        let (_, _, rings_pre) = db_char_adena_and_item(db_path, ch, 875)?;
        let _ = talk_and_click_quest_npc(&mut client, 7041, -82_319, 244_709, -3_727, timeout)?;
        let (st_done, _) = db_quest_row(db_path, ch, 153)?
            .ok_or_else(|| "q153_missing_db_row_after_turnin".to_string())?;
        if !st_done.eq_ignore_ascii_case("completed") {
            return Err(format!("q153_not_completed_after_turnin: state={st_done}"));
        }
        if quest_list_ids(&mut client, timeout)?.contains(&153) {
            return Err("q153_still_in_quest_list_after_completion".to_string());
        }
        for spent in [1012, 1013, 1014, 1015, 1016, 1017, 1018] {
            let (_, _, q) = db_char_adena_and_item(db_path, ch, spent)?;
            if q != 0 {
                return Err(format!("q153_item_not_consumed_{spent}: qty={q}"));
            }
        }
        let (_, _, rings_post) = db_char_adena_and_item(db_path, ch, 875)?;
        let exp_post = db_char_exp(db_path, ch)?;
        if rings_post - rings_pre != 2 || exp_post - exp_pre != 600 {
            return Err(format!(
                "q153_reward_mismatch: rings={rings_pre}->{rings_post} exp={exp_pre}->{exp_post}"
            ));
        }

        // Negative control 3: already-completed refusal.
        let (arnold_re_obj, re_html) =
            talk_and_click_quest_npc(&mut client, 7041, -82_319, 244_709, -3_727, timeout)?;
        if re_html.contains("quest 153 start") {
            return Err("q153_completed_offered_restart".to_string());
        }
        let _ = send_rejected_quest_bypass(&mut client, "quest 153 start", timeout)?;
        let _ = arnold_re_obj;
        let (_, _, rings_re) = db_char_adena_and_item(db_path, ch, 875)?;
        if rings_re != rings_post || db_char_exp(db_path, ch)? != exp_post {
            return Err("q153_completed_replay_mutated_rewards".to_string());
        }

        // --- Q1011 (active recipe contract on newly included NPC 8263 Trader Liesel) ---
        let (liesel_lv2_obj, l_lv2_html) =
            talk_and_click_quest_npc(&mut client, 8263, 149_240, -57_400, -2_968, timeout)?;
        if l_lv2_html.contains("quest 1011 start") || l_lv2_html.contains("quest 1011 show_quest") {
            return Err("q1011_lv2_offered_start_link".to_string());
        }
        let l_lv2_ids = send_rejected_quest_bypass(&mut client, "quest 1011 start", timeout)?;
        let _ = liesel_lv2_obj;
        if l_lv2_ids.contains(&1011) || db_quest_row(db_path, ch, 1011)?.is_some() {
            return Err("q1011_lv2_accepted_illegally".to_string());
        }

        set_level(&mut client, 74)?;
        let (liesel_obj, l_picker_or_offer) =
            talk_and_click_quest_npc(&mut client, 8263, 149_240, -57_400, -2_968, timeout)?;
        let l_offer = if l_picker_or_offer.contains("quest 1011 show_quest") {
            send_quest_bypass_expect_html(&mut client, liesel_obj, "quest 1011 show_quest", timeout)?
        } else {
            l_picker_or_offer
        };
        if !l_offer.contains("quest 1011 start") {
            return Err(format!("q1011_lv74_missing_start_link: {l_offer:.160}"));
        }
        let _ = send_quest_bypass_expect_html(&mut client, liesel_obj, "quest 1011 start", timeout)?;
        if !quest_list_ids(&mut client, timeout)?.contains(&1011) {
            return Err("q1011_not_in_quest_list_after_start".to_string());
        }
        let (l_st, _) = db_quest_row(db_path, ch, 1011)?
            .ok_or_else(|| "q1011_missing_db_row_after_start".to_string())?;
        if !l_st.eq_ignore_ascii_case("started") {
            return Err(format!("q1011_bad_start_state: {l_st}"));
        }
        // Negative control: premature claim without kills must keep contract started.
        let l_prem_ids = send_rejected_quest_bypass(&mut client, "quest 1011 claim", timeout)?;
        let (l_st2, _) = db_quest_row(db_path, ch, 1011)?
            .ok_or_else(|| "q1011_missing_row_after_premature_claim".to_string())?;
        if !l_prem_ids.contains(&1011) || !l_st2.eq_ignore_ascii_case("started") {
            return Err(format!("q1011_premature_claim_changed_state: {l_st2}"));
        }
        // Clean abandon.
        let _ = send_quest_bypass_expect_html(&mut client, liesel_obj, "quest 1011 abandon", timeout)?;
        if quest_list_ids(&mut client, timeout)?.contains(&1011) {
            return Err("q1011_still_in_quest_list_after_abandon".to_string());
        }
        if let Some((st_ab, _)) = db_quest_row(db_path, ch, 1011)? {
            if !st_ab.eq_ignore_ascii_case("created") {
                return Err(format!("q1011_abandon_left_state: {st_ab}"));
            }
        }

        Ok("e2e=Q153(completed,rings=0->2,exp+600,ss+3,3_neg_ctrl)+Q1011(8263_accept,neg_ctrl,abandon)".to_string())
    })();

    let _ = client.logout_and_close_ack(timeout);
    res
}

pub fn run_world_npc_sweep(
    ctx: &mut OracleCtx,
    data_dir: &Path,
    db_path: &Path,
    game_port: u16,
    timeout: Duration,
) {
    let gates = match load_sweep_gate_sets(data_dir) {
        Ok(g) => g,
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
                    "Failed loading world NPC sweep gate sets",
                    Some(err.clone()),
                );
            }
            return;
        }
    };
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

    let gates_ref = &gates;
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

                let mut known_npcs: HashMap<i32, Vec<(i32, i32, i32, i32)>> = HashMap::new();
                let mut last_tp: Option<(i32, i32, i32)> = None;
                for target in chunk {
                    check_single_target(
                        &mut client,
                        target,
                        gates_ref,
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

    let dl = run_double_lock_transactions(data_dir, db_path, game_port, timeout);
    if let Some(err) = dl.merchant_err {
        bucket.merchant_failed.push(format!("double_lock_buy_sell: {err}"));
    }
    if let Some(err) = dl.combined_err {
        bucket.combined_failed.push(format!("double_lock_service_and_quest: {err}"));
    }
    if let Some(err) = dl.service_err {
        bucket.service_failed.push(format!("double_lock_service_actions: {err}"));
    }

    emit(
        ctx,
        "town_npcs::world_merchants_live_sweep",
        "npc.dynamic_service_npcs",
        "merchants (BuyList 0x11 / MultiSell 0xd0 + Double-Lock Buy/Sell/DB)",
        bucket.merchant_passed,
        census.merchant_count,
        &bucket.merchant_failed,
    );
    emit(
        ctx,
        "town_npcs::world_combined_service_quest_live_sweep",
        "npc.dynamic_service_npcs",
        "combined service+quest NPCs (service + Quest link + Double-Lock)",
        bucket.combined_passed,
        census.combined_count,
        &bucket.combined_failed,
    );
    emit(
        ctx,
        "town_npcs::world_service_npcs_live_sweep",
        "npc.dynamic_service_npcs",
        &format!(
            "service NPCs (wh={}, bs={}, gm={}, gk={}, other={} + Double-Lock)",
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
    let e2e_summary = match run_world_active_quest_e2e(db_path, game_port, timeout) {
        Ok(s) => s,
        Err(err) => {
            q_failed.push(format!("world_active_quest_e2e_failed: {err}"));
            format!("e2e_failed({err})")
        }
    };
    emit(
        ctx,
        "town_npcs::world_active_quest_npcs_live_sweep",
        "quest.family_runtime_adapters",
        &format!("active quest NPCs + {e2e_summary}"),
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
        assert!(
            census.missing_quest_templates.is_empty(),
            "missing_quest_templates={:?}",
            census.missing_quest_templates
        );
        assert!(
            census.unspawned_quest_npcs.is_empty(),
            "unspawned_quest_npcs={:?}",
            census.unspawned_quest_npcs
        );
        for active_id in [8263, 8274, 8538, 90_002, 7862, 7844, 7515, 12_084, 12_089] {
            assert!(
                census.active_quest_npc_ids.contains(&active_id),
                "expected active quest npc {active_id}"
            );
        }
        for inactive_id in [8147, 8453] {
            assert!(
                !census.active_quest_npc_ids.contains(&inactive_id),
                "unexpected inactive recipe-catalog npc {inactive_id}"
            );
        }
    }
}
