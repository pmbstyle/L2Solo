//! Group 2 live TCP & catalog oracle: `npc_dialogs_town_services`.
//!
//! Sweeps ALL 15 C4 towns/villages:
//! - 13 static-spawn town Gatekeepers verified in `data/Npcs/Spawns/*.json` (exact ID + distance)
//! - 2 dynamic runtime service NPC Gatekeepers (Goddard `8275` Tatiana, Rune `8320` Ilyana,
//!   spawned by `data_loader.rs`) explicitly verified live over TCP
//! - Cross-reference integrity across ALL `data/Npcs/*.json` templates (fails on any error or empty set)
//! - Live TCP sweep targets EACH town's exact `expected_gk_id`, parses its teleport menu,
//!   rejects invalid/foreign routes and `fee - 1` adena, executes a real paid town-to-town teleport,
//!   and verifies wire (`0x1b`/`0x28`) plus read-only SQLite fee deduction and coordinate persistence
//! - Invalid NPC negative guard pairs nonexistent/negative NPC `Action` and spoofed/out-of-range
//!   bypasses with a full live Gatekeeper service transaction (refusal + paid teleport + DB delta)

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use l2_c4_protocol::wire::PacketWriter;
use l2_quest_core::beginner_defs;
use l2_quest_core::declarative::{
    compiled_meta, drop_roll_passes, on_kill as decl_on_kill, pick_cascade_drop, ActorContext,
    CascadeSlotOutcome, DeclarativeQuestDef, DropAmount, DropDef, DropItemSpec, DropOutcome,
    QuestOutcome, QuestStatus, SideDrop, StageDef, StageType, TransformRule,
};
use l2_quest_core::forest_watch;
use l2_quest_core::low_level_defs;
use l2_quest_core::registry::{disabled_reason, DISABLED_QUEST_REASONS};
use l2_quest_core::runtime_rules::evaluate_quest_spawn_ownership;
use l2_quest_core::scripted::{self, QuestAction, ScriptedContext};
use l2_quest_core::second_prof;
use l2_quest_core::third_profession::{
    by_third_class, for_parent_class, ASSIGNMENTS as THIRD_ASSIGNMENTS, MIN_LEVEL as THIRD_MIN_LEVEL,
    QUEST_ID as THIRD_QUEST_ID, ROUTES as THIRD_ROUTES,
};
use serde_json::Value;

use crate::oracles::parity_helpers::{
    admin_change_class, admin_full_buff, admin_give_adena, admin_set_level, admin_shop_buy,
    login_or_create_char, open_admin_panel, read_char_adena_ro, read_char_ro,
};
use crate::oracles::{
    open_db_readonly, oracle_base_ini_content, oracle_env, OracleConfig, OracleCtx,
    OracleModuleResult,
};
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{dist_2d, ensure_char, login_and_read, select_target};
use crate::wire_client::{
    decode_die, decode_items_list, decode_magic_skill_use, decode_npc_html_message,
    decode_npc_info_header, decode_purchase_list, decode_quest_list, decode_speak,
    decode_teleport_to_location, C4WireClient, NpcInfoHeader,
};

pub(crate) const GROUP: &str = "npc_dialogs_town_services";
const ACCOUNT: &str = "headless_1";
const CHAR_NAME: &str = "HeadlessChar1";
const INV_ACCOUNT: &str = "headless_inv";
const INV_CHAR_NAME: &str = "HeadlessInvNpc";
const CAT_ACCOUNT: &str = "headless_cat";
const CAT_CHAR_NAME: &str = "HeadlessCat1";
const GIRAN_CLARISSA_POS: (i32, i32, i32) = (83_396, 147_904, -3_404);
const DION_GK_DEST: (i32, i32, i32) = (15_670, 142_983, -2_705);
const DION_SABRIN_POS: (i32, i32, i32) = (17_999, 144_484, -3_046);
const DION_TRISHA_ID: i32 = 7059;
const YOUNG_KELTIR_ID: i32 = 545;
const YOUNG_KELTIR_POS: (i32, i32, i32) = (-87_140, 251_482, -3_608);
const MONSTER_EYE_TRACKER_ID: i32 = 331;
const MONSTER_EYE_TRACKER_POS: (i32, i32, i32) = (136_288, -173_530, -1_777);
const QUEEN_ANT_ID: i32 = 12_001;
const QUEEN_ANT_LARVA_ID: i32 = 12_002;
const TANUKIA_ID: i32 = 5062;
const TANUKIA_POS: (i32, i32, i32) = (23_048, 56_322, -3_376);
const QUEEN_ANT_POS: (i32, i32, i32) = (-21_610, 181_594, -5_734);

struct CrossRefLiveSample {
    spawn_file: &'static str,
    npc_id: i32,
    /// Wire template ID emitted in `NpcInfo (0x16)` (`template.displayId` when present, else `selfId`).
    wire_id: i32,
    name: &'static str,
    x: i32,
    y: i32,
    z: i32,
    attackable_mob: bool,
}

const CROSS_REF_SPAWN_FILE_SAMPLES: &[CrossRefLiveSample] = &[
    CrossRefLiveSample { spawn_file: "spawns.json", npc_id: 7496, wire_id: 7496, name: "Partisan Ordery Brakel", x: 50_343, y: 111_282, z: -1_970, attackable_mob: false },
    CrossRefLiveSample { spawn_file: "c4_goddard_rune.json", npc_id: 8837, wire_id: 8731, name: "Adventure Guild Member", x: 144_604, y: -57_124, z: -2_976, attackable_mob: false },
    CrossRefLiveSample { spawn_file: "c4_heine.json", npc_id: 7917, wire_id: 7917, name: "Dupuis", x: 106_938, y: 218_283, z: -3_672, attackable_mob: false },
    CrossRefLiveSample { spawn_file: "c4_quest_600_spawns.json", npc_id: 8388, wire_id: 8388, name: "Mina", x: 59_626, y: -41_684, z: -3_000, attackable_mob: false },
    CrossRefLiveSample { spawn_file: "c4_quest_content.json", npc_id: 7956, wire_id: 7956, name: "Nanarin", x: 17_025, y: 146_070, z: -3_074, attackable_mob: false },
    CrossRefLiveSample { spawn_file: "c4_symbol_makers.json", npc_id: 8046, wire_id: 8046, name: "Marsden", x: -81_520, y: 152_256, z: -3_120, attackable_mob: false },
    CrossRefLiveSample { spawn_file: "clan_halls.json", npc_id: 12_861, wire_id: 12_861, name: "Seth", x: 19_996, y: 146_216, z: -3_112, attackable_mob: false },
    CrossRefLiveSample { spawn_file: "c4_low_level_raid_bosses.json", npc_id: 10_019, wire_id: 10_019, name: "Pan Dryad", x: 7_352, y: 169_433, z: -3_172, attackable_mob: true },
    CrossRefLiveSample { spawn_file: "c4_raid_bosses.json", npc_id: 10_001, wire_id: 10_001, name: "Greyclaw Kutus", x: -54_464, y: 146_572, z: -2_400, attackable_mob: true },
    CrossRefLiveSample { spawn_file: "c4_mobius_monsters.json", npc_id: 5065, wire_id: 5065, name: "Roko", x: 36_148, y: 81_950, z: -3_592, attackable_mob: true },
];

fn count_missing_spawn_refs(spawns: &[SpawnEntry], templates: &HashSet<i32>) -> usize {
    spawns
        .iter()
        .filter(|s| !templates.contains(&s.self_id))
        .count()
}

fn check_coverage_thresholds(
    spawn_defs: usize,
    exp_defs: usize,
    skill_rows: usize,
    exp_sk_rows: usize,
    gb_count: usize,
    exp_gb: usize,
) -> Result<(), String> {
    if spawn_defs >= exp_defs && gb_count >= exp_gb && skill_rows >= exp_sk_rows {
        Ok(())
    } else {
        Err(format!(
            "spawn_defs={spawn_defs}/{exp_defs} skill_rows={skill_rows}/{exp_sk_rows} grand_boss={gb_count}/{exp_gb}"
        ))
    }
}

fn decode_attack_header(body: &[u8]) -> Option<(i32, i32, i32, u8)> {
    if body.len() < 14 || body[0] != 0x05 {
        return None;
    }
    let src_id = i32::from_le_bytes([body[1], body[2], body[3], body[4]]);
    let dest_id = i32::from_le_bytes([body[5], body[6], body[7], body[8]]);
    let dmg = i32::from_le_bytes([body[9], body[10], body[11], body[12]]);
    let flags = body[13];
    Some((src_id, dest_id, dmg, flags))
}

struct TownAnchor {
    name: &'static str,
    x: i32,
    y: i32,
    z: i32,
    expected_gk_id: i32,
    expected_gk_name: &'static str,
    /// True when the town Gatekeeper is declared in static `data/Npcs/Spawns/*.json`.
    /// False for dynamic runtime service NPCs (Goddard `8275` Tatiana, Rune `8320` Ilyana).
    static_gk_spawn: bool,
    /// Canonical safe town/harbor/guild paid destination exercised by `all_town_live_sweep`.
    tp_dest_id: u32,
    tp_x: i32,
    tp_y: i32,
    tp_z: i32,
    tp_fee: i64,
}

const ALL_C4_TOWNS: &[TownAnchor] = &[
    TownAnchor { name: "Talking Island", x: -84108, y: 244604, z: -3729, expected_gk_id: 7006, expected_gk_name: "Roxxy", static_gk_spawn: true, tp_dest_id: 15, tp_x: -80826, tp_y: 149775, tp_z: -3043, tp_fee: 18000 },
    TownAnchor { name: "Elven Village", x: 46926, y: 51511, z: -2977, expected_gk_id: 7146, expected_gk_name: "Mirabel", static_gk_spawn: true, tp_dest_id: 2, tp_x: -12672, tp_y: 122776, tp_z: -3116, tp_fee: 3700 },
    TownAnchor { name: "Dark Elven Village", x: 9670, y: 15537, z: -4574, expected_gk_id: 7134, expected_gk_name: "Jasmine", static_gk_spawn: true, tp_dest_id: 14, tp_x: -12672, tp_y: 122776, tp_z: -3116, tp_fee: 4300 },
    TownAnchor { name: "Orc Village", x: -45264, y: -112512, z: -235, expected_gk_id: 7576, expected_gk_name: "Tamil", static_gk_spawn: true, tp_dest_id: 16, tp_x: -80826, tp_y: 149775, tp_z: -3043, tp_fee: 3000 },
    TownAnchor { name: "Dwarven Village", x: 115072, y: -178176, z: -906, expected_gk_id: 7540, expected_gk_name: "Wirphy", static_gk_spawn: true, tp_dest_id: 16, tp_x: -80826, tp_y: 149775, tp_z: -3043, tp_fee: 3000 },
    TownAnchor { name: "Gludin", x: -80752, y: 149776, z: -3044, expected_gk_id: 7320, expected_gk_name: "Richlin", static_gk_spawn: true, tp_dest_id: 12, tp_x: -12672, tp_y: 122776, tp_z: -3116, tp_fee: 2900 },
    TownAnchor { name: "Gludio", x: -12736, y: 122816, z: -3114, expected_gk_id: 7256, expected_gk_name: "Bella", static_gk_spawn: true, tp_dest_id: 5, tp_x: -80826, tp_y: 149775, tp_z: -3043, tp_fee: 2900 },
    TownAnchor { name: "Dion", x: 15631, y: 142885, z: -2704, expected_gk_id: 7059, expected_gk_name: "Trisha", static_gk_spawn: true, tp_dest_id: 18, tp_x: -12672, tp_y: 122776, tp_z: -3116, tp_fee: 4100 },
    TownAnchor { name: "Giran", x: 83396, y: 147904, z: -3404, expected_gk_id: 7080, expected_gk_name: "Clarissa", static_gk_spawn: true, tp_dest_id: 136, tp_x: 47942, tp_y: 186764, tp_z: -3485, tp_fee: 6300 },
    TownAnchor { name: "Oren", x: 82992, y: 53171, z: -1492, expected_gk_id: 7177, expected_gk_name: "Valentina", static_gk_spawn: true, tp_dest_id: 49, tp_x: 117088, tp_y: 76931, tp_z: -2696, tp_fee: 4900 },
    TownAnchor { name: "Hunters Village", x: 117129, y: 76917, z: -2689, expected_gk_id: 7233, expected_gk_name: "Esmeralda", static_gk_spawn: true, tp_dest_id: 43, tp_x: 82956, tp_y: 53162, tp_z: -1495, tp_fee: 4900 },
    TownAnchor { name: "Aden", x: 146737, y: 25807, z: -2013, expected_gk_id: 7848, expected_gk_name: "Elisa", static_gk_spawn: true, tp_dest_id: 76, tp_x: 146440, tp_y: 46723, tp_z: -3432, tp_fee: 4100 },
    TownAnchor { name: "Heine", x: 111386, y: 219413, z: -3544, expected_gk_id: 7899, expected_gk_name: "Flauen", static_gk_spawn: true, tp_dest_id: 60, tp_x: 47942, tp_y: 186764, tp_z: -3485, tp_fee: 8500 },
    TownAnchor { name: "Goddard", x: 147966, y: -55228, z: -2728, expected_gk_id: 8275, expected_gk_name: "Tatiana", static_gk_spawn: false, tp_dest_id: 132, tp_x: 146783, tp_y: 25808, tp_z: -2008, tp_fee: 16000 },
    TownAnchor { name: "Rune", x: 43824, y: -47664, z: -792, expected_gk_id: 8320, expected_gk_name: "Ilyana", static_gk_spawn: false, tp_dest_id: 122, tp_x: 38320, tp_y: -48092, tp_z: -1153, tp_fee: 150 },
];

const FOREIGN_DEST_ID_FOR_ROXXY: u32 = 30;
const INVALID_DEST_ID: u32 = 999_999;

struct SpawnEntry {
    self_id: i32,
    x: i32,
    y: i32,
}

fn json_i32(val: &Value, key: &str) -> Result<i32, String> {
    let raw = val
        .get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("missing integer field '{key}'"))?;
    i32::try_from(raw).map_err(|_| format!("field '{key}' out of i32 range: {raw}"))
}

fn load_non_monster_spawns(data_dir: &Path) -> Result<Vec<SpawnEntry>, String> {
    let spawns_dir = data_dir.join("Npcs").join("Spawns");
    let entries = fs::read_dir(&spawns_dir)
        .map_err(|e| format!("Failed reading {}: {e}", spawns_dir.display()))?;
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry
            .map_err(|e| format!("Failed reading dir entry in {}: {e}", spawns_dir.display()))?;
        let path = entry.path();
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if file_name.ends_with(".json")
            && !file_name.starts_with('.')
            && !file_name.contains("mobius")
        {
            paths.push(path);
        }
    }
    paths.sort();

    let mut out = Vec::new();
    for path in paths {
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        let val: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("Failed parsing {}: {e}", path.display()))?;
        let territories = val
            .as_array()
            .ok_or_else(|| format!("{} must be a JSON array", path.display()))?;
        for terr in territories {
            let Some(spawns) = terr.get("spawns").and_then(Value::as_array) else {
                continue;
            };
            for sp in spawns {
                let self_id = json_i32(sp, "selfId")
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                let Some(coords) = sp.get("coords").and_then(Value::as_array) else {
                    continue;
                };
                for c in coords {
                    let x = json_i32(c, "locX")
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    let y = json_i32(c, "locY")
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    out.push(SpawnEntry { self_id, x, y });
                }
            }
        }
    }
    if out.is_empty() {
        return Err(format!(
            "No non-monster spawn entries loaded from {}",
            spawns_dir.display()
        ));
    }
    Ok(out)
}

fn load_npc_template_ids(data_dir: &Path) -> Result<HashSet<i32>, String> {
    let npcs_dir = data_dir.join("Npcs");
    let entries = fs::read_dir(&npcs_dir)
        .map_err(|e| format!("Failed reading {}: {e}", npcs_dir.display()))?;
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry
            .map_err(|e| format!("Failed reading dir entry in {}: {e}", npcs_dir.display()))?;
        let path = entry.path();
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.extension().and_then(|e| e.to_str()) == Some("json") && !file_name.starts_with('.') {
            paths.push(path);
        }
    }
    paths.sort();

    let mut ids = HashSet::new();
    for path in paths {
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        let val: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("Failed parsing {}: {e}", path.display()))?;
        if let Some(arr) = val.as_array() {
            for npc in arr {
                if npc.get("selfId").is_some() {
                    let id = json_i32(npc, "selfId")
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    ids.insert(id);
                }
            }
        }
    }
    // Also load quest-NPC templates from data/Pets/c4-quest-npcs.json (`npcs` array) matching data_loader.rs.
    let quest_npcs_path = data_dir.join("Pets").join("c4-quest-npcs.json");
    if quest_npcs_path.exists() {
        let qv = read_json_file(&quest_npcs_path)?;
        if let Some(arr) = qv.get("npcs").and_then(Value::as_array) {
            for npc in arr {
                if npc.get("selfId").is_some() {
                    let id = json_i32(npc, "selfId")
                        .map_err(|e| format!("{}: {e}", quest_npcs_path.display()))?;
                    ids.insert(id);
                }
            }
        }
    }
    // Include runtime-synthesized Seven Signs herald/Mammon IDs from c4_seven_signs.json
    // matching `data_loader.rs::name_for`.
    let ssq_path = data_dir.join("World").join("c4_seven_signs.json");
    if ssq_path.exists() {
        let ssq = read_json_file(&ssq_path)?;
        if let Some(locs) = ssq.get("locations").and_then(Value::as_object) {
            for key in locs.keys() {
                if let Ok(id) = key.parse::<i32>() {
                    if matches!(
                        id,
                        8078..=8094 | 8111..=8113 | 8126..=8131 | 8137..=8141 | 8168..=8169 | 8692..=8695
                    ) {
                        ids.insert(id);
                    }
                }
            }
        }
    }
    if ids.is_empty() {
        return Err(format!("No NPC templates loaded from {}", npcs_dir.display()));
    }
    Ok(ids)
}

struct DynamicServiceAnchor {
    id: i32,
    name: &'static str,
    x: i32,
    y: i32,
    z: i32,
    expected_bypass_needle: &'static str,
}

const DYNAMIC_AND_NON_GIRAN_SERVICES: &[DynamicServiceAnchor] = &[
    DynamicServiceAnchor { id: 8256, name: "Leon (Goddard Trader)", x: 148832, y: -58960, z: -2968, expected_bypass_needle: "buy" },
    DynamicServiceAnchor { id: 8300, name: "Drumond (Rune Trader)", x: 44692, y: -47312, z: -792, expected_bypass_needle: "buy" },
    DynamicServiceAnchor { id: 8095, name: "Ziggurat Gatekeeper 8095", x: -41564, y: 209356, z: -5088, expected_bypass_needle: "seven-signs-dungeon-teleport" },
    DynamicServiceAnchor { id: 8103, name: "Ziggurat Gatekeeper 8103", x: -41571, y: 210126, z: -5080, expected_bypass_needle: "seven-signs-dungeon-teleport" },
    DynamicServiceAnchor { id: 7060, name: "Sabrin (Dion Trader)", x: 17999, y: 144484, z: -3046, expected_bypass_needle: "buy" },
    DynamicServiceAnchor { id: 7503, name: "Rikadio (Gludio Warehouse)", x: -13323, y: 124989, z: -3118, expected_bypass_needle: "deposit" },
    DynamicServiceAnchor { id: 7504, name: "Mendio (Gludio Blacksmith)", x: -15190, y: 124756, z: -3112, expected_bypass_needle: "multisell" },
    DynamicServiceAnchor { id: 7288, name: "Rains (Gludio Grand Master)", x: -13579, y: 123017, z: -3103, expected_bypass_needle: "class" },
];

fn extract_bypass_matching(html: &str, needle: &str) -> Option<String> {
    if needle.is_empty() {
        return None;
    }
    let lower_needle = needle.to_ascii_lowercase();
    let lower_html = html.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel_pos) = lower_html[search_from..].find("bypass ") {
        let start = search_from + rel_pos + 7;
        let after = &html[start..];
        let after_lower = &lower_html[start..];
        let trimmed_offset = if after_lower.starts_with("-h ") { 3 } else { 0 };
        let trimmed = &after[trimmed_offset..];
        let before_bypass_lower = &lower_html[..search_from + rel_pos];
        let quote_char = before_bypass_lower
            .rfind("action=")
            .and_then(|pos| {
                let tail = &before_bypass_lower[pos + 7..];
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
        if !cmd.is_empty() && cmd.to_ascii_lowercase().contains(&lower_needle) {
            return Some(cmd.to_string());
        }
        search_from = start + trimmed_offset + end;
        if search_from >= html.len() {
            break;
        }
    }
    None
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

fn teleport_and_sync_aoi(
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
    let tp_pkt = client.wait_packet(seq_tp, timeout, |p| {
        p.opcode == Some(0x28)
            && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == actor_id)
    })?;
    let tp = decode_teleport_to_location(&tp_pkt.body)
        .map_err(|e| format!("decode TeleportToLocation (0x28): {e:?}"))?;
    if dist_2d(tp.x, tp.y, x, y) > 50.0 {
        return Err(format!(
            "teleport destination mismatch: got ({},{},{}) expected ({x},{y},{z})",
            tp.x, tp.y, tp.z
        ));
    }
    complete_teleport_barrier(client, tp_pkt.seq, timeout)?;
    Ok(seq_tp)
}

fn find_nearest_npc_strict(
    client: &C4WireClient,
    since_seq: u64,
    context_label: &str,
    match_fn: impl Fn(&crate::wire_client::NpcInfoHeader) -> bool,
    tx: i32,
    ty: i32,
) -> Result<Option<crate::wire_client::NpcInfoHeader>, String> {
    let mut best: Option<(f64, crate::wire_client::NpcInfoHeader)> = None;
    for p in client.packets_from(since_seq) {
        if p.opcode == Some(0x16) {
            let n = decode_npc_info_header(&p.body)
                .map_err(|e| format!("malformed NpcInfo (0x16) at {context_label}: {e:?}"))?;
            if match_fn(&n) {
                let d = dist_2d(n.x, n.y, tx, ty);
                if best.as_ref().is_none_or(|(bd, _)| d < *bd) {
                    best = Some((d, n));
                }
            }
        }
    }
    Ok(best.map(|(_, n)| n))
}

fn read_db_adena(db_path: &Path, char_name: &str) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = 57 AND i.amount > 0",
        [char_name],
        |r| r.get(0),
    )
    .map_err(|e| format!("read_db_adena({char_name}): {e}"))
}

fn read_db_loc(db_path: &Path, char_name: &str) -> Result<(i32, i32, i32), String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT locX, locY, locZ FROM characters WHERE name = ?1",
        [char_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .map_err(|e| format!("read_db_loc({char_name}): {e}"))
}

fn parse_gatekeeper_teleport_links(html: &str) -> Result<Vec<(u32, i64)>, String> {
    let marker = "bypass -h gatekeeper-teleport ";
    let mut links = Vec::new();
    for chunk in html.split(marker).skip(1) {
        let id_digits: String = chunk.chars().take_while(|c| c.is_ascii_digit()).collect();
        if id_digits.is_empty() {
            return Err(format!("missing numeric destination id in GK link: {chunk:.80}"));
        }
        let dest_id = id_digits
            .parse::<u32>()
            .map_err(|e| format!("invalid destination id {id_digits:?}: {e}"))?;
        let after_open = chunk
            .find('>')
            .ok_or_else(|| format!("unclosed anchor tag for dest {dest_id}"))?;
        let rest = &chunk[after_open + 1..];
        let close = rest
            .find("</a>")
            .ok_or_else(|| format!("missing </a> for dest {dest_id}"))?;
        let label = rest[..close].trim();
        let price = if let Some(price_part) = label.strip_suffix(" Adena") {
            let (_, digits_raw) = price_part
                .rsplit_once(" - ")
                .ok_or_else(|| format!("missing price separator in GK label {label:?}"))?;
            let p = digits_raw
                .trim()
                .parse::<i64>()
                .map_err(|e| format!("invalid price {digits_raw:?} in GK label {label:?}: {e}"))?;
            if p <= 0 {
                return Err(format!("expected positive price in GK label {label:?}"));
            }
            p
        } else {
            0
        };
        links.push((dest_id, price));
    }
    if links.is_empty() {
        return Err("no gatekeeper-teleport destination links found in HTML".to_string());
    }
    Ok(links)
}

fn wire_adena_total(body: &[u8], context: &str) -> Result<i64, String> {
    let inv = decode_items_list(body).map_err(|e| format!("decode 0x1b ({context}): {e:?}"))?;
    Ok(inv
        .items
        .iter()
        .filter(|it| it.item_id == 57)
        .map(|it| i64::from(it.amount))
        .sum())
}

fn grant_adena_and_verify(
    client: &mut C4WireClient,
    db_path: &Path,
    char_name: &str,
    amount: i64,
    expected_total: i64,
    timeout: Duration,
) -> Result<(), String> {
    let actor_id = client
        .actor_id()
        .ok_or_else(|| format!("missing_actor_id before admin-give-adena({amount})"))?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-give-adena {char_name} {amount}"))?;
    let inv_pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("wait 0x1b after admin-give-adena({amount}): {e}"))?;
    let wire_total = wire_adena_total(&inv_pkt.body, "admin-give-adena")?;
    if wire_total != expected_total {
        return Err(format!(
            "wire adena mismatch after grant({amount}): got {wire_total}, expected {expected_total}"
        ));
    }
    // Consume trailing CreatureSay (0x4a) emitted after ItemList (0x1b) by handle_bypass_admin_give_adena
    // so subsequent refusal checks cannot match a stale admin-grant message across TCP reads.
    let expected_msg = format!("Received {amount} Adena from Admin.");
    let ack_pkt = client
        .wait_packet(inv_pkt.seq.saturating_add(1), timeout, |p| {
            p.opcode == Some(0x4a)
                && decode_speak(&p.body).is_ok_and(|sp| sp.speaker_id == actor_id)
        })
        .map_err(|e| format!("wait 0x4a ack after admin-give-adena({amount}): {e}"))?;
    let ack = decode_speak(&ack_pkt.body)
        .map_err(|e| format!("decode 0x4a ack after admin-give-adena({amount}): {e:?}"))?;
    if ack.text != expected_msg {
        return Err(format!(
            "unexpected 0x4a ack after admin-give-adena({amount}): got {:?}, expected {expected_msg:?}",
            ack.text
        ));
    }
    let db_total = read_db_adena(db_path, char_name)?;
    if db_total != expected_total {
        return Err(format!(
            "db adena mismatch after grant({amount}): got {db_total}, expected {expected_total}"
        ));
    }
    Ok(())
}

fn open_gatekeeper_destinations(
    client: &mut C4WireClient,
    town: &TownAnchor,
    timeout: Duration,
) -> Result<(NpcInfoHeader, Vec<(u32, i64)>), String> {
    let seq_tp = teleport_and_sync_aoi(client, town.x, town.y, town.z, timeout)?;
    let npc = find_nearest_npc_strict(
        client,
        seq_tp,
        town.name,
        |n| {
            n.template_id == town.expected_gk_id
                && n.attackable == 0
                && dist_2d(n.x, n.y, town.x, town.y) <= 2500.0
        },
        town.x,
        town.y,
    )?
    .ok_or_else(|| {
        format!(
            "gk_{}_{}_not_in_aoi",
            town.expected_gk_id, town.expected_gk_name
        )
    })?;

    select_target(client, npc.object_id, npc.x, npc.y, npc.z, timeout)
        .map_err(|e| format!("select:{e}"))?;
    let seq_talk = client.next_seq();
    client
        .action(npc.object_id, npc.x, npc.y, npc.z, false)
        .map_err(|e| format!("action:{e}"))?;
    let root_pkt = client
        .wait_packet(seq_talk, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("gk_{}_no_root_html:{e}", npc.template_id))?;
    client
        .wait_packet(root_pkt.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| format!("gk_{}_root_html_missing_0x25:{e}", npc.template_id))?;
    let root_html = decode_npc_html_message(&root_pkt.body)
        .map_err(|e| format!("root_html_decode:{e:?}"))?;
    let root_lower = root_html.html.to_ascii_lowercase();
    if root_html.npc_object_id != npc.object_id
        || !root_lower.contains("<html")
        || !root_lower.contains("bypass -h gatekeeper-teleport")
    {
        return Err(format!(
            "gk={} obj={} vs {} invalid_root_menu",
            npc.template_id, root_html.npc_object_id, npc.object_id
        ));
    }

    let seq_list = client.next_seq();
    client
        .bypass("gatekeeper-teleport")
        .map_err(|e| format!("open_dest_list_send:{e}"))?;
    let list_pkt = client
        .wait_packet(seq_list, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("gk_{}_no_dest_list_html:{e}", npc.template_id))?;
    client
        .wait_packet(list_pkt.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| format!("gk_{}_dest_list_missing_0x25:{e}", npc.template_id))?;
    let list_html = decode_npc_html_message(&list_pkt.body)
        .map_err(|e| format!("dest_list_decode:{e:?}"))?;
    if list_html.npc_object_id != npc.object_id {
        return Err(format!(
            "gk={} dest_list_obj={} vs {}",
            npc.template_id, list_html.npc_object_id, npc.object_id
        ));
    }
    let links = parse_gatekeeper_teleport_links(&list_html.html)?;
    if !links
        .iter()
        .any(|&(id, price)| id == town.tp_dest_id && price == town.tp_fee)
    {
        return Err(format!(
            "gk={} missing canonical link ({}, {} adena) in {links:?}",
            npc.template_id, town.tp_dest_id, town.tp_fee
        ));
    }
    Ok((npc, links))
}

fn verify_rejected_teleport_bypass(
    client: &mut C4WireClient,
    db_path: &Path,
    char_name: &str,
    dest_id: u32,
    timeout: Duration,
    label: &str,
) -> Result<(), String> {
    let adena_pre = read_db_adena(db_path, char_name)?;
    let loc_pre = read_db_loc(db_path, char_name)?;
    let seq = client.next_seq();
    client
        .bypass(&format!("gatekeeper-teleport {dest_id}"))
        .map_err(|e| format!("{label}(send):{e}"))?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| format!("{label}(missing_0x25):{e}"))?;
    if client
        .packets_from(seq)
        .any(|p| matches!(p.opcode, Some(0x28) | Some(0x0f) | Some(0x4a)))
    {
        return Err(format!("{label}(unexpected_0x28_0x0f_or_0x4a)"));
    }
    let adena_post = read_db_adena(db_path, char_name)?;
    let loc_post = read_db_loc(db_path, char_name)?;
    if adena_post != adena_pre || loc_post != loc_pre {
        return Err(format!(
            "{label}(mutated_db:adena={adena_pre}->{adena_post},loc={loc_pre:?}->{loc_post:?})"
        ));
    }
    Ok(())
}

fn verify_insufficient_adena_teleport(
    client: &mut C4WireClient,
    db_path: &Path,
    char_name: &str,
    dest_id: u32,
    timeout: Duration,
    label: &str,
) -> Result<(), String> {
    let actor_id = client
        .actor_id()
        .ok_or_else(|| format!("{label}(missing_actor_id)"))?;
    let adena_pre = read_db_adena(db_path, char_name)?;
    let loc_pre = read_db_loc(db_path, char_name)?;
    let seq = client.next_seq();
    client
        .bypass(&format!("gatekeeper-teleport {dest_id}"))
        .map_err(|e| format!("{label}(send):{e}"))?;
    let speak_pkt = client
        .wait_packet(seq, timeout, |p| {
            p.opcode == Some(0x4a)
                && decode_speak(&p.body).is_ok_and(|sp| sp.speaker_id == actor_id)
        })
        .map_err(|e| format!("{label}(missing_0x4a_refusal):{e}"))?;
    let speak = decode_speak(&speak_pkt.body)
        .map_err(|e| format!("{label}(decode_0x4a):{e:?}"))?;
    if !speak.text.contains("You do not have enough Adena.") {
        return Err(format!("{label}(unexpected_refusal_text:{:?})", speak.text));
    }
    client
        .wait_packet(speak_pkt.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| format!("{label}(missing_0x25_after_0x4a):{e}"))?;
    if client.packets_from(seq).any(|p| p.opcode == Some(0x28)) {
        return Err(format!("{label}(unexpected_teleport_0x28)"));
    }
    let adena_post = read_db_adena(db_path, char_name)?;
    let loc_post = read_db_loc(db_path, char_name)?;
    if adena_post != adena_pre || loc_post != loc_pre {
        return Err(format!(
            "{label}(mutated_db:adena={adena_pre}->{adena_post},loc={loc_pre:?}->{loc_post:?})"
        ));
    }
    Ok(())
}

fn execute_paid_teleport_and_verify(
    client: &mut C4WireClient,
    db_path: &Path,
    char_name: &str,
    town: &TownAnchor,
    timeout: Duration,
) -> Result<(), String> {
    let actor_id = client
        .actor_id()
        .ok_or_else(|| "missing_actor_id".to_string())?;
    let adena_pre = read_db_adena(db_path, char_name)?;
    let loc_pre = read_db_loc(db_path, char_name)?;
    if adena_pre < town.tp_fee {
        return Err(format!(
            "pre_adena_{adena_pre}_below_fee_{}",
            town.tp_fee
        ));
    }
    let expected_adena = adena_pre - town.tp_fee;
    let seq_go = client.next_seq();
    client
        .bypass(&format!("gatekeeper-teleport {}", town.tp_dest_id))
        .map_err(|e| format!("tp_send:{e}"))?;
    let inv_pkt = client
        .wait_packet(seq_go, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("missing_0x1b_fee_update:{e}"))?;
    let wire_adena = wire_adena_total(&inv_pkt.body, town.name)?;
    if wire_adena != expected_adena {
        return Err(format!(
            "wire_adena={wire_adena}_expected_{expected_adena}_from_{adena_pre}_fee_{}",
            town.tp_fee
        ));
    }
    let tp_pkt = client
        .wait_packet(seq_go, timeout, |p| {
            p.opcode == Some(0x28)
                && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == actor_id)
        })
        .map_err(|e| format!("missing_0x28:{e}"))?;
    let tp = decode_teleport_to_location(&tp_pkt.body)
        .map_err(|e| format!("decode_0x28:{e:?}"))?;
    if dist_2d(tp.x, tp.y, town.tp_x, town.tp_y) > 50.0
        || (i64::from(tp.z) - i64::from(town.tp_z)).abs() > 50
    {
        return Err(format!(
            "wire_dest=({},{},{})_expected=({},{},{})",
            tp.x, tp.y, tp.z, town.tp_x, town.tp_y, town.tp_z
        ));
    }
    complete_teleport_barrier(client, tp_pkt.seq, timeout)?;
    let adena_post = read_db_adena(db_path, char_name)?;
    if adena_post != expected_adena {
        return Err(format!(
            "db_adena={adena_post}_expected_{expected_adena}_from_{adena_pre}_fee_{}",
            town.tp_fee
        ));
    }
    let loc_post = read_db_loc(db_path, char_name)?;
    if dist_2d(loc_post.0, loc_post.1, town.tp_x, town.tp_y) > 50.0
        || (i64::from(loc_post.2) - i64::from(town.tp_z)).abs() > 50
        || dist_2d(loc_post.0, loc_post.1, tp.x, tp.y) > 1.0
        || loc_post.2 != tp.z
    {
        return Err(format!(
            "db_loc={loc_post:?}_vs_wire=({},{},{})_expected=({},{},{})",
            tp.x, tp.y, tp.z, town.tp_x, town.tp_y, town.tp_z
        ));
    }
    if dist_2d(loc_post.0, loc_post.1, loc_pre.0, loc_pre.1) < 1000.0 {
        return Err(format!(
            "db_loc_did_not_move:{loc_pre:?}->{loc_post:?}"
        ));
    }
    Ok(())
}

fn run_declarative_drop_vectors(qd_doc: &Value) -> Result<(usize, Vec<String>), String> {
    const DROP_ITEM: i32 = 9001;
    const DROP_NPC: i32 = 500;
    let qd_vecs = qd_doc
        .get("vectors")
        .and_then(Value::as_array)
        .ok_or_else(|| "quest-declarative.json missing 'vectors' array".to_string())?;
    let make_def = |stage: StageDef| DeclarativeQuestDef {
        id: 1,
        name: "Q".to_string(),
        min_level: 0,
        start_npc: 100,
        quit_npc: None,
        repeatable: false,
        race: None,
        races: Vec::new(),
        classes: Vec::new(),
        required_any: Vec::new(),
        start_items: Vec::new(),
        quest_items: Vec::new(),
        beginner_reward: None,
        stages: vec![stage],
        exchanges: Vec::new(),
        reward: None,
    };
    let make_stage = |drop: DropDef| {
        let mut stage = StageDef::empty(StageType::KillCollect);
        stage.npc = Some(100);
        stage.drops = vec![drop];
        stage
    };
    let make_ctx = |held: &[(i32, i64)]| {
        let mut ctx = ActorContext {
            status: QuestStatus::Started,
            variables: BTreeMap::new(),
            level: 10,
            race: 0,
            class_id: 0,
            newbie_flag: 0,
            newbie_shots_received: 0,
            newbie_policy: l2_quest_core::beginner_reward::NewbiePolicy::Strict,
            quest_adena_rate: 1.0,
            item_counts: std::collections::HashMap::new(),
            unequipped_item_counts: std::collections::HashMap::new(),
        };
        ctx.variables.insert("cond".to_string(), "1".to_string());
        for &(id, amt) in held {
            ctx.item_counts.insert(id, amt);
            ctx.unequipped_item_counts.insert(id, amt);
        }
        ctx
    };
    let simple_drop = |chance: f64, cap: i64, amount: Option<i64>| DropDef {
        npc: DROP_NPC,
        item: Some(DROP_ITEM),
        chance: Some(chance),
        cap: Some(cap),
        amount,
        amounts: Vec::new(),
        outcomes: Vec::new(),
        items: Vec::new(),
        cascade: Vec::new(),
    };
    let gives_total = |gives: &[(i32, i64)], item: i32| -> i64 {
        gives.iter().filter(|&&(id, _)| id == item).map(|&(_, n)| n).sum()
    };

    let mut diffs = Vec::new();
    let mut executed = 0usize;
    for v in qd_vecs {
        if v.get("ruleId").and_then(Value::as_str) != Some("quest.declarative_drop_rules") {
            continue;
        }
        let id = v.get("id").and_then(Value::as_str).unwrap_or("?");
        let inputs = v
            .get("inputs")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("{id}: missing inputs object"))?;
        let expected = v
            .get("expected")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("{id}: missing expected object"))?;
        executed += 1;

        if let Some(outcomes_val) = inputs.get("outcomes").and_then(Value::as_array) {
            let rng_val = inputs
                .get("rng")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{id}: missing rng"))?;
            let held = inputs.get("held").and_then(Value::as_i64).unwrap_or(0);
            let cap = inputs.get("cap").and_then(Value::as_i64).unwrap_or(10);
            let mut outcomes = Vec::with_capacity(outcomes_val.len());
            let mut held_pairs = Vec::with_capacity(outcomes_val.len());
            for (k, c) in outcomes_val.iter().enumerate() {
                let ch = c
                    .as_f64()
                    .ok_or_else(|| format!("{id}: invalid outcome chance {c}"))?;
                let offset = i32::try_from(k).map_err(|_| format!("{id}: outcome index overflow"))?;
                let item_id = DROP_ITEM
                    .checked_add(offset)
                    .ok_or_else(|| format!("{id}: item_id overflow"))?;
                outcomes.push(DropOutcome { item: item_id, chance: ch });
                held_pairs.push((item_id, held));
            }
            let max_outcome_id = DROP_ITEM
                .checked_add(
                    i32::try_from(outcomes_val.len())
                        .map_err(|_| format!("{id}: outcomes len overflow"))?,
                )
                .ok_or_else(|| format!("{id}: max_outcome_id overflow"))?;
            let mut drop = simple_drop(1.0, cap, None);
            drop.item = None;
            drop.outcomes = outcomes;
            let def = make_def(make_stage(drop));
            let ctx = make_ctx(&held_pairs);
            let mut rolls = vec![rng_val, 0.0].into_iter();
            let mut cb = || rolls.next().unwrap_or(0.0);
            let (dropped, selected, granted) = match decl_on_kill(&def, &ctx, DROP_NPC, &mut cb) {
                QuestOutcome::None => (false, None, 0i64),
                QuestOutcome::ApplyStep { step, .. } => {
                    match step.gives.iter().find(|&&(iid, _)| iid >= DROP_ITEM && iid < max_outcome_id) {
                        Some(&(iid, n)) => (true, Some(i64::from(iid - DROP_ITEM)), n),
                        None => (false, None, 0),
                    }
                }
                other => return Err(format!("{id}: unexpected on_kill outcome {other:?}")),
            };
            if let Some(exp_sel) = expected.get("selectedIndex") {
                if exp_sel.as_i64() != selected {
                    diffs.push(format!("{id}: selectedIndex={selected:?}/{exp_sel}"));
                }
            }
            if let Some(exp_d) = expected.get("dropped").and_then(Value::as_bool) {
                if dropped != exp_d {
                    diffs.push(format!("{id}: dropped={dropped}/{exp_d}"));
                }
            }
            if let Some(exp_g) = expected.get("granted").and_then(Value::as_i64) {
                if granted != exp_g {
                    diffs.push(format!("{id}: granted={granted}/{exp_g}"));
                }
            }
            if let Some(exp_h) = expected.get("heldAfter").and_then(Value::as_i64) {
                let held_after = held.checked_add(granted).ok_or_else(|| format!("{id}: held+granted overflow"))?;
                if held_after != exp_h {
                    diffs.push(format!("{id}: heldAfter={held_after}/{exp_h}"));
                }
            }
        } else if let Some(amounts_val) = inputs.get("amounts").and_then(Value::as_array) {
            let rng_val = inputs
                .get("rng")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{id}: missing rng"))?;
            let held = inputs.get("held").and_then(Value::as_i64).unwrap_or(0);
            let cap = inputs.get("cap").and_then(Value::as_i64).unwrap_or(10);
            let mut amounts = Vec::with_capacity(amounts_val.len());
            for a in amounts_val {
                let amount = a
                    .get("amount")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| format!("{id}: missing amount"))?;
                let chance = a
                    .get("chance")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| format!("{id}: missing amount chance"))?;
                amounts.push(DropAmount { amount, chance });
            }
            let mut drop = simple_drop(1.0, cap, None);
            drop.amounts = amounts;
            let def = make_def(make_stage(drop));
            let ctx = make_ctx(&[(DROP_ITEM, held)]);
            let mut rolls = vec![0.0, rng_val].into_iter();
            let mut cb = || rolls.next().unwrap_or(0.0);
            let granted = match decl_on_kill(&def, &ctx, DROP_NPC, &mut cb) {
                QuestOutcome::None => 0i64,
                QuestOutcome::ApplyStep { step, .. } => gives_total(&step.gives, DROP_ITEM),
                other => return Err(format!("{id}: unexpected on_kill outcome {other:?}")),
            };
            if let Some(exp_c) = expected.get("clamped").and_then(Value::as_i64) {
                if granted != exp_c {
                    diffs.push(format!("{id}: clamped={granted}/{exp_c}"));
                }
            }
            if let Some(exp_h) = expected.get("heldAfter").and_then(Value::as_i64) {
                let held_after = held.checked_add(granted).ok_or_else(|| format!("{id}: held+granted overflow"))?;
                if held_after != exp_h {
                    diffs.push(format!("{id}: heldAfter={held_after}/{exp_h}"));
                }
            }
        } else if let Some(chance) = inputs.get("chance").and_then(Value::as_f64) {
            let held = inputs.get("held").and_then(Value::as_i64).unwrap_or(0);
            let cap = inputs.get("cap").and_then(Value::as_i64).unwrap_or(10);
            let amount = inputs.get("amount").and_then(Value::as_i64);
            let rng_val = inputs
                .get("rng")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{id}: missing rng"))?;
            let def = make_def(make_stage(simple_drop(chance, cap, amount)));
            let ctx = make_ctx(&[(DROP_ITEM, held)]);
            let mut rolls = vec![rng_val].into_iter();
            let mut cb = || rolls.next().unwrap_or(0.0);
            let (hit, granted) = if held >= cap {
                // At cap, on_kill short-circuits to None so the drop never hits; verify both
                // short-circuit and the underlying drop_roll_passes predicate independently.
                let outcome = decl_on_kill(&def, &ctx, DROP_NPC, &mut cb);
                if !matches!(outcome, QuestOutcome::None) {
                    diffs.push(format!("{id}: expected None at cap, got {outcome:?}"));
                }
                if drop_roll_passes(rng_val, chance) != (rng_val < chance) {
                    diffs.push(format!("{id}: drop_roll_passes mismatch for rng={rng_val} chance={chance}"));
                }
                (false, 0i64)
            } else {
                match decl_on_kill(&def, &ctx, DROP_NPC, &mut cb) {
                    QuestOutcome::None => (false, 0i64),
                    QuestOutcome::ApplyStep { step, .. } => (true, gives_total(&step.gives, DROP_ITEM)),
                    other => return Err(format!("{id}: unexpected on_kill outcome {other:?}")),
                }
            };
            if let Some(exp_hit) = expected.get("hit").and_then(Value::as_bool) {
                if hit != exp_hit {
                    diffs.push(format!("{id}: hit={hit}/{exp_hit}"));
                }
            }
            if let Some(exp_g) = expected.get("granted").and_then(Value::as_i64) {
                if granted != exp_g {
                    diffs.push(format!("{id}: granted={granted}/{exp_g}"));
                }
            }
            if let Some(exp_h) = expected.get("heldAfter").and_then(Value::as_i64) {
                let held_after = held.checked_add(granted).ok_or_else(|| format!("{id}: held+granted overflow"))?;
                if held_after != exp_h {
                    diffs.push(format!("{id}: heldAfter={held_after}/{exp_h}"));
                }
            }
        } else if let Some(side_chance) = inputs.get("sideChance").and_then(Value::as_f64) {
            let rng_val = inputs
                .get("rng")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{id}: missing rng"))?;
            const SIDE_ITEM: i32 = DROP_ITEM + 50;
            let mut stage = make_stage(simple_drop(1.0, 10, Some(1)));
            stage.side_drops.push(SideDrop { item: SIDE_ITEM, chance: side_chance });
            let def = make_def(stage);
            let ctx = make_ctx(&[(DROP_ITEM, 0)]);
            let mut rolls = vec![0.0, rng_val].into_iter();
            let mut cb = || rolls.next().unwrap_or(0.0);
            let granted = match decl_on_kill(&def, &ctx, DROP_NPC, &mut cb) {
                QuestOutcome::ApplyStep { step, .. } => gives_total(&step.gives, SIDE_ITEM),
                QuestOutcome::None => 0,
                other => return Err(format!("{id}: unexpected on_kill outcome {other:?}")),
            };
            let hit = granted > 0;
            if let Some(exp_hit) = expected.get("hit").and_then(Value::as_bool) {
                if hit != exp_hit {
                    diffs.push(format!("{id}: side hit={hit}/{exp_hit}"));
                }
            }
            if let Some(exp_g) = expected.get("granted").and_then(Value::as_i64) {
                if granted != exp_g {
                    diffs.push(format!("{id}: side granted={granted}/{exp_g}"));
                }
            }
        } else if let Some(cascade_val) = inputs.get("cascade").and_then(Value::as_array) {
            let rng_val = inputs
                .get("rng")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{id}: missing rng"))?;
            let held = inputs.get("held").and_then(Value::as_i64).unwrap_or(0);
            let mut specs = Vec::with_capacity(cascade_val.len());
            let mut held_pairs = Vec::with_capacity(cascade_val.len());
            for (idx, row) in cascade_val.iter().enumerate() {
                let chance = row
                    .get("chance")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| format!("{id}: missing cascade chance"))?;
                let cap = row.get("cap").and_then(Value::as_i64);
                let offset = i32::try_from(idx).map_err(|_| format!("{id}: cascade index overflow"))?;
                let item_id = DROP_ITEM
                    .checked_add(offset)
                    .ok_or_else(|| format!("{id}: cascade item_id overflow"))?;
                specs.push(DropItemSpec { item: item_id, chance, cap });
                held_pairs.push((item_id, held));
            }
            let ctx = make_ctx(&held_pairs);
            let mut rolls = vec![rng_val; specs.len() + 1].into_iter();
            let mut cb = || rolls.next().unwrap_or(0.0);
            let (picked_spec, trace) = pick_cascade_drop(&specs, &[], &ctx, &mut cb);
            let held_after = held
                .checked_add(i64::from(picked_spec.is_some()))
                .ok_or_else(|| format!("{id}: cascade heldAfter overflow"))?;
            if let Some(exp_h) = expected.get("heldAfter").and_then(Value::as_i64) {
                if held_after != exp_h {
                    diffs.push(format!("{id}: cascade heldAfter={held_after}/{exp_h}"));
                }
            }
            if let Some(exp_results) = expected.get("results").and_then(Value::as_array) {
                let held_plus_one = held
                    .checked_add(1)
                    .ok_or_else(|| format!("{id}: cascade held+1 overflow"))?;
                let actual_results: Vec<Value> = trace
                    .into_iter()
                    .map(|(idx, st)| match st {
                        CascadeSlotOutcome::SkippedCap => serde_json::json!({
                            "index": idx, "skipped": true, "reason": "cap"
                        }),
                        CascadeSlotOutcome::MissedChance => serde_json::json!({
                            "index": idx, "hit": false
                        }),
                        CascadeSlotOutcome::Hit => serde_json::json!({
                            "index": idx, "hit": true, "heldAfter": held_plus_one
                        }),
                    })
                    .collect();
                if actual_results != *exp_results {
                    diffs.push(format!("{id}: cascade results mismatch"));
                }
            }
        } else if let Some(tr) = inputs.get("transform").and_then(Value::as_object) {
            let from_id = tr
                .get("from")
                .and_then(Value::as_i64)
                .and_then(|x| i32::try_from(x).ok())
                .ok_or_else(|| format!("{id}: invalid transform.from"))?;
            let req_count = tr
                .get("count")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("{id}: missing transform.count"))?;
            let to_id = tr
                .get("to")
                .and_then(Value::as_i64)
                .and_then(|x| i32::try_from(x).ok())
                .ok_or_else(|| format!("{id}: invalid transform.to"))?;
            let to_amount = tr.get("toAmount").and_then(Value::as_i64);
            let consume_all = tr.get("consumeAll").and_then(Value::as_bool).unwrap_or(false);
            let held_obj = inputs
                .get("held")
                .and_then(Value::as_object)
                .ok_or_else(|| format!("{id}: missing transform held map"))?;
            let mut held_map: BTreeMap<i32, i64> = BTreeMap::new();
            for (k, val) in held_obj {
                let iid = k.parse::<i32>().map_err(|_| format!("{id}: invalid held key {k}"))?;
                let amt = val.as_i64().ok_or_else(|| format!("{id}: invalid held val {val}"))?;
                held_map.insert(iid, amt);
            }
            let combined_from = held_map.get(&from_id).copied().unwrap_or(0);
            if combined_from < 1 {
                return Err(format!("{id}: transform vector needs >= 1 incoming from item"));
            }
            let pre_from = combined_from
                .checked_sub(1)
                .ok_or_else(|| format!("{id}: pre_from underflow"))?;
            let mut drop = DropDef::simple(DROP_NPC, Some(from_id), 1.0);
            drop.cap = Some(
                combined_from
                    .checked_add(10)
                    .ok_or_else(|| format!("{id}: drop cap overflow"))?,
            );
            drop.amount = Some(1);
            let mut stage = make_stage(drop);
            stage.item = Some(from_id);
            stage.transforms.push(TransformRule {
                from: from_id,
                count: req_count,
                to: to_id,
                amount: to_amount,
                consume_all,
                next: None,
            });
            let def = make_def(stage);
            let pairs: Vec<(i32, i64)> = held_map
                .iter()
                .map(|(&iid, &amt)| (iid, if iid == from_id { pre_from } else { amt }))
                .collect();
            let ctx = make_ctx(&pairs);
            let mut rolls = vec![0.0].into_iter();
            let mut cb = || rolls.next().unwrap_or(0.0);
            let mut actual_held: BTreeMap<i32, i64> = pairs.into_iter().collect();
            let mut transformed = false;
            if let QuestOutcome::ApplyStep { step, .. } = decl_on_kill(&def, &ctx, DROP_NPC, &mut cb) {
                for &(iid, n) in &step.takes {
                    let entry = actual_held.entry(iid).or_insert(0);
                    *entry = entry
                        .checked_sub(n)
                        .ok_or_else(|| format!("{id}: transform take underflow for {iid}"))?;
                }
                for &(iid, n) in &step.gives {
                    let entry = actual_held.entry(iid).or_insert(0);
                    *entry = entry
                        .checked_add(n)
                        .ok_or_else(|| format!("{id}: transform give overflow for {iid}"))?;
                    if iid == to_id && n > 0 {
                        transformed = true;
                    }
                }
            }
            if let Some(exp_en) = expected.get("enough").and_then(Value::as_bool) {
                if transformed != exp_en {
                    diffs.push(format!("{id}: transform enough={transformed}/{exp_en}"));
                }
            }
            if let Some(exp_h) = expected.get("heldAfter").and_then(Value::as_object) {
                let mut exp_map: BTreeMap<i32, i64> = BTreeMap::new();
                for (k, val) in exp_h {
                    let iid = k.parse::<i32>().map_err(|_| format!("{id}: invalid heldAfter key {k}"))?;
                    let amt = val.as_i64().ok_or_else(|| format!("{id}: invalid heldAfter val {val}"))?;
                    exp_map.insert(iid, amt);
                }
                let act_filtered: BTreeMap<i32, i64> = actual_held
                    .into_iter()
                    .filter(|(k, v)| *v != 0 || exp_map.contains_key(k))
                    .collect();
                if act_filtered != exp_map {
                    diffs.push(format!("{id}: transform heldAfter={act_filtered:?}/{exp_map:?}"));
                }
            }
        } else {
            return Err(format!("{id}: unhandled quest.declarative_drop_rules vector shape"));
        }
    }
    if executed == 0 {
        return Err("quest-declarative.json had 0 quest.declarative_drop_rules vectors".to_string());
    }
    Ok((executed, diffs))
}

fn check_q402_reward_execution(
    vid: &str,
    coins: i64,
    exp_exp: i64,
    exp_sp: i64,
    expected_items: Option<&[(i32, i64)]>,
    diffs: &mut Vec<String>,
) {
    if !(3..=6).contains(&coins) {
        diffs.push(format!("{vid}: q402_invalid_coin_count={coins}"));
        return;
    }
    let mut ctx = ScriptedContext {
        status: QuestStatus::Started,
        level: 20,
        race: 0,
        class_id: 0,
        equipped_weapon_id: 0,
        formal_cond: 0,
        npc_is_spoil: false,
        variables: BTreeMap::new(),
        item_counts: std::collections::HashMap::new(),
    };
    ctx.variables.insert("cond".to_string(), 1);
    ctx.item_counts.insert(1271, 1); // Mark of Esquire
    let take_n = usize::try_from(coins).unwrap_or(0);
    for coin_id in [1162i32, 1163, 1164, 1165, 1166, 1167].into_iter().take(take_n) {
        ctx.item_counts.insert(coin_id, 1);
    }
    let mut rng = || 0.0;
    let out = scripted::on_event(402, &ctx, "finish", &mut rng);
    let (got_exp, got_sp, got_adena, mut got_items) = extract_scripted_reward(&out);
    if got_exp != exp_exp || got_sp != exp_sp || got_adena != 0 {
        diffs.push(format!(
            "{vid}: q402_{coins}coins_reward=({got_exp},{got_sp},adena={got_adena})/({exp_exp},{exp_sp},adena=0)"
        ));
    }
    if let Some(exp_items) = expected_items {
        got_items.sort_unstable();
        let mut want = exp_items.to_vec();
        want.sort_unstable();
        if got_items != want {
            diffs.push(format!(
                "{vid}: q402_{coins}coins_items_mismatch got={got_items:?} expected={want:?}"
            ));
        }
    }
}

fn parse_expected_reward_items(vid: &str, expected: &Value) -> Result<Option<Vec<(i32, i64)>>, String> {
    if let Some(arr) = expected.get("items").and_then(Value::as_array) {
        let mut out = Vec::with_capacity(arr.len());
        for it in arr {
            let id = i32::try_from(
                it.get("id")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| format!("{vid}: item missing id"))?,
            )
            .map_err(|_| format!("{vid}: item id overflow"))?;
            let count = it
                .get("count")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("{vid}: item missing count"))?;
            out.push((id, count));
        }
        return Ok(Some(out));
    }
    if let Some(arr) = expected.get("itemIds").and_then(Value::as_array) {
        let mut out = Vec::with_capacity(arr.len());
        for raw in arr {
            let raw_id = raw
                .as_i64()
                .ok_or_else(|| format!("{vid}: itemIds entry not int: {raw}"))?;
            let id = i32::try_from(raw_id)
                .map_err(|_| format!("{vid}: itemIds entry out of i32: {raw_id}"))?;
            out.push((id, 1));
        }
        return Ok(Some(out));
    }
    Ok(None)
}

fn strip_expected_mark(
    vid: &str,
    items: Vec<(i32, i64)>,
    mark_id: i32,
    diffs: &mut Vec<String>,
) -> Vec<(i32, i64)> {
    let mark_entries: Vec<(i32, i64)> = items.iter().copied().filter(|&(id, _)| id == mark_id).collect();
    if mark_entries != [(mark_id, 1)] {
        diffs.push(format!("{vid}: mark_{mark_id}_mismatch got={mark_entries:?} expected=[({mark_id}, 1)]"));
    }
    items.into_iter().filter(|&(id, _)| id != mark_id).collect()
}

fn extract_scripted_reward(out: &scripted::ScriptedOutcome) -> (i64, i64, i64, Vec<(i32, i64)>) {
    let mut exp = 0i64;
    let mut sp = 0i64;
    let mut adena = 0i64;
    let mut items = Vec::new();
    for act in &out.actions {
        match act {
            QuestAction::RewardExpSp { exp: e, sp: s } => {
                exp = exp.saturating_add(*e);
                sp = sp.saturating_add(*s);
            }
            QuestAction::RewardAdena(a) => adena = adena.saturating_add(*a),
            QuestAction::GiveItem { item_id, amount } => items.push((*item_id, *amount)),
            _ => {}
        }
    }
    (exp, sp, adena, items)
}

fn extract_second_prof_reward(out: &second_prof::SecondProfOutcome) -> (i64, i64, i64, Vec<(i32, i64)>) {
    let mut exp = 0i64;
    let mut sp = 0i64;
    let mut items = Vec::new();
    for act in &out.actions {
        if let second_prof::SecondProfAction::HStep(st) = act {
            exp = exp.saturating_add(st.exp);
            sp = sp.saturating_add(st.sp);
            items.extend_from_slice(&st.gives);
        }
    }
    (exp, sp, 0, items)
}

fn empty_second_prof_ctx(cond: i32, npc: i32, items: &[(i32, i64)]) -> second_prof::SecondProfContext {
    let mut variables = BTreeMap::new();
    variables.insert("cond".to_string(), cond.to_string());
    let mut item_counts = std::collections::HashMap::new();
    for &(id, amt) in items {
        item_counts.insert(id, amt);
    }
    second_prof::SecondProfContext {
        status: QuestStatus::Started,
        variables,
        level: 40,
        race: 0,
        class_id: 0,
        actor_id: 1,
        actor_coords: [0, 0, 0],
        actor_mounted: false,
        equipped_weapon_id: 0,
        active_npc_talk_id: npc,
        active_npc_talk_owned: true,
        target_npc_id: npc,
        target_npc_owned: true,
        target_npc_dead: false,
        target_npc_coords: None,
        has_living_personal_spawn: false,
        has_active_summon: false,
        source_is_valid_pet: false,
        source_id: 0,
        damage: 0,
        skill_id: 0,
        spoil_valid: false,
        hatchling_valid_nearby: false,
        hatchling_control_id: 0,
        quest_adena_rate: 1.0,
        item_counts,
    }
}

fn scripted_ctx(cond: i32, items: &[(i32, i64)]) -> ScriptedContext {
    let mut variables = BTreeMap::new();
    variables.insert("cond".to_string(), cond);
    let mut item_counts = std::collections::HashMap::new();
    for &(id, amt) in items {
        item_counts.insert(id, amt);
    }
    ScriptedContext {
        status: QuestStatus::Started,
        level: 20,
        race: 0,
        class_id: 0,
        equipped_weapon_id: 0,
        formal_cond: 0,
        npc_is_spoil: false,
        variables,
        item_counts,
    }
}

fn check_reward_fields(
    vid: &str,
    expected: &Value,
    got_exp: i64,
    got_sp: i64,
    got_adena: i64,
    got_items: &[(i32, i64)],
    check_items_exact: bool,
    diffs: &mut Vec<String>,
) -> Result<(), String> {
    if let Some(exp_exp) = expected.get("exp").and_then(Value::as_i64) {
        if got_exp != exp_exp {
            diffs.push(format!("{vid}: exp={got_exp}/{exp_exp}"));
        }
    }
    if let Some(exp_sp) = expected.get("sp").and_then(Value::as_i64) {
        if got_sp != exp_sp {
            diffs.push(format!("{vid}: sp={got_sp}/{exp_sp}"));
        }
    }
    if let Some(exp_adena) = expected.get("adena").and_then(Value::as_i64) {
        if got_adena != exp_adena {
            diffs.push(format!("{vid}: adena={got_adena}/{exp_adena}"));
        }
    }
    if check_items_exact {
        if let Some(exp_items) = expected.get("items").and_then(Value::as_array) {
            let mut want: Vec<(i32, i64)> = Vec::with_capacity(exp_items.len());
            for it in exp_items {
                let id = i32::try_from(
                    it.get("id").and_then(Value::as_i64).ok_or_else(|| format!("{vid}: item missing id"))?,
                )
                .map_err(|_| format!("{vid}: item id overflow"))?;
                let count = it
                    .get("count")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| format!("{vid}: item missing count"))?;
                want.push((id, count));
            }
            want.sort_unstable();
            let mut got = got_items.to_vec();
            got.sort_unstable();
            if got != want {
                diffs.push(format!("{vid}: reward_items_mismatch got={got:?} expected={want:?}"));
            }
        }
    }
    Ok(())
}

struct EmptyNames;
impl l2_quest_core::declarative::NameLookup for EmptyNames {
    fn item_name(&self, _id: i32) -> String {
        String::new()
    }
    fn npc_name(&self, _id: i32) -> String {
        String::new()
    }
}

fn verify_authored_quest_reward(
    vid: &str,
    qid: i32,
    branch: Option<&str>,
    expected: &Value,
    diffs: &mut Vec<String>,
) -> Result<(), String> {
    let mut rng = || 0.0;
    match (qid, branch) {
        (3, _) => {
            let ctx = scripted_ctx(2, &[(1081, 1), (1082, 1), (1083, 1)]);
            let out = scripted::on_talk(3, &ctx, 7141, &mut rng);
            let (e, s, a, items) = extract_scripted_reward(&out);
            check_reward_fields(vid, expected, e, s, a, &items, true, diffs)?;
        }
        (11, _) => {
            let ctx = scripted_ctx(2, &[]);
            let out = scripted::on_event(11, &ctx, "reward", &mut rng);
            let (e, s, a, items) = extract_scripted_reward(&out);
            check_reward_fields(vid, expected, e, s, a, &items, true, diffs)?;
        }
        (213, _) => {
            let ctx = empty_second_prof_ctx(14, 7106, &[(2672, 1)]);
            let out = second_prof::on_event(213, &ctx, "handin", &EmptyNames, &mut rng);
            let (e, s, a, items) = extract_second_prof_reward(&out);
            let non_mark = strip_expected_mark(vid, items, 2673, diffs);
            check_reward_fields(vid, expected, e, s, a, &non_mark, true, diffs)?;
        }
        (215, _) => {
            let ctx = empty_second_prof_ctx(17, 7648, &[(2722, 1)]);
            let out = second_prof::on_event(215, &ctx, "handin", &EmptyNames, &mut rng);
            let (e, s, a, items) = extract_second_prof_reward(&out);
            let non_mark = strip_expected_mark(vid, items, 2721, diffs);
            check_reward_fields(vid, expected, e, s, a, &non_mark, true, diffs)?;
        }
        (216, Some("alternate")) => {
            let ctx = empty_second_prof_ctx(6, 7103, &[(3139, 7), (3122, 1)]);
            let out = second_prof::on_event(216, &ctx, "virtues", &EmptyNames, &mut rng);
            let (e, s, a, items) = extract_second_prof_reward(&out);
            let non_mark = strip_expected_mark(vid, items, 3119, diffs);
            check_reward_fields(vid, expected, e, s, a, &non_mark, true, diffs)?;
        }
        (216, _) => {
            let ctx = empty_second_prof_ctx(6, 7103, &[(3139, 7), (3122, 1)]);
            let out = second_prof::on_event(216, &ctx, "bribes", &EmptyNames, &mut rng);
            let (e, s, a, items) = extract_second_prof_reward(&out);
            let non_mark = strip_expected_mark(vid, items, 3119, diffs);
            check_reward_fields(vid, expected, e, s, a, &non_mark, true, diffs)?;
        }
        (303, _) => {
            let def = l2_quest_core::low_level_defs::definitions()
                .iter()
                .find(|d| d.id == 303)
                .ok_or_else(|| format!("{vid}: Q303 missing from low_level_defs"))?;
            let r = def.reward.as_ref().ok_or_else(|| format!("{vid}: Q303 missing RewardDef"))?;
            check_reward_fields(vid, expected, r.exp, r.sp, r.adena, &r.items, true, diffs)?;
        }
        (401, _) => {
            let ctx = scripted_ctx(5, &[(1142, 1), (1144, 20)]);
            let out = scripted::on_talk(401, &ctx, 7010, &mut rng);
            let (e, s, a, items) = extract_scripted_reward(&out);
            check_reward_fields(vid, expected, e, s, a, &items, true, diffs)?;
        }
        (402, _) => {
            let exp_exp = expected
                .get("exp")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("{vid}: missing expected.exp"))?;
            let exp_sp = expected
                .get("sp")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("{vid}: missing expected.sp"))?;
            let exp_sp_max = expected
                .get("spMax")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("{vid}: missing expected.spMax"))?;
            let exp_items = parse_expected_reward_items(vid, expected)?;
            check_q402_reward_execution(vid, 3, exp_exp, exp_sp, exp_items.as_deref(), diffs);
            check_q402_reward_execution(vid, 6, exp_exp, exp_sp_max, exp_items.as_deref(), diffs);
        }
        (1002, _) | (1003, _) => {
            let ch = forest_watch::CHAPTERS
                .iter()
                .find(|c| c.id == qid)
                .ok_or_else(|| format!("{vid}: forest_watch chapter {qid} missing"))?;
            check_reward_fields(
                vid,
                expected,
                ch.reward.exp,
                ch.reward.sp,
                ch.reward.adena,
                &[],
                true,
                diffs,
            )?;
        }
        _ => {
            return Err(format!("{vid}: unhandled quest.authored_reward_data questId={qid} branch={branch:?}"));
        }
    }
    Ok(())
}

fn dynamic_and_non_giran_bypass_ok(opcode: Option<u8>, needle: &str) -> bool {
    match needle {
        "buy" => opcode == Some(0x11),
        "deposit" => opcode == Some(0x41),
        "multisell" => opcode == Some(0xd0),
        // Outside Ziggurat (e.g. 8095) refuses unregistered players (0x0f/0x25);
        // inside exit Ziggurat (e.g. 8103) canonically allows leaving (0x28).
        "seven-signs-dungeon-teleport" => matches!(opcode, Some(0x25 | 0x0f)),
        "class" => opcode == Some(0x0f),
        _ => false,
    }
}

struct SpawnCensus {
    files_including_schema: usize,
    areas: usize,
    definitions: usize,
    instances: usize,
    missing_templates: usize,
    quest_content_defs: usize,
    chest_7989_static_spawn: bool,
    all_spawn_ids: HashSet<i32>,
}

struct SkillBindingCensus {
    files: usize,
    rows: usize,
    distinct_triples: usize,
    duplicate_triples: usize,
    unique_npcs: usize,
    unique_skills: usize,
    template_less_skill_ids: usize,
    pet_only_npc_ids: Vec<i32>,
    binding_npc_ids: HashSet<i32>,
    binding_skill_ids: HashSet<i32>,
    skill_template_ids: HashSet<i32>,
}

fn read_json_file(path: &Path) -> Result<Value, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("Failed parsing {}: {e}", path.display()))
}

fn find_vector<'a>(doc: &'a Value, rule_id: &str, vec_id: &str) -> Result<&'a Value, String> {
    let vecs = doc
        .get("vectors")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("vector file missing 'vectors' array for {rule_id}/{vec_id}"))?;
    vecs.iter()
        .find(|v| {
            v.get("ruleId").and_then(Value::as_str) == Some(rule_id)
                && v.get("id").and_then(Value::as_str) == Some(vec_id)
        })
        .ok_or_else(|| format!("missing vector {rule_id}/{vec_id}"))
}

fn expected_u64(vec: &Value, field: &str) -> Result<u64, String> {
    vec.get("expected")
        .and_then(|e| e.get(field))
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("missing expected.{field} u64"))
}

fn expected_usize(vec: &Value, field: &str) -> Result<usize, String> {
    let raw = expected_u64(vec, field)?;
    usize::try_from(raw).map_err(|_| format!("expected.{field} out of usize range: {raw}"))
}

fn u64_to_usize(val: u64) -> Result<usize, String> {
    usize::try_from(val).map_err(|_| format!("integer out of usize range: {val}"))
}

fn compute_spawn_census(data_dir: &Path, templates: &HashSet<i32>) -> Result<SpawnCensus, String> {
    let spawns_dir = data_dir.join("Npcs").join("Spawns");
    let entries = fs::read_dir(&spawns_dir)
        .map_err(|e| format!("Failed reading {}: {e}", spawns_dir.display()))?;
    let mut json_paths = Vec::new();
    let mut files_including_schema = 0usize;
    for entry in entries {
        let entry = entry
            .map_err(|e| format!("Failed reading dir entry in {}: {e}", spawns_dir.display()))?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            files_including_schema += 1;
            let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !file_name.starts_with('.') {
                json_paths.push(path);
            }
        }
    }
    json_paths.sort();

    let mut areas = 0usize;
    let mut definitions = 0usize;
    let mut instances = 0usize;
    let mut missing_templates = 0usize;
    let mut quest_content_defs = 0usize;
    let mut chest_7989_static_spawn = false;
    let mut all_spawn_ids = HashSet::new();

    for path in json_paths {
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let is_quest_content = file_name == "c4_quest_content.json";
        let val = read_json_file(&path)?;
        let arr = val
            .as_array()
            .ok_or_else(|| format!("{} must be a JSON array", path.display()))?;
        areas += arr.len();
        for terr in arr {
            let Some(spawns) = terr.get("spawns").and_then(Value::as_array) else {
                continue;
            };
            for sp in spawns {
                definitions += 1;
                if is_quest_content {
                    quest_content_defs += 1;
                }
                let self_id = json_i32(sp, "selfId")
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                all_spawn_ids.insert(self_id);
                if self_id == 7989 {
                    chest_7989_static_spawn = true;
                }
                if !templates.contains(&self_id) {
                    missing_templates += 1;
                }
                let total = match sp.get("total") {
                    Some(v) => v
                        .as_u64()
                        .ok_or_else(|| format!("{}: non-u64 spawn total", path.display()))?,
                    None => {
                        let coords_len = sp
                            .get("coords")
                            .and_then(Value::as_array)
                            .map_or(0, Vec::len);
                        u64::try_from(coords_len)
                            .map_err(|_| format!("{}: coords len overflow", path.display()))?
                    }
                };
                let total_usize = usize::try_from(total)
                    .map_err(|_| format!("{}: spawn total overflow: {total}", path.display()))?;
                instances = instances
                    .checked_add(total_usize)
                    .ok_or_else(|| format!("{}: spawn instances overflow", path.display()))?;
            }
        }
    }
    Ok(SpawnCensus {
        files_including_schema,
        areas,
        definitions,
        instances,
        missing_templates,
        quest_content_defs,
        chest_7989_static_spawn,
        all_spawn_ids,
    })
}

fn compute_skill_binding_census(
    data_dir: &Path,
    templates: &HashSet<i32>,
) -> Result<SkillBindingCensus, String> {
    let skills_dir = data_dir.join("Npcs").join("Skills");
    let entries = fs::read_dir(&skills_dir)
        .map_err(|e| format!("Failed reading {}: {e}", skills_dir.display()))?;
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry
            .map_err(|e| format!("Failed reading dir entry in {}: {e}", skills_dir.display()))?;
        let path = entry.path();
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.extension().and_then(|e| e.to_str()) == Some("json") && !file_name.starts_with('.') {
            paths.push(path);
        }
    }
    paths.sort();

    let files = paths.len();
    let mut rows = 0usize;
    let mut triples = HashSet::new();
    let mut missing_npc_ids = HashSet::new();
    let mut binding_npc_ids = HashSet::new();
    let mut binding_skill_ids = HashSet::new();
    let mut skill_template_ids = HashSet::new();

    for path in paths {
        let val = read_json_file(&path)?;
        if let Some(tpls) = val.get("templates").and_then(Value::as_array) {
            for tpl in tpls {
                if let Some(sid_val) = tpl.get("selfId") {
                    let raw = sid_val
                        .as_i64()
                        .ok_or_else(|| format!("{}: template missing integer selfId: {tpl}", path.display()))?;
                    skill_template_ids.insert(
                        i32::try_from(raw)
                            .map_err(|_| format!("{}: template selfId out of i32: {raw}", path.display()))?,
                    );
                }
            }
        }
        let Some(arr) = val
            .as_array()
            .or_else(|| val.get("rows").and_then(Value::as_array))
        else {
            continue;
        };
        for item in arr {
            // Skill template definition files (active.json / *_templates.json) use `selfId` rather than `npcId`.
            if item.get("npcId").is_none() && item.get("selfId").is_some() {
                let raw = item
                    .get("selfId")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| format!("{}: skill template missing integer selfId: {item}", path.display()))?;
                skill_template_ids.insert(
                    i32::try_from(raw)
                        .map_err(|_| format!("{}: skill template selfId out of i32: {raw}", path.display()))?,
                );
                continue;
            }
            let npc_id = item
                .get("npcId")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("{}: skill binding row missing integer npcId: {item}", path.display()))?;
            let skill_id = item
                .get("skillId")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("{}: skill binding row missing integer skillId: {item}", path.display()))?;
            let level = item
                .get("level")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("{}: skill binding row missing integer level: {item}", path.display()))?;
            let nid = i32::try_from(npc_id)
                .map_err(|_| format!("{}: npcId out of i32: {npc_id}", path.display()))?;
            let sid = i32::try_from(skill_id)
                .map_err(|_| format!("{}: skillId out of i32: {skill_id}", path.display()))?;
            rows += 1;
            triples.insert((nid, sid, level));
            binding_npc_ids.insert(nid);
            binding_skill_ids.insert(sid);
            if !templates.contains(&nid) {
                missing_npc_ids.insert(nid);
            }
        }
    }
    let template_less_skill_ids = binding_skill_ids
        .iter()
        .filter(|sid| !skill_template_ids.contains(sid))
        .count();
    let mut pet_only_npc_ids: Vec<i32> = missing_npc_ids.into_iter().collect();
    pet_only_npc_ids.sort_unstable();
    let distinct_triples = triples.len();
    let duplicate_triples = rows.saturating_sub(distinct_triples);
    Ok(SkillBindingCensus {
        files,
        rows,
        distinct_triples,
        duplicate_triples,
        unique_npcs: binding_npc_ids.len(),
        unique_skills: binding_skill_ids.len(),
        template_less_skill_ids,
        pet_only_npc_ids,
        binding_npc_ids,
        binding_skill_ids,
        skill_template_ids,
    })
}

fn compute_ai_distribution(data_dir: &Path) -> Result<(usize, BTreeMap<String, usize>), String> {
    let ai_val = read_json_file(&data_dir.join("Npcs").join("ai.json"))?;
    let map = ai_val
        .as_object()
        .ok_or_else(|| "data/Npcs/ai.json must be a JSON object".to_string())?;
    let mut dist = BTreeMap::new();
    for (k, v) in map {
        let label = v
            .as_str()
            .ok_or_else(|| format!("data/Npcs/ai.json entry '{k}' has non-string AI label: {v}"))?
            .to_string();
        *dist.entry(label).or_insert(0) += 1;
    }
    Ok((map.len(), dist))
}

fn load_pet_stat_npc_ids(data_dir: &Path) -> Result<HashSet<i32>, String> {
    let path = data_dir.join("Pets").join("c4-stats.json");
    let doc = read_json_file(&path)?;
    let rows = doc
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{}: missing 'rows' array", path.display()))?;
    let mut ids = HashSet::new();
    for val in rows {
        let raw_id = val
            .get("npcId")
            .and_then(Value::as_i64)
            .ok_or_else(|| format!("{}: row missing integer npcId: {val}", path.display()))?;
        ids.insert(
            i32::try_from(raw_id)
                .map_err(|_| format!("{}: npcId out of i32: {raw_id}", path.display()))?,
        );
    }
    Ok(ids)
}

fn audit_recipe_source_refs(
    data_dir: &Path,
    item_ids: &HashSet<i32>,
) -> Result<(usize, usize, Vec<i32>), String> {
    let rq_path = data_dir.join("Recipes").join("c4_high_grade_recipe_quests.json");
    let arr = read_json_file(&rq_path)?;
    let quests = arr
        .as_array()
        .ok_or_else(|| "c4_high_grade_recipe_quests.json must be a JSON array".to_string())?;
    let mut refs = HashSet::new();
    let push_id = |obj: &Value, out: &mut HashSet<i32>| -> Result<(), String> {
        let raw = obj
            .get("selfId")
            .and_then(Value::as_i64)
            .ok_or_else(|| format!("recipe quest ref missing integer selfId: {obj}"))?;
        let id = i32::try_from(raw).map_err(|_| format!("recipe quest selfId out of i32: {raw}"))?;
        out.insert(id);
        Ok(())
    };
    for q in quests {
        if let Some(drops) = q.get("drops").and_then(Value::as_array) {
            for d in drops {
                push_id(d, &mut refs)?;
            }
        }
        if let Some(exchanges) = q.get("exchanges").and_then(Value::as_array) {
            for ex in exchanges {
                if let Some(gives) = ex.get("give").and_then(Value::as_array) {
                    for g in gives {
                        push_id(g, &mut refs)?;
                    }
                }
                if let Some(outcomes) = ex.get("outcomes").and_then(Value::as_array) {
                    for o in outcomes {
                        if let Some(items) = o.get("items").and_then(Value::as_array) {
                            for it in items {
                                push_id(it, &mut refs)?;
                            }
                        }
                    }
                }
            }
        }
    }
    let mut missing: Vec<i32> = refs.iter().copied().filter(|id| !item_ids.contains(id)).collect();
    missing.sort_unstable();
    Ok((quests.len(), refs.len(), missing))
}

fn check_quest_npc_reward_items_resolve(
    quest_npcs_doc: &Value,
    item_ids: &HashSet<i32>,
) -> Result<(usize, usize, usize, Vec<i32>), String> {
    let npcs_len = quest_npcs_doc
        .get("npcs")
        .and_then(Value::as_array)
        .ok_or_else(|| "c4-quest-npcs.json missing 'npcs' array".to_string())?
        .len();
    let skills_len = quest_npcs_doc
        .get("skills")
        .and_then(Value::as_array)
        .ok_or_else(|| "c4-quest-npcs.json missing 'skills' array".to_string())?
        .len();
    let rewards = quest_npcs_doc
        .get("rewards")
        .and_then(Value::as_array)
        .ok_or_else(|| "c4-quest-npcs.json missing 'rewards' array".to_string())?;
    let mut missing = Vec::new();
    for entry in rewards {
        for bucket in ["spoils", "rewards"] {
            if let Some(groups) = entry.get(bucket).and_then(Value::as_array) {
                for group in groups {
                    if let Some(items) = group.get("items").and_then(Value::as_array) {
                        for it in items {
                            let raw = it
                                .get("selfId")
                                .and_then(Value::as_i64)
                                .ok_or_else(|| format!("c4-quest-npcs reward item missing selfId: {it}"))?;
                            let id = i32::try_from(raw)
                                .map_err(|_| format!("c4-quest-npcs reward selfId out of i32: {raw}"))?;
                            if !item_ids.contains(&id) {
                                missing.push(id);
                            }
                        }
                    }
                }
            }
        }
    }
    missing.sort_unstable();
    missing.dedup();
    Ok((npcs_len, skills_len, rewards.len(), missing))
}

fn load_item_ids_present(data_dir: &Path) -> Result<HashSet<i32>, String> {
    let items_dir = data_dir.join("Items");
    let mut ids = HashSet::new();
    let mut stack = vec![items_dir];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir)
            .map_err(|e| format!("Failed reading {}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry
                .map_err(|e| format!("Failed reading dir entry in {}: {e}", dir.display()))?;
            let path = entry.path();
            let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if file_name.starts_with('.') {
                continue;
            }
            let ftype = entry
                .file_type()
                .map_err(|e| format!("Failed reading file type for {}: {e}", path.display()))?;
            if ftype.is_symlink() {
                continue;
            }
            if ftype.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("json") {
                let val = read_json_file(&path)?;
                if let Some(arr) = val.as_array() {
                    for row in arr {
                        if let Some(id_val) = row.get("selfId") {
                            let raw = id_val
                                .as_i64()
                                .ok_or_else(|| format!("{}: non-integer selfId: {id_val}", path.display()))?;
                            let id32 = i32::try_from(raw)
                                .map_err(|_| format!("{}: selfId out of i32: {raw}", path.display()))?;
                            ids.insert(id32);
                        }
                    }
                }
            }
        }
    }
    Ok(ids)
}

struct StaticAuditOutcome {
    content_xref_res: Result<String, String>,
    managed_catalog_res: Result<String, String>,
    spawn_catalogue_res: Result<String, String>,
    npc_catalogue_res: Result<String, String>,
    content_audit_coverage_res: Result<String, String>,
    total_spawn_defs: usize,
    total_spawn_missing: usize,
}

fn emit_deferred_static_failure(
    ctx: &mut OracleCtx,
    audits: StaticAuditOutcome,
    reason: &str,
) {
    for (id, rule, res) in [
        (
            "town_npcs::content_cross_reference_gap",
            "content.cross_reference_integrity",
            audits.content_xref_res,
        ),
        (
            "town_npcs::managed_spawns_gap",
            "spawn.managed_spawns",
            audits.managed_catalog_res,
        ),
        (
            "town_npcs::spawn_catalogue_full_gap",
            "npc.spawn_catalogue_integrity",
            audits.spawn_catalogue_res,
        ),
        (
            "town_npcs::npc_catalogue_audit",
            "npc.ai_type_assignment",
            audits.npc_catalogue_res,
        ),
    ] {
        match res {
            Ok(cat) => ctx.fail(
                id,
                GROUP,
                None,
                Some(rule),
                "Live verification blocked before probe completed",
                Some(format!("{reason}; catalog={cat}")),
            ),
            Err(cat_err) => ctx.fail(
                id,
                GROUP,
                None,
                Some(rule),
                "Static audit and live verification both failed before probe completed",
                Some(format!("{reason}; catalog_err={cat_err}")),
            ),
        }
    }
}

fn emit_early_exit_failures(
    ctx: &mut OracleCtx,
    static_audits: Option<StaticAuditOutcome>,
    reason: &str,
) {
    match static_audits {
        Some(audits) => {
            let cov_note = match &audits.content_audit_coverage_res {
                Ok(msg) => format!("catalog={msg}"),
                Err(err) => format!("catalog_err={err}"),
            };
            let spawn_note = format!(
                "spawn_defs={}, spawn_missing={}",
                audits.total_spawn_defs, audits.total_spawn_missing
            );
            emit_deferred_static_failure(ctx, audits, reason);
            for (cid, rule, extra) in [
                ("town_npcs::content_cross_reference_integrity", "content.cross_reference_integrity", spawn_note.as_str()),
                ("town_npcs::npc_spawn_catalogue_audit", "npc.spawn_catalogue_integrity", spawn_note.as_str()),
                ("town_npcs::content_audit_coverage", "content.audit_coverage", cov_note.as_str()),
            ] {
                ctx.fail(
                    cid,
                    GROUP,
                    None,
                    Some(rule),
                    "Live E2E catalog verification blocked before Step E2",
                    Some(format!("{reason}; {extra}")),
                );
            }
        }
        None => {
            for (cid, rule) in [
                ("town_npcs::content_cross_reference_integrity", "content.cross_reference_integrity"),
                ("town_npcs::npc_spawn_catalogue_audit", "npc.spawn_catalogue_integrity"),
                ("town_npcs::content_audit_coverage", "content.audit_coverage"),
            ] {
                ctx.fail(
                    cid,
                    GROUP,
                    None,
                    Some(rule),
                    "Live E2E catalog verification blocked before Step E2",
                    Some(reason.to_string()),
                );
            }
        }
    }
}

fn epoch_offset_for_utc_cycle_ms(target_in_cycle_ms: i64) -> Result<i64, String> {
    const GAME_CYCLE_MS: i64 = 4 * 60 * 60 * 1000;
    let now_u128 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| format!("system clock before UNIX_EPOCH: {e}"))?
        .as_millis();
    let now_ms = i64::try_from(now_u128)
        .map_err(|_| format!("system clock ms out of i64 range: {now_u128}"))?;
    let in_cycle = now_ms.rem_euclid(GAME_CYCLE_MS);
    Ok(target_in_cycle_ms - in_cycle)
}

fn count_static_coords_within(
    data_dir: &Path,
    target_id: i32,
    cx: i32,
    cy: i32,
    radius: f64,
) -> Result<usize, String> {
    let spawns_dir = data_dir.join("Npcs").join("Spawns");
    let entries = fs::read_dir(&spawns_dir)
        .map_err(|e| format!("Failed reading {}: {e}", spawns_dir.display()))?;
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|e| format!("Failed reading dir entry in {}: {e}", spawns_dir.display()))?
            .path();
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if file_name.ends_with(".json") && !file_name.starts_with('.') {
            paths.push(path);
        }
    }
    paths.sort();
    let mut count = 0usize;
    for path in paths {
        let val = read_json_file(&path)?;
        let Some(areas) = val.as_array() else {
            continue;
        };
        for area in areas {
            let Some(spawns) = area.get("spawns").and_then(Value::as_array) else {
                continue;
            };
            for sp in spawns {
                if sp.get("selfId").and_then(Value::as_i64) != Some(i64::from(target_id)) {
                    continue;
                }
                if sp.get("period").and_then(Value::as_str).unwrap_or("always") != "always" {
                    continue;
                }
                let Some(coords) = sp.get("coords").and_then(Value::as_array) else {
                    continue;
                };
                for c in coords {
                    let x = json_i32(c, "locX")?;
                    let y = json_i32(c, "locY")?;
                    if dist_2d(x, y, cx, cy) <= radius {
                        count += 1;
                    }
                }
            }
        }
    }
    Ok(count)
}

fn count_static_territory_bounds_within(
    data_dir: &Path,
    target_id: i32,
    cx: i32,
    cy: i32,
    radius: f64,
) -> Result<(usize, usize), String> {
    let spawns_dir = data_dir.join("Npcs").join("Spawns");
    let entries = fs::read_dir(&spawns_dir)
        .map_err(|e| format!("Failed reading {}: {e}", spawns_dir.display()))?;
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|e| format!("Failed reading dir entry in {}: {e}", spawns_dir.display()))?
            .path();
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if file_name.ends_with(".json") && !file_name.starts_with('.') {
            paths.push(path);
        }
    }
    paths.sort();
    let mut min_inside = 0usize;
    let mut max_overlap = 0usize;
    for path in paths {
        let val = read_json_file(&path)?;
        let Some(areas) = val.as_array() else {
            continue;
        };
        for area in areas {
            let Some(bounds) = area.get("bounds").and_then(Value::as_array) else {
                continue;
            };
            if bounds.is_empty() {
                continue;
            }
            let Some(spawns) = area.get("spawns").and_then(Value::as_array) else {
                continue;
            };
            let mut any_in = false;
            let mut all_in = true;
            for pt in bounds {
                let x = json_i32(pt, "locX")?;
                let y = json_i32(pt, "locY")?;
                let inside = dist_2d(x, y, cx, cy) <= radius;
                any_in |= inside;
                all_in &= inside;
            }
            if !any_in {
                continue;
            }
            for sp in spawns {
                if sp.get("selfId").and_then(Value::as_i64) != Some(i64::from(target_id)) {
                    continue;
                }
                if sp.get("period").and_then(Value::as_str).unwrap_or("always") != "always" {
                    continue;
                }
                let coords_len = sp.get("coords").and_then(Value::as_array).map_or(0, Vec::len);
                if coords_len > 0 {
                    continue;
                }
                let total = sp
                    .get("total")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| format!("{}: territory spawn {target_id} missing total", path.display()))?;
                let total_u = u64_to_usize(total)?;
                max_overlap += total_u;
                if all_in {
                    min_inside += total_u;
                }
            }
        }
    }
    Ok((min_inside, max_overlap))
}

fn reopen_admin_panel(client: &mut C4WireClient, timeout: Duration) -> Result<(), String> {
    let seq = client.next_seq();
    client.say(".admin", 0, None)?;
    let html_pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("reopen .admin missing NpcHtmlMessage (0x0f): {e}"))?;
    client
        .wait_packet(html_pkt.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| format!("reopen .admin missing ActionFailed (0x25) barrier: {e}"))?;
    Ok(())
}

fn wait_for_day_night_state(
    client: &mut C4WireClient,
    expected_night: bool,
    timeout: Duration,
) -> Result<bool, String> {
    let target_op = if expected_night { 0x1d } else { 0x1c };
    let opp_op = if expected_night { 0x1c } else { 0x1d };
    let latest = |c: &C4WireClient| -> Option<bool> {
        let mut state = None;
        for p in c.packets_from(0) {
            if p.opcode == Some(0x1c) {
                state = Some(false);
            } else if p.opcode == Some(0x1d) {
                state = Some(true);
            }
        }
        state
    };
    if latest(client) == Some(expected_night) {
        return Ok(expected_night);
    }
    let seq = client.next_seq();
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(target_op))
        .map_err(|e| {
            format!(
                "timed out waiting for {} (0x{target_op:02x}); last_night={:?}, opp=0x{opp_op:02x}: {e}",
                if expected_night { "SunSet" } else { "SunRise" },
                latest(client)
            )
        })?;
    Ok(expected_night)
}

fn probe_day_night_period_at_anchor(
    client: &mut C4WireClient,
    expected_night: bool,
    timeout: Duration,
) -> Result<(bool, bool, bool), String> {
    let latest = |c: &C4WireClient| -> Option<bool> {
        let mut state = None;
        for p in c.packets_from(0) {
            if p.opcode == Some(0x1c) {
                state = Some(false);
            } else if p.opcode == Some(0x1d) {
                state = Some(true);
            }
        }
        state
    };
    wait_for_day_night_state(client, expected_night, timeout)?;
    // Anchor (51100, -54000, -3150) keeps always-spawned 8522 (1110u), night-only 1551
    // (379..1983u), and day-only 1565 (1085..1349u) all inside the 2000u AoI radius.
    let mut last_err = String::new();
    for attempt in 0..2 {
        let seq_dn = teleport_and_sync_aoi(client, 51_100, -54_000, -3_150, timeout)?;
        let observed = latest(client).unwrap_or(expected_night);
        if observed != expected_night {
            last_err = format!(
                "day/night mismatch attempt={attempt} expected_night={expected_night} observed_night={observed}"
            );
            wait_for_day_night_state(client, expected_night, timeout)?;
            continue;
        }
        let (mut saw_8522, mut saw_1551, mut saw_1565) = (false, false, false);
        for p in client.packets_from(seq_dn) {
            if p.opcode == Some(0x16) {
                let npc = decode_npc_info_header(&p.body)
                    .map_err(|e| format!("malformed NpcInfo (0x16) at day/night anchor: {e:?}"))?;
                match npc.template_id {
                    8522 => saw_8522 = true,
                    1551 => saw_1551 = true,
                    1565 => saw_1565 = true,
                    _ => {}
                }
            }
        }
        return Ok((saw_8522, saw_1551, saw_1565));
    }
    Err(last_err)
}

fn read_npc_max_hp(
    client: &mut C4WireClient,
    npc: &crate::wire_client::NpcInfoHeader,
    timeout: Duration,
) -> Result<u32, String> {
    let seq_sel = client.next_seq();
    client.action(npc.object_id, npc.x, npc.y, npc.z, false)?;
    let pkt = client
        .wait_packet(seq_sel, timeout, |p| {
            p.opcode == Some(0x0e)
                && crate::wire_client::decode_status_update(&p.body)
                    .is_ok_and(|su| su.object_id == npc.object_id && su.attrs.iter().any(|&(id, _)| id == 0x0a))
        })
        .map_err(|e| format!("wait StatusUpdate (0x0e) for npc {} (obj {}): {e}", npc.template_id, npc.object_id))?;
    let su = crate::wire_client::decode_status_update(&pkt.body)
        .map_err(|e| format!("decode StatusUpdate (0x0e): {e:?}"))?;
    su.attrs
        .iter()
        .find_map(|&(id, val)| (id == 0x0a).then_some(val))
        .ok_or_else(|| format!("StatusUpdate missing MAX_HP (0x0a) for npc {}", npc.template_id))
}

fn audit_static_town_and_quest_vectors(
    config: &OracleConfig,
    templates: &HashSet<i32>,
    spawns: &[SpawnEntry],
) -> (StaticAuditOutcome, Result<String, String>, Result<String, String>) {
    let vectors_dir = config.repo_root.join("verification").join("c4").join("oracle-vectors");
    let spawn_census = compute_spawn_census(&config.data_dir, templates);
    let skill_census = compute_skill_binding_census(&config.data_dir, templates);
    let ai_census = compute_ai_distribution(&config.data_dir);
    let items_res = load_item_ids_present(&config.data_dir);

    // 1. content.audit_coverage (static result returned and paired with live E2E checks in run())
    let content_audit_coverage_res: Result<String, String> = match (
        read_json_file(&vectors_dir.join("content-audit.json"))
            .and_then(|d| find_vector(&d, "content.audit_coverage", "coverage-metrics").cloned()),
        &spawn_census,
        &skill_census,
    ) {
        (Ok(vec), Ok(sp), Ok(sk)) => (|| -> Result<String, String> {
            let exp_defs = expected_usize(&vec, "spawnDefsReferentialAudit")?;
            let exp_sk_rows = expected_usize(&vec, "skillBindingsCountDuplicateTemplateAudit")?;
            let gb_raw = vec
                .get("expected")
                .and_then(|e| e.get("affectedIdsAudited"))
                .and_then(|a| a.get("grandBoss"))
                .and_then(Value::as_u64)
                .ok_or_else(|| "missing expected.affectedIdsAudited.grandBoss".to_string())?;
            let exp_gb = u64_to_usize(gb_raw)?;
            let gb_doc = read_json_file(&config.data_dir.join("RaidBoss").join("c4_grand_bosses.json"))?;
            let gb_count = gb_doc
                .get("npcs")
                .and_then(Value::as_array)
                .ok_or_else(|| "c4_grand_bosses.json missing 'npcs' array".to_string())?
                .len();
            check_coverage_thresholds(sp.definitions, exp_defs, sk.rows, exp_sk_rows, gb_count, exp_gb)?;
            if exp_defs > 0 && check_coverage_thresholds(exp_defs - 1, exp_defs, sk.rows, exp_sk_rows, gb_count, exp_gb).is_ok() {
                return Err("coverage negative control failed for spawn_defs".to_string());
            }
            if exp_sk_rows > 0 && check_coverage_thresholds(sp.definitions, exp_defs, exp_sk_rows - 1, exp_sk_rows, gb_count, exp_gb).is_ok() {
                return Err("coverage negative control failed for skill_rows".to_string());
            }
            if exp_gb > 0 && check_coverage_thresholds(sp.definitions, exp_defs, sk.rows, exp_sk_rows, exp_gb - 1, exp_gb).is_ok() {
                return Err("coverage negative control failed for grand_boss".to_string());
            }
            Ok(format!(
                "spawn_defs={}/{exp_defs}, skill_rows={}/{exp_sk_rows}, grand_boss={gb_count}/{exp_gb}",
                sp.definitions, sk.rows
            ))
        })(),
        (Err(e), _, _) => Err(format!("Failed reading content-audit.json coverage vector: {e}")),
        (_, Err(e), _) | (_, _, Err(e)) => Err(format!("Failed computing content audit census from data/: {e}")),
    };

    // 2. content.cross_reference_integrity (incl. recipeSourceRefs; live admin-give-item verified in run())
    let content_xref_res: Result<String, String> = match (
        read_json_file(&vectors_dir.join("content-audit.json"))
            .and_then(|d| find_vector(&d, "content.cross_reference_integrity", "audit-summary").cloned()),
        &items_res,
    ) {
        (Ok(vec), Ok(item_ids)) => {
            let check_res = (|| -> Result<String, String> {
                let rsr = vec
                    .get("expected")
                    .and_then(|e| e.get("recipeSourceRefs"))
                    .ok_or_else(|| "missing expected.recipeSourceRefs object".to_string())?;
                let exp_total = u64_to_usize(
                    rsr.get("total")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| "missing expected.recipeSourceRefs.total".to_string())?,
                )?;
                let exp_resolved = u64_to_usize(
                    rsr.get("resolved")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| "missing expected.recipeSourceRefs.resolved".to_string())?,
                )?;
                let exp_missing = u64_to_usize(
                    rsr.get("missing")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| "missing expected.recipeSourceRefs.missing".to_string())?,
                )?;
                let vec_missing_arr = rsr
                    .get("missingIds")
                    .and_then(Value::as_array)
                    .ok_or_else(|| "missing expected.recipeSourceRefs.missingIds array".to_string())?;
                let mut vec_missing_ids = Vec::with_capacity(vec_missing_arr.len());
                for v in vec_missing_arr {
                    let raw = v
                        .as_i64()
                        .ok_or_else(|| format!("non-integer recipeSourceRefs missingId: {v}"))?;
                    vec_missing_ids.push(
                        i32::try_from(raw)
                            .map_err(|_| format!("recipeSourceRefs missingId out of i32: {raw}"))?,
                    );
                }
                if exp_total == 0 {
                    return Err("expected.recipeSourceRefs.total must be > 0".to_string());
                }
                let (_quests, actual_total, actual_missing) =
                    audit_recipe_source_refs(&config.data_dir, item_ids)?;
                let actual_resolved = actual_total.saturating_sub(actual_missing.len());
                if actual_total != exp_total
                    || actual_resolved != exp_resolved
                    || actual_missing.len() != exp_missing
                    || !actual_missing.is_empty()
                    || !vec_missing_ids.is_empty()
                {
                    return Err(format!(
                        "actual=({actual_resolved}/{actual_total}, missing={}) expected=({exp_resolved}/{exp_total}, missing={exp_missing}) sample={:?}",
                        actual_missing.len(),
                        &actual_missing[..actual_missing.len().min(10)]
                    ));
                }
                Ok(format!(
                    "resolved={actual_resolved}/{actual_total} data_items={}",
                    item_ids.len()
                ))
            })();
            check_res
        }
        (Err(e), _) => Err(format!("Failed running cross-reference integrity audit: {e}")),
        (_, Err(e)) => Err(format!(
            "Failed loading data/Items for cross-reference integrity audit: {e}"
        )),
    };

    // 3. spawn.managed_spawns (catalog + referential integrity; live seal-gating checked in run())
    let managed_catalog_res: Result<String, String> = match read_json_file(&vectors_dir.join("spawn-respawn.json"))
        .and_then(|d| find_vector(&d, "spawn.managed_spawns", "special-groups-audit").cloned())
    {
        Ok(vec) => {
            let gb = read_json_file(&config.data_dir.join("RaidBoss").join("c4_grand_bosses.json"));
            let gl = read_json_file(&config.data_dir.join("Npcs").join("c4_group_leader_minions.json"));
            let rm = read_json_file(&config.data_dir.join("Npcs").join("c4_raid_boss_minions.json"));
            let gl_cfg = read_json_file(&config.data_dir.join("Npcs").join("Minions").join("c4_group_leaders.json"));
            let rm_cfg = read_json_file(&config.data_dir.join("Npcs").join("Minions").join("c4_raid_bosses.json"));
            match (gb, gl, rm, gl_cfg, rm_cfg) {
                (Ok(gbv), Ok(glv), Ok(rmv), Ok(gl_cfg_v), Ok(rm_cfg_v)) => {
                    (|| -> Result<String, String> {
                        let minions = gbv
                            .get("minions")
                            .and_then(Value::as_array)
                            .ok_or_else(|| "c4_grand_bosses.json missing 'minions' array".to_string())?;
                        let ambient = gbv
                            .get("ambientSpawns")
                            .and_then(Value::as_array)
                            .ok_or_else(|| "c4_grand_bosses.json missing 'ambientSpawns' array".to_string())?;
                        let gl_arr = glv
                            .as_array()
                            .ok_or_else(|| "c4_group_leader_minions.json must be a JSON array".to_string())?;
                        let rm_arr = rmv
                            .as_array()
                            .ok_or_else(|| "c4_raid_boss_minions.json must be a JSON array".to_string())?;
                        let gl_cfg_arr = gl_cfg_v
                            .as_array()
                            .ok_or_else(|| "Minions/c4_group_leaders.json must be a JSON array".to_string())?;
                        let rm_cfg_arr = rm_cfg_v
                            .as_array()
                            .ok_or_else(|| "Minions/c4_raid_bosses.json must be a JSON array".to_string())?;

                        let exp_minions = expected_usize(&vec, "grandBossMinions")?;
                        let exp_ambient = expected_usize(&vec, "ambientSpawns")?;
                        let exp_gl = expected_usize(&vec, "groupLeaderMinionTemplates")?;
                        let exp_rm = expected_usize(&vec, "raidBossMinionTemplates")?;
                        let seal_arr = vec
                            .get("expected")
                            .and_then(|e| e.get("sealManagedSpawnIds"))
                            .and_then(Value::as_array)
                            .ok_or_else(|| "missing expected.sealManagedSpawnIds array".to_string())?;
                        let mut diffs = Vec::new();
                        if minions.len() != exp_minions {
                            diffs.push(format!("gb_minions={}/{exp_minions}", minions.len()));
                        }
                        if ambient.len() != exp_ambient {
                            diffs.push(format!("ambient={}/{exp_ambient}", ambient.len()));
                        }
                        if gl_arr.len() != exp_gl {
                            diffs.push(format!("gl={}/{exp_gl}", gl_arr.len()));
                        }
                        if rm_arr.len() != exp_rm {
                            diffs.push(format!("rm={}/{exp_rm}", rm_arr.len()));
                        }
                        for v in seal_arr {
                            let raw_id = v
                                .as_i64()
                                .ok_or_else(|| format!("non-integer sealManagedSpawnIds entry: {v}"))?;
                            let id = i32::try_from(raw_id)
                                .map_err(|_| format!("sealManagedSpawnIds out of i32: {raw_id}"))?;
                            if !templates.contains(&id) {
                                diffs.push(format!("missing_seal_tpl={id}"));
                            }
                        }
                        let mut known_minion_ids: HashSet<i32> = templates.clone();
                        for (label, arr) in [("gl", gl_arr), ("rm", rm_arr)] {
                            for entry in arr {
                                let id = json_i32(entry, "selfId")
                                    .map_err(|e| format!("{label} minion entry: {e}"))?;
                                known_minion_ids.insert(id);
                            }
                        }
                        for entry in minions {
                            let mid = json_i32(entry, "minionId")
                                .map_err(|e| format!("gb minion entry: {e}"))?;
                            if !known_minion_ids.contains(&mid) {
                                diffs.push(format!("unresolved_gb_minion={mid}"));
                            }
                        }
                        for entry in ambient {
                            let sid = json_i32(entry, "selfId")
                                .map_err(|e| format!("gb ambient entry: {e}"))?;
                            if !known_minion_ids.contains(&sid) {
                                diffs.push(format!("unresolved_gb_ambient={sid}"));
                            }
                        }
                        let audit_doc = read_json_file(&vectors_dir.join("npc-content-audit.json"))?;
                        let aff_vec = find_vector(&audit_doc, "npc.raid_entity_balance", "affected-templates")?;
                        let allowed_arr = aff_vec
                            .get("expected")
                            .and_then(|e| e.get("unresolvedMinionIds"))
                            .and_then(Value::as_array)
                            .ok_or_else(|| "npc.raid_entity_balance affected-templates missing expected.unresolvedMinionIds".to_string())?;
                        let mut allowed_unresolved_minions = HashSet::new();
                        for v in allowed_arr {
                            let n = v
                                .as_i64()
                                .ok_or_else(|| format!("unresolvedMinionIds contains non-integer: {v}"))?;
                            let id = i32::try_from(n)
                                .map_err(|_| format!("unresolvedMinionIds value out of i32: {n}"))?;
                            allowed_unresolved_minions.insert(id);
                        }
                        // `npc.raid_entity_balance` covers raid-boss + grand-boss minions (`rm_cfg` / `gb`,
                        // currently zero unresolved IDs). Group-leader table `c4_group_leaders.json` (`gl_cfg`)
                        // has one legacy unresolved Imperial Tomb minion template ID (`1437`, boss `1434`).
                        const LEGACY_UNRESOLVED_GROUP_LEADER_MINIONS: &[i32] = &[1437];
                        for (label, cfg_arr, allow_legacy_gl) in [
                            ("gl_cfg", gl_cfg_arr, true),
                            ("rm_cfg", rm_cfg_arr, false),
                        ] {
                            for entry in cfg_arr {
                                let boss_id = json_i32(entry, "bossId")
                                    .map_err(|e| format!("{label} entry: {e}"))?;
                                let minion_id = json_i32(entry, "minionId")
                                    .map_err(|e| format!("{label} entry: {e}"))?;
                                if !templates.contains(&boss_id) {
                                    diffs.push(format!("{label}_unresolved_boss={boss_id}"));
                                }
                                let allowed_gl_legacy = allow_legacy_gl
                                    && LEGACY_UNRESOLVED_GROUP_LEADER_MINIONS.contains(&minion_id);
                                if !known_minion_ids.contains(&minion_id)
                                    && !allowed_unresolved_minions.contains(&minion_id)
                                    && !allowed_gl_legacy
                                {
                                    diffs.push(format!("{label}_unresolved_minion={minion_id}"));
                                }
                            }
                        }
                        if diffs.is_empty() {
                            Ok(format!(
                                "gb_minions={} ambient={} gl={} rm={} gl_cfg={} rm_cfg={} seal_tpls={}",
                                minions.len(),
                                ambient.len(),
                                gl_arr.len(),
                                rm_arr.len(),
                                gl_cfg_arr.len(),
                                rm_cfg_arr.len(),
                                seal_arr.len()
                            ))
                        } else {
                            Err(diffs.join(", "))
                        }
                    })()
                }
                (g, l, r, gc, rc) => Err(format!(
                    "Failed loading managed spawn catalog files: gb={:?} gl={:?} rm={:?} gl_cfg={:?} rm_cfg={:?}",
                    g.err(),
                    l.err(),
                    r.err(),
                    gc.err(),
                    rc.err()
                )),
            }
        }
        Err(e) => Err(format!("Failed reading spawn.managed_spawns vector: {e}")),
    };

    // 4. npc.quest_npc_availability (static closure verified here; live E2E runs after server boot)
    let _ = spawns;
    let qavail_static_res: Result<String, String> = (|| {
        let doc = read_json_file(&vectors_dir.join("npc-content-audit.json"))?;
        let vec = find_vector(&doc, "npc.quest_npc_availability", "disabled-reason-closure")?;
        let still = vec
            .get("expected")
            .and_then(|e| e.get("stillMissing"))
            .and_then(Value::as_object)
            .ok_or_else(|| "missing expected.stillMissing object".to_string())?;
        if !still.is_empty() {
            return Err(format!("expected.stillMissing must be empty, got {still:?}"));
        }
        let all_spawn_ids = &spawn_census
            .as_ref()
            .map_err(|e| format!("failed loading full spawn census for quest_npc_availability: {e}"))?
            .all_spawn_ids;
        let mut total_refs = 0usize;
        let mut missing_npcs = Vec::new();
        let mut missing_spawns = Vec::new();
        for qid in [11, 12, 13, 14, 15, 16, 17, 18, 19, 31, 32, 33, 35, 37, 38, 39] {
            let meta = scripted::meta(qid)
                .ok_or_else(|| format!("missing scripted meta for re-enabled Q{qid}"))?;
            for &id in meta.npcs.iter().chain(meta.kill_npcs.iter()) {
                total_refs += 1;
                if !templates.contains(&id) {
                    missing_npcs.push(format!("q{qid}:{id}"));
                }
                if !all_spawn_ids.contains(&id) {
                    missing_spawns.push(format!("q{qid}:{id}"));
                }
            }
        }
        let live_vec = find_vector(&doc, "npc.quest_npc_availability", "live-quest-npc-closure")?;
        let exp_live_quests = expected_usize(live_vec, "checkedQuests")?;
        let exp_live_refs = expected_usize(live_vec, "expectedRefs")?;
        let exp_tpl_missing = expected_usize(live_vec, "templatesMissing")?;
        let exp_sp_missing = expected_usize(live_vec, "spawnsMissing")?;
        let live_msg = verify_live_quest_npc_closure(
            &templates,
            all_spawn_ids,
            exp_live_quests,
            exp_live_refs,
            exp_tpl_missing,
            exp_sp_missing,
        )?;
        if !missing_npcs.is_empty() || !missing_spawns.is_empty() {
            return Err(format!(
                "missing_templates={}/{total_refs} {:?}; missing_spawns={}/{total_refs} {:?}",
                missing_npcs.len(),
                missing_npcs.iter().take(12).cloned().collect::<Vec<_>>(),
                missing_spawns.len(),
                missing_spawns.iter().take(12).cloned().collect::<Vec<_>>(),
            ));
        }
        Ok(format!(
            "disabled-reason-closure {total_refs}/{total_refs} templates & static spawns present; {live_msg}"
        ))
    })();

    // 5. npc.spawn_catalogue_integrity (exact census counts; live multi-file & day/night verified in run())
    let spawn_catalogue_res: Result<String, String> = match (
        read_json_file(&vectors_dir.join("npc-content-audit.json"))
            .and_then(|d| find_vector(&d, "npc.spawn_catalogue_integrity", "spawn-census").cloned()),
        &spawn_census,
    ) {
        (Ok(vec), Ok(sp)) => {
            let exp_res = (|| -> Result<(usize, usize, usize, usize, usize), String> {
                Ok((
                    expected_usize(&vec, "files")?,
                    expected_usize(&vec, "areas")?,
                    expected_usize(&vec, "definitions")?,
                    expected_usize(&vec, "instances")?,
                    expected_usize(&vec, "missingTemplates")?,
                ))
            })();
            match exp_res {
                Err(e) => Err(format!(
                    "Invalid spawn-census vector fields in npc-content-audit.json: {e}"
                )),
                Ok((exp_files, exp_areas, exp_defs, exp_inst, exp_miss)) => {
                    if sp.files_including_schema >= exp_files
                        && sp.areas >= exp_areas
                        && sp.definitions >= exp_defs
                        && sp.instances >= exp_inst
                        && sp.missing_templates == 0
                        && exp_miss == 0
                    {
                        Ok(format!(
                            "files={} areas={} defs={} instances={} missing={}",
                            sp.files_including_schema, sp.areas, sp.definitions, sp.instances, sp.missing_templates
                        ))
                    } else {
                        Err(format!(
                            "files={}/{exp_files} areas={}/{exp_areas} defs={}/{exp_defs} instances={}/{exp_inst} missing={}/{exp_miss}",
                            sp.files_including_schema, sp.areas, sp.definitions, sp.instances, sp.missing_templates
                        ))
                    }
                }
            }
        }
        (Err(e), _) => Err(format!("Failed reading npc.spawn_catalogue_integrity vector: {e}")),
        (_, Err(e)) => Err(format!("Failed computing full spawn census from data/Npcs/Spawns: {e}")),
    };

    // 7. npc.ai_type_assignment + npc.skill_binding_integrity + npc.skill_catalogue_composition + npc.template_precedence
    let audit_doc_res = read_json_file(&vectors_dir.join("npc-content-audit.json"));
    let pet_stat_ids_res = load_pet_stat_npc_ids(&config.data_dir);
    let catalogue_err: Option<String> = match (
        &audit_doc_res,
        &ai_census,
        &skill_census,
        &pet_stat_ids_res,
    ) {
        (Err(e), _, _, _) => Some(format!("npc-content-audit.json load error: {e}")),
        (_, Err(e), _, _) => Some(format!("ai.json census error: {e}")),
        (_, _, Err(e), _) => Some(format!("skill binding census error: {e}")),
        (_, _, _, Err(e)) => Some(format!("c4-stats.json load error: {e}")),
        (Ok(audit_doc), Ok((ai_total, ai_dist)), Ok(sk), Ok(pet_stat_ids)) => {
            let check_res = (|| -> Result<Vec<String>, String> {
                let ai_vec = find_vector(audit_doc, "npc.ai_type_assignment", "ai-census")?;
                let sk_vec = find_vector(audit_doc, "npc.skill_binding_integrity", "binding-census")?;
                let prec_vec = find_vector(audit_doc, "npc.template_precedence", "precedence-census")?;
                let comp_vec = find_vector(audit_doc, "npc.skill_catalogue_composition", "source-composition")?;

                let mut diffs = Vec::new();
                // AI distribution (scan unexpected keys unconditionally)
                let exp_ai = expected_usize(ai_vec, "entries")?;
                if *ai_total < exp_ai {
                    diffs.push(format!("ai_entries={ai_total}/{exp_ai}"));
                }
                let exp_dist = ai_vec
                    .get("expected")
                    .and_then(|e| e.get("distribution"))
                    .and_then(Value::as_object)
                    .ok_or_else(|| "missing expected.distribution object".to_string())?;
                for k in ai_dist.keys() {
                    if !exp_dist.contains_key(k) {
                        diffs.push(format!("ai_unexpected_key:{k}={}", ai_dist[k]));
                    }
                }
                for (k, v) in exp_dist {
                    let want = v
                        .as_u64()
                        .ok_or_else(|| format!("non-u64 dist {k}"))
                        .and_then(u64_to_usize)?;
                    let got = ai_dist.get(k).copied().unwrap_or(0);
                    if got < want {
                        diffs.push(format!("ai_{k}={got}/{want}"));
                    }
                }

                // Skill binding integrity (incl. unique npcs & skills)
                let pet_arr = sk_vec
                    .get("expected")
                    .and_then(|e| e.get("petOnlyNpcIds"))
                    .and_then(Value::as_array)
                    .ok_or_else(|| "missing expected.petOnlyNpcIds array".to_string())?;
                let mut exp_pet = Vec::with_capacity(pet_arr.len());
                for v in pet_arr {
                    let raw = v
                        .as_i64()
                        .ok_or_else(|| format!("non-integer petOnlyNpcIds entry: {v}"))?;
                    exp_pet.push(i32::try_from(raw).map_err(|_| format!("petOnlyNpcIds out of i32: {raw}"))?);
                }
                exp_pet.sort_unstable();
                for (label, got, exp_field) in [
                    ("sk_files", sk.files, "files"),
                    ("sk_rows", sk.rows, "rows"),
                    ("sk_distinct", sk.distinct_triples, "distinctTriples"),
                    ("sk_npcs", sk.unique_npcs, "npcs"),
                    ("sk_skills", sk.unique_skills, "skills"),
                ] {
                    let want = expected_usize(sk_vec, exp_field)?;
                    if got < want {
                        diffs.push(format!("{label}={got}/{want}"));
                    }
                }
                let want_dupes = expected_usize(sk_vec, "duplicateTriples")?;
                if sk.duplicate_triples > want_dupes {
                    diffs.push(format!("sk_dupes={}/{want_dupes}", sk.duplicate_triples));
                }
                let want_tpl_less = expected_usize(sk_vec, "npcTemplateLessSkillIds")?;
                if sk.template_less_skill_ids > want_tpl_less {
                    diffs.push(format!("sk_template_less={}/{want_tpl_less}", sk.template_less_skill_ids));
                }
                if sk.pet_only_npc_ids != exp_pet {
                    diffs.push(format!("pet_only={:?}/{exp_pet:?}", sk.pet_only_npc_ids));
                }

                // Template precedence (unique IDs + service NPCs 8126/90001/90002)
                let exp_unique_tpl = expected_usize(prec_vec, "dataUniqueIds")?;
                if templates.len() < exp_unique_tpl {
                    diffs.push(format!("data_unique_tpl={}/{exp_unique_tpl}", templates.len()));
                }
                let svc_arr = prec_vec
                    .get("expected")
                    .and_then(|e| e.get("serviceNpcs"))
                    .and_then(Value::as_array)
                    .ok_or_else(|| "missing expected.serviceNpcs array".to_string())?;
                for svc in svc_arr {
                    let raw_id = svc
                        .get("id")
                        .and_then(Value::as_i64)
                        .ok_or_else(|| format!("serviceNpcs entry missing id: {svc}"))?;
                    let id = i32::try_from(raw_id).map_err(|_| format!("serviceNpcs id out of i32: {raw_id}"))?;
                    let want_present = svc
                        .get("present")
                        .and_then(Value::as_bool)
                        .ok_or_else(|| format!("serviceNpcs entry missing present: {svc}"))?;
                    let got_present = templates.contains(&id);
                    if got_present != want_present {
                        diffs.push(format!("service_npc_{id}={got_present}/{want_present}"));
                    }
                }

                // Skill catalogue composition (distinctSkillIds & distinctSkillTemplates across Skills/, Grand Boss, and Quest NPCs)
                let exp_sel_ids = expected_usize(comp_vec, "distinctSkillIds")?;
                let exp_sel_tpl = expected_usize(comp_vec, "distinctSkillTemplates")?;
                let mut catalog_skill_ids = sk.binding_skill_ids.clone();
                let mut catalog_skill_tpls = sk.skill_template_ids.clone();
                let gb_doc = read_json_file(&config.data_dir.join("RaidBoss").join("c4_grand_bosses.json"))?;
                if let Some(rows) = gb_doc.get("skillRows").and_then(Value::as_array) {
                    for r in rows {
                        if let Some(id) = r.get("skillId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                            catalog_skill_ids.insert(id);
                        }
                    }
                }
                if let Some(tpls) = gb_doc.get("skillTemplates").and_then(Value::as_array) {
                    for t in tpls {
                        if let Some(id) = t.get("selfId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                            catalog_skill_tpls.insert(id);
                        }
                    }
                }
                let qn_doc = read_json_file(&config.data_dir.join("Pets").join("c4-quest-npcs.json"))?;
                if let Some(rows) = qn_doc.get("skills").and_then(Value::as_array) {
                    for r in rows {
                        if let Some(id) = r.get("skillId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                            catalog_skill_ids.insert(id);
                        }
                    }
                }
                if catalog_skill_ids.len() != exp_sel_ids {
                    diffs.push(format!("comp_skill_ids={}/{exp_sel_ids}", catalog_skill_ids.len()));
                }
                if catalog_skill_tpls.len() != exp_sel_tpl {
                    diffs.push(format!("comp_skill_templates={}/{exp_sel_tpl}", catalog_skill_tpls.len()));
                }
                let present_pets = comp_vec
                    .get("expected")
                    .and_then(|e| e.get("petSkillBindingsPresent"))
                    .and_then(Value::as_array)
                    .ok_or_else(|| "missing expected.petSkillBindingsPresent array".to_string())?;
                for v in present_pets {
                    let raw_id = v
                        .as_i64()
                        .ok_or_else(|| format!("non-integer petSkillBindingsPresent entry: {v}"))?;
                    let id = i32::try_from(raw_id)
                        .map_err(|_| format!("petSkillBindingsPresent id out of i32: {raw_id}"))?;
                    if !sk.binding_npc_ids.contains(&id) {
                        diffs.push(format!("missing_pet_skill_binding_npc={id}"));
                    }
                }
                let absent_baby_pets = comp_vec
                    .get("expected")
                    .and_then(|e| e.get("babyPetBindingsAbsentFromSkillsJson"))
                    .and_then(Value::as_array)
                    .ok_or_else(|| "missing expected.babyPetBindingsAbsentFromSkillsJson array".to_string())?;
                for v in absent_baby_pets {
                    let raw_id = v
                        .as_i64()
                        .ok_or_else(|| format!("non-integer babyPetBindingsAbsentFromSkillsJson entry: {v}"))?;
                    let id = i32::try_from(raw_id)
                        .map_err(|_| format!("babyPetBindingsAbsentFromSkillsJson id out of i32: {raw_id}"))?;
                    if sk.binding_npc_ids.contains(&id) {
                        diffs.push(format!("unexpected_baby_pet_skill_binding={id}"));
                    }
                    if !pet_stat_ids.contains(&id) {
                        diffs.push(format!("missing_baby_pet_stat_row={id}"));
                    }
                }
                Ok(diffs)
            })();
            match check_res {
                Err(e) => Some(e),
                Ok(diffs) if diffs.is_empty() => None,
                Ok(diffs) => Some(diffs.join(", ")),
            }
        }
    };
    let npc_catalogue_res: Result<String, String> = if let Some(err) = catalogue_err {
        Err(err)
    } else if let (Ok((ai_total, _)), Ok(sk)) = (&ai_census, &skill_census) {
        Ok(format!(
            "tpl={} ai_entries={ai_total} skill_files={} rows={} distinct={} dupes={} npcs={} skills={} template_less={}",
            templates.len(),
            sk.files,
            sk.rows,
            sk.distinct_triples,
            sk.duplicate_triples,
            sk.unique_npcs,
            sk.unique_skills,
            sk.template_less_skill_ids
        ))
    } else {
        Err("NPC AI or skill census unexpectedly missing".to_string())
    };

    // 8. npc.quest_content_bindings + recipe-ref resolution audit
    let qdata_err: Option<String> = match (&audit_doc_res, &spawn_census, &items_res) {
        (Err(e), _, _) => Some(format!("npc-content-audit.json load error: {e}")),
        (_, Err(e), _) => Some(format!("spawn census error: {e}")),
        (_, _, Err(e)) => Some(format!("data/Items load error: {e}")),
        (Ok(audit_doc), Ok(sp), Ok(item_ids)) => {
            let check_res = (|| -> Result<Vec<String>, String> {
                let qc_vec = find_vector(audit_doc, "npc.quest_content_bindings", "quest-content-census")?;
                let qc_npcs = read_json_file(&config.data_dir.join("Npcs").join("c4_quest_content.json"))?
                    .as_array()
                    .ok_or_else(|| "c4_quest_content.json must be a JSON array".to_string())?
                    .len();
                let quest_npcs_doc = read_json_file(&config.data_dir.join("Pets").join("c4-quest-npcs.json"))?;
                let (qn_tpl, qn_sk, qn_rew, qn_missing_items) =
                    check_quest_npc_reward_items_resolve(&quest_npcs_doc, item_ids)?;
                let wolf_doc = read_json_file(&config.data_dir.join("Pets").join("c4-wolf-quiz.json"))?;
                let wolf_q = wolf_doc
                    .get("questions")
                    .and_then(Value::as_array)
                    .ok_or_else(|| "c4-wolf-quiz.json missing 'questions' array".to_string())?
                    .len();
                let wolf_tut = wolf_doc
                    .get("tutorials")
                    .and_then(Value::as_object)
                    .ok_or_else(|| "c4-wolf-quiz.json missing 'tutorials' object".to_string())?
                    .len();
                let (recipe_q, recipe_refs, missing_recipe_refs) =
                    audit_recipe_source_refs(&config.data_dir, item_ids)?;

                let mut diffs = Vec::new();
                for (label, got, exp_field) in [
                    ("qc_npcs", qc_npcs, "questContentNpcs"),
                    ("qc_spawns", sp.quest_content_defs, "questContentSpawns"),
                    ("qn_tpl", qn_tpl, "questNpcTemplates"),
                    ("qn_skills", qn_sk, "questNpcSkillRows"),
                    ("qn_rewards", qn_rew, "questNpcRewards"),
                    ("wolf_q", wolf_q, "wolfQuizQuestions"),
                    ("wolf_tut", wolf_tut, "wolfQuizTutorials"),
                    ("recipe_q", recipe_q, "recipeSourceQuests"),
                    ("recipe_refs", recipe_refs, "recipeSourceRefs"),
                ] {
                    let want = expected_usize(qc_vec, exp_field)?;
                    if got < want {
                        diffs.push(format!("{label}={got}/{want}"));
                    }
                }
                let exp_chest_static = qc_vec
                    .get("expected")
                    .and_then(|e| e.get("chest7989StaticSpawn"))
                    .and_then(Value::as_bool)
                    .ok_or_else(|| "missing boolean expected.chest7989StaticSpawn".to_string())?;
                if sp.chest_7989_static_spawn != exp_chest_static {
                    diffs.push(format!(
                        "chest_7989_static={}/{exp_chest_static}",
                        sp.chest_7989_static_spawn
                    ));
                }
                if !qn_missing_items.is_empty() {
                    diffs.push(format!(
                        "quest_npc_reward_missing_items={:?}",
                        &qn_missing_items[..qn_missing_items.len().min(10)]
                    ));
                }
                if !missing_recipe_refs.is_empty() {
                    diffs.push(format!(
                        "recipe_missing_refs={}/{recipe_refs} sample={:?}",
                        missing_recipe_refs.len(),
                        &missing_recipe_refs[..missing_recipe_refs.len().min(10)]
                    ));
                }

                // Co-mapped rule checks inside quest_data_integrity_audit (directly invoking l2-quest-core):
                // 1) quest.authored_reward_data: handle ALL vectors with zero skips.
                let qc_doc = read_json_file(&vectors_dir.join("quest-content.json"))?;
                let qc_vecs = qc_doc
                    .get("vectors")
                    .and_then(Value::as_array)
                    .ok_or_else(|| "quest-content.json missing 'vectors' array".to_string())?;
                let mut authored_checked = 0usize;
                for v in qc_vecs {
                    if v.get("ruleId").and_then(Value::as_str) != Some("quest.authored_reward_data") {
                        continue;
                    }
                    authored_checked += 1;
                    let vid = v.get("id").and_then(Value::as_str).unwrap_or("?");
                    let inputs = v
                        .get("inputs")
                        .ok_or_else(|| format!("{vid}: missing inputs"))?;
                    let expected = v
                        .get("expected")
                        .ok_or_else(|| format!("{vid}: missing expected"))?;
                    if let Some(items) = expected.get("items").and_then(Value::as_array) {
                        for it in items {
                            let raw_id = it
                                .get("id")
                                .and_then(Value::as_i64)
                                .ok_or_else(|| format!("{vid}: authored reward item missing id: {it}"))?;
                            let id = i32::try_from(raw_id)
                                .map_err(|_| format!("{vid}: authored reward item id out of i32: {raw_id}"))?;
                            if !item_ids.contains(&id) {
                                diffs.push(format!("{vid}: authored_reward_missing_item={id}"));
                            }
                        }
                    }
                    if let Some(arr) = expected.get("itemIds").and_then(Value::as_array) {
                        for raw in arr {
                            let raw_id = raw
                                .as_i64()
                                .ok_or_else(|| format!("{vid}: itemIds entry not int: {raw}"))?;
                            let id = i32::try_from(raw_id)
                                .map_err(|_| format!("{vid}: itemIds entry out of i32: {raw_id}"))?;
                            if !item_ids.contains(&id) {
                                diffs.push(format!("{vid}: authored_reward_missing_item_id={id}"));
                            }
                        }
                    }
                    if vid.starts_with("q402-sp-coins-") {
                        let coins = inputs
                            .get("coins")
                            .and_then(Value::as_i64)
                            .ok_or_else(|| format!("{vid}: missing inputs.coins"))?;
                        let exp_exp = expected
                            .get("exp")
                            .and_then(Value::as_i64)
                            .ok_or_else(|| format!("{vid}: missing expected.exp"))?;
                        let exp_sp = expected
                            .get("sp")
                            .and_then(Value::as_i64)
                            .ok_or_else(|| format!("{vid}: missing expected.sp"))?;
                        let exp_items = parse_expected_reward_items(vid, expected)?;
                        check_q402_reward_execution(vid, coins, exp_exp, exp_sp, exp_items.as_deref(), &mut diffs);
                    } else if vid == "first-profession-family" {
                        let q_arr = inputs
                            .get("quests")
                            .and_then(Value::as_array)
                            .ok_or_else(|| format!("{vid}: missing inputs.quests"))?;
                        let mut active_n = 0usize;
                        for q in q_arr {
                            let qid = q
                                .as_i64()
                                .and_then(|x| i32::try_from(x).ok())
                                .ok_or_else(|| format!("{vid}: invalid quest id {q}"))?;
                            if scripted::meta(qid).is_none() {
                                diffs.push(format!("first_prof_missing_in_scripted={qid}"));
                            } else if disabled_reason(qid).is_none() {
                                active_n += 1;
                            } else {
                                diffs.push(format!("first_prof_disabled={qid}"));
                            }
                        }
                        let want_family = expected_usize(v, "familyCount")?;
                        if q_arr.len() != want_family {
                            diffs.push(format!("first_prof_family_count={}/{want_family}", q_arr.len()));
                        }
                        let want_active = expected_usize(v, "activeWithReward")?;
                        if active_n != want_active {
                            diffs.push(format!("first_prof_active={active_n}/{want_active}"));
                        }
                        let q402_exp = expected
                            .get("q402Exp")
                            .and_then(Value::as_i64)
                            .ok_or_else(|| format!("{vid}: missing q402Exp"))?;
                        let q402_sp_base = expected
                            .get("q402SpBase")
                            .and_then(Value::as_i64)
                            .ok_or_else(|| format!("{vid}: missing q402SpBase"))?;
                        let q402_sp_max = expected
                            .get("q402SpMax")
                            .and_then(Value::as_i64)
                            .ok_or_else(|| format!("{vid}: missing q402SpMax"))?;
                        let exp_items = parse_expected_reward_items(vid, expected)?;
                        check_q402_reward_execution(vid, 3, q402_exp, q402_sp_base, exp_items.as_deref(), &mut diffs);
                        check_q402_reward_execution(vid, 6, q402_exp, q402_sp_max, exp_items.as_deref(), &mut diffs);
                    } else if let Some(qid) = inputs.get("questId").and_then(Value::as_i64).and_then(|x| i32::try_from(x).ok()) {
                        let branch = inputs.get("branch").and_then(Value::as_str);
                        verify_authored_quest_reward(vid, qid, branch, expected, &mut diffs)?;
                    } else if inputs.get("questId").and_then(Value::as_str) == Some("403-418") {
                        // Execute completion reward paths for ALL 16 first-profession quests (403..=418),
                        // stripping and strictly asserting each quest's single class-proof mark item, then
                        // verifying exact reward items (expected `[]`), exp, adena, and positive class-path SP.
                        let cases: &[(i32, i32, i32, &[(i32, i64)], i32)] = &[
                            (403, 6, 7379, &[(1186, 1), (1187, 1), (1188, 1), (1189, 1)], 1190),
                            (404, 13, 7391, &[(1282, 1), (1285, 1), (1288, 1), (1291, 1)], 1292),
                            (405, 6, 7022, &[(1192, 1), (1200, 1)], 1201),
                            (406, 6, 7327, &[(1203, 1)], 1204),
                            (407, 4, 7328, &[(1216, 1)], 1217),
                            (408, 6, 7414, &[(1220, 1), (1221, 1), (1226, 1), (1229, 1)], 1230),
                            (409, 6, 7293, &[(1231, 1), (1232, 1), (1233, 1), (1234, 1)], 1235),
                            (410, 6, 7329, &[(1243, 1)], 1244),
                            (411, 6, 7416, &[(1251, 1)], 1252),
                            (412, 6, 7421, &[(1253, 1), (1254, 1), (1255, 1), (1256, 1)], 1261),
                            (413, 6, 7330, &[(1265, 1), (1269, 1)], 1270),
                            (414, 6, 7501, &[(1589, 1), (1591, 2)], 1592),
                            (415, 11, 7501, &[(1603, 1), (1613, 1), (1614, 1)], 1615),
                            (416, 9, 7502, &[(1630, 1)], 1631),
                            (417, 10, 7316, &[(1645, 1)], 1642),
                            (418, 6, 7317, &[(1633, 1), (1634, 1), (1641, 1)], 1635),
                        ];
                        let mut rng = || 0.0;
                        let mut ran = 0usize;
                        for &(qid, cond, npc_id, held, mark_id) in cases {
                            if scripted::meta(qid).is_none() {
                                diffs.push(format!("{vid}: quest_{qid}_missing_from_scripted"));
                                continue;
                            }
                            let ctx = scripted_ctx(cond, held);
                            let out = scripted::on_talk(qid, &ctx, npc_id, &mut rng);
                            let (e, s, a, items) = extract_scripted_reward(&out);
                            let sub_id = format!("{vid}-q{qid}");
                            let non_mark = strip_expected_mark(&sub_id, items, mark_id, &mut diffs);
                            if s <= 0 {
                                diffs.push(format!("{sub_id}: sp={s} expected>0 (class-path)"));
                            }
                            check_reward_fields(&sub_id, expected, e, s, a, &non_mark, true, &mut diffs)?;
                            ran += 1;
                        }
                        if ran != 16 {
                            diffs.push(format!("{vid}: executed_quests={ran}/16"));
                        }
                    } else {
                        return Err(format!("{vid}: unhandled quest.authored_reward_data vector shape"));
                    }
                }
                if authored_checked == 0 {
                    diffs.push("authored_reward_data_0_vectors".to_string());
                }

                // 2) quest.third_profession_routes: typed assertions directly on l2_quest_core::third_profession.
                let route_vec = find_vector(&qc_doc, "quest.third_profession_routes", "route-table")?;
                let exp_routes = expected_usize(route_vec, "routes")?;
                let exp_assigns = expected_usize(route_vec, "assignments")?;
                let exp_min_lvl = route_vec
                    .get("expected")
                    .and_then(|e| e.get("minLevel"))
                    .and_then(Value::as_i64)
                    .ok_or_else(|| "route-table missing expected.minLevel".to_string())?;
                let exp_qid = route_vec
                    .get("expected")
                    .and_then(|e| e.get("questId"))
                    .and_then(Value::as_i64)
                    .ok_or_else(|| "route-table missing expected.questId".to_string())?;
                let assigned_classes: Vec<i32> = THIRD_ASSIGNMENTS
                    .iter()
                    .flat_map(|a| a.classes.iter().copied())
                    .collect();
                let assigned_set: HashSet<i32> = assigned_classes.iter().copied().collect();
                let routed_set: HashSet<i32> = THIRD_ROUTES.iter().map(|r| r.class_id).collect();
                let bijective = assigned_set.len() == assigned_classes.len()
                    && routed_set.len() == THIRD_ROUTES.len()
                    && assigned_set == routed_set;
                if THIRD_ROUTES.len() != exp_routes {
                    diffs.push(format!("third_prof_routes={}/{exp_routes}", THIRD_ROUTES.len()));
                }
                if assigned_classes.len() != exp_assigns {
                    diffs.push(format!("third_prof_assignments={}/{exp_assigns}", assigned_classes.len()));
                }
                if i64::from(THIRD_MIN_LEVEL) != exp_min_lvl || i64::from(THIRD_QUEST_ID) != exp_qid {
                    diffs.push(format!(
                        "third_prof_meta=({THIRD_QUEST_ID},{THIRD_MIN_LEVEL})/({exp_qid},{exp_min_lvl})"
                    ));
                }
                if !bijective {
                    diffs.push("third_prof_routes_not_bijective".to_string());
                }
                for r in THIRD_ROUTES {
                    if for_parent_class(r.parent_class_id).map(|x| x.class_id) != Some(r.class_id)
                        || by_third_class(r.class_id).map(|x| x.parent_class_id) != Some(r.parent_class_id)
                    {
                        diffs.push(format!("third_prof_lookup_mismatch={}", r.class_id));
                    }
                }

                // 3) quest.registry_activation: exact disabled ID set directly from l2_quest_core::registry.
                let qrs_doc = read_json_file(&vectors_dir.join("quest-runtime-state.json"))?;
                let dis_vec = find_vector(&qrs_doc, "quest.registry_activation", "disabled-reason-closure")?;
                let mut exp_disabled_ids: Vec<i32> = dis_vec
                    .get("expected")
                    .and_then(|e| e.get("disabledIds"))
                    .and_then(Value::as_array)
                    .ok_or_else(|| "disabled-reason-closure missing expected.disabledIds".to_string())?
                    .iter()
                    .map(|val| {
                        val.as_i64()
                            .and_then(|n| i32::try_from(n).ok())
                            .ok_or_else(|| format!("invalid disabledIds entry: {val}"))
                    })
                    .collect::<Result<Vec<i32>, String>>()?;
                exp_disabled_ids.sort_unstable();
                let mut actual_disabled_ids: Vec<i32> =
                    DISABLED_QUEST_REASONS.iter().map(|&(id, _)| id).collect();
                actual_disabled_ids.sort_unstable();
                let exp_disabled_set: HashSet<i32> = exp_disabled_ids.iter().copied().collect();
                let newly_disabled: Vec<i32> = actual_disabled_ids
                    .iter()
                    .copied()
                    .filter(|id| !exp_disabled_set.contains(id))
                    .collect();
                if !newly_disabled.is_empty() {
                    diffs.push(format!(
                        "newly_disabled_quest_ids={newly_disabled:?} (allowed_baseline={exp_disabled_ids:?})"
                    ));
                }
                for &(qid, reason) in DISABLED_QUEST_REASONS {
                    if reason.trim().is_empty() || disabled_reason(qid) != Some(reason) {
                        diffs.push(format!("disabled_reason_invalid={qid}"));
                    }
                }

                // 4) quest.quest_spawn_ownership: execute evaluate_quest_spawn_ownership + verify metadata vectors.
                let qrs_vecs = qrs_doc
                    .get("vectors")
                    .and_then(Value::as_array)
                    .ok_or_else(|| "quest-runtime-state.json missing 'vectors' array".to_string())?;
                let mut spawn_own_n = 0usize;
                for v in qrs_vecs {
                    if v.get("ruleId").and_then(Value::as_str) != Some("quest.quest_spawn_ownership") {
                        continue;
                    }
                    spawn_own_n += 1;
                    let vid = v.get("id").and_then(Value::as_str).unwrap_or("?");
                    let inp = v.get("inputs").ok_or_else(|| format!("{vid}: missing inputs"))?;
                    let exp = v.get("expected").ok_or_else(|| format!("{vid}: missing expected"))?;
                    if let (Some(oa), Some(ac), Some(oq), Some(q)) = (
                        inp.get("ownerActor").and_then(Value::as_i64),
                        inp.get("actor").and_then(Value::as_i64),
                        inp.get("ownerQuest").and_then(Value::as_i64),
                        inp.get("quest").and_then(Value::as_i64),
                    ) {
                        let dd = inp.get("despawnDelay").and_then(Value::as_i64);
                        let el = inp.get("elapsed").and_then(Value::as_i64);
                        let (vis, desp, pers) = evaluate_quest_spawn_ownership(oa, ac, oq, q, dd, el)
                            .ok_or_else(|| format!("{vid}: evaluate_quest_spawn_ownership returned None"))?;
                        if exp.get("visible").and_then(Value::as_bool) != Some(vis)
                            || exp.get("despawned").and_then(Value::as_bool) != Some(desp)
                            || exp.get("persisted").and_then(Value::as_bool) != Some(pers)
                        {
                            diffs.push(format!(
                                "{vid}: spawn_ownership=({vis},{desp},{pers}) != {exp}"
                            ));
                        }
                    } else if vid == "spawn-radar-session-local" {
                        // Static DDL sanity check; live all-table PRAGMA table_info inspection runs in `run()`.
                        let ddl_path = config.repo_root.join("database").join("sql").join("sqlite.sql");
                        let ddl = fs::read_to_string(&ddl_path)
                            .map_err(|e| format!("{vid}: read {}: {e}", ddl_path.display()))?;
                        if ddl.to_ascii_lowercase().contains("radar") {
                            diffs.push(format!("{vid}: database/sql/sqlite.sql contains unexpected 'radar' identifier"));
                        }
                        if exp.get("persisted").and_then(Value::as_bool) != Some(false) {
                            diffs.push(format!("{vid}: expected.persisted != false ({exp})"));
                        }
                    } else if vid == "spawn-q501-chest-template" {
                        if sp.chest_7989_static_spawn {
                            diffs.push(format!("{vid}: chest 7989 found in static spawns"));
                        }
                    } else {
                        return Err(format!("{vid}: unhandled quest.quest_spawn_ownership vector shape"));
                    }
                }
                if spawn_own_n == 0 {
                    diffs.push("quest_spawn_ownership_0_vectors".to_string());
                }

                // 5) quest.declarative_drop_rules: execute ALL 20 vectors directly via l2_quest_core::declarative.
                let qd_doc = read_json_file(&vectors_dir.join("quest-declarative.json"))?;
                let (_drop_n, drop_diffs) = run_declarative_drop_vectors(&qd_doc)?;
                diffs.extend(drop_diffs);
                Ok(diffs)
            })();
            match check_res {
                Err(e) => Some(e),
                Ok(diffs) if diffs.is_empty() => None,
                Ok(diffs) => Some(diffs.join(", ")),
            }
        }
    };
    let qdata_static_res: Result<String, String> = match qdata_err {
        Some(err) => Err(err),
        None => Ok("all quest content bindings, reward items, wolf quiz, and recipe source refs resolved cleanly".to_string()),
    };
    let (total_spawn_defs, total_spawn_missing) = match &spawn_census {
        Ok(sp) => (sp.definitions, sp.missing_templates),
        Err(_) => (0, 1),
    };
    (
        StaticAuditOutcome {
            content_xref_res,
            managed_catalog_res,
            spawn_catalogue_res,
            npc_catalogue_res,
            content_audit_coverage_res,
            total_spawn_defs,
            total_spawn_missing,
        },
        qavail_static_res,
        qdata_static_res,
    )
}

struct RadarControlPacket {
    show: i32,
    kind: i32,
    x: i32,
    y: i32,
    z: i32,
}

fn decode_radar_control(body: &[u8]) -> Result<RadarControlPacket, String> {
    if body.len() < 21 || body[0] != 0xeb {
        return Err(format!(
            "invalid RadarControl (0xeb) length={} opcode={:?}",
            body.len(),
            body.first()
        ));
    }
    let read_i32 = |offset: usize| -> Result<i32, String> {
        let bytes: [u8; 4] = body[offset..offset + 4]
            .try_into()
            .map_err(|_| format!("truncated RadarControl at {offset}"))?;
        Ok(i32::from_le_bytes(bytes))
    };
    Ok(RadarControlPacket {
        show: read_i32(1)?,
        kind: read_i32(5)?,
        x: read_i32(9)?,
        y: read_i32(13)?,
        z: read_i32(17)?,
    })
}

fn read_quest_row_ro(
    db_path: &Path,
    char_name: &str,
    quest_id: i32,
) -> Result<Option<(String, String)>, String> {
    let conn = open_db_readonly(db_path)?;
    match conn.query_row(
        "SELECT q.state, q.variables FROM character_quests q \
         JOIN characters c ON c.id = q.characterId \
         WHERE c.name = ?1 AND q.questId = ?2",
        rusqlite::params![char_name, quest_id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    ) {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("read-only character_quests {char_name} q{quest_id}: {e}")),
    }
}

fn read_item_amount_ro(db_path: &Path, char_name: &str, self_id: i32) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(i.amount), 0) FROM items i \
         JOIN characters c ON c.id = i.characterId \
         WHERE c.name = ?1 AND i.selfId = ?2 AND i.amount > 0",
        rusqlite::params![char_name, self_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only items {char_name} selfId={self_id}: {e}"))
}

fn request_quest_ids_live(client: &mut C4WireClient, timeout: Duration) -> Result<Vec<i32>, String> {
    let seq = client.next_seq();
    client.quest_list()?;
    let pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x80))
        .map_err(|e| format!("wait QuestList (0x80): {e}"))?;
    let entries = decode_quest_list(&pkt.body)
        .map_err(|e| format!("decode QuestList (0x80): {e:?}"))?;
    Ok(entries.into_iter().map(|e| e.quest_id).collect())
}

fn talk_npc_live(
    client: &mut C4WireClient,
    npc_id: i32,
    coords: (i32, i32, i32),
    timeout: Duration,
) -> Result<(crate::wire_client::NpcInfoHeader, String), String> {
    let seq_tp = teleport_and_sync_aoi(client, coords.0, coords.1, coords.2, timeout)?;
    let npc = find_nearest_npc_strict(
        client,
        seq_tp,
        &format!("npc_{npc_id}"),
        |n| n.template_id == npc_id && dist_2d(n.x, n.y, coords.0, coords.1) <= 2500.0,
        coords.0,
        coords.1,
    )?
    .ok_or_else(|| format!("npc {npc_id} not found in AoI at {coords:?}"))?;
    let seq_talk = client.next_seq();
    select_target(client, npc.object_id, npc.x, npc.y, npc.z, timeout)?;
    client.action(npc.object_id, npc.x, npc.y, npc.z, false)?;
    let pkt = client
        .wait_packet(seq_talk, timeout, |p| {
            p.opcode == Some(0x0f)
                && decode_npc_html_message(&p.body)
                    .is_ok_and(|h| h.npc_object_id == npc.object_id)
        })
        .map_err(|e| format!("npc {npc_id} wait NpcHtmlMessage (0x0f): {e}"))?;
    let _ = client.wait_packet(
        pkt.seq.saturating_add(1),
        Duration::from_millis(250),
        |p| p.opcode == Some(0x25),
    );
    let html = decode_npc_html_message(&pkt.body)
        .map_err(|e| format!("npc {npc_id} decode NpcHtmlMessage (0x0f): {e:?}"))?
        .html;
    Ok((npc, html))
}

fn open_quest_dialog_live(
    client: &mut C4WireClient,
    npc_id: i32,
    coords: (i32, i32, i32),
    quest_id: i32,
    timeout: Duration,
) -> Result<String, String> {
    let (_, mut html) = talk_npc_live(client, npc_id, coords, timeout)?;
    let q_menu = format!("html {npc_id}-quest");
    let menu_cmd = if html.contains(&q_menu) {
        Some(q_menu.as_str())
    } else if html.contains("gatekeeper-quest") {
        Some("gatekeeper-quest")
    } else {
        None
    };
    if let Some(cmd) = menu_cmd {
        let seq = client.next_seq();
        client.bypass(cmd)?;
        let pkt = client
            .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| format!("npc {npc_id} quest menu ({cmd}) 0x0f: {e}"))?;
        html = decode_npc_html_message(&pkt.body)
            .map_err(|e| format!("npc {npc_id} decode quest menu ({cmd}) 0x0f: {e:?}"))?
            .html;
    }
    let show_cmd = format!("quest {quest_id} show_quest");
    if html.contains(&show_cmd) {
        let seq = client.next_seq();
        client.bypass(&show_cmd)?;
        let pkt = client
            .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| format!("q{quest_id} show_quest 0x0f: {e}"))?;
        html = decode_npc_html_message(&pkt.body)
            .map_err(|e| format!("q{quest_id} decode show_quest 0x0f: {e:?}"))?
            .html;
    }
    Ok(html)
}

fn send_quest_bypass_live(
    client: &mut C4WireClient,
    cmd: &str,
    timeout: Duration,
) -> Result<u64, String> {
    let seq = client.next_seq();
    client.bypass(cmd)?;
    let _ = client.wait_packet(seq, timeout.min(Duration::from_secs(2)), |p| {
        matches!(p.opcode, Some(0x0f | 0x25 | 0x64 | 0xeb | 0x80))
    });
    client.pump(Duration::from_millis(200));
    Ok(seq)
}

fn kill_spawned_quest_mob(
    client: &mut C4WireClient,
    since_seq: u64,
    mob_template_id: i32,
    center: (i32, i32, i32),
    max_wait_secs: u64,
    timeout: Duration,
) -> Result<i32, String> {
    let deadline = Instant::now() + Duration::from_secs(max_wait_secs);
    let mut mob_opt = None;
    while Instant::now() < deadline {
        client.pump(Duration::from_millis(150));
        mob_opt = find_nearest_npc_strict(
            client,
            since_seq,
            &format!("quest_mob_{mob_template_id}"),
            |n| n.template_id == mob_template_id && dist_2d(n.x, n.y, center.0, center.1) <= 3000.0,
            center.0,
            center.1,
        )?;
        if mob_opt.is_some() {
            break;
        }
    }
    let mob = mob_opt.ok_or_else(|| {
        format!("spawned quest mob {mob_template_id} never appeared via NpcInfo (0x16) near {center:?}")
    })?;
    select_target(client, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
    client.action(mob.object_id, mob.x, mob.y, mob.z, false)?;
    while Instant::now() < deadline {
        let seq = client.next_seq();
        if let Ok(pkt) = client.wait_packet(seq, Duration::from_millis(500), |p| {
            p.opcode == Some(0x06)
                && decode_die(&p.body).is_ok_and(|d| d.object_id == mob.object_id)
        }) {
            let _ = pkt;
            client.pump(Duration::from_millis(250));
            return Ok(mob.object_id);
        }
        let _ = client.action(mob.object_id, mob.x, mob.y, mob.z, false);
    }
    Err(format!(
        "timed out waiting for Die (0x06) of quest mob {mob_template_id} oid={}",
        mob.object_id
    ))
}

fn verify_live_quest_npc_closure(
    templates: &HashSet<i32>,
    spawn_ids: &HashSet<i32>,
    expected_quests: usize,
    expected_refs: usize,
    expected_templates_missing: usize,
    expected_spawns_missing: usize,
) -> Result<String, String> {
    let mut checked_quests = 0usize;
    let mut referenced_npcs: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
    let mut disabled_in_live = Vec::new();
    for def in beginner_defs::definitions()
        .iter()
        .chain(low_level_defs::definitions().iter())
    {
        if disabled_reason(def.id).is_some() {
            disabled_in_live.push(def.id);
            continue;
        }
        checked_quests += 1;
        let meta = compiled_meta(def);
        for npc_id in meta.npcs.into_iter().chain(meta.kill_npcs) {
            let quests = referenced_npcs.entry(npc_id).or_default();
            if !quests.contains(&def.id) {
                quests.push(def.id);
            }
        }
    }
    if !disabled_in_live.is_empty() {
        return Err(format!(
            "live declarative quest(s) unexpectedly disabled: {disabled_in_live:?}"
        ));
    }
    let mut missing_templates = Vec::new();
    let mut missing_spawns = Vec::new();
    for (&npc_id, quests) in &referenced_npcs {
        if !templates.contains(&npc_id) {
            missing_templates.push(format!("{npc_id}(q{quests:?})"));
        }
        if !spawn_ids.contains(&npc_id) {
            missing_spawns.push(format!("{npc_id}(q{quests:?})"));
        }
    }
    let total_refs = referenced_npcs.len();
    if checked_quests != expected_quests
        || total_refs != expected_refs
        || missing_templates.len() != expected_templates_missing
        || missing_spawns.len() != expected_spawns_missing
    {
        return Err(format!(
            "live-quest-npc-closure mismatch: quests={checked_quests}/{expected_quests} refs={total_refs}/{expected_refs} missing_templates={}/{expected_templates_missing} {:?} missing_spawns={}/{expected_spawns_missing} {:?}",
            missing_templates.len(),
            missing_templates.iter().take(12).cloned().collect::<Vec<_>>(),
            missing_spawns.len(),
            missing_spawns.iter().take(12).cloned().collect::<Vec<_>>(),
        ));
    }
    Ok(format!(
        "live-quest-npc-closure {total_refs}/{total_refs} refs across {checked_quests} quests resolve in templates & static spawns"
    ))
}

fn run_live_quest_npc_availability_e2e(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, String> {
    const ADDED_QUEST_NPCS: &[(i32, (i32, i32, i32))] = &[
        (8147, (174_528, 52_683, -4_371)),
        (8256, (148_832, -58_960, -2_968)),
        (8371, (146_954, -67_390, -3_660)),
        (8378, (125_543, -40_953, -3_724)),
        (8453, (178_292, -85_577, -7_200)),
        (8508, (76_656, -76_416, -3_602)),
        (8509, (97_264, -90_784, -2_786)),
        (8510, (73_648, -92_368, -3_228)),
        (8511, (91_744, -75_824, -3_634)),
        (8512, (72_850, -72_550, -4_480)),
        (8513, (95_516, -87_328, -3_813)),
        (8514, (70_080, -83_980, -4_320)),
        (8515, (78_416, -75_808, -4_485)),
        (8516, (89_120, -92_560, -3_800)),
        (8520, (146_120, 27_293, -2_189)),
        (8537, (53_712, -83_936, -2_728)),
        (8538, (181_611, -75_293, -2_728)),
        (8555, (69_348, -50_408, -3_288)),
        (8627, (145_232, -104_736, -3_681)),
        (8661, (72_196, -55_720, -3_144)),
        (8662, (77_184, -44_064, -3_264)),
        (8663, (78_832, -61_536, -2_308)),
        (8664, (91_856, -52_340, -2_636)),
        (8665, (83_168, -54_320, -2_328)),
        (8706, (44_208, 206_560, -3_760)),
    ];
    const ACC: &str = "headless_qa";
    const CH: &str = "HeadlessQuestA";
    let (mut client, _) = login_or_create_char(game_port, ACC, CH, 0, timeout)?;
    let res = (|| -> Result<String, String> {
        open_admin_panel(&mut client, timeout)?;
        admin_set_level(&mut client, 20, timeout)?;

        // 1. Live NpcInfo (0x16) + Action -> NpcHtmlMessage (0x0f) for ALL 25 newly-added NPCs
        for &(npc_id, coords) in ADDED_QUEST_NPCS {
            let (_npc, html) = talk_npc_live(&mut client, npc_id, coords, timeout)?;
            if !html.to_ascii_lowercase().contains("<html") {
                return Err(format!("npc {npc_id} returned non-HTML dialog: {html:?}"));
            }
        }

        // 2. Negative control: Lv 20 player must not accept Q11 (min_level 74) at Cadmon (8296)
        let _ = talk_npc_live(&mut client, 8296, (147_920, -59_424, -2_976), timeout)?;
        let _ = send_quest_bypass_live(&mut client, "quest 11 start", timeout)?;
        if request_quest_ids_live(&mut client, timeout)?.contains(&11) {
            return Err("negative control failed: Lv 20 accepted Lv 74+ Q11 in QuestList (0x80)".to_string());
        }
        if read_quest_row_ro(db_path, CH, 11)?.is_some() {
            return Err("negative control failed: Lv 20 persisted Lv 74+ Q11 to character_quests".to_string());
        }

        // 3. Positive control: full live E2E playthrough of Q1 (Letters of Love)
        let neck_before = read_item_amount_ro(db_path, CH, 906)?;
        let q1_html = open_quest_dialog_live(&mut client, 7048, (-84_436, 242_793, -3_729), 1, timeout)?;
        if !q1_html.contains("quest 1 start") {
            return Err(format!("Q1 Darin dialog missing start bypass: {q1_html:?}"));
        }
        let _ = send_quest_bypass_live(&mut client, "quest 1 start", timeout)?;
        if !request_quest_ids_live(&mut client, timeout)?.contains(&1) {
            return Err("Q1 not listed in QuestList (0x80) after accept".to_string());
        }
        let _ = open_quest_dialog_live(&mut client, 7006, (-84_108, 244_604, -3_729), 1, timeout)?;
        let _ = open_quest_dialog_live(&mut client, 7048, (-84_436, 242_793, -3_729), 1, timeout)?;
        let _ = open_quest_dialog_live(&mut client, 7033, (-84_729, 245_001, -3_726), 1, timeout)?;
        let _ = open_quest_dialog_live(&mut client, 7048, (-84_436, 242_793, -3_729), 1, timeout)?;

        let q1_db = read_quest_row_ro(db_path, CH, 1)?;
        let neck_after = read_item_amount_ro(db_path, CH, 906)?;
        if !matches!(q1_db.as_ref().map(|r| r.0.as_str()), Some("completed")) {
            return Err(format!("Q1 DB state not completed after turn-in: {q1_db:?}"));
        }
        if neck_after != neck_before + 1 {
            return Err(format!(
                "Q1 reward Necklace of Knowledge (906) mismatch: {neck_before} -> {neck_after}"
            ));
        }

        Ok(format!(
            "live-verified {}/{} added NPCs (NpcInfo+Html), Lv20 Q11 level-gate rejected, Q1 completed (+1 item 906)",
            ADDED_QUEST_NPCS.len(),
            ADDED_QUEST_NPCS.len()
        ))
    })();
    let _ = client.logout_and_close_ack(timeout);
    res
}

fn run_live_quest_data_integrity_e2e(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, String> {
    const ACC: &str = "headless_qd";
    const CH: &str = "HeadlessQuestD";
    const MATHIAS: (i32, (i32, i32, i32)) = (8340, (42_596, -47_988, -792));
    const ILYANA: (i32, (i32, i32, i32)) = (8320, (43_824, -47_664, -792));
    const SIRIUS: (i32, (i32, i32, i32)) = (8346, (42_544, -46_688, -800));

    let (mut client, _) = login_or_create_char(game_port, ACC, CH, 0, timeout)?;
    let res = (|| -> Result<String, String> {
        open_admin_panel(&mut client, timeout)?;
        admin_set_level(&mut client, 65, timeout)?;

        // Accept Q1002 (authored-08-q1002: exp=100000, sp=4000, adena=10000)
        let q_html = open_quest_dialog_live(&mut client, MATHIAS.0, MATHIAS.1, 1002, timeout)?;
        if !q_html.contains("quest 1002 start") {
            return Err(format!("Q1002 Mathias dialog missing start bypass: {q_html:?}"));
        }
        let _ = send_quest_bypass_live(&mut client, "quest 1002 start", timeout)?;
        let before_char = read_char_ro(db_path, CH)?;
        let before_adena = read_char_adena_ro(db_path, CH)?;

        // Negative control: premature turn-in at wrong NPC/stage (Mathias) must grant 0 reward
        let _ = send_quest_bypass_live(&mut client, "quest 1002 advance", timeout)?;
        let neg_char = read_char_ro(db_path, CH)?;
        let neg_adena = read_char_adena_ro(db_path, CH)?;
        let neg_state = read_quest_row_ro(db_path, CH, 1002)?;
        if neg_char.exp != before_char.exp
            || neg_char.sp != before_char.sp
            || neg_adena != before_adena
            || !matches!(neg_state.as_ref().map(|r| r.0.as_str()), Some("started"))
        {
            return Err(format!(
                "Q1002 premature advance negative control mutated state: exp {}->{}, sp {}->{}, adena {before_adena}->{neg_adena}, db={neg_state:?}",
                before_char.exp, neg_char.exp, before_char.sp, neg_char.sp
            ));
        }

        // Positive control: advance stage 1 (Ilyana) and stage 2 (Sirius -> reward)
        let _ = open_quest_dialog_live(&mut client, ILYANA.0, ILYANA.1, 1002, timeout)?;
        let _ = send_quest_bypass_live(&mut client, "quest 1002 advance", timeout)?;
        let _ = open_quest_dialog_live(&mut client, SIRIUS.0, SIRIUS.1, 1002, timeout)?;
        let _ = send_quest_bypass_live(&mut client, "quest 1002 advance", timeout)?;

        let after_char = read_char_ro(db_path, CH)?;
        let after_adena = read_char_adena_ro(db_path, CH)?;
        let after_state = read_quest_row_ro(db_path, CH, 1002)?;
        let exp_delta = after_char.exp - before_char.exp;
        let sp_delta = after_char.sp - before_char.sp;
        let adena_delta = after_adena - before_adena;
        if !matches!(after_state.as_ref().map(|r| r.0.as_str()), Some("completed")) {
            return Err(format!("Q1002 DB state not completed: {after_state:?}"));
        }
        if exp_delta != 100_000 || sp_delta != 4_000 || adena_delta != 10_000 {
            return Err(format!(
                "Q1002 live reward mismatch vs authored-08-q1002: exp={exp_delta}/100000 sp={sp_delta}/4000 adena={adena_delta}/10000"
            ));
        }

        Ok(format!(
            "live Q1002 verified (premature turn-in blocked; reward exp+{exp_delta} sp+{sp_delta} adena+{adena_delta})"
        ))
    })();
    let _ = client.logout_and_close_ack(timeout);
    res
}

fn run_live_quest_radar_session_local_e2e(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, String> {
    const ACC: &str = "headless_qr";
    const CH: &str = "HeadlessQuestR";
    const Q226_RADAR_0: (i32, i32, i32) = (-59_985, 79_234, -3_502);
    const BANDELLOS: (i32, (i32, i32, i32)) = (7473, (85_829, 148_365, -3_392));
    const PERRIN: (i32, (i32, i32, i32)) = (7428, (-93_275, 147_654, -2_674));
    const ALLANA: (i32, (i32, i32, i32)) = (7424, (-92_310, 154_223, -3_284));
    const GUPU: (i32, (i32, i32, i32)) = (7658, (-28_103, 120_634, -3_724));
    const SORIUS: (i32, (i32, i32, i32)) = (7327, (-13_440, 122_643, -3_103));
    const DAURIN: (i32, (i32, i32, i32)) = (7674, (-97_611, 106_574, -3_388));

    let (mut client, _) = login_or_create_char(game_port, ACC, CH, 0, timeout)?;
    let res = (|| -> Result<(), String> {
        open_admin_panel(&mut client, timeout)?;
        admin_set_level(&mut client, 45, timeout)?;
        admin_change_class(&mut client, 4, timeout)?; // Human Knight (eligible for Q226)
        admin_give_adena(&mut client, CH, 5_000_000, timeout)?;
        let inv = admin_shop_buy(&mut client, "weapon-none", 68, 1, timeout)?;
        let falchion = inv
            .iter()
            .find(|it| it.item_id == 68)
            .ok_or_else(|| "missing Falchion (68) for Q226".to_string())?;
        client.use_item(falchion.object_id)?;
        client.pump(Duration::from_millis(120));
        let _ = admin_shop_buy(&mut client, "supply-soulshots", 1835, 300, timeout)?;
        client.auto_soulshot(1835, true)?;
        admin_full_buff(&mut client, timeout)?;

        // Accept Q226 -> Negative control #1: no 0xeb before cond 13
        let seq_accept_mark = client.next_seq();
        let start_html = open_quest_dialog_live(&mut client, BANDELLOS.0, BANDELLOS.1, 226, timeout)?;
        if !start_html.contains("quest 226 start") {
            return Err(format!("Q226 Bandellos dialog missing start bypass: {start_html:?}"));
        }
        let _ = send_quest_bypass_live(&mut client, "quest 226 start", timeout)?;
        if client.packets_from(seq_accept_mark).any(|p| p.opcode == Some(0xeb)) {
            return Err("negative control failed: unexpected 0xeb emitted on Q226 accept".to_string());
        }

        // Progress Q226 cond 1 -> 2 (challenge Tatoma 5134 at Perrin) -> kill -> handin 7428 -> 7424 -> 7658 skip -> 7327
        let _ = open_quest_dialog_live(&mut client, PERRIN.0, PERRIN.1, 226, timeout)?;
        let seq_tatoma = send_quest_bypass_live(&mut client, "quest 226 challenge", timeout)?;
        let _ = kill_spawned_quest_mob(&mut client, seq_tatoma, 5134, PERRIN.1, 35, timeout)?;
        let _ = open_quest_dialog_live(&mut client, PERRIN.0, PERRIN.1, 226, timeout)?;
        let _ = send_quest_bypass_live(&mut client, "quest 226 handin", timeout)?;

        let _ = open_quest_dialog_live(&mut client, ALLANA.0, ALLANA.1, 226, timeout)?;
        let _ = send_quest_bypass_live(&mut client, "quest 226 handin", timeout)?;

        let _ = open_quest_dialog_live(&mut client, GUPU.0, GUPU.1, 226, timeout)?;
        let _ = send_quest_bypass_live(&mut client, "quest 226 handin", timeout)?;
        let _ = send_quest_bypass_live(&mut client, "quest 226 skip", timeout)?;

        let _ = open_quest_dialog_live(&mut client, SORIUS.0, SORIUS.1, 226, timeout)?;
        let _ = send_quest_bypass_live(&mut client, "quest 226 handin", timeout)?;

        // Challenge ambush at Daurin (7674) -> kill Leto Lizardman Leader (5123) -> handin emits AddRadar (0xeb show=0)
        let _ = open_quest_dialog_live(&mut client, DAURIN.0, DAURIN.1, 226, timeout)?;
        let seq_ambush = send_quest_bypass_live(&mut client, "quest 226 challenge", timeout)?;
        let _ = kill_spawned_quest_mob(
            &mut client,
            seq_ambush,
            5123,
            (-97_547, 106_503, -3_405),
            35,
            timeout,
        )?;
        let _ = open_quest_dialog_live(&mut client, DAURIN.0, DAURIN.1, 226, timeout)?;
        let seq_radar = client.next_seq();
        client.bypass("quest 226 handin")?;
        let add_pkt = client
            .wait_packet(seq_radar, timeout, |p| {
                p.opcode == Some(0xeb)
                    && decode_radar_control(&p.body).is_ok_and(|r| {
                        r.show == 0
                            && r.kind == 1
                            && (r.x, r.y, r.z) == Q226_RADAR_0
                    })
            })
            .map_err(|e| {
                let db_now = read_quest_row_ro(db_path, CH, 226).ok().flatten();
                format!("Q226 handin did not emit expected AddRadar (0xeb show=0): {e}; db={db_now:?}")
            })?;
        let _ = decode_radar_control(&add_pkt.body)?;

        // Inspect live schemaless character_quests.variables JSON in read-only SQLite
        let db_row = read_quest_row_ro(db_path, CH, 226)?
            .ok_or_else(|| "Q226 row missing from character_quests at cond 13".to_string())?;
        let vars_json: Value = serde_json::from_str(&db_row.1)
            .map_err(|e| format!("Q226 variables JSON parse error ({}): {e}", db_row.1))?;
        let cond_val = vars_json.get("cond").and_then(|v| {
            v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| n.to_string()))
        });
        if db_row.0 != "started" || cond_val.as_deref() != Some("13") {
            return Err(format!("Q226 unexpected DB row at cond 13: {db_row:?}"));
        }
        if db_row.1.to_ascii_lowercase().contains("radar") {
            return Err(format!(
                "Q226 persisted unexpected radar key in character_quests.variables: {}",
                db_row.1
            ));
        }

        Ok(())
    })();
    let logout_res = client.logout_and_close_ack(timeout);
    res?;
    logout_res?;

    // Negative control #2: logout & relogin MUST NOT replay any 0xeb radar packet
    let (mut relog_client, _) = login_and_read(game_port, ACC, true, 150, timeout)?;
    let relog_res = (|| -> Result<String, String> {
        relog_client.pump(Duration::from_millis(300));
        if relog_client.packets_from(0).any(|p| p.opcode == Some(0xeb)) {
            return Err("negative control failed: 0xeb RadarControl replayed on relogin".to_string());
        }

        // Positive control #2: QuestAbort (0x64) MUST clear Q226_RADAR_0 via 0xeb show=1 & reset DB row
        let seq_abort = relog_client.next_seq();
        relog_client.quest_abort(226)?;
        let rm_pkt = relog_client
            .wait_packet(seq_abort, timeout, |p| {
                p.opcode == Some(0xeb)
                    && decode_radar_control(&p.body).is_ok_and(|r| {
                        r.show == 1
                            && r.kind == 1
                            && (r.x, r.y, r.z) == Q226_RADAR_0
                    })
            })
            .map_err(|e| format!("Q226 QuestAbort did not emit RemoveRadar (0xeb show=1): {e}"))?;
        let _ = decode_radar_control(&rm_pkt.body)?;
        relog_client.pump(Duration::from_millis(200));
        let aborted_row = read_quest_row_ro(db_path, CH, 226)?;
        if matches!(aborted_row.as_ref().map(|r| r.0.as_str()), Some("started")) {
            return Err(format!("Q226 still started after QuestAbort: {aborted_row:?}"));
        }
        Ok("Q226 AddRadar(0xeb show=0) at cond=13, variables JSON radar-free, relogin 0xeb-free, QuestAbort cleared via RemoveRadar(0xeb show=1)".to_string())
    })();
    let _ = relog_client.logout_and_close_ack(timeout);
    relog_res
}

fn db_char_adena_ro(db_path: &Path, char_name: &str) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = 57 AND i.amount > 0",
        [char_name],
        |r| r.get(0),
    )
    .map_err(|e| format!("db_char_adena_ro({char_name}): {e}"))
}

fn db_char_item_qty_ro(db_path: &Path, char_name: &str, self_id: i32) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = ?2 AND i.amount > 0",
        rusqlite::params![char_name, self_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("db_char_item_qty_ro({char_name},{self_id}): {e}"))
}

fn db_char_exp_ro(db_path: &Path, char_name: &str) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT exp FROM characters WHERE name = ?1",
        [char_name],
        |r| r.get(0),
    )
    .map_err(|e| format!("db_char_exp_ro({char_name}): {e}"))
}

fn admin_set_level_and_sync(
    client: &mut C4WireClient,
    level: u8,
    timeout: Duration,
) -> Result<(), String> {
    let seq = client.next_seq();
    client.bypass(&format!("admin-set-level {level}"))?;
    client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| format!("admin-set-level {level} missing UserInfo (0x04): {e}"))?;
    Ok(())
}

fn admin_full_buff_and_drain(
    client: &mut C4WireClient,
    timeout: Duration,
) -> Result<(), String> {
    let seq = client.next_seq();
    client.bypass("admin-full-buff")?;
    let _ = client.wait_packet(seq, timeout, |p| p.opcode == Some(0x04));
    client.pump(Duration::from_millis(150));
    Ok(())
}

struct CatalogStaticResults {
    xref_static_res: Result<String, String>,
    spawn_catalogue_static_res: Result<String, String>,
    content_audit_coverage_res: Result<String, String>,
    all_town_live_ok: bool,
}

/// Live unseeded TCP E2E check proving `data/Npcs/ai.json` (`npc_ai_types`) actively governs
/// `combat.rs::try_cast_npc_combat_skill` skill selection rather than falling back to `CHOICE_AI_NONE`.
/// Compares Lirein Elder (44, `BALANCED`, enemy skills 4151+4160 -> expected 16.4% first-action cast;
/// buggy `CHOICE_AI_NONE` auto-classifies as `MAGE` -> 51.25%) against Oel Mahum Witch Doctor (576,
/// `MAGE`, identical enemy skills 4151+4160 -> expected 51.25% positive control) using zero SQL writes.
fn run_live_npc_ai_type_override_e2e(
    game_port: u16,
    timeout: Duration,
) -> Result<String, String> {
    use std::collections::HashMap;
    struct AiBatchSpec {
        account: &'static str,
        char_name: &'static str,
        npc_id: i32,
        spawn_count: usize,
        coords: (i32, i32, i32),
        hostile: bool,
    }

    fn run_batch(
        game_port: u16,
        timeout: Duration,
        spec: &AiBatchSpec,
    ) -> Result<(usize, usize, usize), String> {
        ensure_char(game_port, spec.account, spec.char_name, timeout)
            .map_err(|e| format!("ai batch {} ensure_char: {e}", spec.char_name))?;
        let (mut c, ui) = login_and_read(game_port, spec.account, true, 250, timeout)
            .map_err(|e| format!("ai batch {} login: {e}", spec.char_name))?;
        let my_obj_id = ui
            .object_id
            .ok_or_else(|| format!("ai batch {}: missing object_id in UserInfo", spec.char_name))?;
        let result = (|| -> Result<(usize, usize, usize), String> {
            reopen_admin_panel(&mut c, timeout)?;
            admin_set_level_and_sync(&mut c, 76, timeout)?;
            // Equip Imperial Crusader S-grade armor + shield + Tateossian jewelry set so Lv 76
            // probes survive all concurrent physical & magic first actions cleanly.
            let mut equipped_objs: HashSet<i32> = HashSet::new();
            for item_id in [6373i32, 6374, 6375, 6376, 6377, 6378, 920, 858, 858, 889, 889] {
                let seq_g = c.next_seq();
                c.bypass(&format!("admin-give-item {} {item_id} 1", spec.char_name))?;
                let list_pkt = c
                    .wait_packet(seq_g, timeout, |p| {
                        p.opcode == Some(0x1b)
                            && crate::wire_client::decode_items_list(&p.body).is_ok_and(|l| {
                                l.items.iter().any(|it| {
                                    it.item_id == item_id && !equipped_objs.contains(&it.object_id)
                                })
                            })
                    })
                    .map_err(|e| format!("admin-give-item {item_id} no ItemsList containing new {item_id}: {e}"))?;
                let list = crate::wire_client::decode_items_list(&list_pkt.body)
                    .map_err(|e| format!("decode ItemsList for {item_id}: {e:?}"))?;
                let obj_id = list
                    .items
                    .iter()
                    .find(|it| it.item_id == item_id && !equipped_objs.contains(&it.object_id))
                    .map(|it| it.object_id)
                    .ok_or_else(|| format!("missing new item {item_id} in ItemsList after admin-give-item"))?;
                equipped_objs.insert(obj_id);
                let seq_u = c.next_seq();
                c.use_item(obj_id)?;
                let _ = c.wait_packet(seq_u, timeout, |p| p.opcode == Some(0x04));
            }
            admin_full_buff_and_drain(&mut c, timeout)?;
            let (tx, ty, tz) = spec.coords;
            let _ = teleport_and_sync_aoi(&mut c, tx, ty, tz, timeout)?;

            let mut tracked: HashSet<i32> = HashSet::with_capacity(spec.spawn_count);
            let mut first_obj_id: Option<i32> = None;
            for i in 0..spec.spawn_count {
                let seq_s = c.next_seq();
                c.bypass(&format!("admin-spawn {}", spec.npc_id))?;
                let pkt = c
                    .wait_packet(seq_s, timeout, |p| {
                        p.opcode == Some(0x16)
                            && decode_npc_info_header(&p.body).is_ok_and(|n| {
                                n.template_id == spec.npc_id && !tracked.contains(&n.object_id)
                            })
                    })
                    .map_err(|e| {
                        format!(
                            "ai batch {} spawn {}/{}: missing NpcInfo (0x16) for {}: {e}",
                            spec.char_name,
                            i + 1,
                            spec.spawn_count,
                            spec.npc_id
                        )
                    })?;
                let npc = decode_npc_info_header(&pkt.body)
                    .map_err(|e| format!("decode NpcInfo for {}: {e:?}", spec.npc_id))?;
                if first_obj_id.is_none() {
                    first_obj_id = Some(npc.object_id);
                }
                tracked.insert(npc.object_id);
            }

            // Wait out the 10 s hostile-aggro / social-assist spawn grace while draining TCP.
            let grace_deadline = std::time::Instant::now() + Duration::from_millis(10_600);
            let seq_obs = c.next_seq();
            while std::time::Instant::now() < grace_deadline {
                let rem = grace_deadline.saturating_duration_since(std::time::Instant::now());
                let _ = c.poll_packet(rem.min(Duration::from_millis(200)));
            }

            let mut first_actions: HashMap<i32, Option<i32>> = HashMap::with_capacity(tracked.len());
            let mut next_pull_at = std::time::Instant::now();
            let mut pull_attempts = 0usize;
            let observe_deadline = std::time::Instant::now() + Duration::from_secs(12);
            let observe_from = if spec.hostile { seq_obs } else { c.next_seq() };

            let ingest = |c: &C4WireClient,
                          from_seq: u64,
                          tracked: &HashSet<i32>,
                          my_obj_id: i32,
                          npc_id: i32,
                          out: &mut HashMap<i32, Option<i32>>|
             -> Result<(), String> {
                for p in c.packets_from(from_seq) {
                    match p.opcode {
                        Some(0x48) => {
                            if let Ok(msu) = crate::wire_client::decode_magic_skill_use(&p.body) {
                                if tracked.contains(&msu.actor_id) && msu.target_id == my_obj_id {
                                    if !matches!(msu.skill_id, 4151 | 4160) {
                                        return Err(format!(
                                            "npc {npc_id} (obj {}) cast unexpected skill {} (expected 4151/4160)",
                                            msu.actor_id, msu.skill_id
                                        ));
                                    }
                                    out.entry(msu.actor_id).or_insert(Some(msu.skill_id));
                                }
                            }
                        }
                        Some(0x05) => {
                            if let Some((src, dst, _, _)) = decode_attack_header(&p.body) {
                                if tracked.contains(&src) && dst == my_obj_id {
                                    out.entry(src).or_insert(None);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Ok(())
            };

            ingest(&c, observe_from, &tracked, my_obj_id, spec.npc_id, &mut first_actions)?;
            while first_actions.len() < tracked.len() && std::time::Instant::now() < observe_deadline {
                if !spec.hostile
                    && first_actions.is_empty()
                    && std::time::Instant::now() >= next_pull_at
                    && pull_attempts < 5
                {
                    if let Some(target_id) = first_obj_id {
                        let _ = c.action(target_id, tx, ty, tz, false);
                        let _ = c.attack(target_id, tx, ty, tz, false);
                    }
                    pull_attempts += 1;
                    next_pull_at = std::time::Instant::now() + Duration::from_millis(1_500);
                }
                let _ = c.poll_packet(Duration::from_millis(150));
                ingest(&c, observe_from, &tracked, my_obj_id, spec.npc_id, &mut first_actions)?;
            }

            let casts = first_actions.values().filter(|v| v.is_some()).count();
            let melee = first_actions.values().filter(|v| v.is_none()).count();
            let _ = teleport_and_sync_aoi(&mut c, 83_400, 147_943, -3_404, timeout);
            Ok((first_actions.len(), casts, melee))
        })();
        let _ = c.logout_and_close_ack(timeout);
        result
    }

    let batches = [
        AiBatchSpec {
            account: "headless_aib",
            char_name: "HeadlessAib1",
            npc_id: 44,
            spawn_count: 80,
            coords: (25_265, 43_581, -3_592),
            hostile: true,
        },
        AiBatchSpec {
            account: "headless_aim1",
            char_name: "HeadlessAim1",
            npc_id: 576,
            spawn_count: 20,
            coords: (23_048, 56_322, -3_376),
            hostile: false,
        },
        AiBatchSpec {
            account: "headless_aim2",
            char_name: "HeadlessAim2",
            npc_id: 576,
            spawn_count: 20,
            coords: (1_100, 58_420, -3_524),
            hostile: false,
        },
        AiBatchSpec {
            account: "headless_aim3",
            char_name: "HeadlessAim3",
            npc_id: 576,
            spawn_count: 20,
            coords: (180_602, -174_607, -3_567),
            hostile: false,
        },
        AiBatchSpec {
            account: "headless_aim4",
            char_name: "HeadlessAim4",
            npc_id: 576,
            spawn_count: 20,
            coords: (185_453, -181_110, -3_692),
            hostile: false,
        },
    ];

    let results: Vec<Result<(usize, usize, usize), String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = batches
            .iter()
            .map(|spec| scope.spawn(move || run_batch(game_port, timeout, spec)))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| Err("ai batch thread panicked".to_string())))
            .collect()
    });

    let (bal_total, bal_casts, bal_melee) =
        results[0].as_ref().cloned().map_err(|e| format!("bal_44: {e}"))?;
    let mut mage_total = 0usize;
    let mut mage_casts = 0usize;
    let mut mage_melee = 0usize;
    for (idx, res) in results[1..].iter().enumerate() {
        let (t, ca, me) = res
            .as_ref()
            .cloned()
            .map_err(|e| format!("mage_576_{}: {e}", idx + 1))?;
        mage_total += t;
        mage_casts += ca;
        mage_melee += me;
    }

    if bal_total < 70 {
        return Err(format!(
            "ai.json BALANCED (44) observed only {bal_total}/80 first actions (casts={bal_casts} melee={bal_melee})"
        ));
    }
    if mage_total < 70 {
        return Err(format!(
            "ai.json MAGE (576) observed only {mage_total}/80 first actions (casts={mage_casts} melee={mage_melee})"
        ));
    }
    // Binomial separation at n=80 (4151+4160): BALANCED=16.4% (<=31% -> <=24/80, flake=0.07%,
    // miss-bug=0.01%), MAGE=51.25% (>=34% -> >=28/80, flake=0.11%, miss-broken=0.004%).
    if bal_casts * 100 > bal_total * 31 {
        return Err(format!(
            "BALANCED npc 44 cast rate too high ({bal_casts}/{bal_total} = {:.1}%): combat.rs may ignore ai.json (buggy MAGE rate is 51.25%)",
            (bal_casts as f64 * 100.0) / (bal_total as f64)
        ));
    }
    if mage_casts * 100 < mage_total * 34 {
        return Err(format!(
            "MAGE npc 576 positive-control cast rate too low ({mage_casts}/{mage_total} = {:.1}%, expected ~51.25%)",
            (mage_casts as f64 * 100.0) / (mage_total as f64)
        ));
    }
    if bal_casts * mage_total >= mage_casts * bal_total {
        return Err(format!(
            "MAGE 576 ({mage_casts}/{mage_total}) did not exceed BALANCED 44 ({bal_casts}/{bal_total})"
        ));
    }
    Ok(format!(
        "ai_live_44_bal={bal_casts}/{bal_total}(melee={bal_melee}) ai_live_576_mage={mage_casts}/{mage_total}(melee={mage_melee})"
    ))
}

fn run_catalog_live_e2e(
    ctx: &mut OracleCtx,
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
    statics: CatalogStaticResults,
) {
    let CatalogStaticResults {
        xref_static_res,
        spawn_catalogue_static_res,
        content_audit_coverage_res,
        all_town_live_ok,
    } = statics;

    let setup_res: Result<(C4WireClient, i32), String> = (|| {
        ensure_char(game_port, CAT_ACCOUNT, CAT_CHAR_NAME, timeout)
            .map_err(|e| format!("ensure_char({CAT_CHAR_NAME}): {e}"))?;
        let (mut client, _ui) = login_and_read(game_port, CAT_ACCOUNT, true, 300, timeout)
            .map_err(|e| format!("login({CAT_ACCOUNT}): {e}"))?;
        let Some(actor_id) = client.actor_id() else {
            let _ = client.logout_and_close_ack(timeout);
            return Err("missing actor_id for HeadlessCat1".to_string());
        };
        let seq_adm = client.next_seq();
        let admin_res = client
            .say(".admin", 0, None)
            .and_then(|()| client.wait_packet(seq_adm, timeout, |p| p.opcode == Some(0x0f)))
            .and_then(|html_pkt| {
                client.wait_packet(html_pkt.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))
            });
        if let Err(err) = admin_res {
            let _ = client.logout_and_close_ack(timeout);
            return Err(format!(".admin barrier: {err}"));
        }
        Ok((client, actor_id))
    })();

    let (mut client, actor_id) = match setup_res {
        Ok(pair) => pair,
        Err(reason) => {
            for (cid, rule) in [
                ("town_npcs::content_cross_reference_integrity", "content.cross_reference_integrity"),
                ("town_npcs::npc_spawn_catalogue_audit", "npc.spawn_catalogue_integrity"),
                ("town_npcs::content_audit_coverage", "content.audit_coverage"),
            ] {
                ctx.fail(
                    cid,
                    GROUP,
                    None,
                    Some(rule),
                    "Live E2E catalog verification failed setup",
                    Some(reason.clone()),
                );
            }
            return;
        }
    };

    // ------------------------------------------------------------------
    // 1. Independent live E2E for d1.npc_spawn_catalogue_audit
    //    (15/15 towns live + Clarissa 7080 paid GK neg/pos + Trisha 7059 peace + Keltir 545 kill)
    // ------------------------------------------------------------------
    let spawn_live_res: Result<String, String> = (|| {
        if !all_town_live_ok {
            return Err("all_town_live_sweep did not pass 15/15 towns".to_string());
        }
        admin_set_level_and_sync(&mut client, 10, timeout)?;

        // Teleport to Giran Clarissa (7080) with 0 Adena.
        let seq_tp_giran = teleport_and_sync_aoi(
            &mut client,
            GIRAN_CLARISSA_POS.0,
            GIRAN_CLARISSA_POS.1,
            GIRAN_CLARISSA_POS.2,
            timeout,
        )
        .map_err(|e| format!("tp_giran: {e}"))?;
        let clarissa = find_nearest_npc_strict(
            &client,
            seq_tp_giran,
            "Clarissa (7080)",
            |n| {
                n.template_id == 7080
                    && n.attackable == 0
                    && dist_2d(n.x, n.y, GIRAN_CLARISSA_POS.0, GIRAN_CLARISSA_POS.1) <= 2500.0
            },
            GIRAN_CLARISSA_POS.0,
            GIRAN_CLARISSA_POS.1,
        )?
        .ok_or_else(|| "Clarissa (7080) not in Giran AoI".to_string())?;

        let adena_zero = db_char_adena_ro(db_path, CAT_CHAR_NAME)?;
        if adena_zero != 0 {
            return Err(format!("expected fresh HeadlessCat1 adena=0, got {adena_zero}"));
        }
        let talk_clarissa = |c: &mut C4WireClient, label: &str, reselect: bool| -> Result<(), String> {
            let seq_t = c.next_seq();
            if reselect {
                select_target(c, clarissa.object_id, clarissa.x, clarissa.y, clarissa.z, timeout)
                    .map_err(|e| format!("clarissa_{label}_select_target: {e}"))?;
            }
            c.action(clarissa.object_id, clarissa.x, clarissa.y, clarissa.z, false)?;
            let pkt = c
                .wait_packet(seq_t, timeout, |p| p.opcode == Some(0x0f))
                .map_err(|e| format!("clarissa_{label}_open_0x0f: {e}"))?;
            let _ = c.wait_packet(pkt.seq.saturating_add(1), Duration::from_millis(400), |p| p.opcode == Some(0x25));
            let html = decode_npc_html_message(&pkt.body).map_err(|e| format!("decode 0x0f: {e:?}"))?;
            if html.npc_object_id != clarissa.object_id {
                return Err(format!("Clarissa html npc_object_id mismatch: {} vs {}", html.npc_object_id, clarissa.object_id));
            }
            let seq_m = c.next_seq();
            c.bypass("gatekeeper-teleport")?;
            let m_pkt = c
                .wait_packet(seq_m, timeout, |p| p.opcode == Some(0x0f))
                .map_err(|e| format!("clarissa_{label}_submenu_0x0f: {e}"))?;
            let _ = c.wait_packet(m_pkt.seq.saturating_add(1), Duration::from_millis(400), |p| p.opcode == Some(0x25));
            let m_html = decode_npc_html_message(&m_pkt.body).map_err(|e| format!("decode submenu 0x0f: {e:?}"))?;
            if !m_html.html.contains("gatekeeper-teleport 25") {
                return Err("Clarissa submenu missing gatekeeper-teleport 25".to_string());
            }
            Ok(())
        };

        // Negative control: 0 Adena paid teleport request to Dion must be refused.
        talk_clarissa(&mut client, "neg", true)?;
        let seq_gk_neg = client.next_seq();
        client.bypass("gatekeeper-teleport 25")?;
        client.pump(Duration::from_millis(700));
        let unexpected_tp = client.packets_from(seq_gk_neg).any(|p| {
            p.opcode == Some(0x28)
                && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == actor_id)
        });
        if unexpected_tp {
            return Err("Clarissa (7080) teleported with 0 Adena".to_string());
        }
        let adena_after_neg = db_char_adena_ro(db_path, CAT_CHAR_NAME)?;
        if adena_after_neg != 0 {
            return Err(format!("0-Adena GK refusal mutated adena: {adena_after_neg}"));
        }

        // Positive control: grant 10,000 Adena -> pay exact 8,100 fare to Dion (15670, 142983, -2705).
        let seq_grant = client.next_seq();
        client.bypass(&format!("admin-give-adena {CAT_CHAR_NAME} 10000"))?;
        client
            .wait_packet(seq_grant, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| {
                let ops: Vec<_> = client.packets_from(seq_grant).map(|p| (p.seq, p.opcode)).collect();
                format!("admin_give_adena_0x1b: {e} ops={ops:?}")
            })?;
        let adena_pre = db_char_adena_ro(db_path, CAT_CHAR_NAME)?;
        if adena_pre != 10_000 {
            return Err(format!("expected adena=10000 after grant, got {adena_pre}"));
        }
        talk_clarissa(&mut client, "pos", false)?;
        let seq_gk_ok = client.next_seq();
        client.bypass("gatekeeper-teleport 25")?;
        let tp_pkt = client
            .wait_packet(seq_gk_ok, timeout, |p| {
                p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == actor_id)
            })
            .map_err(|e| format!("Clarissa paid TP missing TeleportToLocation (0x28): {e}"))?;
        let tp = decode_teleport_to_location(&tp_pkt.body)
            .map_err(|e| format!("decode Clarissa 0x28: {e:?}"))?;
        if (tp.x, tp.y, tp.z) != DION_GK_DEST {
            return Err(format!("Clarissa TP coord mismatch: ({},{},{}) != {DION_GK_DEST:?}", tp.x, tp.y, tp.z));
        }
        complete_teleport_barrier(&mut client, tp_pkt.seq, timeout)?;
        client.pump(Duration::from_millis(250));
        let adena_post = db_char_adena_ro(db_path, CAT_CHAR_NAME)?;
        if adena_post != adena_pre - 8_100 {
            return Err(format!("Clarissa paid TP fare mismatch: {adena_pre} -> {adena_post} (expected -8100)"));
        }

        // Negative combat control: peaceful town Gatekeeper Trisha (7059) in Dion must take no Attack (0x05) or Die (0x06).
        let trisha = find_nearest_npc_strict(
            &client,
            tp_pkt.seq,
            "Trisha (7059)",
            |n| {
                n.template_id == DION_TRISHA_ID
                    && n.attackable == 0
                    && dist_2d(n.x, n.y, DION_GK_DEST.0, DION_GK_DEST.1) <= 2500.0
            },
            DION_GK_DEST.0,
            DION_GK_DEST.1,
        )?
        .ok_or_else(|| "Trisha (7059) not in Dion AoI after GK teleport".to_string())?;
        let seq_atk_neg = client.next_seq();
        select_target(&mut client, trisha.object_id, trisha.x, trisha.y, trisha.z, timeout)
            .map_err(|e| format!("trisha_select_target: {e}"))?;
        client.attack(trisha.object_id, trisha.x, trisha.y, trisha.z, false)?;
        client.pump(Duration::from_millis(600));
        let trisha_hit_or_died = client.packets_from(seq_atk_neg).any(|p| {
            (p.opcode == Some(0x06)
                && decode_die(&p.body).is_ok_and(|d| d.object_id == trisha.object_id))
                || (p.opcode == Some(0x05)
                    && decode_attack_header(&p.body).is_some_and(|(_, dst, _, _)| dst == trisha.object_id))
        });
        if trisha_hit_or_died {
            return Err("peaceful town Gatekeeper Trisha (7059) unexpectedly took Attack (0x05) or Die (0x06)".to_string());
        }

        // Positive combat control: kill cataloged static Young Keltir (545) and verify EXP gain in DB.
        let exp_pre = db_char_exp_ro(db_path, CAT_CHAR_NAME)?;
        let seq_tp_k = teleport_and_sync_aoi(
            &mut client,
            YOUNG_KELTIR_POS.0,
            YOUNG_KELTIR_POS.1,
            YOUNG_KELTIR_POS.2,
            timeout,
        )
        .map_err(|e| format!("tp_keltir: {e}"))?;
        let keltir = find_nearest_npc_strict(
            &client,
            seq_tp_k,
            "Young Keltir (545)",
            |n| {
                n.template_id == YOUNG_KELTIR_ID
                    && n.attackable == 1
                    && dist_2d(n.x, n.y, YOUNG_KELTIR_POS.0, YOUNG_KELTIR_POS.1) <= 2500.0
            },
            YOUNG_KELTIR_POS.0,
            YOUNG_KELTIR_POS.1,
        )?
        .ok_or_else(|| "Young Keltir (545) not in Talking Island AoI".to_string())?;
        let seq_fight = client.next_seq();
        select_target(&mut client, keltir.object_id, keltir.x, keltir.y, keltir.z, timeout)
            .map_err(|e| format!("keltir_select_target: {e}"))?;
        let fight_deadline = Instant::now() + Duration::from_secs(15);
        let mut saw_keltir_die = false;
        while Instant::now() < fight_deadline {
            client.attack(keltir.object_id, keltir.x, keltir.y, keltir.z, false)?;
            if client
                .wait_packet(seq_fight, Duration::from_millis(1000), |p| {
                    p.opcode == Some(0x06)
                        && decode_die(&p.body).is_ok_and(|d| d.object_id == keltir.object_id)
                })
                .is_ok()
            {
                saw_keltir_die = true;
                break;
            }
        }
        if !saw_keltir_die {
            return Err(format!("Young Keltir (545, obj={}) did not emit Die (0x06) within 15s", keltir.object_id));
        }
        client.pump(Duration::from_millis(300));
        let exp_post = db_char_exp_ro(db_path, CAT_CHAR_NAME)?;
        if exp_post <= exp_pre {
            return Err(format!("Young Keltir (545) kill did not increase DB exp: {exp_pre} -> {exp_post}"));
        }

        Ok(format!(
            "15_towns_live=ok clarissa_7080_neg_0adena=refused paid_tp=10000->1900(-8100) trisha_7059_peace=alive keltir_545_kill_exp={exp_pre}->{exp_post}"
        ))
    })();

    match (spawn_catalogue_static_res, spawn_live_res) {
        (Ok(stat_msg), Ok(live_msg)) => ctx.pass_with_rule(
            "town_npcs::npc_spawn_catalogue_audit",
            GROUP,
            "npc.spawn_catalogue_integrity",
            format!("{stat_msg}; live: {live_msg}"),
        ),
        (Err(stat_err), Ok(live_msg)) => ctx.fail(
            "town_npcs::npc_spawn_catalogue_audit",
            GROUP,
            None,
            Some("npc.spawn_catalogue_integrity"),
            "One or more C4 towns are missing required Gatekeeper/service NPC spawns",
            Some(format!("{stat_err}; live: {live_msg}")),
        ),
        (Ok(stat_msg), Err(live_err)) => ctx.fail(
            "town_npcs::npc_spawn_catalogue_audit",
            GROUP,
            None,
            Some("npc.spawn_catalogue_integrity"),
            "Live NPC spawn catalogue verification failed (GK fee/combat loop)",
            Some(format!("{live_err}; static={stat_msg}")),
        ),
        (Err(stat_err), Err(live_err)) => ctx.fail(
            "town_npcs::npc_spawn_catalogue_audit",
            GROUP,
            None,
            Some("npc.spawn_catalogue_integrity"),
            "Static and live NPC spawn catalogue audits both failed",
            Some(format!("{stat_err}; {live_err}")),
        ),
    }

    // ------------------------------------------------------------------
    // 2. Independent live E2E for d1.content_cross_reference_integrity
    //    (all 10/10 spawn files incl. c4_mobius_monsters.json + Sabrin buy + neg 0x25)
    // ------------------------------------------------------------------
    let xref_live_res: Result<String, String> = (|| {
        // Negative control: Action on nonexistent NPC object ID returns ActionFailed (0x25) and no NpcHtmlMessage (0x0f).
        let seq_neg = client.next_seq();
        client.action(0x7fff_0002_i32, 17_999, 144_484, -3_046, false)?;
        client
            .wait_packet(seq_neg, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("nonexistent NPC action missing 0x25: {e}"))?;
        if client.packets_from(seq_neg).any(|p| p.opcode == Some(0x0f)) {
            return Err("nonexistent NPC action unexpectedly returned NpcHtmlMessage (0x0f)".to_string());
        }

        // State-changing positive control: independently fund & buy 1 cheapest item from Dion Trader Sabrin (7060).
        let seq_tp_s = teleport_and_sync_aoi(
            &mut client,
            DION_SABRIN_POS.0,
            DION_SABRIN_POS.1,
            DION_SABRIN_POS.2,
            timeout,
        )
        .map_err(|e| format!("tp_sabrin: {e}"))?;
        let sabrin = find_nearest_npc_strict(
            &client,
            seq_tp_s,
            "Sabrin (7060)",
            |n| {
                n.template_id == 7060
                    && n.attackable == 0
                    && dist_2d(n.x, n.y, DION_SABRIN_POS.0, DION_SABRIN_POS.1) <= 2500.0
            },
            DION_SABRIN_POS.0,
            DION_SABRIN_POS.1,
        )?
        .ok_or_else(|| "Sabrin (7060) not in Dion AoI".to_string())?;
        let seq_st = client.next_seq();
        select_target(&mut client, sabrin.object_id, sabrin.x, sabrin.y, sabrin.z, timeout)
            .map_err(|e| format!("sabrin_select_target: {e}"))?;
        client.action(sabrin.object_id, sabrin.x, sabrin.y, sabrin.z, false)?;
        let st_pkt = client
            .wait_packet(seq_st, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| format!("sabrin_open_0x0f: {e}"))?;
        let _ = client.wait_packet(st_pkt.seq.saturating_add(1), Duration::from_millis(400), |p| p.opcode == Some(0x25));
        let st_html = decode_npc_html_message(&st_pkt.body).map_err(|e| format!("Sabrin 0x0f: {e:?}"))?;
        let buy_cmd = extract_bypass_matching(&st_html.html, "buy")
            .ok_or_else(|| "Sabrin (7060) missing buy bypass".to_string())?;
        let seq_pl = client.next_seq();
        client.bypass(&buy_cmd)?;
        let pl_pkt = client
            .wait_packet(seq_pl, timeout, |p| p.opcode == Some(0x11))
            .map_err(|e| format!("sabrin_buylist_0x11: {e}"))?;
        let _ = client.wait_packet(pl_pkt.seq.saturating_add(1), Duration::from_millis(400), |p| p.opcode == Some(0x25));
        let pl = decode_purchase_list(&pl_pkt.body).map_err(|e| format!("Sabrin decode 0x11: {e:?}"))?;
        let seq_sg = client.next_seq();
        client.bypass(&format!("admin-give-adena {CAT_CHAR_NAME} 2000000"))?;
        client
            .wait_packet(seq_sg, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| format!("sabrin_give_adena_0x1b: {e}"))?;
        let ad_avail = db_char_adena_ro(db_path, CAT_CHAR_NAME)?;
        let (item_id, price) = pl
            .entries
            .iter()
            .copied()
            .filter(|&(_, pr)| pr > 0 && pr <= ad_avail)
            .min_by_key(|&(_, pr)| pr)
            .ok_or_else(|| {
                format!(
                    "Sabrin has no item priced <= {ad_avail} Adena (entries={}, sample={:?})",
                    pl.entries.len(),
                    &pl.entries[..pl.entries.len().min(5)]
                )
            })?;
        let qty_pre = db_char_item_qty_ro(db_path, CAT_CHAR_NAME, item_id)?;
        let ad_pre_buy = db_char_adena_ro(db_path, CAT_CHAR_NAME)?;
        let mut buy_buf = Vec::with_capacity(17);
        buy_buf.push(0x1f);
        buy_buf.extend_from_slice(&pl.list_id.to_le_bytes());
        buy_buf.extend_from_slice(&1i32.to_le_bytes());
        buy_buf.extend_from_slice(&item_id.to_le_bytes());
        buy_buf.extend_from_slice(&1i32.to_le_bytes());
        let seq_buy = client.next_seq();
        client.send_raw(&buy_buf)?;
        client
            .wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| {
                let ops: Vec<_> = client.packets_from(seq_buy).map(|p| (p.seq, p.opcode)).collect();
                format!("sabrin_buy_0x1b: {e} ops={ops:?}")
            })?;
        client.pump(Duration::from_millis(250));
        let qty_post = db_char_item_qty_ro(db_path, CAT_CHAR_NAME, item_id)?;
        let ad_post_buy = db_char_adena_ro(db_path, CAT_CHAR_NAME)?;
        if qty_post != qty_pre + 1 || ad_post_buy != ad_pre_buy - price {
            return Err(format!(
                "Sabrin buy DB mismatch item={item_id} qty={qty_pre}->{qty_post} adena={ad_pre_buy}->{ad_post_buy} price={price}"
            ));
        }
        let buy_msg = format!("sabrin_7060_buy(item={item_id},price={price},qty={qty_pre}->{qty_post})");

        // Probe ALL 10 spawn files on disk (9 non-mobius + c4_mobius_monsters.json).
        let mut verified = 0usize;
        let mut issues = Vec::new();
        for s in CROSS_REF_SPAWN_FILE_SAMPLES {
            let seq_tp = match teleport_and_sync_aoi(&mut client, s.x, s.y, s.z, timeout) {
                Ok(seq) => seq,
                Err(e) => {
                    issues.push(format!("{}:{}(tp:{e})", s.spawn_file, s.npc_id));
                    continue;
                }
            };
            let npc_opt = match find_nearest_npc_strict(
                &client,
                seq_tp,
                s.name,
                |n| n.template_id == s.wire_id && dist_2d(n.x, n.y, s.x, s.y) <= 2500.0,
                s.x,
                s.y,
            ) {
                Ok(o) => o,
                Err(e) => {
                    issues.push(format!("{}:{}(decode:{e})", s.spawn_file, s.npc_id));
                    continue;
                }
            };
            let Some(npc) = npc_opt else {
                issues.push(format!("{}:{}(not_in_aoi)", s.spawn_file, s.npc_id));
                continue;
            };
            if s.attackable_mob {
                if npc.attackable == 1 {
                    verified += 1;
                } else {
                    issues.push(format!("{}:{}(expected_attackable_got_{})", s.spawn_file, s.npc_id, npc.attackable));
                }
            } else {
                let seq_t = client.next_seq();
                if let Err(e) = select_target(&mut client, npc.object_id, npc.x, npc.y, npc.z, timeout)
                    .and_then(|()| client.action(npc.object_id, npc.x, npc.y, npc.z, false))
                {
                    issues.push(format!("{}:{}(talk:{e})", s.spawn_file, s.npc_id));
                    continue;
                }
                match client.wait_packet(seq_t, timeout, |p| p.opcode == Some(0x0f)) {
                    Ok(pkt) => {
                        let _ = client.wait_packet(pkt.seq.saturating_add(1), Duration::from_millis(300), |p| p.opcode == Some(0x25));
                        match decode_npc_html_message(&pkt.body) {
                            Ok(html) if html.npc_object_id == npc.object_id && html.html.to_ascii_lowercase().contains("<html") => {
                                verified += 1;
                            }
                            Ok(html) => issues.push(format!("{}:{}(bad_html obj={} vs {})", s.spawn_file, s.npc_id, html.npc_object_id, npc.object_id)),
                            Err(e) => issues.push(format!("{}:{}(decode_html:{e:?})", s.spawn_file, s.npc_id)),
                        }
                    }
                    Err(e) => issues.push(format!("{}:{}(no_html:{e})", s.spawn_file, s.npc_id)),
                }
            }
        }
        if !issues.is_empty() || verified != CROSS_REF_SPAWN_FILE_SAMPLES.len() {
            return Err(format!("spawn_file_samples={verified}/{}: {}", CROSS_REF_SPAWN_FILE_SAMPLES.len(), issues.join(", ")));
        }
        Ok(format!("spawn_files_live={verified}/{} neg_0x7fff0002=0x25 {buy_msg}", CROSS_REF_SPAWN_FILE_SAMPLES.len()))
    })();

    match (xref_static_res, xref_live_res) {
        (Ok(stat_msg), Ok(live_msg)) => ctx.pass_with_rule(
            "town_npcs::content_cross_reference_integrity",
            GROUP,
            "content.cross_reference_integrity",
            format!("{stat_msg}; live: {live_msg}"),
        ),
        (Err(stat_err), Ok(live_msg)) => ctx.fail(
            "town_npcs::content_cross_reference_integrity",
            GROUP,
            None,
            Some("content.cross_reference_integrity"),
            "Static cross-reference integrity failed",
            Some(format!("{stat_err}; live: {live_msg}")),
        ),
        (Ok(stat_msg), Err(live_err)) => ctx.fail(
            "town_npcs::content_cross_reference_integrity",
            GROUP,
            None,
            Some("content.cross_reference_integrity"),
            "Live cross-referenced NPC verification failed",
            Some(format!("{live_err}; static={stat_msg}")),
        ),
        (Err(stat_err), Err(live_err)) => ctx.fail(
            "town_npcs::content_cross_reference_integrity",
            GROUP,
            None,
            Some("content.cross_reference_integrity"),
            "Static and live cross-reference checks both failed",
            Some(format!("{stat_err}; {live_err}")),
        ),
    }

    // ------------------------------------------------------------------
    // 3. Independent live E2E for d1.content_audit_coverage
    //    (spawn_defs via Tanukia 5062 + skill_rows 0x48 neg/pos + grand_boss 12001/12002)
    // ------------------------------------------------------------------
    let coverage_live_res: Result<String, String> = (|| {
        // Pillar 1 (spawn_defs) + Pillar 2 negative (skill_rows):
        // Tanukia (5062, Lv 8, no active skills, disjoint from Keltir 545 and Roko 5065) dies with zero 0x48.
        admin_set_level_and_sync(&mut client, 10, timeout)?;
        admin_full_buff_and_drain(&mut client, timeout)?;
        let seq_tp_tan = teleport_and_sync_aoi(
            &mut client,
            TANUKIA_POS.0,
            TANUKIA_POS.1,
            TANUKIA_POS.2,
            timeout,
        )
        .map_err(|e| format!("tp_tanukia: {e}"))?;
        let tanukia = find_nearest_npc_strict(
            &client,
            seq_tp_tan,
            "Tanukia (5062)",
            |n| {
                n.template_id == TANUKIA_ID
                    && n.attackable == 1
                    && dist_2d(n.x, n.y, TANUKIA_POS.0, TANUKIA_POS.1) <= 2500.0
            },
            TANUKIA_POS.0,
            TANUKIA_POS.1,
        )?
        .ok_or_else(|| "Tanukia (5062) not in Elven AoI".to_string())?;
        let seq_tan = client.next_seq();
        select_target(&mut client, tanukia.object_id, tanukia.x, tanukia.y, tanukia.z, timeout)
            .map_err(|e| format!("tanukia_select_target: {e}"))?;
        let tan_deadline = Instant::now() + Duration::from_secs(15);
        let mut saw_tan_die = false;
        while Instant::now() < tan_deadline {
            client.attack(tanukia.object_id, tanukia.x, tanukia.y, tanukia.z, false)?;
            if client
                .wait_packet(seq_tan, Duration::from_millis(1000), |p| {
                    p.opcode == Some(0x06)
                        && decode_die(&p.body).is_ok_and(|d| d.object_id == tanukia.object_id)
                })
                .is_ok()
            {
                saw_tan_die = true;
                break;
            }
        }
        if !saw_tan_die {
            return Err(format!("Tanukia (5062, obj={}) did not emit Die (0x06) within 15s", tanukia.object_id));
        }
        if client.packets_from(seq_tan).any(|p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == tanukia.object_id)
        }) {
            return Err("no-skill Tanukia (5062) unexpectedly emitted MagicSkillUse (0x48)".to_string());
        }

        // Pillar 2 positive (skill_rows): Monster Eye Tracker (331, Lv 10) casts bound skill 4151/4160.
        let seq_tp_eye = teleport_and_sync_aoi(
            &mut client,
            MONSTER_EYE_TRACKER_POS.0,
            MONSTER_EYE_TRACKER_POS.1,
            MONSTER_EYE_TRACKER_POS.2,
            timeout,
        )
        .map_err(|e| format!("tp_eye: {e}"))?;
        let eye = find_nearest_npc_strict(
            &client,
            seq_tp_eye,
            "Monster Eye Tracker (331)",
            |n| {
                n.template_id == MONSTER_EYE_TRACKER_ID
                    && n.attackable == 1
                    && dist_2d(n.x, n.y, MONSTER_EYE_TRACKER_POS.0, MONSTER_EYE_TRACKER_POS.1) <= 2500.0
            },
            MONSTER_EYE_TRACKER_POS.0,
            MONSTER_EYE_TRACKER_POS.1,
        )?
        .ok_or_else(|| "Monster Eye Tracker (331) not in Dwarven AoI".to_string())?;
        let seq_eye = client.next_seq();
        select_target(&mut client, eye.object_id, eye.x, eye.y, eye.z, timeout)
            .map_err(|e| format!("eye_select_target: {e}"))?;
        client.attack(eye.object_id, eye.x, eye.y, eye.z, false)?;
        client.pump(Duration::from_millis(200));
        client.move_to(
            eye.x.saturating_add(300),
            eye.y,
            eye.z,
            MONSTER_EYE_TRACKER_POS.0,
            MONSTER_EYE_TRACKER_POS.1,
            MONSTER_EYE_TRACKER_POS.2,
        )?;
        let skill_pkt = client
            .wait_packet(seq_eye, Duration::from_secs(12), |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| {
                        m.actor_id == eye.object_id && (m.skill_id == 4151 || m.skill_id == 4160)
                    })
            })
            .map_err(|e| format!("Monster Eye Tracker (331, obj={}) did not cast bound skill 4151/4160: {e}", eye.object_id))?;
        let msu = decode_magic_skill_use(&skill_pkt.body)
            .map_err(|e| format!("decode MagicSkillUse (0x48): {e:?}"))?;

        // Pillar 3 (grand_boss live): passive Queen Ant Larva (12002) refuses combat,
        // while Queen Ant (12001) actively retaliates (boss-originated 0x05 or 0x48).
        admin_set_level_and_sync(&mut client, 40, timeout)?;
        admin_full_buff_and_drain(&mut client, timeout)?;
        const QUEEN_ANT_LARVA_POS: (i32, i32, i32) = (-21_600, 179_482, -5_846);
        let seq_tp_larva = teleport_and_sync_aoi(
            &mut client,
            QUEEN_ANT_LARVA_POS.0,
            QUEEN_ANT_LARVA_POS.1,
            QUEEN_ANT_LARVA_POS.2,
            timeout,
        )
        .map_err(|e| format!("tp_larva: {e}"))?;
        let larva = find_nearest_npc_strict(
            &client,
            seq_tp_larva,
            "Queen Ant Larva (12002)",
            |n| {
                n.template_id == QUEEN_ANT_LARVA_ID
                    && dist_2d(n.x, n.y, QUEEN_ANT_LARVA_POS.0, QUEEN_ANT_LARVA_POS.1) <= 2500.0
            },
            QUEEN_ANT_LARVA_POS.0,
            QUEEN_ANT_LARVA_POS.1,
        )?
        .ok_or_else(|| "Queen Ant Larva (12002) not in larva chamber AoI".to_string())?;
        let seq_larva = client.next_seq();
        select_target(&mut client, larva.object_id, larva.x, larva.y, larva.z, timeout)
            .map_err(|e| format!("larva_select_target: {e}"))?;
        client.attack(larva.object_id, larva.x, larva.y, larva.z, false)?;
        client.pump(Duration::from_millis(1000));
        let larva_retaliated = client.packets_from(seq_larva).any(|p| {
            (p.opcode == Some(0x05)
                && decode_attack_header(&p.body).is_some_and(|(src, _, _, _)| src == larva.object_id))
                || (p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == larva.object_id))
        });
        let larva_died = client.packets_from(seq_larva).any(|p| {
            p.opcode == Some(0x06)
                && decode_die(&p.body).is_ok_and(|d| d.object_id == larva.object_id)
        });
        if larva_retaliated || larva_died {
            return Err(format!("passive grand boss 12002 violated combat refusal (retaliated={larva_retaliated}, died={larva_died})"));
        }

        let seq_tp_qa = teleport_and_sync_aoi(
            &mut client,
            QUEEN_ANT_POS.0,
            QUEEN_ANT_POS.1,
            QUEEN_ANT_POS.2,
            timeout,
        )
        .map_err(|e| format!("tp_qa: {e}"))?;
        let qa = find_nearest_npc_strict(
            &client,
            seq_tp_qa,
            "Queen Ant (12001)",
            |n| {
                n.template_id == QUEEN_ANT_ID
                    && n.attackable == 1
                    && dist_2d(n.x, n.y, QUEEN_ANT_POS.0, QUEEN_ANT_POS.1) <= 2500.0
            },
            QUEEN_ANT_POS.0,
            QUEEN_ANT_POS.1,
        )?
        .ok_or_else(|| "Queen Ant (12001) not in lair AoI".to_string())?;
        let seq_qa = client.next_seq();
        select_target(&mut client, qa.object_id, qa.x, qa.y, qa.z, timeout)
            .map_err(|e| format!("qa_select_target: {e}"))?;
        client.attack(qa.object_id, qa.x, qa.y, qa.z, false)?;
        let qa_retal_pkt = client
            .wait_packet(seq_qa, Duration::from_secs(12), |p| {
                (p.opcode == Some(0x05)
                    && decode_attack_header(&p.body)
                        .is_some_and(|(src, dst, _, _)| src == qa.object_id && dst == actor_id))
                    || (p.opcode == Some(0x48)
                        && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == qa.object_id))
            })
            .map_err(|e| {
                format!(
                    "Queen Ant (12001, obj={}) did not retaliate (no boss-originated 0x05/0x48): {e}",
                    qa.object_id
                )
            })?;
        let qa_retal_kind = match qa_retal_pkt.opcode {
            Some(0x05) => "attack".to_string(),
            Some(0x48) => {
                let m = decode_magic_skill_use(&qa_retal_pkt.body)
                    .map_err(|e| format!("decode Queen Ant 0x48: {e:?}"))?;
                format!("skill:{}", m.skill_id)
            }
            other => return Err(format!("unexpected Queen Ant retaliation opcode: {other:?}")),
        };

        Ok(format!(
            "spawn_defs_live=ok tanukia_5062_no_0x48=ok skill_331_cast={}(lv={}) gb_12001_retal={qa_retal_kind} gb_12002_refused=ok",
            msu.skill_id, msu.skill_level
        ))
    })();

    match (content_audit_coverage_res, coverage_live_res) {
        (Ok(stat_msg), Ok(live_msg)) => ctx.pass_with_rule(
            "town_npcs::content_audit_coverage",
            GROUP,
            "content.audit_coverage",
            format!("content-audit coverage matched: {stat_msg}; live: {live_msg}"),
        ),
        (Err(stat_err), Ok(live_msg)) => ctx.fail(
            "town_npcs::content_audit_coverage",
            GROUP,
            None,
            Some("content.audit_coverage"),
            "Content audit coverage drift between data/ and content-audit.json",
            Some(format!("{stat_err}; live: {live_msg}")),
        ),
        (Ok(stat_msg), Err(live_err)) => ctx.fail(
            "town_npcs::content_audit_coverage",
            GROUP,
            None,
            Some("content.audit_coverage"),
            "Live coverage pillar verification failed (spawn_defs / skill_rows / grand_boss)",
            Some(format!("{live_err}; static={stat_msg}")),
        ),
        (Err(stat_err), Err(live_err)) => ctx.fail(
            "town_npcs::content_audit_coverage",
            GROUP,
            None,
            Some("content.audit_coverage"),
            "Static and live content audit coverage checks both failed",
            Some(format!("{stat_err}; {live_err}")),
        ),
    }

    let _ = client.logout_and_close_ack(timeout);
}

fn db_quest_state_ro(
    db_path: &Path,
    char_name: &str,
    quest_id: i32,
) -> Result<Option<(String, String)>, String> {
    let conn = open_db_readonly(db_path)?;
    match conn.query_row(
        "SELECT q.state, q.variables FROM character_quests q \
         JOIN characters c ON c.id = q.characterId \
         WHERE c.name = ?1 AND q.questId = ?2",
        rusqlite::params![char_name, quest_id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    ) {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("db_quest_state_ro({char_name}, q{quest_id}): {e}")),
    }
}

fn db_char_class_ro(db_path: &Path, char_name: &str) -> Result<i32, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT classId FROM characters WHERE name = ?1",
        [char_name],
        |r| r.get(0),
    )
    .map_err(|e| format!("db_char_class_ro({char_name}): {e}"))
}

fn quest_cond_from_vars(vars_json: &str) -> i32 {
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

fn probe_quest_list_ids(client: &mut C4WireClient, timeout: Duration) -> Result<Vec<i32>, String> {
    let seq = client.next_seq();
    client.quest_list()?;
    let pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x80))
        .map_err(|e| format!("wait QuestList (0x80): {e}"))?;
    let entries = decode_quest_list(&pkt.body).map_err(|e| format!("decode 0x80: {e:?}"))?;
    Ok(entries.into_iter().map(|e| e.quest_id).collect())
}

fn probe_open_admin(client: &mut C4WireClient, timeout: Duration) -> Result<(), String> {
    let seq = client.next_seq();
    client.say(".admin", 0, None)?;
    let pkt = client.wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))?;
    let _ = client.wait_packet(pkt.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25));
    Ok(())
}

fn probe_talk_quest_npc(
    client: &mut C4WireClient,
    npc_id: i32,
    label: &str,
    x: i32,
    y: i32,
    z: i32,
    timeout: Duration,
) -> Result<(i32, String), String> {
    let seq_tp = teleport_and_sync_aoi(client, x, y, z, timeout)?;
    let npc = find_nearest_npc_strict(
        client,
        seq_tp,
        label,
        |n| n.template_id == npc_id && dist_2d(n.x, n.y, x, y) <= 2500.0,
        x,
        y,
    )?
    .ok_or_else(|| format!("{label}(id_{npc_id}_not_in_aoi)"))?;
    let seq_talk = client.next_seq();
    select_target(client, npc.object_id, npc.x, npc.y, npc.z, timeout)?;
    client.action(npc.object_id, npc.x, npc.y, npc.z, false)?;
    let h_pkt = client.wait_packet(seq_talk, timeout, |p| p.opcode == Some(0x0f))?;
    let _ = client.wait_packet(h_pkt.seq.saturating_add(1), Duration::from_millis(500), |p| {
        p.opcode == Some(0x25)
    });
    let html = decode_npc_html_message(&h_pkt.body).map_err(|e| format!("{label}(html:{e:?})"))?;
    if html.npc_object_id != npc.object_id {
        return Err(format!(
            "{label}(html_wrong_obj:{}!={})",
            html.npc_object_id, npc.object_id
        ));
    }
    let sub_link = extract_bypass_matching(&html.html, &format!("{npc_id}-quest"))
        .or_else(|| extract_bypass_matching(&html.html, "gatekeeper-quest"));
    let final_html = if let Some(q_cmd) = sub_link {
        let seq_q = client.next_seq();
        client.bypass(&q_cmd)?;
        let q_pkt = client.wait_packet(seq_q, timeout, |p| p.opcode == Some(0x0f))?;
        let _ = client.wait_packet(q_pkt.seq.saturating_add(1), Duration::from_millis(500), |p| {
            p.opcode == Some(0x25)
        });
        let q_html =
            decode_npc_html_message(&q_pkt.body).map_err(|e| format!("{label}(quest_html:{e:?})"))?;
        if q_html.npc_object_id != npc.object_id {
            return Err(format!(
                "{label}(quest_reply_wrong_obj:{}!={})",
                q_html.npc_object_id, npc.object_id
            ));
        }
        q_html.html
    } else {
        // Pure quest NPCs take `NpcDialogRoute::QuestDirect` and emit the quest page directly on Action.
        let lower0 = html.html.to_ascii_lowercase();
        if !lower0.contains("<html")
            || lower0.contains("greetings, traveler")
            || lower0.contains("what brings you here today")
        {
            let snip: String = html.html.chars().take(160).collect();
            return Err(format!("{label}(missing_quest_bypass html={snip:?})"));
        }
        html.html
    };
    let lower = final_html.to_ascii_lowercase();
    if !lower.contains("<html") || lower.contains("greetings, traveler") {
        let snip: String = final_html.chars().take(160).collect();
        return Err(format!("{label}(quest_reply_stub html={snip:?})"));
    }
    Ok((npc.object_id, final_html))
}

/// Sends a positive quest bypass and strictly drains the full `[NpcHtmlMessage 0x0f, ActionFailed 0x25]`
/// reply barrier (skipping any preceding `QuestList 0x80` emitted by `handle_bypass_quest`).
fn probe_send_quest_bypass_expect_html(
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
fn probe_send_rejected_quest_bypass(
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

fn run_q325_live_probe(db_path: &Path, game_port: u16, timeout: Duration) -> Result<String, String> {
    const ACC: &str = "headless_qprb";
    const CH: &str = "HeadlessQprb1";
    const CURTIS_POS: (i32, i32, i32) = (-14_005, 126_542, -3_148);
    const VARSAK_POS: (i32, i32, i32) = (-14_977, 126_035, -3_143);
    const ZOMBIE_WARRIOR_POS: (i32, i32, i32) = (-20_696, 141_176, -3_896);

    let (mut c, _) = ensure_char(game_port, ACC, CH, timeout)
        .and_then(|()| login_and_read(game_port, ACC, true, 150, timeout))?;
    let res = (|| -> Result<String, String> {
        probe_open_admin(&mut c, timeout)?;

        // Negative control 1: fresh Lv1 refused by Curtis (7336) for Q325 (min_level=15).
        let (curtis_lv1_obj, lv1_html) = probe_talk_quest_npc(
            &mut c,
            7336,
            "Curtis (Q325 lv1)",
            CURTIS_POS.0,
            CURTIS_POS.1,
            CURTIS_POS.2,
            timeout,
        )?;
        if lv1_html.contains("quest 325 start") {
            return Err("q325_lv1_offered_start".to_string());
        }
        let lv1_ids = probe_send_rejected_quest_bypass(&mut c, "quest 325 start", timeout)?;
        let _ = curtis_lv1_obj;
        if lv1_ids.contains(&325) || db_quest_state_ro(db_path, CH, 325)?.is_some() {
            return Err("q325_lv1_accepted_illegally".to_string());
        }

        // Level to 35 + full buff for deterministic fast kill on Lv22 Zombie Warrior (458).
        admin_set_level_and_sync(&mut c, 35, timeout)?;
        admin_full_buff_and_drain(&mut c, timeout)?;

        // Accept Q325 at Curtis (7336).
        let (curtis_obj, offer_html) = probe_talk_quest_npc(
            &mut c,
            7336,
            "Curtis (Q325 start)",
            CURTIS_POS.0,
            CURTIS_POS.1,
            CURTIS_POS.2,
            timeout,
        )?;
        if !offer_html.contains("quest 325 start") {
            return Err(format!("q325_missing_start_link:{offer_html:.160}"));
        }
        let _ = probe_send_quest_bypass_expect_html(&mut c, curtis_obj, "quest 325 start", timeout)?;
        if !probe_quest_list_ids(&mut c, timeout)?.contains(&325) {
            return Err("q325_not_in_quest_list_after_start".to_string());
        }
        let (st0, vars0) = db_quest_state_ro(db_path, CH, 325)?
            .ok_or_else(|| "q325_missing_db_row_after_start".to_string())?;
        if !st0.eq_ignore_ascii_case("started") || quest_cond_from_vars(&vars0) != 1 {
            return Err(format!("q325_bad_start_state:st={st0} vars={vars0}"));
        }

        // Negative control 2: invalid event & wrong-NPC sell_parts at Curtis (7336).
        let adena_neg = read_db_adena(db_path, CH)?;
        let _ = probe_send_rejected_quest_bypass(&mut c, "quest 325 bogus_event", timeout)?;
        let _ = probe_send_rejected_quest_bypass(&mut c, "quest 325 sell_parts", timeout)?;
        let (_, vars_neg) = db_quest_state_ro(db_path, CH, 325)?
            .ok_or_else(|| "q325_row_missing_after_neg".to_string())?;
        if quest_cond_from_vars(&vars_neg) != 1 || read_db_adena(db_path, CH)? != adena_neg {
            return Err("q325_wrong_npc_or_bogus_event_mutated_state".to_string());
        }

        // Progress Step 1: talk to Varsak (7434) -> cond=2 + Anatomy Diagram (1349).
        let _ = probe_talk_quest_npc(
            &mut c,
            7434,
            "Samed (Q325 step1)",
            VARSAK_POS.0,
            VARSAK_POS.1,
            VARSAK_POS.2,
            timeout,
        )?;
        let (_, vars1) = db_quest_state_ro(db_path, CH, 325)?
            .ok_or_else(|| "q325_missing_row_after_samed".to_string())?;
        if quest_cond_from_vars(&vars1) != 2 || db_char_item_qty_ro(db_path, CH, 1349)? != 1 {
            return Err(format!(
                "q325_samed_step1_failed: vars={vars1} diagram_1349={}",
                db_char_item_qty_ro(db_path, CH, 1349)?
            ));
        }

        // Progress Step 2: real kill on Zombie Warrior (458) -> guaranteed 100% part drop (1350/1351/1352).
        let seq_mob = teleport_and_sync_aoi(
            &mut c,
            ZOMBIE_WARRIOR_POS.0,
            ZOMBIE_WARRIOR_POS.1,
            ZOMBIE_WARRIOR_POS.2,
            timeout,
        )?;
        let mob = find_nearest_npc_strict(
            &mut c,
            seq_mob,
            "Zombie Warrior (458)",
            |n| n.template_id == 458 && dist_2d(n.x, n.y, ZOMBIE_WARRIOR_POS.0, ZOMBIE_WARRIOR_POS.1) <= 2500.0,
            ZOMBIE_WARRIOR_POS.0,
            ZOMBIE_WARRIOR_POS.1,
        )?
        .ok_or_else(|| "q325_zombie_warrior_458_not_in_aoi".to_string())?;
        // Close distance if mob spawned far inside AOI so attack connects immediately.
        let mut mob = mob;
        if dist_2d(mob.x, mob.y, ZOMBIE_WARRIOR_POS.0, ZOMBIE_WARRIOR_POS.1) > 150.0 {
            let seq_near = teleport_and_sync_aoi(&mut c, mob.x, mob.y, mob.z, timeout)?;
            if let Some(m2) = find_nearest_npc_strict(
                &c,
                seq_near,
                "Zombie Warrior (458 near)",
                |n| n.object_id == mob.object_id,
                mob.x,
                mob.y,
            )? {
                mob = m2;
            }
        }
        let seq_atk = c.next_seq();
        select_target(&mut c, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
        let kill_deadline = Instant::now() + Duration::from_secs(25);
        let mut killed = false;
        while Instant::now() < kill_deadline {
            c.attack(mob.object_id, mob.x, mob.y, mob.z, false)?;
            if c.wait_packet(seq_atk, Duration::from_millis(1000), |p| {
                p.opcode == Some(0x06)
                    && decode_die(&p.body).is_ok_and(|d| d.object_id == mob.object_id)
            })
            .is_ok()
            {
                killed = true;
                break;
            }
        }
        if !killed {
            return Err(format!(
                "q325_wait_458_die: timed out killing mob obj={} at ({},{},{})",
                mob.object_id, mob.x, mob.y, mob.z
            ));
        }
        let c1350 = db_char_item_qty_ro(db_path, CH, 1350)?;
        let c1351 = db_char_item_qty_ro(db_path, CH, 1351)?;
        let c1352 = db_char_item_qty_ro(db_path, CH, 1352)?;
        if c1350 + c1351 + c1352 < 1 {
            return Err("q325_458_kill_dropped_zero_quest_parts".to_string());
        }
        let expected_payout = c1350 * 30 + c1351 * 20 + c1352 * 20;

        // Turn-in / cashout at Varsak (7434): verify exact canonical Adena payout and part consumption.
        let (varsak_obj, _) = probe_talk_quest_npc(
            &mut c,
            7434,
            "Samed (Q325 cashout)",
            VARSAK_POS.0,
            VARSAK_POS.1,
            VARSAK_POS.2,
            timeout,
        )?;
        let adena_pre = read_db_adena(db_path, CH)?;
        let _ = probe_send_quest_bypass_expect_html(&mut c, varsak_obj, "quest 325 sell_parts", timeout)?;
        let adena_post = read_db_adena(db_path, CH)?;
        if adena_post - adena_pre != expected_payout {
            return Err(format!(
                "q325_sell_parts_payout_mismatch: {adena_pre}->{adena_post} expected +{expected_payout} (1350={c1350},1351={c1351},1352={c1352})"
            ));
        }
        for part in [1350, 1351, 1352] {
            let rem = db_char_item_qty_ro(db_path, CH, part)?;
            if rem != 0 {
                return Err(format!("q325_part_{part}_not_consumed:{rem}"));
            }
        }

        // Quit Q325 at Varsak (7434) -> reclaim 1349 and remove from QuestList & DB.
        let _ = probe_send_quest_bypass_expect_html(&mut c, varsak_obj, "quest 325 quit", timeout)?;
        if db_char_item_qty_ro(db_path, CH, 1349)? != 0 {
            return Err("q325_quit_did_not_reclaim_1349".to_string());
        }
        if probe_quest_list_ids(&mut c, timeout)?.contains(&325) {
            return Err("q325_still_in_quest_list_after_quit".to_string());
        }
        if let Some((st_after, _)) = db_quest_state_ro(db_path, CH, 325)? {
            if !st_after.eq_ignore_ascii_case("created") {
                return Err(format!("q325_bad_state_after_quit:{st_after}"));
            }
        }

        Ok(format!("Q325(kill458,payout+{expected_payout},quit_reclaim=ok)"))
    })();
    let _ = c.logout_and_close_ack(timeout);
    res
}

fn run_q212_live_probe(db_path: &Path, game_port: u16, timeout: Duration) -> Result<String, String> {
    const ACC: &str = "headless_qprb2";
    const CH: &str = "HeadlessQprb2";
    const HANNAVALT_POS: (i32, i32, i32) = (85_655, 146_471, -3_399);
    const TANFORD_POS: (i32, i32, i32) = (-6_774, 202_086, -3_649);

    let (mut c, _) = ensure_char(game_port, ACC, CH, timeout)
        .and_then(|()| login_and_read(game_port, ACC, true, 150, timeout))?;
    let res = (|| -> Result<String, String> {
        probe_open_admin(&mut c, timeout)?;

        // Negative control 1: fresh Lv1 Human Fighter (classId=0) refused at Hannavalt (7109).
        let (han_neg_obj, neg_html) = probe_talk_quest_npc(
            &mut c,
            7109,
            "Hannavalt (Q212 lv1 neg)",
            HANNAVALT_POS.0,
            HANNAVALT_POS.1,
            HANNAVALT_POS.2,
            timeout,
        )?;
        if neg_html.contains("quest 212 start") {
            return Err("q212_lv1_fighter_offered_start".to_string());
        }
        let neg_ids = probe_send_rejected_quest_bypass(&mut c, "quest 212 start", timeout)?;
        let _ = han_neg_obj;
        if neg_ids.contains(&212) || db_quest_state_ro(db_path, CH, 212)?.is_some() {
            return Err("q212_lv1_fighter_accepted_illegally".to_string());
        }

        // Transfer to Human Knight (classId=4) and Lv35 via admin bypasses.
        admin_set_level_and_sync(&mut c, 35, timeout)?;
        // Re-open .admin so `using_admin` is active after talking to Hannavalt (7109).
        probe_open_admin(&mut c, timeout)?;
        let seq_cc = c.next_seq();
        c.bypass("change-class 4")?;
        let _ = c.wait_packet(seq_cc, timeout, |p| p.opcode == Some(0x04));
        if db_char_class_ro(db_path, CH)? != 4 {
            return Err(format!(
                "q212_change_class_4_failed: classId={}",
                db_char_class_ro(db_path, CH)?
            ));
        }

        // Accept Q212 at Hannavalt (7109).
        let (han_obj, offer_html) = probe_talk_quest_npc(
            &mut c,
            7109,
            "Hannavalt (Q212 start)",
            HANNAVALT_POS.0,
            HANNAVALT_POS.1,
            HANNAVALT_POS.2,
            timeout,
        )?;
        if !offer_html.contains("quest 212 start") {
            return Err(format!("q212_missing_start_link:{offer_html:.160}"));
        }
        let _ = probe_send_quest_bypass_expect_html(&mut c, han_obj, "quest 212 start", timeout)?;
        if !probe_quest_list_ids(&mut c, timeout)?.contains(&212) {
            return Err("q212_not_in_quest_list_after_start".to_string());
        }
        let (st0, vars0) = db_quest_state_ro(db_path, CH, 212)?
            .ok_or_else(|| "q212_missing_db_row_after_start".to_string())?;
        if !st0.eq_ignore_ascii_case("started") || quest_cond_from_vars(&vars0) != 1 {
            return Err(format!("q212_bad_start_state: st={st0} vars={vars0}"));
        }

        // Step 1: Sir Aron Tanford (7653) -> handin -> cond=2 + Old Knight's Sword (3027).
        let (tan_obj, tan_html) = probe_talk_quest_npc(
            &mut c,
            7653,
            "Tanford (Q212 step1)",
            TANFORD_POS.0,
            TANFORD_POS.1,
            TANFORD_POS.2,
            timeout,
        )?;
        if !tan_html.contains("quest 212 handin") {
            return Err(format!("q212_tanford_missing_handin:{tan_html:.160}"));
        }
        let _ = probe_send_quest_bypass_expect_html(&mut c, tan_obj, "quest 212 handin", timeout)?;
        let (_, vars1) = db_quest_state_ro(db_path, CH, 212)?
            .ok_or_else(|| "q212_missing_row_after_tanford".to_string())?;
        if quest_cond_from_vars(&vars1) != 2 || db_char_item_qty_ro(db_path, CH, 3027)? != 1 {
            return Err(format!(
                "q212_tanford_step1_failed: vars={vars1} sword_3027={}",
                db_char_item_qty_ro(db_path, CH, 3027)?
            ));
        }

        // Negative control 2: premature handin at Tanford without report piece (2635).
        let _ = probe_send_rejected_quest_bypass(&mut c, "quest 212 handin", timeout)?;
        let (_, vars_neg) = db_quest_state_ro(db_path, CH, 212)?
            .ok_or_else(|| "q212_row_lost_after_premature_handin".to_string())?;
        if quest_cond_from_vars(&vars_neg) != 2 || db_char_item_qty_ro(db_path, CH, 3027)? != 1 {
            return Err("q212_premature_handin_mutated_state".to_string());
        }

        // Abort via QuestAbort (0x64) -> reclaim temporary tool 3027 and remove from QuestList & DB.
        let seq_ab = c.next_seq();
        c.quest_abort(212)?;
        let _ = c.wait_packet(seq_ab, timeout, |p| p.opcode == Some(0x80))?;
        if probe_quest_list_ids(&mut c, timeout)?.contains(&212) {
            return Err("q212_still_in_quest_list_after_abort".to_string());
        }
        if db_char_item_qty_ro(db_path, CH, 3027)? != 0 {
            return Err("q212_abort_did_not_reclaim_3027".to_string());
        }
        if let Some((st_ab, _)) = db_quest_state_ro(db_path, CH, 212)? {
            if !st_ab.eq_ignore_ascii_case("created") {
                return Err(format!("q212_bad_state_after_abort:{st_ab}"));
            }
        }

        Ok("Q212(class4,step1_sword3027,neg_handin,abort_reclaim=ok)".to_string())
    })();
    let _ = c.logout_and_close_ack(timeout);
    res
}

fn run_quest_live_npc_e2e_probe(
    db_path: &Path,
    game_port: u16,
    timeout: Duration,
) -> Result<String, String> {
    let q325 = run_q325_live_probe(db_path, game_port, timeout)?;
    let q212 = run_q212_live_probe(db_path, game_port, timeout)?;
    Ok(format!("{q325}; {q212}"))
}

pub fn run(config: &OracleConfig) -> OracleModuleResult {
    let start = Instant::now();
    let mut ctx = OracleCtx::new("town_npcs");
    ctx.set_progress(config.progress);

    // Step A: Catalog audit across ALL 15 C4 towns
    let spawns = match load_non_monster_spawns(&config.data_dir) {
        Ok(s) => s,
        Err(err) => {
            for (cid, rule) in [
                ("town_npcs::npc_spawn_catalogue_audit", "npc.spawn_catalogue_integrity"),
                ("town_npcs::content_cross_reference_integrity", "content.cross_reference_integrity"),
                ("town_npcs::content_audit_coverage", "content.audit_coverage"),
            ] {
                ctx.fail(
                    cid,
                    GROUP,
                    None,
                    Some(rule),
                    "Failed loading NPC spawn files",
                    Some(err.clone()),
                );
            }
            return ctx.into_result(
                &[GROUP],
                u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    };

    let templates_res = load_npc_template_ids(&config.data_dir);

    let mut missing_towns = Vec::new();
    let mut town_summary = Vec::new();
    for town in ALL_C4_TOWNS {
        let nearby = spawns
            .iter()
            .filter(|s| dist_2d(s.x, s.y, town.x, town.y) <= 3500.0)
            .count();
        let has_static_gk = spawns
            .iter()
            .any(|s| s.self_id == town.expected_gk_id && dist_2d(s.x, s.y, town.x, town.y) <= 3500.0);
        if nearby == 0 || (town.static_gk_spawn && !has_static_gk) {
            missing_towns.push(format!(
                "{}(nearby={nearby}, expected_gk={}, static_gk_found={has_static_gk})",
                town.name, town.expected_gk_id
            ));
        } else if town.static_gk_spawn {
            town_summary.push(format!("{}={nearby}(gk:{})", town.name, town.expected_gk_id));
        } else {
            town_summary.push(format!(
                "{}={nearby}(dyn_gk:{})",
                town.name, town.expected_gk_id
            ));
        }
    }
    let spawn_catalogue_static_res: Result<String, String> = if missing_towns.is_empty() {
        Ok(format!(
            "All 15 C4 towns verified (13 static GKs + 2 dynamic GKs): {}",
            town_summary.join(", ")
        ))
    } else {
        Err(missing_towns.join(", "))
    };

    // Executable static vector & catalog audits (live TCP verification completes in Steps E/E2/E.5)
    let (
        static_audits,
        content_audit_coverage_res,
        xref_static_res,
        qavail_static_res,
        qdata_static_res,
    ): (
        Option<StaticAuditOutcome>,
        Result<String, String>,
        Result<String, String>,
        Result<String, String>,
        Result<String, String>,
    ) = if let Ok(templates) = &templates_res {
        let (audits, qavail_res, qdata_res) =
            audit_static_town_and_quest_vectors(config, templates, &spawns);
        let non_monster_missing = count_missing_spawn_refs(&spawns, templates);
        let neg_probe = [SpawnEntry { self_id: 999_999, x: 0, y: 0 }];
        let neg_caught = count_missing_spawn_refs(&neg_probe, templates) == 1;
        let xref_res = if non_monster_missing == 0
            && audits.total_spawn_defs > 0
            && audits.total_spawn_missing == 0
            && neg_caught
        {
            Ok(format!(
                "non_monster_coords={} all_spawn_defs={} templates={} missing=0 neg_ctrl=ok",
                spawns.len(),
                audits.total_spawn_defs,
                templates.len()
            ))
        } else {
            Err(format!(
                "non_monster_missing={non_monster_missing} total_spawn_defs={} total_spawn_missing={} neg_caught={neg_caught}",
                audits.total_spawn_defs, audits.total_spawn_missing
            ))
        };
        let cov_res = audits.content_audit_coverage_res.clone();
        (Some(audits), cov_res, xref_res, qavail_res, qdata_res)
    } else {
        let err = templates_res
            .as_ref()
            .err()
            .cloned()
            .unwrap_or_else(|| "NPC template index failed to load".to_string());
        for (id, rule) in [
            ("town_npcs::content_cross_reference_gap", "content.cross_reference_integrity"),
            ("town_npcs::managed_spawns_gap", "spawn.managed_spawns"),
            ("town_npcs::spawn_catalogue_full_gap", "npc.spawn_catalogue_integrity"),
            ("town_npcs::npc_catalogue_audit", "npc.ai_type_assignment"),
        ] {
            ctx.fail(id, GROUP, None, Some(rule), "Static audit blocked by template load error", Some(err.clone()));
        }
        (
            None,
            Err(format!("Static audit blocked by template load error: {err}")),
            Err(format!("Failed loading NPC templates from data/Npcs/*.json: {err}")),
            Err(err.clone()),
            Err(err),
        )
    };

    // Step B: Live TCP sweep across ALL 15 C4 towns targeting each exact Gatekeeper ID.
    // Pin main server cleanly mid-DAY (UTC cycle +150m, 90m from night on either side);
    // the matching mid-NIGHT verification server runs right after shutdown under the same slot.
    let env = oracle_env();
    let day_offset_ms = match epoch_offset_for_utc_cycle_ms(150 * 60 * 1000) {
        Ok(off) => off,
        Err(err) => {
            ctx.fail(
                "town_npcs::server_boot",
                GROUP,
                None,
                None,
                "Failed computing deterministic mid-day epochOffsetMs",
                Some(err.clone()),
            );
            emit_early_exit_failures(&mut ctx, static_audits, &format!("day_offset: {err}"));
            return ctx.into_result(
                &[GROUP],
                u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    };
    let day_ini = format!("{}\n[General]\nepochOffsetMs = {day_offset_ms}\n", oracle_base_ini_content());
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(day_ini),
        require_observer: false,
        temp_prefix: "l2-oracle-towns-",
        ..HarnessOptions::default()
    };

    let _slot = config.acquire_server_slot();
    let mut harness = match ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(30),
        &env,
    ) {
        Ok(h) => h,
        Err(err) => {
            ctx.fail(
                "town_npcs::server_boot",
                GROUP,
                None,
                None,
                "Failed to spawn isolated base-game l2-server for 15-town sweep",
                Some(err.clone()),
            );
            emit_early_exit_failures(&mut ctx, static_audits, &format!("server_boot: {err}"));
            return ctx.into_result(
                &[GROUP],
                u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    };

    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();
    let timeout = config.timeout;

    // Live SQLite schema check for quest.quest_spawn_ownership (`spawn-radar-session-local`):
    // positive control confirms `character_quests` exists; negative check inspects ALL table names
    // and ALL columns via PRAGMA table_info across every table. Narrowly reports schema absence only
    // (does not rule out schemaless `character_quests.variables` JSON persistence at runtime).
    let radar_schema_res: Result<String, String> = (|| {
        let conn = open_db_readonly(&db_path)?;
        let mut tables_stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
            .map_err(|e| format!("prepare sqlite_master table query: {e}"))?;
        let tables: Vec<String> = tables_stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| format!("query sqlite_master tables: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("collect sqlite_master tables: {e}"))?;
        if !tables.iter().any(|t| t == "character_quests") {
            return Err(format!("positive control failed: character_quests missing from {tables:?}"));
        }
        let mut radar_hits: Vec<String> = Vec::new();
        let mut cq_cols: Vec<String> = Vec::new();
        for tbl in &tables {
            if tbl.to_ascii_lowercase().contains("radar") {
                radar_hits.push(format!("table:{tbl}"));
            }
            let escaped = tbl.replace('"', "\"\"");
            let mut cols_stmt = conn
                .prepare(&format!("PRAGMA table_info(\"{escaped}\")"))
                .map_err(|e| format!("prepare PRAGMA table_info({tbl}): {e}"))?;
            let cols: Vec<String> = cols_stmt
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(|e| format!("query {tbl} cols: {e}"))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("collect {tbl} cols: {e}"))?;
            for c in &cols {
                if c.to_ascii_lowercase().contains("radar") {
                    radar_hits.push(format!("col:{tbl}.{c}"));
                }
            }
            if tbl == "character_quests" {
                cq_cols = cols;
            }
        }
        if !radar_hits.is_empty() {
            return Err(format!("unexpected persisted radar schema item(s): {radar_hits:?}"));
        }
        Ok(format!("tables={} character_quests_cols={cq_cols:?} radar_hits=0", tables.len()))
    })();
    let qavail_live_res = qavail_static_res.and_then(|static_msg| {
        run_live_quest_npc_availability_e2e(game_port, &db_path, timeout)
            .map(|live_msg| format!("{static_msg}; {live_msg}"))
    });
    match qavail_live_res {
        Ok(msg) => ctx.pass_with_rule(
            "town_npcs::quest_npc_availability_gap",
            GROUP,
            "npc.quest_npc_availability",
            msg,
        ),
        Err(err) => ctx.fail(
            "town_npcs::quest_npc_availability_gap",
            GROUP,
            None,
            Some("npc.quest_npc_availability"),
            "Quest NPC availability, live spawn/dialog, or E2E quest playthrough check failed",
            Some(err),
        ),
    }

    let qdata_live_res = qdata_static_res.and_then(|static_msg| {
        run_live_quest_data_integrity_e2e(game_port, &db_path, timeout)
            .map(|live_msg| format!("{static_msg}; {live_msg}"))
    });
    match qdata_live_res {
        Ok(msg) => ctx.pass_with_rule(
            "town_npcs::quest_data_integrity_audit",
            GROUP,
            "npc.quest_content_bindings",
            msg,
        ),
        Err(err) => ctx.fail(
            "town_npcs::quest_data_integrity_audit",
            GROUP,
            None,
            Some("npc.quest_content_bindings"),
            "Quest content integrity or live authored reward E2E check failed",
            Some(err),
        ),
    }

    let radar_live_res = radar_schema_res.and_then(|schema_msg| {
        run_live_quest_radar_session_local_e2e(game_port, &db_path, timeout)
            .map(|live_msg| format!("{schema_msg}; {live_msg}"))
    });
    match radar_live_res {
        Ok(msg) => ctx.pass_with_rule(
            "town_npcs::quest_radar_session_local_schema",
            GROUP,
            "quest.quest_spawn_ownership",
            format!("Live SQLite schema & session-local 0xeb radar E2E passed ({msg})"),
        ),
        Err(err) => ctx.fail(
            "town_npcs::quest_radar_session_local_schema",
            GROUP,
            None,
            Some("quest.quest_spawn_ownership"),
            "Live SQLite schema or session-local quest radar 0xeb E2E check failed",
            Some(err),
        ),
    }

    if let Err(err) = ensure_char(game_port, ACCOUNT, CHAR_NAME, timeout) {
        ctx.fail(
            "town_npcs::char_create",
            GROUP,
            None,
            None,
            "Failed creating character for town sweep",
            Some(err.clone()),
        );
        emit_early_exit_failures(&mut ctx, static_audits, &format!("char_create: {err}"));
        ctx.server_log_tail = Some(harness.log_tail());
        harness.shutdown();
        return ctx.into_result(
            &[GROUP],
            u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        );
    }

    let (mut client, _ui) = match login_and_read(game_port, ACCOUNT, true, 300, timeout) {
        Ok(pair) => pair,
        Err(err) => {
            ctx.fail(
                "town_npcs::enter_world",
                GROUP,
                None,
                None,
                "EnterWorld failed for town sweep",
                Some(err.clone()),
            );
            emit_early_exit_failures(&mut ctx, static_audits, &format!("enter_world: {err}"));
            ctx.server_log_tail = Some(harness.log_tail());
            harness.shutdown();
            return ctx.into_result(
                &[GROUP],
                u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    };

    // Open admin panel once so admin-teleport bypass works cleanly, and consume its exact [0x0f, 0x25]
    // response barrier so invalid_npc_negative cannot match a stale ActionFailed (0x25).
    let seq_adm = client.next_seq();
    let admin_res = client
        .say(".admin", 0, None)
        .and_then(|()| client.wait_packet(seq_adm, timeout, |p| p.opcode == Some(0x0f)))
        .and_then(|html_pkt| {
            let after_html = html_pkt.seq.saturating_add(1);
            client.wait_packet(after_html, timeout, |p| p.opcode == Some(0x25))
        });
    if let Err(err) = admin_res {
        ctx.fail(
            "town_npcs::admin_open",
            GROUP,
            None,
            None,
            "Failed opening .admin panel ([0x0f, 0x25] barrier)",
            Some(err),
        );
    }

    // Invalid NPC target negative guard paired with a full live Gatekeeper service transaction.
    // Runs on an isolated character/session (INV_ACCOUNT / INV_CHAR_NAME) so shared balance/state
    // cannot taint sibling check `all_town_live_sweep` on ACCOUNT / CHAR_NAME.
    let inv_npc_res: Result<String, String> = (|| {
        ensure_char(game_port, INV_ACCOUNT, INV_CHAR_NAME, timeout)
            .map_err(|e| format!("inv_char_create:{e}"))?;
        let (mut inv_client, _inv_ui) = login_and_read(game_port, INV_ACCOUNT, true, 300, timeout)
            .map_err(|e| format!("inv_enter_world:{e}"))?;

        let body_res: Result<String, String> = (|| {
            let seq_inv_adm = inv_client.next_seq();
            inv_client
                .say(".admin", 0, None)
                .and_then(|()| inv_client.wait_packet(seq_inv_adm, timeout, |p| p.opcode == Some(0x0f)))
                .and_then(|html_pkt| {
                    inv_client.wait_packet(html_pkt.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))
                })
                .map_err(|e| format!("inv_admin_open:{e}"))?;

            let adena_start = read_db_adena(&db_path, INV_CHAR_NAME)?;
            let loc_start = read_db_loc(&db_path, INV_CHAR_NAME)?;
            if adena_start != 0 {
                return Err(format!("expected fresh inv char adena=0, got {adena_start}"));
            }

            // Negative 1 & 2: nonexistent and negative NPC object IDs return ActionFailed (0x25) only.
            for (label, bad_oid) in [("nonexistent_oid", 0x7fff_0001_i32), ("negative_oid", -1_i32)] {
                let seq_neg = inv_client.next_seq();
                inv_client
                    .action(bad_oid, -84108, 244604, -3729, false)
                    .map_err(|e| format!("{label}(send):{e}"))?;
                inv_client
                    .wait_packet(seq_neg, timeout, |p| p.opcode == Some(0x25))
                    .map_err(|e| format!("{label}(missing_0x25):{e}"))?;
                if inv_client.packets_from(seq_neg).any(|p| {
                    matches!(p.opcode, Some(0x0f) | Some(0xa6) | Some(0x28) | Some(0x4a))
                }) {
                    return Err(format!("{label}(unexpected_0x0f_0xa6_0x28_or_0x4a)"));
                }
            }

            // Negative 3a: spoofed bypass to FREE route 30 (cannot be masked by 0 Adena) with no active talk.
            verify_rejected_teleport_bypass(
                &mut inv_client,
                &db_path,
                INV_CHAR_NAME,
                FOREIGN_DEST_ID_FOR_ROXXY,
                timeout,
                "spoofed_no_active_talk_free_30",
            )?;

            if read_db_adena(&db_path, INV_CHAR_NAME)? != adena_start
                || read_db_loc(&db_path, INV_CHAR_NAME)? != loc_start
            {
                return Err("invalid NPC/bypass actions mutated DB state".to_string());
            }

            // Positive control + paired full live service transaction at Talking Island Roxxy (7006).
            let ti = &ALL_C4_TOWNS[0];
            let (roxxy, _links) = open_gatekeeper_destinations(&mut inv_client, ti, timeout)?;
            verify_insufficient_adena_teleport(
                &mut inv_client,
                &db_path,
                INV_CHAR_NAME,
                ti.tp_dest_id,
                timeout,
                "zero_adena_refusal",
            )?;
            verify_rejected_teleport_bypass(
                &mut inv_client,
                &db_path,
                INV_CHAR_NAME,
                INVALID_DEST_ID,
                timeout,
                "invalid_dest_id",
            )?;
            // Fund 2x fee so after the live paid teleport completes, balance remains >= ti.tp_fee
            // and neither stale-talk negative check below can be masked by insufficient Adena.
            let funded_start = ti.tp_fee * 2;
            grant_adena_and_verify(
                &mut inv_client,
                &db_path,
                INV_CHAR_NAME,
                funded_start,
                funded_start,
                timeout,
            )?;
            execute_paid_teleport_and_verify(&mut inv_client, &db_path, INV_CHAR_NAME, ti, timeout)?;

            // Negative 4a: stale talk bypass while standing far away with funded balance (>= ti.tp_fee).
            verify_rejected_teleport_bypass(
                &mut inv_client,
                &db_path,
                INV_CHAR_NAME,
                ti.tp_dest_id,
                timeout,
                "stale_out_of_range_talk_funded_15",
            )?;

            // Negative 4b: return right next to Roxxy (within talk range) with funded balance (>= ti.tp_fee)
            // and confirm teleport_to cleared session.active_npc_talk (cannot be masked by Adena OR distance).
            let _ = teleport_and_sync_aoi(&mut inv_client, ti.x, ti.y, ti.z, timeout)?;
            verify_rejected_teleport_bypass(
                &mut inv_client,
                &db_path,
                INV_CHAR_NAME,
                ti.tp_dest_id,
                timeout,
                "stale_talk_cleared_near_roxxy_funded_15",
            )?;

            Ok(format!(
                "Invalid NPC IDs (0x7fff0001/-1), unmasked free/funded no-talk, stale out-of-range, stale in-range cleared-talk, invalid-dest, and zero-adena bypasses refused with no DB mutation; Roxxy(7006 obj={}) live paid teleport {} ({} Adena) verified on wire (0x1b/0x28) and SQLite (isolated {INV_CHAR_NAME})",
                roxxy.object_id, ti.tp_dest_id, ti.tp_fee
            ))
        })();

        let logout_res = inv_client.logout_and_close_ack(timeout);
        match (body_res, logout_res) {
            (Ok(msg), Ok(())) => Ok(msg),
            (Err(err), _) => Err(err),
            (Ok(_), Err(err)) => Err(format!("inv_logout:{err}")),
        }
    })();
    match inv_npc_res {
        Ok(msg) => ctx.pass("town_npcs::invalid_npc_negative", GROUP, msg),
        Err(err) => ctx.fail(
            "town_npcs::invalid_npc_negative",
            GROUP,
            None,
            None,
            "Invalid NPC negative guard or paired live Gatekeeper service transaction failed",
            Some(err),
        ),
    }

    // All-town Gatekeeper live sweep: real paid town-to-town teleport + fee deduction + negative guards across all 15 towns.
    let total_tp_fees: i64 = ALL_C4_TOWNS.iter().map(|t| t.tp_fee).sum();
    let sweep_adena_base = read_db_adena(&db_path, CHAR_NAME).unwrap_or(-1);
    let mut passed_towns = 0usize;
    let mut failed_towns = Vec::new();
    let first_town = &ALL_C4_TOWNS[0];
    let boundary_setup_res: Result<(), String> = (|| {
        if sweep_adena_base < 0 {
            return Err("failed reading initial adena before all-town sweep".to_string());
        }
        if sweep_adena_base >= first_town.tp_fee {
            return Err(format!(
                "expected base adena < {} for boundary test, got {sweep_adena_base}",
                first_town.tp_fee
            ));
        }
        let (_npc, _links) = open_gatekeeper_destinations(&mut client, first_town, timeout)?;
        let boundary_grant = first_town.tp_fee - 1 - sweep_adena_base;
        if boundary_grant > 0 {
            grant_adena_and_verify(
                &mut client,
                &db_path,
                CHAR_NAME,
                boundary_grant,
                first_town.tp_fee - 1,
                timeout,
            )?;
        }
        verify_insufficient_adena_teleport(
            &mut client,
            &db_path,
            CHAR_NAME,
            first_town.tp_dest_id,
            timeout,
            "boundary_fee_minus_1",
        )?;
        verify_rejected_teleport_bypass(
            &mut client,
            &db_path,
            CHAR_NAME,
            FOREIGN_DEST_ID_FOR_ROXXY,
            timeout,
            "foreign_dest_id_30_on_7006",
        )?;
        let topup = total_tp_fees - (first_town.tp_fee - 1);
        grant_adena_and_verify(
            &mut client,
            &db_path,
            CHAR_NAME,
            topup,
            total_tp_fees,
            timeout,
        )?;
        Ok(())
    })();
    if let Err(err) = boundary_setup_res {
        failed_towns.push(format!("setup_boundary({err})"));
    }

    if failed_towns.is_empty() {
        for town in ALL_C4_TOWNS {
            let town_res: Result<(), String> = (|| {
                let (_npc, _links) = open_gatekeeper_destinations(&mut client, town, timeout)?;
                verify_rejected_teleport_bypass(
                    &mut client,
                    &db_path,
                    CHAR_NAME,
                    INVALID_DEST_ID,
                    timeout,
                    "invalid_dest_id",
                )?;
                execute_paid_teleport_and_verify(&mut client, &db_path, CHAR_NAME, town, timeout)?;
                Ok(())
            })();
            match town_res {
                Ok(()) => passed_towns += 1,
                Err(err) => failed_towns.push(format!("{}({err})", town.name)),
            }
        }
        match read_db_adena(&db_path, CHAR_NAME) {
            Ok(0) => {}
            Ok(rem) => failed_towns.push(format!("final_adena_not_zero:{rem}")),
            Err(err) => failed_towns.push(format!("final_adena_read_err:{err}")),
        }
    }

    let all_town_live_ok = failed_towns.is_empty() && passed_towns == ALL_C4_TOWNS.len();
    if all_town_live_ok {
        ctx.pass_with_rule(
            "town_npcs::all_town_live_sweep",
            GROUP,
            "npc.dynamic_service_npcs",
            format!(
                "Live TCP Gatekeeper dialogs, invalid/foreign/fee-1 refusals, paid teleports (0x1b/0x28), exact fee deductions ({total_tp_fees} Adena total -> 0 remaining), and SQLite coords verified across {passed_towns}/15 C4 towns"
            ),
        );
    } else {
        ctx.fail(
            "town_npcs::all_town_live_sweep",
            GROUP,
            None,
            Some("npc.dynamic_service_npcs"),
            format!("Live TCP town Gatekeeper sweep passed {passed_towns}/15 towns"),
            Some(failed_towns.join(", ")),
        );
    }

    // Step C: Live TCP sweep of dynamic service NPCs (8256, 8300, ziggurats 8095/8103)
    // and non-Giran merchants/warehouse/blacksmith/guild master + service NPC templates (8126, 90001, 90002).
    let mut svc_passed = 0usize;
    let mut svc_failed = Vec::new();
    for svc_id in [8126i32, 90001, 90002] {
        if !templates_res.as_ref().is_ok_and(|t| t.contains(&svc_id)) {
            svc_failed.push(format!("template_{svc_id}_missing"));
        }
    }
    for svc in DYNAMIC_AND_NON_GIRAN_SERVICES {
        let seq_tp = match teleport_and_sync_aoi(&mut client, svc.x, svc.y, svc.z, timeout) {
            Ok(s) => s,
            Err(err) => {
                svc_failed.push(format!("{}(tp:{err})", svc.name));
                continue;
            }
        };

        let npc_opt = match find_nearest_npc_strict(
            &client,
            seq_tp,
            svc.name,
            |n| n.template_id == svc.id && dist_2d(n.x, n.y, svc.x, svc.y) <= 2500.0,
            svc.x,
            svc.y,
        ) {
            Ok(o) => o,
            Err(err) => {
                svc_failed.push(format!("{}(decode:{err})", svc.name));
                continue;
            }
        };
        let Some(npc) = npc_opt else {
            svc_failed.push(format!("{}(id_{}_not_in_aoi)", svc.name, svc.id));
            continue;
        };
        let seq_talk = client.next_seq();
        if let Err(err) = select_target(&mut client, npc.object_id, npc.x, npc.y, npc.z, timeout) {
            svc_failed.push(format!("{}(select:{err})", svc.name));
            continue;
        }
        if let Err(err) = client.action(npc.object_id, npc.x, npc.y, npc.z, false) {
            svc_failed.push(format!("{}(action:{err})", svc.name));
            continue;
        }
        match client.wait_packet(seq_talk, timeout, |p| p.opcode == Some(0x0f)) {
            Ok(pkt) => {
                let _ = client.wait_packet(
                    pkt.seq.saturating_add(1),
                    Duration::from_millis(500),
                    |p| p.opcode == Some(0x25),
                );
                match decode_npc_html_message(&pkt.body) {
                    Ok(html) => {
                        let lower = html.html.to_ascii_lowercase();
                        if html.npc_object_id != npc.object_id || !lower.contains("<html") {
                            svc_failed.push(format!("{}(id={} invalid_html)", svc.name, svc.id));
                            continue;
                        }
                        let cmd_opt = extract_bypass_matching(&html.html, svc.expected_bypass_needle);
                        let Some(cmd) = cmd_opt else {
                            let snippet: String = html.html.chars().take(180).collect();
                            svc_failed.push(format!(
                                "{}(id={} html_missing_{} html={snippet:?})",
                                svc.name, svc.id, svc.expected_bypass_needle
                            ));
                            continue;
                        };
                        let seq_bp = client.next_seq();
                        if let Err(err) = client.bypass(&cmd) {
                            svc_failed.push(format!("{}(bypass_send:{err})", svc.name));
                            continue;
                        }
                        let actor_id = client.actor_id();
                        let bp_res = if svc.expected_bypass_needle == "seven-signs-dungeon-teleport" {
                            client.wait_packet(seq_bp, timeout, |p| {
                                p.opcode == Some(0x25)
                                    || p.opcode == Some(0x0f)
                                    || (p.opcode == Some(0x28)
                                        && decode_teleport_to_location(&p.body)
                                            .is_ok_and(|t| Some(t.target_id) == actor_id))
                            })
                        } else {
                            client.wait_packet(seq_bp, timeout, |p| {
                                dynamic_and_non_giran_bypass_ok(p.opcode, svc.expected_bypass_needle)
                            })
                        };
                        match bp_res {
                            Ok(bp_pkt) => {
                                let is_outside_ziggurat = matches!(svc.id, 8095..=8102 | 8114..=8119);
                                if svc.expected_bypass_needle == "seven-signs-dungeon-teleport" {
                                    if is_outside_ziggurat {
                                        if bp_pkt.opcode == Some(0x28) {
                                            let _ = complete_teleport_barrier(&mut client, bp_pkt.seq, timeout);
                                            svc_failed.push(format!("{}(id={} unregistered_teleport_0x28)", svc.name, svc.id));
                                        } else if bp_pkt.opcode == Some(0x0f) {
                                            match decode_npc_html_message(&bp_pkt.body) {
                                                Ok(ref_html) => {
                                                    let rl = ref_html.html.to_ascii_lowercase();
                                                    let explains = rl.contains("seven signs")
                                                        || rl.contains("seal")
                                                        || rl.contains("registered")
                                                        || rl.contains("priest")
                                                        || rl.contains("dawn")
                                                        || rl.contains("dusk");
                                                    if ref_html.npc_object_id == npc.object_id && explains {
                                                        svc_passed += 1;
                                                    } else {
                                                        svc_failed.push(format!(
                                                            "{}(id={} ziggurat_refusal_missing_reason obj={} vs {} html={})",
                                                            svc.name, svc.id, ref_html.npc_object_id, npc.object_id,
                                                            ref_html.html.chars().take(120).collect::<String>()
                                                        ));
                                                    }
                                                }
                                                Err(e) => svc_failed.push(format!("{}(id={} ziggurat_decode:{e:?})", svc.name, svc.id)),
                                            }
                                        } else {
                                            svc_failed.push(format!("{}(id={} ziggurat_unexpected_op:{:?})", svc.name, svc.id, bp_pkt.opcode));
                                        }
                                    } else if bp_pkt.opcode == Some(0x28) {
                                        // Inside exit Ziggurat (8103) MUST allow exit (0x28) and move away.
                                        match decode_teleport_to_location(&bp_pkt.body) {
                                            Ok(tp) => match complete_teleport_barrier(&mut client, bp_pkt.seq, timeout) {
                                                Ok(()) if dist_2d(tp.x, tp.y, svc.x, svc.y) > 500.0 => svc_passed += 1,
                                                Ok(()) => svc_failed.push(format!("{}(id={} exit_coord_unchanged:{},{})", svc.name, svc.id, tp.x, tp.y)),
                                                Err(e) => svc_failed.push(format!("{}(id={} exit_barrier_err:{e})", svc.name, svc.id)),
                                            },
                                            Err(e) => svc_failed.push(format!("{}(id={} exit_tp_decode:{e:?})", svc.name, svc.id)),
                                        }
                                    } else {
                                        svc_failed.push(format!("{}(id={} exit_ziggurat_refused:{:?})", svc.name, svc.id, bp_pkt.opcode));
                                    }
                                } else if svc.expected_bypass_needle == "multisell"
                                    && bp_pkt.opcode == Some(0xd0)
                                {
                                    // Double-Lock: Mendio (7504) non-empty MultiSell + negative 0xa7 + real dual-sword forge (2516).
                                    let ms_res: Result<(), String> = (|| {
                                        // Drain trailing ActionFailed (0x25) emitted after MultiSellList (0xd0)
                                        // so the invalid-0xa7 negative control below cannot match a stale 0x25.
                                        let _ = client.wait_packet(
                                            bp_pkt.seq.saturating_add(1),
                                            Duration::from_millis(400),
                                            |p| p.opcode == Some(0x25),
                                        );
                                        let ms = crate::wire_client::decode_multi_sell_list(&bp_pkt.body)
                                            .map_err(|e| format!("multisell_decode:{e:?}"))?;
                                        if ms.entries.is_empty() {
                                            return Err("multisell_empty".to_string());
                                        }
                                        // Helper to read DB qty.
                                        let db_qty = |self_id: i32| -> Result<i64, String> {
                                            let conn = open_db_readonly(&db_path)?;
                                            conn.query_row(
                                                "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = ?2 AND i.amount > 0",
                                                rusqlite::params![CHAR_NAME, self_id],
                                                |r| r.get(0),
                                            )
                                            .map_err(|e| format!("db_qty({self_id}):{e}"))
                                        };
                                        let send_choose = |c: &mut C4WireClient, list_id: i32, entry_id: i32, amount: i32| -> Result<(), String> {
                                            let mut buf = Vec::with_capacity(13);
                                            buf.push(0xa7);
                                            buf.extend_from_slice(&list_id.to_le_bytes());
                                            buf.extend_from_slice(&entry_id.to_le_bytes());
                                            buf.extend_from_slice(&amount.to_le_bytes());
                                            c.send_raw(&buf)
                                        };
                                        // Negative control: 0xa7 without Sabers must be refused with ActionFailed (0x25).
                                        let dual_pre = db_qty(2516)?;
                                        let seq_neg = client.next_seq();
                                        send_choose(&mut client, svc.id, 100_000, 1)?;
                                        client
                                            .wait_packet(seq_neg, timeout, |p| p.opcode == Some(0x25))
                                            .map_err(|e| format!("multisell_neg_no_0x25:{e}"))?;
                                        if db_qty(2516)? != dual_pre {
                                            return Err("multisell_neg_mutated_db".to_string());
                                        }
                                        // Positive control: buy 2x Saber (123) at Giran Weapon Trader 7084, return to 7504, forge 2516.
                                        let seq_gr = client.next_seq();
                                        client.bypass(&format!("admin-give-adena {CHAR_NAME} 2000000"))?;
                                        let _ = client.wait_packet(seq_gr, timeout, |p| p.opcode == Some(0x1b))?;
                                        let seq_tp_w = teleport_and_sync_aoi(&mut client, 79_747, 146_492, -3_518, timeout)?;
                                        let w_npc = find_nearest_npc_strict(
                                            &client,
                                            seq_tp_w,
                                            "Graham (7084)",
                                            |n| n.template_id == 7084 && dist_2d(n.x, n.y, 79_747, 146_492) <= 2500.0,
                                            79_747,
                                            146_492,
                                        )?
                                        .ok_or_else(|| "7084_not_in_aoi".to_string())?;
                                        let seq_wt = client.next_seq();
                                        select_target(&mut client, w_npc.object_id, w_npc.x, w_npc.y, w_npc.z, timeout)?;
                                        client.action(w_npc.object_id, w_npc.x, w_npc.y, w_npc.z, false)?;
                                        let wt_pkt = client.wait_packet(seq_wt, timeout, |p| p.opcode == Some(0x0f))?;
                                        let _ = client.wait_packet(wt_pkt.seq.saturating_add(1), Duration::from_millis(400), |p| p.opcode == Some(0x25));
                                        let seq_wpl = client.next_seq();
                                        client.bypass("buy-shop npc")?;
                                        let wpl_pkt = client.wait_packet(seq_wpl, timeout, |p| p.opcode == Some(0x11))?;
                                        let _ = client.wait_packet(wpl_pkt.seq.saturating_add(1), Duration::from_millis(400), |p| p.opcode == Some(0x25));
                                        let wpl = crate::wire_client::decode_purchase_list(&wpl_pkt.body)
                                            .map_err(|e| format!("7084_decode_0x11:{e:?}"))?;
                                        let saber_pre = db_qty(123)?;
                                        for _ in 0..2 {
                                            let mut b = Vec::with_capacity(17);
                                            b.push(0x1f);
                                            b.extend_from_slice(&wpl.list_id.to_le_bytes());
                                            b.extend_from_slice(&1i32.to_le_bytes());
                                            b.extend_from_slice(&123i32.to_le_bytes());
                                            b.extend_from_slice(&1i32.to_le_bytes());
                                            let seq_b = client.next_seq();
                                            client.send_raw(&b)?;
                                            let _ = client.wait_packet(seq_b, timeout, |p| p.opcode == Some(0x1b))?;
                                        }
                                        // Reopen .admin (talking to 7084 clears active_admin_panel) and grant 145x D-grade crystal (1458).
                                        let dcry_pre = db_qty(1458)?;
                                        reopen_admin_panel(&mut client, timeout)?;
                                        let seq_dc = client.next_seq();
                                        client.bypass(&format!("admin-give-item {CHAR_NAME} 1458 145"))?;
                                        let _ = client.wait_packet(seq_dc, timeout, |p| p.opcode == Some(0x1b))?;
                                        // Return to Mendio (7504) and execute real 0xa7 forge.
                                        let seq_tp_m = teleport_and_sync_aoi(&mut client, svc.x, svc.y, svc.z, timeout)?;
                                        let m_npc = find_nearest_npc_strict(
                                            &client,
                                            seq_tp_m,
                                            svc.name,
                                            |n| n.template_id == svc.id && dist_2d(n.x, n.y, svc.x, svc.y) <= 2500.0,
                                            svc.x,
                                            svc.y,
                                        )?
                                        .ok_or_else(|| "7504_not_in_aoi_return".to_string())?;
                                        let seq_mt = client.next_seq();
                                        select_target(&mut client, m_npc.object_id, m_npc.x, m_npc.y, m_npc.z, timeout)?;
                                        client.action(m_npc.object_id, m_npc.x, m_npc.y, m_npc.z, false)?;
                                        let mt_pkt = client.wait_packet(seq_mt, timeout, |p| p.opcode == Some(0x0f))?;
                                        let _ = client.wait_packet(mt_pkt.seq.saturating_add(1), Duration::from_millis(400), |p| p.opcode == Some(0x25));
                                        let seq_mo = client.next_seq();
                                        client.bypass(&cmd)?;
                                        let _ = client.wait_packet(seq_mo, timeout, |p| p.opcode == Some(0xd0))?;
                                        let seq_ok = client.next_seq();
                                        send_choose(&mut client, svc.id, 100_000, 1)?;
                                        let inv_pkt = client.wait_packet(seq_ok, timeout, |p| p.opcode == Some(0x1b))?;
                                        let inv = crate::wire_client::decode_items_list(&inv_pkt.body)
                                            .map_err(|e| format!("7504_decode_0x1b:{e:?}"))?;
                                        if !inv.items.iter().any(|it| it.item_id == 2516 && it.amount >= 1) {
                                            return Err("7504_missing_2516_in_items_list".to_string());
                                        }
                                        if db_qty(2516)? != dual_pre + 1 || db_qty(123)? != saber_pre || db_qty(1458)? != dcry_pre {
                                            return Err(format!("7504_db_mismatch:2516={}->{},123={}->{},1458={}->{}", dual_pre, db_qty(2516)?, saber_pre, db_qty(123)?, dcry_pre, db_qty(1458)?));
                                        }
                                        Ok(())
                                    })();
                                    match ms_res {
                                        Ok(()) => svc_passed += 1,
                                        Err(e) => svc_failed.push(format!("{}(id={} {e})", svc.name, svc.id)),
                                    }
                                } else if svc.expected_bypass_needle == "buy"
                                    && bp_pkt.opcode == Some(0x11)
                                {
                                    // Double-Lock: ALL dynamic/non-Giran traders (8256, 8300, 7060) execute
                                    // real live Purchase (0x1f), decode ItemsList (0x1b), and verify exact Adena + DB qty.
                                    let buy_res: Result<(), String> = (|| {
                                        let pl = crate::wire_client::decode_purchase_list(&bp_pkt.body)
                                            .map_err(|e| format!("purchase_list_decode:{e:?}"))?;
                                        let &(item_id, unit_price) = pl
                                            .entries
                                            .iter()
                                            .filter(|&&(_, p)| p > 0)
                                            .min_by_key(|&&(_, p)| p)
                                            .ok_or_else(|| "purchase_list_empty".to_string())?;
                                        let _ = client.wait_packet(
                                            bp_pkt.seq.saturating_add(1),
                                            Duration::from_millis(400),
                                            |p| p.opcode == Some(0x25),
                                        );
                                        let db_adena_qty = |iid: i32| -> Result<(i64, i64), String> {
                                            let conn = open_db_readonly(&db_path)?;
                                            let a: i64 = conn.query_row(
                                                "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = 57 AND i.amount > 0",
                                                [CHAR_NAME],
                                                |r| r.get(0),
                                            ).map_err(|e| format!("db_adena:{e}"))?;
                                            let q: i64 = conn.query_row(
                                                "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = ?2 AND i.amount > 0",
                                                rusqlite::params![CHAR_NAME, iid],
                                                |r| r.get(0),
                                            ).map_err(|e| format!("db_qty:{e}"))?;
                                            Ok((a, q))
                                        };
                                        let (adena_init, qty_init) = db_adena_qty(item_id)?;
                                        if svc.id == 8256 {
                                            // Negative control: unpayable quantity must be refused with DB unchanged.
                                            let neg_amt: i32 = if adena_init < unit_price { 1 } else { 999_999 };
                                            let mut neg = Vec::with_capacity(17);
                                            neg.push(0x1f);
                                            neg.extend_from_slice(&pl.list_id.to_le_bytes());
                                            neg.extend_from_slice(&1i32.to_le_bytes());
                                            neg.extend_from_slice(&item_id.to_le_bytes());
                                            neg.extend_from_slice(&neg_amt.to_le_bytes());
                                            let seq_neg = client.next_seq();
                                            client.send_raw(&neg)?;
                                            client
                                                .wait_packet(seq_neg, timeout, |p| matches!(p.opcode, Some(0x25 | 0x4a | 0x64)))
                                                .map_err(|e| format!("buy_neg_no_refusal:{e}"))?;
                                            let (a_neg, q_neg) = db_adena_qty(item_id)?;
                                            if a_neg != adena_init || q_neg != qty_init {
                                                return Err(format!("buy_neg_mutated_db:{adena_init}->{a_neg},{qty_init}->{q_neg}"));
                                            }
                                        }
                                        if adena_init < unit_price {
                                            let grant = unit_price.saturating_mul(2).max(10_000);
                                            let seq_g = client.next_seq();
                                            client.bypass(&format!("admin-give-adena {CHAR_NAME} {grant}"))?;
                                            let _ = client.wait_packet(seq_g, timeout, |p| p.opcode == Some(0x1b))?;
                                        }
                                        let (adena_before, qty_before) = db_adena_qty(item_id)?;
                                        let mut buy = Vec::with_capacity(17);
                                        buy.push(0x1f);
                                        buy.extend_from_slice(&pl.list_id.to_le_bytes());
                                        buy.extend_from_slice(&1i32.to_le_bytes());
                                        buy.extend_from_slice(&item_id.to_le_bytes());
                                        buy.extend_from_slice(&1i32.to_le_bytes());
                                        let seq_buy = client.next_seq();
                                        client.send_raw(&buy)?;
                                        let inv_pkt = client
                                            .wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x1b))
                                            .map_err(|e| format!("buy_no_0x1b:{e}"))?;
                                        let inv = crate::wire_client::decode_items_list(&inv_pkt.body)
                                            .map_err(|e| format!("buy_decode_0x1b:{e:?}"))?;
                                        if !inv.items.iter().any(|it| it.item_id == item_id && it.amount >= 1) {
                                            return Err(format!("buy_missing_item_{item_id}_in_0x1b"));
                                        }
                                        let (adena_after, qty_after) = db_adena_qty(item_id)?;
                                        if adena_before - adena_after != unit_price {
                                            return Err(format!("db_adena_mismatch:{adena_before}->{adena_after} (price={unit_price})"));
                                        }
                                        if qty_after != qty_before + 1 {
                                            return Err(format!("db_qty_mismatch:{qty_before}->{qty_after}"));
                                        }
                                        Ok(())
                                    })();
                                    match buy_res {
                                        Ok(()) => svc_passed += 1,
                                        Err(e) => svc_failed.push(format!("{}(id={} {e})", svc.name, svc.id)),
                                    }
                                } else if svc.expected_bypass_needle == "deposit"
                                    && bp_pkt.opcode == Some(0x41)
                                {
                                    // Double-Lock: Rikadio (7503) decode 0x41/0x42 + real Deposit (0x31) + Withdraw (0x32) + fee=30 + DB.
                                    let wh_res: Result<(), String> = (|| {
                                        let _ = client.wait_packet(bp_pkt.seq.saturating_add(1), Duration::from_millis(400), |p| p.opcode == Some(0x25));
                                        let (t41, _, c41) = super::world_npc_sweep::decode_wh_header_any(&bp_pkt.body)
                                            .map_err(|e| format!("decode_0x41:{e}"))?;
                                        if t41 != 1 || c41 < 1 {
                                            return Err(format!("bad_0x41_header:t={t41},c={c41}"));
                                        }
                                        let db_bag_wh = || -> Result<(i64, i64), String> {
                                            let conn = open_db_readonly(&db_path)?;
                                            let bag: i64 = conn.query_row(
                                                "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = 57 AND i.amount > 0",
                                                [CHAR_NAME],
                                                |r| r.get(0),
                                            ).map_err(|e| format!("db_bag:{e}"))?;
                                            let wh: i64 = conn.query_row(
                                                "SELECT COALESCE(SUM(amount), 0) FROM account_warehouse_items WHERE accountName = ?1 COLLATE NOCASE AND selfId = 57 AND amount > 0",
                                                [ACCOUNT],
                                                |r| r.get(0),
                                            ).map_err(|e| format!("db_wh:{e}"))?;
                                            Ok((bag, wh))
                                        };
                                        let (bag_pre, wh_pre) = db_bag_wh()?;
                                        let adena_oid: i32 = open_db_readonly(&db_path)?.query_row(
                                            "SELECT i.id FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = 57 AND i.amount > 0 LIMIT 1",
                                            [CHAR_NAME],
                                            |r| r.get(0),
                                        ).map_err(|e| format!("lookup_bag_adena:{e}"))?;
                                        let send_wh = |c: &mut C4WireClient, op: u8, oid: i32, amt: i32| -> Result<(), String> {
                                            let mut b = Vec::with_capacity(13);
                                            b.push(op);
                                            b.extend_from_slice(&1i32.to_le_bytes());
                                            b.extend_from_slice(&oid.to_le_bytes());
                                            b.extend_from_slice(&amt.to_le_bytes());
                                            c.send_raw(&b)
                                        };
                                        let seq_d = client.next_seq();
                                        send_wh(&mut client, 0x31, adena_oid, 100)?;
                                        let _ = client.wait_packet(seq_d, timeout, |p| p.opcode == Some(0x1b))?;
                                        let (bag_mid, wh_mid) = db_bag_wh()?;
                                        if wh_mid != wh_pre + 100 || bag_mid != bag_pre - 130 {
                                            return Err(format!("wh_dep_mismatch:bag={bag_pre}->{bag_mid},wh={wh_pre}->{wh_mid}"));
                                        }
                                        let seq_wdo = client.next_seq();
                                        client.bypass("warehouse withdraw")?;
                                        let wd_pkt = client.wait_packet(seq_wdo, timeout, |p| p.opcode == Some(0x42))?;
                                        let _ = client.wait_packet(wd_pkt.seq.saturating_add(1), Duration::from_millis(400), |p| p.opcode == Some(0x25));
                                        let (t42, _, c42) = crate::wire_client::decode_warehouse_withdrawal_header(&wd_pkt.body)
                                            .map_err(|e| format!("decode_0x42:{e:?}"))?;
                                        if t42 != 1 || c42 < 1 {
                                            return Err(format!("bad_0x42_header:t={t42},c={c42}"));
                                        }
                                        let wh_oid: i32 = open_db_readonly(&db_path)?.query_row(
                                            "SELECT id FROM account_warehouse_items WHERE accountName = ?1 COLLATE NOCASE AND selfId = 57 AND amount > 0 LIMIT 1",
                                            [ACCOUNT],
                                            |r| r.get(0),
                                        ).map_err(|e| format!("lookup_wh_adena:{e}"))?;
                                        let seq_w = client.next_seq();
                                        send_wh(&mut client, 0x32, wh_oid, 100)?;
                                        let _ = client.wait_packet(seq_w, timeout, |p| p.opcode == Some(0x1b))?;
                                        let (bag_post, wh_post) = db_bag_wh()?;
                                        if wh_post != wh_pre || bag_post != bag_pre - 30 {
                                            return Err(format!("wh_wd_mismatch:bag={bag_pre}->{bag_post},wh={wh_pre}->{wh_post}"));
                                        }
                                        Ok(())
                                    })();
                                    match wh_res {
                                        Ok(()) => svc_passed += 1,
                                        Err(e) => svc_failed.push(format!("{}(id={} {e})", svc.name, svc.id)),
                                    }
                                } else if bp_pkt.opcode == Some(0x0f) {
                                    let _ = client.wait_packet(
                                        bp_pkt.seq.saturating_add(1),
                                        Duration::from_millis(500),
                                        |p| p.opcode == Some(0x25),
                                    );
                                    if svc.expected_bypass_needle == "class" {
                                        match decode_npc_html_message(&bp_pkt.body) {
                                            Ok(bp_html) => {
                                                let bp_lower = bp_html.html.to_ascii_lowercase();
                                                let is_stub = bp_lower.contains("greetings, traveler")
                                                    || !bp_lower.contains("<html")
                                                    || !bp_lower.contains("change-class");
                                                if bp_html.npc_object_id == npc.object_id && !is_stub {
                                                    // Raise to Lv 20 so the FIRST_PROFESSION_MIN_LEVEL gate does not shadow
                                                    // the quest / autoClassMaster=false refusal at Rains (7288).
                                                    let cls_neg_res: Result<(), String> = (|| {
                                                        let seq_lv20 = client.next_seq();
                                                        client.bypass("admin-set-level 20")?;
                                                        let _ = client
                                                            .wait_packet(seq_lv20, timeout, |p| p.opcode == Some(0x04))
                                                            .map_err(|e| format!("class_set_lv20_no_0x04:{e}"))?;
                                                        let seq_neg = client.next_seq();
                                                        client.bypass("change-class 1")?;
                                                        let ref_pkt = client
                                                            .wait_packet(seq_neg, timeout, |p| p.opcode == Some(0x0f))
                                                            .map_err(|e| format!("class_neg_no_0x0f:{e}"))?;
                                                        let ref_html = decode_npc_html_message(&ref_pkt.body)
                                                            .map_err(|e| format!("class_neg_decode:{e:?}"))?;
                                                        let rl = ref_html.html.to_ascii_lowercase();
                                                        if ref_html.npc_object_id != npc.object_id
                                                            || rl.contains("at least level")
                                                            || (!rl.contains("profession quest")
                                                                && !rl.contains("autoclassmaster"))
                                                        {
                                                            return Err(format!(
                                                                "class_neg_wrong_refusal obj={} html={}",
                                                                ref_html.npc_object_id,
                                                                ref_html.html.chars().take(160).collect::<String>()
                                                            ));
                                                        }
                                                        let cls_after: i32 = open_db_readonly(&db_path)?
                                                            .query_row("SELECT classId FROM characters WHERE name = ?1", [CHAR_NAME], |r| r.get(0))
                                                            .map_err(|e| format!("class_db:{e}"))?;
                                                        if cls_after != 0 {
                                                            return Err(format!("class_mutated:{cls_after}"));
                                                        }
                                                        Ok(())
                                                    })();
                                                    match cls_neg_res {
                                                        Ok(()) => svc_passed += 1,
                                                        Err(e) => svc_failed.push(format!("{}(id={} {e})", svc.name, svc.id)),
                                                    }
                                                } else {
                                                    svc_failed.push(format!(
                                                        "{}(id={} class_reply_stub_or_wrong_obj obj={} vs {})",
                                                        svc.name, svc.id, bp_html.npc_object_id, npc.object_id
                                                    ));
                                                }
                                            }
                                            Err(e) => svc_failed.push(format!(
                                                "{}(id={} class_reply_decode:{e:?})",
                                                svc.name, svc.id
                                            )),
                                        }
                                    } else {
                                        svc_failed.push(format!("{}(id={} unexpected_0x0f_for_{})", svc.name, svc.id, svc.expected_bypass_needle));
                                    }
                                } else {
                                    svc_failed.push(format!("{}(id={} unexpected_op:{:?}_for_{})", svc.name, svc.id, bp_pkt.opcode, svc.expected_bypass_needle));
                                }
                            }
                            Err(e) => svc_failed.push(format!(
                                "{}(id={} bypass_no_reply:{cmd}:{e})",
                                svc.name, svc.id
                            )),
                        }
                    }
                    Err(e) => svc_failed.push(format!("{}(html_decode:{e:?})", svc.name)),
                }
            }
            Err(e) => svc_failed.push(format!("{}(id={} no_html:{e})", svc.name, svc.id)),
        }
    }
    if svc_failed.is_empty() && svc_passed == DYNAMIC_AND_NON_GIRAN_SERVICES.len() {
        ctx.pass_with_rule(
            "town_npcs::dynamic_service_npcs_gap",
            GROUP,
            "npc.dynamic_service_npcs",
            format!(
                "Verified {svc_passed}/{} dynamic & non-Giran service NPCs live over TCP plus templates 8126/90001/90002",
                DYNAMIC_AND_NON_GIRAN_SERVICES.len()
            ),
        );
    } else {
        ctx.fail(
            "town_npcs::dynamic_service_npcs_gap",
            GROUP,
            None,
            Some("npc.dynamic_service_npcs"),
            format!(
                "Dynamic/non-Giran service NPC sweep passed {svc_passed}/{}",
                DYNAMIC_AND_NON_GIRAN_SERVICES.len()
            ),
            Some(svc_failed.join(", ")),
        );
    }

    // Step D: Live TCP quest E2E probe on isolated characters (zero taint on HeadlessChar1):
    // - Q325 Grim Collector (Curtis 7336 -> Varsak 7434 -> real Zombie Warrior 458 kill/drop -> sell_parts payout -> quit/reclaim)
    // - Q212 Trial of Duty (Hannavalt 7109 -> class/level neg ctrl -> Knight class 4 accept -> Tanford 7653 step 1 + 3027 -> neg handin -> QuestAbort 0x64 reclaim)
    let probe_res = run_quest_live_npc_e2e_probe(&db_path, game_port, timeout);
    match probe_res {
        Ok(summary) => ctx.pass_with_rule(
            "town_npcs::quest_live_npc_probe",
            GROUP,
            "quest.family_runtime_adapters",
            format!("Live TCP quest E2E probe verified Q325 & Q212 end-to-end: {summary}"),
        ),
        Err(err) => ctx.fail(
            "town_npcs::quest_live_npc_probe",
            GROUP,
            Some("TON14/L2Solo#327"),
            Some("quest.family_runtime_adapters"),
            "Live TCP quest E2E probe (Q325 / Q212) failed",
            Some(err),
        ),
    }

    // Step E: Live D1 catalog/spawn verification (managed spawns + ambient deduplication counts,
    // full spawn catalogue & deterministic day/night periods, NPC template precedence/Strong Type HP
    // with paired positive+negative admin-spawn, and resolved recipeSourceRefs item grants).
    let mut deferred_spawn_full: Option<(Result<String, String>, Result<String, String>)> = None;
    if let Some(audits) = static_audits {
        // Re-open .admin because talking to NPCs in Steps C/D clears `active_admin_panel`
        // (required by admin-set-level, admin-spawn, and admin-give-item). Fail fast on error.
        let adm_e_res = reopen_admin_panel(&mut client, timeout);
        let lv76_res: Result<(), String> = adm_e_res.as_ref().map_err(Clone::clone).and_then(|()| {
            let seq_lv76 = client.next_seq();
            client
                .bypass("admin-set-level 76")
                .and_then(|()| client.wait_packet(seq_lv76, timeout, |p| p.opcode == Some(0x04)))
                .map(|_| ())
                .map_err(|e| format!("admin-set-level 76 failed: {e}"))
        });

        // Shared Ant Nest probe (reused across managed_spawns_gap, spawn_catalogue_full_gap, and npc_catalogue_audit).
        // Midpoint (-21605, 180500, -5790) keeps 12001/12002/12003 (all 6), 12005 (all 8 at ~400u offset), and static 12004 (15/25) within 2000u AoI.
        let ant_nest_res: Result<(u32, u32, usize, usize), String> = (|| {
            lv76_res.as_ref().map_err(Clone::clone)?;
            let (ax, ay, az) = (-21_605i32, 180_500i32, -5_790i32);
            let seq_tp = teleport_and_sync_aoi(&mut client, ax, ay, az, timeout)?;
            let mut saw_12001 = None;
            let mut saw_12002 = None;
            let mut ids_by_tpl: BTreeMap<i32, HashSet<i32>> = BTreeMap::new();
            for p in client.packets_from(seq_tp) {
                if p.opcode == Some(0x16) {
                    let npc = decode_npc_info_header(&p.body)
                        .map_err(|e| format!("malformed NpcInfo (0x16) in Ant Nest: {e:?}"))?;
                    if dist_2d(npc.x, npc.y, ax, ay) <= 2_000.0 {
                        ids_by_tpl.entry(npc.template_id).or_default().insert(npc.object_id);
                    }
                    match npc.template_id {
                        12001 => saw_12001 = Some(npc),
                        12002 => saw_12002 = Some(npc),
                        _ => {}
                    }
                }
            }
            let c12001 = ids_by_tpl.get(&12001).map_or(0, HashSet::len);
            let c12002 = ids_by_tpl.get(&12002).map_or(0, HashSet::len);
            let c12003 = ids_by_tpl.get(&12003).map_or(0, HashSet::len);
            let c12004 = ids_by_tpl.get(&12004).map_or(0, HashSet::len);
            let c12005 = ids_by_tpl.get(&12005).map_or(0, HashSet::len);
            let exp_static_12004 = count_static_coords_within(&config.data_dir, 12004, ax, ay, 2_000.0)?;
            if c12001 != 1 {
                return Err(format!("Queen Ant (12001) count={c12001}, expected 1"));
            }
            if c12002 != 1 {
                return Err(format!("Queen Ant Larva (12002) count={c12002}, expected 1"));
            }
            if c12003 != 6 {
                return Err(format!("Nurse Ant (12003) count={c12003}, expected 6"));
            }
            if c12005 != 8 {
                return Err(format!("Royal Guard Ant (12005) count={c12005}, expected 8"));
            }
            // data_loader.rs skips ambient: true entries in c4_grand_bosses.json#minions, so Queen Ant never
            // spawns 12004 minions; c4_grand_bosses.json#ambientSpawns (25x 12004) are deduplicated against
            // static c4_mobius_monsters.json spawns. Exact equality rejects both missing and double-spawned 12004.
            if c12004 != exp_static_12004 {
                return Err(format!(
                    "deduplicated ambient 12004 (Guard Ant) live count={c12004}, expected exactly {exp_static_12004}"
                ));
            }
            let qa = saw_12001.ok_or_else(|| "Queen Ant (12001) missing from Ant Nest AoI".to_string())?;
            let larva = saw_12002.ok_or_else(|| "Queen Ant Larva (12002) missing from Ant Nest AoI".to_string())?;
            let qa_max_hp = read_npc_max_hp(&mut client, &qa, timeout)?;
            let larva_max_hp = read_npc_max_hp(&mut client, &larva, timeout)?;
            Ok((qa_max_hp, larva_max_hp, c12004, exp_static_12004))
        })();

        // Shared Raid Boss probe: Greyclaw Kutus (10001) + exact minions 10002 (3x) & 10003 (1x).
        let rb_probe_res: Result<String, String> = (|| {
            lv76_res.as_ref().map_err(Clone::clone)?;
            let (rx, ry, rz) = (-54_464i32, 146_572i32, -2_400i32);
            let seq_tp = teleport_and_sync_aoi(&mut client, rx, ry, rz, timeout)?;
            let mut ids_by_tpl: BTreeMap<i32, HashSet<i32>> = BTreeMap::new();
            for p in client.packets_from(seq_tp) {
                if p.opcode == Some(0x16) {
                    let npc = decode_npc_info_header(&p.body)
                        .map_err(|e| format!("malformed NpcInfo (0x16) at Raid Boss 10001: {e:?}"))?;
                    if matches!(npc.template_id, 10001 | 10002 | 10003) {
                        ids_by_tpl.entry(npc.template_id).or_default().insert(npc.object_id);
                    }
                }
            }
            let c10001 = ids_by_tpl.get(&10001).map_or(0, HashSet::len);
            let c10002 = ids_by_tpl.get(&10002).map_or(0, HashSet::len);
            let c10003 = ids_by_tpl.get(&10003).map_or(0, HashSet::len);
            if c10001 != 1 || c10002 != 3 || c10003 != 1 {
                return Err(format!(
                    "RB 10001/minions count mismatch at ({rx},{ry},{rz}): 10001={c10001}/1 10002={c10002}/3 10003={c10003}/1"
                ));
            }
            Ok("rb_10001(1)+10002(3)+10003(1)=ok".to_string())
        })();

        // 1) town_npcs::managed_spawns_gap: catalog + live seal suppression (8092) + GB minions
        //    (12001/12002/12003/12005 exact) + static-covered ambient deduplication (12004 exact, 12173 exact 2/2)
        //    + GL (117 exact + 118 bounded) + RB (10001/10002/10003 exact).
        let managed_live_res: Result<String, String> = (|| {
            let (_, _, c12004, exp_static_12004) = ant_nest_res.as_ref().copied().map_err(|e| format!("ant_nest: {e}"))?;
            let rb_msg = rb_probe_res.as_ref().map_err(|e| format!("rb: {e}"))?;

            // Static-covered ambient deduplication check: c4_grand_bosses.json#ambientSpawns lists 2x 12173
            // (Riba Iren), deduplicated at load time against the 2 static c4_mobius_monsters.json spawns
            // at (43602,16055) and (44681,18047) so world_data.grand_boss_ambient_spawns is empty.
            // Asserting exact live count == 2 rejects both missing spawns (0) and double-spawns (4).
            let exp_static_12173 = count_static_coords_within(&config.data_dir, 12173, 43_656, 17_560, 2_000.0)?;
            if exp_static_12173 != 2 {
                return Err(format!("expected 2 static 12173 spawns near (43656,17560), got {exp_static_12173}"));
            }
            let seq_amb = teleport_and_sync_aoi(&mut client, 43_656, 17_560, -4_368, timeout)?;
            let mut riba_ids = HashSet::new();
            for p in client.packets_from(seq_amb) {
                if p.opcode == Some(0x16) {
                    let npc = decode_npc_info_header(&p.body)
                        .map_err(|e| format!("malformed NpcInfo (0x16) near Riba Iren 12173: {e:?}"))?;
                    if npc.template_id == 12173 && dist_2d(npc.x, npc.y, 43_656, 17_560) <= 2_000.0 {
                        riba_ids.insert(npc.object_id);
                    }
                }
            }
            if riba_ids.len() != exp_static_12173 {
                return Err(format!(
                    "deduplicated ambient 12173 (Riba Iren) live count={}, expected exactly {exp_static_12173}",
                    riba_ids.len()
                ));
            }

            // Group Leader Dre Vanul (117) + managed minions (118, min=1 max=3 per leader) at (45449, 245936, -6663).
            let (min_static_117, max_static_117) =
                count_static_territory_bounds_within(&config.data_dir, 117, 45_449, 245_936, 2_000.0)?;
            let seq_gl = teleport_and_sync_aoi(&mut client, 45_449, 245_936, -6_663, timeout)?;
            let (mut ids_117, mut ids_118) = (HashSet::new(), HashSet::new());
            for p in client.packets_from(seq_gl) {
                if p.opcode == Some(0x16) {
                    let npc = decode_npc_info_header(&p.body)
                        .map_err(|e| format!("malformed NpcInfo (0x16) at GL 117: {e:?}"))?;
                    if npc.template_id == 117 {
                        ids_117.insert(npc.object_id);
                    }
                    if npc.template_id == 118 {
                        ids_118.insert(npc.object_id);
                    }
                }
            }
            if ids_117.len() < min_static_117
                || ids_117.len() > max_static_117
                || ids_117.is_empty()
                || ids_118.is_empty()
                || ids_118.len() > ids_117.len() * 3
            {
                return Err(format!(
                    "GL 117/minion 118 count mismatch: 117={} (expected {min_static_117}..={max_static_117}) 118={} (expected 1..={})",
                    ids_117.len(),
                    ids_118.len(),
                    ids_117.len() * 3
                ));
            }

            // Live seal-managed spawn suppression outside Seal Validation (TON14/L2Solo#355).
            let mut ssq_req = PacketWriter::new(0xc7);
            ssq_req.write_c(1);
            let seq_ssq = client.next_seq();
            client.send_packet(ssq_req)?;
            let ssq_pkt = client.wait_packet(seq_ssq, timeout, |p| {
                p.opcode == Some(0xf5) && p.body.len() >= 3 && p.body[1] == 1
            })?;
            let period = ssq_pkt.body[2];

            let (tx, ty, tz) = (144_400i32, -54_048i32, -2_976i32);
            let seq_tp = teleport_and_sync_aoi(&mut client, tx, ty, tz, timeout)?;

            let mut saw_positive_ctrl = false;
            let mut saw_mammon_8092 = false;
            for p in client.packets_from(seq_tp) {
                if p.opcode == Some(0x16) {
                    let npc = decode_npc_info_header(&p.body)
                        .map_err(|e| format!("malformed NpcInfo (0x16) in Goddard AoI: {e:?}"))?;
                    if npc.template_id == 8291 || npc.template_id == 8290 || npc.template_id == 8589 {
                        saw_positive_ctrl = true;
                    }
                    if npc.template_id == 8092 {
                        saw_mammon_8092 = true;
                    }
                }
            }
            if !saw_positive_ctrl {
                return Err(format!(
                    "AoI positive control missing near ({tx},{ty},{tz}): expected non-seal-managed 8291, 8290, or 8589"
                ));
            }
            if period == 3 {
                return Err(format!(
                    "unexpected Seal Validation period=3 on fresh DB (mammon_8092={saw_mammon_8092})"
                ));
            }
            if saw_mammon_8092 {
                return Err(format!(
                    "seal-managed NPC 8092 spawned live outside Seal Validation (ssq_period={period})"
                ));
            }
            Ok(format!(
                "gb=12001(1)/12002(1)/12003(6)/12005(8) dedup_12004={c12004}/{exp_static_12004} dedup_12173={}/{exp_static_12173} gl_117({})/118({}) {rb_msg} ssq_period={period} mammon_8092=false goddard_aoi_pos_ctrl=ok",
                riba_ids.len(),
                ids_117.len(),
                ids_118.len()
            ))
        })();
        match (audits.managed_catalog_res, managed_live_res) {
            (Ok(cat_msg), Ok(live_msg)) => ctx.pass_with_rule(
                "town_npcs::managed_spawns_gap",
                GROUP,
                "spawn.managed_spawns",
                format!("Managed spawn catalogs & live deduplicated TCP checks matched: {cat_msg}; {live_msg}"),
            ),
            (Err(cat_err), Ok(live_msg)) => ctx.fail(
                "town_npcs::managed_spawns_gap",
                GROUP,
                Some("TON14/L2Solo#355"),
                Some("spawn.managed_spawns"),
                "Managed spawn catalog counts or referential integrity failed",
                Some(format!("{cat_err}; {live_msg}")),
            ),
            (Ok(cat_msg), Err(live_err)) => ctx.fail(
                "town_npcs::managed_spawns_gap",
                GROUP,
                Some("TON14/L2Solo#355"),
                Some("spawn.managed_spawns"),
                "Live managed spawn or seal-gating check failed (TON14/L2Solo#355)",
                Some(format!("{live_err}; catalog={cat_msg}")),
            ),
            (Err(cat_err), Err(live_err)) => ctx.fail(
                "town_npcs::managed_spawns_gap",
                GROUP,
                Some("TON14/L2Solo#355"),
                Some("spawn.managed_spawns"),
                "Managed spawn catalog and live checks both failed",
                Some(format!("{cat_err}; {live_err}")),
            ),
        }

        // 2) town_npcs::spawn_catalogue_full_gap (part 1: DAY server): full static census + live multi-file
        //    spawns (spawns.json 12001, c4_raid_bosses.json 10001, c4_quest_content.json 7956 dialog,
        //    c4_mobius_monsters.json deterministic mid-DAY check). NIGHT period completes after main shutdown.
        let spawn_day_res: Result<String, String> = (|| {
            ant_nest_res.as_ref().map_err(|e| format!("spawns.json(12001): {e}"))?;
            rb_probe_res.as_ref().map_err(|e| format!("c4_raid_bosses.json(10001): {e}"))?;

            // c4_quest_content.json: Nanarin (7956) at (17025, 146070, -3074) + live HTML dialog.
            let seq_qc = teleport_and_sync_aoi(&mut client, 17_025, 146_070, -3_074, timeout)?;
            let nanarin = find_nearest_npc_strict(
                &client,
                seq_qc,
                "Nanarin 7956",
                |n| n.template_id == 7956 && dist_2d(n.x, n.y, 17_025, 146_070) <= 2_500.0,
                17_025,
                146_070,
            )?
            .ok_or_else(|| "c4_quest_content.json NPC 7956 (Nanarin) missing in AoI".to_string())?;
            let seq_talk = client.next_seq();
            select_target(&mut client, nanarin.object_id, nanarin.x, nanarin.y, nanarin.z, timeout)?;
            client.action(nanarin.object_id, nanarin.x, nanarin.y, nanarin.z, false)?;
            let html_pkt = client.wait_packet(seq_talk, timeout, |p| p.opcode == Some(0x0f))?;
            let _ = client.wait_packet(html_pkt.seq.saturating_add(1), Duration::from_millis(400), |p| p.opcode == Some(0x25));
            let html = decode_npc_html_message(&html_pkt.body)
                .map_err(|e| format!("Nanarin 7956 HTML decode: {e:?}"))?;
            if html.npc_object_id != nanarin.object_id || !html.html.to_ascii_lowercase().contains("<html") {
                return Err(format!("Nanarin 7956 bad HTML reply obj={} vs {}", html.npc_object_id, nanarin.object_id));
            }

            let (saw_8522, saw_1551, saw_1565) =
                probe_day_night_period_at_anchor(&mut client, false, timeout)?;
            if !saw_8522 || !saw_1565 || saw_1551 {
                return Err(format!(
                    "DAY period mismatch: 8522={saw_8522} night_1551={saw_1551} day_1565={saw_1565}"
                ));
            }
            Ok(format!(
                "live_files=4(spawns/rb/qc_7956/mobius) day(8522={saw_8522},1551={saw_1551},1565={saw_1565})"
            ))
        })();
        deferred_spawn_full = Some((audits.spawn_catalogue_res, spawn_day_res));

        // Re-open .admin because talking to Nanarin (7956) clears `active_admin_panel`
        // (required by admin-spawn and admin-give-item below). Fail fast on error.
        let adm_e2_res = reopen_admin_panel(&mut client, timeout);

        // 3) town_npcs::npc_catalogue_audit: static AI/skill/precedence audit + live overlay/Strong-Type
        //    MAX_HP verification, paired positive (90001) + negative (9999999) admin-spawn controls,
        //    and live unseeded ai.json (npc_ai_types) dispatch A/B test (BALANCED 44 vs MAGE 576).
        let npc_live_res: Result<String, String> = (|| {
            adm_e2_res.as_ref().map_err(Clone::clone)?;
            let (qa_hp, larva_hp, _, _) = ant_nest_res.as_ref().copied().map_err(|e| format!("ant_nest: {e}"))?;
            if qa_hp != 229_898 {
                return Err(format!("Queen Ant (12001) overlay MAX_HP={qa_hp}, expected 229898 (base 60000)"));
            }
            if larva_hp != 935 {
                return Err(format!("Queen Ant Larva (12002) baseline overlay MAX_HP={larva_hp}, expected 935"));
            }
            // Strong Type 4303 (2x maxHp): Blade Stakato (794) base 1593 -> 3186.
            let seq_794 = teleport_and_sync_aoi(&mut client, 85_271, 245_759, -8_816, timeout)?;
            let stakato = find_nearest_npc_strict(
                &client,
                seq_794,
                "Blade Stakato 794",
                |n| n.template_id == 794 && dist_2d(n.x, n.y, 85_271, 245_759) <= 2_500.0,
                85_271,
                245_759,
            )?
            .ok_or_else(|| "Strong Type NPC 794 (Blade Stakato) missing at (85271,245759,-8816)".to_string())?;
            let stakato_hp = read_npc_max_hp(&mut client, &stakato, timeout)?;
            if stakato_hp != 3_186 {
                return Err(format!("Blade Stakato (794) Strong Type 2x MAX_HP={stakato_hp}, expected 3186 (raw 1593)"));
            }
            // Positive control BEFORE negative refusal: valid synthetic service template 90001
            // (displayId=8126 on the wire per data/Npcs/c4_service_npcs.json) must spawn live.
            let seq_pos = client.next_seq();
            client.bypass("admin-spawn 90001")?;
            let pos_pkt = client
                .wait_packet(seq_pos, timeout, |p| {
                    p.opcode == Some(0x16)
                        && decode_npc_info_header(&p.body)
                            .is_ok_and(|n| n.template_id == 8126 && dist_2d(n.x, n.y, 85_271, 245_759) <= 50.0)
                })
                .map_err(|e| format!("positive admin-spawn 90001 (displayId 8126) did not emit NpcInfo (0x16): {e}"))?;
            let pos_npc = decode_npc_info_header(&pos_pkt.body)
                .map_err(|e| format!("decode positive admin-spawn 90001 NpcInfo: {e:?}"))?;
            // Negative control on same active .admin session: nonexistent 9999999 refused with ActionFailed (0x25) and no NpcInfo.
            let seq_bad = client.next_seq();
            client.bypass("admin-spawn 9999999")?;
            let _ = client
                .wait_packet(seq_bad, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| format!("admin-spawn 9999999 did not return ActionFailed (0x25): {e}"))?;
            let spawned_bad = client.packets_from(seq_bad).any(|p| {
                p.opcode == Some(0x16)
                    && decode_npc_info_header(&p.body).is_ok_and(|n| n.template_id == 9_999_999)
            });
            if spawned_bad {
                return Err("admin-spawn 9999999 unexpectedly emitted NpcInfo (0x16)".to_string());
            }
            let ai_live_msg = run_live_npc_ai_type_override_e2e(game_port, timeout)?;
            Ok(format!(
                "qa_12001_hp={qa_hp} larva_12002_hp={larva_hp} strong_794_hp={stakato_hp} pos_spawn_90001_obj={} bad_spawn_refused=true {ai_live_msg}",
                pos_npc.object_id
            ))
        })();
        match (audits.npc_catalogue_res, npc_live_res) {
            (Ok(cat_msg), Ok(live_msg)) => ctx.pass_with_rule(
                "town_npcs::npc_catalogue_audit",
                GROUP,
                "npc.ai_type_assignment",
                format!("AI/skill/precedence audit, live template/Strong-Type & ai.json dispatch matched: {cat_msg}; {live_msg}"),
            ),
            (Err(cat_err), live_r) => ctx.fail(
                "town_npcs::npc_catalogue_audit",
                GROUP,
                None,
                Some("npc.ai_type_assignment"),
                "NPC AI, skill-binding, composition, or template-precedence audit failed",
                Some(format!("{cat_err}; live={live_r:?}")),
            ),
            (Ok(cat_msg), Err(live_err)) => ctx.fail(
                "town_npcs::npc_catalogue_audit",
                GROUP,
                None,
                Some("npc.ai_type_assignment"),
                "Live NPC template precedence, Strong Type HP, admin-spawn guard, or ai.json dispatch failed",
                Some(format!("{live_err}; catalog={cat_msg}")),
            ),
        }

        // 4) town_npcs::content_cross_reference_gap: static 123/123 recipeSourceRefs resolved + live
        //    admin-give-item Double-Lock (ItemsList 0x1b + read-only SQLite) + nonexistent ID negative control.
        let xref_live_res: Result<String, String> = (|| {
            adm_e2_res.as_ref().map_err(Clone::clone)?;
            let give_and_check = |c: &mut C4WireClient, item_id: i32, add_qty: i32, exp_qty: u32, exp_c1: i16, exp_c2: i16| -> Result<(), String> {
                let seq_g = c.next_seq();
                c.bypass(&format!("admin-give-item {CHAR_NAME} {item_id} {add_qty}"))?;
                let list_pkt = c
                    .wait_packet(seq_g, timeout, |p| p.opcode == Some(0x1b))
                    .map_err(|e| format!("admin-give-item {item_id} x{add_qty} no ItemsList (0x1b): {e}"))?;
                let list = crate::wire_client::decode_items_list(&list_pkt.body)
                    .map_err(|e| format!("decode ItemsList (0x1b) for {item_id}: {e:?}"))?;
                let matching: Vec<_> = list.items.iter().filter(|it| it.item_id == item_id).collect();
                if matching.len() != 1 {
                    return Err(format!("item {item_id}: expected 1 stack in ItemsList, got {}", matching.len()));
                }
                let entry = matching[0];
                if entry.amount != exp_qty || entry.class1 != exp_c1 || entry.class2 != exp_c2 {
                    return Err(format!(
                        "item {item_id}: got (amt={},c1={},c2={}) expected ({exp_qty},{exp_c1},{exp_c2})",
                        entry.amount, entry.class1, entry.class2
                    ));
                }
                Ok(())
            };
            // Positive controls across questitem (5868 stack merge), etcitem (5966), and '&'-decoded name (5945).
            give_and_check(&mut client, 5868, 2, 2, 4, 3)?;
            give_and_check(&mut client, 5868, 1, 3, 4, 3)?;
            give_and_check(&mut client, 5966, 3, 3, 4, 5)?;
            give_and_check(&mut client, 5945, 1, 1, 4, 5)?;

            // Negative control: nonexistent item ID must return ActionFailed (0x25) with no ItemsList (0x1b).
            let seq_bad = client.next_seq();
            client.bypass(&format!("admin-give-item {CHAR_NAME} 9999999 1"))?;
            let _ = client
                .wait_packet(seq_bad, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| format!("admin-give-item 9999999 did not return ActionFailed (0x25): {e}"))?;
            if client.packets_from(seq_bad).any(|p| p.opcode == Some(0x1b)) {
                return Err("admin-give-item 9999999 unexpectedly sent ItemsList (0x1b)".to_string());
            }

            // Read-only SQLite Double-Lock verifying exact persisted counts and zero ghost rows.
            let conn = open_db_readonly(&db_path)?;
            for (item_id, exp_amt) in [(5868i32, 3i64), (5966, 3), (5945, 1), (9_999_999, 0)] {
                let got: i64 = conn
                    .query_row(
                        "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = ?2 AND i.amount > 0",
                        rusqlite::params![CHAR_NAME, item_id],
                        |r| r.get(0),
                    )
                    .map_err(|e| format!("db_item_{item_id}:{e}"))?;
                if got != exp_amt {
                    return Err(format!("db item {item_id} amount={got}, expected {exp_amt}"));
                }
            }
            Ok("live_give_db=5868(3,q)/5966(3,etc)/5945(1,amp) bad_9999999_refused=true".to_string())
        })();
        match (audits.content_xref_res, xref_live_res) {
            (Ok(cat_msg), Ok(live_msg)) => ctx.pass_with_rule(
                "town_npcs::content_cross_reference_gap",
                GROUP,
                "content.cross_reference_integrity",
                format!("All recipeSourceRefs present & live-verified: {cat_msg}; {live_msg}"),
            ),
            (Err(cat_err), live_r) => ctx.fail(
                "town_npcs::content_cross_reference_gap",
                GROUP,
                None,
                Some("content.cross_reference_integrity"),
                "Unresolved recipeSourceRefs remain missing from data/Items",
                Some(format!("{cat_err}; live={live_r:?}")),
            ),
            (Ok(cat_msg), Err(live_err)) => ctx.fail(
                "town_npcs::content_cross_reference_gap",
                GROUP,
                None,
                Some("content.cross_reference_integrity"),
                "Live item grant/persistence check for resolved recipeSourceRefs failed",
                Some(format!("{live_err}; catalog={cat_msg}")),
            ),
        }
    }

    // Step E2: Isolated live E2E verification for the 3 D1 catalog contracts on dedicated account
    // `headless_cat` / `HeadlessCat1` (zero state shared with HeadlessChar1 or Step F workers).
    run_catalog_live_e2e(
        &mut ctx,
        game_port,
        &db_path,
        timeout,
        CatalogStaticResults {
            xref_static_res,
            spawn_catalogue_static_res,
            content_audit_coverage_res,
            all_town_live_ok,
        },
    );

    // Step F: Data-driven world-wide peaceful / merchant / combined / service / active-quest NPC sweep
    // (reuses the single isolated 0-bot server via 4 concurrent admin TCP workers).
    crate::oracles::world_npc_sweep::run_world_npc_sweep(&mut ctx, &config.data_dir, &db_path, game_port, timeout);

    if let Err(err) = client.logout_and_close_ack(timeout) {
        ctx.fail(
            "town_npcs::logout",
            GROUP,
            None,
            None,
            "Graceful logout failed after town sweep",
            Some(err),
        );
    }
    let stop = harness.stop_keep_db();
    if !stop.clean || stop.first_error_line.is_some() {
        ctx.fail(
            "town_npcs::clean_shutdown",
            GROUP,
            None,
            None,
            "Server shutdown was not clean after town sweep",
            Some(format!(
                "exit={:?} err={:?}",
                stop.exit_code, stop.first_error_line
            )),
        );
        ctx.server_log_tail = Some(harness.log_tail());
    } else {
        ctx.pass(
            "town_npcs::clean_shutdown",
            GROUP,
            "Isolated server shut down cleanly (exit 0)",
        );
    }
    harness.shutdown();

    // Step G: Complete town_npcs::spawn_catalogue_full_gap with a deterministic mid-NIGHT isolated
    // server (UTC cycle +30m, 30m from day on either side) under the same server slot so both
    // SpawnPeriod::Day and SpawnPeriod::Night are positively and negatively verified live regardless
    // of real wall-clock time.
    if let Some((cat_res, day_res)) = deferred_spawn_full {
        let night_res: Result<String, String> = (|| {
            let night_offset_ms = epoch_offset_for_utc_cycle_ms(30 * 60 * 1000)?;
            let night_ini = format!("{}\n[General]\nepochOffsetMs = {night_offset_ms}\n", oracle_base_ini_content());
            let night_opts = HarnessOptions {
                data_dir: Some(config.data_dir.clone()),
                ini_content: Some(night_ini),
                require_observer: false,
                temp_prefix: "l2-oracle-towns-night-",
                ..HarnessOptions::default()
            };
            let mut night_harness = ServerHarness::spawn_custom(
                &config.repo_root,
                &config.binary_path,
                night_opts,
                Duration::from_secs(30),
                &env,
            )
            .map_err(|e| format!("spawn night server: {e}"))?;
            let night_port = night_harness.game_port();
            let inner = (|| -> Result<String, String> {
                ensure_char(night_port, ACCOUNT, CHAR_NAME, timeout)
                    .map_err(|e| format!("night ensure_char: {e}"))?;
                let (mut nclient, _) = login_and_read(night_port, ACCOUNT, true, 300, timeout)
                    .map_err(|e| format!("night login: {e}"))?;
                reopen_admin_panel(&mut nclient, timeout)?;
                let (saw_8522, saw_1551, saw_1565) =
                    probe_day_night_period_at_anchor(&mut nclient, true, timeout)?;
                let _ = nclient.logout_and_close_ack(timeout);
                if !saw_8522 || !saw_1551 || saw_1565 {
                    return Err(format!(
                        "NIGHT period mismatch: 8522={saw_8522} night_1551={saw_1551} day_1565={saw_1565}"
                    ));
                }
                Ok(format!("night(8522={saw_8522},1551={saw_1551},1565={saw_1565})"))
            })();
            let nstop = night_harness.stop_keep_db();
            night_harness.shutdown();
            let night_msg = inner?;
            if !nstop.clean || nstop.first_error_line.is_some() {
                return Err(format!(
                    "night server shutdown unclean: exit={:?} err={:?}",
                    nstop.exit_code, nstop.first_error_line
                ));
            }
            Ok(night_msg)
        })();
        match (cat_res, day_res, night_res) {
            (Ok(cat_msg), Ok(day_msg), Ok(night_msg)) => ctx.pass_with_rule(
                "town_npcs::spawn_catalogue_full_gap",
                GROUP,
                "npc.spawn_catalogue_integrity",
                format!("Full spawn census & live multi-file/day+night verification passed: {cat_msg}; {day_msg}; {night_msg}"),
            ),
            (Err(cat_err), day_r, night_r) => ctx.fail(
                "town_npcs::spawn_catalogue_full_gap",
                GROUP,
                None,
                Some("npc.spawn_catalogue_integrity"),
                "Full spawn census differs from npc-content-audit.json",
                Some(format!("{cat_err}; day={day_r:?}; night={night_r:?}")),
            ),
            (Ok(cat_msg), day_r, night_r) => ctx.fail(
                "town_npcs::spawn_catalogue_full_gap",
                GROUP,
                None,
                Some("npc.spawn_catalogue_integrity"),
                "Live multi-file or deterministic day/night spawn verification failed",
                Some(format!("day={day_r:?}; night={night_r:?}; census={cat_msg}")),
            ),
        }
    }

    ctx.into_result(
        &[GROUP],
        u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn find_vector_and_expected_u64_handle_present_and_missing() {
        let doc = json!({
            "vectors": [
                { "ruleId": "npc.spawn_catalogue_integrity", "id": "spawn-census", "expected": { "files": 10 } }
            ]
        });
        let found = find_vector(&doc, "npc.spawn_catalogue_integrity", "spawn-census").unwrap();
        assert_eq!(expected_u64(found, "files"), Ok(10));
        assert!(expected_u64(found, "missing").is_err());
        assert!(find_vector(&doc, "npc.spawn_catalogue_integrity", "other").is_err());
    }

    #[test]
    fn extract_bypass_matching_selects_expected_command() {
        let html = r#"<html><body><a action="BYPASS -H npc_123_Buy 10">Buy</a> <a action='bypass -h npc_123_DepositP'>Deposit</a></body></html>"#;
        assert_eq!(
            extract_bypass_matching(html, "deposit").as_deref(),
            Some("npc_123_DepositP")
        );
        assert_eq!(
            extract_bypass_matching(html, "buy").as_deref(),
            Some("npc_123_Buy 10")
        );
        assert_eq!(extract_bypass_matching(html, ""), None);
        assert_eq!(extract_bypass_matching(html, "multisell"), None);

        // Strict bypass opcode checks reject generic NpcHtmlMessage (0x0f) for service actions.
        assert!(dynamic_and_non_giran_bypass_ok(Some(0x11), "buy"));
        assert!(!dynamic_and_non_giran_bypass_ok(Some(0x0f), "buy"));
        assert!(dynamic_and_non_giran_bypass_ok(Some(0x41), "deposit"));
        assert!(!dynamic_and_non_giran_bypass_ok(Some(0x0f), "deposit"));
        assert!(dynamic_and_non_giran_bypass_ok(Some(0xd0), "multisell"));
        assert!(!dynamic_and_non_giran_bypass_ok(Some(0x0f), "multisell"));
        assert!(dynamic_and_non_giran_bypass_ok(Some(0x25), "seven-signs-dungeon-teleport"));
        assert!(dynamic_and_non_giran_bypass_ok(Some(0x0f), "seven-signs-dungeon-teleport"));
        assert!(!dynamic_and_non_giran_bypass_ok(Some(0x28), "seven-signs-dungeon-teleport"));
        assert!(dynamic_and_non_giran_bypass_ok(Some(0x0f), "class"));
        assert!(!dynamic_and_non_giran_bypass_ok(Some(0x0f), "unknown_service"));
    }

    #[test]
    #[ignore = "requires built --no-default-features l2-server binary (set L2_ORACLE_BINARY)"]
    fn live_lobby_and_towns_oracles() {
        let bin = std::env::var("L2_ORACLE_BINARY")
            .map(std::path::PathBuf::from)
            .expect("set L2_ORACLE_BINARY to built l2-server path");
        let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("repo root")
            .to_path_buf();
        let cfg = OracleConfig {
            data_dir: repo_root.join("data"),
            repo_root,
            binary_path: bin,
            timeout: Duration::from_secs(8),
            check_filter: None,
            progress: false,
            server_slots: OracleConfig::default_server_slots(),
            external_endpoints: None,
        };
        let lobby = crate::oracles::lobby_relog::run(&cfg);
        println!("LOBBY: pass={} fail={}", lobby.pass_count, lobby.fail_count);
        for c in &lobby.checks {
            println!("  [{:?}] {} — {} | {:?}", c.status, c.id, c.message, c.evidence);
        }
        let towns = run(&cfg);
        println!("TOWNS: pass={} fail={}", towns.pass_count, towns.fail_count);
        for c in &towns.checks {
            println!("  [{:?}] {} — {} | {:?}", c.status, c.id, c.message, c.evidence);
        }
        assert!(lobby.pass_count > 0);
        assert!(towns.pass_count > 0);
        assert!(
            lobby
                .checks
                .iter()
                .any(|c| c.id == "lobby_relog::clean_shutdown" && c.status == crate::oracles::OracleStatus::Pass)
        );
        assert!(
            towns
                .checks
                .iter()
                .any(|c| c.id == "town_npcs::clean_shutdown" && c.status == crate::oracles::OracleStatus::Pass)
        );
        let allowed_lobby_fails = ["lobby_relog::buff_and_effect_relog_persistence"];
        let allowed_town_fails = [
            "town_npcs::content_cross_reference_gap",
            "town_npcs::managed_spawns_gap",
            "town_npcs::dynamic_service_npcs_gap",
        ];
        for c in &lobby.checks {
            if c.status == crate::oracles::OracleStatus::Fail {
                assert!(
                    allowed_lobby_fails.contains(&c.id.as_str()),
                    "unexpected lobby FAIL: {} ({})",
                    c.id,
                    c.message
                );
            }
        }
        for c in &towns.checks {
            if c.status == crate::oracles::OracleStatus::Fail {
                assert!(
                    allowed_town_fails.contains(&c.id.as_str()),
                    "unexpected town FAIL: {} ({})",
                    c.id,
                    c.message
                );
            }
        }
    }

    struct TempDirGuard(std::path::PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn load_npc_template_ids_loads_overlay_and_rejects_empty_dir() {
        let guard = TempDirGuard(std::env::temp_dir().join(format!(
            "l2-npc-tpl-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
        let npcs = guard.0.join("Npcs");
        let pets = guard.0.join("Pets");
        fs::create_dir_all(&npcs).unwrap();
        fs::create_dir_all(&pets).unwrap();
        assert!(load_npc_template_ids(&guard.0).is_err());

        fs::write(npcs.join("a.json"), r#"[{"selfId":7001}]"#).unwrap();
        fs::write(pets.join("c4-quest-npcs.json"), r#"{"npcs":[{"selfId":7989}]}"#).unwrap();
        let ids = load_npc_template_ids(&guard.0).unwrap();
        assert!(ids.contains(&7001));
        assert!(ids.contains(&7989));
        assert_eq!(ids.len(), 2);
    }

    #[test]
    fn census_helpers_reject_malformed_inputs_and_count_accurately() {
        let guard = TempDirGuard(std::env::temp_dir().join(format!(
            "l2-town-census-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
        let base = &guard.0;
        let spawns = base.join("Npcs").join("Spawns");
        let skills = base.join("Npcs").join("Skills");
        fs::create_dir_all(&spawns).unwrap();
        fs::create_dir_all(&skills).unwrap();

        fs::write(
            spawns.join("c4_quest_content.json"),
            r#"[{"spawns":[{"selfId":7001,"total":2,"coords":[{"locX":1,"locY":2},{"locX":3,"locY":4}]}]}]"#,
        )
        .unwrap();
        fs::write(
            skills.join("bindings.json"),
            r#"[{"npcId":7001,"skillId":10,"level":1},{"npcId":7001,"skillId":10,"level":1},{"npcId":12526,"skillId":99,"level":1}]"#,
        )
        .unwrap();
        fs::write(skills.join("active.json"), r#"[{"selfId":10}]"#).unwrap();
        fs::write(base.join("Npcs").join("ai.json"), r#"{"7001":"FIGHTER"}"#).unwrap();

        let mut tpl = HashSet::new();
        tpl.insert(7001);
        let sp = compute_spawn_census(base, &tpl).unwrap();
        assert_eq!(sp.files_including_schema, 1);
        assert_eq!(sp.areas, 1);
        assert_eq!(sp.definitions, 1);
        assert_eq!(sp.instances, 2);
        assert_eq!(sp.quest_content_defs, 1);
        assert_eq!(sp.missing_templates, 0);
        assert!(!sp.chest_7989_static_spawn);

        let sk = compute_skill_binding_census(base, &tpl).unwrap();
        assert_eq!(sk.rows, 3);
        assert_eq!(sk.distinct_triples, 2);
        assert_eq!(sk.duplicate_triples, 1);
        assert_eq!(sk.unique_npcs, 2);
        assert_eq!(sk.unique_skills, 2);
        assert_eq!(sk.template_less_skill_ids, 1);
        assert_eq!(sk.pet_only_npc_ids, vec![12526]);

        let (ai_n, ai_dist) = compute_ai_distribution(base).unwrap();
        assert_eq!(ai_n, 1);
        assert_eq!(ai_dist.get("FIGHTER"), Some(&1));

        fs::write(base.join("Npcs").join("ai.json"), r#"{"7001":123}"#).unwrap();
        assert!(compute_ai_distribution(base).is_err());
    }

    #[test]
    fn verify_live_quest_npc_closure_checks_real_data_and_rejects_missing_npc() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let templates = load_npc_template_ids(&data_dir).expect("load npc templates");
        let sp_census = compute_spawn_census(&data_dir, &templates).expect("compute spawn census");
        let spawn_ids = &sp_census.all_spawn_ids;
        // 186 declarative quest NPC references (includes Q296 drop target 394).
        let ok = verify_live_quest_npc_closure(&templates, spawn_ids, 41, 186, 0, 0)
            .expect("all live declarative quest NPCs must resolve");
        assert!(ok.contains("186/186") && ok.contains("41 quests"), "{ok}");

        // Negative controls: removing either a template or a static spawn for an active
        // declarative quest talk NPC or kill target NPC must fail closure verification.
        let sample_talk_npc = beginner_defs::definitions()[0].start_npc;
        let sample_kill_npc = compiled_meta(&beginner_defs::definitions()[0]).kill_npcs[0];
        for sample_npc in [sample_talk_npc, sample_kill_npc] {
            let mut tpl_missing = templates.clone();
            tpl_missing.remove(&sample_npc);
            let tpl_err = verify_live_quest_npc_closure(&tpl_missing, spawn_ids, 41, 186, 0, 0)
                .expect_err("missing template must fail closure");
            assert!(tpl_err.contains(&sample_npc.to_string()), "{tpl_err}");

            let mut sp_missing = spawn_ids.clone();
            sp_missing.remove(&sample_npc);
            let sp_err = verify_live_quest_npc_closure(&templates, &sp_missing, 41, 186, 0, 0)
                .expect_err("missing static spawn must fail closure");
            assert!(sp_err.contains(&sample_npc.to_string()), "{sp_err}");
        }
    }

    #[test]
    fn parse_gatekeeper_teleport_links_handles_paid_free_and_malformed_html() {
        let html = r#"<html><body>Region where teleporting is possible<br><a action="bypass -h gatekeeper-teleport 15" msg="811;The Village of Gludin">The Village of Gludin - 18000 Adena</a><br1><a action="bypass -h gatekeeper-teleport 30" msg="811;Ruins">Teleport into the ruins</a><br1></body></html>"#;
        let links = parse_gatekeeper_teleport_links(html).unwrap();
        assert_eq!(links, vec![(15, 18_000), (30, 0)]);

        for bad in [
            "<html><body>no links</body></html>",
            r#"<a action="bypass -h gatekeeper-teleport abc">Bad</a>"#,
            r#"<a action="bypass -h gatekeeper-teleport 15">Unclosed"#,
            r#"<a action="bypass -h gatekeeper-teleport 15">NoSep 0 Adena</a>"#,
            r#"<a action="bypass -h gatekeeper-teleport 15">Zero - 0 Adena</a>"#,
        ] {
            assert!(parse_gatekeeper_teleport_links(bad).is_err(), "expected err for {bad}");
        }
    }

    #[test]
    fn catalog_integrity_helpers_enforce_positive_and_negative_controls() {
        let mut tpls = HashSet::new();
        tpls.insert(7001);
        tpls.insert(545);
        assert_eq!(
            count_missing_spawn_refs(&[SpawnEntry { self_id: 7001, x: 1, y: 2 }, SpawnEntry { self_id: 545, x: 3, y: 4 }], &tpls),
            0
        );
        assert_eq!(
            count_missing_spawn_refs(&[SpawnEntry { self_id: 7001, x: 1, y: 2 }, SpawnEntry { self_id: 999_999, x: 3, y: 4 }], &tpls),
            1
        );

        assert!(check_coverage_thresholds(10_319, 10_310, 9_781, 9_781, 12, 12).is_ok());
        assert!(check_coverage_thresholds(10_309, 10_310, 9_781, 9_781, 12, 12).is_err());
        assert!(check_coverage_thresholds(10_319, 10_310, 9_780, 9_781, 12, 12).is_err());
        assert!(check_coverage_thresholds(10_319, 10_310, 9_781, 9_781, 11, 12).is_err());
    }
}
