//! C4 behavioral parity oracle module: `c4_services_world` (31 checks).
//!
//! Covers:
//! - 4.1  Karma gating on regular merchant, warehouse keeper, and gatekeeper NPCs
//! - 4.2  MultiSell list-id independence, castle tax formula, keep_enchanted, insufficient adena
//! - 4.3  Active quest cap of 16 + slot release via QuestAbort
//! - 4.4  Quest registry completeness (all 9 families, playability audit, 600-699 series) + live controls
//! - 4.12 Consumable skill mapping integrity (healing/haste potions, mana drugs)
//! - 4.13 Spellbook requirement on skill acquisition + core C4 skill catalog (`1323`, etc.)
//! - 4.16 Clan Hall door wire packets (`0x4c`/`0x4d`) + non-castle door catalog completeness
//! - 4.17 Environmental zones (`damage`/`poison`/`swamp`/`mother_tree`) + combat arenas
//! - 4.18 Live Gatekeeper teleport execution (coords, Adena fee at Lv10 & Lv50, free route, guards)
//! - 4.19 Live SoE, BSoE & Unstuck (`i_escape`) execution (cast times, consumption, PK-point, dead guard)
//! - D6   Live E2E quest playthroughs (Q261 repeatable Adena/EXP + Q158 one-time item/lockout)
//! - D9   Chat channels, friend list, block list, recommend, social emotes, walk/run toggle
//! - D1   Item destroy (0x59), weight penalties, grade penalties (D-S), inventory/WH slot caps
//! - D6   Live 1st/2nd/3rd class transfers, skill trainer (0x6b/0x6c), subclass system
//!
//! Zero SQL outcome seeding. Opens SQLite strictly read-only.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use l2_world_data::zones::is_in_giran_arena;
use l2_c4_protocol::vehicle_packets::{
    decode_get_off_vehicle, decode_get_on_vehicle, decode_move_to_location_in_vehicle,
    decode_stop_move_in_vehicle, decode_validate_location_in_vehicle, decode_vehicle_departure,
    decode_vehicle_info,
};
use l2_c4_protocol::PacketWriter;
use serde_json::Value;

use crate::oracles::parity_helpers::{
    admin_change_class, admin_full_buff, admin_give_adena, admin_set_level, admin_shop_buy,
    admin_teleport_and_appear, fail_ev, fail_msg, finalize_harness, latest_actor_hp,
    latest_hp_mp_for, latest_user_info_for, login_or_create_char, open_admin_panel,
    read_char_adena_ro, read_char_ro, read_clan_ro, record_check, restart_point_and_appear,
    send_purchase_raw, spawn_parity_harness, talk_to_npc_at, ATTR_CUR_HP, ATTR_CUR_MP,
};
use crate::oracles::{open_db_readonly, oracle_base_ini_content, oracle_env, OracleConfig, OracleCtx, OracleModuleResult};
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{dist_2d, select_target, wait_for_mob};
use crate::wire_client::{
    decode_abnormal_status_entries, decode_acquire_skill_info, decode_acquire_skill_list,
    decode_change_wait_type, decode_char_info, decode_delete_object_id, decode_die,
    decode_door_info, decode_door_status_update, decode_etc_status_update,
    decode_ex_storage_max_count, decode_friend_list, decode_friend_recv_request,
    decode_items_list, decode_join_party, decode_macro_list, decode_magic_skill_use, decode_multi_sell_list,
    decode_npc_html_message, decode_npc_info_header, decode_package_sendable_list,
    decode_package_to_list, decode_purchase_list, decode_quest_list, decode_shortcut_init,
    decode_shortcut_register, decode_show_board, decode_skills_list, decode_social_action,
    decode_spawn_item, decode_speak, decode_status_update, decode_stop_move_loc,
    decode_system_message, decode_teleport_to_location, decode_user_info, decode_walk_and_run,
    decode_warehouse_list, C4WireClient, ItemListEntry, SysMsgParam,
};

pub(crate) const GROUP: &str = "c4_services_world";

const ACCOUNT_1: &str = "headless_1";
const CHAR_1: &str = "HeadlessChar1";
const ACCOUNT_2: &str = "headless_2";
const CHAR_2: &str = "HeadlessChar2";
const ACCOUNT_3: &str = "headless_3";
const CHAR_3: &str = "HeadlessChar3";
const ACCOUNT_4: &str = "headless_4";
const CHAR_4: &str = "HeadlessChar4";
const ACCOUNT_5: &str = "headless_5";
const CHAR_5: &str = "HeadlessChar5";
const ACCOUNT_6: &str = "headless_6";
const CHAR_6: &str = "HeadlessChar6";
const ACCOUNT_7: &str = "headless_7";
const CHAR_7: &str = "HeadlessChar7";
const ACCOUNT_8: &str = "headless_8";
const CHAR_8: &str = "HeadlessChar8";
const ACCOUNT_9: &str = "headless_9";
const CHAR_9: &str = "HeadlessChar9";
const ELVEN_FIGHTER_CLASS_ID: i32 = 18;
const TRISHA_ID: i32 = 7059;
const TRISHA_SPOT: (i32, i32, i32) = (15_631, 142_885, -2_704);
const TIRAMISA_ID: i32 = 7429;
const TIRAMISA_SPOT: (i32, i32, i32) = (49_328, 248_416, -5_952);
const GIRAN_CH_DOORMAN_ID: i32 = 8448;
const GIRAN_CH_DOORMAN_SPOT: (i32, i32, i32) = (83_680, 145_456, -3_400);
const SCROLL_OF_ESCAPE_ID: i32 = 736;
const BLESSED_SOE_ID: i32 = 1538;
const GIRAN_GK_DEST: (i32, i32, i32) = (83_400, 147_943, -3_404);
const DION_GK_DEST: (i32, i32, i32) = (15_670, 142_983, -2_705);
const ELVEN_RUINS_EXIT_DEST: (i32, i32, i32) = (-113_329, 235_327, -3_653);

const MERCHANT_HELVETIA_ID: i32 = 7081;
const MERCHANT_HELVETIA_SPOT: (i32, i32, i32) = (80_518, 147_922, -3_506);
const WAREHOUSE_WILFORD_ID: i32 = 7005;
const WAREHOUSE_WILFORD_SPOT: (i32, i32, i32) = (-81_512, 243_424, -3_720);
const GATEKEEPER_CLARISSA_ID: i32 = 7080;
const GATEKEEPER_CLARISSA_SPOT: (i32, i32, i32) = (83_396, 147_904, -3_404);
const GALLADUCCI_ID: i32 = 7097;
const GALLADUCCI_SPOT: (i32, i32, i32) = (79_599, 145_522, -3_494);
const ALEXANDRIA_ID: i32 = 7098;
const ALEXANDRIA_SPOT: (i32, i32, i32) = (79_599, 145_457, -3_494);
const PUSHKIN_ID: i32 = 7300;
const PUSHKIN_SPOT: (i32, i32, i32) = (77_458, 148_169, -3_595);
const PANO_ID: i32 = 7078;
const PANO_SPOT: (i32, i32, i32) = (16_970, 170_391, -3_496);
const CRYSTAL_D_ID: i32 = 1458;
const CRYSTAL_C_ID: i32 = 1459;
const BLACKSMITH_D_EXCHANGE_LIST_ID: i32 = 1001;
const FISHERMAN_KLAUS_ID: i32 = 8579;
const FISHERMAN_KLAUS_SPOT: (i32, i32, i32) = (149_278, -57_653, -2_968);
const OPEN_FIELD_SPOT: (i32, i32, i32) = (80_000, 140_000, -3_500);
const GIRAN_CH_DOOR_ID: i32 = 22_220_012;
const GIRAN_CH_DOOR_2_ID: i32 = 22_220_011;
const GIRAN_CH_HALL_ID: i32 = 44;
const GIRAN_CH_DOOR_SPOT: (i32, i32, i32) = (83_618, 145_382, -3_360);
const GIRAN_CH_DOOR_OUTSIDE: (i32, i32, i32) = (83_664, 145_328, -3_392);
const GIRAN_CH_DOOR_INSIDE: (i32, i32, i32) = (83_536, 145_328, -3_392);
const GIRAN_CH_DOOR_MID_X: i32 = 83_600;
const GIRAN_AUCTIONEER_ID: i32 = 7767;
const GIRAN_AUCTIONEER_SPOT: (i32, i32, i32) = (81_424, 149_728, -3_464);
const CH_DOOR_WEEK_SEC: i64 = 7 * 86_400;
const CRUMA_DOOR_ID: i32 = 20_210_001;
const CRUMA_DOOR_SPOT: (i32, i32, i32) = (17_624, 112_427, -6_456);
const COLOSSEUM_DOOR_ID: i32 = 24_190_001;
const COLOSSEUM_DOOR_SPOT: (i32, i32, i32) = (147_086, 46_721, -3_289);
const SEPULCHER_DOOR_ID: i32 = 25_150_001;
const SEPULCHER_DOOR_SPOT: (i32, i32, i32) = (179_516, -88_988, -7_068);
const VALAKAS_DOOR_ID: i32 = 24_210_004;
const VALAKAS_DOOR_SPOT: (i32, i32, i32) = (190_918, -115_529, -1_529);
const SWAMP_SPOT: (i32, i32, i32) = (43_817, 17_329, -4_293);
const DEVIL_POISON_SPOT: (i32, i32, i32) = (48_233, 220_895, -3_528);
const DEVIL_POISON_OUTSIDE_SPOT: (i32, i32, i32) = (83_400, 147_943, -3_404);
const DAMAGE_ZONE_SPOT: (i32, i32, i32) = (172_328, -115_430, -4_378);
const MOTHER_TREE_SPOT: (i32, i32, i32) = (45_366, 49_529, -3_021);

const GREATER_HEALING_POTION_ID: i32 = 1539;
const HEALING_POTION_ID: i32 = 1061;
const HASTE_POTION_ID: i32 = 734;
const MANA_DRUG_ID: i32 = 726;
const MANA_POTION_ID: i32 = 728;

// 17 distinct Human-eligible quests (race=None, min_level <= 28, no prerequisite item) with real NPC spawns.
const QUEST_FIXTURES: &[(i32, i32, (i32, i32, i32))] = &[
    (257, 7039, (-82_236, 241_573, -3_728)),
    (347, 7526, (115_315, -182_155, -1_444)),
    (325, 7336, (-14_005, 126_542, -3_148)),
    (259, 7497, (-114_685, 222_291, -2_925)),
    (362, 7957, (18_378, 145_052, -3_074)),
    (306, 7004, (-84_204, 240_403, -3_717)),
    (317, 7361, (45_610, 49_008, -3_059)),
    (379, 7074, (16_937, 144_041, -3_014)),
    (326, 7435, (-79_705, 155_131, -3_176)),
    (328, 7436, (-16_832, 210_256, -3_661)),
    (380, 7069, (16_236, 142_153, -2_688)),
    (298, 7333, (-16_623, 124_028, -3_118)),
    (369, 7376, (-79_557, 150_982, -3_043)),
    (370, 7612, (-16_895, 194_229, -4_207)),
    (330, 7469, (21_040, 144_608, -3_069)),
    (363, 7956, (17_025, 146_070, -3_074)),
    // Q340 (Subjugation of Lizardmen) starts at Guard Weisz (7385) in Gludin Village.
    (340, 7385, (-77_291, 155_983, -3_191)),
];

const ARENA_SPOTS: &[(&str, (i32, i32, i32), (i32, i32, i32))] = &[
    ("giran_arena", (73_000, 142_760, -3_768), (73_890, 142_656, -3_778)),
    ("gludin_arena", (-88_000, 142_000, -3_640), (-86_800, 142_500, -3_640)),
    ("monster_derby", (12_661, 183_400, -3_560), (14_500, 183_400, -3_560)),
    ("colosseum_1", (149_460, 46_725, -3_413), (146_900, 46_725, -3_413)),
];

struct SkillCatalogEntry {
    name: String,
    level_count: usize,
    buff_ms: i64,
    first_item_id: i64,
}

fn load_and_validate_skill_catalog(
    data_dir: &Path,
) -> Result<(BTreeMap<i32, SkillCatalogEntry>, Vec<String>), String> {
    let mut catalog: BTreeMap<i32, SkillCatalogEntry> = BTreeMap::new();
    let mut schema_errors = Vec::new();
    for (rel, expected_passive, require_time) in [
        ("Skills/Active/active.json", Some(false), true),
        ("Skills/Passive/passive.json", Some(true), false),
        ("Skills/Switch/switch.json", None, false),
    ] {
        let path = data_dir.join(rel);
        if !path.is_file() {
            return Err(format!("missing skill catalog file {}", path.display()));
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        let val: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("parse {}: {e}", path.display()))?;
        let Some(arr) = val.as_array() else {
            return Err(format!("{} must be a JSON array", path.display()));
        };
        for (idx, item) in arr.iter().enumerate() {
            let Some(sid) = item
                .get("selfId")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
                .filter(|&v| v > 0)
            else {
                schema_errors.push(format!("{rel}[{idx}]:invalid_or_missing_selfId"));
                continue;
            };
            if catalog.contains_key(&sid) {
                schema_errors.push(format!("{rel}[{idx}]:duplicate_skill_id_{sid}"));
                continue;
            }
            let Some(tmpl) = item.get("template").and_then(Value::as_object) else {
                schema_errors.push(format!("{rel}:skill_{sid}_missing_template"));
                continue;
            };
            let name = tmpl
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let lower = name.to_ascii_lowercase();
            // Skill 2004 is a pre-existing legacy `notDone` rule entry in skill_rules_data.rs.
            let is_legacy_not_done = sid == 2004;
            if !is_legacy_not_done
                && (lower.is_empty()
                    || matches!(lower.as_str(), "none" | "null" | "deleted" | "dummy" | "placeholder" | "unknown")
                    || lower.contains("deleted"))
            {
                schema_errors.push(format!("{rel}:skill_{sid}_placeholder_or_deleted_name:{name:?}"));
                continue;
            }
            let is_known_passive_file_active_npc_skill = rel == "Skills/Passive/passive.json"
                && matches!(
                    sid,
                    4041 | 4043
                        | 4044
                        | 4133
                        | 4134
                        | 4143
                        | 4144
                        | 4145
                        | 4146
                        | 4148
                        | 4149
                        | 4150
                        | 4162
                        | 4167
                        | 4223
                        | 4224
                        | 4234
                        | 4263
                        | 4264
                        | 7004
                );
            let mut buff_ms = 0i64;
            if let Some(exp_p) = expected_passive {
                match tmpl.get("passive").and_then(Value::as_bool) {
                    Some(got) if got == exp_p => {}
                    Some(false) if is_known_passive_file_active_npc_skill => {
                        match item.get("time").and_then(Value::as_object) {
                            Some(time_obj) => {
                                let ht = time_obj.get("hitTime").and_then(Value::as_i64);
                                let ru = time_obj.get("reuse").and_then(Value::as_i64);
                                let bf = time_obj.get("buff").and_then(Value::as_i64);
                                match (ht, ru, bf) {
                                    (Some(h), Some(r), None) if h >= 0 && r >= 0 => {}
                                    (Some(h), Some(r), Some(b)) if h >= 0 && r >= 0 && b >= 0 => {
                                        buff_ms = b;
                                    }
                                    _ => {
                                        schema_errors.push(format!("{rel}:skill_{sid}_invalid_time_fields"));
                                        continue;
                                    }
                                }
                            }
                            None => {
                                schema_errors.push(format!("{rel}:skill_{sid}_missing_time_object"));
                                continue;
                            }
                        }
                    }
                    other => {
                        schema_errors.push(format!("{rel}:skill_{sid}_passive_mismatch:{other:?}"));
                        continue;
                    }
                }
            }
            if require_time {
                match item.get("time").and_then(Value::as_object) {
                    Some(time_obj) => {
                        let ht = time_obj.get("hitTime").and_then(Value::as_i64);
                        let ru = time_obj.get("reuse").and_then(Value::as_i64);
                        let bf = time_obj.get("buff").and_then(Value::as_i64);
                        match (ht, ru, bf) {
                            (Some(h), Some(r), Some(b)) if h >= 0 && r >= 0 && b >= 0 => buff_ms = b,
                            _ => {
                                schema_errors.push(format!("{rel}:skill_{sid}_invalid_time_fields"));
                                continue;
                            }
                        }
                    }
                    None => {
                        schema_errors.push(format!("{rel}:skill_{sid}_missing_time_object"));
                        continue;
                    }
                }
            }
            let Some(levels) = item.get("levels").and_then(Value::as_array).filter(|a| !a.is_empty()) else {
                schema_errors.push(format!("{rel}:skill_{sid}_missing_or_empty_levels"));
                continue;
            };
            let mut first_item_id = 0i64;
            let mut lv_ok = true;
            for (li, lv) in levels.iter().enumerate() {
                let level_num = lv.get("level").and_then(Value::as_i64);
                let power = lv.get("power").and_then(Value::as_f64);
                let mp = lv.get("mp").and_then(Value::as_f64);
                let hp = lv.get("hp").and_then(Value::as_f64);
                let iid = lv.get("itemId").and_then(Value::as_i64);
                let icnt = lv.get("itemCount").and_then(Value::as_i64);
                match (level_num, power, mp, hp, iid, icnt) {
                    (Some(l), Some(pw), Some(m), Some(h), Some(id), Some(cnt))
                        if l >= 1 && pw.is_finite() && m.is_finite() && m >= 0.0 && h.is_finite() && h >= 0.0 && id >= 0 && cnt >= 0 =>
                    {
                        if li == 0 {
                            first_item_id = id;
                        }
                    }
                    _ => {
                        schema_errors.push(format!("{rel}:skill_{sid}_lv_{li}_invalid_fields"));
                        lv_ok = false;
                        break;
                    }
                }
            }
            if !lv_ok {
                continue;
            }
            catalog.insert(
                sid,
                SkillCatalogEntry {
                    name: name.to_string(),
                    level_count: levels.len(),
                    buff_ms,
                    first_item_id,
                },
            );
        }
    }
    Ok((catalog, schema_errors))
}

fn extract_first_gatekeeper_dest(html: &str) -> Option<String> {
    let marker = "bypass -h gatekeeper-teleport ";
    let idx = html.find(marker)?;
    let rest = &html[idx + marker.len()..];
    let end = rest.find('"')?;
    let dest = rest[..end].trim();
    (!dest.is_empty()).then(|| dest.to_string())
}

fn read_item_counts_and_enchants_ro(
    db_path: &Path,
    char_name: &str,
    self_id: i32,
) -> Result<Vec<(i64, i64, i64)>, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    let mut stmt = conn
        .prepare(
            "SELECT i.id, i.amount, i.enchant FROM items i \
             JOIN characters c ON c.id = i.characterId \
             WHERE c.name = ?1 AND i.selfId = ?2 AND i.amount > 0 \
             ORDER BY i.id",
        )
        .map_err(|e| format!("prepare ro item query '{char_name}'/{self_id}: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params![char_name, self_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_err(|e| format!("run ro item query '{char_name}'/{self_id}: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("collect ro item query '{char_name}'/{self_id}: {e}"))?;
    Ok(rows)
}

fn drain_trailing_action_failed(client: &mut C4WireClient, after_seq: u64) {
    let _ = client.wait_packet(
        after_seq.saturating_add(1),
        Duration::from_millis(350),
        |p| p.opcode == Some(0x25),
    );
}

fn enchant_item_live(
    client: &mut C4WireClient,
    scroll_obj_id: i32,
    target_obj_id: i32,
    timeout: Duration,
) -> Result<(), String> {
    let seq_arm = client.next_seq();
    client.use_item(scroll_obj_id)?;
    let _ = client
        .wait_packet(seq_arm, timeout, |p| p.opcode == Some(0x6f))
        .map_err(|e| format!("enchant scroll use did not emit ChooseInventoryItem (0x6f): {e}"))?;
    let seq_ench = client.next_seq();
    client.enchant_item(target_obj_id)?;
    let res_pkt = client
        .wait_packet(seq_ench, timeout, |p| p.opcode == Some(0x81))
        .map_err(|e| format!("enchant_item did not emit EnchantResult (0x81): {e}"))?;
    if res_pkt.body.len() < 5 {
        return Err(format!("EnchantResult (0x81) truncated: len={}", res_pkt.body.len()));
    }
    let code = i32::from_le_bytes([
        res_pkt.body[1],
        res_pkt.body[2],
        res_pkt.body[3],
        res_pkt.body[4],
    ]);
    if code != 0 {
        return Err(format!("EnchantResult expected 0 (success), got {code}"));
    }
    client.pump(Duration::from_millis(120));
    Ok(())
}

fn assert_karma_refused(
    c1: &mut C4WireClient,
    label: &str,
    bypass_cmd: &str,
    forbidden_opcode: u8,
    violations: &mut Vec<String>,
) -> Result<(), (String, Option<String>)> {
    let seq = c1.next_seq();
    c1.bypass(bypass_cmd).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(350));
    let saw_forbidden = c1.packets_from(seq).any(|p| p.opcode == Some(forbidden_opcode));
    let saw_refusal_speak = c1.packets_from(seq).any(|p| {
        p.opcode == Some(0x4a)
            && decode_speak(&p.body)
                .is_ok_and(|s| s.text.to_ascii_lowercase().contains("not welcome"))
    });
    let saw_action_failed = c1.packets_from(seq).any(|p| p.opcode == Some(0x25));
    if saw_forbidden {
        violations.push(format!("{label}_emitted_0x{forbidden_opcode:02x}_for_karma_player"));
    }
    if !saw_refusal_speak || !saw_action_failed {
        violations.push(format!(
            "{label}_missing_refusal(speak={saw_refusal_speak},action_failed={saw_action_failed})"
        ));
    }
    Ok(())
}

fn send_user_command(client: &mut C4WireClient, command: i32) -> Result<(), String> {
    let mut pkt = Vec::with_capacity(5);
    pkt.push(0xaa);
    pkt.extend_from_slice(&command.to_le_bytes());
    client.send_raw(&pkt)
}

fn kill_char_for_pk(
    killer: &mut C4WireClient,
    killer_name: &str,
    victim: &mut C4WireClient,
    victim_name: &str,
    db_path: &Path,
    spot: (i32, i32, i32),
    timeout: Duration,
) -> Result<(i32, i64), String> {
    let victim_id = victim
        .actor_id()
        .ok_or_else(|| "missing victim actor_id".to_string())?;
    admin_teleport_and_appear(killer, spot.0, spot.1, spot.2, timeout)?;
    admin_teleport_and_appear(victim, spot.0 + 30, spot.1, spot.2, timeout)?;
    select_target(killer, victim_id, spot.0 + 30, spot.1, spot.2, timeout)?;
    // Note: send attack once; server auto-attack continues swings. Re-send only if no 0x05 seen.
    let seq_atk = killer.next_seq();
    let seq_victim = victim.next_seq();
    let mut last_send = Instant::now() - Duration::from_secs(2);
    let mut last_msg: Option<String> = None;
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut killed = false;
    while Instant::now() < deadline {
        // Send attack periodically at >1.6s cadence so swings are never disrupted mid-flight.
        if last_send.elapsed() >= Duration::from_millis(1600) {
            killer.attack(victim_id, spot.0 + 30, spot.1, spot.2, true)?;
            last_send = Instant::now();
        }
        let _ = killer.poll_packet(Duration::from_millis(160)); // best-effort poll during combat
        let _ = victim.poll_packet(Duration::from_millis(80)); // best-effort poll during combat
        if let Some(txt) = killer
            .packets_from(seq_atk)
            .filter_map(|p| match p.opcode {
                Some(0x4a) => decode_speak(&p.body).ok().map(|s| format!("speak:{}", s.text)),
                Some(0x64) => decode_system_message(&p.body)
                    .ok()
                    .map(|m| format!("sysmsg:{}", m.message_id)),
                _ => None,
            })
            .last()
        {
            last_msg = Some(txt);
        }
        if killer.packets_from(seq_atk).chain(victim.packets_from(seq_victim)).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == victim_id
        }) {
            killed = true;
            break;
        }
    }
    if !killed {
        let v_hp = latest_hp_mp_for(victim, victim_id, 0).0;
        let v_db_karma = read_char_ro(db_path, victim_name).ok().map(|r| r.karma); // best-effort diagnostic
        let k_ops: Vec<String> = killer.packets_from(seq_atk).map(|p| format!("{:?}", p.opcode.map(|o| format!("0x{o:02x}")))).collect();
        let v_ops: Vec<String> = victim.packets_from(seq_victim).map(|p| format!("{:?}", p.opcode.map(|o| format!("0x{o:02x}")))).collect();
        return Err(format!(
            "killer failed to kill victim within 20s (victim_hp={v_hp:?}, victim_id={victim_id}, db_karma={v_db_karma:?}, last_msg={last_msg:?}, k_ops={k_ops:?}, v_ops={v_ops:?})"
        ));
    }
    killer.pump(Duration::from_millis(250));
    // Always revive victim back to village immediately so subsequent arena probes stay clean.
    let seq_vrst = victim.next_seq();
    victim.restart_point(0)?;
    if let Ok(tp_pkt) = victim.wait_packet(seq_vrst, timeout, |p| p.opcode == Some(0x28)) {
        let seq_app = victim.next_seq().max(tp_pkt.seq.saturating_add(1));
        victim.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30))?;
        let _ = victim.wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04));
    }
    victim.pump(Duration::from_millis(300));
    let row = read_char_ro(db_path, killer_name)?;
    let karma = killer
        .packet_log()
        .iter()
        .rev()
        .take_while(|p| p.seq >= seq_atk)
        .find_map(|p| (p.opcode == Some(0x04)).then(|| decode_user_info(&p.body).ok()).flatten())
        .map_or_else(|| i32::try_from(row.karma).unwrap_or(0), |ui| ui.karma);
    Ok((karma, row.pk))
}

fn check_4_1_karma_npc_refusal(
    c1: &mut C4WireClient,
    killer_name: &str,
    c2: &mut C4WireClient,
    victim_name: &str,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let initial = read_char_ro(db_path, killer_name).map_err(fail_msg)?;
    if initial.karma != 0 {
        return Err(fail_ev(
            format!("karma_npc_refusal precondition violated: {killer_name} must start with karma == 0"),
            format!("karma={}", initial.karma),
        ));
    }

    // Positive controls: karma == 0 character is served by merchant (buy+sell),
    // warehouse (deposit+withdraw), gatekeeper, fisherman (buy+sell+guild), and multisell.
    let (_, _html_m) = talk_to_npc_at(c1, MERCHANT_HELVETIA_ID, MERCHANT_HELVETIA_SPOT, timeout)
        .map_err(|e| fail_ev("positive merchant talk failed", e))?;
    let seq = c1.next_seq();
    c1.bypass("buy-shop npc").map_err(fail_msg)?;
    let p_m = c1
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x11))
        .map_err(|e| fail_ev("positive merchant buy-shop did not open BuyList (0x11)", e))?;
    drain_trailing_action_failed(c1, p_m.seq);
    let seq_msell = c1.next_seq();
    c1.bypass("sell-shop").map_err(fail_msg)?;
    let p_ms = c1
        .wait_packet(seq_msell, timeout, |p| p.opcode == Some(0x10))
        .map_err(|e| fail_ev("positive merchant sell-shop did not open SellList (0x10)", e))?;
    drain_trailing_action_failed(c1, p_ms.seq);

    let (_, _html_w) = talk_to_npc_at(c1, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout)
        .map_err(|e| fail_ev("positive warehouse talk failed", e))?;
    let seq = c1.next_seq();
    c1.bypass("warehouse deposit").map_err(fail_msg)?;
    let p_wd = c1
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x41))
        .map_err(|e| fail_ev("positive warehouse did not open WareHouseDepositList (0x41)", e))?;
    drain_trailing_action_failed(c1, p_wd.seq);
    let seq_ww = c1.next_seq();
    c1.bypass("warehouse withdraw").map_err(fail_msg)?;
    let p_ww = c1
        .wait_packet(seq_ww, timeout, |p| p.opcode == Some(0x42))
        .map_err(|e| fail_ev("positive warehouse did not open WareHouseWithdrawalList (0x42)", e))?;
    drain_trailing_action_failed(c1, p_ww.seq);

    let (_, _html_g) = talk_to_npc_at(c1, GATEKEEPER_CLARISSA_ID, GATEKEEPER_CLARISSA_SPOT, timeout)
        .map_err(|e| fail_ev("positive gatekeeper talk failed", e))?;
    // Open Clarissa's destination submenu first, then parse the first offered destination ID.
    let seq_menu = c1.next_seq();
    c1.bypass("gatekeeper-teleport").map_err(fail_msg)?;
    let menu_pkt = c1
        .wait_packet(seq_menu, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| fail_ev("positive gatekeeper submenu did not open", e))?;
    let list_html = decode_npc_html_message(&menu_pkt.body)
        .map(|m| m.html)
        .unwrap_or_default();
    let dest_bypass = extract_first_gatekeeper_dest(&list_html)
        .ok_or_else(|| fail_ev("positive gatekeeper submenu listed no destinations", list_html.chars().take(160).collect::<String>()))?;
    let seq = c1.next_seq();
    c1.bypass(&format!("gatekeeper-teleport {dest_bypass}")).map_err(fail_msg)?;
    let gk_pos = c1
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x28))
        .map_err(|e| fail_ev(format!("positive gatekeeper teleport '{dest_bypass}' failed"), e))?;
    let seq_app = c1.next_seq().max(gk_pos.seq.saturating_add(1));
    c1.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30))
        .map_err(fail_msg)?;
    let _ = c1
        .wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| fail_ev("positive gatekeeper Appearing(0x30) missing UserInfo(0x04)", e))?;
    // Re-open Clarissa and verify diamond-exchange menu is also served when karma == 0.
    let (_, _) = talk_to_npc_at(c1, GATEKEEPER_CLARISSA_ID, GATEKEEPER_CLARISSA_SPOT, timeout)
        .map_err(|e| fail_ev("positive gatekeeper re-talk for diamond-exchange failed", e))?;
    let seq_de = c1.next_seq();
    c1.bypass("diamond-exchange").map_err(fail_msg)?;
    let p_de = c1
        .wait_packet(seq_de, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| fail_ev("positive gatekeeper diamond-exchange did not emit NpcHtml (0x0f)", e))?;
    drain_trailing_action_failed(c1, p_de.seq);

    let (_, _) = talk_to_npc_at(c1, FISHERMAN_KLAUS_ID, FISHERMAN_KLAUS_SPOT, timeout)
        .map_err(|e| fail_ev("positive fisherman talk failed", e))?;
    let seq_f = c1.next_seq();
    c1.bypass("buy-shop npc").map_err(fail_msg)?;
    let p_fb = c1
        .wait_packet(seq_f, timeout, |p| p.opcode == Some(0x11))
        .map_err(|e| fail_ev("positive fisherman buy-shop did not open BuyList (0x11)", e))?;
    drain_trailing_action_failed(c1, p_fb.seq);
    let seq_fs = c1.next_seq();
    c1.bypass("sell-shop").map_err(fail_msg)?;
    let p_fs = c1
        .wait_packet(seq_fs, timeout, |p| p.opcode == Some(0x10))
        .map_err(|e| fail_ev("positive fisherman sell-shop did not open SellList (0x10)", e))?;
    drain_trailing_action_failed(c1, p_fs.seq);
    let seq_fi = c1.next_seq();
    c1.bypass("fisherman info").map_err(fail_msg)?;
    let p_fi = c1
        .wait_packet(seq_fi, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| fail_ev("positive fisherman info did not emit NpcHtml (0x0f)", e))?;
    drain_trailing_action_failed(c1, p_fi.seq);
    let seq_fl = c1.next_seq();
    c1.bypass("fisherman learn").map_err(fail_msg)?;
    let p_fl = c1
        .wait_packet(seq_fl, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| fail_ev("positive fisherman learn did not emit NpcHtml (0x0f)", e))?;
    drain_trailing_action_failed(c1, p_fl.seq);

    let (_, _) = talk_to_npc_at(c1, GALLADUCCI_ID, GALLADUCCI_SPOT, timeout)
        .map_err(|e| fail_ev("positive multisell NPC talk failed", e))?;
    let seq_ms = c1.next_seq();
    c1.bypass(&format!("multisell {GALLADUCCI_ID}")).map_err(fail_msg)?;
    let p_msl = c1
        .wait_packet(seq_ms, timeout, |p| p.opcode == Some(0xd0))
        .map_err(|e| fail_ev("positive multisell did not emit 0xd0", e))?;
    drain_trailing_action_failed(c1, p_msl.seq);

    // Legitimately gain positive karma by PKing unflagged victim outside peace zone.
    admin_set_level(c1, 60, timeout).map_err(fail_msg)?;
    admin_set_level(c2, 1, timeout).map_err(fail_msg)?;
    if let Ok(items) = admin_shop_buy(c1, "weapon-c", 71, 1, timeout)
        && let Some(wpn) = items.iter().find(|i| i.item_id == 71)
    {
        let _ = c1.use_item(wpn.object_id); // equip C-grade Flamberge for reliable PK kill
        c1.pump(Duration::from_millis(120));
    }
    let (karma, pk) = kill_char_for_pk(c1, killer_name, c2, victim_name, db_path, OPEN_FIELD_SPOT, timeout)
        .map_err(|e| fail_ev("PK setup failed", e))?;
    if karma <= 0 || pk <= 0 {
        return Err(fail_ev(
            "PK did not produce positive karma and pk count",
            format!("karma={karma}, pk={pk}"),
        ));
    }

    let adena_before = read_char_adena_ro(db_path, killer_name).map_err(fail_msg)?;

    // Negative controls: merchant (buy+sell), warehouse (deposit+withdraw), gatekeeper,
    // fisherman (buy+sell+learn), and multisell must ALL refuse karma > 0 with Speak (0x4a)
    // + ActionFailed (0x25) and emit zero service/teleport packets.
    let mut violations = Vec::new();
    let (_, _) = talk_to_npc_at(c1, MERCHANT_HELVETIA_ID, MERCHANT_HELVETIA_SPOT, timeout)
        .map_err(fail_msg)?;
    assert_karma_refused(c1, "merchant_7081_buy", "buy-shop npc", 0x11, &mut violations)?;
    assert_karma_refused(c1, "merchant_7081_sell", "sell-shop", 0x10, &mut violations)?;

    let (_, _) = talk_to_npc_at(c1, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout)
        .map_err(fail_msg)?;
    assert_karma_refused(c1, "warehouse_7005_deposit", "warehouse deposit", 0x41, &mut violations)?;
    assert_karma_refused(c1, "warehouse_7005_withdraw", "warehouse withdraw", 0x42, &mut violations)?;

    let (_, _) = talk_to_npc_at(c1, GATEKEEPER_CLARISSA_ID, GATEKEEPER_CLARISSA_SPOT, timeout)
        .map_err(fail_msg)?;
    assert_karma_refused(
        c1,
        "gatekeeper_7080_teleport",
        &format!("gatekeeper-teleport {dest_bypass}"),
        0x28,
        &mut violations,
    )?;
    assert_karma_refused(
        c1,
        "gatekeeper_7080_diamond_exchange",
        "diamond-exchange",
        0x0f,
        &mut violations,
    )?;

    let (_, _) = talk_to_npc_at(c1, FISHERMAN_KLAUS_ID, FISHERMAN_KLAUS_SPOT, timeout)
        .map_err(fail_msg)?;
    assert_karma_refused(c1, "fisherman_8579_buy", "buy-shop npc", 0x11, &mut violations)?;
    assert_karma_refused(c1, "fisherman_8579_sell", "sell-shop", 0x10, &mut violations)?;
    assert_karma_refused(c1, "fisherman_8579_info", "fisherman info", 0x0f, &mut violations)?;
    assert_karma_refused(c1, "fisherman_8579_learn", "fisherman learn", 0x0f, &mut violations)?;

    let (_, _) = talk_to_npc_at(c1, GALLADUCCI_ID, GALLADUCCI_SPOT, timeout)
        .map_err(fail_msg)?;
    assert_karma_refused(
        c1,
        "multisell_7097",
        &format!("multisell {GALLADUCCI_ID}"),
        0xd0,
        &mut violations,
    )?;

    // Floran Village chaotic sanctuary positive control: Grocer Pano (7078) serves karma > 0.
    let (_, _) = talk_to_npc_at(c1, PANO_ID, PANO_SPOT, timeout).map_err(fail_msg)?;
    let seq_pb = c1.next_seq();
    c1.bypass("buy-shop npc").map_err(fail_msg)?;
    match c1.wait_packet(seq_pb, timeout, |p| p.opcode == Some(0x11)) {
        Ok(p) => drain_trailing_action_failed(c1, p.seq),
        Err(_) => violations.push("floran_pano_7078_refused_buy_for_karma_player".to_string()),
    }
    let seq_ps = c1.next_seq();
    c1.bypass("sell-shop").map_err(fail_msg)?;
    match c1.wait_packet(seq_ps, timeout, |p| p.opcode == Some(0x10)) {
        Ok(p) => drain_trailing_action_failed(c1, p.seq),
        Err(_) => violations.push("floran_pano_7078_refused_sell_for_karma_player".to_string()),
    }

    let adena_after = read_char_adena_ro(db_path, killer_name).map_err(fail_msg)?;
    if adena_after != adena_before {
        violations.push(format!("adena_changed_during_karma_refusal({adena_before}->{adena_after})"));
    }

    if !violations.is_empty() {
        return Err(fail_ev(
            format!("regular service NPC(s) served or mis-refused karma={karma} pk={pk} player"),
            violations.join("; "),
        ));
    }
    Ok(format!(
        "karma={karma} pk={pk}: merchant(buy/sell), warehouse(deposit/withdraw), gatekeeper(teleport/diamond-exchange), fisherman(buy/sell/info/learn), and multisell refused with 0x4a+0x25; Floran Pano(7078) served buy/sell; karma==0 paired positive controls passed"
    ))
}

fn check_4_2_multisell_list_tax_enchant(
    config: &OracleConfig,
    ctx: &mut OracleCtx,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut harness, game_port) = spawn_parity_harness(config, "l2-oracle-c4-ms-tax-", false)
        .map_err(|e| fail_ev("multisell_list_tax_enchant spawn harness failed", e))?;
    let db_path = harness.db_path().to_path_buf();

    const MS_ACC_1: &str = "headless_ms1";
    const MS_CHAR_1: &str = "HeadlessMs1";
    const MS_ACC_2: &str = "headless_ms2";
    const MS_CHAR_2: &str = "HeadlessMs2";
    const GRAND_MASTER_BITZ_ID: i32 = 7026;
    const GRAND_MASTER_BITZ_SPOT: (i32, i32, i32) = (-83_326, 242_964, -3_718);
    const GIRAN_CHAMBERLAIN_ID: i32 = 12_152;
    const GIRAN_CHAMBERLAIN_SPOT: (i32, i32, i32) = (117_110, 144_970, -2_544);
    const GIRAN_CASTLE_ID: i64 = 3;
    const ADEN_CASTLE_ID: i64 = 5;

    let res: Result<String, (String, Option<String>)> = (|| {
        let (mut c1, _) = login_or_create_char(game_port, MS_ACC_1, MS_CHAR_1, 0, timeout)
            .map_err(|e| fail_ev("multisell login MS_CHAR_1 failed", e))?;
        let (mut c2, _) = match login_or_create_char(game_port, MS_ACC_2, MS_CHAR_2, 0, timeout) {
            Ok(pair) => pair,
            Err(e) => {
                c1.close_now();
                return Err(fail_ev("multisell login MS_CHAR_2 failed", e));
            }
        };

        let inner = check_4_2_multisell_list_tax_enchant_inner(
            &mut c1,
            &mut c2,
            &db_path,
            MS_CHAR_1,
            MS_CHAR_2,
            GRAND_MASTER_BITZ_ID,
            GRAND_MASTER_BITZ_SPOT,
            GIRAN_CHAMBERLAIN_ID,
            GIRAN_CHAMBERLAIN_SPOT,
            GIRAN_CASTLE_ID,
            ADEN_CASTLE_ID,
            timeout,
        );
        c1.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        inner
    })();

    let ms_status = harness.stop_keep_db();
    if !ms_status.clean {
        let merged = match ctx.server_log_tail.take() {
            Some(prev) => format!("{prev}\n--- multisell_list_tax_enchant harness ---\n{}", ms_status.log_full),
            None => ms_status.log_full.clone(),
        };
        ctx.server_log_tail = Some(merged);
        return Err(fail_ev(
            "multisell_list_tax_enchant harness did not shut down cleanly",
            ms_status.log_full,
        ));
    }
    res
}

#[allow(clippy::too_many_arguments)]
fn check_4_2_multisell_list_tax_enchant_inner(
    c1: &mut C4WireClient,
    c2: &mut C4WireClient,
    db_path: &Path,
    char_1: &str,
    char_2: &str,
    bitz_id: i32,
    bitz_spot: (i32, i32, i32),
    giran_chamberlain_id: i32,
    giran_chamberlain_spot: (i32, i32, i32),
    giran_castle_id: i64,
    aden_castle_id: i64,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    admin_give_adena(c1, char_1, 500_000, timeout).map_err(fail_msg)?;
    admin_give_adena(c2, char_2, 500_000, timeout).map_err(fail_msg)?;
    let mut gaps = Vec::new();

    // 1. Positive control: talk to Galladucci (7097), open his own multisell list (7097), decode 0xd0.
    let (_, _) = talk_to_npc_at(c1, GALLADUCCI_ID, GALLADUCCI_SPOT, timeout).map_err(fail_msg)?;
    let seq = c1.next_seq();
    c1.bypass(&format!("multisell {GALLADUCCI_ID}")).map_err(fail_msg)?;
    let ms_pkt = c1
        .wait_packet(seq, timeout, |p| p.opcode == Some(0xd0))
        .map_err(|e| fail_ev("positive Galladucci multisell 7097 failed to send MultiSellList (0xd0)", e))?;
    drain_trailing_action_failed(c1, ms_pkt.seq);
    let ms = decode_multi_sell_list(&ms_pkt.body)
        .map_err(|e| fail_ev("decode MultiSellList (0xd0) failed", e.to_string()))?;
    if ms.list_id != GALLADUCCI_ID || ms.entries.len() != 15 {
        gaps.push(format!(
            "galladucci_7097_unexpected_list(id={},entries={})",
            ms.list_id,
            ms.entries.len()
        ));
    }

    // Cross-NPC authorization negative controls: Galladucci (7097) MUST refuse Alexandria (7098),
    // blacksmith list (1001), and bogus list (999999) to prevent cross-town spoofing / tax arbitrage.
    for denied in [ALEXANDRIA_ID, BLACKSMITH_D_EXCHANGE_LIST_ID, 999_999] {
        let seq_deny = c1.next_seq();
        c1.bypass(&format!("multisell {denied}")).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        if c1.packets_from(seq_deny).any(|p| p.opcode == Some(0xd0))
            || !c1.packets_from(seq_deny).any(|p| p.opcode == Some(0x25))
        {
            gaps.push(format!("galladucci_7097_did_not_refuse_unauthorized_list_{denied}"));
        }
    }

    // Re-open 7097 and verify mismatched list_id (7098) and missing-ingredient choose fail cleanly.
    let seq_re7097 = c1.next_seq();
    c1.bypass(&format!("multisell {GALLADUCCI_ID}")).map_err(fail_msg)?;
    let p_re7097 = c1
        .wait_packet(seq_re7097, timeout, |p| p.opcode == Some(0xd0))
        .map_err(|e| fail_ev("Galladucci 7097 reopen failed", e))?;
    drain_trailing_action_failed(c1, p_re7097.seq);
    let adena_before = read_char_adena_ro(db_path, char_1).map_err(fail_msg)?;
    let seq_mismatch = c1.next_seq();
    c1.multisell_choose(ALEXANDRIA_ID, 100_000, 1).map_err(fail_msg)?;
    if c1.wait_packet(seq_mismatch, timeout, |p| p.opcode == Some(0x25)).is_err() {
        gaps.push("mismatched_list_id_choose_not_rejected_0x25".to_string());
    }
    let seq_short = c1.next_seq();
    c1.multisell_choose(GALLADUCCI_ID, 100_000, 1).map_err(fail_msg)?;
    if c1.wait_packet(seq_short, timeout, |p| p.opcode == Some(0x25)).is_err() {
        gaps.push("insufficient_ingredients_choose_not_rejected_0x25".to_string());
    }
    let adena_after = read_char_adena_ro(db_path, char_1).map_err(fail_msg)?;
    if adena_after != adena_before {
        gaps.push(format!(
            "multisell_choose_without_ingredients_changed_adena({adena_before}->{adena_after})"
        ));
    }

    // Positive control: Alexandria (7098) opens her own 23-entry armor list.
    let (_, _) = talk_to_npc_at(c1, ALEXANDRIA_ID, ALEXANDRIA_SPOT, timeout).map_err(fail_msg)?;
    let seq_alex = c1.next_seq();
    c1.bypass(&format!("multisell {ALEXANDRIA_ID}")).map_err(fail_msg)?;
    let alex_pkt = c1
        .wait_packet(seq_alex, timeout, |p| p.opcode == Some(0xd0))
        .map_err(|e| fail_ev("Alexandria 7098 own list failed", e))?;
    drain_trailing_action_failed(c1, alex_pkt.seq);
    let alex = decode_multi_sell_list(&alex_pkt.body)
        .map_err(|e| fail_ev("decode Alexandria 7098 failed", e.to_string()))?;
    if alex.list_id != ALEXANDRIA_ID || alex.entries.len() != 23 {
        gaps.push(format!(
            "alexandria_7098_unexpected_list(id={},entries={})",
            alex.list_id,
            alex.entries.len()
        ));
    }

    // 2. Live duty-free exchange at Galladucci (7097): buy exact crystals via admin-shop, forge Flamberge (71).
    let _ = admin_shop_buy(c1, "supply-crystals", CRYSTAL_C_ID, 573, timeout)
        .map_err(|e| fail_ev("admin-shop buy C crystals failed", e))?;
    let _ = admin_shop_buy(c1, "supply-crystals", CRYSTAL_D_ID, 2865, timeout)
        .map_err(|e| fail_ev("admin-shop buy D crystals failed", e))?;
    let (_, _) = talk_to_npc_at(c1, GALLADUCCI_ID, GALLADUCCI_SPOT, timeout).map_err(fail_msg)?;
    let seq_g2 = c1.next_seq();
    c1.bypass(&format!("multisell {GALLADUCCI_ID}")).map_err(fail_msg)?;
    let g2_pkt = c1
        .wait_packet(seq_g2, timeout, |p| p.opcode == Some(0xd0))
        .map_err(|e| fail_ev("Galladucci reopen 0xd0 failed", e))?;
    drain_trailing_action_failed(c1, g2_pkt.seq);
    let seq_buy71 = c1.next_seq();
    c1.multisell_choose(GALLADUCCI_ID, 100_000, 1).map_err(fail_msg)?;
    let inv71_pkt = c1
        .wait_packet(seq_buy71, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| fail_ev("duty_free multisell 7097 exchange did not emit ItemsList (0x1b)", e))?;
    let inv71 = decode_items_list(&inv71_pkt.body)
        .map_err(|e| fail_ev("decode ItemsList after 7097 exchange", e.to_string()))?;
    if !inv71.items.iter().any(|it| it.item_id == 71) {
        gaps.push("galladucci_7097_exchange_missing_flamberge_71".to_string());
    }
    let db_c = read_item_counts_and_enchants_ro(db_path, char_1, CRYSTAL_C_ID).map_err(fail_msg)?;
    let db_d = read_item_counts_and_enchants_ro(db_path, char_1, CRYSTAL_D_ID).map_err(fail_msg)?;
    if !db_c.is_empty() || !db_d.is_empty() {
        gaps.push(format!("galladucci_7097_did_not_consume_crystals(c={db_c:?},d={db_d:?})"));
    }
    let seq_dup = c1.next_seq();
    c1.multisell_choose(GALLADUCCI_ID, 100_000, 1).map_err(fail_msg)?;
    if c1.wait_packet(seq_dup, timeout, |p| p.opcode == Some(0x25)).is_err() {
        gaps.push("galladucci_7097_repeat_without_crystals_not_rejected".to_string());
    }

    // 3. Live keep_enchanted + list-id independence (7300 -> 1001) + ownerless-0%-tax exchange:
    // buy Saber (123) + 2x D-grade weapon enchant scrolls (955), enchant to +2 live via TCP,
    // verify Pushkin's dialog HTML exposes `multisell 1001`, exchange Saber +2 + 1000 Adena -> Hand Axe +2.
    let inv_saber = admin_shop_buy(c1, "weapon-d", 123, 1, timeout)
        .map_err(|e| fail_ev("admin-shop buy Saber (123) failed", e))?;
    let saber_obj_id = inv_saber
        .iter()
        .find(|it| it.item_id == 123 && it.enchant == 0)
        .map(|it| it.object_id)
        .ok_or_else(|| fail_msg("missing purchased Saber (123)"))?;
    for step in 1..=2 {
        let inv_scr = admin_shop_buy(c1, "enchant-weapon-normal", 955, 1, timeout)
            .map_err(|e| fail_ev(format!("admin-shop buy scroll 955 step {step}"), e))?;
        let scr_obj_id = inv_scr
            .iter()
            .find(|it| it.item_id == 955)
            .map(|it| it.object_id)
            .ok_or_else(|| fail_msg("missing purchased enchant scroll 955"))?;
        enchant_item_live(c1, scr_obj_id, saber_obj_id, timeout)
            .map_err(|e| fail_ev(format!("live enchant Saber to +{step} failed"), e))?;
    }
    let db_saber = read_item_counts_and_enchants_ro(db_path, char_1, 123).map_err(fail_msg)?;
    if db_saber.first().map(|r| r.2) != Some(2) {
        return Err(fail_ev(
            "pre-exchange Saber DB enchant != 2",
            format!("{db_saber:?}"),
        ));
    }

    let (_, pushkin_html) = talk_to_npc_at(c1, PUSHKIN_ID, PUSHKIN_SPOT, timeout).map_err(fail_msg)?;
    if !pushkin_html.contains(&format!("bypass -h multisell {BLACKSMITH_D_EXCHANGE_LIST_ID}")) {
        gaps.push(format!(
            "pushkin_7300_html_missing_multisell_{BLACKSMITH_D_EXCHANGE_LIST_ID}_link"
        ));
    }
    // Cross-NPC denial on Pushkin (7300): refuse Galladucci (7097) and another smith's station (7846).
    for denied in [GALLADUCCI_ID, 7846] {
        let seq_deny = c1.next_seq();
        c1.bypass(&format!("multisell {denied}")).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        if c1.packets_from(seq_deny).any(|p| p.opcode == Some(0xd0))
            || !c1.packets_from(seq_deny).any(|p| p.opcode == Some(0x25))
        {
            gaps.push(format!("pushkin_7300_did_not_refuse_unauthorized_list_{denied}"));
        }
    }

    let seq_1001 = c1.next_seq();
    c1.bypass(&format!("multisell {BLACKSMITH_D_EXCHANGE_LIST_ID}")).map_err(fail_msg)?;
    let pkt_1001 = c1
        .wait_packet(seq_1001, timeout, |p| p.opcode == Some(0xd0))
        .map_err(|e| fail_ev("multisell 1001 did not emit MultiSellList (0xd0)", e))?;
    drain_trailing_action_failed(c1, pkt_1001.seq);
    let ms_1001 = decode_multi_sell_list(&pkt_1001.body)
        .map_err(|e| fail_ev("decode multisell 1001 failed", e.to_string()))?;
    if ms_1001.list_id != BLACKSMITH_D_EXCHANGE_LIST_ID {
        gaps.push(format!(
            "multisell_1001_wrong_list_id({})",
            ms_1001.list_id
        ));
    }
    let entry_100_002 = ms_1001
        .entries
        .iter()
        .find(|e| e.entry_id == 100_002)
        .ok_or_else(|| fail_ev("multisell 1001 missing +2 Saber entry 100_002", format!("{:?}", ms_1001.entries.first())))?;
    if entry_100_002.product_id != 156
        || entry_100_002.product_enchant != 2
        || entry_100_002.ingredient_enchants.first().copied() != Some(2)
        || entry_100_002.ingredients.get(1).copied() != Some((57, 1_000))
    {
        gaps.push(format!("multisell_1001_entry_mismatch({entry_100_002:?})"));
    }

    // Negative: wrong enchant (+5) must be rejected without mutation.
    let adena_pre_exch = read_char_adena_ro(db_path, char_1).map_err(fail_msg)?;
    let seq_bad_ench = c1.next_seq();
    c1.multisell_choose(BLACKSMITH_D_EXCHANGE_LIST_ID, 100_005, 1).map_err(fail_msg)?;
    if c1.wait_packet(seq_bad_ench, timeout, |p| p.opcode == Some(0x25)).is_err() {
        gaps.push("multisell_1001_wrong_enchant_not_rejected".to_string());
    }

    // Positive: exchange Saber +2 + 1000 Adena -> Hand Axe +2.
    let seq_exch = c1.next_seq();
    c1.multisell_choose(BLACKSMITH_D_EXCHANGE_LIST_ID, 100_002, 1).map_err(fail_msg)?;
    let exch_inv_pkt = c1
        .wait_packet(seq_exch, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| fail_ev("keep_enchanted multisell 1001 exchange failed", e))?;
    let exch_inv = decode_items_list(&exch_inv_pkt.body)
        .map_err(|e| fail_ev("decode ItemsList after 1001 exchange", e.to_string()))?;
    if !exch_inv.items.iter().any(|it| it.item_id == 156 && it.enchant == 2) {
        gaps.push("multisell_1001_hand_axe_did_not_preserve_plus_2".to_string());
    }
    let db_axe = read_item_counts_and_enchants_ro(db_path, char_1, 156).map_err(fail_msg)?;
    let db_saber_after = read_item_counts_and_enchants_ro(db_path, char_1, 123).map_err(fail_msg)?;
    let adena_post_exch = read_char_adena_ro(db_path, char_1).map_err(fail_msg)?;
    if db_axe.first().map(|r| r.2) != Some(2) || !db_saber_after.is_empty() {
        gaps.push(format!("multisell_1001_db_mismatch(axe={db_axe:?},saber={db_saber_after:?})"));
    }
    if adena_post_exch != adena_pre_exch - 1_000 {
        gaps.push(format!(
            "multisell_1001_ownerless_fee_mismatch({adena_pre_exch}->{adena_post_exch})"
        ));
    }

    // 4. Non-vacuous negative control: buy 2x Saber (123) and enchant BOTH to +1 live via TCP
    // before verifying dual-sword smith 7300 (keep_enchanted=false) rejects both +0 and +1 entries.
    let mut enchanted_saber_ids = Vec::new();
    for idx in 1..=2 {
        let inv_s = admin_shop_buy(c1, "weapon-d", 123, 1, timeout)
            .map_err(|e| fail_ev(format!("admin-shop buy Saber {idx}/2 failed"), e))?;
        let obj_id = inv_s
            .iter()
            .find(|it| it.item_id == 123 && it.enchant == 0 && !enchanted_saber_ids.contains(&it.object_id))
            .map(|it| it.object_id)
            .ok_or_else(|| fail_msg(format!("missing Saber {idx}/2 for 7300 negative control")))?;
        let inv_scr = admin_shop_buy(c1, "enchant-weapon-normal", 955, 1, timeout)
            .map_err(|e| fail_ev(format!("admin-shop buy scroll 955 for Saber {idx}/2"), e))?;
        let scr_id = inv_scr
            .iter()
            .find(|it| it.item_id == 955)
            .map(|it| it.object_id)
            .ok_or_else(|| fail_msg("missing scroll 955 for 7300 negative control"))?;
        enchant_item_live(c1, scr_id, obj_id, timeout)
            .map_err(|e| fail_ev(format!("enchant Saber {idx}/2 to +1 failed"), e))?;
        enchanted_saber_ids.push(obj_id);
    }
    let db_sabers_pre7300 = read_item_counts_and_enchants_ro(db_path, char_1, 123).map_err(fail_msg)?;
    if db_sabers_pre7300.len() != 2 || !db_sabers_pre7300.iter().all(|r| r.2 == 1) {
        return Err(fail_ev(
            "7300 negative control precondition failed: expected 2x Saber +1",
            format!("{db_sabers_pre7300:?}"),
        ));
    }

    let (_, _) = talk_to_npc_at(c1, PUSHKIN_ID, PUSHKIN_SPOT, timeout).map_err(fail_msg)?;
    let seq_7300 = c1.next_seq();
    c1.bypass(&format!("multisell {PUSHKIN_ID}")).map_err(fail_msg)?;
    let p_7300 = c1
        .wait_packet(seq_7300, timeout, |p| p.opcode == Some(0xd0))
        .map_err(|e| fail_ev("Pushkin 7300 multisell open failed", e))?;
    drain_trailing_action_failed(c1, p_7300.seq);
    for eid in [100_000, 100_001] {
        let seq_7300_neg = c1.next_seq();
        c1.multisell_choose(PUSHKIN_ID, eid, 1).map_err(fail_msg)?;
        if c1.wait_packet(seq_7300_neg, timeout, |p| p.opcode == Some(0x25)).is_err() {
            gaps.push(format!("dual_sword_7300_did_not_reject_entry_{eid}_with_plus1_sabers"));
        }
    }
    let db_sabers_post7300 = read_item_counts_and_enchants_ro(db_path, char_1, 123).map_err(fail_msg)?;
    let db_dual_post7300 = read_item_counts_and_enchants_ro(db_path, char_1, 2516).map_err(fail_msg)?;
    if db_sabers_post7300.len() != 2 || !db_dual_post7300.is_empty() {
        gaps.push(format!(
            "dual_sword_7300_mutated_plus1_sabers(sabers={db_sabers_post7300:?},dual={db_dual_post7300:?})"
        ));
    }

    // Verify ownerless Giran (3) finance remained untouched after the 0%-tax exchange.
    let (own0, _, tr0, inc0) = read_castle_finance_ro(db_path, giran_castle_id).map_err(fail_msg)?;
    if own0.is_some() || tr0 != 0 || inc0 != 0 {
        gaps.push(format!("giran_ownerless_finance_dirty(own={own0:?},tr={tr0},inc={inc0})"));
    }

    // 5. Non-admin guard: active_admin_panel was cleared by NPC talk; admin-castle-owner MUST fail.
    let seq_guard = c1.next_seq();
    c1.bypass(&format!("admin-castle-owner {giran_castle_id} 15")).map_err(fail_msg)?;
    if c1.wait_packet(seq_guard, timeout, |p| p.opcode == Some(0x25)).is_err() {
        gaps.push("admin_castle_owner_without_panel_not_rejected_0x25".to_string());
    }

    // 6. Positive (>0%) castle tax, None->15% & 15%->10% stale-quote rejection, treasury credit,
    // duty-free immunity, and Aden tribute split live over TCP on isolated characters.
    let inv_c2_saber = admin_shop_buy(c2, "weapon-d", 123, 1, timeout)
        .map_err(|e| fail_ev("c2 admin-shop buy Saber (123) failed", e))?;
    let c2_saber_obj = inv_c2_saber
        .iter()
        .find(|it| it.item_id == 123 && it.enchant == 0)
        .map(|it| it.object_id)
        .ok_or_else(|| fail_msg("missing c2 Saber (123) for taxed multisell"))?;
    let inv_c2_scr = admin_shop_buy(c2, "enchant-weapon-normal", 955, 1, timeout)
        .map_err(|e| fail_ev("c2 admin-shop buy scroll 955 failed", e))?;
    let c2_scr_obj = inv_c2_scr
        .iter()
        .find(|it| it.item_id == 955)
        .map(|it| it.object_id)
        .ok_or_else(|| fail_msg("missing c2 scroll 955 for taxed multisell"))?;
    enchant_item_live(c2, c2_scr_obj, c2_saber_obj, timeout)
        .map_err(|e| fail_ev("c2 enchant Saber to +1 failed", e))?;

    // Open list 1001 while Giran is still ownerless (0%), then capture Giran at 15% before choose.
    let (_, _) = talk_to_npc_at(c2, PUSHKIN_ID, PUSHKIN_SPOT, timeout).map_err(fail_msg)?;
    let seq_open0 = c2.next_seq();
    c2.bypass(&format!("multisell {BLACKSMITH_D_EXCHANGE_LIST_ID}")).map_err(fail_msg)?;
    let p_open0 = c2
        .wait_packet(seq_open0, timeout, |p| p.opcode == Some(0xd0))
        .map_err(|e| fail_ev("c2 ownerless 1001 open failed", e))?;
    drain_trailing_action_failed(c2, p_open0.seq);

    admin_set_level(c1, 20, timeout).map_err(fail_msg)?;
    let (_, _) = talk_to_npc_at(c1, bitz_id, bitz_spot, timeout).map_err(fail_msg)?;
    let seq_clan_a = c1.next_seq();
    c1.bypass("clan create MsTaxClanA").map_err(fail_msg)?;
    let p_clan_a = c1
        .wait_packet(seq_clan_a, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| fail_ev("clan create MsTaxClanA missing 0x0f", e))?;
    let h_clan_a = decode_npc_html_message(&p_clan_a.body)
        .map_err(|e| fail_ev("decode MsTaxClanA html", e.to_string()))?;
    if !h_clan_a.html.contains("MsTaxClanA") || !h_clan_a.html.contains("has been created") {
        return Err(fail_ev("MsTaxClanA creation HTML unexpected", h_clan_a.html));
    }
    let clan_a_id = read_clan_id_ro(db_path, "MsTaxClanA").map_err(fail_msg)?;
    open_admin_panel(c1, timeout).map_err(fail_msg)?;
    let seq_own3 = c1.next_seq();
    c1.bypass(&format!("admin-castle-owner {giran_castle_id} 15")).map_err(fail_msg)?;
    let _ = c1
        .wait_packet(seq_own3, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| fail_ev("admin-castle-owner Giran 15% failed", e))?;
    let (own3, tax3, tr3, inc3) = read_castle_finance_ro(db_path, giran_castle_id).map_err(fail_msg)?;
    if own3 != Some(clan_a_id) || tax3 != Some(15) || tr3 != 0 || inc3 != 0 {
        return Err(fail_msg(format!(
            "Giran assignment mismatch: own={own3:?} tax={tax3:?} tr={tr3} inc={inc3}"
        )));
    }

    // Stale-quote negative control (ownerless 0% -> 15%).
    let c2_ad_pre_stale0 = read_char_adena_ro(db_path, char_2).map_err(fail_msg)?;
    let seq_stale0 = c2.next_seq();
    c2.multisell_choose(BLACKSMITH_D_EXCHANGE_LIST_ID, 100_001, 1).map_err(fail_msg)?;
    let p_stale0 = c2
        .wait_packet(seq_stale0, timeout, |p| {
            p.opcode == Some(0x4a)
                && decode_speak(&p.body).is_ok_and(|sp| sp.text.contains("shop quote has changed"))
        })
        .map_err(|e| fail_ev("multisell ownerless->15% stale quote missing 0x4a", e))?;
    wait_trailing_action_failed(c2, p_stale0.seq, timeout, "multisell ownerless->15% stale quote")?;
    let (_, _, tr_s0, inc_s0) = read_castle_finance_ro(db_path, giran_castle_id).map_err(fail_msg)?;
    if read_char_adena_ro(db_path, char_2).map_err(fail_msg)? != c2_ad_pre_stale0 || tr_s0 != 0 || inc_s0 != 0 {
        gaps.push("multisell_stale_ownerless_to_15_mutated_state".to_string());
    }

    // Reopen list 1001 under 15% Giran tax and verify wire display fee = 1150.
    let seq_open15 = c2.next_seq();
    c2.bypass(&format!("multisell {BLACKSMITH_D_EXCHANGE_LIST_ID}")).map_err(fail_msg)?;
    let p_open15 = c2
        .wait_packet(seq_open15, timeout, |p| p.opcode == Some(0xd0))
        .map_err(|e| fail_ev("c2 15%-taxed 1001 open failed", e))?;
    drain_trailing_action_failed(c2, p_open15.seq);
    let ms15 = decode_multi_sell_list(&p_open15.body)
        .map_err(|e| fail_ev("decode 15%-taxed multisell 1001 failed", e.to_string()))?;
    let e15 = ms15
        .entries
        .iter()
        .find(|e| e.entry_id == 100_001)
        .ok_or_else(|| fail_ev("15%-taxed 1001 missing entry 100_001", format!("{:?}", ms15.entries.first())))?;
    if e15.product_id != 156
        || e15.product_enchant != 1
        || e15.ingredient_enchants.first().copied() != Some(1)
        || e15.ingredients.get(1).copied() != Some((57, 1_150))
    {
        gaps.push(format!("multisell_1001_15pct_entry_mismatch({e15:?})"));
    }

    // Stale-quote negative control (15% -> 10% via Giran Chamberlain Saul 12152).
    let (_, ch_html) = talk_to_npc_at(c1, giran_chamberlain_id, giran_chamberlain_spot, timeout)
        .map_err(fail_msg)?;
    if !ch_html.contains("Tax rate: 15%") {
        return Err(fail_ev("Giran Chamberlain HTML missing Tax rate: 15%", ch_html));
    }
    let seq_tax10 = c1.next_seq();
    c1.bypass("castle-chamberlain tax 10").map_err(fail_msg)?;
    let p_tax10 = c1
        .wait_packet(seq_tax10, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| fail_ev("Giran chamberlain tax 10 failed", e))?;
    let h_tax10 = decode_npc_html_message(&p_tax10.body)
        .map_err(|e| fail_ev("decode Giran chamberlain tax 10 html", e.to_string()))?;
    if !h_tax10.html.contains("Tax rate: 10%") {
        return Err(fail_ev("Giran chamberlain did not switch to 10%", h_tax10.html));
    }
    let seq_stale15 = c2.next_seq();
    c2.multisell_choose(BLACKSMITH_D_EXCHANGE_LIST_ID, 100_001, 1).map_err(fail_msg)?;
    let p_stale15 = c2
        .wait_packet(seq_stale15, timeout, |p| {
            p.opcode == Some(0x4a)
                && decode_speak(&p.body).is_ok_and(|sp| sp.text.contains("shop quote has changed"))
        })
        .map_err(|e| fail_ev("multisell 15%->10% stale quote missing 0x4a", e))?;
    wait_trailing_action_failed(c2, p_stale15.seq, timeout, "multisell 15%->10% stale quote")?;
    let (_, _, tr_s15, inc_s15) = read_castle_finance_ro(db_path, giran_castle_id).map_err(fail_msg)?;
    let c2_sabers_stale = read_item_counts_and_enchants_ro(db_path, char_2, 123).map_err(fail_msg)?;
    if read_char_adena_ro(db_path, char_2).map_err(fail_msg)? != c2_ad_pre_stale0
        || tr_s15 != 0
        || inc_s15 != 0
        || c2_sabers_stale.first().map(|r| r.2) != Some(1)
    {
        gaps.push("multisell_stale_15_to_10_mutated_state".to_string());
    }

    // Reopen list 1001 under 10% tax, verify 1100 display, reject amount=2 & wrong enchant (+4), then exchange.
    let seq_open10 = c2.next_seq();
    c2.bypass(&format!("multisell {BLACKSMITH_D_EXCHANGE_LIST_ID}")).map_err(fail_msg)?;
    let p_open10 = c2
        .wait_packet(seq_open10, timeout, |p| p.opcode == Some(0xd0))
        .map_err(|e| fail_ev("c2 10%-taxed 1001 open failed", e))?;
    drain_trailing_action_failed(c2, p_open10.seq);
    let ms10 = decode_multi_sell_list(&p_open10.body)
        .map_err(|e| fail_ev("decode 10%-taxed multisell 1001 failed", e.to_string()))?;
    let e10 = ms10
        .entries
        .iter()
        .find(|e| e.entry_id == 100_001)
        .ok_or_else(|| fail_ev("10%-taxed 1001 missing entry 100_001", format!("{:?}", ms10.entries.first())))?;
    if e10.ingredients.get(1).copied() != Some((57, 1_100)) {
        gaps.push(format!("multisell_1001_10pct_entry_mismatch({e10:?})"));
    }
    let seq_amt2 = c2.next_seq();
    c2.multisell_choose(BLACKSMITH_D_EXCHANGE_LIST_ID, 100_001, 2).map_err(fail_msg)?;
    if c2.wait_packet(seq_amt2, timeout, |p| p.opcode == Some(0x25)).is_err() {
        gaps.push("taxed_keep_enchanted_amount_2_not_rejected".to_string());
    }
    let seq_bad_e4 = c2.next_seq();
    c2.multisell_choose(BLACKSMITH_D_EXCHANGE_LIST_ID, 100_004, 1).map_err(fail_msg)?;
    if c2.wait_packet(seq_bad_e4, timeout, |p| p.opcode == Some(0x25)).is_err() {
        gaps.push("taxed_keep_enchanted_wrong_enchant_not_rejected".to_string());
    }
    let (_, _, tr_pre10, inc_pre10) = read_castle_finance_ro(db_path, giran_castle_id).map_err(fail_msg)?;
    if tr_pre10 != 0 || inc_pre10 != 0 {
        gaps.push(format!("rejected_taxed_multisell_credited_treasury(tr={tr_pre10},inc={inc_pre10})"));
    }

    let c2_ad_pre10 = read_char_adena_ro(db_path, char_2).map_err(fail_msg)?;
    let seq_exch10 = c2.next_seq();
    c2.multisell_choose(BLACKSMITH_D_EXCHANGE_LIST_ID, 100_001, 1).map_err(fail_msg)?;
    let p_inv10 = c2
        .wait_packet(seq_exch10, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| fail_ev("10%-taxed multisell 1001 exchange failed", e))?;
    let inv10 = decode_items_list(&p_inv10.body)
        .map_err(|e| fail_ev("decode ItemsList after 10%-taxed 1001 exchange", e.to_string()))?;
    if !inv10.items.iter().any(|it| it.item_id == 156 && it.enchant == 1) {
        gaps.push("taxed_multisell_1001_hand_axe_did_not_preserve_plus_1".to_string());
    }
    let c2_ad_post10 = read_char_adena_ro(db_path, char_2).map_err(fail_msg)?;
    let c2_axe10 = read_item_counts_and_enchants_ro(db_path, char_2, 156).map_err(fail_msg)?;
    let c2_saber10 = read_item_counts_and_enchants_ro(db_path, char_2, 123).map_err(fail_msg)?;
    let (_, _, tr10, inc10) = read_castle_finance_ro(db_path, giran_castle_id).map_err(fail_msg)?;
    // Giran (castle 3) C4 residence tax schedule: sysget_rate=75%, so Aden-unowned gross credit
    // on 100 Adena tax is trunc(100 * (100 - 75) / 100) = 25.
    if c2_ad_pre10 - c2_ad_post10 != 1_100
        || c2_axe10.len() != 1
        || c2_axe10[0].2 != 1
        || !c2_saber10.is_empty()
        || tr10 != 25
        || inc10 != 25
    {
        gaps.push(format!(
            "taxed_multisell_1001_mismatch(delta={},axe={c2_axe10:?},saber={c2_saber10:?},tr={tr10},inc={inc10})",
            c2_ad_pre10 - c2_ad_post10
        ));
    }

    // 7. Duty-free immunity: under active 10% Giran tax, Galladucci 7097 still emits zero Adena fee.
    let (_, _) = talk_to_npc_at(c2, GALLADUCCI_ID, GALLADUCCI_SPOT, timeout).map_err(fail_msg)?;
    let seq_df = c2.next_seq();
    c2.bypass(&format!("multisell {GALLADUCCI_ID}")).map_err(fail_msg)?;
    let p_df = c2
        .wait_packet(seq_df, timeout, |p| p.opcode == Some(0xd0))
        .map_err(|e| fail_ev("duty-free Galladucci 7097 under 10% tax failed", e))?;
    drain_trailing_action_failed(c2, p_df.seq);
    let ms_df = decode_multi_sell_list(&p_df.body)
        .map_err(|e| fail_ev("decode duty-free 7097 under 10% tax", e.to_string()))?;
    let df_has_adena = ms_df
        .entries
        .iter()
        .any(|e| e.ingredients.iter().any(|&(iid, _)| iid == 57));
    let df_first_ok = ms_df
        .entries
        .iter()
        .find(|e| e.entry_id == 100_000)
        .is_some_and(|e| {
            e.ingredients.len() == 2
                && i32::from(e.ingredients[0].0) == CRYSTAL_C_ID
                && e.ingredients[0].1 == 573
                && i32::from(e.ingredients[1].0) == CRYSTAL_D_ID
                && e.ingredients[1].1 == 2865
        });
    if df_has_adena || !df_first_ok {
        gaps.push(format!("duty_free_7097_affected_by_tax(has_adena={df_has_adena},first_ok={df_first_ok})"));
    }

    // 8. Live Aden tribute split on taxed multisell: assign Aden (5) at 15% to MsTaxClanB,
    // exchange Saber+1 -> Hand Axe+1 at Pushkin (Giran 3, 10%): tax=100 -> gross=25
    // (sysget_rate=75%), Aden tribute=trunc(25 * 50 / 100)=12, Giran share=25-12=13.
    // Cumulative: Giran=25+13=38, Aden=12.
    let inv_c2_saber2 = admin_shop_buy(c2, "weapon-d", 123, 1, timeout)
        .map_err(|e| fail_ev("c2 admin-shop buy second Saber (123) failed", e))?;
    let c2_saber2_obj = inv_c2_saber2
        .iter()
        .find(|it| it.item_id == 123 && it.enchant == 0)
        .map(|it| it.object_id)
        .ok_or_else(|| fail_msg("missing second c2 Saber (123)"))?;
    let inv_c2_scr2 = admin_shop_buy(c2, "enchant-weapon-normal", 955, 1, timeout)
        .map_err(|e| fail_ev("c2 admin-shop buy second scroll 955 failed", e))?;
    let c2_scr2_obj = inv_c2_scr2
        .iter()
        .find(|it| it.item_id == 955)
        .map(|it| it.object_id)
        .ok_or_else(|| fail_msg("missing second c2 scroll 955"))?;
    enchant_item_live(c2, c2_scr2_obj, c2_saber2_obj, timeout)
        .map_err(|e| fail_ev("c2 enchant second Saber to +1 failed", e))?;

    admin_set_level(c2, 20, timeout).map_err(fail_msg)?;
    let (_, _) = talk_to_npc_at(c2, bitz_id, bitz_spot, timeout).map_err(fail_msg)?;
    let seq_clan_b = c2.next_seq();
    c2.bypass("clan create MsTaxClanB").map_err(fail_msg)?;
    let p_clan_b = c2
        .wait_packet(seq_clan_b, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| fail_ev("clan create MsTaxClanB missing 0x0f", e))?;
    let h_clan_b = decode_npc_html_message(&p_clan_b.body)
        .map_err(|e| fail_ev("decode MsTaxClanB html", e.to_string()))?;
    if !h_clan_b.html.contains("MsTaxClanB") || !h_clan_b.html.contains("has been created") {
        return Err(fail_ev("MsTaxClanB creation HTML unexpected", h_clan_b.html));
    }
    let _ = read_clan_id_ro(db_path, "MsTaxClanB").map_err(fail_msg)?;
    open_admin_panel(c2, timeout).map_err(fail_msg)?;
    let seq_own5 = c2.next_seq();
    c2.bypass(&format!("admin-castle-owner {aden_castle_id} 15")).map_err(fail_msg)?;
    let _ = c2
        .wait_packet(seq_own5, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| fail_ev("admin-castle-owner Aden 15% failed", e))?;

    let c2_ad_pre_trib = read_char_adena_ro(db_path, char_2).map_err(fail_msg)?;
    let (_, _) = talk_to_npc_at(c2, PUSHKIN_ID, PUSHKIN_SPOT, timeout).map_err(fail_msg)?;
    let seq_open_trib = c2.next_seq();
    c2.bypass(&format!("multisell {BLACKSMITH_D_EXCHANGE_LIST_ID}")).map_err(fail_msg)?;
    let p_open_trib = c2
        .wait_packet(seq_open_trib, timeout, |p| p.opcode == Some(0xd0))
        .map_err(|e| fail_ev("tribute 1001 open failed", e))?;
    drain_trailing_action_failed(c2, p_open_trib.seq);
    let seq_exch_trib = c2.next_seq();
    c2.multisell_choose(BLACKSMITH_D_EXCHANGE_LIST_ID, 100_001, 1).map_err(fail_msg)?;
    let _ = c2
        .wait_packet(seq_exch_trib, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| fail_ev("tribute multisell 1001 exchange failed", e))?;
    let c2_ad_post_trib = read_char_adena_ro(db_path, char_2).map_err(fail_msg)?;
    let c2_axes_trib = read_item_counts_and_enchants_ro(db_path, char_2, 156).map_err(fail_msg)?;
    let (_, _, g_tr, g_inc) = read_castle_finance_ro(db_path, giran_castle_id).map_err(fail_msg)?;
    let (_, _, a_tr, a_inc) = read_castle_finance_ro(db_path, aden_castle_id).map_err(fail_msg)?;
    if c2_ad_pre_trib - c2_ad_post_trib != 1_100
        || c2_axes_trib.len() != 2
        || !c2_axes_trib.iter().all(|r| r.2 == 1)
        || g_tr != 38
        || g_inc != 38
        || a_tr != 12
        || a_inc != 12
    {
        gaps.push(format!(
            "multisell_tribute_mismatch(delta={},axes={c2_axes_trib:?},g_tr={g_tr},g_inc={g_inc},a_tr={a_tr},a_inc={a_inc})",
            c2_ad_pre_trib - c2_ad_post_trib
        ));
    }

    if !gaps.is_empty() {
        return Err(fail_ev(
            "multisell parity or authorization failure",
            gaps.join("; "),
        ));
    }
    Ok("multisell per-NPC allowlist, list-id independence (7300->1001, dialog-linked), duty-free luxury exchange (71) immune to 10% tax, live keep_enchanted +2 (ownerless 0% fee=1000) and +1 (15% display=1150 -> stale 0%->15% & 15%->10% refused -> 10% exchange fee=1100, Giran gross treasury=+25 [sysget=75%], Aden tribute split +13 Giran/+12 Aden [tribute=50%]), and non-vacuous 2x Saber+1 dual-sword rejection verified live".to_string())
}

fn check_4_3_quest_limit_16(
    c1: &mut C4WireClient,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    admin_set_level(c1, 30, timeout).map_err(fail_msg)?;
    let mut accepted = Vec::new();
    let mut failures = Vec::new();

    // Accept first 16 distinct quests via real NPC dialogs.
    for &(qid, npc_id, spot) in &QUEST_FIXTURES[..16] {
        if let Err(e) = talk_to_npc_at(c1, npc_id, spot, timeout) {
            failures.push(format!("q{qid}_npc{npc_id}_talk:{e}"));
            continue;
        }
        let seq = c1.next_seq();
        if let Err(e) = c1.bypass(&format!("quest {qid} start")) {
            failures.push(format!("q{qid}_send:{e}"));
            continue;
        }
        c1.pump(Duration::from_millis(220));
        let in_list = c1
            .packet_log()
            .iter()
            .rev()
            .take_while(|p| p.seq >= seq)
            .find_map(|p| (p.opcode == Some(0x80)).then(|| decode_quest_list(&p.body).ok()).flatten())
            .is_some_and(|list| list.iter().any(|e| e.quest_id == qid));
        if in_list {
            accepted.push(qid);
        } else {
            failures.push(format!("q{qid}_not_in_quest_list_after_start"));
        }
    }

    if accepted.len() < 16 {
        return Err(fail_ev(
            format!("positive control accepted only {}/16 quests", accepted.len()),
            failures.join("; "),
        ));
    }

    // Negative control: 17th quest MUST be rejected when 16 quests are active.
    let (q17, npc17, spot17) = QUEST_FIXTURES[16];
    talk_to_npc_at(c1, npc17, spot17, timeout).map_err(fail_msg)?;
    c1.bypass(&format!("quest {q17} start")).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(300));
    let seq_ql17 = c1.next_seq();
    c1.quest_list().map_err(fail_msg)?;
    let ql17 = c1
        .wait_packet(seq_ql17, timeout, |p| p.opcode == Some(0x80))
        .map_err(fail_msg)?;
    let entries17 = decode_quest_list(&ql17.body).map_err(|e| fail_msg(format!("decode 0x80: {e}")))?;
    let q17_accepted = entries17.iter().any(|e| e.quest_id == q17);
    let count_after_17 = entries17.len();

    // Slot release check: abort first quest, re-check list length, then verify q17 IS NOW ACCEPTED!
    let abort_q = accepted[0];
    c1.quest_abort(abort_q).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(250));
    let seq_ql_after = c1.next_seq();
    c1.quest_list().map_err(fail_msg)?;
    let ql_after = c1
        .wait_packet(seq_ql_after, timeout, |p| p.opcode == Some(0x80))
        .map_err(fail_msg)?;
    let entries_after =
        decode_quest_list(&ql_after.body).map_err(|e| fail_msg(format!("decode 0x80 after abort: {e}")))?;

    let mut q17_accepted_after_abort = false;
    if !q17_accepted {
        talk_to_npc_at(c1, npc17, spot17, timeout).map_err(fail_msg)?;
        let seq_retry = c1.next_seq();
        c1.bypass(&format!("quest {q17} start")).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(300));
        c1.quest_list().map_err(fail_msg)?;
        let ql_retry = c1
            .wait_packet(seq_retry, timeout, |p| p.opcode == Some(0x80))
            .map_err(fail_msg)?;
        let entries_retry =
            decode_quest_list(&ql_retry.body).map_err(|e| fail_msg(format!("decode 0x80 retry: {e}")))?;
        q17_accepted_after_abort = entries_retry.iter().any(|e| e.quest_id == q17);
    }

    if q17_accepted || count_after_17 > 16 {
        return Err(fail_ev(
            format!("server allowed >16 active quests (count={count_after_17}, q{q17} accepted={q17_accepted})"),
            format!("accepted_first_16={accepted:?}, count_after_17={count_after_17}, count_after_abort={}", entries_after.len()),
        ));
    }
    if !q17_accepted_after_abort {
        return Err(fail_ev(
            format!("q{q17} failed to accept even after aborting q{abort_q} freed a slot (count_after_abort={})", entries_after.len()),
            format!("accepted_first_16={accepted:?}, q17_npc={npc17}"),
        ));
    }
    Ok(format!(
        "16 active quests accepted, 17th (q{q17}) rejected, abort q{abort_q} freed slot and q{q17} accepted (count=16)"
    ))
}

fn load_npc_templates_and_spawns(data_dir: &Path) -> Result<(BTreeSet<i32>, BTreeSet<i32>), String> {
    let mut templates = BTreeSet::new();
    let npcs_dir = data_dir.join("Npcs");
    let entries = fs::read_dir(&npcs_dir)
        .map_err(|e| format!("read {}: {e}", npcs_dir.display()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json")
            || p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'))
        {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&p) else { continue };
        let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&raw) else { continue };
        for item in arr {
            if let Some(id) = item.get("selfId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                templates.insert(id);
            }
        }
    }
    let mut spawned = BTreeSet::new();
    let spawns_dir = npcs_dir.join("Spawns");
    let spawn_entries = fs::read_dir(&spawns_dir)
        .map_err(|e| format!("read {}: {e}", spawns_dir.display()))?;
    for entry in spawn_entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json")
            || p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'))
        {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&p) else { continue };
        let Ok(Value::Array(areas)) = serde_json::from_str::<Value>(&raw) else { continue };
        for area in areas {
            if let Some(spawns) = area.get("spawns").and_then(Value::as_array) {
                for sp in spawns {
                    if let Some(id) = sp.get("selfId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                        spawned.insert(id);
                    }
                }
            }
        }
    }
    // Include Seven Signs Festival Guides (8127..=8131, 8137..=8141) synthesized from
    // `data/World/c4_seven_signs.json` locations by `data_loader.rs`.
    let ss_path = data_dir.join("World/c4_seven_signs.json");
    if ss_path.is_file() {
        let ss_raw = fs::read_to_string(&ss_path)
            .map_err(|e| format!("read {}: {e}", ss_path.display()))?;
        let ss_val: Value = serde_json::from_str(&ss_raw)
            .map_err(|e| format!("parse {}: {e}", ss_path.display()))?;
        if let Some(locs) = ss_val.get("locations").and_then(Value::as_object) {
            for (k, v) in locs {
                let Ok(id) = k.parse::<i32>() else { continue };
                if !((8127..=8131).contains(&id) || (8137..=8141).contains(&id)) {
                    continue;
                }
                let has_coord = v.as_array().is_some_and(|pts| {
                    pts.iter().any(|p| p.as_array().is_some_and(|a| a.len() >= 3))
                });
                if has_coord {
                    templates.insert(id);
                    spawned.insert(id);
                }
            }
        }
    }
    Ok((templates, spawned))
}

fn load_all_item_ids(data_dir: &Path) -> Result<BTreeSet<i32>, String> {
    let mut ids = BTreeSet::new();
    for sub in ["Items/Weapons", "Items/Armors", "Items/Others", "Items/QuestItems"] {
        let dir = data_dir.join(sub);
        if !dir.is_dir() {
            continue;
        }
        let entries = fs::read_dir(&dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json")
                || p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'))
            {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&p) else { continue };
            let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&raw) else { continue };
            for item in arr {
                if let Some(id) = item.get("selfId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                    ids.insert(id);
                }
            }
        }
    }
    Ok(ids)
}

fn read_char_class_id_ro(db_path: &Path, char_name: &str) -> Result<i32, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT classId FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| r.get::<_, i32>(0),
    )
    .map_err(|e| format!("read-only classId query '{char_name}': {e}"))
}

fn read_quest_state_ro(
    db_path: &Path,
    char_name: &str,
    quest_id: i32,
) -> Result<Option<(String, String)>, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    match conn.query_row(
        "SELECT q.state, q.variables FROM character_quests q \
         JOIN characters c ON c.id = q.characterId \
         WHERE c.name = ?1 AND q.questId = ?2",
        rusqlite::params![char_name, quest_id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    ) {
        Ok(row) => Ok(Some(row)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("read-only quest query '{char_name}' q{quest_id}: {e}")),
    }
}

fn extract_quest_bypass_event(html: &str, quest_id: i32, preferred: &[&str]) -> Option<String> {
    let prefix = format!("bypass -h quest {quest_id} ");
    let mut found = Vec::new();
    let mut rest = html;
    while let Some(idx) = rest.find(&prefix) {
        let after = &rest[idx + prefix.len()..];
        let end = after.find('"')?;
        let ev = after[..end].trim();
        if !ev.is_empty() {
            found.push(ev.to_string());
        }
        rest = &after[end..];
    }
    for pref in preferred {
        if let Some(hit) = found.iter().find(|e| e.as_str() == *pref) {
            return Some(hit.clone());
        }
    }
    found.into_iter().next()
}

fn open_quest_dialog_at(
    c: &mut C4WireClient,
    npc_id: i32,
    spot: (i32, i32, i32),
    quest_id: i32,
    timeout: Duration,
) -> Result<String, String> {
    let (_, mut html) = talk_to_npc_at(c, npc_id, spot, timeout)?;
    let quest_menu_cmd = format!("bypass -h html {npc_id}-quest");
    if html.contains(&quest_menu_cmd) {
        let seq = c.next_seq();
        c.bypass(&format!("html {npc_id}-quest"))?;
        let pkt = c
            .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| format!("npc {npc_id} quest menu wait NpcHtmlMessage: {e}"))?;
        html = decode_npc_html_message(&pkt.body)
            .map_err(|e| format!("decode npc {npc_id} quest menu NpcHtmlMessage: {e}"))?
            .html;
    }
    let show_cmd = format!("bypass -h quest {quest_id} show_quest");
    if html.contains(&show_cmd) {
        let seq = c.next_seq();
        c.bypass(&format!("quest {quest_id} show_quest"))?;
        let pkt = c
            .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| format!("q{quest_id} show_quest wait NpcHtmlMessage: {e}"))?;
        let qhtml = decode_npc_html_message(&pkt.body)
            .map_err(|e| format!("decode q{quest_id} NpcHtmlMessage: {e}"))?;
        return Ok(qhtml.html);
    }
    Ok(html)
}

fn request_quest_list(c: &mut C4WireClient, timeout: Duration) -> Result<Vec<i32>, String> {
    let seq = c.next_seq();
    c.quest_list()?;
    let pkt = c
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x80))
        .map_err(|e| format!("wait QuestList (0x80): {e}"))?;
    let entries = decode_quest_list(&pkt.body).map_err(|e| format!("decode 0x80: {e}"))?;
    Ok(entries.into_iter().map(|e| e.quest_id).collect())
}

fn kill_live_mob_at_spots(
    c: &mut C4WireClient,
    actor_id: i32,
    spots: &[(i32, (i32, i32, i32))],
    excluded: &mut HashSet<i32>,
    max_kill_secs: u64,
    timeout: Duration,
) -> Result<(i32, i32), String> {
    let mut last_err = String::new();
    for &(template_id, spot) in spots {
        let hp_before = latest_hp_mp_for(c, actor_id, 0).0;
        admin_teleport_and_appear(c, spot.0, spot.1, spot.2, timeout)?;
        c.pump(Duration::from_millis(250));
        let mob = match wait_for_mob(c, template_id, true, excluded, 3500.0, Duration::from_secs(3)) {
            Ok(m) => m,
            Err(e) => {
                last_err = format!("mob {template_id} at {spot:?}: {e}");
                continue;
            }
        };
        let (ax, ay, _) = c.actor_loc();
        if dist_2d(ax, ay, mob.x, mob.y) > 120.0 {
            admin_teleport_and_appear(c, mob.x + 25, mob.y, mob.z, timeout)?;
            c.pump(Duration::from_millis(120));
        }
        let seq_kill = c.next_seq();
        select_target(c, mob.object_id, mob.x, mob.y, mob.z, timeout)?;
        let deadline = Instant::now() + Duration::from_secs(max_kill_secs);
        let mut last_send = Instant::now() - Duration::from_secs(2);
        let mut attacks_sent = 0u32;
        while Instant::now() < deadline {
            if last_send.elapsed() >= Duration::from_millis(900) {
                c.attack(mob.object_id, mob.x, mob.y, mob.z, false)?;
                attacks_sent += 1;
                last_send = Instant::now();
            }
            let _ = c.poll_packet(Duration::from_millis(160));
            let mut mob_died = false;
            let mut self_died = false;
            for p in c.packets_from(seq_kill) {
                if p.opcode == Some(0x06) && p.body.len() >= 5 {
                    let dead_oid = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                    if dead_oid == mob.object_id {
                        mob_died = true;
                        break;
                    }
                    if dead_oid == actor_id {
                        self_died = true;
                    }
                }
            }
            if mob_died {
                excluded.insert(mob.object_id);
                c.pump(Duration::from_millis(180));
                return Ok((template_id, mob.object_id));
            }
            if self_died {
                let hp_after = latest_hp_mp_for(c, actor_id, 0).0;
                let atk_by_actor = c.packets_from(seq_kill).filter(|p| p.opcode == Some(0x05) && p.body.len() >= 5 && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == actor_id).count();
                let msu = c.packets_from(seq_kill).filter(|p| p.opcode == Some(0x48)).count();
                return Err(format!(
                    "actor {actor_id} died killing mob {template_id} oid={} mob=({},{},{}) actor={:?} hp={hp_before:?}->{hp_after:?} attacks_sent={attacks_sent} atk_by_actor={atk_by_actor} msu={msu}",
                    mob.object_id, mob.x, mob.y, mob.z, c.actor_loc()
                ));
            }
        }
        let atk_pkts = c.packets_from(seq_kill).filter(|p| p.opcode == Some(0x05)).count();
        let sys_msgs = c.packets_from(seq_kill).filter(|p| p.opcode == Some(0x64)).count();
        let af_pkts = c.packets_from(seq_kill).filter(|p| p.opcode == Some(0x25)).count();
        let die_ids: Vec<i32> = c
            .packets_from(seq_kill)
            .filter(|p| p.opcode == Some(0x06) && p.body.len() >= 5)
            .map(|p| i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]))
            .collect();
        let hp_after = latest_hp_mp_for(c, actor_id, 0).0;
        let actor_loc = c.actor_loc();
        return Err(format!(
            "timed out killing mob {template_id} oid={} mob=({},{},{}) actor={actor_loc:?} hp={hp_before:?}->{hp_after:?} attacks_sent={attacks_sent} atk_pkts={atk_pkts} af_pkts={af_pkts} sys_msgs={sys_msgs} die_ids={die_ids:?}",
            mob.object_id, mob.x, mob.y, mob.z
        ));
    }
    Err(format!("no alive target mob found across spots: {last_err}"))
}

fn accept_and_abort_live_quest(
    c: &mut C4WireClient,
    npc_id: i32,
    spot: (i32, i32, i32),
    quest_id: i32,
    preferred_events: &[&str],
    timeout: Duration,
) -> Result<(), String> {
    let html = open_quest_dialog_at(c, npc_id, spot, quest_id, timeout)?;
    let ev = extract_quest_bypass_event(&html, quest_id, preferred_events)
        .ok_or_else(|| format!("q{quest_id}_npc_{npc_id}_missing_start_link:{html}"))?;
    c.bypass(&format!("quest {quest_id} {ev}"))?;
    c.pump(Duration::from_millis(220));
    let ids = request_quest_list(c, timeout)?;
    if !ids.contains(&quest_id) {
        return Err(format!("q{quest_id}_not_in_questlist_after_accept:{ids:?}"));
    }
    c.quest_abort(quest_id)?;
    c.pump(Duration::from_millis(180));
    let after = request_quest_list(c, timeout)?;
    if after.contains(&quest_id) {
        return Err(format!("q{quest_id}_abort_did_not_clear_questlist:{after:?}"));
    }
    Ok(())
}

fn check_4_4_quest_registry_completeness(
    game_port: u16,
    c1: &mut C4WireClient,
    db_path: &Path,
    data_dir: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // 1. Live negative controls: nonexistent quest 99999 and wrong-NPC/under-level Q11 must be rejected.
    c1.bypass("quest 99999 start").map_err(fail_msg)?;
    c1.bypass("quest 11 start").map_err(fail_msg)?;
    c1.pump(Duration::from_millis(250));
    let bad_ids = request_quest_list(c1, timeout).map_err(fail_msg)?;
    if bad_ids.contains(&99999) || bad_ids.contains(&11) {
        return Err(fail_ev(
            "negative control failed: nonexistent/ineligible quest appeared in QuestList",
            format!("entries={bad_ids:?}"),
        ));
    }

    // 2. Live TCP positive controls across ALL 9 quest families AND ALL 10 new 600-series quests
    // on an isolated character so deleting any family handler from l2-server::QuestRegistry fails.
    const REG_ACC: &str = "headless_qr1";
    const REG_CHAR: &str = "HeadlessRegOne";
    const TEMPLE_PRIEST_DION: (i32, (i32, i32, i32)) = (7070, (15_795, 142_347, -2_680));
    let mut gaps = Vec::new();
    match login_or_create_char(game_port, REG_ACC, REG_CHAR, 0, timeout) {
        Ok((mut qr, _)) => {
            let pos_res = (|| -> Result<(), String> {
                // Lv 15: Family 1 (beginner Q257), Family 2 (low_level Q259), Family 3 (scripted Q151).
                admin_set_level(&mut qr, 15, timeout)?;
                accept_and_abort_live_quest(&mut qr, 7039, (-82_236, 241_573, -3_728), 257, &["start"], timeout)?;
                accept_and_abort_live_quest(&mut qr, 7497, (-114_685, 222_291, -2_925), 259, &["start"], timeout)?;
                accept_and_abort_live_quest(&mut qr, 7050, (-84_057, 242_832, -3_729), 151, &["start"], timeout)?;

                // Lv 75: Family 4 (all 10 new 600-series mid_quest handlers), Family 6 (forest_watch Q1002),
                // Family 7 (recipe_contract Q1007), Family 9 (clan Q501 & Q503 dialog + neg accept).
                admin_set_level(&mut qr, 75, timeout)?;
                for &(qid, npc_id, spot) in &[
                    (601, 8683, (183_553, -53_453, -1_904)),
                    (602, 8683, (183_553, -53_453, -1_904)),
                    (617, 8539, (180_352, -111_888, -5_824)),
                    (618, 8540, (183_664, -114_944, -3_336)),
                    (623, 8521, (149_540, -112_690, -2_064)),
                    (624, 8521, (149_540, -112_690, -2_064)),
                    (626, 8517, (72_704, -72_480, -4_480)),
                    (627, 8518, (68_064, -71_712, -3_736)),
                    (632, 8522, (51_899, -54_771, -3_160)),
                    (633, 8388, (59_626, -41_684, -3_000)),
                    (1002, 8340, (42_596, -47_988, -792)),
                    (1007, 7862, (143_776, 23_936, -2_118)),
                ] {
                    accept_and_abort_live_quest(&mut qr, npc_id, spot, qid, &["start"], timeout)?;
                }

                // Family 9 (clan): Q501 (Rodemai 7756) & Q503 (Athebaldt 7760) hide unstarted
                // clan quests from ineligible (clanless) players in the NPC quest menu and also
                // reject direct `quest <id> accept` bypasses.
                for &(qid, npc_id, spot, needle) in &[
                    (501, 7756, (84_521, 146_372, -3_404), "Proof of Clan Alliance"),
                    (503, 7760, (80_036, 56_568, -1_557), "Pursuit of Clan Ambition"),
                ] {
                    let html = open_quest_dialog_at(&mut qr, npc_id, spot, qid, timeout)?;
                    if html.contains(&format!("quest {qid} accept"))
                        || html.contains(needle)
                        || !html.contains("minimum quest requirements")
                    {
                        return Err(format!("clan_q{qid}_dialog_missing_expected_gate:{html}"));
                    }
                    qr.bypass(&format!("quest {qid} accept"))?;
                    qr.pump(Duration::from_millis(200));
                    if request_quest_list(&mut qr, timeout)?.contains(&qid) {
                        return Err(format!("clan_q{qid}_accepted_without_qualifying_clan"));
                    }
                }

                // Family 5 (second_prof): transfer to Warrior (class 1) at Temple Priest 7070, accept Q211 at Kash (7644).
                let _ = talk_to_npc_at(&mut qr, TEMPLE_PRIEST_DION.0, TEMPLE_PRIEST_DION.1, timeout)?;
                qr.bypass("change-class 1")?;
                qr.pump(Duration::from_millis(250));
                if read_char_class_id_ro(db_path, REG_CHAR)? != 1 {
                    return Err("failed_to_transfer_to_warrior_class_1_for_q211".to_string());
                }
                accept_and_abort_live_quest(&mut qr, 7644, (19_831, 144_514, -3_098), 211, &["start"], timeout)?;

                // Family 8 (third_profession Q1001): Lv 76 + Gladiator (class 2), accept via Temple Priest 7070,
                // verify DB state=started (client_journal=false), and abort cleanly.
                let _ = talk_to_npc_at(&mut qr, TEMPLE_PRIEST_DION.0, TEMPLE_PRIEST_DION.1, timeout)?;
                qr.bypass("change-class 2")?;
                qr.pump(Duration::from_millis(250));
                if read_char_class_id_ro(db_path, REG_CHAR)? != 2 {
                    return Err("failed_to_transfer_to_gladiator_class_2_for_q1001".to_string());
                }
                admin_set_level(&mut qr, 76, timeout)?;
                let _ = talk_to_npc_at(&mut qr, TEMPLE_PRIEST_DION.0, TEMPLE_PRIEST_DION.1, timeout)?;
                let seq_offer = qr.next_seq();
                qr.bypass("quest 1001 offer")?;
                let offer_pkt = qr
                    .wait_packet(seq_offer, timeout, |p| p.opcode == Some(0x0f))
                    .map_err(|e| format!("q1001 offer wait html: {e}"))?;
                let offer_html = decode_npc_html_message(&offer_pkt.body)
                    .map_err(|e| format!("decode q1001 offer html: {e}"))?
                    .html;
                let ev1001 = extract_quest_bypass_event(&offer_html, 1001, &["start"])
                    .ok_or_else(|| format!("q1001_offer_missing_start_link:{offer_html}"))?;
                qr.bypass(&format!("quest 1001 {ev1001}"))?;
                qr.pump(Duration::from_millis(250));
                let q1001_db = read_quest_state_ro(db_path, REG_CHAR, 1001)?;
                if !matches!(q1001_db.as_ref().map(|r| r.0.as_str()), Some("started")) {
                    return Err(format!("q1001_db_not_started_after_accept:{q1001_db:?}"));
                }
                qr.quest_abort(1001)?;
                qr.pump(Duration::from_millis(200));
                let q1001_after = read_quest_state_ro(db_path, REG_CHAR, 1001)?;
                if matches!(q1001_after.as_ref().map(|r| r.0.as_str()), Some("started")) {
                    return Err(format!("q1001_still_started_after_abort:{q1001_after:?}"));
                }
                Ok(())
            })();
            qr.logout_graceful(Duration::from_secs(2));
            if let Err(err) = pos_res {
                gaps.push(err);
            }
        }
        Err(e) => gaps.push(format!("quest_families_live_control_login_err:{e}")),
    }

    // 3. Structural playability & referential-integrity audit across all 9 quest families.
    let (templates, spawned) = load_npc_templates_and_spawns(data_dir).map_err(fail_msg)?;
    let item_ids = load_all_item_ids(data_dir).map_err(fail_msg)?;
    let registered_beg = l2_quest_core::beginner_defs::definitions();
    let registered_low = l2_quest_core::low_level_defs::definitions();
    let mut active_ids = BTreeSet::new();
    let mut disabled_leaks = Vec::new();
    let mut invalid_defs = Vec::new();

    for def in registered_beg.iter().chain(registered_low.iter()) {
        if let Err(err) = l2_quest_core::declarative::validate(def) {
            invalid_defs.push(format!("Q{}:validate:{err}", def.id));
        }
        if def.name.trim().is_empty() || def.stages.is_empty() {
            invalid_defs.push(format!("Q{}:empty_name_or_stages", def.id));
        }
        if !templates.contains(&def.start_npc) || !spawned.contains(&def.start_npc) {
            invalid_defs.push(format!("Q{}:start_npc_{}_missing_or_unspawned", def.id, def.start_npc));
        }
        if l2_quest_core::registry::disabled_reason(def.id).is_none() {
            active_ids.insert(def.id);
        }
    }
    for qid in l2_quest_core::scripted::all_ids() {
        if l2_quest_core::registry::disabled_reason(qid).is_some() {
            continue;
        }
        match l2_quest_core::scripted::meta(qid) {
            Some(m) if !m.name.trim().is_empty() && !m.npcs.is_empty() => {
                if !m.npcs.iter().any(|nid| templates.contains(nid)) {
                    invalid_defs.push(format!("scripted_Q{qid}:no_npc_in_templates"));
                }
                active_ids.insert(qid);
            }
            _ => invalid_defs.push(format!("scripted_Q{qid}:missing_meta_or_npcs")),
        }
    }
    for qid in l2_quest_core::mid_quest::all_ids() {
        if l2_quest_core::registry::disabled_reason(qid).is_some() {
            continue;
        }
        match l2_quest_core::mid_quest::meta(qid) {
            Some(m) if !m.name.trim().is_empty() && !m.npcs.is_empty() => {
                if (600..=699).contains(&qid) {
                    for &npc_id in m.start_npcs {
                        if !templates.contains(&npc_id) || !spawned.contains(&npc_id) {
                            invalid_defs.push(format!("mid_Q{qid}:start_npc_{npc_id}_missing_or_unspawned"));
                        }
                    }
                    for &npc_id in m.npcs {
                        if !templates.contains(&npc_id) || !spawned.contains(&npc_id) {
                            invalid_defs.push(format!("mid_Q{qid}:secondary_npc_{npc_id}_missing_or_unspawned"));
                        }
                    }
                    for &iid in m.quest_items {
                        if !item_ids.contains(&iid) {
                            invalid_defs.push(format!("mid_Q{qid}:quest_item_{iid}_missing"));
                        }
                    }
                    if !m.kill_npcs.is_empty()
                        && !m.kill_npcs.iter().any(|nid| {
                            spawned.contains(nid)
                                || (m.quest_spawns.contains(nid) && templates.contains(nid))
                        })
                    {
                        invalid_defs.push(format!("mid_Q{qid}:no_kill_npc_spawned"));
                    }
                } else if !m.npcs.iter().any(|nid| templates.contains(nid) || (8095..=8125).contains(nid)) {
                    invalid_defs.push(format!("mid_Q{qid}:no_npc_in_templates"));
                }
                active_ids.insert(qid);
            }
            _ => invalid_defs.push(format!("mid_Q{qid}:missing_meta_or_npcs")),
        }
    }
    for qid in l2_quest_core::second_prof::all_ids() {
        if l2_quest_core::registry::disabled_reason(qid).is_some() {
            continue;
        }
        match l2_quest_core::second_prof::meta(qid) {
            Some(m) if !m.name.trim().is_empty() && !m.npcs.is_empty() => {
                if !m.npcs.iter().any(|nid| templates.contains(nid)) {
                    invalid_defs.push(format!("second_prof_Q{qid}:no_npc_in_templates"));
                }
                active_ids.insert(qid);
            }
            _ => invalid_defs.push(format!("second_prof_Q{qid}:missing_meta_or_npcs")),
        }
    }
    for ch in l2_quest_core::forest_watch::CHAPTERS {
        if l2_quest_core::registry::disabled_reason(ch.id).is_none() {
            if ch.name.trim().is_empty() || ch.stages.is_empty() {
                invalid_defs.push(format!("forest_Q{}:empty_name_or_stages", ch.id));
            } else if !templates.contains(&ch.start_npc) || !spawned.contains(&ch.start_npc) {
                invalid_defs.push(format!("forest_Q{}:start_npc_{}_missing_or_unspawned", ch.id, ch.start_npc));
            } else {
                active_ids.insert(ch.id);
            }
        }
    }
    // Validate recipe contracts against data/Recipes/c4_high_grade_recipe_quests.json instead of blind IDs.
    let recipe_path = data_dir.join("Recipes/c4_high_grade_recipe_quests.json");
    let recipe_raw = fs::read_to_string(&recipe_path).map_err(|e| fail_msg(format!("read {}: {e}", recipe_path.display())))?;
    let recipe_arr: Value = serde_json::from_str(&recipe_raw).map_err(|e| fail_msg(format!("parse {}: {e}", recipe_path.display())))?;
    let recipe_by_src: BTreeMap<i32, &Value> = recipe_arr
        .as_array()
        .ok_or_else(|| fail_msg("c4_high_grade_recipe_quests.json must be array"))?
        .iter()
        .filter_map(|v| {
            let sid = v.get("quest").and_then(Value::as_i64).and_then(|x| i32::try_from(x).ok())?;
            Some((sid, v))
        })
        .collect();
    for &(contract_id, src_id) in &[
        (1007, 358),
        (1008, 372),
        (1009, 375),
        (1010, 617),
        (1011, 619),
        (1012, 376),
        (1013, 377),
    ] {
        match recipe_by_src.get(&src_id) {
            Some(entry)
                if !entry.get("name").and_then(Value::as_str).unwrap_or("").trim().is_empty()
                    && entry.get("minLevel").and_then(Value::as_i64).unwrap_or(0) > 0
                    && entry.get("exchanges").and_then(Value::as_array).is_some_and(|a| !a.is_empty()) =>
            {
                if l2_quest_core::registry::disabled_reason(contract_id).is_none() {
                    active_ids.insert(contract_id);
                }
            }
            _ => invalid_defs.push(format!("recipe_Q{contract_id}:invalid_or_missing_src_{src_id}")),
        }
    }
    if l2_quest_core::third_profession::ROUTES.is_empty()
        || l2_quest_core::third_profession::ASSIGNMENTS.is_empty()
        || l2_quest_core::third_profession::kill_npcs().is_empty()
        || l2_quest_core::third_profession::MIN_LEVEL != 76
    {
        invalid_defs.push("third_prof_Q1001:incomplete_routes_or_assignments".to_string());
    } else {
        active_ids.insert(l2_quest_core::third_profession::QUEST_ID);
    }
    for &(clan_qid, start_npc) in &[(501, 7756), (503, 7760)] {
        if !templates.contains(&start_npc) || !spawned.contains(&start_npc) {
            invalid_defs.push(format!("clan_Q{clan_qid}:start_npc_{start_npc}_missing_or_unspawned"));
        } else {
            active_ids.insert(clan_qid);
        }
    }

    for &(dis_id, _) in l2_quest_core::registry::DISABLED_QUEST_REASONS {
        if active_ids.contains(&dis_id) {
            disabled_leaks.push(dis_id);
        }
    }
    if !disabled_leaks.is_empty() {
        gaps.push(format!("disabled_quests_registered:{disabled_leaks:?}"));
    }
    if !invalid_defs.is_empty() {
        gaps.push(format!("invalid_quest_defs:{}", invalid_defs.join(",")));
    }

    let series_600: Vec<i32> = active_ids
        .iter()
        .copied()
        .filter(|id| (600..=699).contains(id))
        .collect();
    if active_ids.len() < 100 {
        gaps.push(format!("active_quests={} < 100", active_ids.len()));
    }
    if series_600.len() < 10 {
        gaps.push(format!(
            "series_600_699_count={} < 10 (vanilla C4 has 34; active={series_600:?})",
            series_600.len()
        ));
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            format!(
                "C4 quest registry incomplete or unplayable (active={}, 600_series={})",
                active_ids.len(),
                series_600.len()
            ),
            gaps.join("; "),
        ));
    }
    Ok(format!(
        "quest registry validated {} active quests across 9 families ({} 600-699 quests), live TCP accept/abort across all 9 families + all 10 600-series quests, and Q99999/Q11 negative controls",
        active_ids.len(),
        series_600.len()
    ))
}

fn check_d6_quest_playthroughs_e2e(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    const Q_ACC: &str = "headless_q1";
    const Q_CHAR: &str = "HeadlessQuest1";
    const ALSHUPES_ID: i32 = 7222;
    const ALSHUPES_SPOT: (i32, i32, i32) = (45_859, 50_827, -3_058);
    const Q261_SPIDER_LEG: i32 = 1087;
    const Q261_SPIDER_SPOTS: &[(i32, (i32, i32, i32))] = &[
        (308, (11_150, 56_049, -3_744)),
        (308, (6_566, 59_847, -3_700)),
        (466, (3_184, 62_308, -3_824)),
        (460, (9_730, 49_233, -3_784)),
        (466, (4_753, 81_796, -3_664)),
    ];
    const BIOTIN_ID: i32 = 7031;
    const BIOTIN_SPOT: (i32, i32, i32) = (-84_516, 245_449, -3_714);
    const NERKAS_ID: i32 = 5016;
    const NERKAS_SPOT: (i32, i32, i32) = (46_828, 246_674, -6_672);
    const Q158_CLAY_TABLET: i32 = 1025;
    const SCROLL_EAD: i32 = 956;

    let (mut c, ui0) = login_or_create_char(game_port, Q_ACC, Q_CHAR, 0, timeout).map_err(fail_msg)?;
    let actor_id = ui0.actor_id;
    let res = (|| -> Result<String, (String, Option<String>)> {
        admin_give_adena(&mut c, Q_CHAR, 10_000_000, timeout).map_err(fail_msg)?;
        let inv_w = admin_shop_buy(&mut c, "weapon-none", 68, 1, timeout).map_err(fail_msg)?;
        let falchion = inv_w
            .iter()
            .find(|it| it.item_id == 68)
            .ok_or_else(|| fail_msg("missing Falchion (68) after admin-shop buy"))?;
        c.use_item(falchion.object_id).map_err(fail_msg)?;
        c.pump(Duration::from_millis(120));
        let _ = admin_shop_buy(&mut c, "supply-soulshots", 1835, 300, timeout).map_err(fail_msg)?;
        c.auto_soulshot(1835, true).map_err(fail_msg)?;
        c.pump(Duration::from_millis(120));
        let mut excluded = HashSet::new();

        // === Playthrough 1: Q261 Collector's Dream (declarative, repeatable, Adena + EXP) ===
        // Neg 1: below min_level (Lv 10 < 15) must not accept Q261.
        admin_set_level(&mut c, 10, timeout).map_err(fail_msg)?;
        let _ = open_quest_dialog_at(&mut c, ALSHUPES_ID, ALSHUPES_SPOT, 261, timeout).map_err(fail_msg)?;
        c.bypass("quest 261 start").map_err(fail_msg)?;
        c.pump(Duration::from_millis(200));
        if request_quest_list(&mut c, timeout).map_err(fail_msg)?.contains(&261) {
            return Err(fail_msg("Q261 accepted below min_level 15 (at Lv 10)"));
        }

        // Neg 2: Lv 15 at wrong NPC (Biotin 7031) must not accept Q261.
        admin_set_level(&mut c, 15, timeout).map_err(fail_msg)?;
        let _ = talk_to_npc_at(&mut c, BIOTIN_ID, BIOTIN_SPOT, timeout).map_err(fail_msg)?;
        c.bypass("quest 261 start").map_err(fail_msg)?;
        c.pump(Duration::from_millis(200));
        if request_quest_list(&mut c, timeout).map_err(fail_msg)?.contains(&261) {
            return Err(fail_msg("Q261 accepted via wrong NPC Biotin (7031)"));
        }

        // Neg 3: killing a live spider BEFORE accepting Q261 must drop 0 Giant Spider Legs (1087).
        admin_full_buff(&mut c, timeout).map_err(fail_msg)?;
        let _ = kill_live_mob_at_spots(&mut c, actor_id, Q261_SPIDER_SPOTS, &mut excluded, 35, timeout)
            .map_err(|e| fail_ev("Q261 pre-accept spider kill failed", e))?;
        let pre_legs = read_item_amount_ro(db_path, Q_CHAR, Q261_SPIDER_LEG).map_err(fail_msg)?;
        if pre_legs != 0 {
            return Err(fail_ev("Q261 dropped quest item before quest accepted", format!("legs={pre_legs}")));
        }

        // Accept Q261 via real NPC dialog bypass link.
        let q261_html = open_quest_dialog_at(&mut c, ALSHUPES_ID, ALSHUPES_SPOT, 261, timeout).map_err(fail_msg)?;
        let start_ev = extract_quest_bypass_event(&q261_html, 261, &["start"])
            .ok_or_else(|| fail_ev("Q261 dialog missing start bypass", q261_html.clone()))?;
        c.bypass(&format!("quest 261 {start_ev}")).map_err(fail_msg)?;
        c.pump(Duration::from_millis(250));
        if !request_quest_list(&mut c, timeout).map_err(fail_msg)?.contains(&261) {
            return Err(fail_msg("Q261 not in QuestList (0x80) after accept"));
        }
        let q261_db = read_quest_state_ro(db_path, Q_CHAR, 261).map_err(fail_msg)?;
        if !matches!(q261_db.as_ref().map(|r| r.0.as_str()), Some("started")) {
            return Err(fail_ev("Q261 DB state not 'started' after accept", format!("{q261_db:?}")));
        }

        // Neg 4: turning in with 0/8 Giant Spider Legs must grant no reward and keep Q261 active.
        let adena_early = read_char_adena_ro(db_path, Q_CHAR).map_err(fail_msg)?;
        let exp_early = read_char_ro(db_path, Q_CHAR).map_err(fail_msg)?.exp;
        let _ = open_quest_dialog_at(&mut c, ALSHUPES_ID, ALSHUPES_SPOT, 261, timeout).map_err(fail_msg)?;
        c.bypass("quest 261 complete").map_err(fail_msg)?;
        c.pump(Duration::from_millis(200));
        if !request_quest_list(&mut c, timeout).map_err(fail_msg)?.contains(&261) {
            return Err(fail_msg("Q261 cleared prematurely with 0/8 Spider Legs"));
        }
        if read_char_adena_ro(db_path, Q_CHAR).map_err(fail_msg)? != adena_early
            || read_char_ro(db_path, Q_CHAR).map_err(fail_msg)?.exp != exp_early
        {
            return Err(fail_msg("Q261 awarded Adena/EXP with 0/8 Spider Legs"));
        }

        // Kill live spiders until 8/8 Giant Spider Legs (1087) drop.
        let mut spider_kills = 0u32;
        while read_item_amount_ro(db_path, Q_CHAR, Q261_SPIDER_LEG).map_err(fail_msg)? < 8 {
            if spider_kills >= 12 {
                let legs = read_item_amount_ro(db_path, Q_CHAR, Q261_SPIDER_LEG).map_err(fail_msg)?;
                return Err(fail_ev("Q261 failed to collect 8 Spider Legs within 12 kills", format!("legs={legs}")));
            }
            let _ = kill_live_mob_at_spots(&mut c, actor_id, Q261_SPIDER_SPOTS, &mut excluded, 35, timeout)
                .map_err(|e| fail_ev(format!("Q261 spider kill #{} failed", spider_kills + 1), e))?;
            spider_kills += 1;
        }

        // Snapshot Adena & EXP right before talking to Alshupes (StageType::Complete auto-turns in on talk).
        let adena_before = read_char_adena_ro(db_path, Q_CHAR).map_err(fail_msg)?;
        let exp_before = read_char_ro(db_path, Q_CHAR).map_err(fail_msg)?.exp;
        let turnin_html = open_quest_dialog_at(&mut c, ALSHUPES_ID, ALSHUPES_SPOT, 261, timeout).map_err(fail_msg)?;
        c.pump(Duration::from_millis(250));

        let legs_after = read_item_amount_ro(db_path, Q_CHAR, Q261_SPIDER_LEG).map_err(fail_msg)?;
        let adena_delta = read_char_adena_ro(db_path, Q_CHAR).map_err(fail_msg)? - adena_before;
        let exp_delta = read_char_ro(db_path, Q_CHAR).map_err(fail_msg)?.exp - exp_before;
        let q261_list_after = request_quest_list(&mut c, timeout).map_err(fail_msg)?;
        if !turnin_html.contains("Your task is complete")
            || legs_after != 0
            || adena_delta != 1000
            || exp_delta != 2000
            || q261_list_after.contains(&261)
        {
            return Err(fail_ev(
                "Q261 turn-in reward or state mismatch",
                format!(
                    "legs_after={legs_after}, adena_delta={adena_delta}, exp_delta={exp_delta}, in_list={}, html={turnin_html}",
                    q261_list_after.contains(&261)
                ),
            ));
        }

        // === Playthrough 2: Q158 Seed of Evil (scripted, one-time, item reward 956 + completed lockout) ===
        // Neg 5: Lv 20 (< 21) at Biotin must neither offer start link nor accept Q158.
        admin_set_level(&mut c, 20, timeout).map_err(fail_msg)?;
        let q158_low_html = open_quest_dialog_at(&mut c, BIOTIN_ID, BIOTIN_SPOT, 158, timeout).map_err(fail_msg)?;
        if q158_low_html.contains("quest 158 start") {
            return Err(fail_ev("Q158 offered Accept below min_level 21", q158_low_html));
        }
        c.bypass("quest 158 start").map_err(fail_msg)?;
        c.pump(Duration::from_millis(200));
        if request_quest_list(&mut c, timeout).map_err(fail_msg)?.contains(&158) {
            return Err(fail_msg("Q158 accepted below min_level 21 (at Lv 20)"));
        }

        // Upgrade to Lv 45 (Q158 has no max_level cap) with C-grade weapon (73) + soulshots (1464)
        // and full Brigandine/Elven gear + buffs so surrounding hostile Elven Ruins adds cannot cause a 50/50 death race.
        admin_set_level(&mut c, 45, timeout).map_err(fail_msg)?;
        for &(cat, item_id) in &[
            ("armor-d", 352),
            ("armor-d", 2378),
            ("armor-d", 2411),
            ("armor-d", 2425),
            ("armor-d", 2449),
            ("armor-d", 2493),
            ("armor-d", 850),
            ("armor-d", 881),
            ("armor-d", 913),
            ("weapon-c", 73),
        ] {
            let inv = admin_shop_buy(&mut c, cat, item_id, 1, timeout).map_err(fail_msg)?;
            if let Some(it) = inv.iter().find(|it| it.item_id == item_id) {
                c.use_item(it.object_id).map_err(fail_msg)?;
                c.pump(Duration::from_millis(80));
            }
        }
        let _ = admin_shop_buy(&mut c, "supply-soulshots", 1464, 200, timeout).map_err(fail_msg)?;
        c.auto_soulshot(1464, true).map_err(fail_msg)?;
        admin_full_buff(&mut c, timeout).map_err(fail_msg)?;

        let q158_html = open_quest_dialog_at(&mut c, BIOTIN_ID, BIOTIN_SPOT, 158, timeout).map_err(fail_msg)?;
        let q158_start_ev = extract_quest_bypass_event(&q158_html, 158, &["start"])
            .ok_or_else(|| fail_ev("Q158 dialog missing start bypass at Lv 45", q158_html.clone()))?;
        c.bypass(&format!("quest 158 {q158_start_ev}")).map_err(fail_msg)?;
        c.pump(Duration::from_millis(250));
        if !request_quest_list(&mut c, timeout).map_err(fail_msg)?.contains(&158) {
            return Err(fail_msg("Q158 not in QuestList (0x80) after accept"));
        }

        // Neg 6: talk to Biotin with 0 Clay Tablets (1025) must grant no reward and keep Q158 active.
        let _ = open_quest_dialog_at(&mut c, BIOTIN_ID, BIOTIN_SPOT, 158, timeout).map_err(fail_msg)?;
        if read_item_amount_ro(db_path, Q_CHAR, SCROLL_EAD).map_err(fail_msg)? != 0
            || !request_quest_list(&mut c, timeout).map_err(fail_msg)?.contains(&158)
        {
            return Err(fail_msg("Q158 completed or rewarded without Clay Tablet (1025)"));
        }

        // Kill live Nerkas (5016) for guaranteed Clay Tablet (1025).
        let _ = kill_live_mob_at_spots(&mut c, actor_id, &[(NERKAS_ID, NERKAS_SPOT)], &mut excluded, 45, timeout)
            .map_err(|e| fail_ev("Q158 Nerkas kill failed", e))?;
        let tablets = read_item_amount_ro(db_path, Q_CHAR, Q158_CLAY_TABLET).map_err(fail_msg)?;
        if tablets != 1 {
            return Err(fail_ev("Q158 Nerkas did not drop Clay Tablet (1025)", format!("tablets={tablets}")));
        }

        // Turn in Q158 at Biotin -> consumes 1025, grants 956, marks completed, removes from QuestList.
        let _ = open_quest_dialog_at(&mut c, BIOTIN_ID, BIOTIN_SPOT, 158, timeout).map_err(fail_msg)?;
        c.pump(Duration::from_millis(250));
        let tablets_after = read_item_amount_ro(db_path, Q_CHAR, Q158_CLAY_TABLET).map_err(fail_msg)?;
        let ead_after = read_item_amount_ro(db_path, Q_CHAR, SCROLL_EAD).map_err(fail_msg)?;
        let q158_db_after = read_quest_state_ro(db_path, Q_CHAR, 158).map_err(fail_msg)?;
        let q158_list_after = request_quest_list(&mut c, timeout).map_err(fail_msg)?;
        if tablets_after != 0
            || ead_after != 1
            || !matches!(q158_db_after.as_ref().map(|r| r.0.as_str()), Some("completed"))
            || q158_list_after.contains(&158)
        {
            return Err(fail_ev(
                "Q158 turn-in reward or completed state mismatch",
                format!(
                    "tablets_after={tablets_after}, ead_956={ead_after}, db={q158_db_after:?}, in_list={}",
                    q158_list_after.contains(&158)
                ),
            ));
        }

        // Neg 7: completed one-time Q158 must NOT offer Accept or allow bypass restart.
        let q158_done_html = open_quest_dialog_at(&mut c, BIOTIN_ID, BIOTIN_SPOT, 158, timeout).map_err(fail_msg)?;
        if q158_done_html.contains("quest 158 start") {
            return Err(fail_ev("Q158 offered Accept after completion", q158_done_html));
        }
        c.bypass("quest 158 start").map_err(fail_msg)?;
        c.pump(Duration::from_millis(200));
        let ead_replay = read_item_amount_ro(db_path, Q_CHAR, SCROLL_EAD).map_err(fail_msg)?;
        let q158_replay_list = request_quest_list(&mut c, timeout).map_err(fail_msg)?;
        if ead_replay != 1 || q158_replay_list.contains(&158) {
            return Err(fail_ev(
                "completed Q158 allowed replay",
                format!("ead_956={ead_replay}, in_list={}", q158_replay_list.contains(&158)),
            ));
        }

        Ok(format!(
            "live E2E quest playthroughs passed: Q261 ({spider_kills} spider kills -> 8x1087 -> +1000 adena, +2000 EXP, cleared) + Q158 (Nerkas -> 1x1025 -> 1x956, completed lockout); all 7 negative guards verified"
        ))
    })();
    c.logout_graceful(Duration::from_secs(3));
    res
}

fn read_item_amount_ro(db_path: &Path, char_name: &str, self_id: i32) -> Result<i64, String> {
    let conn = crate::oracles::open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(i.amount), 0) FROM items i \
         JOIN characters c ON c.id = i.characterId \
         WHERE c.name = ?1 AND i.selfId = ?2 AND i.amount > 0",
        rusqlite::params![char_name, self_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only item amount '{char_name}' selfId={self_id}: {e}"))
}

fn check_4_12_consumable_skill_integrity(
    _game_port: u16,
    c1: &mut C4WireClient,
    c2: &mut C4WireClient,
    db_path: &Path,
    data_dir: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut issues = Vec::new();
    // 1. Independent disk-JSON catalog check (stackable + consumable) + item->skill bindings
    // cross-checked against independent JS-generated skill-restore.json vectors & C4 constants.
    let mut disk_items: std::collections::BTreeMap<i32, (bool, bool)> = std::collections::BTreeMap::new();
    if let Ok(rd) = fs::read_dir(data_dir.join("Items/Others")) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("json")
                && let Ok(raw) = fs::read_to_string(&p)
                && let Ok(Value::Array(arr)) = serde_json::from_str(&raw)
            {
                for it in arr {
                    if let Some(id) = it.get("selfId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                        let stack = it.pointer("/etc/stackable").and_then(Value::as_bool).unwrap_or(false);
                        let cons = it.pointer("/etc/consumable").and_then(Value::as_bool).unwrap_or(false);
                        disk_items.insert(id, (stack, cons));
                    }
                }
            }
        }
    }
    for (item_id, label) in [
        (65, "red_potion"),
        (725, "healing_drug"),
        (MANA_DRUG_ID, "mana_drug"),
        (727, "healing_potion_727"),
        (MANA_POTION_ID, "mana_potion"),
        (HASTE_POTION_ID, "haste_potion"),
        (1060, "lesser_healing_potion"),
        (HEALING_POTION_ID, "healing_potion"),
        (1062, "haste_potion"),
        (1374, "greater_haste_potion_1374"),
        (GREATER_HEALING_POTION_ID, "greater_healing_potion"),
        (5591, "cp_potion"),
        (5592, "greater_cp_potion"),
    ] {
        match disk_items.get(&item_id) {
            Some(&(true, true)) => {}
            Some(&(stack, cons)) => issues.push(format!("{label} ({item_id}) flags mismatch (stackable={stack}, consumable={cons})")),
            None => issues.push(format!("{label} ({item_id}) missing from data/Items/Others")),
        }
    }
    let mut disk_skills: std::collections::BTreeMap<i32, (String, i64, i64, i64)> =
        std::collections::BTreeMap::new();
    if let Ok(raw) = fs::read_to_string(data_dir.join("Skills/Active/active.json"))
        && let Ok(Value::Array(arr)) = serde_json::from_str(&raw)
    {
        for sk in arr {
            if let Some(id) = sk.get("selfId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                let name = sk.pointer("/template/name").and_then(Value::as_str).unwrap_or("").to_string();
                let hit = sk.pointer("/time/hitTime").and_then(Value::as_i64).unwrap_or(-1);
                let reuse = sk.pointer("/time/reuse").and_then(Value::as_i64).unwrap_or(-1);
                let buff = sk.pointer("/time/buff").and_then(Value::as_i64).unwrap_or(-1);
                disk_skills.insert(id, (name, hit, reuse, buff));
            }
        }
    }
    for (sid, label) in [
        (2001, "red_potion_2001"),
        (2002, "healing_drug_2002"),
        (2003, "small_gourd_seed_2003"),
        (2005, "gourd_nectar_2005"),
        (2011, "haste_potion_2011"),
        (2031, "lesser_healing_potion_2031"),
        (2032, "healing_potion_2032"),
        (2033, "beast_soul_shot_2033"),
        (2034, "greater_haste_potion_2034"),
        (2037, "greater_healing_potion_2037"),
        (2166, "cp_potion_2166"),
    ] {
        if !disk_skills.contains_key(&sid) {
            issues.push(format!("{label} ({sid}) missing from data/Skills/Active/active.json"));
        }
    }
    for (sid, exp_name, exp_hit, exp_reuse, exp_buff) in [
        (2003, "Small Gourd Seed", 1500, 10000, 0),
        (2005, "Gourd Nectar", 0, 1000, 0),
        (2031, "Lesser healing potion", 0, 0, 15000),
        (2032, "Healing potion", 0, 0, 15000),
        (2033, "Item - Beast Soul Shot", 0, 0, 0),
        (2037, "Greater healing potion", 0, 0, 15000),
    ] {
        if let Some(got) = disk_skills.get(&sid) {
            let exp = (exp_name.to_string(), exp_hit, exp_reuse, exp_buff);
            if got != &exp {
                issues.push(format!("active_json_mismatch({sid}): got {got:?}, expected {exp:?}"));
            }
        }
    }
    // Cross-check item->skill bindings against independent skill-restore.json vectors & C4 reference pairs.
    let mut vec_bindings: std::collections::BTreeMap<i32, (i32, i32, bool)> = std::collections::BTreeMap::new();
    if let Some(repo_root) = data_dir.parent()
        && let Ok(raw) = fs::read_to_string(repo_root.join("verification/c4/oracle-vectors/skill-restore.json"))
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
        && let Some(arr) = val.get("vectors").and_then(Value::as_array)
    {
        for v in arr {
            if let Some(id) = v.get("id").and_then(Value::as_str)
                && id.starts_with("item-skill-")
                && let Some(exp) = v.get("expected")
                && let (Some(iid), Some(sid), Some(lv), Some(cons)) = (
                    exp.get("selfId").and_then(Value::as_i64).and_then(|x| i32::try_from(x).ok()),
                    exp.get("skillId").and_then(Value::as_i64).and_then(|x| i32::try_from(x).ok()),
                    exp.get("level").and_then(Value::as_i64).and_then(|x| i32::try_from(x).ok()),
                    exp.get("consume").and_then(Value::as_bool),
                )
            {
                vec_bindings.insert(iid, (sid, lv, cons));
            }
        }
    }
    for iid in [729, 1060, 1061, 1539] {
        match vec_bindings.get(&iid) {
            Some(&(exp_sid, exp_lv, exp_cons)) => match l2_items_core::item_skills::resolve(iid) {
                Some(def) if def.skill_id == exp_sid && def.level == exp_lv && def.consume == exp_cons => {}
                Some(def) => issues.push(format!(
                    "item_skill_vector_mismatch({iid}): got {}:{}/consume={}, vector expects {exp_sid}:{exp_lv}/consume={exp_cons}",
                    def.skill_id, def.level, def.consume
                )),
                None => issues.push(format!("item_skill_vector_missing({iid})")),
            },
            None => issues.push(format!("skill_restore_vector_missing_item_skill_{iid}")),
        }
    }
    for unlinked_iid in [65, 725, 726, 727, 728, 1062] {
        if let Some(def) = l2_items_core::item_skills::resolve(unlinked_iid) {
            issues.push(format!(
                "item_skill_unlinked_must_be_none({unlinked_iid}): got {}:{}",
                def.skill_id, def.level
            ));
        }
    }
    for (iid, exp_sid, exp_lv) in [
        (734, 2011, 1),
        (1073, 2031, 1),
        (1374, 2034, 1),
        (5591, 2166, 1),
        (5592, 2166, 2),
    ] {
        match l2_items_core::item_skills::resolve(iid) {
            Some(def) if def.skill_id == exp_sid && def.level == exp_lv && def.consume => {}
            Some(def) => issues.push(format!(
                "item_skill_ref_mismatch({iid}): got {}:{}/consume={}, expected {exp_sid}:{exp_lv}/consume=true",
                def.skill_id, def.level, def.consume
            )),
            None => issues.push(format!("item_skill_ref_missing({iid})")),
        }
    }

    let c1_id = c1.actor_id().ok_or_else(|| fail_msg("missing c1 actor_id"))?;
    let c2_id = c2.actor_id().ok_or_else(|| fail_msg("missing c2 actor_id"))?;

    // 2. Live negative control: using non-consumable Adena (57) -> ActionFailed (0x25), zero stack loss.
    let adena_before = read_item_amount_ro(db_path, CHAR_1, 57).map_err(fail_msg)?;
    let seq_il = c1.next_seq();
    c1.send_raw(&[0x0f]).map_err(fail_msg)?; // RequestItemList
    if let Ok(il_pkt) = c1.wait_packet(seq_il, timeout, |p| p.opcode == Some(0x1b))
        && let Ok(il) = decode_items_list(&il_pkt.body)
        && let Some(adena_entry) = il.items.iter().find(|i| i.item_id == 57)
    {
        let seq_bad = c1.next_seq();
        c1.use_item(adena_entry.object_id).map_err(fail_msg)?;
        if c1.wait_packet(seq_bad, Duration::from_secs(2), |p| p.opcode == Some(0x25)).is_err() {
            issues.push("negative_use_adena_57_missing_action_failed_0x25".to_string());
        }
        let adena_after = read_item_amount_ro(db_path, CHAR_1, 57).map_err(fail_msg)?;
        if adena_after != adena_before {
            issues.push(format!("negative_use_adena_57_changed_stack({adena_before}->{adena_after})"));
        }
    } else {
        issues.push("negative_use_adena_57_could_not_locate_adena_object_id".to_string());
    }

    // 3. Live HP potion (1061 Healing Potion): buy from Helvetia (7081), legitimately damage c1 via PvP,
    // use 1061, assert MagicSkillUse(0x48, 2032), HoT HP increase in StatusUpdate(0x0e), and exact -1 stack.
    if let Err(e) = talk_to_npc_at(c1, MERCHANT_HELVETIA_ID, MERCHANT_HELVETIA_SPOT, timeout) {
        issues.push(format!("live_healing_potion_talk_7081_failed: {e}"));
    } else {
        let seq_list = c1.next_seq();
        c1.bypass("buy-shop npc").map_err(fail_msg)?;
        match c1.wait_packet(seq_list, timeout, |p| p.opcode == Some(0x11)) {
            Ok(pl_pkt) => match decode_purchase_list(&pl_pkt.body) {
                Ok(pl) if pl.entries.iter().any(|(id, _)| *id == HEALING_POTION_ID) => {
                    let seq_buy = c1.next_seq();
                    let mut buy = Vec::with_capacity(17);
                    buy.push(0x1f);
                    buy.extend_from_slice(&pl.list_id.to_le_bytes());
                    buy.extend_from_slice(&1i32.to_le_bytes());
                    buy.extend_from_slice(&HEALING_POTION_ID.to_le_bytes());
                    buy.extend_from_slice(&3i32.to_le_bytes());
                    c1.send_raw(&buy).map_err(fail_msg)?;
                    let _ = c1.wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x1b));
                }
                Ok(_) => issues.push("live_helvetia_7081_shop_missing_healing_potion_1061".to_string()),
                Err(e) => issues.push(format!("live_helvetia_7081_decode_0x11_failed: {e}")),
            },
            Err(e) => issues.push(format!("live_helvetia_7081_wait_0x11_failed: {e}")),
        }
    }

    // Legitimately damage c1 below max_hp via D-armed Human Knight c2 (Lv35, self-buffs [45, 82, 112, 110])
    // against Lv20 c1 in open field, so CP+HP drain quickly and c2 has real self-cast MP spenders.
    admin_set_level(c1, 20, timeout).map_err(fail_msg)?;
    admin_set_level(c2, 20, timeout).map_err(fail_msg)?;
    c2.bypass("change-class 4").map_err(fail_msg)?;
    c2.pump(Duration::from_millis(200));
    admin_set_level(c2, 35, timeout).map_err(fail_msg)?;
    let _ = admin_give_adena(c2, CHAR_2, 100_000, timeout);
    if let Ok(inv_w) = admin_shop_buy(c2, "weapon-d", 129, 1, timeout)
        && let Some(w) = inv_w.iter().find(|i| i.item_id == 129)
    {
        let _ = c2.use_item(w.object_id);
        c2.pump(Duration::from_millis(120));
    }
    admin_teleport_and_appear(c1, OPEN_FIELD_SPOT.0, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout).map_err(fail_msg)?;
    admin_teleport_and_appear(c2, OPEN_FIELD_SPOT.0 + 35, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout).map_err(fail_msg)?;
    select_target(c2, c1_id, OPEN_FIELD_SPOT.0, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout).map_err(fail_msg)?;
    let max_hp = latest_user_info_for(c1, c1_id, 0).map(|u| u.max_hp as u32).unwrap_or(1);
    let seq_hurt = c1.next_seq();
    let seq_hurt_c2 = c2.next_seq();
    let hurt_deadline = Instant::now() + Duration::from_secs(20);
    let mut c1_hp_damaged: Option<u32> = None;
    let _ = c2.attack(c1_id, OPEN_FIELD_SPOT.0, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, true);
    while Instant::now() < hurt_deadline {
        let _ = c1.poll_packet(Duration::from_millis(120));
        let _ = c2.poll_packet(Duration::from_millis(40));
        if let Some(hp) = c1.packets_from(seq_hurt)
            .filter(|p| p.opcode == Some(0x0e))
            .filter_map(|p| crate::wire_client::decode_status_update(&p.body).ok())
            .filter(|su| su.object_id == c1_id)
            .filter_map(|su| su.attrs.iter().find(|(a, _)| *a == 0x09).map(|(_, v)| *v))
            .last()
            && hp > 0 && hp.saturating_add(220) < max_hp
        {
            c1_hp_damaged = Some(hp);
            break;
        }
    }
    let _ = crate::oracles::parity_helpers::stop_auto_attack(c2, (OPEN_FIELD_SPOT.0 + 35, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2));
    // Immediately separate c2 before casting self-buffs so c1 is never killed.
    admin_teleport_and_appear(c2, OPEN_FIELD_SPOT.0 + 1200, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout).map_err(fail_msg)?;
    if c1_hp_damaged.is_none() {
        let seen_hp: Vec<u32> = c1.packets_from(seq_hurt)
            .filter(|p| p.opcode == Some(0x0e))
            .filter_map(|p| crate::wire_client::decode_status_update(&p.body).ok())
            .filter(|su| su.object_id == c1_id)
            .filter_map(|su| su.attrs.iter().find(|(a, _)| *a == 0x09).map(|(_, v)| *v))
            .collect();
        let c2_ops: Vec<Option<u8>> = c2.packets_from(seq_hurt_c2).map(|p| p.opcode).collect();
        issues.push(format!("live_healing_potion_setup_failed_to_damage_c1(max_hp={max_hp}, seen_hp={seen_hp:?}, c2_ops={c2_ops:?})"));
    }

    // Fetch Healing Potion object_id before anchoring the passive 3s regen baseline so
    // `use_item` fires immediately after the anchor tick `r1`.
    let seq_il_hp = c1.next_seq();
    c1.send_raw(&[0x0f]).map_err(fail_msg)?;
    let hp_pot_oid = c1
        .wait_packet(seq_il_hp, timeout, |p| p.opcode == Some(0x1b))
        .ok()
        .and_then(|il_pkt| decode_items_list(&il_pkt.body).ok())
        .and_then(|il| il.items.iter().find(|i| i.item_id == HEALING_POTION_ID).map(|i| i.object_id));
    // Drain c1's socket buffer after separation, then measure passive standing 3s HP regen baseline.
    c1.pump(Duration::from_millis(400));
    let mut passive_per_3s: u32 = 0;
    let seq_r0 = c1.next_seq();
    let r0_hp = c1
        .wait_packet(seq_r0, Duration::from_secs(5), |p| {
            p.opcode == Some(0x0e)
                && decode_status_update(&p.body)
                    .is_ok_and(|su| su.object_id == c1_id && su.attrs.iter().any(|&(a, _)| a == 0x09))
        })
        .ok()
        .and_then(|p| decode_status_update(&p.body).ok())
        .and_then(|su| su.attrs.iter().find_map(|&(a, v)| (a == 0x09).then_some(v)));
    let mut r1_hp: Option<u32> = None;
    if let Some(r0) = r0_hp {
        let seq_r1 = c1.next_seq();
        if let Ok(p1) = c1.wait_packet(seq_r1, Duration::from_secs(5), |p| {
            p.opcode == Some(0x0e)
                && decode_status_update(&p.body)
                    .is_ok_and(|su| su.object_id == c1_id && su.attrs.iter().any(|&(a, _)| a == 0x09))
        }) && let Ok(su1) = decode_status_update(&p1.body)
            && let Some(&(_, r1)) = su1.attrs.iter().find(|&&(a, _)| a == 0x09)
        {
            r1_hp = Some(r1);
            passive_per_3s = r1.saturating_sub(r0);
        }
    }
    if r0_hp.is_none() || r1_hp.is_none() {
        issues.push(format!(
            "live_healing_potion_1061_missing_passive_regen_baseline(r0={r0_hp:?}, r1={r1_hp:?})"
        ));
    }
    let hp_before_pot = r1_hp
        .or_else(|| latest_hp_mp_for(c1, c1_id, seq_hurt).0.map(|v| v as u32))
        .or(c1_hp_damaged);
    let hp_pot_before = read_item_amount_ro(db_path, CHAR_1, HEALING_POTION_ID).map_err(fail_msg)?;
    if let Some(pot_oid) = hp_pot_oid {
        let seq_use = c1.next_seq();
        c1.use_item(pot_oid).map_err(fail_msg)?;
        let t_use = Instant::now();
        let mut cursor = seq_use;
        let mut hp_timeline: Vec<(u128, u32)> = Vec::new();
        let mut prev_hp = hp_before_pot.unwrap_or(0);
        let mut hot_ticks: Vec<(u128, u32)> = Vec::new();
        // Canonical C4 Healing Potion (2032): 5 ticks of 24 HP every 3000ms (15s total = 120 HP).
        while t_use.elapsed() < Duration::from_millis(16_000) {
            let _ = c1.poll_packet(Duration::from_millis(80));
            for p in c1.packets_from(cursor) {
                cursor = p.seq.saturating_add(1);
                if p.opcode == Some(0x0e)
                    && let Ok(su) = decode_status_update(&p.body)
                    && su.object_id == c1_id
                    && let Some(&(_, cur)) = su.attrs.iter().find(|&&(a, _)| a == 0x09)
                {
                    let ms = t_use.elapsed().as_millis();
                    let delta = cur.saturating_sub(prev_hp);
                    hp_timeline.push((ms, cur));
                    if delta >= 20 {
                        hot_ticks.push((ms, delta));
                    }
                    prev_hp = cur;
                }
            }
        }
        let msu_2032 = c1
            .packets_from(seq_use)
            .filter(|p| p.opcode == Some(0x48))
            .filter_map(|p| decode_magic_skill_use(&p.body).ok())
            .any(|m| m.skill_id == 2032);
        let eff_2032 = c1
            .packets_from(seq_use)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .any(|ents| ents.iter().any(|(sid, _, _)| *sid == 2032));
        if !msu_2032 {
            issues.push("live_use_healing_potion_1061_did_not_emit_0x48_skill_2032".to_string());
        }
        if !eff_2032 {
            issues.push("live_use_healing_potion_1061_missing_0x7f_effect_2032".to_string());
        }
        let hp_pot_after = read_item_amount_ro(db_path, CHAR_1, HEALING_POTION_ID).map_err(fail_msg)?;
        if hp_pot_after != hp_pot_before - 1 {
            issues.push(format!("live_healing_potion_1061_stack_mismatch({hp_pot_before}->{hp_pot_after})"));
        }
        let wire_pot_amt = c1.packets_from(seq_use)
            .filter(|p| p.opcode == Some(0x1b))
            .filter_map(|p| decode_items_list(&p.body).ok())
            .last()
            .and_then(|inv| inv.items.iter().find(|i| i.item_id == HEALING_POTION_ID).map(|i| i64::from(i.amount)));
        if wire_pot_amt != Some(hp_pot_after) {
            issues.push(format!("live_healing_potion_1061_wire_count_mismatch(wire={wire_pot_amt:?}, db={hp_pot_after})"));
        }
        let b = hp_before_pot.unwrap_or(0);
        let hp_end = hp_timeline.last().map(|&(_, v)| v).unwrap_or(b);
        let total_gain = hp_end.saturating_sub(b) as i64;
        let expected_total = 120i64 + i64::from(passive_per_3s) * 5;
        if b.saturating_add(200) >= max_hp {
            issues.push(format!("live_healing_potion_1061_insufficient_headroom(hp0={b}, max_hp={max_hp})"));
        } else if (total_gain - expected_total).abs() > 18 {
            issues.push(format!(
                "live_healing_potion_1061_total_gain_mismatch(gain={total_gain}, expected={expected_total}, passive_3s={passive_per_3s}, ticks={hot_ticks:?})"
            ));
        }
        if hot_ticks.len() != 5 {
            issues.push(format!(
                "live_healing_potion_1061_tick_count_mismatch(got={}, want=5, ticks={hot_ticks:?})",
                hot_ticks.len()
            ));
        } else {
            let first_ms = hot_ticks[0].0;
            let last_ms = hot_ticks[4].0;
            if !(2500..=3800).contains(&first_ms) || !(14_200..=16_000).contains(&last_ms) {
                issues.push(format!(
                    "live_healing_potion_1061_tick_timing_mismatch(first={first_ms}ms, last={last_ms}ms, ticks={hot_ticks:?})"
                ));
            }
        }
        // Verify live 0ms reuse: two back-to-back 1061 uses both emit 0x48(2032), zero ActionFailed, -2 stack.
        let seq_reuse = c1.next_seq();
        c1.use_item(pot_oid).map_err(fail_msg)?;
        c1.use_item(pot_oid).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(450));
        let reuse_msu_count = c1
            .packets_from(seq_reuse)
            .filter(|p| p.opcode == Some(0x48))
            .filter_map(|p| decode_magic_skill_use(&p.body).ok())
            .filter(|m| m.skill_id == 2032)
            .count();
        let reuse_af = c1.packets_from(seq_reuse).any(|p| p.opcode == Some(0x25));
        let hp_pot_after_reuse = read_item_amount_ro(db_path, CHAR_1, HEALING_POTION_ID).map_err(fail_msg)?;
        if reuse_msu_count != 2 || reuse_af || hp_pot_after_reuse != hp_pot_after - 2 {
            issues.push(format!(
                "live_healing_potion_1061_zero_reuse_failed(msu={reuse_msu_count}, af={reuse_af}, stack={hp_pot_after}->{hp_pot_after_reuse})"
            ));
        }
    } else {
        issues.push("live_healing_potion_1061_missing_from_inventory".to_string());
    }

    // 3b. Live CP Potion (5591 -> 2166 instant +50 CP) on drained c1, plus near-cap clamp on c2.
    let latest_cp_for = |cli: &C4WireClient, oid: i32| -> Option<u32> {
        let mut cp = latest_user_info_for(cli, oid, 0).and_then(|u| u32::try_from(u.cp).ok());
        for p in cli.packets_from(0) {
            if p.opcode == Some(0x0e)
                && let Ok(su) = decode_status_update(&p.body)
                && su.object_id == oid
                && let Some(&(_, v)) = su.attrs.iter().find(|&&(a, _)| a == 0x21)
            {
                cp = Some(v);
            }
        }
        cp
    };
    open_admin_panel(c1, timeout).map_err(fail_msg)?;
    let seq_give_cp1 = c1.next_seq();
    c1.bypass(&format!("admin-give-item {CHAR_1} 5591 2")).map_err(fail_msg)?;
    let cp1_oid = c1
        .wait_packet(seq_give_cp1, timeout, |p| p.opcode == Some(0x1b))
        .ok()
        .and_then(|p| decode_items_list(&p.body).ok())
        .and_then(|il| il.items.iter().find(|i| i.item_id == 5591).map(|i| i.object_id));
    let c1_max_cp = latest_user_info_for(c1, c1_id, 0).and_then(|u| u32::try_from(u.max_cp).ok()).unwrap_or(0);
    let c1_cp_before = latest_cp_for(c1, c1_id).unwrap_or(c1_max_cp);
    if c1_cp_before.saturating_add(50) >= c1_max_cp {
        issues.push(format!("live_cp_potion_5591_c1_not_drained_50(cp={c1_cp_before}, max_cp={c1_max_cp})"));
    } else if let Some(cp_oid) = cp1_oid {
        let cp_db0 = read_item_amount_ro(db_path, CHAR_1, 5591).map_err(fail_msg)?;
        let seq_cp = c1.next_seq();
        c1.use_item(cp_oid).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(400));
        let msu_2166 = c1.packets_from(seq_cp).filter(|p| p.opcode == Some(0x48)).filter_map(|p| decode_magic_skill_use(&p.body).ok()).any(|m| m.skill_id == 2166);
        let cp_after = c1.packets_from(seq_cp)
            .filter(|p| p.opcode == Some(0x0e))
            .filter_map(|p| decode_status_update(&p.body).ok())
            .filter(|su| su.object_id == c1_id)
            .filter_map(|su| su.attrs.iter().find_map(|&(a, v)| (a == 0x21).then_some(v)))
            .max();
        let cp_db1 = read_item_amount_ro(db_path, CHAR_1, 5591).map_err(fail_msg)?;
        if !msu_2166 { issues.push("live_cp_potion_5591_missing_0x48_skill_2166".to_string()); }
        if cp_db1 != cp_db0 - 1 { issues.push(format!("live_cp_potion_5591_stack_mismatch({cp_db0}->{cp_db1})")); }
        if cp_after.is_none_or(|a| a < c1_cp_before.saturating_add(48) || a > c1_cp_before.saturating_add(58)) {
            issues.push(format!("live_cp_potion_5591_gain_mismatch({c1_cp_before}->{cp_after:?}, want +50, max_cp={c1_max_cp})"));
        }
    } else {
        issues.push("live_cp_potion_5591_c1_missing_from_inventory".to_string());
    }
    // Near-cap clamp check: give c2 5591 BEFORE chipping so no admin-panel round trip elapses
    // while passive 3s CP ticks refill c2 back to max_cp.
    let c2_max_cp = latest_user_info_for(c2, c2_id, 0).and_then(|u| u32::try_from(u.max_cp).ok()).unwrap_or(0);
    open_admin_panel(c2, timeout).map_err(fail_msg)?;
    let seq_give_cp2 = c2.next_seq();
    c2.bypass(&format!("admin-give-item {CHAR_2} 5591 2")).map_err(fail_msg)?;
    let cp2_oid = c2
        .wait_packet(seq_give_cp2, timeout, |p| p.opcode == Some(0x1b))
        .ok()
        .and_then(|p| decode_items_list(&p.body).ok())
        .and_then(|il| il.items.iter().find(|i| i.item_id == 5591).map(|i| i.object_id));
    if let Some(cp_oid) = cp2_oid {
        let mut c2_cp_before = latest_cp_for(c2, c2_id).unwrap_or(c2_max_cp);
        let mut clamp_seq: Option<u64> = None;
        let mut clamp_db0: Option<i64> = None;
        admin_teleport_and_appear(c1, OPEN_FIELD_SPOT.0 + 1235, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout).map_err(fail_msg)?;
        select_target(c1, c2_id, OPEN_FIELD_SPOT.0 + 1200, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout).map_err(fail_msg)?;
        for _attempt in 0..3 {
            let seq_chip = c2.next_seq();
            let _ = c1.attack(c2_id, OPEN_FIELD_SPOT.0 + 1200, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, true);
            let chip_deadline = Instant::now() + Duration::from_secs(6);
            let mut in_band_cp: Option<u32> = None;
            while Instant::now() < chip_deadline {
                let _ = c2.poll_packet(Duration::from_millis(60));
                if let Some(cp) = c2
                    .packets_from(seq_chip)
                    .filter(|p| p.opcode == Some(0x0e))
                    .filter_map(|p| decode_status_update(&p.body).ok())
                    .filter(|su| su.object_id == c2_id)
                    .filter_map(|su| su.attrs.iter().find_map(|&(a, v)| (a == 0x21).then_some(v)))
                    .last()
                    && cp < c2_max_cp
                {
                    c2_cp_before = cp;
                    if cp.saturating_add(50) > c2_max_cp {
                        in_band_cp = Some(cp);
                        break;
                    }
                    // Deeper than 50 below max_cp: stop attacking and wait for passive CP ticks to climb into band.
                    let _ = crate::oracles::parity_helpers::stop_auto_attack(c1, (OPEN_FIELD_SPOT.0 + 1235, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2));
                }
            }
            let _ = crate::oracles::parity_helpers::stop_auto_attack(c1, (OPEN_FIELD_SPOT.0 + 1235, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2));
            if let Some(cp) = in_band_cp {
                c2_cp_before = cp;
                clamp_db0 = Some(read_item_amount_ro(db_path, CHAR_2, 5591).map_err(fail_msg)?);
                let seq_clamp = c2.next_seq();
                c2.use_item(cp_oid).map_err(fail_msg)?;
                clamp_seq = Some(seq_clamp);
                break;
            }
        }
        admin_teleport_and_appear(c1, OPEN_FIELD_SPOT.0, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout).map_err(fail_msg)?;
        if let (Some(seq_clamp), Some(cp2_db0)) = (clamp_seq, clamp_db0) {
            c2.pump(Duration::from_millis(400));
            let cp2_after = c2.packets_from(seq_clamp)
                .filter(|p| p.opcode == Some(0x0e))
                .filter_map(|p| decode_status_update(&p.body).ok())
                .filter(|su| su.object_id == c2_id)
                .filter_map(|su| su.attrs.iter().find_map(|&(a, v)| (a == 0x21).then_some(v)))
                .max();
            let cp2_db1 = read_item_amount_ro(db_path, CHAR_2, 5591).map_err(fail_msg)?;
            if cp2_after != Some(c2_max_cp) {
                issues.push(format!("live_cp_potion_5591_clamp_mismatch({c2_cp_before}->{cp2_after:?}, max_cp={c2_max_cp})"));
            }
            if cp2_db1 != cp2_db0 - 1 {
                issues.push(format!("live_cp_potion_5591_clamp_stack_mismatch({cp2_db0}->{cp2_db1})"));
            }
        } else {
            issues.push(format!("live_cp_potion_5591_clamp_setup_out_of_band(cp={c2_cp_before}, max_cp={c2_max_cp})"));
        }
    } else {
        issues.push("live_cp_potion_5591_c2_missing_from_inventory".to_string());
    }

    // 4. Live negative controls: canonical C4 legacy potions (65, 725, 726, 727, 728, 1062) have no item_skill
    //    and must return ActionFailed (0x25) with zero stack decrement and zero 0x48 cast.
    let unlinked_ids = [65, 725, MANA_DRUG_ID, 727, MANA_POTION_ID, 1062];
    open_admin_panel(c2, timeout).map_err(fail_msg)?;
    for iid in unlinked_ids {
        let seq_g = c2.next_seq();
        c2.bypass(&format!("admin-give-item {CHAR_2} {iid} 2")).map_err(fail_msg)?;
        if c2.wait_packet(seq_g, timeout, |p| p.opcode == Some(0x1b)).is_err() {
            issues.push(format!("live_unlinked_{iid}_admin_give_failed"));
            continue;
        }
    }
    let seq_il_u = c2.next_seq();
    c2.send_raw(&[0x0f]).map_err(fail_msg)?;
    if let Ok(il_pkt) = c2.wait_packet(seq_il_u, timeout, |p| p.opcode == Some(0x1b))
        && let Ok(il) = decode_items_list(&il_pkt.body)
    {
        for iid in unlinked_ids {
            let Some(entry) = il.items.iter().find(|i| i.item_id == iid) else {
                issues.push(format!("live_unlinked_{iid}_missing_from_inventory"));
                continue;
            };
            let db0 = read_item_amount_ro(db_path, CHAR_2, iid).map_err(fail_msg)?;
            let seq_u = c2.next_seq();
            c2.use_item(entry.object_id).map_err(fail_msg)?;
            let saw_af = c2
                .wait_packet(seq_u, Duration::from_secs(2), |p| p.opcode == Some(0x25))
                .is_ok();
            let saw_msu = c2.packets_from(seq_u).any(|p| p.opcode == Some(0x48));
            let db1 = read_item_amount_ro(db_path, CHAR_2, iid).map_err(fail_msg)?;
            if !saw_af {
                issues.push(format!("live_unlinked_{iid}_missing_action_failed_0x25"));
            }
            if saw_msu {
                issues.push(format!("live_unlinked_{iid}_unexpected_0x48_cast"));
            }
            if db1 != db0 {
                issues.push(format!("live_unlinked_{iid}_consumed({db0}->{db1})"));
            }
        }
    } else {
        issues.push("live_unlinked_could_not_read_inventory".to_string());
    }

    // 5. Live Greater Haste Potion (1374 -> 2034 +33 runSpd; granted via admin-give-item since supply-potions omits 1374).
    open_admin_panel(c2, timeout).map_err(fail_msg)?;
    let seq_give_hs = c2.next_seq();
    c2.bypass(&format!("admin-give-item {CHAR_2} 1374 2")).map_err(fail_msg)?;
    let hs_oid = c2
        .wait_packet(seq_give_hs, timeout, |p| p.opcode == Some(0x1b))
        .ok()
        .and_then(|p| decode_items_list(&p.body).ok())
        .and_then(|il| il.items.iter().find(|i| i.item_id == 1374).map(|i| i.object_id));
    if let Some(hs_object_id) = hs_oid {
        let hs_db0 = read_item_amount_ro(db_path, CHAR_2, 1374).map_err(fail_msg)?;
        let ui_before = latest_user_info_for(c2, c2_id, 0);
        let eff_before = ui_before
            .as_ref()
            .map(|u| f64::from(u.run_spd) * u.move_speed_mul)
            .unwrap_or(0.0);
        let seq_hs = c2.next_seq();
        c2.use_item(hs_object_id).map_err(fail_msg)?;
        c2.pump(Duration::from_millis(400));
        let msu_2034 = c2.packets_from(seq_hs).filter(|p| p.opcode == Some(0x48)).filter_map(|p| decode_magic_skill_use(&p.body).ok()).any(|m| m.skill_id == 2034);
        let eff_2034 = c2.packets_from(seq_hs).filter(|p| p.opcode == Some(0x7f)).filter_map(|p| decode_abnormal_status_entries(&p.body).ok()).any(|ents| ents.iter().any(|(sid, _, _)| *sid == 2034));
        let eff_after = latest_user_info_for(c2, c2_id, seq_hs)
            .map(|u| f64::from(u.run_spd) * u.move_speed_mul)
            .unwrap_or(0.0);
        let spd_delta = eff_after - eff_before;
        let hs_db1 = read_item_amount_ro(db_path, CHAR_2, 1374).map_err(fail_msg)?;
        if !msu_2034 { issues.push("live_greater_haste_potion_1374_missing_0x48_skill_2034".to_string()); }
        if !eff_2034 { issues.push("live_greater_haste_potion_1374_missing_0x7f_effect_2034".to_string()); }
        if !(28.0..=38.0).contains(&spd_delta) {
            issues.push(format!("live_greater_haste_potion_1374_speed_delta_out_of_band({eff_before:.1}->{eff_after:.1}, delta={spd_delta:.1}, want +33)"));
        }
        if hs_db1 != hs_db0 - 1 { issues.push(format!("live_greater_haste_potion_1374_stack_mismatch({hs_db0}->{hs_db1})")); }
    } else {
        issues.push("live_greater_haste_potion_1374_missing_from_inventory".to_string());
    }

    if !issues.is_empty() {
        return Err(fail_ev(
            "consumable item skill discrepancies (live + catalog)",
            issues.join("; "),
        ));
    }
    Ok("consumable disk catalog + live HP (1061 5x3s@24 + 0ms reuse), CP (5591 +50 & clamp), Greater Haste (1374 +33 runSpd), unlinked negative controls (65/725/726/727/728/1062), and Adena (57) verified".to_string())
}

fn check_4_13_skill_books_and_catalog(
    game_port: u16,
    c1: &mut C4WireClient,
    db_path: &Path,
    data_dir: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    let books_path = data_dir.join("Skills/c4-skill-books.json");
    let raw = fs::read_to_string(&books_path).map_err(|e| fail_msg(format!("read books: {e}")))?;
    let val: Value = serde_json::from_str(&raw).map_err(|e| fail_msg(format!("parse books: {e}")))?;
    let book_pairs = val
        .get("skills")
        .and_then(Value::as_array)
        .ok_or_else(|| fail_msg("c4-skill-books.json missing skills array"))?;
    let book_count = book_pairs.len();
    if book_count < 200 {
        gaps.push(format!("c4-skill-books.json count too small: {book_count}"));
    }

    // Live negative control: RequestAcquireSkill (0x6c) for spellbook skill without book must not grant skill.
    let seq_acq = c1.next_seq();
    c1.acquire_skill(10, 1, 0).map_err(fail_msg)?; // Summon Storm Cubic requires book 3039
    c1.pump(Duration::from_millis(300));
    let acq_handled = c1.packets_from(seq_acq).any(|p| p.opcode == Some(0x58) || p.opcode == Some(0x64));
    let skill_10_granted = c1
        .packets_from(seq_acq)
        .filter(|p| p.opcode == Some(0x58))
        .filter_map(|p| decode_skills_list(&p.body).ok())
        .any(|sl| sl.skills.iter().any(|s| s.id == 10));
    if !acq_handled {
        gaps.push("request_acquire_skill_0x6c_unhandled_no_skilllist_or_sysmsg".to_string());
    }
    if skill_10_granted {
        gaps.push("request_acquire_skill_0x6c_granted_skill_10_without_spellbook_3039".to_string());
    }

    // Live positive + negative controls on isolated Human Mystic (class 10, Lv 7):
    // missing-book reject, private-store-sell busy guard reject, purchase book 1152 from Enverun (7892),
    // acquire Heal (1011) lv 1 via 0x6c, cast Heal (1011) live (0x48 + MP drop), duplicate lv 1 reject.
    const SB_ACC: &str = "headless_sb1";
    const SB_CHAR: &str = "HeadlessBookOne";
    const ENVERUN_ID: i32 = 7892;
    const ENVERUN_SPOT: (i32, i32, i32) = (107_082, 216_673, -3_592);
    const HEAL_SKILL_ID: i32 = 1011;
    const HEAL_BOOK_ID: i32 = 1152;
    match login_or_create_char(game_port, SB_ACC, SB_CHAR, 10, timeout) {
        Ok((mut sb, ui0)) => {
            let sb_actor_id = ui0.actor_id;
            let pos_res = (|| -> Result<(), String> {
                sb.bypass("admin-set-level 7 nolearn")?;
                sb.pump(Duration::from_millis(200));
                sb.bypass(&format!("admin-give-sp {SB_CHAR} 500"))?;
                sb.pump(Duration::from_millis(200));
                // Open nearby skill trainer Temple Priest Sylvain (7070) -> AquireSkillList (0x8a).
                let _ = talk_to_npc_at(&mut sb, 7070, (15_795, 142_347, -2_680), timeout)?;
                let seq_sl1 = sb.next_seq();
                sb.bypass("skill-learn")?;
                sb.wait_packet(seq_sl1, timeout, |p| p.opcode == Some(0x8a))
                    .map_err(|e| format!("sb wait AquireSkillList(0x8a) before neg1: {e}"))?;

                // Neg 1: eligible Mystic BEFORE buying Spellbook: Heal (1152) must reject with SP unchanged.
                let seq_nobook = sb.next_seq();
                sb.acquire_skill(HEAL_SKILL_ID, 1, 0)?;
                sb.pump(Duration::from_millis(250));
                let learned_without_book = sb
                    .packets_from(seq_nobook)
                    .filter(|p| p.opcode == Some(0x58))
                    .filter_map(|p| decode_skills_list(&p.body).ok())
                    .any(|sl| sl.skills.iter().any(|s| s.id == HEAL_SKILL_ID));
                if learned_without_book {
                    return Err(format!("acquire_skill_0x6c_granted_{HEAL_SKILL_ID}_before_buying_book_{HEAL_BOOK_ID}"));
                }
                if read_char_ro(db_path, SB_CHAR)?.sp != 500 {
                    return Err("sp_changed_on_rejected_missing_book_acquire_skill".to_string());
                }
                admin_give_adena(&mut sb, SB_CHAR, 5_000, timeout)?;
                let (_, _html) = talk_to_npc_at(&mut sb, ENVERUN_ID, ENVERUN_SPOT, timeout)?;
                let seq_list = sb.next_seq();
                sb.bypass("buy-shop npc")?;
                let list_pkt = sb
                    .wait_packet(seq_list, timeout, |p| p.opcode == Some(0x11))
                    .map_err(|e| format!("wait PurchaseList from Enverun ({ENVERUN_ID}): {e}"))?;
                let plist = decode_purchase_list(&list_pkt.body)
                    .map_err(|e| format!("decode PurchaseList: {e}"))?;
                if !plist.entries.iter().any(|&(id, _)| id == HEAL_BOOK_ID) {
                    return Err(format!("Enverun ({ENVERUN_ID}) shop missing Spellbook {HEAL_BOOK_ID}"));
                }
                let seq_buy = sb.next_seq();
                send_purchase_raw(&mut sb, plist.list_id, HEAL_BOOK_ID, 1)?;
                let inv_pkt = sb
                    .wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x1b))
                    .map_err(|e| format!("wait ItemsList after buying book {HEAL_BOOK_ID}: {e}"))?;
                let inv = decode_items_list(&inv_pkt.body)
                    .map_err(|e| format!("decode ItemsList: {e}"))?;
                let book_oid = inv
                    .items
                    .iter()
                    .find(|it| it.item_id == HEAL_BOOK_ID)
                    .ok_or_else(|| format!("book {HEAL_BOOK_ID} missing from ItemsList after buy"))?
                    .object_id;
                let book_pre = read_item_amount_ro(db_path, SB_CHAR, HEAL_BOOK_ID)?;
                let sp_pre = read_char_ro(db_path, SB_CHAR)?.sp;
                if book_pre < 1 {
                    return Err(format!("book {HEAL_BOOK_ID} not in inventory after buy"));
                }

                // Return to skill trainer Temple Priest Sylvain (7070) -> AquireSkillList (0x8a) after buying book.
                let _ = talk_to_npc_at(&mut sb, 7070, (15_795, 142_347, -2_680), timeout)?;
                let seq_sl2 = sb.next_seq();
                sb.bypass("skill-learn")?;
                sb.wait_packet(seq_sl2, timeout, |p| p.opcode == Some(0x8a))
                    .map_err(|e| format!("sb wait AquireSkillList(0x8a) before pos1: {e}"))?;

                // Neg 2 (busy guard): open Private Store Sell listing the spellbook -> 0x6c MUST reject.
                let seq_mgr = sb.next_seq();
                sb.send_raw(&[0x73])?;
                sb.wait_packet(seq_mgr, timeout, |p| p.opcode == Some(0x9a))
                    .map_err(|e| format!("wait PrivateStoreManageListSell (0x9a): {e}"))?;
                let seq_mt = sb.next_seq();
                sb.set_private_store_msg_sell("BookLock")?;
                sb.wait_packet(seq_mt, timeout, |p| p.opcode == Some(0x9c))
                    .map_err(|e| format!("wait PrivateStoreMsg (0x9c): {e}"))?;
                let seq_pl = sb.next_seq();
                sb.set_private_store_list_sell(false, &[(book_oid, 1, 1000)])?;
                sb.wait_packet(seq_pl, timeout, |p| p.opcode == Some(0x9c))
                    .map_err(|e| format!("wait PrivateStoreMsg after list (0x9c): {e}"))?;
                let seq_busy = sb.next_seq();
                sb.acquire_skill(HEAL_SKILL_ID, 1, 0)?;
                sb.pump(Duration::from_millis(250));
                let learned_while_selling = sb
                    .packets_from(seq_busy)
                    .filter(|p| p.opcode == Some(0x58))
                    .filter_map(|p| decode_skills_list(&p.body).ok())
                    .any(|sl| sl.skills.iter().any(|s| s.id == HEAL_SKILL_ID));
                sb.send_raw(&[0x76])?; // Quit Private Store Sell
                sb.pump(Duration::from_millis(200));
                if learned_while_selling
                    || read_item_amount_ro(db_path, SB_CHAR, HEAL_BOOK_ID)? != book_pre
                    || read_char_ro(db_path, SB_CHAR)?.sp != sp_pre
                {
                    return Err("acquire_skill_0x6c_mutated_state_during_private_store_sell".to_string());
                }

                // Pos 1: acquire Heal (1011) lv 1 cleanly.
                let seq_learn = sb.next_seq();
                sb.acquire_skill(HEAL_SKILL_ID, 1, 0)?;
                sb.pump(Duration::from_millis(300));
                let learned_heal = sb
                    .packets_from(seq_learn)
                    .filter(|p| p.opcode == Some(0x58))
                    .filter_map(|p| decode_skills_list(&p.body).ok())
                    .any(|sl| sl.skills.iter().any(|s| s.id == HEAL_SKILL_ID));
                if !learned_heal {
                    return Err(format!("acquire_skill_0x6c_did_not_grant_skill_{HEAL_SKILL_ID}_with_book_{HEAL_BOOK_ID}"));
                }
                let book_post = read_item_amount_ro(db_path, SB_CHAR, HEAL_BOOK_ID)?;
                let sp_post = read_char_ro(db_path, SB_CHAR)?.sp;
                if book_post != book_pre - 1 {
                    return Err(format!("book_{HEAL_BOOK_ID}_not_consumed({book_pre}->{book_post})"));
                }
                if sp_post != sp_pre - 160 {
                    return Err(format!("unexpected_sp_debit_on_heal_lv1({sp_pre}->{sp_post}, expected -160)"));
                }

                // Pos 2: actually cast the newly learned Heal (1011) live and verify MagicSkillUse (0x48) + MP deduction.
                let (ax, ay, az) = sb.actor_loc();
                select_target(&mut sb, sb_actor_id, ax, ay, az, timeout)?;
                let mp_before = latest_hp_mp_for(&sb, sb_actor_id, 0)
                    .1
                    .ok_or_else(|| "heal_1011_cast_missing_mp_before_status_update".to_string())?;
                let seq_cast = sb.next_seq();
                sb.skill_use(HEAL_SKILL_ID, false, false)?;
                let msu_pkt = sb
                    .wait_packet(seq_cast, timeout, |p| {
                        p.opcode == Some(0x48)
                            && decode_magic_skill_use(&p.body)
                                .is_ok_and(|m| m.actor_id == sb_actor_id && m.skill_id == HEAL_SKILL_ID && m.skill_level == 1)
                    })
                    .map_err(|e| format!("wait MagicSkillUse (0x48) for acquired Heal (1011) lv 1: {e}"))?;
                let _ = decode_magic_skill_use(&msu_pkt.body)
                    .map_err(|e| format!("decode Heal 0x48: {e}"))?;
                let su_pkt = sb
                    .wait_packet(msu_pkt.seq.saturating_add(1), timeout, |p| {
                        p.opcode == Some(0x0e)
                            && decode_status_update(&p.body).is_ok_and(|su| {
                                su.object_id == sb_actor_id
                                    && su.attrs.iter().any(|(a, _)| *a == ATTR_CUR_MP)
                            })
                    })
                    .map_err(|e| format!("wait StatusUpdate (0x0e) MP deduction for Heal (1011): {e}"))?;
                let mp_after = decode_status_update(&su_pkt.body)
                    .map_err(|e| format!("decode Heal StatusUpdate (0x0e): {e}"))?
                    .attrs
                    .iter()
                    .find(|(a, _)| *a == ATTR_CUR_MP)
                    .map(|&(_, v)| v)
                    .ok_or_else(|| "heal_1011_cast_missing_mp_after_status_update".to_string())?;
                if mp_after >= mp_before {
                    return Err(format!("heal_1011_cast_did_not_consume_mp({mp_before}->{mp_after})"));
                }

                // Neg 3: re-acquiring Heal level 1 must be rejected without deducting SP.
                sb.acquire_skill(HEAL_SKILL_ID, 1, 0)?;
                sb.pump(Duration::from_millis(200));
                let sp_dup = read_char_ro(db_path, SB_CHAR)?.sp;
                if sp_dup != sp_post {
                    return Err(format!("sp_deducted_on_duplicate_acquire_skill({sp_post}->{sp_dup})"));
                }
                Ok(())
            })();
            sb.logout_graceful(Duration::from_secs(2));
            if let Err(err) = pos_res {
                gaps.push(err);
            }
        }
        Err(err) => gaps.push(format!("skill_book_positive_control_login_failed:{err}")),
    }

    // Live class-lineage proof: Human Mystic (10) transfers to Cleric (15) without learning Ice Bolt (1184),
    // which lives ONLY on ancestor class 10 in tree.json (absent on Cleric 15 & Bishop 16).
    const SB2_ACC: &str = "headless_sb2";
    const SB2_CHAR: &str = "HeadlessBookTwo";
    const ICE_BOLT_SKILL_ID: i32 = 1184;
    const ICE_BOLT_BOOK_ID: i32 = 1049;
    match login_or_create_char(game_port, SB2_ACC, SB2_CHAR, 10, timeout) {
        Ok((mut sb2, _)) => {
            let lin_res = (|| -> Result<(), String> {
                sb2.bypass("admin-set-level 20 nolearn")?;
                sb2.pump(Duration::from_millis(200));
                let _ = talk_to_npc_at(&mut sb2, 7070, (15_795, 142_347, -2_680), timeout)?;
                sb2.bypass("change-class 15")?;
                sb2.pump(Duration::from_millis(250));
                if read_char_class_id_ro(db_path, SB2_CHAR)? != 15 {
                    return Err("failed_to_transfer_sb2_to_cleric_15".to_string());
                }
                sb2.bypass(&format!("admin-give-sp {SB2_CHAR} 1000"))?;
                admin_give_adena(&mut sb2, SB2_CHAR, 5_000, timeout)?;
                let (_, _) = talk_to_npc_at(&mut sb2, ENVERUN_ID, ENVERUN_SPOT, timeout)?;
                let seq_list = sb2.next_seq();
                sb2.bypass("buy-shop npc")?;
                let list_pkt = sb2
                    .wait_packet(seq_list, timeout, |p| p.opcode == Some(0x11))
                    .map_err(|e| format!("sb2 wait PurchaseList from Enverun: {e}"))?;
                let plist = decode_purchase_list(&list_pkt.body)
                    .map_err(|e| format!("sb2 decode PurchaseList: {e}"))?;
                let seq_buy = sb2.next_seq();
                send_purchase_raw(&mut sb2, plist.list_id, ICE_BOLT_BOOK_ID, 1)?;
                sb2.wait_packet(seq_buy, timeout, |p| p.opcode == Some(0x1b))
                    .map_err(|e| format!("sb2 wait ItemsList after buying book {ICE_BOLT_BOOK_ID}: {e}"))?;
                let sp0 = read_char_ro(db_path, SB2_CHAR)?.sp;
                let bk0 = read_item_amount_ro(db_path, SB2_CHAR, ICE_BOLT_BOOK_ID)?;
                // Return to skill trainer Temple Priest Sylvain (7070) -> AquireSkillList (0x8a).
                let _ = talk_to_npc_at(&mut sb2, 7070, (15_795, 142_347, -2_680), timeout)?;
                let seq_sl3 = sb2.next_seq();
                sb2.bypass("skill-learn")?;
                sb2.wait_packet(seq_sl3, timeout, |p| p.opcode == Some(0x8a))
                    .map_err(|e| format!("sb2 wait AquireSkillList(0x8a): {e}"))?;
                let seq_l1 = sb2.next_seq();
                sb2.acquire_skill(ICE_BOLT_SKILL_ID, 1, 0)?;
                sb2.pump(Duration::from_millis(250));
                let learned_l1 = sb2
                    .packets_from(seq_l1)
                    .filter(|p| p.opcode == Some(0x58))
                    .filter_map(|p| decode_skills_list(&p.body).ok())
                    .any(|sl| sl.skills.iter().any(|s| s.id == ICE_BOLT_SKILL_ID && s.level == 1));
                if !learned_l1 {
                    return Err("cleric_15_failed_to_inherit_ancestor_ice_bolt_1184_lv1".to_string());
                }
                let sp1 = read_char_ro(db_path, SB2_CHAR)?.sp;
                let bk1 = read_item_amount_ro(db_path, SB2_CHAR, ICE_BOLT_BOOK_ID)?;
                if bk1 != bk0 - 1 || sp1 != sp0 - 240 {
                    return Err(format!("cleric_15_ice_bolt_lv1_debit_mismatch(bk:{bk0}->{bk1},sp:{sp0}->{sp1})"));
                }
                // Rank 2 from ancestor class 10 must succeed without a second spellbook.
                let seq_l2 = sb2.next_seq();
                sb2.acquire_skill(ICE_BOLT_SKILL_ID, 2, 0)?;
                sb2.pump(Duration::from_millis(250));
                let learned_l2 = sb2
                    .packets_from(seq_l2)
                    .filter(|p| p.opcode == Some(0x58))
                    .filter_map(|p| decode_skills_list(&p.body).ok())
                    .any(|sl| sl.skills.iter().any(|s| s.id == ICE_BOLT_SKILL_ID && s.level == 2));
                let sp2 = read_char_ro(db_path, SB2_CHAR)?.sp;
                if !learned_l2 || sp2 >= sp1 {
                    return Err(format!("cleric_15_failed_to_inherit_ancestor_ice_bolt_1184_lv2(ok={learned_l2},sp:{sp1}->{sp2})"));
                }
                Ok(())
            })();
            sb2.logout_graceful(Duration::from_secs(2));
            if let Err(err) = lin_res {
                gaps.push(err);
            }
        }
        Err(err) => gaps.push(format!("skill_lineage_control_login_failed:{err}")),
    }

    // Strict schema + substance validation of the entire C4 skill catalog (no dummy/deleted stubs)
    // and strict malformed-row-free referential integrity of c4-skill-books.json.
    let (catalog, schema_errors) = load_and_validate_skill_catalog(data_dir).map_err(fail_msg)?;
    if !schema_errors.is_empty() {
        let preview: Vec<&str> = schema_errors.iter().take(12).map(String::as_str).collect();
        gaps.push(format!("skill_catalog_schema_errors({}):{}", schema_errors.len(), preview.join(",")));
    }
    let item_ids = load_all_item_ids(data_dir).map_err(fail_msg)?;
    let mut seen_book_skills = BTreeSet::new();
    let mut malformed_books = Vec::new();
    let mut duplicate_book_skills = Vec::new();
    let mut missing_book_skills = Vec::new();
    let mut missing_book_items = Vec::new();
    for (idx, entry) in book_pairs.iter().enumerate() {
        let Some(pair) = entry.as_array().filter(|a| a.len() == 2) else {
            malformed_books.push(format!("idx_{idx}"));
            continue;
        };
        let sid = pair[0].as_i64().and_then(|v| i32::try_from(v).ok()).filter(|&v| v > 0);
        let bid = pair[1].as_i64().and_then(|v| i32::try_from(v).ok()).filter(|&v| v > 0);
        let (Some(sid), Some(bid)) = (sid, bid) else {
            malformed_books.push(format!("idx_{idx}:{entry}"));
            continue;
        };
        if !seen_book_skills.insert(sid) {
            duplicate_book_skills.push(sid);
        }
        if !catalog.contains_key(&sid) {
            missing_book_skills.push(sid);
        }
        if !item_ids.contains(&bid) {
            missing_book_items.push((sid, bid));
        }
    }
    if !malformed_books.is_empty() {
        gaps.push(format!("c4_skill_books_malformed:{malformed_books:?}"));
    }
    if !duplicate_book_skills.is_empty() {
        gaps.push(format!("c4_skill_books_duplicates:{duplicate_book_skills:?}"));
    }
    if !missing_book_skills.is_empty() {
        gaps.push(format!("c4_skill_books_missing_skills:{missing_book_skills:?}"));
    }
    if !missing_book_items.is_empty() {
        gaps.push(format!("c4_skill_books_missing_items:{missing_book_items:?}"));
    }
    if catalog.len() < 1800 {
        gaps.push(format!("skill_catalog_incomplete: valid_unique_ids={} < 1800", catalog.len()));
    }
    for &req_id in &[
        1323, 1243, 1016, 1056, 1350, 1351, 316, 317, 318, 325, 326, 327, 330, 332, 333, 334,
        1262, 1312, 1313, 1314, 1315, 1324, 1325, 1326, 1327, 1368, 1369, 1370, 1371, 1372, 1373,
    ] {
        if !catalog.contains_key(&req_id) {
            gaps.push(format!("skill_{req_id}_missing_from_data_catalog"));
        }
    }
    // Iconic skill substance guards (catches dummy stub records even if ID exists).
    match catalog.get(&1323) {
        Some(s) if s.name == "Blessing of Noblesse" && s.buff_ms == 3_600_000 && s.first_item_id == 3031 && s.level_count >= 1 => {}
        _ => gaps.push("skill_1323_blessing_of_noblesse_metadata_mismatch".to_string()),
    }
    match catalog.get(&1011) {
        Some(s) if s.name == "Heal" && s.level_count >= 18 => {}
        _ => gaps.push("skill_1011_heal_metadata_mismatch".to_string()),
    }
    match catalog.get(&1262) {
        Some(s) if s.name == "Transfer Pain" && s.level_count >= 5 => {}
        _ => gaps.push("skill_1262_transfer_pain_metadata_mismatch".to_string()),
    }
    match catalog.get(&1283) {
        Some(s) if s.name == "Soul Guard" && s.level_count >= 13 => {}
        _ => gaps.push("skill_1283_soul_guard_metadata_mismatch".to_string()),
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            "skill book acquisition (0x6c) or mandatory C4 skill catalog incomplete",
            gaps.join("; "),
        ));
    }
    Ok(format!("skill book catalog ({book_count} entries, strict referential integrity), live 0x6c neg+busy+pos+cast+lineage controls, and {} schema-validated C4 skills verified", catalog.len()))
}

fn decode_move_to_loc_dest_0x01(body: &[u8]) -> Option<(i32, i32, i32, i32)> {
    if body.len() < 17 || body[0] != 0x01 {
        return None;
    }
    let oid = i32::from_le_bytes([body[1], body[2], body[3], body[4]]);
    let tx = i32::from_le_bytes([body[5], body[6], body[7], body[8]]);
    let ty = i32::from_le_bytes([body[9], body[10], body[11], body[12]]);
    let tz = i32::from_le_bytes([body[13], body[14], body[15], body[16]]);
    Some((oid, tx, ty, tz))
}

fn read_ch_door_row_ro(db_path: &Path, hall_id: i32) -> Result<Option<(i64, i64, bool)>, String> {
    let conn = open_db_readonly(db_path)?;
    let mut stmt = conn
        .prepare("SELECT ownerClanId, state, doorOpen FROM clan_halls WHERE hallId = ?1")
        .map_err(|e| format!("prepare clan_halls ro: {e}"))?;
    let mut rows = stmt
        .query_map(rusqlite::params![hall_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)? != 0))
        })
        .map_err(|e| format!("query clan_halls ro: {e}"))?;
    match rows.next() {
        Some(r) => r.map(Some).map_err(|e| format!("row clan_halls ro: {e}")),
        None => Ok(None),
    }
}

fn ch_door_make_ini(epoch_offset_ms: i64) -> String {
    format!(
        "{}\n[General]\nspRate = 1500000\nepochOffsetMs = {epoch_offset_ms}\n",
        oracle_base_ini_content(),
    )
}

fn ch_door_send_bypass_html(
    client: &mut C4WireClient,
    cmd: &str,
    timeout: Duration,
) -> Result<String, String> {
    let seq = client.next_seq();
    client.bypass(cmd)?;
    let pkt = client.wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))?;
    decode_npc_html_message(&pkt.body)
        .map(|m| m.html)
        .map_err(|e| format!("decode 0x0f for '{cmd}': {e:?}"))
}

fn ch_door_kill_keltir_for_sp(
    c: &mut C4WireClient,
    timeout: Duration,
) -> Result<(), (String, Option<String>)> {
    const YOUNG_KELTIR_ID: i32 = 545;
    const KELTIR_SPOT: (i32, i32, i32) = (-71_081, 254_981, -3_232);
    let _ = admin_full_buff(c, timeout);
    admin_teleport_and_appear(c, KELTIR_SPOT.0, KELTIR_SPOT.1, KELTIR_SPOT.2, timeout)
        .map_err(fail_msg)?;
    let mut exclude = HashSet::new();
    let mut last_err = String::new();
    for _ in 0..4 {
        let keltir = wait_for_mob(c, YOUNG_KELTIR_ID, false, &exclude, 2500.0, timeout)
            .map_err(|e| fail_ev("wait for Young Keltir for CH door clan SP", e))?;
        let mut pos = (keltir.x, keltir.y, keltir.z);
        for p in c.packets_from(0) {
            if p.opcode == Some(0x16)
                && let Ok(info) = decode_npc_info_header(&p.body)
                && info.object_id == keltir.object_id
            {
                pos = (info.x, info.y, info.z);
            }
        }
        admin_teleport_and_appear(c, pos.0, pos.1, pos.2, timeout).map_err(fail_msg)?;
        let seq_pre = c.next_seq();
        c.pump(Duration::from_millis(80));
        if c.packets_from(seq_pre)
            .any(|p| decode_delete_object_id(&p.body).ok() == Some(keltir.object_id))
        {
            exclude.insert(keltir.object_id);
            continue;
        }
        if select_target(c, keltir.object_id, pos.0, pos.1, pos.2, timeout).is_err() {
            exclude.insert(keltir.object_id);
            continue;
        }
        let seq_kill = c.next_seq();
        let mut last_send = Instant::now() - Duration::from_secs(5);
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut killed = false;
        let mut retry = false;
        while Instant::now() < deadline {
            if last_send.elapsed() >= Duration::from_millis(3000) {
                c.attack(keltir.object_id, pos.0, pos.1, pos.2, false)
                    .map_err(fail_msg)?;
                last_send = Instant::now();
            }
            let _ = c.poll_packet(Duration::from_millis(180));
            for p in c.packets_from(seq_kill) {
                if p.opcode == Some(0x06)
                    && decode_die(&p.body).is_ok_and(|d| d.object_id == keltir.object_id)
                {
                    killed = true;
                } else if decode_delete_object_id(&p.body).ok() == Some(keltir.object_id) {
                    retry = true;
                }
            }
            if killed || retry {
                break;
            }
        }
        if killed {
            c.pump(Duration::from_millis(200));
            return Ok(());
        }
        last_err = format!("keltir={} pos={pos:?} retry={retry}", keltir.object_id);
        exclude.insert(keltir.object_id);
    }
    Err(fail_ev("failed to kill Young Keltir for CH door clan SP", last_err))
}

fn assert_ch_door_non_owner_refused(
    client: &mut C4WireClient,
    label: &str,
    timeout: Duration,
) -> Result<(), (String, Option<String>)> {
    talk_to_npc_at(client, GIRAN_CH_DOORMAN_ID, GIRAN_CH_DOORMAN_SPOT, timeout)
        .map_err(|e| fail_ev(format!("{label}: doorman talk failed"), e))?;
    let seq = client.next_seq();
    client
        .bypass(&format!("clan-hall door {GIRAN_CH_HALL_ID}"))
        .map_err(fail_msg)?;
    client.pump(Duration::from_millis(300));
    if client.packets_from(seq).any(|p| p.opcode == Some(0x4d)) {
        return Err(fail_msg(format!(
            "{label}: non-owner clan hall door toggle emitted DoorStatusUpdate (0x4d)"
        )));
    }
    let saw_html = client
        .packets_from(seq)
        .filter(|p| p.opcode == Some(0x0f))
        .filter_map(|p| decode_npc_html_message(&p.body).ok())
        .any(|m| m.html.contains("Only authorized members of the owning clan"));
    let saw_af = client.packets_from(seq).any(|p| p.opcode == Some(0x25));
    if !saw_html || !saw_af {
        return Err(fail_ev(
            format!("{label}: non-owner refusal incomplete"),
            format!("html={saw_html} action_failed={saw_af}"),
        ));
    }
    Ok(())
}

fn assert_ch_door_walk_blocked(
    client: &mut C4WireClient,
    actor_id: i32,
    label: &str,
    timeout: Duration,
) -> Result<(), (String, Option<String>)> {
    let seq = admin_teleport_and_appear(
        client,
        GIRAN_CH_DOOR_OUTSIDE.0,
        GIRAN_CH_DOOR_OUTSIDE.1,
        GIRAN_CH_DOOR_OUTSIDE.2,
        timeout,
    )
    .map_err(fail_msg)?;
    client
        .walk(
            GIRAN_CH_DOOR_INSIDE.0,
            GIRAN_CH_DOOR_INSIDE.1,
            GIRAN_CH_DOOR_INSIDE.2,
            GIRAN_CH_DOOR_OUTSIDE.0,
            GIRAN_CH_DOOR_OUTSIDE.1,
            GIRAN_CH_DOOR_OUTSIDE.2,
        )
        .map_err(fail_msg)?;
    client.pump(Duration::from_millis(600));
    let crossed = client.packets_from(seq).any(|p| {
        decode_move_to_loc_dest_0x01(&p.body)
            .is_some_and(|(oid, to_x, _, _)| oid == actor_id && to_x < GIRAN_CH_DOOR_MID_X)
    });
    let clamped = client.packets_from(seq).any(|p| {
        decode_move_to_loc_dest_0x01(&p.body).is_some_and(|(oid, to_x, _, _)| {
            oid == actor_id && to_x >= GIRAN_CH_DOOR_MID_X && to_x < GIRAN_CH_DOOR_OUTSIDE.0
        })
    });
    let stopped = client
        .packets_from(seq)
        .any(|p| decode_stop_move_loc(&p.body).is_ok_and(|(oid, _, _, _)| oid == actor_id));
    let failed = client.packets_from(seq).any(|p| p.opcode == Some(0x25));
    if crossed {
        return Err(fail_msg(format!(
            "{label}: closed CH 44 allowed MoveToLocation(0x01) west of x={GIRAN_CH_DOOR_MID_X}"
        )));
    }
    if !failed && !stopped && !clamped {
        return Err(fail_msg(format!(
            "{label}: closed CH 44 emitted neither ActionFailed(0x25), StopMove(0x47), nor clamped 0x01"
        )));
    }
    Ok(())
}

fn assert_ch_door_walk_open(
    client: &mut C4WireClient,
    actor_id: i32,
    label: &str,
    timeout: Duration,
) -> Result<(), (String, Option<String>)> {
    let seq = admin_teleport_and_appear(
        client,
        GIRAN_CH_DOOR_OUTSIDE.0,
        GIRAN_CH_DOOR_OUTSIDE.1,
        GIRAN_CH_DOOR_OUTSIDE.2,
        timeout,
    )
    .map_err(fail_msg)?;
    client
        .walk(
            GIRAN_CH_DOOR_INSIDE.0,
            GIRAN_CH_DOOR_INSIDE.1,
            GIRAN_CH_DOOR_INSIDE.2,
            GIRAN_CH_DOOR_OUTSIDE.0,
            GIRAN_CH_DOOR_OUTSIDE.1,
            GIRAN_CH_DOOR_OUTSIDE.2,
        )
        .map_err(fail_msg)?;
    client
        .wait_packet(seq, Duration::from_secs(3), |p| {
            decode_move_to_loc_dest_0x01(&p.body)
                .is_some_and(|(oid, to_x, _, _)| oid == actor_id && to_x <= GIRAN_CH_DOOR_INSIDE.0)
        })
        .map_err(|e| fail_ev(format!("{label}: open CH 44 blocked walk through doorway"), e))?;
    Ok(())
}

fn wait_ch_door_info_exact(
    client: &mut C4WireClient,
    door_id: i32,
    want_open: bool,
    want_hp: i32,
    label: &str,
    timeout: Duration,
) -> Result<i32, (String, Option<String>)> {
    let seq = admin_teleport_and_appear(
        client,
        GIRAN_CH_DOOR_SPOT.0,
        GIRAN_CH_DOOR_SPOT.1,
        GIRAN_CH_DOOR_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let info = client
        .packets_from(seq)
        .filter(|p| p.opcode == Some(0x4c))
        .filter_map(|p| decode_door_info(&p.body).ok())
        .find(|d| d.door_id == door_id)
        .ok_or_else(|| fail_msg(format!("{label}: missing DoorInfo(0x4c) for door {door_id}")))?;
    let status = client
        .packets_from(seq)
        .filter(|p| p.opcode == Some(0x4d))
        .filter_map(|p| decode_door_status_update(&p.body).ok())
        .find(|d| d.door_id == door_id && d.object_id == info.object_id)
        .ok_or_else(|| {
            fail_msg(format!("{label}: missing DoorStatusUpdate(0x4d) for door {door_id}"))
        })?;
    if status.is_open != want_open || status.max_hp != want_hp || status.hp != want_hp {
        return Err(fail_ev(
            format!("{label}: DoorStatusUpdate(0x4d) state mismatch for door {door_id}"),
            format!("got={status:?} want_open={want_open} want_hp={want_hp}"),
        ));
    }
    Ok(info.object_id)
}

fn wait_ch_door_status_exact(
    client: &mut C4WireClient,
    from_seq: u64,
    door_obj_id: i32,
    door_id: i32,
    want_open: bool,
    label: &str,
    timeout: Duration,
) -> Result<(), (String, Option<String>)> {
    let pkt = client
        .wait_packet(from_seq, timeout, |p| {
            p.opcode == Some(0x4d)
                && decode_door_status_update(&p.body)
                    .is_ok_and(|d| d.object_id == door_obj_id && d.door_id == door_id)
        })
        .map_err(|e| {
            fail_ev(
                format!("{label}: missing DoorStatusUpdate(0x4d) for door {door_id} (oid={door_obj_id})"),
                e,
            )
        })?;
    let ds = decode_door_status_update(&pkt.body)
        .map_err(|e| fail_msg(format!("{label}: decode 0x4d: {e:?}")))?;
    if ds.is_open != want_open || ds.max_hp != 126_600 || ds.hp != 126_600 {
        return Err(fail_ev(
            format!("{label}: DoorStatusUpdate(0x4d) mismatch for door {door_id}"),
            format!("got={ds:?} want_open={want_open}"),
        ));
    }
    Ok(())
}

fn check_4_16_clan_hall_doors_and_catalog(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let data_dir = &config.data_dir;
    let mut gaps = Vec::new();
    let ch_doors_path = data_dir.join("ClanHalls/doors.json");
    let raw = fs::read_to_string(&ch_doors_path).map_err(|e| fail_msg(format!("read CH doors: {e}")))?;
    let doors: Value = serde_json::from_str(&raw).map_err(|e| fail_msg(format!("parse CH doors: {e}")))?;
    let ch_arr = doors.as_array();
    let ch_door_count = ch_arr.map_or(0, Vec::len);
    let ch_valid = ch_arr.is_some_and(|arr| {
        arr.iter().all(|d| {
            d.get("id").and_then(Value::as_i64).is_some_and(|v| v > 0)
                && d.get("hallId").and_then(Value::as_i64).is_some_and(|v| v > 0)
                && d.get("maxHp").and_then(Value::as_i64).is_some_and(|v| v > 0)
        })
    });
    if ch_door_count < 40 || !ch_valid {
        gaps.push(format!("clan_hall_doors_invalid_or_low: count={ch_door_count}, valid={ch_valid}"));
    }
    let goe_path = data_dir.join("World/garden_of_eva_doors.json");
    match fs::read_to_string(&goe_path)
        .map_err(|e| format!("read: {e}"))
        .and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| format!("parse: {e}")))
    {
        Ok(val) => {
            let count = val.get("doors").and_then(Value::as_array).map_or(0, Vec::len);
            let valid = val.get("doors").and_then(Value::as_array).is_some_and(|arr| {
                arr.iter().all(|d| {
                    d.get("id").and_then(Value::as_i64).is_some_and(|v| v > 0)
                        && d.get("maxHp").and_then(Value::as_i64).is_some_and(|v| v > 0)
                })
            });
            if count < 20 || !valid {
                gaps.push(format!("garden_of_eva_doors_invalid_or_low: count={count}, valid={valid}"));
            }
        }
        Err(e) => gaps.push(format!("garden_of_eva_doors_json_invalid: {e}")),
    }
    let mut non_castle_files = Vec::new();
    if let Ok(entries) = fs::read_dir(data_dir.join("World")) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.to_ascii_lowercase().contains("door") {
                non_castle_files.push(name);
            }
        }
    }
    non_castle_files.sort();
    for needed in ["cruma", "sepulcher", "colosseum", "valakas"] {
        match non_castle_files
            .iter()
            .find(|n| n.to_ascii_lowercase().contains(needed))
        {
            None => gaps.push(format!("non_castle_door_catalog_missing_{needed}")),
            Some(fname) => {
                let p = data_dir.join("World").join(fname);
                let valid = fs::read_to_string(&p)
                    .ok()
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .and_then(|v| v.get("doors").and_then(Value::as_array).cloned())
                    .is_some_and(|arr| {
                        !arr.is_empty()
                            && arr.iter().all(|d| {
                                d.get("id").and_then(Value::as_i64).is_some_and(|v| v > 0)
                                    && d.get("maxHp").and_then(Value::as_i64).is_some_and(|v| v > 0)
                            })
                    });
                if !valid {
                    gaps.push(format!("non_castle_door_catalog_invalid_{needed}"));
                }
            }
        }
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            format!("door catalog validation failed (ch_doors={ch_door_count}, world_door_files={non_castle_files:?})"),
            gaps.join("; "),
        ));
    }

    // Isolated server harness with fast SP rate for unseeded clan creation + auction settlement (zero SQL writes).
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ch_door_make_ini(0)),
        temp_prefix: "l2-oracle-d4-ch-doors-",
        ..HarnessOptions::default()
    };
    let env = oracle_env();
    let mut harness = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )
    .map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();
    let game_port = harness.game_port();
    let ch_timeout = timeout.max(Duration::from_secs(8));

    let res = (|| -> Result<String, (String, Option<String>)> {
        let (mut owner, _) =
            login_or_create_char(game_port, "ch_door_own", "ChDoorOwn", 0, ch_timeout)
                .map_err(fail_msg)?;
        let (mut non_owner, _) =
            login_or_create_char(game_port, "ch_door_non", "ChDoorNon", 0, ch_timeout)
                .map_err(fail_msg)?;
        let own_oid = i32::try_from(read_char_ro(&db_path, "ChDoorOwn").map_err(fail_msg)?.id)
            .map_err(|_| fail_msg("ChDoorOwn id out of i32 range"))?;
        let non_oid = i32::try_from(read_char_ro(&db_path, "ChDoorNon").map_err(fail_msg)?.id)
            .map_err(|_| fail_msg("ChDoorNon id out of i32 range"))?;

        // Live TCP DoorInfo (0x4c) checks for Cruma, Colosseum (open by default), Sepulcher, and Valakas doors.
        for &(label, door_id, spot, want_open, want_hp) in &[
            ("cruma", CRUMA_DOOR_ID, CRUMA_DOOR_SPOT, false, 150_000),
            ("colosseum", COLOSSEUM_DOOR_ID, COLOSSEUM_DOOR_SPOT, true, 550_000),
            ("sepulcher", SEPULCHER_DOOR_ID, SEPULCHER_DOOR_SPOT, false, 126_600),
            ("valakas", VALAKAS_DOOR_ID, VALAKAS_DOOR_SPOT, false, 126_600),
        ] {
            let seq = admin_teleport_and_appear(&mut owner, spot.0, spot.1, spot.2, ch_timeout)
                .map_err(fail_msg)?;
            let info = owner
                .packets_from(seq)
                .filter(|p| p.opcode == Some(0x4c))
                .filter_map(|p| decode_door_info(&p.body).ok())
                .find(|d| d.door_id == door_id)
                .ok_or_else(|| fail_msg(format!("live_{label}_door_{door_id}_missing_DoorInfo_0x4c")))?;
            let status = owner
                .packets_from(seq)
                .filter(|p| p.opcode == Some(0x4d))
                .filter_map(|p| decode_door_status_update(&p.body).ok())
                .find(|d| d.door_id == door_id && d.object_id == info.object_id)
                .ok_or_else(|| {
                    fail_msg(format!("live_{label}_door_{door_id}_missing_DoorStatusUpdate_0x4d"))
                })?;
            if status.is_open != want_open || status.max_hp != want_hp || status.hp != want_hp {
                return Err(fail_ev(
                    format!("live_{label}_door_{door_id}_unexpected_state"),
                    format!("got={status:?} want_open={want_open} want_hp={want_hp}"),
                ));
            }
        }

        // Wait for boot tick to ensure Giran CH 44 auction row is open.
        let open_deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < open_deadline {
            if read_ch_door_row_ro(&db_path, GIRAN_CH_HALL_ID)
                .map_err(fail_msg)?
                .is_some_and(|(_, st, _)| st == 1)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }

        // Phase 1: closed-state DoorInfo (0x4c), non-owner refusal (both accounts), and geodata block.
        let _ = wait_ch_door_info_exact(&mut owner, GIRAN_CH_DOOR_ID, false, 126_600, "p1 owner", ch_timeout)?;
        let _ = wait_ch_door_info_exact(&mut non_owner, GIRAN_CH_DOOR_ID, false, 126_600, "p1 non-owner", ch_timeout)?;
        assert_ch_door_non_owner_refused(&mut non_owner, "p1 non-owner", ch_timeout)?;
        assert_ch_door_non_owner_refused(&mut owner, "p1 pre-owner", ch_timeout)?;
        assert_ch_door_walk_blocked(&mut owner, own_oid, "p1 pre-owner", ch_timeout)?;
        assert_ch_door_walk_blocked(&mut non_owner, non_oid, "p1 non-owner", ch_timeout)?;

        // Unseeded acquisition: Lv20 -> kill Keltir for SP -> Lv2 clan -> bid 50M on Giran CH 44 -> settle after +7d.
        const GRAND_MASTER_BITZ_ID: i32 = 7026;
        const GRAND_MASTER_BITZ_SPOT: (i32, i32, i32) = (-83_326, 242_964, -3_718);
        admin_give_adena(&mut owner, "ChDoorOwn", 60_000_000, ch_timeout).map_err(fail_msg)?;
        if let Ok(items) = admin_shop_buy(&mut owner, "weapon-none", 1, 1, ch_timeout)
            && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
        {
            owner.use_item(wpn.object_id).map_err(fail_msg)?;
            owner.pump(Duration::from_millis(150));
        }
        ch_door_kill_keltir_for_sp(&mut owner, ch_timeout)?;
        admin_set_level(&mut owner, 20, ch_timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut owner, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, ch_timeout)
            .map_err(fail_msg)?;
        let _ = ch_door_send_bypass_html(&mut owner, "clan create DoorOwnClan", ch_timeout)
            .map_err(fail_msg)?;
        for step in 1..=2 {
            let html = ch_door_send_bypass_html(&mut owner, "clan level-up", ch_timeout)
                .map_err(fail_msg)?;
            let row = read_clan_ro(&db_path, "DoorOwnClan").map_err(fail_msg)?;
            if row.as_ref().map(|r| r.level) != Some(step) {
                return Err(fail_ev(
                    format!("DoorOwnClan level-up to Lv{step} failed"),
                    format!("db={row:?} html={html}"),
                ));
            }
        }
        let clan_id = read_clan_ro(&db_path, "DoorOwnClan")
            .map_err(fail_msg)?
            .ok_or_else(|| fail_msg("DoorOwnClan missing after create"))?
            .id;

        talk_to_npc_at(&mut owner, GIRAN_AUCTIONEER_ID, GIRAN_AUCTIONEER_SPOT, ch_timeout)
            .map_err(fail_msg)?;
        let pre_bid = read_char_adena_ro(&db_path, "ChDoorOwn").map_err(fail_msg)?;
        let bid_html = ch_door_send_bypass_html(
            &mut owner,
            &format!("clan-hall bid {GIRAN_CH_HALL_ID} 50000000"),
            ch_timeout,
        )
        .map_err(fail_msg)?;
        let post_bid = read_char_adena_ro(&db_path, "ChDoorOwn").map_err(fail_msg)?;
        if post_bid != pre_bid - 50_000_000 {
            return Err(fail_ev(
                "Giran CH 44 bid did not debit exact 50,000,000 Adena",
                format!("pre={pre_bid} post={post_bid} html={bid_html}"),
            ));
        }

        owner.logout_graceful(Duration::from_secs(2));
        non_owner.logout_graceful(Duration::from_secs(2));
        let ini_p2 = ch_door_make_ini((CH_DOOR_WEEK_SEC + 120) * 1000);
        harness
            .rewrite_ini_and_restart(&ini_p2, Duration::from_secs(45))
            .map_err(fail_msg)?;

        let mut settled = false;
        let settle_deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < settle_deadline {
            if read_ch_door_row_ro(&db_path, GIRAN_CH_HALL_ID)
                .map_err(fail_msg)?
                .is_some_and(|(o, st, open)| o == clan_id && st == 0 && !open)
            {
                settled = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if !settled {
            return Err(fail_msg("Giran CH 44 auction did not settle to DoorOwnClan (closed)"));
        }

        // Phase 2: post-settlement owner open/close toggle, 0x4d broadcast, AOI 0x4c state, and geodata passability flip.
        let p2_port = harness.game_port();
        let (mut owner, _) =
            login_or_create_char(p2_port, "ch_door_own", "ChDoorOwn", 0, ch_timeout)
                .map_err(fail_msg)?;
        let (mut non_owner, _) =
            login_or_create_char(p2_port, "ch_door_non", "ChDoorNon", 0, ch_timeout)
                .map_err(fail_msg)?;
        let (mut viewer, _) =
            login_or_create_char(p2_port, "ch_door_vw", "ChDoorVw", 0, ch_timeout)
                .map_err(fail_msg)?;

        let door_oid = wait_ch_door_info_exact(&mut owner, GIRAN_CH_DOOR_ID, false, 126_600, "p2 owner closed", ch_timeout)?;
        let door2_oid = wait_ch_door_info_exact(&mut owner, GIRAN_CH_DOOR_2_ID, false, 126_600, "p2 owner door2 closed", ch_timeout)?;
        let _ = wait_ch_door_info_exact(&mut non_owner, GIRAN_CH_DOOR_ID, false, 126_600, "p2 non-owner closed", ch_timeout)?;

        // Non-owner still refused when hall is owned.
        assert_ch_door_non_owner_refused(&mut non_owner, "p2 non-owner", ch_timeout)?;

        // Owner opens via doorman 8448 -> 0x4d open=true delivered to BOTH owner AND nearby non-owner.
        talk_to_npc_at(&mut owner, GIRAN_CH_DOORMAN_ID, GIRAN_CH_DOORMAN_SPOT, ch_timeout)
            .map_err(fail_msg)?;
        let seq_open_own = owner.next_seq();
        let seq_open_non = non_owner.next_seq();
        let open_html = ch_door_send_bypass_html(
            &mut owner,
            &format!("clan-hall door {GIRAN_CH_HALL_ID}"),
            ch_timeout,
        )
        .map_err(fail_msg)?;
        if !open_html.contains("door is now open") {
            return Err(fail_ev("owner open bypass unexpected HTML", open_html));
        }
        wait_ch_door_status_exact(&mut owner, seq_open_own, door_oid, GIRAN_CH_DOOR_ID, true, "owner open door1", ch_timeout)?;
        wait_ch_door_status_exact(&mut owner, seq_open_own, door2_oid, GIRAN_CH_DOOR_2_ID, true, "owner open door2", ch_timeout)?;
        wait_ch_door_status_exact(&mut non_owner, seq_open_non, door_oid, GIRAN_CH_DOOR_ID, true, "non-owner sees open door1", ch_timeout)?;
        if !read_ch_door_row_ro(&db_path, GIRAN_CH_HALL_ID)
            .map_err(fail_msg)?
            .is_some_and(|(_, _, open)| open)
        {
            return Err(fail_msg("Giran CH 44 doorOpen did not persist as 1 on owner open"));
        }

        // Open-state passability: BOTH owner and non-owner walk straight through doorway, and fresh viewer sees 0x4c open=true.
        assert_ch_door_walk_open(&mut owner, own_oid, "p2 owner open", ch_timeout)?;
        assert_ch_door_walk_open(&mut non_owner, non_oid, "p2 non-owner open", ch_timeout)?;
        let _ = wait_ch_door_info_exact(&mut viewer, GIRAN_CH_DOOR_ID, true, 126_600, "p2 fresh viewer open", ch_timeout)?;

        // Keep non-owner near doorway (in AOI) before owner closes.
        admin_teleport_and_appear(
            &mut non_owner,
            GIRAN_CH_DOOR_OUTSIDE.0,
            GIRAN_CH_DOOR_OUTSIDE.1,
            GIRAN_CH_DOOR_OUTSIDE.2,
            ch_timeout,
        )
        .map_err(fail_msg)?;
        talk_to_npc_at(&mut owner, GIRAN_CH_DOORMAN_ID, GIRAN_CH_DOORMAN_SPOT, ch_timeout)
            .map_err(fail_msg)?;
        let seq_close_own = owner.next_seq();
        let seq_close_non = non_owner.next_seq();
        let close_html = ch_door_send_bypass_html(
            &mut owner,
            &format!("clan-hall door {GIRAN_CH_HALL_ID}"),
            ch_timeout,
        )
        .map_err(fail_msg)?;
        if !close_html.contains("door is now closed") {
            return Err(fail_ev("owner close bypass unexpected HTML", close_html));
        }
        wait_ch_door_status_exact(&mut owner, seq_close_own, door_oid, GIRAN_CH_DOOR_ID, false, "owner close door1", ch_timeout)?;
        wait_ch_door_status_exact(&mut owner, seq_close_own, door2_oid, GIRAN_CH_DOOR_2_ID, false, "owner close door2", ch_timeout)?;
        wait_ch_door_status_exact(&mut non_owner, seq_close_non, door_oid, GIRAN_CH_DOOR_ID, false, "non-owner sees close door1", ch_timeout)?;
        if !read_ch_door_row_ro(&db_path, GIRAN_CH_HALL_ID)
            .map_err(fail_msg)?
            .is_some_and(|(_, _, open)| !open)
        {
            return Err(fail_msg("Giran CH 44 doorOpen did not persist as 0 on owner close"));
        }

        // Re-closed passability: BOTH owner and non-owner blocked again, and viewer AOI re-entry receives 0x4c open=false.
        assert_ch_door_walk_blocked(&mut owner, own_oid, "p2 owner re-closed", ch_timeout)?;
        assert_ch_door_walk_blocked(&mut non_owner, non_oid, "p2 non-owner re-closed", ch_timeout)?;
        let seq_far = admin_teleport_and_appear(
            &mut viewer,
            DION_GK_DEST.0,
            DION_GK_DEST.1,
            DION_GK_DEST.2,
            ch_timeout,
        )
        .map_err(fail_msg)?;
        viewer
            .wait_packet(seq_far, ch_timeout, |p| {
                decode_delete_object_id(&p.body).ok() == Some(door_oid)
            })
            .map_err(|e| fail_ev("viewer leaving CH 44 AOI missing DeleteObject(0x12)", e))?;
        let _ = wait_ch_door_info_exact(&mut viewer, GIRAN_CH_DOOR_ID, false, 126_600, "p2 viewer re-enter closed", ch_timeout)?;

        owner.logout_graceful(Duration::from_secs(2));
        non_owner.logout_graceful(Duration::from_secs(2));
        viewer.logout_graceful(Duration::from_secs(2));

        Ok(format!(
            "unseeded Giran CH 44 auction -> owner open/close (0x4d+0x4c), non-owner refusal, owner+non-owner geodata walk flip, cruma/colosseum/sepulcher/valakas 0x4c, and {ch_door_count} CH + 5 world door catalogs verified"
        ))
    })();

    if res.is_err() {
        harness.shutdown();
        return res;
    }
    let exit = harness.stop_strict("d4.clan_hall_doors_and_catalog").map_err(fail_msg)?;
    if !exit.clean {
        return Err(fail_msg("d4.clan_hall_doors_and_catalog server did not exit cleanly"));
    }
    res
}

fn check_4_17_environmental_zones_and_arenas(
    game_port: u16,
    db_path: &Path,
    data_dir: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // Positive control: Giran Arena bounds helper.
    if !is_in_giran_arena(73_000.0, 142_760.0, -3_768.0)
        || is_in_giran_arena(73_890.0, 142_656.0, -3_778.0)
    {
        gaps.push("giran_arena_bounds_positive_or_negative_mismatch".to_string());
    }

    // Check environmental zone catalog files under data/World/ (damage/poison/swamp/mother_tree),
    // validating non-empty JSON structure rather than filenames alone.
    let mut world_entries = Vec::new();
    if let Ok(entries) = fs::read_dir(data_dir.join("World")) {
        for e in entries.flatten() {
            world_entries.push((
                e.file_name().to_string_lossy().to_ascii_lowercase(),
                e.path(),
            ));
        }
    }
    for zone_kind in ["damage", "poison", "swamp", "mother_tree"] {
        match world_entries.iter().find(|(f, _)| f.contains(zone_kind)) {
            None => gaps.push(format!("env_zone_catalog_missing_{zone_kind}")),
            Some((_, path)) => {
                let valid = fs::read_to_string(path)
                    .ok()
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .is_some_and(|v| {
                        v.as_array().is_some_and(|a| !a.is_empty())
                            || v.get("zones").and_then(Value::as_array).is_some_and(|a| !a.is_empty())
                    });
                if !valid {
                    gaps.push(format!("env_zone_catalog_empty_or_invalid_{zone_kind}"));
                }
            }
        }
    }

    // Use completely isolated killer/victim characters so shared c1/c2 karma is never tainted.
    let (mut c_arena_k, _) = login_or_create_char(game_port, ACCOUNT_7, CHAR_7, 0, timeout)
        .map_err(|e| fail_ev("arena killer login failed", e))?;
    let (mut c_arena_v, _) = login_or_create_char(game_port, ACCOUNT_8, CHAR_8, 0, timeout)
        .map_err(|e| {
            c_arena_k.logout_graceful(Duration::from_secs(2));
            fail_ev("arena victim login failed", e)
        })?;
    let setup_res = admin_set_level(&mut c_arena_k, 75, timeout)
        .and_then(|_| admin_full_buff(&mut c_arena_k, timeout))
        .and_then(|_| admin_give_adena(&mut c_arena_k, CHAR_7, 600_000, timeout))
        .and_then(|_| admin_shop_buy(&mut c_arena_k, "weapon-d", 123, 1, timeout))
        .and_then(|items| {
            let wpn = items
                .iter()
                .find(|i| i.item_id == 123)
                .ok_or_else(|| "weapon 123 missing after admin_shop_buy".to_string())?;
            c_arena_k.use_item(wpn.object_id)?;
            c_arena_k.pump(Duration::from_millis(150));
            Ok(())
        })
        .and_then(|_| admin_set_level(&mut c_arena_v, 1, timeout));
    if let Err(e) = setup_res {
        gaps.push(format!("arena_setup_failed:{e}"));
    } else {
        let (mut prev_karma, mut prev_pk) = read_char_ro(db_path, CHAR_7)
            .map(|r| (i32::try_from(r.karma).unwrap_or(0), r.pk))
            .unwrap_or((0, 0));

        for &(arena_name, inside_spot, _outside_spot) in ARENA_SPOTS {
            match kill_char_for_pk(&mut c_arena_k, CHAR_7, &mut c_arena_v, CHAR_8, db_path, inside_spot, timeout) {
                Ok((karma_after, pk_after)) => {
                    if karma_after != prev_karma || pk_after != prev_pk {
                        gaps.push(format!(
                            "{arena_name}_awarded_karma_pk_inside_arena(karma:{prev_karma}->{karma_after},pk:{prev_pk}->{pk_after})"
                        ));
                    }
                    prev_karma = karma_after;
                    prev_pk = pk_after;
                }
                Err(e) => gaps.push(format!("{arena_name}_kill_probe_failed:{e}")),
            }
        }

        // Outside-arena negative control: killing victim outside Giran Arena MUST award karma & PK.
        let giran_outside = ARENA_SPOTS[0].2;
        if is_in_giran_arena(
            f64::from(giran_outside.0),
            f64::from(giran_outside.1),
            f64::from(giran_outside.2),
        ) {
            gaps.push("giran_outside_spot_unexpectedly_inside_arena".to_string());
        } else {
            match login_or_create_char(game_port, ACCOUNT_4, CHAR_4, 0, timeout) {
                Ok((mut c_out, _)) => {
                    let out_setup = admin_set_level(&mut c_out, 60, timeout)
                        .and_then(|_| admin_give_adena(&mut c_out, CHAR_4, 600_000, timeout))
                        .and_then(|_| admin_shop_buy(&mut c_out, "weapon-d", 123, 1, timeout))
                        .and_then(|items| {
                            let wpn = items
                                .iter()
                                .find(|i| i.item_id == 123)
                                .ok_or_else(|| "weapon 123 missing after admin_shop_buy".to_string())?;
                            c_out.use_item(wpn.object_id)?;
                            c_out.pump(Duration::from_millis(150));
                            Ok(())
                        });
                    if let Err(e) = out_setup {
                        gaps.push(format!("giran_outside_arena_setup_failed:{e}"));
                    } else {
                        match kill_char_for_pk(&mut c_out, CHAR_4, &mut c_arena_v, CHAR_8, db_path, giran_outside, timeout) {
                            Ok((out_karma, out_pk)) => {
                                if out_karma <= 0 || out_pk <= 0 {
                                    gaps.push(format!(
                                        "giran_outside_arena_did_not_award_karma_pk(karma={out_karma},pk={out_pk})"
                                    ));
                                }
                            }
                            Err(e) => gaps.push(format!("giran_outside_arena_kill_probe_failed:{e}")),
                        }
                    }
                    c_out.logout_graceful(Duration::from_secs(2));
                }
                Err(e) => gaps.push(format!("giran_outside_arena_killer_login_failed:{e}")),
            }
        }
    }

    // Environmental zone probes run on isolated character so shared c1 is never touched.
    if let Some(aid) = c_arena_k.actor_id() {
        let seq_town = admin_teleport_and_appear(&mut c_arena_k, 83_400, 147_943, -3_404, timeout).map_err(fail_msg)?;
        let eff_run_spd = |ui: &crate::wire_client::UserInfoPacket| -> i32 {
            (f64::from(ui.run_spd) * ui.move_speed_mul).round() as i32
        };
        let ui_outside = latest_user_info_for(&c_arena_k, aid, seq_town);
        let spd_outside = ui_outside.as_ref().map(eff_run_spd);
        let atk_spd_outside = ui_outside.as_ref().map(|ui| ui.atk_spd);
        // Sea of Spores center lies inside both spore_boss_swamp_zone (0.5x) and spore_boss_poison_zone (4070-1, 100%, pAtkSpdMul=0.77).
        let seq_swamp = admin_teleport_and_appear(&mut c_arena_k, SWAMP_SPOT.0, SWAMP_SPOT.1, SWAMP_SPOT.2, timeout).map_err(fail_msg)?;
        c_arena_k.pump(Duration::from_millis(800));
        let ui_swamp = latest_user_info_for(&c_arena_k, aid, seq_swamp);
        let spd_swamp = ui_swamp.as_ref().map(eff_run_spd);
        let atk_spd_swamp = ui_swamp.as_ref().map(|ui| ui.atk_spd);
        if let (Some(out_s), Some(in_s)) = (spd_outside, spd_swamp)
            && in_s >= out_s
        {
            gaps.push(format!("swamp_zone_did_not_slow_run_spd({out_s}->{in_s})"));
        } else if spd_outside.is_none() || spd_swamp.is_none() {
            gaps.push(format!("swamp_zone_missing_user_info(out={spd_outside:?},in={spd_swamp:?})"));
        }
        let saw_poison_4070 = c_arena_k
            .packets_from(seq_swamp)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .any(|entries| entries.iter().any(|&(sid, lvl, _)| sid == 4070 && lvl == 1));
        if !saw_poison_4070 {
            gaps.push("poison_zone_missing_skill_4070_lv1_abnormal_0x7f".to_string());
        }
        let latest_0x7f_swamp_len = c_arena_k
            .packets_from(seq_swamp)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .last()
            .map(|entries| entries.len());
        if let Some(len) = latest_0x7f_swamp_len
            && len > 20
        {
            gaps.push(format!("poison_zone_4070_exceeded_20_slot_pool(len={len})"));
        }
        match (atk_spd_outside, atk_spd_swamp) {
            (Some(out_a), Some(in_a)) if out_a > 0 && in_a < out_a && in_a * 100 <= out_a * 82 => {}
            (out_a, in_a) => gaps.push(format!(
                "poison_zone_4070_did_not_lower_p_atk_spd({out_a:?}->{in_a:?})"
            )),
        }

        // Return to Giran town: swamp speed slow must clear back to outside speed, and capture clean pre-damage HP.
        let seq_restore = admin_teleport_and_appear(&mut c_arena_k, 83_400, 147_943, -3_404, timeout).map_err(fail_msg)?;
        c_arena_k.pump(Duration::from_millis(250));
        let spd_restored = latest_user_info_for(&c_arena_k, aid, seq_restore).map(|ui| eff_run_spd(&ui));
        if let (Some(out_s), Some(res_s)) = (spd_outside, spd_restored)
            && res_s != out_s
        {
            gaps.push(format!("swamp_zone_did_not_restore_run_spd({out_s}->{res_s})"));
        }
        let hp_enter = latest_hp_mp_for(&c_arena_k, aid, seq_restore)
            .0
            .or_else(|| latest_user_info_for(&c_arena_k, aid, seq_restore).and_then(|ui| u32::try_from(ui.hp).ok()));
        let seq_dmg = admin_teleport_and_appear(&mut c_arena_k, DAMAGE_ZONE_SPOT.0, DAMAGE_ZONE_SPOT.1, DAMAGE_ZONE_SPOT.2, timeout)
            .map_err(fail_msg)?;
        // godad_fire_zone3 fires at initialDelay=1000ms (reuse=5000ms) for 51 HP with zero nearby mobs.
        c_arena_k.pump(Duration::from_millis(1800));
        let hp_after = latest_hp_mp_for(&c_arena_k, aid, seq_dmg)
            .0
            .or_else(|| latest_user_info_for(&c_arena_k, aid, seq_dmg).and_then(|ui| u32::try_from(ui.hp).ok()));
        if hp_after.zip(hp_enter).is_none_or(|(a, b)| a >= b) {
            gaps.push(format!("damage_zone_no_hp_loss(hp={hp_enter:?}->{hp_after:?})"));
        }

        // Restore clean full HP before entering devil_poison_003 (hostile 841/1619
        // archers share the polygon and earlier fire-zone damage can otherwise
        // leave HP too low for a clean -31 HP poison DoT delta above 1 HP clamp).
        if let Err(e) = admin_set_level(&mut c_arena_k, 75, timeout) {
            gaps.push(format!("devil_poison_hp_restore_failed:{e}"));
        }

        // Actual poison DoT/abnormal zone probe: devil_poison_003 (4148 lv4, 30% chance,
        // initialDelay=1000ms, tickMs=3000ms, dmgPerTick=31, abnormal="poison" bit 0x0002).
        // Exit to safe Giran town (0 mobs) resets initialDelay to 1000ms and prevents mob hits
        // from killing c_arena_k or spoofing the DoT tick; 30 attempts -> 0.002% miss rate.
        let mut landed_4148_seq = None;
        for attempt in 0..30 {
            if attempt > 0 {
                admin_teleport_and_appear(
                    &mut c_arena_k,
                    DEVIL_POISON_OUTSIDE_SPOT.0,
                    DEVIL_POISON_OUTSIDE_SPOT.1,
                    DEVIL_POISON_OUTSIDE_SPOT.2,
                    timeout,
                )
                .map_err(fail_msg)?;
            }
            let seq_p = admin_teleport_and_appear(
                &mut c_arena_k,
                DEVIL_POISON_SPOT.0,
                DEVIL_POISON_SPOT.1,
                DEVIL_POISON_SPOT.2,
                timeout,
            )
            .map_err(fail_msg)?;
            c_arena_k.pump(Duration::from_millis(1350));
            let hit = c_arena_k
                .packets_from(seq_p)
                .filter(|p| p.opcode == Some(0x7f))
                .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
                .any(|entries| entries.iter().any(|&(sid, lvl, _)| sid == 4148 && lvl == 4));
            if hit {
                landed_4148_seq = Some(seq_p);
                break;
            }
        }
        match landed_4148_seq {
            None => gaps.push("devil_poison_003_4148_lv4_never_landed_in_30_entries".to_string()),
            Some(seq_p) => {
                let latest_0x7f_len = c_arena_k
                    .packets_from(seq_p)
                    .filter(|p| p.opcode == Some(0x7f))
                    .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
                    .last()
                    .map(|entries| entries.len());
                if let Some(len) = latest_0x7f_len
                    && len > 20
                {
                    gaps.push(format!("devil_poison_4148_exceeded_20_slot_pool(len={len})"));
                }
                let ui_poison = latest_user_info_for(&c_arena_k, aid, seq_p);
                if !ui_poison.as_ref().is_some_and(|ui| (ui.abnormal_mask & 0x0002) != 0) {
                    gaps.push(format!(
                        "devil_poison_4148_missing_poison_abnormal_mask(mask={:?})",
                        ui_poison.as_ref().map(|ui| ui.abnormal_mask)
                    ));
                }
                // Move immediately to mob-free Giran town and anchor baseline HP strictly from
                // the post-teleport UserInfo (0x04) emitted by teleport_to_with_deps so no prior
                // arrow hit in Devil's Isle can spoof the DoT HP drop.
                let seq_out = admin_teleport_and_appear(
                    &mut c_arena_k,
                    DEVIL_POISON_OUTSIDE_SPOT.0,
                    DEVIL_POISON_OUTSIDE_SPOT.1,
                    DEVIL_POISON_OUTSIDE_SPOT.2,
                    timeout,
                )
                .map_err(fail_msg)?;
                let town_ui = c_arena_k
                    .packets_from(seq_out)
                    .filter(|p| p.opcode == Some(0x04))
                    .filter_map(|p| decode_user_info(&p.body).ok().map(|ui| (p.seq, ui)))
                    .find(|(_, ui)| ui.actor_id == aid);
                match town_ui {
                    None => gaps.push("devil_poison_4148_missing_post_teleport_user_info_0x04".to_string()),
                    Some((ui_seq, ui_town)) => {
                        let hp_town_start = u32::try_from(ui_town.hp).ok();
                        c_arena_k.pump(Duration::from_millis(3600));
                        let mut prev_hp = hp_town_start;
                        let mut max_drop: i64 = 0;
                        let mut hp_trace: Vec<u32> = Vec::new();
                        for pkt in c_arena_k.packets_from(ui_seq.saturating_add(1)) {
                            if pkt.opcode == Some(0x0e)
                                && let Ok(su) = decode_status_update(&pkt.body)
                                && su.object_id == aid
                            {
                                for (attr, val) in su.attrs {
                                    if attr == ATTR_CUR_HP {
                                        hp_trace.push(val);
                                        if let Some(p) = prev_hp {
                                            let drop_hp = i64::from(p) - i64::from(val);
                                            if drop_hp > max_drop {
                                                max_drop = drop_hp;
                                            }
                                        }
                                        prev_hp = Some(val);
                                    }
                                }
                            }
                        }
                        if max_drop < 20 {
                            gaps.push(format!(
                                "devil_poison_4148_no_dot_hp_drop(town_start={hp_town_start:?},end={prev_hp:?},max_drop={max_drop},trace={hp_trace:?},max_hp={})",
                                ui_town.max_hp
                            ));
                        }
                    }
                }
            }
        }

        // Capture the latest 0x7f set immediately before entering Mother Tree so active
        // skill 4148 from the poison probe is never misclassified as a Mother Tree effect.
        let pre_mt_effects: BTreeSet<i32> = c_arena_k
            .packets_from(0)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .last()
            .map(|v| v.into_iter().map(|(sid, _, _)| sid).collect())
            .unwrap_or_default();
        let seq_mt_human = admin_teleport_and_appear(&mut c_arena_k, MOTHER_TREE_SPOT.0, MOTHER_TREE_SPOT.1, MOTHER_TREE_SPOT.2, timeout)
            .map_err(fail_msg)?;
        c_arena_k.pump(Duration::from_millis(600));
        let human_new_mt_effect = c_arena_k
            .packets_from(seq_mt_human)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .any(|v| v.iter().any(|(sid, _, _)| !pre_mt_effects.contains(sid)));
        let human_mt_sysmsg = c_arena_k.packets_from(seq_mt_human).any(|p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 114)
        });
        if human_new_mt_effect || human_mt_sysmsg {
            gaps.push(format!(
                "mother_tree_wrongly_applied_to_human(new_0x7f={human_new_mt_effect},sysmsg_114={human_mt_sysmsg})"
            ));
        }

        match login_or_create_char(game_port, ACCOUNT_3, CHAR_3, ELVEN_FIGHTER_CLASS_ID, timeout) {
            Ok((mut c_elf, _)) => {
                let elf_id = c_elf.actor_id();
                if let Err(e) = admin_set_level(&mut c_elf, 40, timeout) {
                    gaps.push(format!("mother_tree_elf_set_level_failed:{e}"));
                } else if let Some(eid) = elf_id {
                    // Damage c_elf via mob-free godad_fire_zone3 (51 HP every 5s, 0 nearby mobs)
                    // until >= 110 HP below max_hp so both 9s regen windows stay safely uncapped.
                    let elf_ui = latest_user_info_for(&c_elf, eid, 0);
                    let elf_max_hp = elf_ui.as_ref().map(|u| u.max_hp).unwrap_or(0);
                    let need_dmg = elf_ui
                        .as_ref()
                        .is_some_and(|ui| ui.max_hp - ui.hp < 110);
                    if need_dmg {
                        if let Err(e) = admin_teleport_and_appear(
                            &mut c_elf,
                            DAMAGE_ZONE_SPOT.0,
                            DAMAGE_ZONE_SPOT.1,
                            DAMAGE_ZONE_SPOT.2,
                            timeout,
                        ) {
                            gaps.push(format!("mother_tree_elf_damage_zone_tp_failed:{e}"));
                        } else {
                            let deadline = Instant::now() + Duration::from_secs(18);
                            while Instant::now() < deadline {
                                c_elf.pump(Duration::from_millis(500));
                                let cur = latest_actor_hp(&c_elf, eid, 0)
                                    .and_then(|v| i32::try_from(v).ok())
                                    .unwrap_or(elf_max_hp);
                                if elf_max_hp - cur >= 110 {
                                    break;
                                }
                            }
                        }
                    }
                    let elf_ui_post = latest_user_info_for(&c_elf, eid, 0).map(|u| (u.hp, u.max_hp, u.x, u.y, u.z));
                    let elf_hp_post = latest_actor_hp(&c_elf, eid, 0);
                    let sample_hp_regen_rate = |client: &mut C4WireClient| -> Result<(u32, u32, f64), String> {
                        let wait_hp_tick = |c: &mut C4WireClient| -> Result<(Instant, u32), String> {
                            let s = c.next_seq();
                            let pkt = c.wait_packet(s, Duration::from_secs(6), |p| {
                                p.opcode == Some(0x0e)
                                    && decode_status_update(&p.body).is_ok_and(|su| {
                                        su.object_id == eid
                                            && su.attrs.iter().any(|&(a, _)| a == ATTR_CUR_HP)
                                    })
                            })?;
                            let su = decode_status_update(&pkt.body)
                                .map_err(|e| format!("decode 0x0e: {e}"))?;
                            let hp = su
                                .attrs
                                .iter()
                                .find_map(|&(a, v)| (a == ATTR_CUR_HP).then_some(v))
                                .ok_or_else(|| "missing ATTR_CUR_HP".to_string())?;
                            Ok((Instant::now(), hp))
                        };
                        // Regen StatusUpdate (0x0e) is throttled to 3s ticks; anchor on one fresh
                        // tick and measure through a tick >= 9s later to eliminate quantization noise.
                        let (t0, hp0) = wait_hp_tick(client)?;
                        let (mut t1, mut hp1) = (t0, hp0);
                        while t1.duration_since(t0) < Duration::from_millis(8800) {
                            let next = wait_hp_tick(client)?;
                            t1 = next.0;
                            hp1 = next.1;
                        }
                        let dt_s = t1.duration_since(t0).as_secs_f64();
                        Ok((hp0, hp1, (f64::from(hp1) - f64::from(hp0)) / dt_s))
                    };
                    // Baseline HP regen outside Mother Tree (standing in Giran town).
                    match admin_teleport_and_appear(&mut c_elf, 83_400, 147_943, -3_404, timeout) {
                        Ok(_seq_out_base) => {
                            let max_hp = latest_user_info_for(&c_elf, eid, 0)
                                .and_then(|ui| u32::try_from(ui.max_hp).ok());
                            let out_rate = sample_hp_regen_rate(&mut c_elf);

                            match admin_teleport_and_appear(
                                &mut c_elf,
                                MOTHER_TREE_SPOT.0,
                                MOTHER_TREE_SPOT.1,
                                MOTHER_TREE_SPOT.2,
                                timeout,
                            ) {
                                Ok(seq_mt_elf) => {
                                    let saw_mt_sysmsg = c_elf.packets_from(seq_mt_elf).any(|p| {
                                        p.opcode == Some(0x64)
                                            && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 114)
                                    });
                                    if !saw_mt_sysmsg {
                                        gaps.push("mother_tree_missing_enter_sysmsg_114_on_elf".to_string());
                                    }
                                    let in_rate = sample_hp_regen_rate(&mut c_elf);

                                    match (out_rate, in_rate, max_hp) {
                                        (Ok((o0, o1, r_out)), Ok((i0, i1, r_in)), Some(mhp)) => {
                                            if o1 >= mhp || i1 >= mhp {
                                                gaps.push(format!(
                                                    "mother_tree_elf_hp_capped_during_regen_probe(out={o0}->{o1},in={i0}->{i1},max={mhp})"
                                                ));
                                            } else if r_in - r_out < 0.3 {
                                                gaps.push(format!(
                                                    "mother_tree_did_not_boost_elf_hp_regen(out={o0}->{o1} [{r_out:.3}/s],in={i0}->{i1} [{r_in:.3}/s],delta={:.3}/s,max={mhp})",
                                                    r_in - r_out
                                                ));
                                            }
                                        }
                                        (o, i, m) => gaps.push(format!(
                                            "mother_tree_missing_hp_regen_samples(out={o:?},in={i:?},max={m:?})"
                                        )),
                                    }
                                    if let Ok(seq_exit) = admin_teleport_and_appear(&mut c_elf, 83_400, 147_943, -3_404, timeout) {
                                        c_elf.pump(Duration::from_millis(400));
                                        let saw_exit_sysmsg = c_elf.packets_from(seq_exit).any(|p| {
                                            p.opcode == Some(0x64)
                                                && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 115)
                                        });
                                        if !saw_exit_sysmsg {
                                            gaps.push("mother_tree_missing_exit_sysmsg_115_on_elf".to_string());
                                        }
                                    } else {
                                        gaps.push("mother_tree_elf_exit_teleport_failed".to_string());
                                    }
                                }
                                Err(e) => gaps.push(format!("mother_tree_elf_teleport_failed:{e}")),
                            }
                        }
                        Err(e) => gaps.push(format!("mother_tree_elf_baseline_tp_failed:{e}(ui_pre={:?},ui_post={elf_ui_post:?},hp_post={elf_hp_post:?})", elf_ui.as_ref().map(|u| (u.hp, u.max_hp)))),
                    }
                } else {
                    gaps.push("mother_tree_missing_elf_actor_id".to_string());
                }
                c_elf.logout_graceful(Duration::from_secs(2));
            }
            Err(e) => gaps.push(format!("mother_tree_elf_login_failed:{e}")),
        }
    } else {
        gaps.push("missing_actor_id_for_env_zone_probes".to_string());
    }

    c_arena_k.logout_graceful(Duration::from_secs(2));
    c_arena_v.logout_graceful(Duration::from_secs(2));

    if !gaps.is_empty() {
        let joined = gaps.join("; ");
        return Err(fail_ev(
            format!("environmental zones or combat arena protection incomplete: {joined}"),
            joined,
        ));
    }
    Ok("all 4 arenas (plus Giran outside contrast) and damage/poison (4070 pAtkSpd + 4148 DoT/abnormal/20-slot pool)/swamp/mother_tree (HP regen delta) zones verified live".to_string())
}

fn check_4_18_gatekeeper_teleport_execution(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut c_gk, _) = login_or_create_char(game_port, ACCOUNT_5, CHAR_5, 0, timeout)
        .map_err(|e| fail_ev("gatekeeper test char login failed", e))?;
    let actor_id = c_gk.actor_id().ok_or_else(|| fail_msg("missing actor_id for CHAR_5"))?;
    let mut issues = Vec::new();

    if let Err(e) = admin_set_level(&mut c_gk, 10, timeout)
        .and_then(|_| admin_give_adena(&mut c_gk, CHAR_5, 50_000, timeout))
    {
        c_gk.logout_graceful(Duration::from_secs(2));
        return Err(fail_ev("gatekeeper test char setup failed", e));
    }

    // 1. Lv 10 paid teleport Clarissa (7080) -> Dion (25, 8100 Adena) — C4 charges at ALL levels.
    if let Err(e) = talk_to_npc_at(&mut c_gk, GATEKEEPER_CLARISSA_ID, GATEKEEPER_CLARISSA_SPOT, timeout) {
        c_gk.logout_graceful(Duration::from_secs(2));
        return Err(fail_ev("Clarissa talk failed", e));
    }
    let seq_menu = c_gk.next_seq();
    c_gk.bypass("gatekeeper-teleport").map_err(fail_msg)?;
    let menu_pkt = c_gk
        .wait_packet(seq_menu, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| fail_ev("Clarissa submenu did not open", e))?;
    let menu_html = decode_npc_html_message(&menu_pkt.body).map(|m| m.html).unwrap_or_default();
    if !menu_html.contains("gatekeeper-teleport 25") {
        issues.push("clarissa_submenu_missing_dest_25".to_string());
    }
    let adena_0 = read_char_adena_ro(db_path, CHAR_5).map_err(fail_msg)?;
    let seq_tp1 = c_gk.next_seq();
    c_gk.bypass("gatekeeper-teleport 25").map_err(fail_msg)?;
    match c_gk.wait_packet(seq_tp1, timeout, |p| {
        p.opcode == Some(0x28)
            && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == actor_id)
    }) {
        Ok(pkt) => {
            let tp = decode_teleport_to_location(&pkt.body).map_err(|e| fail_msg(format!("decode 0x28: {e}")))?;
            if (tp.x, tp.y, tp.z) != DION_GK_DEST {
                issues.push(format!("lv10_clarissa_25_coords_mismatch(got=({},{},{}),want={DION_GK_DEST:?})", tp.x, tp.y, tp.z));
            }
            let seq_app = c_gk.next_seq().max(pkt.seq.saturating_add(1));
            c_gk.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
            let _ = c_gk.wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04));
            c_gk.pump(Duration::from_millis(250));
            let adena_1 = read_char_adena_ro(db_path, CHAR_5).map_err(fail_msg)?;
            if adena_1 != adena_0 - 8_100 {
                issues.push(format!("lv10_clarissa_25_adena_mismatch({adena_0}->{adena_1},want_delta=-8100)"));
            }
        }
        Err(e) => issues.push(format!("lv10_clarissa_25_failed:{e}")),
    }

    // 2. Lv 50 paid teleport Trisha (7059) -> Giran (19, 8100 Adena).
    admin_set_level(&mut c_gk, 50, timeout).map_err(fail_msg)?;
    talk_to_npc_at(&mut c_gk, TRISHA_ID, TRISHA_SPOT, timeout).map_err(fail_msg)?;
    let adena_before_50 = read_char_adena_ro(db_path, CHAR_5).map_err(fail_msg)?;
    let seq_tp2 = c_gk.next_seq();
    c_gk.bypass("gatekeeper-teleport 19").map_err(fail_msg)?;
    match c_gk.wait_packet(seq_tp2, timeout, |p| {
        p.opcode == Some(0x28)
            && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == actor_id)
    }) {
        Ok(pkt) => {
            let tp = decode_teleport_to_location(&pkt.body).map_err(|e| fail_msg(format!("decode 0x28: {e}")))?;
            if (tp.x, tp.y, tp.z) != GIRAN_GK_DEST {
                issues.push(format!("lv50_trisha_19_coords_mismatch(got=({},{},{}),want={GIRAN_GK_DEST:?})", tp.x, tp.y, tp.z));
            }
            let seq_app = c_gk.next_seq().max(pkt.seq.saturating_add(1));
            c_gk.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
            let _ = c_gk.wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04));
            c_gk.pump(Duration::from_millis(250));
            let adena_after_50 = read_char_adena_ro(db_path, CHAR_5).map_err(fail_msg)?;
            if adena_after_50 != adena_before_50 - 8_100 {
                issues.push(format!("lv50_trisha_19_adena_mismatch({adena_before_50}->{adena_after_50},want_delta=-8100)"));
            }
        }
        Err(e) => issues.push(format!("lv50_trisha_19_failed:{e}")),
    }

    // 3. Free price == 0 route: Tiramisa (7429) -> Elven Ruins exit (1003).
    talk_to_npc_at(&mut c_gk, TIRAMISA_ID, TIRAMISA_SPOT, timeout).map_err(fail_msg)?;
    let adena_before_free = read_char_adena_ro(db_path, CHAR_5).map_err(fail_msg)?;
    let seq_tp3 = c_gk.next_seq();
    c_gk.bypass("gatekeeper-teleport 1003").map_err(fail_msg)?;
    match c_gk.wait_packet(seq_tp3, timeout, |p| {
        p.opcode == Some(0x28)
            && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == actor_id)
    }) {
        Ok(pkt) => {
            let tp = decode_teleport_to_location(&pkt.body).map_err(|e| fail_msg(format!("decode 0x28: {e}")))?;
            if (tp.x, tp.y, tp.z) != ELVEN_RUINS_EXIT_DEST {
                issues.push(format!("free_tiramisa_1003_coords_mismatch(got=({},{},{}),want={ELVEN_RUINS_EXIT_DEST:?})", tp.x, tp.y, tp.z));
            }
            let seq_app = c_gk.next_seq().max(pkt.seq.saturating_add(1));
            c_gk.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).map_err(fail_msg)?;
            let _ = c_gk.wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04));
            c_gk.pump(Duration::from_millis(250));
            let adena_after_free = read_char_adena_ro(db_path, CHAR_5).map_err(fail_msg)?;
            if adena_after_free != adena_before_free {
                issues.push(format!("free_tiramisa_1003_charged_adena({adena_before_free}->{adena_after_free})"));
            }
        }
        Err(e) => issues.push(format!("free_tiramisa_1003_failed:{e}")),
    }

    // 4. Forged destination ID belonging to another gatekeeper (59 at Clarissa 7080) must fail.
    talk_to_npc_at(&mut c_gk, GATEKEEPER_CLARISSA_ID, GATEKEEPER_CLARISSA_SPOT, timeout).map_err(fail_msg)?;
    // Drain the trailing ActionFailed (0x25) emitted by send_npc_html right after 0x0f.
    c_gk.pump(Duration::from_millis(150));
    let adena_before_forged = read_char_adena_ro(db_path, CHAR_5).map_err(fail_msg)?;
    let seq_forged = c_gk.next_seq();
    c_gk.bypass("gatekeeper-teleport 59").map_err(fail_msg)?;
    c_gk.pump(Duration::from_millis(300));
    if c_gk.packets_from(seq_forged).any(|p| p.opcode == Some(0x28)) {
        issues.push("forged_dest_59_at_clarissa_teleported".to_string());
    }
    if !c_gk.packets_from(seq_forged).any(|p| p.opcode == Some(0x25)) {
        issues.push("forged_dest_59_at_clarissa_missing_ActionFailed_0x25".to_string());
    }
    let adena_after_forged = read_char_adena_ro(db_path, CHAR_5).map_err(fail_msg)?;
    if adena_after_forged != adena_before_forged {
        issues.push(format!("forged_dest_59_changed_adena({adena_before_forged}->{adena_after_forged})"));
    }

    // 5. Out-of-range check: talk to Clarissa, WALK away (>250u) keeping active_npc_talk open, request teleport.
    // Using MoveBackwardToLocation (0x01) instead of admin-teleport keeps active_npc_talk set so the
    // bypass reaches has_nearby_talk_npc rather than exiting early on active_talk == None.
    talk_to_npc_at(&mut c_gk, GATEKEEPER_CLARISSA_ID, GATEKEEPER_CLARISSA_SPOT, timeout).map_err(fail_msg)?;
    // Drain the trailing ActionFailed (0x25) emitted by send_npc_html right after 0x0f.
    c_gk.pump(Duration::from_millis(150));
    // Walk south (+450u) into open Giran town plaza (flat z=-3393, all-open nswe; exceeds 250u NEARBY_TALK_RANGE).
    let walk_dest = (
        GATEKEEPER_CLARISSA_SPOT.0,
        GATEKEEPER_CLARISSA_SPOT.1 + 450,
        GATEKEEPER_CLARISSA_SPOT.2,
    );
    let run_spd = latest_user_info_for(&c_gk, actor_id, 0)
        .map(|ui| (f64::from(ui.run_spd) * ui.move_speed_mul).max(60.0))
        .unwrap_or(115.0);
    let walk_wait_ms = ((450.0 / run_spd) * 1000.0).ceil() as u64 + 1200;
    let seq_walk = c_gk.next_seq();
    c_gk.walk(
        walk_dest.0,
        walk_dest.1,
        walk_dest.2,
        GATEKEEPER_CLARISSA_SPOT.0,
        GATEKEEPER_CLARISSA_SPOT.1,
        GATEKEEPER_CLARISSA_SPOT.2,
    )
    .map_err(fail_msg)?;
    if let Err(e) = c_gk.wait_packet(seq_walk, timeout, |p| p.opcode == Some(0x01)) {
        issues.push(format!("out_of_range_walk_not_accepted:{e}"));
    }
    c_gk.pump(Duration::from_millis(walk_wait_ms));
    // Query authoritative server position using a far-away probe (>512u STOP_MOVE_TOLERANCE)
    // so ValidatePosition cannot snap the player back toward Clarissa.
    let seq_val = c_gk.next_seq();
    c_gk.validate_position(0, 0, 0, 0, 0).map_err(fail_msg)?;
    match c_gk.wait_packet(seq_val, timeout, |p| p.opcode == Some(0x61)) {
        Ok(pkt) => {
            let loc = crate::wire_client::decode_validate_location(&pkt.body)
                .map_err(|e| fail_msg(format!("decode 0x61: {e}")))?;
            let moved = dist_2d(loc.x, loc.y, GATEKEEPER_CLARISSA_SPOT.0, GATEKEEPER_CLARISSA_SPOT.1);
            if moved <= 280.0 {
                issues.push(format!("out_of_range_walk_did_not_leave_talk_range(dist={moved:.1},loc=({},{}))", loc.x, loc.y));
            }
        }
        Err(e) => issues.push(format!("out_of_range_missing_validate_location_0x61:{e}")),
    }
    let seq_far = c_gk.next_seq();
    c_gk.bypass("gatekeeper-teleport 25").map_err(fail_msg)?;
    c_gk.pump(Duration::from_millis(300));
    if c_gk.packets_from(seq_far).any(|p| p.opcode == Some(0x28)) {
        issues.push("out_of_range_gatekeeper_teleport_succeeded".to_string());
    }
    if !c_gk.packets_from(seq_far).any(|p| p.opcode == Some(0x25)) {
        issues.push("out_of_range_gatekeeper_missing_ActionFailed_0x25".to_string());
    }
    if read_char_adena_ro(db_path, CHAR_5).map_err(fail_msg)? != adena_after_forged {
        issues.push("out_of_range_gatekeeper_teleport_charged_adena".to_string());
    }
    c_gk.logout_graceful(Duration::from_secs(2));

    // 6. Insufficient Adena refusal on fresh 0-Adena char.
    let (mut c_poor, _) = login_or_create_char(game_port, ACCOUNT_9, CHAR_9, 0, timeout)
        .map_err(|e| fail_ev("poor gatekeeper char login failed", e))?;
    talk_to_npc_at(&mut c_poor, GATEKEEPER_CLARISSA_ID, GATEKEEPER_CLARISSA_SPOT, timeout).map_err(fail_msg)?;
    // Drain the trailing ActionFailed (0x25) emitted by send_npc_html right after 0x0f.
    c_poor.pump(Duration::from_millis(150));
    let seq_poor = c_poor.next_seq();
    c_poor.bypass("gatekeeper-teleport 25").map_err(fail_msg)?;
    c_poor.pump(Duration::from_millis(300));
    if c_poor.packets_from(seq_poor).any(|p| p.opcode == Some(0x28)) {
        issues.push("insufficient_adena_gatekeeper_teleported".to_string());
    }
    if !c_poor.packets_from(seq_poor).any(|p| p.opcode == Some(0x25)) {
        issues.push("insufficient_adena_gatekeeper_missing_ActionFailed_0x25".to_string());
    }
    if read_char_adena_ro(db_path, CHAR_9).map_err(fail_msg)? != 0 {
        issues.push("insufficient_adena_gatekeeper_mutated_adena".to_string());
    }
    c_poor.logout_graceful(Duration::from_secs(2));

    if !issues.is_empty() {
        return Err(fail_ev("gatekeeper teleport execution failed", issues.join("; ")));
    }
    Ok("gatekeeper coords, Lv10/Lv50 Adena fee (-8100), free route (0), forged/range/insufficient-Adena guards verified".to_string())
}

fn check_4_19_escape_soe_bsoe_unstuck(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut issues = Vec::new();
    let (mut c_esc, _) = login_or_create_char(game_port, ACCOUNT_6, CHAR_6, 0, timeout)
        .map_err(|e| fail_ev("escape test char login failed", e))?;
    let esc_id = c_esc.actor_id().ok_or_else(|| fail_msg("missing actor_id for CHAR_6"))?;
    admin_set_level(&mut c_esc, 20, timeout).map_err(fail_msg)?;
    admin_give_adena(&mut c_esc, CHAR_6, 500_000, timeout).map_err(fail_msg)?;
    let soe_items = admin_shop_buy(&mut c_esc, "supply-scrolls", SCROLL_OF_ESCAPE_ID, 2, timeout).map_err(fail_msg)?;
    let bsoe_items = admin_shop_buy(&mut c_esc, "supply-scrolls", BLESSED_SOE_ID, 2, timeout).map_err(fail_msg)?;
    let soe_obj = soe_items
        .iter()
        .find(|i| i.item_id == SCROLL_OF_ESCAPE_ID)
        .map(|i| i.object_id)
        .ok_or_else(|| fail_msg("SoE 736 missing after admin_shop_buy"))?;
    let bsoe_obj = bsoe_items
        .iter()
        .find(|i| i.item_id == BLESSED_SOE_ID)
        .map(|i| i.object_id)
        .ok_or_else(|| fail_msg("BSoE 1538 missing after admin_shop_buy"))?;

    // 1. Blessed Scroll of Escape (1538 -> skill 2036, hitTime=200ms, consume on start, nearest town).
    admin_teleport_and_appear(&mut c_esc, OPEN_FIELD_SPOT.0, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout)
        .map_err(fail_msg)?;
    let bsoe_before = read_item_amount_ro(db_path, CHAR_6, BLESSED_SOE_ID).map_err(fail_msg)?;
    let seq_bsoe = c_esc.next_seq();
    c_esc.use_item(bsoe_obj).map_err(fail_msg)?;
    match c_esc.wait_packet(seq_bsoe, timeout, |p| {
        p.opcode == Some(0x48)
            && decode_magic_skill_use(&p.body)
                .is_ok_and(|m| m.actor_id == esc_id && m.skill_id == 2036)
    }) {
        Ok(pkt) => {
            let m = decode_magic_skill_use(&pkt.body).map_err(|e| fail_msg(format!("decode 0x48: {e}")))?;
            if m.hit_time_ms != 200 {
                issues.push(format!("bsoe_2036_hit_time_mismatch(got={},want=200)", m.hit_time_ms));
            }
        }
        Err(e) => issues.push(format!("bsoe_2036_missing_0x48:{e}")),
    }
    match c_esc.wait_packet(seq_bsoe, Duration::from_secs(4), |p| {
        p.opcode == Some(0x28)
            && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == esc_id)
    }) {
        Ok(pkt) => {
            let tp = decode_teleport_to_location(&pkt.body).map_err(|e| fail_msg(format!("decode 0x28: {e}")))?;
            if dist_2d(tp.x, tp.y, GIRAN_GK_DEST.0, GIRAN_GK_DEST.1) > 200.0 {
                issues.push(format!("bsoe_2036_dest_not_giran(got=({},{},{}))", tp.x, tp.y, tp.z));
            }
        }
        Err(e) => issues.push(format!("bsoe_2036_missing_0x28:{e}")),
    }
    let bsoe_after = read_item_amount_ro(db_path, CHAR_6, BLESSED_SOE_ID).map_err(fail_msg)?;
    if bsoe_after != bsoe_before - 1 {
        issues.push(format!("bsoe_1538_stack_mismatch({bsoe_before}->{bsoe_after})"));
    }

    // 2. Scroll of Escape (736 -> skill 2013, hitTime=20000ms, consumed immediately on start, nearest town).
    admin_teleport_and_appear(&mut c_esc, OPEN_FIELD_SPOT.0, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout)
        .map_err(fail_msg)?;
    let soe_before = read_item_amount_ro(db_path, CHAR_6, SCROLL_OF_ESCAPE_ID).map_err(fail_msg)?;
    let seq_soe = c_esc.next_seq();
    c_esc.use_item(soe_obj).map_err(fail_msg)?;
    match c_esc.wait_packet(seq_soe, timeout, |p| {
        p.opcode == Some(0x48)
            && decode_magic_skill_use(&p.body)
                .is_ok_and(|m| m.actor_id == esc_id && m.skill_id == 2013)
    }) {
        Ok(pkt) => {
            let m = decode_magic_skill_use(&pkt.body).map_err(|e| fail_msg(format!("decode 0x48: {e}")))?;
            if m.hit_time_ms != 20_000 {
                issues.push(format!("soe_2013_hit_time_mismatch(got={},want=20000)", m.hit_time_ms));
            }
        }
        Err(e) => issues.push(format!("soe_2013_missing_0x48:{e}")),
    }
    let soe_mid = read_item_amount_ro(db_path, CHAR_6, SCROLL_OF_ESCAPE_ID).map_err(fail_msg)?;
    if soe_mid != soe_before - 1 {
        issues.push(format!("soe_736_not_consumed_at_cast_start({soe_before}->{soe_mid})"));
    }
    c_esc.pump(Duration::from_secs(2));
    if c_esc.packets_from(seq_soe).any(|p| {
        p.opcode == Some(0x28)
            && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == esc_id)
    }) {
        issues.push("soe_2013_teleported_too_early_within_2s".to_string());
    }
    match c_esc.wait_packet(seq_soe, Duration::from_secs(23), |p| {
        p.opcode == Some(0x28)
            && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == esc_id)
    }) {
        Ok(pkt) => {
            let tp = decode_teleport_to_location(&pkt.body).map_err(|e| fail_msg(format!("decode 0x28: {e}")))?;
            if dist_2d(tp.x, tp.y, GIRAN_GK_DEST.0, GIRAN_GK_DEST.1) > 200.0 {
                issues.push(format!("soe_2013_dest_not_giran(got=({},{},{}))", tp.x, tp.y, tp.z));
            }
        }
        Err(e) => issues.push(format!("soe_2013_missing_0x28_after_20s:{e}")),
    }

    // 3. /unstuck (UserCommand 0xaa, id 52 -> skill 2099, hitTime=300000ms, zero items consumed).
    admin_teleport_and_appear(&mut c_esc, OPEN_FIELD_SPOT.0, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout)
        .map_err(fail_msg)?;
    let seq_unstuck = c_esc.next_seq();
    send_user_command(&mut c_esc, 52).map_err(fail_msg)?;
    match c_esc.wait_packet(seq_unstuck, timeout, |p| {
        p.opcode == Some(0x48)
            && decode_magic_skill_use(&p.body)
                .is_ok_and(|m| m.actor_id == esc_id && m.skill_id == 2099)
    }) {
        Ok(pkt) => {
            let m = decode_magic_skill_use(&pkt.body).map_err(|e| fail_msg(format!("decode 0x48: {e}")))?;
            if m.hit_time_ms != 300_000 {
                issues.push(format!("unstuck_2099_hit_time_mismatch(got={},want=300000)", m.hit_time_ms));
            }
        }
        Err(e) => issues.push(format!("unstuck_2099_missing_0x48:{e}")),
    }
    let soe_after_unstuck = read_item_amount_ro(db_path, CHAR_6, SCROLL_OF_ESCAPE_ID).map_err(fail_msg)?;
    let bsoe_after_unstuck = read_item_amount_ro(db_path, CHAR_6, BLESSED_SOE_ID).map_err(fail_msg)?;
    if soe_after_unstuck != soe_mid || bsoe_after_unstuck != bsoe_after {
        issues.push(format!("unstuck_consumed_scroll(soe:{soe_mid}->{soe_after_unstuck},bsoe:{bsoe_after}->{bsoe_after_unstuck})"));
    }
    c_esc.logout_graceful(Duration::from_secs(2));

    // 4. Dead negative control + karma PK-point recall contrast using isolated pair.
    let (mut c_ek, _) = login_or_create_char(game_port, "headless_ek", "HeadlessEscK", 0, timeout)
        .map_err(|e| fail_ev("escape killer login failed", e))?;
    let (mut c_ev, _) = login_or_create_char(game_port, "headless_ev", "HeadlessEscV", 0, timeout)
        .map_err(|e| {
            c_ek.logout_graceful(Duration::from_secs(2));
            fail_ev("escape victim login failed", e)
        })?;
    let ek_id = c_ek.actor_id().ok_or_else(|| fail_msg("missing actor_id for HeadlessEscK"))?;
    let ev_id = c_ev.actor_id().ok_or_else(|| fail_msg("missing actor_id for HeadlessEscV"))?;
    admin_set_level(&mut c_ek, 75, timeout).map_err(fail_msg)?;
    admin_full_buff(&mut c_ek, timeout).map_err(fail_msg)?;
    admin_give_adena(&mut c_ek, "HeadlessEscK", 800_000, timeout).map_err(fail_msg)?;
    let ek_wpn = admin_shop_buy(&mut c_ek, "weapon-d", 123, 1, timeout)
        .map_err(fail_msg)?
        .into_iter()
        .find(|i| i.item_id == 123)
        .map(|i| i.object_id)
        .ok_or_else(|| fail_msg("weapon 123 missing for HeadlessEscK"))?;
    c_ek.use_item(ek_wpn).map_err(fail_msg)?;
    c_ek.pump(Duration::from_millis(150));
    let ek_bsoe = admin_shop_buy(&mut c_ek, "supply-scrolls", BLESSED_SOE_ID, 1, timeout)
        .map_err(fail_msg)?
        .into_iter()
        .find(|i| i.item_id == BLESSED_SOE_ID)
        .map(|i| i.object_id)
        .ok_or_else(|| fail_msg("BSoE missing for HeadlessEscK"))?;
    admin_set_level(&mut c_ev, 1, timeout).map_err(fail_msg)?;
    admin_give_adena(&mut c_ev, "HeadlessEscV", 200_000, timeout).map_err(fail_msg)?;
    let ev_bsoe = admin_shop_buy(&mut c_ev, "supply-scrolls", BLESSED_SOE_ID, 1, timeout)
        .map_err(fail_msg)?
        .into_iter()
        .find(|i| i.item_id == BLESSED_SOE_ID)
        .map(|i| i.object_id)
        .ok_or_else(|| fail_msg("BSoE missing for HeadlessEscV"))?;

    // Kill victim WITHOUT reviving yet so we can test dead recall refusal.
    admin_teleport_and_appear(&mut c_ek, OPEN_FIELD_SPOT.0, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout).map_err(fail_msg)?;
    admin_teleport_and_appear(&mut c_ev, OPEN_FIELD_SPOT.0 + 30, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout).map_err(fail_msg)?;
    select_target(&mut c_ek, ev_id, OPEN_FIELD_SPOT.0 + 30, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout).map_err(fail_msg)?;
    let seq_kill = c_ek.next_seq();
    let seq_ev_die = c_ev.next_seq();
    let mut last_send = Instant::now() - Duration::from_secs(2);
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut killed = false;
    while Instant::now() < deadline {
        if last_send.elapsed() >= Duration::from_millis(1600) {
            c_ek.attack(ev_id, OPEN_FIELD_SPOT.0 + 30, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, true).map_err(fail_msg)?;
            last_send = Instant::now();
        }
        let _ = c_ek.poll_packet(Duration::from_millis(160));
        let _ = c_ev.poll_packet(Duration::from_millis(80));
        if c_ek.packets_from(seq_kill).chain(c_ev.packets_from(seq_ev_die)).any(|p| {
            p.opcode == Some(0x06)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == ev_id
        }) {
            killed = true;
            break;
        }
    }
    if !killed {
        let ev_hp = latest_hp_mp_for(&c_ev, ev_id, 0).0;
        let k_ops: Vec<Option<u8>> = c_ek.packets_from(seq_kill).map(|p| p.opcode).collect();
        let v_ops: Vec<Option<u8>> = c_ev.packets_from(seq_ev_die).map(|p| p.opcode).collect();
        issues.push(format!("dead_guard_setup_pk_failed(ev_hp={ev_hp:?},ev_id={ev_id},k_ops={k_ops:?},v_ops={v_ops:?})"));
    } else {
        c_ek.pump(Duration::from_millis(250));
        // Dead victim must be refused BSoE and /unstuck without consuming the scroll.
        let seq_dead_bsoe = c_ev.next_seq();
        c_ev.use_item(ev_bsoe).map_err(fail_msg)?;
        send_user_command(&mut c_ev, 52).map_err(fail_msg)?;
        c_ev.pump(Duration::from_millis(300));
        if c_ev.packets_from(seq_dead_bsoe).any(|p| {
            p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == ev_id)
        }) {
            issues.push("dead_actor_started_recall_cast".to_string());
        }
        if read_item_amount_ro(db_path, "HeadlessEscV", BLESSED_SOE_ID).map_err(fail_msg)? != 1 {
            issues.push("dead_actor_bsoe_was_consumed".to_string());
        }
        restart_point_and_appear(&mut c_ev, ev_id, 0, timeout).map_err(fail_msg)?;
        c_ev.pump(Duration::from_millis(250));

        // Chaotic killer (karma > 0) using BSoE must recall to PK point, NOT Giran town gatekeeper.
        let ek_karma = read_char_ro(db_path, "HeadlessEscK").map(|r| r.karma).unwrap_or(0);
        if ek_karma <= 0 {
            issues.push(format!("escape_killer_expected_positive_karma_got_{ek_karma}"));
        } else {
            // Wait past the killing blow's melee swing cycle so start_recall_cast isn't mid-swing.
            c_ek.pump(Duration::from_millis(1600));
            let seq_pk_bsoe = c_ek.next_seq();
            c_ek.use_item(ek_bsoe).map_err(fail_msg)?;
            match c_ek.wait_packet(seq_pk_bsoe, Duration::from_secs(4), |p| {
                p.opcode == Some(0x28)
                    && decode_teleport_to_location(&p.body).is_ok_and(|tp| tp.target_id == ek_id)
            }) {
                Ok(pkt) => {
                    let tp = decode_teleport_to_location(&pkt.body).map_err(|e| fail_msg(format!("decode 0x28: {e}")))?;
                    if dist_2d(tp.x, tp.y, GIRAN_GK_DEST.0, GIRAN_GK_DEST.1) <= 300.0 {
                        issues.push(format!("karma_bsoe_escaped_into_giran_town(got=({},{},{}))", tp.x, tp.y, tp.z));
                    }
                }
                Err(e) => {
                    let ops: Vec<Option<u8>> = c_ek.packets_from(seq_pk_bsoe).map(|p| p.opcode).collect();
                    issues.push(format!("karma_bsoe_missing_0x28:{e} (ops={ops:?})"));
                }
            }
        }
    }
    c_ev.logout_graceful(Duration::from_secs(2));
    c_ek.logout_graceful(Duration::from_secs(2));

    if !issues.is_empty() {
        return Err(fail_ev("SoE/BSoE/Unstuck execution failed", issues.join("; ")));
    }
    Ok("SoE (2013/20s), BSoE (2036/200ms), /unstuck (2099/300s), dead guard, and karma PK-point recall verified".to_string())
}

fn merge_sub_ctx(ctx: &mut OracleCtx, mut sub: OracleCtx) {
    ctx.checks.append(&mut sub.checks);
    if let Some(tail) = sub.server_log_tail {
        match &mut ctx.server_log_tail {
            Some(existing) => {
                existing.push_str("\n---\n");
                existing.push_str(&tail);
            }
            None => ctx.server_log_tail = Some(tail),
        }
    }
}

pub fn run(config: &OracleConfig) -> OracleModuleResult {
    let start = Instant::now();
    let mut ctx = OracleCtx::new(GROUP);
    ctx.set_progress(config.progress);
    let timeout = config.timeout.max(Duration::from_secs(6));

    let all_ids = [
        "c4_services_world::multisell_list_tax_enchant",
        "c4_services_world::quest_limit_16",
        "c4_services_world::quest_registry_completeness",
        "c4_services_world::quest_playthroughs_e2e",
        "c4_services_world::consumable_skill_integrity",
        "c4_services_world::skill_books_and_catalog",
        "c4_services_world::clan_hall_doors_and_catalog",
        "c4_services_world::environmental_zones_and_arenas",
        "c4_services_world::gatekeeper_teleport_execution",
        "c4_services_world::escape_soe_bsoe_unstuck",
        "c4_services_world::karma_npc_refusal",
        "c4_services_world::chat_channels_all",
        "c4_services_world::friend_list",
        "c4_services_world::block_list",
        "c4_services_world::evaluate_recommend",
        "c4_services_world::social_emotes",
        "c4_services_world::walk_run_toggle",
        "c4_services_world::shortcut_execution",
        "c4_services_world::macro_overwrite_and_cap_48",
        "c4_services_world::community_board",
        "c4_services_world::petitions_gm",
        "c4_services_world::boats_vehicles",
        "c4_services_world::item_destroy",
        "c4_services_world::weight_penalties",
        "c4_services_world::grade_penalties",
        "c4_services_world::inventory_warehouse_slot_limits",
        "c4_services_world::freight_delivery",
        "c4_services_world::castle_shop_tax_live",
        "c4_services_world::class_transfers_1_2_3",
        "c4_services_world::skill_trainer_learning",
        "c4_services_world::subclass_system",
    ];
    if !all_ids.iter().any(|id| config.matches_check(id)) {
        let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        return ctx.into_result(&[GROUP], elapsed);
    }

    let need_ms_tax = config.matches_check("c4_services_world::multisell_list_tax_enchant");
    let need_tax_live = config.matches_check("c4_services_world::castle_shop_tax_live");
    let need_eval_rec = config.matches_check("c4_services_world::evaluate_recommend");
    let need_chat_all = config.matches_check("c4_services_world::chat_channels_all");
    let need_ch_doors = config.matches_check("c4_services_world::clan_hall_doors_and_catalog");
    let need_skill_trainer = config.matches_check("c4_services_world::skill_trainer_learning");
    let need_quest_e2e = config.matches_check("c4_services_world::quest_playthroughs_e2e");
    let need_class_sub = config.matches_check("c4_services_world::class_transfers_1_2_3")
        || config.matches_check("c4_services_world::subclass_system");
    let need_main_harness = all_ids
        .iter()
        .copied()
        .filter(|&id| {
            id != "c4_services_world::castle_shop_tax_live"
                && id != "c4_services_world::multisell_list_tax_enchant"
                && id != "c4_services_world::evaluate_recommend"
                && id != "c4_services_world::chat_channels_all"
                && id != "c4_services_world::clan_hall_doors_and_catalog"
                && id != "c4_services_world::skill_trainer_learning"
                && id != "c4_services_world::quest_playthroughs_e2e"
                && id != "c4_services_world::class_transfers_1_2_3"
                && id != "c4_services_world::subclass_system"
        })
        .any(|id| config.matches_check(id));

    let shard_results: Vec<(&'static str, Result<OracleCtx, ()>)> = std::thread::scope(|s| {
        let h_main = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !need_main_harness {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-services-", false) {
                Ok(pair) => pair,
                Err(err) => {
                    record_check(&mut sub, "c4_services_world::harness_ready", GROUP, Err(fail_msg(err)));
                    return sub;
                }
            };

            let need_shared_pair = [
                "c4_services_world::quest_limit_16",
                "c4_services_world::quest_registry_completeness",
                "c4_services_world::consumable_skill_integrity",
                "c4_services_world::skill_books_and_catalog",
                "c4_services_world::karma_npc_refusal",
            ]
            .iter()
            .any(|id| config.matches_check(id));

            let db_path = harness.db_path().to_path_buf();
            if need_shared_pair {
                let mut c1 = match login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout) {
                    Ok((c, _)) => c,
                    Err(err) => {
                        record_check(&mut sub, "c4_services_world::login_char1", GROUP, Err(fail_msg(err)));
                        finalize_harness(&mut sub, harness);
                        return sub;
                    }
                };
                let mut c2 = match login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout) {
                    Ok((c, _)) => c,
                    Err(err) => {
                        record_check(&mut sub, "c4_services_world::login_char2", GROUP, Err(fail_msg(err)));
                        c1.close_now();
                        finalize_harness(&mut sub, harness);
                        return sub;
                    }
                };

                // Give starter adena and equip a weapon for PK/arena checks.
                let _ = admin_give_adena(&mut c1, CHAR_1, 500_000, timeout); // best-effort setup; individual checks fail cleanly if lacking
                if let Ok(items) = admin_shop_buy(&mut c1, "weapon-none", 1, 1, timeout)
                    && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
                {
                    let _ = c1.use_item(wpn.object_id); // best-effort equip starter weapon
                    c1.pump(Duration::from_millis(120));
                }

                // Run non-PK checks first while c1 has karma == 0.
                if config.matches_check("c4_services_world::quest_limit_16") {
                    let r_4_3 = check_4_3_quest_limit_16(&mut c1, timeout);
                    record_check(&mut sub, "c4_services_world::quest_limit_16", GROUP, r_4_3);
                }
                if config.matches_check("c4_services_world::quest_registry_completeness") {
                    let r_4_4 = check_4_4_quest_registry_completeness(game_port, &mut c1, &db_path, &config.data_dir, timeout);
                    record_check(&mut sub, "c4_services_world::quest_registry_completeness", GROUP, r_4_4);
                }
                if config.matches_check("c4_services_world::consumable_skill_integrity") {
                    let r_4_12 = check_4_12_consumable_skill_integrity(game_port, &mut c1, &mut c2, &db_path, &config.data_dir, timeout);
                    record_check(&mut sub, "c4_services_world::consumable_skill_integrity", GROUP, r_4_12);
                }
                if config.matches_check("c4_services_world::skill_books_and_catalog") {
                    let r_4_13 = check_4_13_skill_books_and_catalog(game_port, &mut c1, &db_path, &config.data_dir, timeout);
                    record_check(&mut sub, "c4_services_world::skill_books_and_catalog", GROUP, r_4_13);
                }
                c1.logout_graceful(Duration::from_secs(3));
                c2.logout_graceful(Duration::from_secs(3));
            }

            // Isolated D9 checks use dedicated synthetic accounts so they never taint c1/c2 or each other.
            if config.matches_check("c4_services_world::walk_run_toggle") {
                let r = check_d9_walk_run_toggle(game_port, timeout);
                record_check(&mut sub, "c4_services_world::walk_run_toggle", GROUP, r);
            }
            if config.matches_check("c4_services_world::social_emotes") {
                let r = check_d9_social_emotes(game_port, timeout);
                record_check(&mut sub, "c4_services_world::social_emotes", GROUP, r);
            }
            if config.matches_check("c4_services_world::block_list") {
                let r = check_d9_block_list(game_port, timeout);
                record_check(&mut sub, "c4_services_world::block_list", GROUP, r);
            }
            if config.matches_check("c4_services_world::friend_list") {
                let r = check_d9_friend_list(game_port, timeout);
                record_check(&mut sub, "c4_services_world::friend_list", GROUP, r);
            }
            if config.matches_check("c4_services_world::shortcut_execution") {
                let r = check_d9_shortcut_execution(game_port, timeout);
                record_check(&mut sub, "c4_services_world::shortcut_execution", GROUP, r);
            }
            if config.matches_check("c4_services_world::macro_overwrite_and_cap_48") {
                let r = check_d9_macro_overwrite_and_cap_48(game_port, timeout);
                record_check(&mut sub, "c4_services_world::macro_overwrite_and_cap_48", GROUP, r);
            }
            if config.matches_check("c4_services_world::community_board") {
                let r = check_d9_community_board(game_port, timeout);
                record_check(&mut sub, "c4_services_world::community_board", GROUP, r);
            }
            if config.matches_check("c4_services_world::petitions_gm") {
                let r = check_d9_petitions_gm(game_port, timeout);
                record_check(&mut sub, "c4_services_world::petitions_gm", GROUP, r);
            }
            if config.matches_check("c4_services_world::boats_vehicles") {
                let r = check_d4_boats_vehicles(game_port, &db_path, timeout);
                record_check(&mut sub, "c4_services_world::boats_vehicles", GROUP, r);
            }
            // Isolated D1 economy/stat checks use dedicated synthetic accounts (zero SQL writes).
            if config.matches_check("c4_services_world::item_destroy") {
                let r = check_d1_item_destroy(game_port, &db_path, timeout);
                record_check(&mut sub, "c4_services_world::item_destroy", GROUP, r);
            }
            if config.matches_check("c4_services_world::weight_penalties") {
                let r = check_d1_weight_penalties(game_port, timeout);
                record_check(&mut sub, "c4_services_world::weight_penalties", GROUP, r);
            }
            if config.matches_check("c4_services_world::grade_penalties") {
                let r = check_d1_grade_penalties(game_port, timeout);
                record_check(&mut sub, "c4_services_world::grade_penalties", GROUP, r);
            }
            if config.matches_check("c4_services_world::inventory_warehouse_slot_limits") {
                let r = check_d1_inventory_warehouse_slot_limits(game_port, &db_path, timeout);
                record_check(
                    &mut sub,
                    "c4_services_world::inventory_warehouse_slot_limits",
                    GROUP,
                    r,
                );
            }
            if config.matches_check("c4_services_world::freight_delivery") {
                let r = check_d1_freight_delivery(game_port, &db_path, timeout);
                record_check(&mut sub, "c4_services_world::freight_delivery", GROUP, r);
            }
            // Arena check runs on isolated characters and never taints c1/c2.
            if config.matches_check("c4_services_world::environmental_zones_and_arenas") {
                let r_4_17 = check_4_17_environmental_zones_and_arenas(game_port, &db_path, &config.data_dir, timeout);
                record_check(&mut sub, "c4_services_world::environmental_zones_and_arenas", GROUP, r_4_17);
            }
            if config.matches_check("c4_services_world::gatekeeper_teleport_execution") {
                let r_4_18 = check_4_18_gatekeeper_teleport_execution(game_port, &db_path, timeout);
                record_check(&mut sub, "c4_services_world::gatekeeper_teleport_execution", GROUP, r_4_18);
            }
            if config.matches_check("c4_services_world::escape_soe_bsoe_unstuck") {
                let r_4_19 = check_4_19_escape_soe_bsoe_unstuck(game_port, &db_path, timeout);
                record_check(&mut sub, "c4_services_world::escape_soe_bsoe_unstuck", GROUP, r_4_19);
            }
            // Run karma refusal on a dedicated fresh karma==0 pair (c5/c6) so full-module
            // execution is isolated from c1's arena/PK state in check_4_17.
            if config.matches_check("c4_services_world::karma_npc_refusal") {
                let r_4_1 = match (
                    login_or_create_char(game_port, ACCOUNT_5, CHAR_5, 0, timeout),
                    login_or_create_char(game_port, ACCOUNT_6, CHAR_6, 0, timeout),
                ) {
                    (Ok((mut c5, _)), Ok((mut c6, _))) => {
                        let _ = admin_give_adena(&mut c5, CHAR_5, 500_000, timeout);
                        let res = check_4_1_karma_npc_refusal(&mut c5, CHAR_5, &mut c6, CHAR_6, &db_path, timeout);
                        c5.logout_graceful(Duration::from_secs(3));
                        c6.logout_graceful(Duration::from_secs(3));
                        res
                    }
                    (Err(e), _) => Err(fail_ev("karma_npc_refusal login CHAR_5 failed", e)),
                    (Ok((mut c5, _)), Err(e)) => {
                        c5.close_now();
                        Err(fail_ev("karma_npc_refusal login CHAR_6 failed", e))
                    }
                };
                record_check(&mut sub, "c4_services_world::karma_npc_refusal", GROUP, r_4_1);
            }

            finalize_harness(&mut sub, harness);
            sub
        });

        let h_quest_e2e = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !need_quest_e2e {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-quest-e2e-", false) {
                Ok(pair) => pair,
                Err(err) => {
                    record_check(&mut sub, "c4_services_world::quest_playthroughs_e2e", GROUP, Err(fail_msg(err)));
                    return sub;
                }
            };
            let db_path = harness.db_path().to_path_buf();
            let r_d6 = check_d6_quest_playthroughs_e2e(game_port, &db_path, timeout);
            record_check(&mut sub, "c4_services_world::quest_playthroughs_e2e", GROUP, r_d6);
            finalize_harness(&mut sub, harness);
            sub
        });

        let h_class_sub = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if !need_class_sub {
                return sub;
            }
            let _slot = config.acquire_server_slot();
            let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-class-sub-", false) {
                Ok(pair) => pair,
                Err(err) => {
                    for id in [
                        "c4_services_world::class_transfers_1_2_3",
                        "c4_services_world::subclass_system",
                    ] {
                        if config.matches_check(id) {
                            record_check(&mut sub, id, GROUP, Err(fail_msg(err.clone())));
                        }
                    }
                    return sub;
                }
            };
            let db_path = harness.db_path().to_path_buf();
            if config.matches_check("c4_services_world::class_transfers_1_2_3") {
                let r = check_d6_class_transfers_1_2_3(game_port, &db_path, &config.data_dir, timeout);
                record_check(&mut sub, "c4_services_world::class_transfers_1_2_3", GROUP, r);
            }
            if config.matches_check("c4_services_world::subclass_system") {
                let r = check_d6_subclass_system(game_port, &db_path, timeout);
                record_check(&mut sub, "c4_services_world::subclass_system", GROUP, r);
            }
            finalize_harness(&mut sub, harness);
            sub
        });

        let h_ms_tax = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if need_ms_tax {
                let _slot = config.acquire_server_slot();
                let r = check_4_2_multisell_list_tax_enchant(config, &mut sub, timeout);
                record_check(&mut sub, "c4_services_world::multisell_list_tax_enchant", GROUP, r);
            }
            sub
        });

        let h_tax_live = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if need_tax_live {
                let _slot = config.acquire_server_slot();
                let r = check_d1_castle_shop_tax_live(config, &mut sub, timeout);
                record_check(&mut sub, "c4_services_world::castle_shop_tax_live", GROUP, r);
            }
            sub
        });

        let h_eval_rec = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if need_eval_rec {
                let _slot = config.acquire_server_slot();
                let r = check_d9_evaluate_recommend(config, timeout);
                record_check(&mut sub, "c4_services_world::evaluate_recommend", GROUP, r);
            }
            sub
        });

        let h_chat_all = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if need_chat_all {
                let _slot = config.acquire_server_slot();
                let r = check_d9_chat_channels_all(config, timeout);
                record_check(&mut sub, "c4_services_world::chat_channels_all", GROUP, r);
            }
            sub
        });

        let h_ch_doors = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if need_ch_doors {
                let _slot = config.acquire_server_slot();
                let r = check_4_16_clan_hall_doors_and_catalog(config, timeout);
                record_check(&mut sub, "c4_services_world::clan_hall_doors_and_catalog", GROUP, r);
            }
            sub
        });

        let h_skill_trainer = s.spawn(|| -> OracleCtx {
            let mut sub = OracleCtx::new(GROUP);
            sub.set_progress(config.progress);
            if need_skill_trainer {
                let _slot = config.acquire_server_slot();
                let r = check_d6_skill_trainer_learning(config, timeout, &mut sub);
                record_check(&mut sub, "c4_services_world::skill_trainer_learning", GROUP, r);
            }
            sub
        });

        vec![
            ("main_services_shard", h_main.join().map_err(|_| ())),
            ("quest_playthroughs_e2e", h_quest_e2e.join().map_err(|_| ())),
            ("class_transfers_and_subclass", h_class_sub.join().map_err(|_| ())),
            ("multisell_list_tax_enchant", h_ms_tax.join().map_err(|_| ())),
            ("castle_shop_tax_live", h_tax_live.join().map_err(|_| ())),
            ("evaluate_recommend", h_eval_rec.join().map_err(|_| ())),
            ("chat_channels_all", h_chat_all.join().map_err(|_| ())),
            ("clan_hall_doors_and_catalog", h_ch_doors.join().map_err(|_| ())),
            ("skill_trainer_learning", h_skill_trainer.join().map_err(|_| ())),
        ]
    });

    for (label, res) in shard_results {
        match res {
            Ok(sub) => merge_sub_ctx(&mut ctx, sub),
            Err(()) => record_check(
                &mut ctx,
                &format!("c4_services_world::{label}_panicked"),
                GROUP,
                Err(fail_msg(format!("c4_services_world shard `{label}` panicked unexpectedly"))),
            ),
        }
    }

    let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    ctx.into_result(&[GROUP], elapsed)
}

fn check_d9_walk_run_toggle(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut a, ui0) = login_or_create_char(game_port, "headless_wr1", "HeadlessWrOne", 0, timeout)
        .map_err(fail_msg)?;
    let (mut b, _) = login_or_create_char(game_port, "headless_wr2", "HeadlessWrTwo", 0, timeout)
        .map_err(|e| {
            a.logout_graceful(Duration::from_secs(2));
            fail_msg(e)
        })?;
    let res = (|| -> Result<String, (String, Option<String>)> {
        let a_id = ui0.actor_id;
        admin_teleport_and_appear(&mut a, OPEN_FIELD_SPOT.0, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout)
            .map_err(fail_msg)?;
        admin_teleport_and_appear(&mut b, OPEN_FIELD_SPOT.0 + 40, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout)
            .map_err(fail_msg)?;
        b.pump(Duration::from_millis(200));

        if ui0.run_spd <= ui0.walk_spd || ui0.walk_spd <= 0 {
            return Err(fail_ev(
                "invalid base run/walk speed in UserInfo",
                format!("run_spd={}, walk_spd={}", ui0.run_spd, ui0.walk_spd),
            ));
        }

        // Toggle to walking.
        let sa = a.next_seq();
        let sb = b.next_seq();
        a.action_use(0x01, false, false).map_err(fail_msg)?;
        let wr_a = a
            .wait_packet(sa, timeout, |p| {
                p.opcode == Some(0x2e)
                    && decode_walk_and_run(&p.body).is_ok_and(|(oid, _)| oid == a_id)
            })
            .map_err(|e| fail_ev("self did not receive WalkAndRun(0x2e) on walk toggle", e))?;
        let (_, mode_a) = decode_walk_and_run(&wr_a.body).map_err(|e| fail_msg(format!("{e}")))?;
        let wr_b = b
            .wait_packet(sb, timeout, |p| {
                p.opcode == Some(0x2e)
                    && decode_walk_and_run(&p.body).is_ok_and(|(oid, _)| oid == a_id)
            })
            .map_err(|e| fail_ev("viewer did not receive WalkAndRun(0x2e) on walk toggle", e))?;
        let (_, mode_b) = decode_walk_and_run(&wr_b.body).map_err(|e| fail_msg(format!("{e}")))?;
        let ci_walk = b
            .wait_packet(sb, timeout, |p| {
                p.opcode == Some(0x03)
                    && decode_char_info(&p.body).is_ok_and(|ci| ci.actor_id == a_id)
            })
            .map_err(|e| fail_ev("viewer did not receive CharInfo on walk toggle", e))?;
        let ci_walk_dec = decode_char_info(&ci_walk.body).map_err(|e| fail_msg(format!("{e}")))?;
        if mode_a != 0 || mode_b != 0 || ci_walk_dec.running != 0 {
            return Err(fail_ev(
                "walk toggle wire state mismatch",
                format!("mode_a={mode_a}, mode_b={mode_b}, char_info.running={}", ci_walk_dec.running),
            ));
        }

        // Measure actual walk displacement over 1200ms using out-of-tolerance StopMove -> authoritative server pos.
        let (x0, y0, z0) = OPEN_FIELD_SPOT;
        let sm_seq = a.next_seq();
        a.move_to(x0 + 1500, y0, z0, x0, y0, z0).map_err(fail_msg)?;
        let _ = a
            .wait_packet(sm_seq, timeout, |p| {
                p.opcode == Some(0x01)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == a_id
            })
            .map_err(|e| fail_ev("walk MoveToLocation(0x01) missing", e))?;
        let t_walk = Instant::now();
        std::thread::sleep(Duration::from_millis(1200));
        let stop_seq = a.next_seq();
        a.stop_move(x0 + 5000, y0, z0, 0).map_err(fail_msg)?;
        let stop_w = a
            .wait_packet(stop_seq, timeout, |p| {
                p.opcode == Some(0x47)
                    && decode_stop_move_loc(&p.body).is_ok_and(|(oid, ..)| oid == a_id)
            })
            .map_err(|e| fail_ev("walk StopMove(0x47) missing", e))?;
        let walk_ms = t_walk.elapsed().as_secs_f64() * 1000.0;
        let (_, wx1, wy1, wz1) = decode_stop_move_loc(&stop_w.body).map_err(|e| fail_msg(format!("{e}")))?;
        let walk_dist = (f64::from(wx1 - x0)).hypot(f64::from(wy1 - y0));
        let walk_rate = walk_dist / (walk_ms / 1000.0);

        // Toggle back to running.
        let sa = a.next_seq();
        let sb = b.next_seq();
        a.action_use(0x01, false, false).map_err(fail_msg)?;
        let rr_a = a
            .wait_packet(sa, timeout, |p| {
                p.opcode == Some(0x2e)
                    && decode_walk_and_run(&p.body).is_ok_and(|(oid, _)| oid == a_id)
            })
            .map_err(|e| fail_ev("self did not receive WalkAndRun(0x2e) on run toggle", e))?;
        let (_, rmode_a) = decode_walk_and_run(&rr_a.body).map_err(|e| fail_msg(format!("{e}")))?;
        let ci_run = b
            .wait_packet(sb, timeout, |p| {
                p.opcode == Some(0x03)
                    && decode_char_info(&p.body).is_ok_and(|ci| ci.actor_id == a_id)
            })
            .map_err(|e| fail_ev("viewer did not receive CharInfo on run toggle", e))?;
        let ci_run_dec = decode_char_info(&ci_run.body).map_err(|e| fail_msg(format!("{e}")))?;
        if rmode_a != 1 || ci_run_dec.running != 1 {
            return Err(fail_ev(
                "run toggle wire state mismatch",
                format!("mode_a={rmode_a}, char_info.running={}", ci_run_dec.running),
            ));
        }

        // Measure actual run displacement over the same 1200ms.
        let rm_seq = a.next_seq();
        a.move_to(wx1 + 1500, wy1, wz1, wx1, wy1, wz1).map_err(fail_msg)?;
        let _ = a
            .wait_packet(rm_seq, timeout, |p| {
                p.opcode == Some(0x01)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == a_id
            })
            .map_err(|e| fail_ev("run MoveToLocation(0x01) missing", e))?;
        let t_run = Instant::now();
        std::thread::sleep(Duration::from_millis(1200));
        let rstop_seq = a.next_seq();
        a.stop_move(wx1 + 5000, wy1, wz1, 0).map_err(fail_msg)?;
        let stop_r = a
            .wait_packet(rstop_seq, timeout, |p| {
                p.opcode == Some(0x47)
                    && decode_stop_move_loc(&p.body).is_ok_and(|(oid, ..)| oid == a_id)
            })
            .map_err(|e| fail_ev("run StopMove(0x47) missing", e))?;
        let run_ms = t_run.elapsed().as_secs_f64() * 1000.0;
        let (_, rx1, ry1, rz1) = decode_stop_move_loc(&stop_r.body).map_err(|e| fail_msg(format!("{e}")))?;
        let run_dist = (f64::from(rx1 - wx1)).hypot(f64::from(ry1 - wy1));
        let run_rate = run_dist / (run_ms / 1000.0);
        if walk_dist <= 5.0 || run_rate <= walk_rate * 1.15 {
            return Err(fail_ev(
                "walk/run live speed delta too small or inverted",
                format!(
                    "walk_dist={walk_dist:.1} ({walk_ms:.0}ms, {walk_rate:.1}u/s), run_dist={run_dist:.1} ({run_ms:.0}ms, {run_rate:.1}u/s), walk_spd={}, run_spd={}, wx1={wx1}, rx1={rx1}",
                    ui0.walk_spd, ui0.run_spd
                ),
            ));
        }

        // Mid-leg toggle emits WalkAndRun(0) cleanly while moving.
        let mm_seq = a.next_seq();
        a.move_to(rx1 - 800, ry1, rz1, rx1, ry1, rz1).map_err(fail_msg)?;
        let _ = a
            .wait_packet(mm_seq, timeout, |p| {
                p.opcode == Some(0x01)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == a_id
            })
            .map_err(|e| fail_ev("mid-leg MoveToLocation(0x01) missing", e))?;
        let mid_seq = a.next_seq();
        a.action_use(0x01, false, false).map_err(fail_msg)?;
        let mid_wr = a
            .wait_packet(mid_seq, timeout, |p| {
                p.opcode == Some(0x2e)
                    && decode_walk_and_run(&p.body).is_ok_and(|(oid, m)| oid == a_id && m == 0)
            })
            .map_err(|e| fail_ev("mid-leg walk toggle WalkAndRun(0) missing", e))?;
        let _ = mid_wr;
        a.stop_move(rx1 + 5000, ry1, rz1, 0).map_err(fail_msg)?;
        a.action_use(0x01, false, false).map_err(fail_msg)?;
        a.pump(Duration::from_millis(120));

        Ok(format!(
            "walk/run toggle broadcast + CharInfo.running + speed delta verified (walk={walk_dist:.1}u vs run={run_dist:.1}u)"
        ))
    })();
    a.logout_graceful(Duration::from_secs(2));
    b.logout_graceful(Duration::from_secs(2));
    res
}

fn check_d9_social_emotes(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut a, ui0) = login_or_create_char(game_port, "headless_se1", "HeadlessSeOne", 10, timeout)
        .map_err(fail_msg)?;
    let (mut b, _) = login_or_create_char(game_port, "headless_se2", "HeadlessSeTwo", 0, timeout)
        .map_err(|e| {
            a.logout_graceful(Duration::from_secs(2));
            fail_msg(e)
        })?;
    let res = (|| -> Result<String, (String, Option<String>)> {
        let a_id = ui0.actor_id;
        admin_teleport_and_appear(&mut a, OPEN_FIELD_SPOT.0, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout)
            .map_err(fail_msg)?;
        admin_teleport_and_appear(&mut b, OPEN_FIELD_SPOT.0 + 40, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout)
            .map_err(fail_msg)?;
        b.pump(Duration::from_millis(200));

        // 1. Positive control: standing valid emote (12) broadcasts to self and viewer.
        let sa = a.next_seq();
        let sb = b.next_seq();
        a.social_action(12).map_err(fail_msg)?;
        let p_a = a
            .wait_packet(sa, timeout, |p| {
                p.opcode == Some(0x2d)
                    && decode_social_action(&p.body)
                        .is_ok_and(|s| s.object_id == a_id && s.action_id == 12)
            })
            .map_err(|e| fail_ev("self missing SocialAction(0x2d, 12)", e))?;
        let p_b = b
            .wait_packet(sb, timeout, |p| {
                p.opcode == Some(0x2d)
                    && decode_social_action(&p.body)
                        .is_ok_and(|s| s.object_id == a_id && s.action_id == 12)
            })
            .map_err(|e| fail_ev("viewer missing SocialAction(0x2d, 12)", e))?;
        let _ = (p_a, p_b);

        // 2. Invalid action IDs rejected with ActionFailed and zero broadcast.
        for bad in [-1, 0, 1, 15, 99] {
            let sa = a.next_seq();
            let sb = b.next_seq();
            a.social_action(bad).map_err(fail_msg)?;
            let _ = a
                .wait_packet(sa, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev(format!("invalid SocialAction({bad}) missing ActionFailed"), e))?;
            b.pump(Duration::from_millis(120));
            if a.packets_from(sa).chain(b.packets_from(sb)).any(|p| p.opcode == Some(0x2d)) {
                return Err(fail_ev(
                    "invalid SocialAction unexpectedly broadcast 0x2d",
                    format!("action_id={bad}"),
                ));
            }
        }

        // 3. Seated posture restriction.
        let sit_seq = a.next_seq();
        a.change_wait_type(0).map_err(fail_msg)?;
        let _ = a
            .wait_packet(sit_seq, timeout, |p| p.opcode == Some(0x2f))
            .map_err(|e| fail_ev("sit ChangeWaitType(0x2f) missing", e))?;
        let sa = a.next_seq();
        let sb = b.next_seq();
        a.social_action(12).map_err(fail_msg)?;
        let _ = a
            .wait_packet(sa, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("seated SocialAction(12) missing ActionFailed", e))?;
        b.pump(Duration::from_millis(120));
        if a.packets_from(sa).chain(b.packets_from(sb)).any(|p| p.opcode == Some(0x2d)) {
            return Err(fail_msg("seated SocialAction unexpectedly broadcast 0x2d"));
        }
        let stand_seq = a.next_seq();
        a.change_wait_type(1).map_err(fail_msg)?;
        let _ = a
            .wait_packet(stand_seq, timeout, |p| p.opcode == Some(0x2f))
            .map_err(|e| fail_ev("stand ChangeWaitType(0x2f) missing", e))?;
        a.pump(Duration::from_millis(100));

        // 4. Moving restriction.
        let (x0, y0, z0) = OPEN_FIELD_SPOT;
        let mv_seq = a.next_seq();
        a.move_to(x0 + 900, y0, z0, x0, y0, z0).map_err(fail_msg)?;
        let _ = a
            .wait_packet(mv_seq, timeout, |p| {
                p.opcode == Some(0x01)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == a_id
            })
            .map_err(|e| fail_ev("MoveToLocation(0x01) missing before moving emote guard", e))?;
        let sa = a.next_seq();
        let sb = b.next_seq();
        a.social_action(12).map_err(fail_msg)?;
        a.pump(Duration::from_millis(150));
        b.pump(Duration::from_millis(150));
        if a.packets_from(sa).chain(b.packets_from(sb)).any(|p| p.opcode == Some(0x2d)) {
            return Err(fail_msg("moving SocialAction unexpectedly broadcast 0x2d"));
        }
        let stop_seq = a.next_seq();
        a.stop_move(x0 + 5000, y0, z0, 0).map_err(fail_msg)?;
        let _ = a.wait_packet(stop_seq, timeout, |p| {
            p.opcode == Some(0x47)
                && decode_stop_move_loc(&p.body).is_ok_and(|(oid, ..)| oid == a_id)
        });
        a.pump(Duration::from_millis(120));

        // 5. Combat/cast restriction: cast Wind Strike (1177) or Self Heal (1216) on self.
        let cast_seq = a.next_seq();
        a.skill_use(1216, false, false).map_err(fail_msg)?;
        let _ = a
            .wait_packet(cast_seq, timeout, |p| p.opcode == Some(0x48))
            .map_err(|e| fail_ev("Self Heal cast(0x48) did not start for busy emote guard", e))?;
        let sa = a.next_seq();
        let sb = b.next_seq();
        a.social_action(12).map_err(fail_msg)?;
        a.pump(Duration::from_millis(150));
        b.pump(Duration::from_millis(150));
        if a.packets_from(sa).chain(b.packets_from(sb)).any(|p| p.opcode == Some(0x2d)) {
            return Err(fail_msg("mid-cast SocialAction unexpectedly broadcast 0x2d"));
        }

        Ok("SocialAction(0x1b) standing broadcast + invalid/seated/moving/mid-cast guards verified".to_string())
    })();
    a.logout_graceful(Duration::from_secs(2));
    b.logout_graceful(Duration::from_secs(2));
    res
}

fn check_d9_block_list(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut a, ui_a) = login_or_create_char(game_port, "headless_bl1", "HeadlessBlOne", 0, timeout)
        .map_err(fail_msg)?;
    let (mut b, ui_b) = login_or_create_char(game_port, "headless_bl2", "HeadlessBlTwo", 0, timeout)
        .map_err(|e| {
            a.logout_graceful(Duration::from_secs(2));
            fail_msg(e)
        })?;
    let (mut c, _ui_c) = login_or_create_char(game_port, "headless_bl3", "HeadlessBlThree", 0, timeout)
        .map_err(|e| {
            a.logout_graceful(Duration::from_secs(2));
            b.logout_graceful(Duration::from_secs(2));
            fail_msg(e)
        })?;
    let mut a_slot = Some(a);
    let res = (|| -> Result<String, (String, Option<String>)> {
        let a = a_slot.as_mut().ok_or_else(|| fail_msg("missing client a"))?;
        let a_id = ui_a.actor_id;
        admin_teleport_and_appear(a, OPEN_FIELD_SPOT.0, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout)
            .map_err(fail_msg)?;
        admin_teleport_and_appear(&mut b, OPEN_FIELD_SPOT.0 + 40, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout)
            .map_err(fail_msg)?;
        admin_teleport_and_appear(&mut c, OPEN_FIELD_SPOT.0 - 40, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout)
            .map_err(fail_msg)?;
        a.pump(Duration::from_millis(200));

        // Negative guards: self-block, unknown name, malformed action code.
        let wait_sysmsg = |cli: &mut C4WireClient, seq: u64, msg_id: i32, label: &str| -> Result<(), (String, Option<String>)> {
            let pkt = cli
                .wait_packet(seq, timeout, |p| {
                    p.opcode == Some(0x64)
                        && decode_system_message(&p.body).is_ok_and(|m| m.message_id == msg_id)
                })
                .map_err(|e| fail_ev(format!("{label}: missing SystemMessage({msg_id})"), e))?;
            let _ = pkt;
            Ok(())
        };
        let assert_no_snoop_d5 = |cli: &C4WireClient, label: &str| -> Result<(), (String, Option<String>)> {
            if cli.packet_log().iter().any(|p| p.opcode == Some(0xd5)) {
                return Err(fail_msg(format!("{label}: unexpected 0xd5 (Snoop collision) packet")));
            }
            Ok(())
        };

        for (kind, name) in [(0, Some("HeadlessBlOne")), (0, Some("NoSuchBlock999"))] {
            let s = a.next_seq();
            a.request_block(kind, name).map_err(fail_msg)?;
            let _ = a
                .wait_packet(s, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev(format!("invalid RequestBlock({kind}, {name:?}) missing ActionFailed"), e))?;
            wait_sysmsg(a, s, 615, "invalid block")?;
        }
        let s = a.next_seq();
        a.request_block(99, None).map_err(fail_msg)?;
        let _ = a
            .wait_packet(s, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("malformed RequestBlock(99) missing ActionFailed", e))?;

        // Block b -> SystemMessage(617) + IgnoreList(613, 614, 490), zero 0xd5 packets.
        let s = a.next_seq();
        a.request_block(0, Some("HeadlessBlTwo")).map_err(fail_msg)?;
        wait_sysmsg(a, s, 617, "block added")?;
        let ls = a.next_seq();
        a.request_block(2, None).map_err(fail_msg)?;
        wait_sysmsg(a, ls, 613, "ignore list header")?;
        let line_pkt = a
            .wait_packet(ls, timeout, |p| {
                p.opcode == Some(0x64)
                    && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 614)
            })
            .map_err(|e| fail_ev("ignore list missing entry SystemMessage(614)", e))?;
        let line_sm = decode_system_message(&line_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if !line_sm
            .params
            .iter()
            .any(|param| matches!(param, SysMsgParam::Text(name) if name == "HeadlessBlTwo"))
        {
            return Err(fail_ev("ignore list entry missing HeadlessBlTwo", format!("{line_sm:?}")));
        }
        wait_sysmsg(a, ls, 490, "ignore list footer")?;
        assert_no_snoop_d5(a, "after block")?;

        // Duplicate block rejected with ActionFailed + SystemMessage(615).
        let s = a.next_seq();
        a.request_block(0, Some("HeadlessBlTwo")).map_err(fail_msg)?;
        let _ = a
            .wait_packet(s, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("duplicate block missing ActionFailed", e))?;
        wait_sysmsg(a, s, 615, "duplicate block")?;

        // Whisper, party invite, trade request, and public chat (All/Shout/Trade) must be suppressed.
        let assert_suppressed = |sender: &mut C4WireClient, target: &mut C4WireClient, expect_msg_id: i32, tag: &str, label: &str| -> Result<(), (String, Option<String>)> {
            let ts = target.next_seq();
            let ss = sender.next_seq();
            sender.say("blocked tell", 2, Some("HeadlessBlOne")).map_err(fail_msg)?;
            let _ = sender
                .wait_packet(ss, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev(format!("{label}: whisper not rejected"), e))?;
            let _ = sender
                .wait_packet(ss, timeout, |p| {
                    p.opcode == Some(0x64)
                        && decode_system_message(&p.body).is_ok_and(|m| m.message_id == expect_msg_id)
                })
                .map_err(|e| fail_ev(format!("{label}: whisper missing SystemMessage({expect_msg_id})"), e))?;
            let ss = sender.next_seq();
            sender.ask_for_team_up("HeadlessBlOne", 0).map_err(fail_msg)?;
            let _ = sender
                .wait_packet(ss, timeout, |p| {
                    p.opcode == Some(0x3a)
                        && decode_join_party(&p.body).is_ok_and(|jp| jp.response == 0)
                })
                .map_err(|e| fail_ev(format!("{label}: party invite missing JoinParty(0)"), e))?;
            let _ = sender
                .wait_packet(ss, timeout, |p| {
                    p.opcode == Some(0x64)
                        && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 152)
                })
                .map_err(|e| fail_ev(format!("{label}: party invite missing SystemMessage(152)"), e))?;
            let ss = sender.next_seq();
            sender.trade_request(a_id).map_err(fail_msg)?;
            let _ = sender
                .wait_packet(ss, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev(format!("{label}: trade request not rejected"), e))?;
            for kind in [0, 1, 8] {
                let text = format!("{tag}-pub-{kind}");
                let ss = sender.next_seq();
                sender.say(&text, kind, None).map_err(fail_msg)?;
                let _ = sender
                    .wait_packet(ss, timeout, |p| {
                        p.opcode == Some(0x4a)
                            && decode_speak(&p.body).is_ok_and(|sp| sp.kind == kind && sp.text == text)
                    })
                    .map_err(|e| fail_ev(format!("{label}: speaker missing own echo for kind {kind}"), e))?;
            }
            target.pump(Duration::from_millis(180));
            if target
                .packets_from(ts)
                .any(|p| matches!(p.opcode, Some(0x4a) | Some(0x39) | Some(0x5e)))
            {
                return Err(fail_msg(format!("{label}: blocked spam leaked to target")));
            }
            Ok(())
        };
        assert_suppressed(&mut b, a, 619, "ind", "individual block")?;

        // Relog persistence check.
        a_slot
            .take()
            .ok_or_else(|| fail_msg("missing client a before relog"))?
            .logout_graceful(Duration::from_secs(2));
        let (mut a2, _) = login_or_create_char(game_port, "headless_bl1", "HeadlessBlOne", 0, timeout)
            .map_err(fail_msg)?;
        admin_teleport_and_appear(&mut a2, OPEN_FIELD_SPOT.0, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout)
            .map_err(fail_msg)?;
        let ls = a2.next_seq();
        a2.request_block(2, None).map_err(fail_msg)?;
        wait_sysmsg(&mut a2, ls, 613, "relog ignore list header")?;
        let l_pkt = a2
            .wait_packet(ls, timeout, |p| {
                p.opcode == Some(0x64)
                    && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 614)
            })
            .map_err(|e| fail_ev("block did not persist across relog", e))?;
        let l_sm = decode_system_message(&l_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if !l_sm
            .params
            .iter()
            .any(|param| matches!(param, SysMsgParam::Text(name) if name == "HeadlessBlTwo"))
        {
            a_slot = Some(a2);
            return Err(fail_ev("block did not persist HeadlessBlTwo across relog", format!("{l_sm:?}")));
        }
        wait_sysmsg(&mut a2, ls, 490, "relog ignore list footer")?;
        assert_no_snoop_d5(&a2, "after relog")?;
        // Reset b's flood window before verifying suppression after relog + delivery after unblock.
        std::thread::sleep(Duration::from_millis(2100));
        assert_suppressed(&mut b, &mut a2, 619, "relog", "after relog")?;

        // Unblock b -> SystemMessage(618), empty IgnoreList (613 -> 490 with no 614), duplicate fails with 616.
        let us = a2.next_seq();
        a2.request_block(1, Some("HeadlessBlTwo")).map_err(fail_msg)?;
        wait_sysmsg(&mut a2, us, 618, "unblock removed")?;
        let ls = a2.next_seq();
        a2.request_block(2, None).map_err(fail_msg)?;
        wait_sysmsg(&mut a2, ls, 613, "empty ignore list header")?;
        wait_sysmsg(&mut a2, ls, 490, "empty ignore list footer")?;
        if a2.packets_from(ls).any(|p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 614)
        }) {
            a_slot = Some(a2);
            return Err(fail_msg("ignore list non-empty after unblock"));
        }
        let us = a2.next_seq();
        a2.request_block(1, Some("HeadlessBlTwo")).map_err(fail_msg)?;
        let _ = a2
            .wait_packet(us, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("duplicate unblock missing ActionFailed", e))?;
        wait_sysmsg(&mut a2, us, 616, "duplicate unblock")?;
        assert_no_snoop_d5(&a2, "after unblock")?;

        // Reset b's flood window so whisper + All/Shout/Trade positive controls never hit flood guard.
        std::thread::sleep(Duration::from_millis(2100));
        let ta = a2.next_seq();
        b.say("unblocked tell", 2, Some("HeadlessBlOne")).map_err(fail_msg)?;
        let tell = a2
            .wait_packet(ta, timeout, |p| p.opcode == Some(0x4a))
            .map_err(|e| fail_ev("unblocked whisper failed", e))?;
        let sp = decode_speak(&tell.body).map_err(|e| fail_msg(format!("{e}")))?;
        if sp.kind != 2 || sp.text != "unblocked tell" {
            a_slot = Some(a2);
            return Err(fail_ev("unblocked whisper payload mismatch", format!("{sp:?}")));
        }
        for kind in [0, 1, 8] {
            let text = format!("unblk-pub-{kind}");
            let ta = a2.next_seq();
            b.say(&text, kind, None).map_err(fail_msg)?;
            let _ = a2
                .wait_packet(ta, timeout, |p| {
                    p.opcode == Some(0x4a)
                        && decode_speak(&p.body).is_ok_and(|s| s.kind == kind && s.text == text)
                })
                .map_err(|e| fail_ev(format!("unblocked public chat kind {kind} failed"), e))?;
        }
        let ta = a2.next_seq();
        b.ask_for_team_up("HeadlessBlOne", 0).map_err(fail_msg)?;
        let _ = a2
            .wait_packet(ta, timeout, |p| p.opcode == Some(0x39))
            .map_err(|e| fail_ev("unblocked party invite failed", e))?;
        a2.answer_for_team_up(0).map_err(fail_msg)?;
        b.pump(Duration::from_millis(120));
        let ta = a2.next_seq();
        b.trade_request(a_id).map_err(fail_msg)?;
        let _ = a2
            .wait_packet(ta, timeout, |p| p.opcode == Some(0x5e))
            .map_err(|e| fail_ev("unblocked trade request failed", e))?;
        a2.answer_trade_request(0).map_err(fail_msg)?;
        b.pump(Duration::from_millis(120));

        // AllBlock (3) -> SystemMessage(177) + EtcStatusUpdate.msg_refusal == 1, suppresses c (incl. public chat), persists across relog; AllUnblock (4) restores.
        let abs = a2.next_seq();
        a2.request_block(3, None).map_err(fail_msg)?;
        wait_sysmsg(&mut a2, abs, 177, "all_block on")?;
        let etc1 = a2
            .wait_packet(abs, timeout, |p| p.opcode == Some(0xf3))
            .map_err(|e| fail_ev("AllBlock missing EtcStatusUpdate(0xf3)", e))?;
        let e1 = decode_etc_status_update(&etc1.body).map_err(|e| fail_msg(format!("{e}")))?;
        if e1[2] != 1 {
            a_slot = Some(a2);
            return Err(fail_ev("AllBlock did not set msg_refusal=1", format!("{e1:?}")));
        }
        assert_suppressed(&mut c, &mut a2, 176, "allblk", "all_block")?;
        a2.logout_graceful(Duration::from_secs(2));
        let (mut a3, _) = login_or_create_char(game_port, "headless_bl1", "HeadlessBlOne", 0, timeout)
            .map_err(fail_msg)?;
        admin_teleport_and_appear(&mut a3, OPEN_FIELD_SPOT.0, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout)
            .map_err(fail_msg)?;
        let login_etc = a3
            .packet_log()
            .iter()
            .find(|p| p.opcode == Some(0xf3))
            .and_then(|p| decode_etc_status_update(&p.body).ok());
        if login_etc.map(|e| e[2]) != Some(1) {
            a_slot = Some(a3);
            return Err(fail_ev("AllBlock msg_refusal did not persist across relog", format!("{login_etc:?}")));
        }
        let aus = a3.next_seq();
        a3.request_block(4, None).map_err(fail_msg)?;
        wait_sysmsg(&mut a3, aus, 178, "all_block off")?;
        let etc0 = a3
            .wait_packet(aus, timeout, |p| p.opcode == Some(0xf3))
            .map_err(|e| fail_ev("AllUnblock missing EtcStatusUpdate(0xf3)", e))?;
        let e0 = decode_etc_status_update(&etc0.body).map_err(|e| fail_msg(format!("{e}")))?;
        if e0[2] != 0 {
            a_slot = Some(a3);
            return Err(fail_ev("AllUnblock did not clear msg_refusal", format!("{e0:?}")));
        }
        assert_no_snoop_d5(&a3, "after all_unblock")?;
        std::thread::sleep(Duration::from_millis(2100));
        let ta = a3.next_seq();
        c.say("after all_unblock", 2, Some("HeadlessBlOne")).map_err(fail_msg)?;
        let _ = a3
            .wait_packet(ta, timeout, |p| p.opcode == Some(0x4a))
            .map_err(|e| fail_ev("whisper failed after AllUnblock", e))?;
        for kind in [0, 1, 8] {
            let text = format!("allunblk-pub-{kind}");
            let ta = a3.next_seq();
            c.say(&text, kind, None).map_err(fail_msg)?;
            let _ = a3
                .wait_packet(ta, timeout, |p| {
                    p.opcode == Some(0x4a)
                        && decode_speak(&p.body).is_ok_and(|s| s.kind == kind && s.text == text)
                })
                .map_err(|e| fail_ev(format!("public chat kind {kind} failed after AllUnblock"), e))?;
        }
        a_slot = Some(a3);
        let _ = ui_b;
        Ok("RequestBlock(0xa0) C4 SystemMessage(613-619,176-178,490) + EtcStatusUpdate(0xf3) + relog + whisper/party/trade/public-chat suppression (zero 0xd5) verified".to_string())
    })();
    if let Some(mut a) = a_slot {
        a.logout_graceful(Duration::from_secs(2));
    }
    b.logout_graceful(Duration::from_secs(2));
    c.logout_graceful(Duration::from_secs(2));
    res
}

fn check_d9_friend_list(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut a, ui_a) = login_or_create_char(game_port, "headless_fr1", "HeadlessFrOne", 0, timeout)
        .map_err(fail_msg)?;
    let (b, ui_b) = login_or_create_char(game_port, "headless_fr2", "HeadlessFrTwo", 0, timeout)
        .map_err(|e| {
            a.logout_graceful(Duration::from_secs(2));
            fail_msg(e)
        })?;
    let mut a_slot = Some(a);
    let mut b_slot = Some(b);
    let res = (|| -> Result<String, (String, Option<String>)> {
        let a_id = ui_a.actor_id;
        let b_id = ui_b.actor_id;
        let a = a_slot.as_mut().ok_or_else(|| fail_msg("missing client a"))?;
        let b = b_slot.as_mut().ok_or_else(|| fail_msg("missing client b"))?;

        let wait_sysmsg = |cli: &mut C4WireClient, seq: u64, msg_id: i32, label: &str| -> Result<(), (String, Option<String>)> {
            let _ = cli
                .wait_packet(seq, timeout, |p| {
                    p.opcode == Some(0x64)
                        && decode_system_message(&p.body).is_ok_and(|m| m.message_id == msg_id)
                })
                .map_err(|e| fail_ev(format!("{label}: missing SystemMessage({msg_id})"), e))?;
            Ok(())
        };
        let assert_no_custom_friend_opcodes = |cli: &C4WireClient, label: &str| -> Result<(), (String, Option<String>)> {
            if cli
                .packet_log()
                .iter()
                .any(|p| matches!(p.opcode, Some(0x77) | Some(0xfc)))
            {
                return Err(fail_msg(format!("{label}: unexpected legacy 0x77/0xfc packet")));
            }
            Ok(())
        };

        // Negative guards: self invite (165) and unknown player (170).
        for (bad, expect_msg) in [("HeadlessFrOne", 165), ("NoSuchFriend999", 170)] {
            let s = a.next_seq();
            a.friend_invite(bad).map_err(fail_msg)?;
            let _ = a
                .wait_packet(s, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev(format!("invalid friend_invite({bad}) missing ActionFailed"), e))?;
            wait_sysmsg(a, s, expect_msg, &format!("invalid friend_invite({bad})"))?;
        }

        // Invite and decline: AskJoinFriend(0x7d, cS) carries requestor name + SystemMessage(168); decline emits 526.
        let sb = b.next_seq();
        let sa = a.next_seq();
        a.friend_invite("HeadlessFrTwo").map_err(fail_msg)?;
        let inv = b
            .wait_packet(sb, timeout, |p| p.opcode == Some(0x7d))
            .map_err(|e| fail_ev("target missing AskJoinFriend(0x7d)", e))?;
        if decode_friend_recv_request(&inv.body).map_err(|e| fail_msg(format!("{e}")))?
            != "HeadlessFrOne"
        {
            return Err(fail_msg("AskJoinFriend(0x7d) payload mismatch (expected requestor name)"));
        }
        wait_sysmsg(b, sb, 168, "friend request received")?;
        b.answer_friend_invite(0).map_err(fail_msg)?;
        wait_sysmsg(a, sa, 526, "friend invite declined")?;
        let ls = a.next_seq();
        a.request_friend_list().map_err(fail_msg)?;
        wait_sysmsg(a, ls, 487, "empty friend list header")?;
        wait_sysmsg(a, ls, 490, "empty friend list footer")?;
        let lp = a.wait_packet(ls, timeout, |p| p.opcode == Some(0xfa)).map_err(fail_msg)?;
        if !decode_friend_list(&lp.body).map_err(|e| fail_msg(format!("{e}")))?.is_empty() {
            return Err(fail_msg("FriendList non-empty after decline"));
        }

        // Invite and accept -> SystemMessage(132) + C4 FriendList(0xfa) to both.
        let sb = b.next_seq();
        let sa = a.next_seq();
        a.friend_invite("HeadlessFrTwo").map_err(fail_msg)?;
        let _ = b.wait_packet(sb, timeout, |p| p.opcode == Some(0x7d)).map_err(fail_msg)?;
        let sb_ans = b.next_seq();
        b.answer_friend_invite(1).map_err(fail_msg)?;
        wait_sysmsg(a, sa, 132, "requestor friend added")?;
        wait_sysmsg(b, sb_ans, 132, "target friend added")?;
        let fl_a0 = a.wait_packet(sa, timeout, |p| p.opcode == Some(0xfa)).map_err(fail_msg)?;
        let fl_b0 = b.wait_packet(sb_ans, timeout, |p| p.opcode == Some(0xfa)).map_err(fail_msg)?;
        if decode_friend_list(&fl_a0.body).map_err(|e| fail_msg(format!("{e}")))?
            != vec![(b_id, "HeadlessFrTwo".to_string(), true, b_id)]
            || decode_friend_list(&fl_b0.body).map_err(|e| fail_msg(format!("{e}")))?
                != vec![(a_id, "HeadlessFrOne".to_string(), true, a_id)]
        {
            return Err(fail_msg("FriendList(0xfa) mismatch on accept"));
        }

        let ls_a = a.next_seq();
        a.request_friend_list().map_err(fail_msg)?;
        wait_sysmsg(a, ls_a, 487, "a friend list header")?;
        wait_sysmsg(a, ls_a, 488, "a friend online line")?;
        wait_sysmsg(a, ls_a, 490, "a friend list footer")?;
        let fl_a = a.wait_packet(ls_a, timeout, |p| p.opcode == Some(0xfa)).map_err(fail_msg)?;
        let rows_a = decode_friend_list(&fl_a.body).map_err(|e| fail_msg(format!("{e}")))?;
        if rows_a != vec![(b_id, "HeadlessFrTwo".to_string(), true, b_id)] {
            return Err(fail_ev("a FriendList mismatch after accept", format!("{rows_a:?}")));
        }

        // Duplicate invite rejected with ActionFailed + SystemMessage(167).
        let s = a.next_seq();
        a.friend_invite("HeadlessFrTwo").map_err(fail_msg)?;
        let _ = a
            .wait_packet(s, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("duplicate friend invite missing ActionFailed", e))?;
        wait_sysmsg(a, s, 167, "duplicate friend invite")?;

        // Offline notification when b logs out -> SystemMessage(489) + FriendList(0xfa) offline.
        let sa = a.next_seq();
        let mut b_old = b_slot
            .take()
            .ok_or_else(|| fail_msg("missing client b before logout"))?;
        assert_no_custom_friend_opcodes(&b_old, "b before logout")?;
        b_old.logout_graceful(Duration::from_secs(2));
        wait_sysmsg(a, sa, 489, "friend offline notice")?;
        let off_list = a
            .wait_packet(sa, timeout, |p| p.opcode == Some(0xfa))
            .map_err(|e| fail_ev("missing offline FriendList(0xfa)", e))?;
        if decode_friend_list(&off_list.body).map_err(|e| fail_msg(format!("{e}")))?
            != vec![(b_id, "HeadlessFrTwo".to_string(), false, 0)]
        {
            return Err(fail_msg("offline FriendList(0xfa) mismatch"));
        }

        // Relog a -> FriendList still persists b (offline).
        let mut a_old = a_slot
            .take()
            .ok_or_else(|| fail_msg("missing client a before relog"))?;
        assert_no_custom_friend_opcodes(&a_old, "a before relog")?;
        a_old.logout_graceful(Duration::from_secs(2));
        let (mut a2, _) = login_or_create_char(game_port, "headless_fr1", "HeadlessFrOne", 0, timeout)
            .map_err(fail_msg)?;
        let ls = a2.next_seq();
        a2.request_friend_list().map_err(fail_msg)?;
        wait_sysmsg(&mut a2, ls, 487, "relog friend list header")?;
        wait_sysmsg(&mut a2, ls, 489, "relog friend offline line")?;
        wait_sysmsg(&mut a2, ls, 490, "relog friend list footer")?;
        let fl_off = a2.wait_packet(ls, timeout, |p| p.opcode == Some(0xfa)).map_err(fail_msg)?;
        let rows_off = decode_friend_list(&fl_off.body).map_err(|e| fail_msg(format!("{e}")))?;
        if rows_off != vec![(b_id, "HeadlessFrTwo".to_string(), false, 0)] {
            a_slot = Some(a2);
            return Err(fail_ev("FriendList did not persist offline friend across relog", format!("{rows_off:?}")));
        }

        // Online notification when b logs back in -> SystemMessage(503) + FriendList(0xfa) online.
        let sa = a2.next_seq();
        let (b2, _) = login_or_create_char(game_port, "headless_fr2", "HeadlessFrTwo", 0, timeout)
            .map_err(|e| {
                a2.logout_graceful(Duration::from_secs(2));
                fail_msg(e)
            })?;
        b_slot = Some(b2);
        wait_sysmsg(&mut a2, sa, 503, "friend logged in notice")?;
        let on_list = a2
            .wait_packet(sa, timeout, |p| p.opcode == Some(0xfa))
            .map_err(|e| fail_ev("missing online FriendList(0xfa)", e))?;
        if decode_friend_list(&on_list.body).map_err(|e| fail_msg(format!("{e}")))?
            != vec![(b_id, "HeadlessFrTwo".to_string(), true, b_id)]
        {
            a_slot = Some(a2);
            return Err(fail_msg("online FriendList(0xfa) mismatch"));
        }

        // Remove friend -> SystemMessage(133)/(481) + empty FriendList(0xfa) + relog persistence.
        let sa = a2.next_seq();
        let sb = b_slot
            .as_mut()
            .ok_or_else(|| fail_msg("missing client b before remove"))?
            .next_seq();
        a2.friend_del("HeadlessFrTwo").map_err(fail_msg)?;
        wait_sysmsg(&mut a2, sa, 133, "friend removed self")?;
        let fa_del = a2.wait_packet(sa, timeout, |p| p.opcode == Some(0xfa)).map_err(fail_msg)?;
        let b_ref = b_slot
            .as_mut()
            .ok_or_else(|| fail_msg("missing client b waiting for FriendList"))?;
        wait_sysmsg(b_ref, sb, 481, "friend deleted peer")?;
        let fb_del = b_ref.wait_packet(sb, timeout, |p| p.opcode == Some(0xfa)).map_err(fail_msg)?;
        assert_no_custom_friend_opcodes(b_ref, "b after remove")?;
        if !decode_friend_list(&fa_del.body).map_err(|e| fail_msg(format!("{e}")))?.is_empty()
            || !decode_friend_list(&fb_del.body).map_err(|e| fail_msg(format!("{e}")))?.is_empty()
        {
            a_slot = Some(a2);
            return Err(fail_msg("FriendList non-empty after remove"));
        }
        let sa = a2.next_seq();
        a2.friend_del("HeadlessFrTwo").map_err(fail_msg)?;
        let _ = a2
            .wait_packet(sa, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("duplicate friend_del missing ActionFailed", e))?;
        wait_sysmsg(&mut a2, sa, 171, "duplicate friend_del")?;
        assert_no_custom_friend_opcodes(&a2, "a2 before final relog")?;
        a2.logout_graceful(Duration::from_secs(2));
        let (mut a3, _) = login_or_create_char(game_port, "headless_fr1", "HeadlessFrOne", 0, timeout)
            .map_err(fail_msg)?;
        let ls = a3.next_seq();
        a3.request_friend_list().map_err(fail_msg)?;
        wait_sysmsg(&mut a3, ls, 487, "final friend list header")?;
        wait_sysmsg(&mut a3, ls, 490, "final friend list footer")?;
        let fl_end = a3.wait_packet(ls, timeout, |p| p.opcode == Some(0xfa)).map_err(fail_msg)?;
        if !decode_friend_list(&fl_end.body).map_err(|e| fail_msg(format!("{e}")))?.is_empty() {
            a_slot = Some(a3);
            return Err(fail_msg("removed friend reappeared after relog"));
        }
        assert_no_custom_friend_opcodes(&a3, "a3 final")?;
        a_slot = Some(a3);

        Ok("FriendList(0x5e-0x61) C4 Protocol 656 AskJoinFriend(0x7d) + FriendList(0xfa) + SystemMessage(132/133/165/167/168/170/171/481/487-490/503/526) + zero 0x77/0xfc verified".to_string())
    })();
    if let Some(mut a) = a_slot {
        a.logout_graceful(Duration::from_secs(2));
    }
    if let Some(mut b) = b_slot {
        b.logout_graceful(Duration::from_secs(2));
    }
    res
}

fn d9_ex_sub_opcode(body: &[u8]) -> Option<u16> {
    if body.first() != Some(&0xfe) || body.len() < 3 {
        return None;
    }
    Some(u16::from_le_bytes([body[1], body[2]]))
}

fn d9_send_bypass_html(
    client: &mut C4WireClient,
    cmd: &str,
    timeout: Duration,
) -> Result<String, String> {
    let seq = client.next_seq();
    client.bypass(cmd)?;
    let pkt = client.wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))?;
    Ok(decode_npc_html_message(&pkt.body).map_err(|e| format!("{e}"))?.html)
}

fn d9_request_join_ally(client: &mut C4WireClient, target_id: i32) -> Result<(), String> {
    let mut w = PacketWriter::new(0x82);
    w.write_d(target_id);
    client.send_packet(w)
}

fn d9_request_answer_join_ally(client: &mut C4WireClient, answer: i32) -> Result<(), String> {
    let mut w = PacketWriter::new(0x83);
    w.write_d(answer);
    client.send_packet(w)
}

fn d9_admin_give_item(
    client: &mut C4WireClient,
    target_name: &str,
    self_id: i32,
    amount: i32,
    timeout: Duration,
) -> Result<(), String> {
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-give-item {target_name} {self_id} {amount}"))?;
    let _ = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("admin-give-item {target_name} {self_id} {amount}: {e}"))?;
    client.pump(Duration::from_millis(120));
    Ok(())
}

fn d9_admin_grant_noblesse(
    client: &mut C4WireClient,
    target_name: &str,
    timeout: Duration,
) -> Result<(), String> {
    open_admin_panel(client, timeout)?;
    let seq = client.next_seq();
    client.bypass(&format!("admin-grant-noblesse {target_name}"))?;
    let _ = client
        .wait_packet(seq, timeout, |p| {
            p.opcode == Some(0x4a) || p.opcode == Some(0x58) || p.opcode == Some(0x25)
        })
        .map_err(|e| format!("admin-grant-noblesse {target_name}: {e}"))?;
    client.pump(Duration::from_millis(180));
    Ok(())
}

fn d9_read_olympiad_noble_ro(
    db_path: &Path,
    char_name: &str,
) -> Result<Option<(bool, i64, i64, i64, i64)>, String> {
    let conn = open_db_readonly(db_path)?;
    let char_id: i64 = conn
        .query_row(
            "SELECT id FROM characters WHERE name = ?1",
            rusqlite::params![char_name],
            |r| r.get(0),
        )
        .map_err(|e| format!("lookup char '{char_name}': {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT is_noblesse, olympiad_points, competitions_done, competitions_won, competitions_lost \
             FROM olympiad_nobles WHERE char_id = ?1",
        )
        .map_err(|e| format!("prepare olympiad_nobles: {e}"))?;
    let mut rows = stmt
        .query(rusqlite::params![char_id])
        .map_err(|e| format!("query olympiad_nobles: {e}"))?;
    if let Some(r) = rows.next().map_err(|e| format!("next olympiad_nobles: {e}"))? {
        let is_noblesse: i64 = r.get(0).map_err(|e| format!("read is_noblesse: {e}"))?;
        Ok(Some((
            is_noblesse != 0,
            r.get(1).map_err(|e| format!("read olympiad_points: {e}"))?,
            r.get(2).map_err(|e| format!("read competitions_done: {e}"))?,
            r.get(3).map_err(|e| format!("read competitions_won: {e}"))?,
            r.get(4).map_err(|e| format!("read competitions_lost: {e}"))?,
        )))
    } else {
        Ok(None)
    }
}

fn d9_read_hero_ro(
    db_path: &Path,
    char_name: &str,
) -> Result<Option<(bool, bool)>, String> {
    let conn = open_db_readonly(db_path)?;
    let mut stmt = conn
        .prepare("SELECT stand_by, abilities_active FROM heroes WHERE char_name = ?1")
        .map_err(|e| format!("prepare heroes: {e}"))?;
    let mut rows = stmt
        .query(rusqlite::params![char_name])
        .map_err(|e| format!("query heroes: {e}"))?;
    if let Some(r) = rows.next().map_err(|e| format!("next heroes: {e}"))? {
        let stand_by: i64 = r.get(0).map_err(|e| format!("read stand_by: {e}"))?;
        let active: i64 = r.get(1).map_err(|e| format!("read abilities_active: {e}"))?;
        Ok(Some((stand_by != 0, active != 0)))
    } else {
        Ok(None)
    }
}

fn d9_spawn_isolated_harness(
    config: &OracleConfig,
    ini_content: String,
    prefix: &'static str,
) -> Result<(ServerHarness, u16), String> {
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini_content),
        temp_prefix: prefix,
        ..HarnessOptions::default()
    };
    let env = oracle_env();
    let h = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )?;
    let port = h.game_port();
    Ok((h, port))
}

fn d9_recommend_err(
    src: &mut C4WireClient,
    target_id: i32,
    expected_msg_id: i32,
    label: &str,
    timeout: Duration,
) -> Result<(), (String, Option<String>)> {
    let s = src.next_seq();
    src.recommend(target_id).map_err(fail_msg)?;
    let _ = src
        .wait_packet(s, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| fail_ev(format!("{label}: missing ActionFailed(0x25)"), e))?;
    let msg = src
        .wait_packet(s, timeout, |p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body).is_ok_and(|m| m.message_id == expected_msg_id)
        })
        .map_err(|e| fail_ev(format!("{label}: missing SystemMessage({expected_msg_id})"), e))?;
    let _ = msg;
    Ok(())
}

fn d9_recommend_ok(
    src: &mut C4WireClient,
    src_actor_id: i32,
    dst: &mut C4WireClient,
    dst_actor_id: i32,
    dst_pos: (i32, i32, i32),
    via_action_use: bool,
    exp_src_rem: i16,
    exp_dst_eval: i16,
    label: &str,
    timeout: Duration,
) -> Result<(), (String, Option<String>)> {
    select_target(src, dst_actor_id, dst_pos.0, dst_pos.1, dst_pos.2, timeout).map_err(fail_msg)?;
    let sa = src.next_seq();
    let sb = dst.next_seq();
    if via_action_use {
        src.action_use(0x28, false, false).map_err(fail_msg)?;
    } else {
        src.recommend(dst_actor_id).map_err(fail_msg)?;
    }
    let _ = src
        .wait_packet(sa, timeout, |p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 830)
        })
        .map_err(|e| fail_ev(format!("{label}: missing sender SystemMessage(830)"), e))?;
    let _ = dst
        .wait_packet(sb, timeout, |p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 831)
        })
        .map_err(|e| fail_ev(format!("{label}: missing target SystemMessage(831)"), e))?;
    let ui_src = src
        .wait_packet(sa, timeout, |p| {
            p.opcode == Some(0x04)
                && decode_user_info(&p.body).is_ok_and(|ui| ui.actor_id == src_actor_id)
        })
        .and_then(|p| decode_user_info(&p.body).map_err(|err| format!("{err}")))
        .map_err(fail_msg)?;
    let ui_dst = dst
        .wait_packet(sb, timeout, |p| {
            p.opcode == Some(0x04)
                && decode_user_info(&p.body).is_ok_and(|ui| ui.actor_id == dst_actor_id)
        })
        .and_then(|p| decode_user_info(&p.body).map_err(|err| format!("{err}")))
        .map_err(fail_msg)?;
    let ci_dst = src
        .wait_packet(sa, timeout, |p| {
            p.opcode == Some(0x03)
                && decode_char_info(&p.body).is_ok_and(|ci| ci.actor_id == dst_actor_id)
        })
        .and_then(|p| decode_char_info(&p.body).map_err(|err| format!("{err}")))
        .map_err(fail_msg)?;
    if ui_src.rec_remain != exp_src_rem
        || ui_dst.eval_score != exp_dst_eval
        || ci_dst.eval_score != exp_dst_eval
    {
        return Err(fail_ev(
            format!("{label}: recommend score/remain mismatch"),
            format!(
                "src.rec_remain={} (want {exp_src_rem}), dst.eval_score={} (want {exp_dst_eval}), dst_charinfo.eval_score={} (want {exp_dst_eval})",
                ui_src.rec_remain, ui_dst.eval_score, ci_dst.eval_score
            ),
        ));
    }
    Ok(())
}

fn check_d9_evaluate_recommend(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let rec_day_ms: i64 = 86_400_000;
    let now_ms = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| fail_msg(format!("system clock before unix epoch: {e}")))?
            .as_millis(),
    )
    .map_err(|_| fail_msg("system clock ms overflow"))?;
    let day0_target_ms = now_ms
        .div_euclid(rec_day_ms)
        .saturating_mul(rec_day_ms)
        .saturating_add(rec_day_ms / 2);
    let day0_offset_ms = day0_target_ms.saturating_sub(now_ms);
    let day1_offset_ms = day0_offset_ms.saturating_add(rec_day_ms);

    let day0_ini = format!(
        "{}\n[General]\nepochOffsetMs = {day0_offset_ms}\n",
        oracle_base_ini_content()
    );
    let day1_ini = format!(
        "{}\n[General]\nepochOffsetMs = {day1_offset_ms}\n",
        oracle_base_ini_content()
    );

    let (mut harness, game_port) =
        d9_spawn_isolated_harness(config, day0_ini.clone(), "l2-oracle-d9-rec-").map_err(fail_msg)?;

    let res = (|| -> Result<String, (String, Option<String>)> {
        let (x0, y0, z0) = OPEN_FIELD_SPOT;
        let pos_a = (x0, y0, z0);
        let pos_b = (x0 + 30, y0, z0);
        let pos_c = (x0 - 30, y0, z0);
        let pos_d = (x0, y0 + 30, z0);
        let pos_e = (x0, y0 - 30, z0);
        let pos_f = (x0 + 30, y0 + 30, z0);

        let mut a_slot: Option<C4WireClient> = None;
        let mut b_slot: Option<C4WireClient> = None;
        let mut c_slot: Option<C4WireClient> = None;
        let mut d_slot: Option<C4WireClient> = None;
        let mut e_slot: Option<C4WireClient> = None;
        let mut f_slot: Option<C4WireClient> = None;

        let inner = (|| -> Result<String, (String, Option<String>)> {
            let (mut a, ui_a) = login_or_create_char(game_port, "headless_rc1", "HeadlessRcOne", 0, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(&mut a, pos_a.0, pos_a.1, pos_a.2, timeout).map_err(fail_msg)?;
            a_slot = Some(a);
            let (mut b, ui_b) = login_or_create_char(game_port, "headless_rc2", "HeadlessRcTwo", 0, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(&mut b, pos_b.0, pos_b.1, pos_b.2, timeout).map_err(fail_msg)?;
            b_slot = Some(b);
            let (mut c, ui_c) = login_or_create_char(game_port, "headless_rc3", "HeadlessRcThree", 0, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(&mut c, pos_c.0, pos_c.1, pos_c.2, timeout).map_err(fail_msg)?;
            c_slot = Some(c);
            let (mut d, ui_d) = login_or_create_char(game_port, "headless_rc4", "HeadlessRcFour", 0, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(&mut d, pos_d.0, pos_d.1, pos_d.2, timeout).map_err(fail_msg)?;
            d_slot = Some(d);
            let (mut e_cli, ui_e) = login_or_create_char(game_port, "headless_rc5", "HeadlessRcFive", 0, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(&mut e_cli, pos_e.0, pos_e.1, pos_e.2, timeout).map_err(fail_msg)?;
            e_slot = Some(e_cli);
            let (mut f_cli, ui_f) = login_or_create_char(game_port, "headless_rc6", "HeadlessRcSix", 0, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(&mut f_cli, pos_f.0, pos_f.1, pos_f.2, timeout).map_err(fail_msg)?;
            f_slot = Some(f_cli);

            let a = a_slot.as_mut().ok_or_else(|| fail_msg("missing client a"))?;
            let b = b_slot.as_mut().ok_or_else(|| fail_msg("missing client b"))?;
            a.pump(Duration::from_millis(200));

            // 1. Level < 10 guards (Lv1 and Lv9 boundary -> 898).
            select_target(a, ui_b.actor_id, pos_b.0, pos_b.1, pos_b.2, timeout).map_err(fail_msg)?;
            d9_recommend_err(a, ui_b.actor_id, 898, "Lv1 recommend", timeout)?;
            admin_set_level(a, 9, timeout).map_err(fail_msg)?;
            select_target(a, ui_b.actor_id, pos_b.0, pos_b.1, pos_b.2, timeout).map_err(fail_msg)?;
            d9_recommend_err(a, ui_b.actor_id, 898, "Lv9 recommend", timeout)?;

            // 2. Raise a to Lv10 -> rec_remain == 3.
            let s_lv10 = a.next_seq();
            admin_set_level(a, 10, timeout).map_err(fail_msg)?;
            let ui10 = latest_user_info_for(a, ui_a.actor_id, s_lv10)
                .ok_or_else(|| fail_msg("missing UserInfo after Lv10"))?;
            if ui10.rec_remain != 3 {
                return Err(fail_ev("Lv10 rec_remain != 3", format!("got {}", ui10.rec_remain)));
            }

            // 3. Invalid target (144) and self-eval (829).
            d9_recommend_err(a, 123, 144, "invalid target recommend", timeout)?;
            d9_recommend_err(a, ui_a.actor_id, 829, "self recommend", timeout)?;

            // 4. Positive recommend: a -> b.
            d9_recommend_ok(a, ui_a.actor_id, b, ui_b.actor_id, pos_b, false, 2, 1, "day0 a->b", timeout)?;

            // 5. Duplicate same-day guard (832).
            d9_recommend_err(a, ui_b.actor_id, 832, "duplicate recommend", timeout)?;

            // 6. Exhaust Lv10 daily limit (2 -> 1 via ActionUse(0x28), 1 -> 0 via Recommend(0xb9)), then 4th target fails with 833.
            let c = c_slot.as_mut().ok_or_else(|| fail_msg("missing client c"))?;
            d9_recommend_ok(a, ui_a.actor_id, c, ui_c.actor_id, pos_c, true, 1, 1, "day0 a->c (0x28)", timeout)?;
            let d = d_slot.as_mut().ok_or_else(|| fail_msg("missing client d"))?;
            d9_recommend_ok(a, ui_a.actor_id, d, ui_d.actor_id, pos_d, false, 0, 1, "day0 a->d (0xb9)", timeout)?;
            select_target(a, ui_e.actor_id, pos_e.0, pos_e.1, pos_e.2, timeout).map_err(fail_msg)?;
            d9_recommend_err(a, ui_e.actor_id, 833, "exhausted recommend", timeout)?;

            // 7. Level-up allowance tiers with 3 already spent today: Lv20 -> 6-3=3, Lv40 -> 9-3=6.
            let s_lv20 = a.next_seq();
            admin_set_level(a, 20, timeout).map_err(fail_msg)?;
            let ui20 = latest_user_info_for(a, ui_a.actor_id, s_lv20)
                .ok_or_else(|| fail_msg("missing UserInfo after Lv20"))?;
            if ui20.rec_remain != 3 {
                return Err(fail_ev("Lv20 rec_remain != 3 (6 - 3 spent)", format!("got {}", ui20.rec_remain)));
            }
            let s_lv40 = a.next_seq();
            admin_set_level(a, 40, timeout).map_err(fail_msg)?;
            let ui40 = latest_user_info_for(a, ui_a.actor_id, s_lv40)
                .ok_or_else(|| fail_msg("missing UserInfo after Lv40"))?;
            if ui40.rec_remain != 6 {
                return Err(fail_ev("Lv40 rec_remain != 6 (9 - 3 spent)", format!("got {}", ui40.rec_remain)));
            }

            // 8. Relog persistence (Lv40 with 3 spent today -> rec_remain=6, target eval_score=1).
            a_slot.take().ok_or_else(|| fail_msg("missing a before relog"))?.logout_graceful(Duration::from_secs(2));
            b_slot.take().ok_or_else(|| fail_msg("missing b before relog"))?.logout_graceful(Duration::from_secs(2));
            let (mut a2, ui_a2) = login_or_create_char(game_port, "headless_rc1", "HeadlessRcOne", 0, timeout).map_err(fail_msg)?;
            let (mut b2, ui_b2) = login_or_create_char(game_port, "headless_rc2", "HeadlessRcTwo", 0, timeout).map_err(fail_msg)?;
            if ui_a2.rec_remain != 6 || ui_b2.eval_score != 1 {
                a2.logout_graceful(Duration::from_secs(2));
                b2.logout_graceful(Duration::from_secs(2));
                return Err(fail_ev(
                    "recommend state did not persist across relog",
                    format!("a.rec_remain={}, b.eval_score={}", ui_a2.rec_remain, ui_b2.eval_score),
                ));
            }
            admin_teleport_and_appear(&mut a2, pos_a.0, pos_a.1, pos_a.2, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(&mut b2, pos_b.0, pos_b.1, pos_b.2, timeout).map_err(fail_msg)?;
            a_slot = Some(a2);
            b_slot = Some(b2);

            // 9. Stage all three C4 decay tiers on Day 0 (zero SQL writes):
            //    b (Lv1):  eval_score=3 (decay 1 -> 2)
            //    c (Lv20): eval_score=3 (decay 2 -> 1), rec_remain=4 (6-2 -> resets to 6)
            //    d (Lv40): eval_score=4 (decay 3 -> 1), rec_remain=7 (9-2 -> resets to 9)
            //    a (Lv40): rec_remain=6 (9-3 -> resets to 9)
            let c = c_slot.as_mut().ok_or_else(|| fail_msg("missing client c"))?;
            admin_set_level(c, 20, timeout).map_err(fail_msg)?;
            let d = d_slot.as_mut().ok_or_else(|| fail_msg("missing client d"))?;
            admin_set_level(d, 40, timeout).map_err(fail_msg)?;
            let e_cli = e_slot.as_mut().ok_or_else(|| fail_msg("missing client e"))?;
            admin_set_level(e_cli, 10, timeout).map_err(fail_msg)?;
            let f_cli = f_slot.as_mut().ok_or_else(|| fail_msg("missing client f"))?;
            admin_set_level(f_cli, 10, timeout).map_err(fail_msg)?;
            c.pump(Duration::from_millis(180));

            let b = b_slot.as_mut().ok_or_else(|| fail_msg("missing client b"))?;
            d9_recommend_ok(c, ui_c.actor_id, b, ui_b.actor_id, pos_b, false, 5, 2, "day0 c->b", timeout)?;
            d9_recommend_ok(c, ui_c.actor_id, d, ui_d.actor_id, pos_d, false, 4, 2, "day0 c->d", timeout)?;
            d9_recommend_ok(d, ui_d.actor_id, b, ui_b.actor_id, pos_b, false, 8, 3, "day0 d->b", timeout)?;
            d9_recommend_ok(d, ui_d.actor_id, c, ui_c.actor_id, pos_c, false, 7, 2, "day0 d->c", timeout)?;
            d9_recommend_ok(e_cli, ui_e.actor_id, c, ui_c.actor_id, pos_c, false, 2, 3, "day0 e->c", timeout)?;
            d9_recommend_ok(e_cli, ui_e.actor_id, d, ui_d.actor_id, pos_d, false, 1, 3, "day0 e->d", timeout)?;
            d9_recommend_ok(f_cli, ui_f.actor_id, d, ui_d.actor_id, pos_d, false, 2, 4, "day0 f->d", timeout)?;
            let _ = ui_f;

            // Log out everyone cleanly before +24h restart on the same DB.
            for slot in [&mut a_slot, &mut b_slot, &mut c_slot, &mut d_slot, &mut e_slot, &mut f_slot] {
                if let Some(mut cli) = slot.take() {
                    cli.logout_graceful(Duration::from_secs(2));
                }
            }

            // 10. UTC Day+1 (+24h epochOffsetMs) on the same DB (zero SQL writes!).
            harness
                .rewrite_ini_and_restart(&day1_ini, Duration::from_secs(45))
                .map_err(|e| fail_ev("restart server +24h for recommend rollover failed", e))?;
            let day1_port = harness.game_port();
            let (mut a3, ui_a3) = login_or_create_char(day1_port, "headless_rc1", "HeadlessRcOne", 0, timeout).map_err(fail_msg)?;
            let (mut b3, ui_b3) = login_or_create_char(day1_port, "headless_rc2", "HeadlessRcTwo", 0, timeout).map_err(fail_msg)?;
            let (c3, ui_c3) = login_or_create_char(day1_port, "headless_rc3", "HeadlessRcThree", 0, timeout).map_err(fail_msg)?;
            let (d3, ui_d3) = login_or_create_char(day1_port, "headless_rc4", "HeadlessRcFour", 0, timeout).map_err(fail_msg)?;
            let a3_id = ui_a3.actor_id;
            let b3_id = ui_b3.actor_id;
            c_slot = Some(c3);
            d_slot = Some(d3);

            if ui_a3.rec_remain != 9
                || ui_b3.eval_score != 2
                || ui_b3.rec_remain != 0
                || ui_c3.eval_score != 1
                || ui_c3.rec_remain != 6
                || ui_d3.eval_score != 1
                || ui_d3.rec_remain != 9
            {
                a_slot = Some(a3);
                b_slot = Some(b3);
                return Err(fail_ev(
                    "UTC day+1 recommend reset/decay mismatch",
                    format!(
                        "a(rem={}/want 9), b(eval={}/want 2, rem={}/want 0), c(eval={}/want 1, rem={}/want 6), d(eval={}/want 1, rem={}/want 9)",
                        ui_a3.rec_remain, ui_b3.eval_score, ui_b3.rec_remain,
                        ui_c3.eval_score, ui_c3.rec_remain, ui_d3.eval_score, ui_d3.rec_remain
                    ),
                ));
            }

            // Day+1 duplicate cleared: a -> b succeeds (9->8, 2->3), then repeating fails with 832.
            admin_teleport_and_appear(&mut a3, pos_a.0, pos_a.1, pos_a.2, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(&mut b3, pos_b.0, pos_b.1, pos_b.2, timeout).map_err(fail_msg)?;
            a3.pump(Duration::from_millis(200));
            d9_recommend_ok(&mut a3, a3_id, &mut b3, b3_id, pos_b, false, 8, 3, "day1 a->b", timeout)?;
            d9_recommend_err(&mut a3, b3_id, 832, "day1 duplicate a->b", timeout)?;
            a_slot = Some(a3);
            b_slot = Some(b3);

            for slot in [&mut a_slot, &mut b_slot, &mut c_slot, &mut d_slot] {
                if let Some(mut cli) = slot.take() {
                    cli.logout_graceful(Duration::from_secs(2));
                }
            }

            // 11. Negative control: -24h clock rollback must NOT reset day+1 rec_remain/eval_score or duplicate guard.
            harness
                .rewrite_ini_and_restart(&day0_ini, Duration::from_secs(45))
                .map_err(|e| fail_ev("restart server -24h for rollback guard failed", e))?;
            let rb_port = harness.game_port();
            let (mut a4, ui_a4) = login_or_create_char(rb_port, "headless_rc1", "HeadlessRcOne", 0, timeout).map_err(fail_msg)?;
            let (mut b4, ui_b4) = login_or_create_char(rb_port, "headless_rc2", "HeadlessRcTwo", 0, timeout).map_err(fail_msg)?;
            let b4_id = ui_b4.actor_id;
            if ui_a4.rec_remain != 8 || ui_b4.eval_score != 3 {
                a_slot = Some(a4);
                b_slot = Some(b4);
                return Err(fail_ev(
                    "clock rollback reopened recommend allowance or altered eval_score",
                    format!("a.rec_remain={} (want 8), b.eval_score={} (want 3)", ui_a4.rec_remain, ui_b4.eval_score),
                ));
            }
            admin_teleport_and_appear(&mut a4, pos_a.0, pos_a.1, pos_a.2, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(&mut b4, pos_b.0, pos_b.1, pos_b.2, timeout).map_err(fail_msg)?;
            a4.pump(Duration::from_millis(200));
            select_target(&mut a4, b4_id, pos_b.0, pos_b.1, pos_b.2, timeout).map_err(fail_msg)?;
            d9_recommend_err(&mut a4, b4_id, 832, "rollback duplicate a->b", timeout)?;
            a_slot = Some(a4);
            b_slot = Some(b4);

            Ok("Recommend(0xb9)/ActionUse(0x28) Lv1/9/10/20/40 tiers, invalid/self/duplicate/exhausted guards, UserInfo/CharInfo, relog, +24h UTC rollover & exact decay (Lv1 3->2, Lv20 3->1, Lv40 4->1; rem 6->9, 4->6, 7->9), day+1 dup reset, and -24h rollback guard verified live (255 TargetFull cap unit-tested on WorldStore)".to_string())
        })();

        for slot in [&mut a_slot, &mut b_slot, &mut c_slot, &mut d_slot, &mut e_slot, &mut f_slot] {
            if let Some(mut cli) = slot.take() {
                cli.logout_graceful(Duration::from_secs(2));
            }
        }
        inner
    })();

    let stop = harness.stop_strict("evaluate_recommend");
    match (res, stop) {
        (Ok(msg), Ok(_)) => Ok(msg),
        (Ok(_), Err(e)) => Err(fail_ev("evaluate_recommend server shutdown failed", e)),
        (Err(e), _) => Err(e),
    }
}

fn check_d9_chat_channels_all(
    config: &OracleConfig,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    const GRAND_MASTER_BITZ_ID: i32 = 7026;
    const GRAND_MASTER_BITZ_SPOT: (i32, i32, i32) = (-83_326, 242_964, -3_718);
    const YOUNG_KELTIR_ID: i32 = 545;
    const YOUNG_KELTIR_SPOT: (i32, i32, i32) = (-87_140, 251_482, -3_608);
    const OLYMPIAD_MANAGER_GODDARD_ID: i32 = 8688;
    const OLYMPIAD_MANAGER_GODDARD_SPOT: (i32, i32, i32) = (147_472, -55_232, -2_728);
    const GODDARD_MONUMENT_HEROES_ID: i32 = 8690;
    const GODDARD_MONUMENT_HEROES_SPOT: (i32, i32, i32) = (147_408, -55_232, -2_728);
    const FAR_SPOT: (i32, i32, i32) = (149_000, 46_725, -3_413);
    const HERO_CYCLE_OFFSET_MS: i64 = 35 * 86_400_000;

    let base_ini = format!(
        "{}\n[General]\nspRate = 8000000\n\n[Olympiad]\nwindowStartHour = 0\nwindowEndHour = 24\npreNoticeSeconds = 0\nprepSeconds = 1\nmatchSeconds = 30\nminParticipants = 2\n",
        oracle_base_ini_content()
    );
    let hero_ini = format!(
        "{}\n[General]\nspRate = 8000000\nepochOffsetMs = {HERO_CYCLE_OFFSET_MS}\n\n[Olympiad]\nwindowStartHour = 0\nwindowEndHour = 24\npreNoticeSeconds = 0\nprepSeconds = 1\nmatchSeconds = 30\nminParticipants = 2\n",
        oracle_base_ini_content()
    );

    let (mut harness, game_port) =
        d9_spawn_isolated_harness(config, base_ini, "l2-oracle-d9-chat-").map_err(fail_msg)?;
    let db_path = harness.db_path().to_path_buf();

    let res = (|| -> Result<String, (String, Option<String>)> {
        let mut a_slot: Option<C4WireClient> = None;
        let mut b_slot: Option<C4WireClient> = None;
        let mut c_slot: Option<C4WireClient> = None;
        let mut d_slot: Option<C4WireClient> = None;
        let mut e_slot: Option<C4WireClient> = None;

        let inner = (|| -> Result<String, (String, Option<String>)> {
            let (a, ui_a) = login_or_create_char(game_port, "headless_ch1", "HeadlessChOne", 0, timeout).map_err(fail_msg)?;
            a_slot = Some(a);
            let (b, ui_b) = login_or_create_char(game_port, "headless_ch2", "HeadlessChTwo", 0, timeout).map_err(fail_msg)?;
            b_slot = Some(b);
            let (c, ui_c) = login_or_create_char(game_port, "headless_ch3", "HeadlessChThree", 0, timeout).map_err(fail_msg)?;
            c_slot = Some(c);
            let (d, _ui_d) = login_or_create_char(game_port, "headless_ch4", "HeadlessChFour", 0, timeout).map_err(fail_msg)?;
            d_slot = Some(d);
            let (e_cli, _ui_e) = login_or_create_char(game_port, "headless_ch5", "HeadlessChFive", 0, timeout).map_err(fail_msg)?;
            e_slot = Some(e_cli);

            let a = a_slot.as_mut().ok_or_else(|| fail_msg("missing a"))?;
            let b = b_slot.as_mut().ok_or_else(|| fail_msg("missing b"))?;
            let c = c_slot.as_mut().ok_or_else(|| fail_msg("missing c"))?;
            let d = d_slot.as_mut().ok_or_else(|| fail_msg("missing d"))?;
            let e_cli = e_slot.as_mut().ok_or_else(|| fail_msg("missing e"))?;

            let (x0, y0, z0) = OPEN_FIELD_SPOT;
            admin_teleport_and_appear(a, x0, y0, z0, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(b, x0 + 40, y0, z0, timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(c, FAR_SPOT.0, FAR_SPOT.1, FAR_SPOT.2, timeout).map_err(fail_msg)?;
            a.pump(Duration::from_millis(200));

            // 1. All (0): range-scoped to near players only.
            let sa = a.next_seq();
            let sb = b.next_seq();
            let sc = c.next_seq();
            a.say("all-local", 0, None).map_err(fail_msg)?;
            let _ = a.wait_packet(sa, timeout, |p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.speaker_id == ui_a.actor_id && s.speaker == "HeadlessChOne" && s.kind == 0 && s.text == "all-local")).map_err(fail_msg)?;
            let _ = b.wait_packet(sb, timeout, |p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.speaker_id == ui_a.actor_id && s.speaker == "HeadlessChOne" && s.kind == 0 && s.text == "all-local")).map_err(fail_msg)?;
            c.pump(Duration::from_millis(150));
            if c.packets_from(sc).any(|p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.text == "all-local")) {
                return Err(fail_msg("CHAT_ALL leaked beyond AOI range"));
            }

            // 2. Shout (1) & Trade (8): global delivery.
            for (kind, text) in [(1, "shout-global"), (8, "trade-global")] {
                let sa = a.next_seq();
                let sb = b.next_seq();
                let sc = c.next_seq();
                a.say(text, kind, None).map_err(fail_msg)?;
                for (label, cli, sq) in [("self", &mut *a, sa), ("near", &mut *b, sb), ("far", &mut *c, sc)] {
                    let _ = cli
                        .wait_packet(sq, timeout, |p| {
                            p.opcode == Some(0x4a)
                                && decode_speak(&p.body).is_ok_and(|s| s.speaker_id == ui_a.actor_id && s.speaker == "HeadlessChOne" && s.kind == kind && s.text == text)
                        })
                        .map_err(|e| fail_ev(format!("chat kind {kind} missing on {label}"), e))?;
                }
            }

            // 3. Whisper (2): target + echo, no leak to c, offline/empty/self cases.
            let sa = a.next_seq();
            let sb = b.next_seq();
            let sc = c.next_seq();
            a.say("secret-hi", 2, Some("HeadlessChTwo")).map_err(fail_msg)?;
            let echo = a.wait_packet(sa, timeout, |p| {
                p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.kind == 2 && s.text == "secret-hi")
            }).map_err(fail_msg)?;
            let got = b.wait_packet(sb, timeout, |p| {
                p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.kind == 2 && s.text == "secret-hi")
            }).map_err(fail_msg)?;
            let ed = decode_speak(&echo.body).map_err(|e| fail_msg(format!("{e}")))?;
            let gd = decode_speak(&got.body).map_err(|e| fail_msg(format!("{e}")))?;
            if ed.speaker_id != ui_a.actor_id || ed.speaker != "->HeadlessChTwo"
                || gd.speaker_id != ui_a.actor_id || gd.speaker != "HeadlessChOne" || gd.text != "secret-hi"
            {
                return Err(fail_ev("whisper mismatch", format!("echo={ed:?}, got={gd:?}")));
            }
            c.pump(Duration::from_millis(120));
            if c.packets_from(sc).any(|p| p.opcode == Some(0x4a)) {
                return Err(fail_msg("whisper leaked to third player"));
            }
            let s = a.next_seq();
            a.say("ghost", 2, Some("NoSuchWhisper99")).map_err(fail_msg)?;
            let _ = a.wait_packet(s, timeout, |p| p.opcode == Some(0x25)).map_err(fail_msg)?;
            std::thread::sleep(Duration::from_millis(2100));
            let s_et = a.next_seq();
            a.say("empty-tgt", 2, None).map_err(fail_msg)?;
            let _ = a.wait_packet(s_et, timeout, |p| p.opcode == Some(0x25)).map_err(fail_msg)?;
            let s_em = a.next_seq();
            a.say("   ", 2, Some("HeadlessChTwo")).map_err(fail_msg)?;
            let _ = a.wait_packet(s_em, timeout, |p| p.opcode == Some(0x25)).map_err(fail_msg)?;
            let s_self = a.next_seq();
            a.say("self-w", 2, Some("HeadlessChOne")).map_err(fail_msg)?;
            let self_pkt = a.wait_packet(s_self, timeout, |p| {
                p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|sp| sp.kind == 2 && sp.text == "self-w")
            }).map_err(fail_msg)?;
            let sd = decode_speak(&self_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
            if sd.speaker_id != ui_a.actor_id || sd.speaker != "HeadlessChOne" {
                return Err(fail_ev("self-whisper mismatch", format!("{sd:?}")));
            }

            // 4. Party (3): solo rejected; party member receives; outsider does not.
            let sc = c.next_seq();
            c.say("no-party", 3, None).map_err(fail_msg)?;
            let _ = c.wait_packet(sc, timeout, |p| p.opcode == Some(0x25)).map_err(fail_msg)?;
            let sb = b.next_seq();
            a.ask_for_team_up("HeadlessChTwo", 0).map_err(fail_msg)?;
            let _ = b.wait_packet(sb, timeout, |p| p.opcode == Some(0x39)).map_err(fail_msg)?;
            b.answer_for_team_up(1).map_err(fail_msg)?;
            a.pump(Duration::from_millis(200));
            let sa = a.next_seq();
            let sb = b.next_seq();
            let sc = c.next_seq();
            a.say("party-hi", 3, None).map_err(fail_msg)?;
            let _ = a.wait_packet(sa, timeout, |p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.kind == 3 && s.text == "party-hi")).map_err(fail_msg)?;
            let _ = b.wait_packet(sb, timeout, |p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.kind == 3 && s.text == "party-hi")).map_err(fail_msg)?;
            c.pump(Duration::from_millis(120));
            if c.packets_from(sc).any(|p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.text == "party-hi")) {
                return Err(fail_msg("party chat leaked to outsider"));
            }

            // 5. Clan (4), Ally (9), CC (15), Hero (17) negative guards in clean flood window
            // followed immediately by positive CHAT_ALL control (5 <= 6).
            std::thread::sleep(Duration::from_millis(2100));
            let sa_neg = a.next_seq();
            let sb_neg = b.next_seq();
            let sc_neg = c.next_seq();
            for ch in [4, 9, 15, 17] {
                let s = a.next_seq();
                a.say("neg-guard", ch, None).map_err(fail_msg)?;
                let _ = a
                    .wait_packet(s, timeout, |p| p.opcode == Some(0x25))
                    .map_err(|e| fail_ev(format!("chat kind {ch} negative guard missing ActionFailed"), e))?;
            }
            a.pump(Duration::from_millis(120));
            b.pump(Duration::from_millis(120));
            c.pump(Duration::from_millis(120));
            if a.packets_from(sa_neg).any(|p| p.opcode == Some(0x4a))
                || b.packets_from(sb_neg).any(|p| p.opcode == Some(0x4a))
                || c.packets_from(sc_neg).any(|p| p.opcode == Some(0x4a))
            {
                return Err(fail_msg("negative chat guard leaked a 0x4a broadcast"));
            }
            let sa_ctrl = a.next_seq();
            let sb_ctrl = b.next_seq();
            a.say("neg-guard-ctrl", 0, None).map_err(fail_msg)?;
            let _ = a
                .wait_packet(sa_ctrl, timeout, |p| {
                    p.opcode == Some(0x4a)
                        && decode_speak(&p.body).is_ok_and(|s| s.kind == 0 && s.text == "neg-guard-ctrl")
                })
                .map_err(|e| fail_ev("positive CHAT_ALL control blocked after negative guards", e))?;
            let _ = b
                .wait_packet(sb_ctrl, timeout, |p| {
                    p.opcode == Some(0x4a)
                        && decode_speak(&p.body).is_ok_and(|s| s.kind == 0 && s.text == "neg-guard-ctrl")
                })
                .map_err(|e| fail_ev("positive CHAT_ALL control missing on near client", e))?;

            // 6. Clan (4) positive + earn SP at Lv10 via live Young Keltir kill for Lv5 Clan + Alliance.
            admin_set_level(a, 10, timeout).map_err(fail_msg)?;
            admin_give_adena(a, "HeadlessChOne", 10_000_000, timeout).map_err(fail_msg)?;
            if let Ok(items) = admin_shop_buy(a, "weapon-none", 1, 1, timeout)
                && let Some(wpn) = items.iter().find(|i| i.item_id == 1)
            {
                a.use_item(wpn.object_id).map_err(fail_msg)?;
                a.pump(Duration::from_millis(120));
            }
            let _ = admin_full_buff(a, timeout);
            admin_teleport_and_appear(
                a,
                YOUNG_KELTIR_SPOT.0,
                YOUNG_KELTIR_SPOT.1,
                YOUNG_KELTIR_SPOT.2,
                timeout,
            )
            .map_err(fail_msg)?;
            let empty_seen = HashSet::new();
            let keltir = wait_for_mob(a, YOUNG_KELTIR_ID, false, &empty_seen, 2500.0, timeout)
                .map_err(|e| fail_ev("wait for Young Keltir for Lv5 clan SP", e))?;
            select_target(a, keltir.object_id, keltir.x, keltir.y, keltir.z, timeout).map_err(fail_msg)?;
            let seq_kill = a.next_seq();
            let mut last_atk = Instant::now() - Duration::from_secs(2);
            let kill_dl = Instant::now() + Duration::from_secs(20);
            let mut killed = false;
            while Instant::now() < kill_dl {
                if last_atk.elapsed() >= Duration::from_millis(1100) {
                    a.attack(keltir.object_id, keltir.x, keltir.y, keltir.z, false).map_err(fail_msg)?;
                    last_atk = Instant::now();
                }
                let _ = a.poll_packet(Duration::from_millis(150));
                if a.packets_from(seq_kill).any(|p| {
                    p.opcode == Some(0x06)
                        && p.body.len() >= 5
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == keltir.object_id
                }) {
                    killed = true;
                    break;
                }
            }
            if !killed {
                return Err(fail_msg("failed to kill Young Keltir for Lv5 clan SP"));
            }
            a.pump(Duration::from_millis(200));
            let sp_after = read_char_ro(&db_path, "HeadlessChOne").map_err(fail_msg)?.sp;
            if sp_after < 5_580_000 {
                return Err(fail_ev("insufficient SP after Young Keltir kill", format!("sp={sp_after}")));
            }
            admin_shop_buy(a, "clan-proofs", 1419, 1, timeout).map_err(fail_msg)?;
            admin_shop_buy(a, "clan-proofs", 3874, 1, timeout).map_err(fail_msg)?;
            admin_shop_buy(a, "clan-proofs", 3870, 1, timeout).map_err(fail_msg)?;

            talk_to_npc_at(a, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
            let _ = d9_send_bypass_html(a, "clan create ParityD9Clan", timeout).map_err(fail_msg)?;
            admin_teleport_and_appear(
                b,
                GRAND_MASTER_BITZ_SPOT.0 + 30,
                GRAND_MASTER_BITZ_SPOT.1,
                GRAND_MASTER_BITZ_SPOT.2,
                timeout,
            )
            .map_err(fail_msg)?;
            let sb = b.next_seq();
            a.request_join_pledge(ui_b.actor_id).map_err(fail_msg)?;
            let _ = b.wait_packet(sb, timeout, |p| p.opcode == Some(0x32)).map_err(fail_msg)?;
            b.request_answer_join_pledge(1).map_err(fail_msg)?;
            a.pump(Duration::from_millis(300));

            std::thread::sleep(Duration::from_millis(2100));
            let sa = a.next_seq();
            let sb = b.next_seq();
            let sc = c.next_seq();
            a.say("clan-hi", 4, None).map_err(fail_msg)?;
            let _ = a.wait_packet(sa, timeout, |p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.kind == 4 && s.text == "clan-hi")).map_err(fail_msg)?;
            let _ = b.wait_packet(sb, timeout, |p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.kind == 4 && s.text == "clan-hi")).map_err(fail_msg)?;
            c.pump(Duration::from_millis(120));
            if c.packets_from(sc).any(|p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.text == "clan-hi")) {
                return Err(fail_msg("clan chat leaked to outsider"));
            }

            // Upgrade ParityD9Clan Lv0 -> Lv4 (negative: Lv4 leader in party cannot open CC).
            for step in 1..=4i64 {
                let _ = d9_send_bypass_html(a, "clan level-up", timeout).map_err(fail_msg)?;
                let lvl = read_clan_ro(&db_path, "ParityD9Clan").map_err(fail_msg)?.map_or(-1, |r| r.level);
                if lvl != step {
                    return Err(fail_ev(format!("ParityD9Clan failed upgrade to Lv{step}"), format!("lvl={lvl}")));
                }
            }
            let sa_lv4_cc = a.next_seq();
            a.say(".cc create", 0, None).map_err(fail_msg)?;
            let _ = a
                .wait_packet(sa_lv4_cc, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev("Lv4 clan leader was allowed to create a Command Channel", e))?;

            // Upgrade to Lv5 and create Alliance ParityD9Ally; c creates ParityD9ClanB and joins via 0x82/0xa8/0x83.
            let _ = d9_send_bypass_html(a, "clan level-up", timeout).map_err(fail_msg)?;
            let lv5 = read_clan_ro(&db_path, "ParityD9Clan").map_err(fail_msg)?.map_or(-1, |r| r.level);
            if lv5 != 5 {
                return Err(fail_ev("ParityD9Clan failed upgrade to Lv5", format!("lvl={lv5}")));
            }
            let _ = d9_send_bypass_html(a, "clan ally-create ParityD9Ally", timeout).map_err(fail_msg)?;

            admin_set_level(c, 10, timeout).map_err(fail_msg)?;
            talk_to_npc_at(c, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout).map_err(fail_msg)?;
            let _ = d9_send_bypass_html(c, "clan create ParityD9ClanB", timeout).map_err(fail_msg)?;
            let sc_ask = c.next_seq();
            d9_request_join_ally(a, ui_c.actor_id).map_err(fail_msg)?;
            let _ = c
                .wait_packet(sc_ask, timeout, |p| p.opcode == Some(0xa8))
                .map_err(|e| fail_ev("AskJoinAlly (0xa8) missing on c", e))?;
            d9_request_answer_join_ally(c, 1).map_err(fail_msg)?;
            a.pump(Duration::from_millis(300));
            c.pump(Duration::from_millis(300));

            // 7. Ally (9): unallied d rejected; a <-> c delivered to a, b, c and excluded from d.
            admin_teleport_and_appear(
                d,
                GRAND_MASTER_BITZ_SPOT.0 - 30,
                GRAND_MASTER_BITZ_SPOT.1,
                GRAND_MASTER_BITZ_SPOT.2,
                timeout,
            )
            .map_err(fail_msg)?;
            std::thread::sleep(Duration::from_millis(2100));
            let sd_neg = d.next_seq();
            let sa_leak = a.next_seq();
            d.say("unallied-ally", 9, None).map_err(fail_msg)?;
            let _ = d
                .wait_packet(sd_neg, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev("unallied CHAT_ALLY missing ActionFailed", e))?;
            a.pump(Duration::from_millis(120));
            if a.packets_from(sa_leak).any(|p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.kind == 9 && s.text == "unallied-ally")) {
                return Err(fail_msg("unallied CHAT_ALLY leaked to alliance"));
            }
            let sa = a.next_seq();
            let sb = b.next_seq();
            let sc = c.next_seq();
            let sd = d.next_seq();
            a.say("ally-rally", 9, None).map_err(fail_msg)?;
            for (label, cli, sq) in [("leader", &mut *a, sa), ("clan_mate", &mut *b, sb), ("ally_clan", &mut *c, sc)] {
                let _ = cli
                    .wait_packet(sq, timeout, |p| {
                        p.opcode == Some(0x4a)
                            && decode_speak(&p.body).is_ok_and(|s| s.speaker_id == ui_a.actor_id && s.speaker == "HeadlessChOne" && s.kind == 9 && s.text == "ally-rally")
                    })
                    .map_err(|e| fail_ev(format!("CHAT_ALLY missing on {label}"), e))?;
            }
            d.pump(Duration::from_millis(120));
            if d.packets_from(sd).any(|p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.kind == 9 && s.text == "ally-rally")) {
                return Err(fail_msg("CHAT_ALLY leaked to unallied player d"));
            }
            let sa_reply = a.next_seq();
            c.say("ally-omw", 9, None).map_err(fail_msg)?;
            let _ = a
                .wait_packet(sa_reply, timeout, |p| {
                    p.opcode == Some(0x4a)
                        && decode_speak(&p.body).is_ok_and(|s| s.speaker_id == ui_c.actor_id && s.speaker == "HeadlessChThree" && s.kind == 9 && s.text == "ally-omw")
                })
                .map_err(|e| fail_ev("CHAT_ALLY reply from allied clan missing on a", e))?;

            // 8. Command Channel (15): Party1 (a+b) + Party2 (c+d), outsider e.
            let sd_pi = d.next_seq();
            c.ask_for_team_up("HeadlessChFour", 0).map_err(fail_msg)?;
            let _ = d.wait_packet(sd_pi, timeout, |p| p.opcode == Some(0x39)).map_err(fail_msg)?;
            d.answer_for_team_up(1).map_err(fail_msg)?;
            c.pump(Duration::from_millis(200));

            // Negative controls: non-leader b and Lv0 clan leader c cannot create CC.
            for (label, cli) in [("non_leader_b", &mut *b), ("lv0_leader_c", &mut *c)] {
                let s = cli.next_seq();
                cli.say(".cc create", 0, None).map_err(fail_msg)?;
                let _ = cli
                    .wait_packet(s, timeout, |p| p.opcode == Some(0x25))
                    .map_err(|e| fail_ev(format!("{label} .cc create was not rejected"), e))?;
            }
            // Lv5 leader a creates 1-party (inactive) CC -> CC chat MUST be rejected before 2nd party joins.
            let s_cc_open = a.next_seq();
            a.say(".cc create", 0, None).map_err(fail_msg)?;
            let _ = a
                .wait_packet(s_cc_open, timeout, |p| {
                    p.opcode == Some(0x4a)
                        && decode_speak(&p.body).is_ok_and(|sp| sp.kind == 10 && sp.text.contains("opened"))
                })
                .map_err(|e| fail_ev("Lv5 leader .cc create failed", e))?;

            std::thread::sleep(Duration::from_millis(2100));
            let s_inact = a.next_seq();
            a.say("cc-too-early", 15, None).map_err(fail_msg)?;
            let _ = a
                .wait_packet(s_inact, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev("inactive 1-party CC allowed CHAT_COMMAND_CHANNEL", e))?;

            // Non-party-leader invite rejected.
            let s_bad_inv = a.next_seq();
            a.say(".cc invite HeadlessChFour", 0, None).map_err(fail_msg)?;
            let _ = a
                .wait_packet(s_bad_inv, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev(".cc invite to non-party-leader was not rejected", e))?;

            // Invite Party 2 leader c; before accept, CC chat still rejected.
            let sc_inv = c.next_seq();
            a.say(".cc invite HeadlessChThree", 0, None).map_err(fail_msg)?;
            let _ = c
                .wait_packet(sc_inv, timeout, |p| {
                    p.opcode == Some(0x4a)
                        && decode_speak(&p.body).is_ok_and(|sp| sp.kind == 10 && sp.text.contains(".cc accept"))
                })
                .map_err(|e| fail_ev(".cc invite notification missing on c", e))?;
            let s_pre_acc = a.next_seq();
            a.say("cc-pre-accept", 15, None).map_err(fail_msg)?;
            let _ = a
                .wait_packet(s_pre_acc, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev("CC chat allowed before 2nd party accepted", e))?;

            // Accept -> active 2-party CC -> positive delivery to a, b, c, d; excluded from e.
            let sc_acc = c.next_seq();
            c.say(".cc accept", 0, None).map_err(fail_msg)?;
            let _ = c
                .wait_packet(sc_acc, timeout, |p| {
                    p.opcode == Some(0x4a)
                        && decode_speak(&p.body).is_ok_and(|sp| sp.kind == 10 && sp.text.contains("active=true"))
                })
                .map_err(|e| fail_ev(".cc accept did not activate command channel", e))?;

            let sa = a.next_seq();
            let sb = b.next_seq();
            let sc = c.next_seq();
            let sd = d.next_seq();
            let se = e_cli.next_seq();
            a.say("cc-pull", 15, None).map_err(fail_msg)?;
            for (label, cli, sq) in [("p1_lead", &mut *a, sa), ("p1_mem", &mut *b, sb), ("p2_lead", &mut *c, sc), ("p2_mem", &mut *d, sd)] {
                let _ = cli
                    .wait_packet(sq, timeout, |p| {
                        p.opcode == Some(0x4a)
                            && decode_speak(&p.body).is_ok_and(|s| s.speaker_id == ui_a.actor_id && s.speaker == "HeadlessChOne" && s.kind == 15 && s.text == "cc-pull")
                    })
                    .map_err(|e| fail_ev(format!("CHAT_COMMAND_CHANNEL missing on {label}"), e))?;
            }
            e_cli.pump(Duration::from_millis(120));
            if e_cli.packets_from(se).any(|p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.kind == 15 && s.text == "cc-pull")) {
                return Err(fail_msg("CHAT_COMMAND_CHANNEL leaked to outsider e"));
            }

            // Leave -> disbands (2 -> 1 parties) -> CC chat rejected again.
            let sc_lv = c.next_seq();
            c.say(".cc leave", 0, None).map_err(fail_msg)?;
            let _ = c
                .wait_packet(sc_lv, timeout, |p| {
                    p.opcode == Some(0x4a)
                        && decode_speak(&p.body).is_ok_and(|sp| sp.kind == 10 && sp.text.contains("disband_channel"))
                })
                .map_err(|e| fail_ev(".cc leave did not disband 2-party command channel", e))?;
            let s_post_lv = a.next_seq();
            a.say("cc-after-disband", 15, None).map_err(fail_msg)?;
            let _ = a
                .wait_packet(s_post_lv, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev("CHAT_COMMAND_CHANNEL allowed after disband", e))?;

            a.request_dismiss_party().map_err(fail_msg)?;
            c.request_dismiss_party().map_err(fail_msg)?;
            a.pump(Duration::from_millis(150));

            // 9. Hero Voice (17) positive via authentic 5-match Olympiad win + cycle rollover (zero SQL writes!).
            for cli in [&mut *a, &mut *b] {
                admin_set_level(cli, 76, timeout).map_err(fail_msg)?;
                admin_change_class(cli, 1, timeout).map_err(fail_msg)?;
                admin_change_class(cli, 2, timeout).map_err(fail_msg)?;
                admin_change_class(cli, 88, timeout).map_err(fail_msg)?;
            }
            d9_admin_grant_noblesse(a, "HeadlessChOne", timeout).map_err(fail_msg)?;
            d9_admin_grant_noblesse(b, "HeadlessChTwo", timeout).map_err(fail_msg)?;
            if let Ok(items) = admin_shop_buy(a, "weapon-s", 6364, 1, timeout)
                && let Some(wpn) = items.iter().find(|i| i.item_id == 6364)
            {
                a.use_item(wpn.object_id).map_err(fail_msg)?;
                a.pump(Duration::from_millis(150));
            }
            d9_admin_give_item(a, "HeadlessChOne", 1467, 500, timeout).map_err(fail_msg)?;
            a.auto_soulshot(1467, true).map_err(fail_msg)?;

            for match_idx in 1..=5 {
                let _ = admin_full_buff(a, timeout);
                talk_to_npc_at(a, OLYMPIAD_MANAGER_GODDARD_ID, OLYMPIAD_MANAGER_GODDARD_SPOT, timeout)
                    .map_err(|e| fail_ev(format!("match {match_idx}: talk Oly Mgr (a)"), e))?;
                let seq_r1 = a.next_seq();
                a.bypass("olympiad register-nonclassed").map_err(fail_msg)?;
                a.pump(Duration::from_millis(150));

                talk_to_npc_at(b, OLYMPIAD_MANAGER_GODDARD_ID, OLYMPIAD_MANAGER_GODDARD_SPOT, timeout)
                    .map_err(|e| fail_ev(format!("match {match_idx}: talk Oly Mgr (b)"), e))?;
                let seq_r2 = b.next_seq();
                b.bypass("olympiad register-nonclassed").map_err(fail_msg)?;

                let tp2_pkt = b
                    .wait_packet(seq_r2, timeout, |p| {
                        p.opcode == Some(0x28)
                            && decode_teleport_to_location(&p.body).is_ok_and(|t| t.target_id == ui_b.actor_id)
                    })
                    .map_err(|e| fail_ev(format!("match {match_idx}: b stadium teleport missing"), e))?;
                let tp2 = decode_teleport_to_location(&tp2_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;

                let _ = a
                    .wait_packet(seq_r1, Duration::from_secs(12), |p| {
                        p.opcode == Some(0x64)
                            && decode_system_message(&p.body).is_ok_and(|sm| {
                                sm.params.iter().any(|prm| matches!(prm, SysMsgParam::Text(t) if t == "Fight!"))
                            })
                    })
                    .map_err(|e| fail_ev(format!("match {match_idx}: Olympiad Fight! missing"), e))?;

                let seq_combat = a.next_seq();
                let _ = select_target(a, ui_b.actor_id, tp2.x, tp2.y, tp2.z, Duration::from_secs(4));
                let combat_dl = Instant::now() + Duration::from_secs(45);
                let mut last_send = Instant::now() - Duration::from_secs(2);
                let mut settled = false;
                while Instant::now() < combat_dl {
                    if last_send.elapsed() >= Duration::from_millis(1100) {
                        a.attack(ui_b.actor_id, tp2.x, tp2.y, tp2.z, false).map_err(fail_msg)?;
                        last_send = Instant::now();
                    }
                    let _ = a.poll_packet(Duration::from_millis(120));
                    b.pump(Duration::from_millis(40));
                    if a.packets_from(seq_combat).any(|p| d9_ex_sub_opcode(&p.body) == Some(0x2c)) {
                        settled = true;
                        break;
                    }
                }
                if !settled {
                    return Err(fail_msg(format!("Olympiad match {match_idx} did not settle")));
                }
                b.pump(Duration::from_millis(250));
            }
            let n1_post = d9_read_olympiad_noble_ro(&db_path, "HeadlessChOne").map_err(fail_msg)?;
            if !matches!(n1_post, Some((true, pts, 5, 5, 0)) if pts > 0) {
                return Err(fail_ev("HeadlessChOne missing 5-0 Olympiad record", format!("n1={n1_post:?}")));
            }

            // Restart same DB shifted +35d to trigger authentic Olympiad cycle settlement -> Hero standby.
            for slot in [&mut a_slot, &mut b_slot, &mut c_slot, &mut d_slot, &mut e_slot] {
                if let Some(mut cli) = slot.take() {
                    cli.logout_graceful(Duration::from_secs(2));
                }
            }
            harness
                .rewrite_ini_and_restart(&hero_ini, Duration::from_secs(45))
                .map_err(|e| fail_ev("restart server +35d for Olympiad hero cycle failed", e))?;
            let hero_port = harness.game_port();
            let hero_dl = Instant::now() + Duration::from_secs(15);
            let mut hero_ready = false;
            while Instant::now() < hero_dl {
                if d9_read_hero_ro(&db_path, "HeadlessChOne").map_err(fail_msg)? == Some((true, false)) {
                    hero_ready = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(150));
            }
            if !hero_ready {
                return Err(fail_ev(
                    "Olympiad rollover did not elect HeadlessChOne as standby Hero",
                    format!("{:?}", d9_read_hero_ro(&db_path, "HeadlessChOne")),
                ));
            }

            let (a_h, ui_ah) = login_or_create_char(hero_port, "headless_ch1", "HeadlessChOne", 0, timeout).map_err(fail_msg)?;
            a_slot = Some(a_h);
            let (b_h, _ui_bh) = login_or_create_char(hero_port, "headless_ch2", "HeadlessChTwo", 0, timeout).map_err(fail_msg)?;
            b_slot = Some(b_h);
            let (c_h, _ui_ch) = login_or_create_char(hero_port, "headless_ch3", "HeadlessChThree", 0, timeout).map_err(fail_msg)?;
            c_slot = Some(c_h);
            let (d_h, _ui_dh) = login_or_create_char(hero_port, "headless_ch4", "HeadlessChFour", 0, timeout).map_err(fail_msg)?;
            d_slot = Some(d_h);

            let a_h = a_slot.as_mut().ok_or_else(|| fail_msg("missing a_h"))?;
            let b_h = b_slot.as_mut().ok_or_else(|| fail_msg("missing b_h"))?;
            let c_h = c_slot.as_mut().ok_or_else(|| fail_msg("missing c_h"))?;
            let d_h = d_slot.as_mut().ok_or_else(|| fail_msg("missing d_h"))?;

            // Negative controls: non-hero b and standby (unactivated) hero a rejected on CHAT_HERO_VOICE (17).
            let sb_nh = b_h.next_seq();
            b_h.say("fake-hero", 17, None).map_err(fail_msg)?;
            let _ = b_h
                .wait_packet(sb_nh, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev("non-hero CHAT_HERO_VOICE missing ActionFailed", e))?;
            let sa_sb = a_h.next_seq();
            a_h.say("standby-hero", 17, None).map_err(fail_msg)?;
            let _ = a_h
                .wait_packet(sa_sb, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev("standby (unactivated) Hero allowed CHAT_HERO_VOICE", e))?;

            // Activate Hero at Monument of Heroes (8690), d blocks a, c moves far away.
            talk_to_npc_at(a_h, GODDARD_MONUMENT_HEROES_ID, GODDARD_MONUMENT_HEROES_SPOT, timeout).map_err(fail_msg)?;
            let act_html = d9_send_bypass_html(a_h, "olympiad activate", timeout).map_err(fail_msg)?;
            if d9_read_hero_ro(&db_path, "HeadlessChOne").map_err(fail_msg)? != Some((false, true)) {
                return Err(fail_ev("Hero activation at Monument 8690 failed", act_html));
            }
            let sd_blk = d_h.next_seq();
            d_h.request_block(0, Some("HeadlessChOne")).map_err(fail_msg)?;
            let _ = d_h
                .wait_packet(sd_blk, timeout, |p| {
                    p.opcode == Some(0x64)
                        && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 617)
                })
                .map_err(|e| fail_ev("d failed to block hero a", e))?;
            admin_teleport_and_appear(c_h, FAR_SPOT.0, FAR_SPOT.1, FAR_SPOT.2, timeout).map_err(fail_msg)?;
            std::thread::sleep(Duration::from_millis(2100));

            // Positive Hero Voice (17): global delivery to a, b, far c; suppressed on blocking d.
            let sa = a_h.next_seq();
            let sb = b_h.next_seq();
            let sc = c_h.next_seq();
            let sd = d_h.next_seq();
            a_h.say("hero-global", 17, None).map_err(fail_msg)?;
            for (label, cli, sq) in [("self", &mut *a_h, sa), ("near", &mut *b_h, sb), ("far", &mut *c_h, sc)] {
                let _ = cli
                    .wait_packet(sq, timeout, |p| {
                        p.opcode == Some(0x4a)
                            && decode_speak(&p.body).is_ok_and(|s| s.speaker_id == ui_ah.actor_id && s.speaker == "HeadlessChOne" && s.kind == 17 && s.text == "hero-global")
                    })
                    .map_err(|e| fail_ev(format!("CHAT_HERO_VOICE missing on {label}"), e))?;
            }
            d_h.pump(Duration::from_millis(150));
            if d_h.packets_from(sd).any(|p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.kind == 17 && s.text == "hero-global")) {
                return Err(fail_msg("CHAT_HERO_VOICE leaked to player who blocked the Hero"));
            }

            // Immediate 2nd Hero Voice rejected by 10s cooldown.
            let sa_cd = a_h.next_seq();
            let sc_cd = c_h.next_seq();
            a_h.say("hero-cd", 17, None).map_err(fail_msg)?;
            let _ = a_h
                .wait_packet(sa_cd, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev("2nd Hero Voice inside 10s cooldown was not rejected", e))?;
            c_h.pump(Duration::from_millis(120));
            if c_h.packets_from(sc_cd).any(|p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|s| s.kind == 17 && s.text == "hero-cd")) {
                return Err(fail_msg("cooldown-rejected Hero Voice leaked to far client"));
            }

            // 10. Flood guard: after clean 2s window, 6 rapid messages succeed and 7th is rejected.
            std::thread::sleep(Duration::from_millis(2100));
            for i in 0..6 {
                let s = c_h.next_seq();
                c_h.say(&format!("flood-{i}"), 0, None).map_err(fail_msg)?;
                let expected = format!("flood-{i}");
                let _ = c_h
                    .wait_packet(s, timeout, |p| {
                        p.opcode == Some(0x4a)
                            && decode_speak(&p.body).is_ok_and(|sp| sp.kind == 0 && sp.text == expected)
                    })
                    .map_err(|e| fail_ev(format!("flood msg {i} unexpectedly rejected"), e))?;
            }
            let s = c_h.next_seq();
            c_h.say("flood-burst", 0, None).map_err(fail_msg)?;
            let _ = c_h
                .wait_packet(s, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev("7th rapid chat message was not throttled by flood guard", e))?;

            Ok("All 9 C4 chat channels verified live unseeded (All/Shout/Trade/Whisper/Party/Clan/Ally/CommandChannel/HeroVoice) incl. Lv5 clan+ally, CC active+disband guards, 5-match Olympiad Hero rollover+Monument activation+block+10s cooldown, and flood guard".to_string())
        })();

        for slot in [&mut a_slot, &mut b_slot, &mut c_slot, &mut d_slot, &mut e_slot] {
            if let Some(mut cli) = slot.take() {
                cli.logout_graceful(Duration::from_secs(2));
            }
        }
        inner
    })();

    let stop = harness.stop_strict("chat_channels_all");
    match (res, stop) {
        (Ok(msg), Ok(_)) => Ok(msg),
        (Ok(_), Err(e)) => Err(fail_ev("chat_channels_all server shutdown failed", e)),
        (Err(e), _) => Err(e),
    }
}

pub(crate) fn wait_macro_batch(
    client: &mut C4WireClient,
    after_seq: u64,
    expected_count: usize,
    timeout: Duration,
) -> Result<(i32, Vec<crate::wire_client::MacroListEntry>), String> {
    let deadline = Instant::now() + timeout;
    let mut last_seen = after_seq;
    let mut entries = Vec::new();
    let mut batch_rev = None;
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(format!(
                "timed out waiting for MacroList (0xe7) batch: got {}/{expected_count} entries",
                entries.len()
            ));
        }
        for p in client.packets_from(last_seen) {
            last_seen = p.seq.saturating_add(1);
            if p.opcode != Some(0xe7) {
                continue;
            }
            let pkt = decode_macro_list(&p.body).map_err(|e| format!("decode MacroList: {e}"))?;
            if usize::from(pkt.count) != expected_count {
                return Err(format!(
                    "MacroList count mismatch: expected {expected_count}, got {} (rev={})",
                    pkt.count, pkt.revision
                ));
            }
            if let Some(prev_rev) = batch_rev {
                if pkt.revision != prev_rev {
                    return Err(format!(
                        "MacroList revision changed mid-batch: {prev_rev} -> {}",
                        pkt.revision
                    ));
                }
            } else {
                batch_rev = Some(pkt.revision);
            }
            if expected_count == 0 {
                if pkt.entry.is_some() {
                    return Err("empty MacroList (count=0) unexpectedly carried an entry".to_string());
                }
                return Ok((pkt.revision, entries));
            }
            if let Some(entry) = pkt.entry {
                entries.push(entry);
            } else {
                return Err(format!(
                    "MacroList (count={expected_count}) missing entry payload"
                ));
            }
            if entries.len() >= expected_count {
                return Ok((pkt.revision, entries));
            }
        }
        let rem = deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(80));
        let _ = client.poll_packet(rem)?;
    }
}

fn wait_show_board(
    client: &mut C4WireClient,
    after_seq: u64,
    timeout: Duration,
) -> Result<crate::wire_client::ShowBoardPacket, String> {
    let pkt = client.wait_packet(after_seq, timeout, |p| p.opcode == Some(0x6e))?;
    let sb = decode_show_board(&pkt.body).map_err(|e| format!("decode ShowBoard: {e}"))?;
    let expected_tabs = [
        "bypass _bbshome",
        "bypass _bbsgetfav",
        "bypass _bbsloc",
        "bypass _bbsclan",
        "bypass _bbsmemo",
        "bypass _bbsmail",
        "bypass _bbsfriends",
        "bypass _bbsaddfav",
    ];
    if sb.show != 1 || sb.page_id != "101" || sb.tabs.len() != 8 || sb.tabs.iter().map(String::as_str).ne(expected_tabs) {
        return Err(format!(
            "ShowBoard header mismatch: show={} page_id={:?} tabs={:?}",
            sb.show, sb.page_id, sb.tabs
        ));
    }
    Ok(sb)
}

fn wait_sysmsg_id(
    client: &mut C4WireClient,
    after_seq: u64,
    expected_id: i32,
    timeout: Duration,
) -> Result<crate::wire_client::SystemMessagePacket, String> {
    let pkt = client.wait_packet(after_seq, timeout, |p| {
        p.opcode == Some(0x64)
            && decode_system_message(&p.body).is_ok_and(|m| m.message_id == expected_id)
    })?;
    decode_system_message(&pkt.body).map_err(|e| format!("decode SystemMessage: {e}"))
}

fn check_d9_shortcut_execution(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut c, ui0) = login_or_create_char(game_port, "headless_sc1", "HeadlessScOne", 10, timeout)
        .map_err(fail_msg)?;
    let res = (|| -> Result<String, (String, Option<String>)> {
        let actor_id = ui0.actor_id;
        admin_set_level(&mut c, 10, timeout).map_err(fail_msg)?;

        // Inspect live SkillsList to pick one active skill and one passive skill.
        let s_sk = c.next_seq();
        c.send_raw(&[0x3f]).map_err(fail_msg)?;
        let sk_pkt = c
            .wait_packet(s_sk, timeout, |p| p.opcode == Some(0x58))
            .map_err(|e| fail_ev("SkillsList (0x58) missing", e))?;
        let skills = decode_skills_list(&sk_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        let active_skill = skills
            .skills
            .iter()
            .find(|sk| sk.passive == 0 && (sk.id == 1040 || sk.id == 1011))
            .or_else(|| skills.skills.iter().find(|sk| sk.passive == 0))
            .cloned()
            .ok_or_else(|| fail_msg("Human Mage Lv10 has no learned active skill for shortcut execution"))?;
        let passive_skill = skills
            .skills
            .iter()
            .find(|sk| sk.passive != 0)
            .cloned()
            .ok_or_else(|| fail_msg("Human Mage Lv10 has no passive skill for negative control"))?;

        // Acquire real Healing Potions (1061) via admin shop so the item shortcut points to a live object_id.
        let inv = admin_shop_buy(&mut c, "supply-potions", HEALING_POTION_ID, 3, timeout).map_err(fail_msg)?;
        let pot = inv
            .iter()
            .find(|it| it.item_id == HEALING_POTION_ID && it.amount >= 3)
            .ok_or_else(|| fail_msg("Healing Potion missing after admin_shop_buy"))?;
        let potion_obj_id = pot.object_id;
        let potion_qty_before = pot.amount;

        // Create a real macro via MacroMake (0xc1) with executable chat + posture commands.
        let s_mac = c.next_seq();
        c.macro_make(
            0,
            "ExecMac",
            "Shortcut macro",
            "EX",
            2,
            &[(1, 3, 0, 0, "macro-exec-ping"), (2, 1, 0, 0, "/sit")],
        )
        .map_err(fail_msg)?;
        let (_, mac_entries) = wait_macro_batch(&mut c, s_mac, 1, timeout).map_err(fail_msg)?;
        if mac_entries.len() != 1 {
            return Err(fail_ev("expected 1 created macro", format!("{mac_entries:?}")));
        }
        let created_cmds: Vec<(u8, &str)> = mac_entries[0]
            .commands
            .iter()
            .map(|cm| (cm.cmd_type, cm.command.as_str()))
            .collect();
        if created_cmds != vec![(3, "macro-exec-ping"), (1, "/sit")] {
            return Err(fail_ev("created macro commands mismatch", format!("{created_cmds:?}")));
        }
        let macro_id = mac_entries[0].id;

        // Register item (slot 0), skill (slot 1), and macro (slot 2) shortcuts.
        let s0 = c.next_seq();
        c.add_shortcut(1, 0, potion_obj_id, 0).map_err(fail_msg)?;
        let r0 = c
            .wait_packet(s0, timeout, |p| p.opcode == Some(0x44))
            .map_err(|e| fail_ev("item ShortCutRegister (0x44) missing", e))?;
        let e0 = decode_shortcut_register(&r0.body).map_err(|e| fail_msg(format!("{e}")))?;
        if (e0.kind, e0.slot, e0.id, e0.level) != (1, 0, potion_obj_id, None) {
            return Err(fail_ev("item ShortCutRegister mismatch", format!("{e0:?}")));
        }

        let s1 = c.next_seq();
        c.add_shortcut(2, 1, active_skill.id, 0).map_err(fail_msg)?;
        let r1 = c
            .wait_packet(s1, timeout, |p| p.opcode == Some(0x44))
            .map_err(|e| fail_ev("skill ShortCutRegister (0x44) missing", e))?;
        let e1 = decode_shortcut_register(&r1.body).map_err(|e| fail_msg(format!("{e}")))?;
        if (e1.kind, e1.slot, e1.id, e1.level) != (2, 1, active_skill.id, Some(active_skill.level)) {
            return Err(fail_ev("skill ShortCutRegister mismatch", format!("{e1:?}")));
        }
        let _ = c
            .wait_packet(s1, timeout, |p| p.opcode == Some(0xc1))
            .map_err(|e| fail_ev("SkillCoolTime (0xc1) missing after skill shortcut register", e))?;

        let s2 = c.next_seq();
        c.add_shortcut(4, 2, macro_id, 0).map_err(fail_msg)?;
        let r2 = c
            .wait_packet(s2, timeout, |p| p.opcode == Some(0x44))
            .map_err(|e| fail_ev("macro ShortCutRegister (0x44) missing", e))?;
        let e2 = decode_shortcut_register(&r2.body).map_err(|e| fail_msg(format!("{e}")))?;
        if (e2.kind, e2.slot, e2.id, e2.level) != (4, 2, macro_id, None) {
            return Err(fail_ev("macro ShortCutRegister mismatch", format!("{e2:?}")));
        }

        // Negative controls followed by a FIFO barrier on slot 8.
        c.add_shortcut(3, 120, 2, 0).map_err(fail_msg)?;
        c.add_shortcut(3, -1, 2, 0).map_err(fail_msg)?;
        c.add_shortcut(6, 5, 2, 0).map_err(fail_msg)?;
        c.add_shortcut(2, 6, passive_skill.id, 0).map_err(fail_msg)?;
        c.add_shortcut(2, 7, 99_999, 0).map_err(fail_msg)?;
        let s_bar = c.next_seq();
        c.add_shortcut(3, 8, 2, 0).map_err(fail_msg)?;
        let _ = c
            .wait_packet(s_bar, timeout, |p| {
                p.opcode == Some(0x44)
                    && decode_shortcut_register(&p.body).is_ok_and(|e| e.slot == 8)
            })
            .map_err(|e| fail_ev("FIFO barrier shortcut slot 8 missing", e))?;
        c.remove_shortcut(8).map_err(fail_msg)?;
        c.pump(Duration::from_millis(120));

        // Relog and verify ShortCutInit (0x45) + MacroList (0xe7) restore only valid slots.
        c.restart_to_lobby(timeout).map_err(fail_msg)?;
        let s_relog = c.next_seq();
        let ui_relog = c.enter_world(0, timeout).map_err(fail_msg)?;
        c.pump(Duration::from_millis(200));
        let init_pkt = c
            .packets_from(s_relog)
            .find(|p| p.opcode == Some(0x45))
            .ok_or_else(|| fail_msg("ShortCutInit (0x45) missing after relog"))?;
        let sc_init = decode_shortcut_init(&init_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        let restored_item = sc_init
            .shortcuts
            .iter()
            .find(|e| e.slot == 0)
            .cloned()
            .ok_or_else(|| fail_msg("item shortcut slot 0 missing after relog"))?;
        let restored_skill = sc_init
            .shortcuts
            .iter()
            .find(|e| e.slot == 1)
            .cloned()
            .ok_or_else(|| fail_msg("skill shortcut slot 1 missing after relog"))?;
        let restored_macro_sc = sc_init
            .shortcuts
            .iter()
            .find(|e| e.slot == 2)
            .cloned()
            .ok_or_else(|| fail_msg("macro shortcut slot 2 missing after relog"))?;
        for bad_slot in [5, 6, 7, 8, -1, 120] {
            if sc_init.shortcuts.iter().any(|e| e.slot == bad_slot) {
                return Err(fail_ev("invalid/removed shortcut persisted across relog", format!("slot={bad_slot}")));
            }
        }
        if (restored_item.kind, restored_item.id) != (1, potion_obj_id)
            || (restored_skill.kind, restored_skill.id, restored_skill.level) != (2, active_skill.id, Some(active_skill.level))
            || (restored_macro_sc.kind, restored_macro_sc.id) != (4, macro_id)
        {
            return Err(fail_ev(
                "restored shortcuts mismatch",
                format!("item={restored_item:?} skill={restored_skill:?} macro={restored_macro_sc:?}"),
            ));
        }
        let (_, relog_macros) = wait_macro_batch(&mut c, s_relog, 1, timeout).map_err(fail_msg)?;
        let restored_macro = relog_macros
            .into_iter()
            .find(|m| m.id == restored_macro_sc.id)
            .ok_or_else(|| fail_msg("macro shortcut target missing from relogged MacroList"))?;

        // Execute 1: Item shortcut (consume healing potion from restored shortcut object_id).
        let s_item = c.next_seq();
        c.use_item(restored_item.id).map_err(fail_msg)?;
        let inv_after_pkt = c
            .wait_packet(s_item, timeout, |p| {
                p.opcode == Some(0x1b)
                    && decode_items_list(&p.body).is_ok_and(|il| {
                        il.items
                            .iter()
                            .any(|it| it.object_id == restored_item.id && it.amount == potion_qty_before - 1)
                    })
            })
            .map_err(|e| fail_ev("item shortcut execution did not consume potion in ItemsList", e))?;
        let _ = decode_items_list(&inv_after_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;

        // Execute 2: Skill shortcut (select self and cast restored skill_id).
        select_target(&mut c, actor_id, ui_relog.x, ui_relog.y, ui_relog.z, timeout).map_err(fail_msg)?;
        let s_cast = c.next_seq();
        c.skill_use(restored_skill.id, false, false).map_err(fail_msg)?;
        let msu_pkt = c
            .wait_packet(s_cast, timeout, |p| {
                p.opcode == Some(0x48)
                    && decode_magic_skill_use(&p.body)
                        .is_ok_and(|m| m.actor_id == actor_id && m.skill_id == restored_skill.id)
            })
            .map_err(|e| fail_ev("skill shortcut execution did not emit MagicSkillUse (0x48)", e))?;
        let msu = decode_magic_skill_use(&msu_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        let cast_wait_ms = u64::try_from(msu.hit_time_ms.max(0)).unwrap_or(4_000).saturating_add(800);
        c.pump(Duration::from_millis(cast_wait_ms));

        // Execute 3: Macro shortcut (assert exact persisted commands and run BOTH live).
        let restored_cmds: Vec<(u8, &str)> = restored_macro
            .commands
            .iter()
            .map(|cm| (cm.cmd_type, cm.command.as_str()))
            .collect();
        if restored_cmds != vec![(3, "macro-exec-ping"), (1, "/sit")] {
            return Err(fail_ev(
                "relogged macro commands mismatch (expected chat + /sit)",
                format!("{restored_cmds:?}"),
            ));
        }
        let mut ran_macro_chat = false;
        let mut ran_macro_sit = false;
        for cmd in &restored_macro.commands {
            match cmd.cmd_type {
                3 => {
                    let s_say = c.next_seq();
                    c.say(&cmd.command, 0, None).map_err(fail_msg)?;
                    let _ = c
                        .wait_packet(s_say, timeout, |p| {
                            p.opcode == Some(0x4a)
                                && decode_speak(&p.body).is_ok_and(|sp| sp.text == "macro-exec-ping")
                        })
                        .map_err(|e| fail_ev("macro chat command did not broadcast exact text", e))?;
                    ran_macro_chat = true;
                }
                1 if cmd.command == "/sit" => {
                    let s_sit = c.next_seq();
                    c.change_wait_type(0).map_err(fail_msg)?;
                    let _ = c
                        .wait_packet(s_sit, timeout, |p| {
                            p.opcode == Some(0x2f)
                                && decode_change_wait_type(&p.body)
                                    .is_ok_and(|(oid, wt)| oid == actor_id && wt == 0)
                        })
                        .map_err(|e| fail_ev("macro /sit command did not emit ChangeWaitType(0)", e))?;
                    let s_stand = c.next_seq();
                    c.change_wait_type(1).map_err(fail_msg)?;
                    let _ = c
                        .wait_packet(s_stand, timeout, |p| {
                            p.opcode == Some(0x2f)
                                && decode_change_wait_type(&p.body)
                                    .is_ok_and(|(oid, wt)| oid == actor_id && wt == 1)
                        })
                        .map_err(|e| fail_ev("standing back up after macro /sit failed", e))?;
                    ran_macro_sit = true;
                }
                other => {
                    return Err(fail_ev("unexpected macro command in restored entry", format!("type={other} cmd={}", cmd.command)));
                }
            }
        }
        if !ran_macro_chat || !ran_macro_sit {
            return Err(fail_ev(
                "macro shortcut did not execute both stored commands",
                format!("ran_chat={ran_macro_chat}, ran_sit={ran_macro_sit}"),
            ));
        }

        // Remove slot 0 and delete macro -> verify slot 0 and kind=4 slot 2 vanish across relog while slot 1 stays.
        c.remove_shortcut(0).map_err(fail_msg)?;
        let s_del = c.next_seq();
        c.macro_delete(macro_id).map_err(fail_msg)?;
        let _ = wait_macro_batch(&mut c, s_del, 0, timeout).map_err(fail_msg)?;
        c.restart_to_lobby(timeout).map_err(fail_msg)?;
        let s_relog2 = c.next_seq();
        let _ = c.enter_world(0, timeout).map_err(fail_msg)?;
        c.pump(Duration::from_millis(200));
        let init2_pkt = c
            .packets_from(s_relog2)
            .find(|p| p.opcode == Some(0x45))
            .ok_or_else(|| fail_msg("ShortCutInit (0x45) missing on second relog"))?;
        let sc2 = decode_shortcut_init(&init2_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if sc2.shortcuts.iter().any(|e| e.slot == 0 || e.slot == 2) {
            return Err(fail_ev("deleted item/macro shortcut survived relog", format!("{:?}", sc2.shortcuts)));
        }
        if !sc2.shortcuts.iter().any(|e| e.slot == 1 && e.kind == 2 && e.id == active_skill.id) {
            return Err(fail_ev("skill shortcut slot 1 unexpectedly vanished", format!("{:?}", sc2.shortcuts)));
        }
        Ok(format!(
            "Item ({potion_obj_id}), skill ({}), and macro ({macro_id}) shortcuts registered, relog-restored, executed live, and cleaned up",
            active_skill.id
        ))
    })();
    c.logout_graceful(Duration::from_secs(2));
    res
}

fn check_d9_macro_overwrite_and_cap_48(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut c, _ui0) = login_or_create_char(game_port, "headless_mc1", "HeadlessMcOne", 0, timeout)
        .map_err(fail_msg)?;
    let res = (|| -> Result<String, (String, Option<String>)> {
        // 1. Create macro #1.
        let s1 = c.next_seq();
        c.macro_make(0, "First", "Initial", "F1", 1, &[(1, 3, 0, 0, "hello")])
            .map_err(fail_msg)?;
        let (_, m1) = wait_macro_batch(&mut c, s1, 1, timeout).map_err(fail_msg)?;
        let first_id = m1[0].id;
        if m1[0].name != "First" || m1[0].commands.len() != 1 {
            return Err(fail_ev("initial macro mismatch", format!("{:?}", m1[0])));
        }

        // 2. Overwrite macro #1 in place by id.
        let s_ow = c.next_seq();
        c.macro_make(
            first_id,
            "Overwritten",
            "Updated desc",
            "OVW",
            7,
            &[(1, 3, 0, 0, "one"), (2, 1, 0, 0, "/sit")],
        )
        .map_err(fail_msg)?;
        let (_, mow) = wait_macro_batch(&mut c, s_ow, 1, timeout).map_err(fail_msg)?;
        if mow[0].id != first_id
            || mow[0].name != "Overwritten"
            || mow[0].descr != "Updated desc"
            || mow[0].acronym != "OVW"
            || mow[0].icon != 7
            || mow[0].commands.len() != 2
        {
            return Err(fail_ev("macro overwrite did not update in place", format!("{:?}", mow[0])));
        }

        // 3. Create 47 more macros purely over TCP to reach exact 48/48 C4 cap.
        for idx in 2..=48 {
            let seq = c.next_seq();
            c.macro_make(0, &format!("M{idx}"), "", "", 1, &[(1, 3, 0, 0, "ok")])
                .map_err(fail_msg)?;
            let (_, batch) = wait_macro_batch(&mut c, seq, idx, timeout).map_err(fail_msg)?;
            if idx == 48 {
                let unique: BTreeSet<i32> = batch.iter().map(|m| m.id).collect();
                if unique.len() != 48 {
                    return Err(fail_ev("expected 48 unique macro IDs at cap", format!("unique={}", unique.len())));
                }
            }
        }

        // 4. Reject 49th macro, while overwrite of existing macro at 48/48 still succeeds (FIFO barrier).
        c.macro_make(0, "Cap49", "", "", 1, &[(1, 3, 0, 0, "no")]).map_err(fail_msg)?;
        let s_cap = c.next_seq();
        c.macro_make(first_id, "CapOverwrite", "AtCap", "CO", 5, &[(1, 3, 0, 0, "ok")])
            .map_err(fail_msg)?;
        let (_, at_cap) = wait_macro_batch(&mut c, s_cap, 48, timeout).map_err(fail_msg)?;
        if at_cap.iter().any(|m| m.name == "Cap49") {
            return Err(fail_msg("49th macro bypassed the C4 48-macro cap"));
        }
        if !at_cap.iter().any(|m| m.id == first_id && m.name == "CapOverwrite" && m.icon == 5) {
            return Err(fail_msg("overwrite at 48/48 failed to persist"));
        }

        // 5. Relog verifies all 48 macros persist cleanly.
        c.restart_to_lobby(timeout).map_err(fail_msg)?;
        let s_relog = c.next_seq();
        let _ = c.enter_world(0, timeout).map_err(fail_msg)?;
        let (_, relog_macros) = wait_macro_batch(&mut c, s_relog, 48, timeout).map_err(fail_msg)?;
        if relog_macros.iter().any(|m| m.name == "Cap49")
            || !relog_macros.iter().any(|m| m.id == first_id && m.name == "CapOverwrite")
        {
            return Err(fail_msg("relog MacroList did not match 48-cap state"));
        }

        // 6. Delete 1 macro -> 47, then create 1 new -> back to 48.
        let s_del = c.next_seq();
        c.macro_delete(first_id).map_err(fail_msg)?;
        let (_, after_del) = wait_macro_batch(&mut c, s_del, 47, timeout).map_err(fail_msg)?;
        if after_del.iter().any(|m| m.id == first_id) {
            return Err(fail_msg("deleted macro still present in MacroList"));
        }
        let s_readd = c.next_seq();
        c.macro_make(0, "PostDel", "", "", 2, &[(1, 3, 0, 0, "ok")]).map_err(fail_msg)?;
        let (_, after_readd) = wait_macro_batch(&mut c, s_readd, 48, timeout).map_err(fail_msg)?;
        if !after_readd.iter().any(|m| m.name == "PostDel") {
            return Err(fail_msg("new macro after delete failed to store"));
        }
        Ok("Macro overwrite by id, exact 48-cap enforcement (49th rejected, overwrite at cap allowed), relog persistence, and delete/re-add verified".to_string())
    })();
    c.logout_graceful(Duration::from_secs(2));
    res
}

fn check_d9_community_board(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut a, ui_a) = login_or_create_char(game_port, "headless_cb1", "HeadlessCbOne", 0, timeout)
        .map_err(fail_msg)?;
    let (mut b, ui_b) = login_or_create_char(game_port, "headless_cb2", "HeadlessCbTwo", 0, timeout)
        .map_err(|e| {
            a.logout_graceful(Duration::from_secs(2));
            fail_msg(e)
        })?;
    let res = (|| -> Result<String, (String, Option<String>)> {
        // 1. Open board with RequestShowBoard (0x57).
        let s0 = a.next_seq();
        a.request_show_board().map_err(fail_msg)?;
        let home = wait_show_board(&mut a, s0, timeout).map_err(fail_msg)?;
        if !home.html.contains("Community Board") || !home.html.contains("HeadlessCbOne") {
            return Err(fail_ev("home ShowBoard HTML missing expected content", home.html));
        }

        // 2. Region list (_bbsloc) & mail (_bbsmail).
        let s_loc = a.next_seq();
        a.bypass("_bbsloc").map_err(fail_msg)?;
        let loc = wait_show_board(&mut a, s_loc, timeout).map_err(fail_msg)?;
        if !loc.html.contains("Region List") || !loc.html.contains("HeadlessCbOne") || !loc.html.contains("HeadlessCbTwo") {
            return Err(fail_ev("_bbsloc missing online players", loc.html));
        }
        // Real persistent BBS mail E2E: invalid recipient guard, send, inbox [New], view + escape + [Read], ACL, relog, delete.
        let s_mail0 = a.next_seq();
        a.bypass("_bbsmail").map_err(fail_msg)?;
        let mail0 = wait_show_board(&mut a, s_mail0, timeout).map_err(fail_msg)?;
        if !mail0.html.contains("Mail Inbox") {
            return Err(fail_ev("_bbsmail missing inbox header", mail0.html));
        }
        let s_mbad = a.next_seq();
        a.bypass("_bbsmail send MissingTarget Hi|Body").map_err(fail_msg)?;
        let _ = a
            .wait_packet(s_mbad, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("mail to missing recipient did not emit ActionFailed", e))?;
        let s_msend = a.next_seq();
        let sb_mnotify = b.next_seq();
        a.bypass("_bbsmail send HeadlessCbTwo HelloMail|<img src=x>").map_err(fail_msg)?;
        let msent = wait_show_board(&mut a, s_msend, timeout).map_err(fail_msg)?;
        let mm_mail = "Mail #";
        let mail_idx = msent
            .html
            .find(mm_mail)
            .ok_or_else(|| fail_ev("mail send confirmation missing Mail #", msent.html.clone()))?;
        let mail_id_str: String = msent.html[mail_idx + mm_mail.len()..]
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .collect();
        let mail_id: i64 = mail_id_str
            .parse()
            .map_err(|e| fail_ev("invalid mail id", format!("{e}")))?;
        let _ = b
            .wait_packet(sb_mnotify, timeout, |p| {
                p.opcode == Some(0x4a)
                    && decode_speak(&p.body).is_ok_and(|sp| sp.text.contains("new Community Board mail"))
            })
            .map_err(|e| fail_ev("recipient did not receive live mail alert", e))?;
        let sb_inbox = b.next_seq();
        b.bypass("_bbsmail").map_err(fail_msg)?;
        let binbox = wait_show_board(&mut b, sb_inbox, timeout).map_err(fail_msg)?;
        if !binbox.html.contains("[New]") || !binbox.html.contains("HelloMail") {
            return Err(fail_ev("recipient inbox missing [New] mail", binbox.html));
        }
        let sb_mview = b.next_seq();
        b.bypass(&format!("_bbsmail view {mail_id}")).map_err(fail_msg)?;
        let bmview = wait_show_board(&mut b, sb_mview, timeout).map_err(fail_msg)?;
        if bmview.html.contains("<img") || !bmview.html.contains("&lt;img src=x&gt;") {
            return Err(fail_ev("mail view failed HTML escaping", bmview.html));
        }
        let sb_inbox_read = b.next_seq();
        b.bypass("_bbsmail").map_err(fail_msg)?;
        let binbox_read = wait_show_board(&mut b, sb_inbox_read, timeout).map_err(fail_msg)?;
        if !binbox_read.html.contains("[Read]") {
            return Err(fail_ev("reading mail did not flip [New] -> [Read]", binbox_read.html));
        }
        let sa_mdel_deny = a.next_seq();
        a.bypass(&format!("_bbsmail del {mail_id}")).map_err(fail_msg)?;
        let _ = a
            .wait_packet(sa_mdel_deny, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("sender deleting recipient mail copy was not refused", e))?;

        // 3. Friends tab (_bbsfriends) reflects live mutual friend online status.
        let s_inv = b.next_seq();
        a.friend_invite("HeadlessCbTwo").map_err(fail_msg)?;
        let _ = b
            .wait_packet(s_inv, timeout, |p| p.opcode == Some(0x7d))
            .map_err(|e| fail_ev("friend invite packet missing", e))?;
        b.answer_friend_invite(1).map_err(fail_msg)?;
        a.pump(Duration::from_millis(200));
        let s_fr = a.next_seq();
        a.bypass("_bbsfriends").map_err(fail_msg)?;
        let fr = wait_show_board(&mut a, s_fr, timeout).map_err(fail_msg)?;
        if !fr.html.contains("HeadlessCbTwo - Online") {
            return Err(fail_ev("_bbsfriends missing online friend", fr.html));
        }

        // 4. Clan board + leader-only notice ACL + HTML escaping.
        admin_set_level(&mut a, 20, timeout).map_err(fail_msg)?;
        admin_give_adena(&mut a, "HeadlessCbOne", 1_000_000, timeout).map_err(fail_msg)?;
        talk_to_npc_at(&mut a, 7026, (-83_326, 242_964, -3_718), timeout).map_err(fail_msg)?;
        a.bypass("clan create ParityCbClan").map_err(fail_msg)?;
        a.pump(Duration::from_millis(350));
        admin_teleport_and_appear(&mut b, -83_296, 242_964, -3_718, timeout).map_err(fail_msg)?;
        let sa_joined = a.next_seq();
        let sb_join = b.next_seq();
        a.request_join_pledge(ui_b.actor_id).map_err(fail_msg)?;
        let _ = b.wait_packet(sb_join, timeout, |p| p.opcode == Some(0x32)).map_err(fail_msg)?;
        b.request_answer_join_pledge(1).map_err(fail_msg)?;
        let _ = a
            .wait_packet(sa_joined, timeout, |p| p.opcode == Some(0x55))
            .map_err(|e| fail_ev("clan leader did not receive PledgeShowMemberListAdd (0x55) for HeadlessCbTwo", e))?;
        let sb_member_notice = b.next_seq();
        b.bypass("_bbsclan notice").map_err(fail_msg)?;
        let member_notice = wait_show_board(&mut b, sb_member_notice, timeout).map_err(fail_msg)?;
        if !member_notice.html.contains("Clan Notice - ParityCbClan") {
            return Err(fail_ev("HeadlessCbTwo did not actually join ParityCbClan", member_notice.html));
        }

        let s_clan = a.next_seq();
        a.bypass("_bbsclan").map_err(fail_msg)?;
        let clan_html = wait_show_board(&mut a, s_clan, timeout).map_err(fail_msg)?;
        let marker = "_bbsclan view ";
        let anchor = ">ParityCbClan</a>";
        let end_idx = clan_html
            .html
            .find(anchor)
            .ok_or_else(|| fail_ev("_bbsclan missing ParityCbClan link", clan_html.html.clone()))?;
        let prefix = &clan_html.html[..end_idx];
        let idx = prefix
            .rfind(marker)
            .ok_or_else(|| fail_ev("_bbsclan missing clan id before ParityCbClan", clan_html.html.clone()))?;
        let cid_str: String = prefix[idx + marker.len()..]
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .collect();
        let clan_id: i64 = cid_str
            .parse()
            .map_err(|e| fail_ev("invalid clan id in _bbsclan link", format!("{e}")))?;
        if !clan_html.html.contains("ParityCbClan</a> (Lv.0, 2 members)") {
            return Err(fail_ev("_bbsclan missing ParityCbClan with 2 members", clan_html.html));
        }
        let s_setn = a.next_seq();
        a.bypass("_bbsclan setnotice 1 Raid <script>x</script>").map_err(fail_msg)?;
        let setn_html = wait_show_board(&mut a, s_setn, timeout).map_err(fail_msg)?;
        if setn_html.html.contains("<script>") || !setn_html.html.contains("&lt;script&gt;x&lt;/script&gt;") {
            return Err(fail_ev("clan notice failed HTML escaping", setn_html.html));
        }
        let s_notice_tab = a.next_seq();
        a.bypass("_bbsclan notice").map_err(fail_msg)?;
        let notice_tab = wait_show_board(&mut a, s_notice_tab, timeout).map_err(fail_msg)?;
        if !notice_tab.html.contains("&lt;script&gt;x&lt;/script&gt;") {
            return Err(fail_ev("_bbsclan notice tab missing saved notice", notice_tab.html));
        }
        // Non-leader cannot update clan notice.
        let sb_deny = b.next_seq();
        b.bypass("_bbsclan setnotice 1 hacked").map_err(fail_msg)?;
        let _ = b
            .wait_packet(sb_deny, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("non-leader _bbsclan setnotice was not rejected with ActionFailed", e))?;
        let sb_view = b.next_seq();
        b.bypass(&format!("_bbsclan view {clan_id}")).map_err(fail_msg)?;
        let b_view = wait_show_board(&mut b, sb_view, timeout).map_err(fail_msg)?;
        if !b_view.html.contains("&lt;script&gt;x&lt;/script&gt;") || b_view.html.contains("hacked") {
            return Err(fail_ev("clan notice mismatch for clan member", b_view.html));
        }

        // 5. Memo board CRUD + owner isolation + invalid input refusal.
        let s_bad_memo = a.next_seq();
        a.bypass("_bbsmemo add no_pipe_here").map_err(fail_msg)?;
        let _ = a
            .wait_packet(s_bad_memo, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("malformed memo missing ActionFailed", e))?;
        let s_add_m = a.next_seq();
        a.bypass("_bbsmemo add TradeNote|WTS <sword>").map_err(fail_msg)?;
        let added_m = wait_show_board(&mut a, s_add_m, timeout).map_err(fail_msg)?;
        let mm = "Memo #";
        let midx = added_m
            .html
            .find(mm)
            .ok_or_else(|| fail_ev("memo save HTML missing Memo #", added_m.html.clone()))?;
        let mid_str: String = added_m.html[midx + mm.len()..]
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .collect();
        let memo_id: i64 = mid_str
            .parse()
            .map_err(|e| fail_ev("invalid memo id", format!("{e}")))?;
        if added_m.html.contains("<sword>") || !added_m.html.contains("&lt;sword&gt;") {
            return Err(fail_ev("memo body failed HTML escaping", added_m.html));
        }
        let sa_mview = a.next_seq();
        a.bypass(&format!("_bbsmemo view {memo_id}")).map_err(fail_msg)?;
        let amview = wait_show_board(&mut a, sa_mview, timeout).map_err(fail_msg)?;
        if !amview.html.contains("TradeNote")
            || !amview.html.contains(&format!("Memo #{memo_id}"))
            || amview.html.contains("<sword>")
            || !amview.html.contains("&lt;sword&gt;")
        {
            return Err(fail_ev("owner _bbsmemo view positive control failed", amview.html));
        }
        let sb_mview = b.next_seq();
        b.bypass(&format!("_bbsmemo view {memo_id}")).map_err(fail_msg)?;
        let _ = b
            .wait_packet(sb_mview, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("cross-player memo view was not refused", e))?;
        let sb_mdel = b.next_seq();
        b.bypass(&format!("_bbsmemo del {memo_id}")).map_err(fail_msg)?;
        let _ = b
            .wait_packet(sb_mdel, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("cross-player memo delete was not refused", e))?;

        // 6. Favorites add + unsafe bypass guard.
        let s_fav_bad = a.next_seq();
        a.bypass("_bbsaddfav Evil admin-give-adena").map_err(fail_msg)?;
        let _ = a
            .wait_packet(s_fav_bad, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("unsafe favorite target was not refused", e))?;
        let s_fav_ok = a.next_seq();
        a.bypass("_bbsaddfav Regions _bbsloc").map_err(fail_msg)?;
        let fav_html = wait_show_board(&mut a, s_fav_ok, timeout).map_err(fail_msg)?;
        if !fav_html.html.contains("Regions") || !fav_html.html.contains("bypass _bbsloc") {
            return Err(fail_ev("favorite did not appear after _bbsaddfav", fav_html.html));
        }

        // 7. Relog verifies memo, clan notice, and favorite persistence.
        a.restart_to_lobby(timeout).map_err(fail_msg)?;
        let _ = a.enter_world(0, timeout).map_err(fail_msg)?;
        let s_rmemo = a.next_seq();
        a.bypass("_bbsmemo").map_err(fail_msg)?;
        let rmemo = wait_show_board(&mut a, s_rmemo, timeout).map_err(fail_msg)?;
        if !rmemo.html.contains("TradeNote") {
            return Err(fail_ev("memo did not persist across relog", rmemo.html));
        }
        let s_rmemo_view = a.next_seq();
        a.bypass(&format!("_bbsmemo view {memo_id}")).map_err(fail_msg)?;
        let rmview = wait_show_board(&mut a, s_rmemo_view, timeout).map_err(fail_msg)?;
        if !rmview.html.contains("TradeNote") || !rmview.html.contains("&lt;sword&gt;") {
            return Err(fail_ev("owner _bbsmemo view after relog failed", rmview.html));
        }
        // Relog recipient b: verify BBS mail persists and delete cleans it up.
        b.restart_to_lobby(timeout).map_err(fail_msg)?;
        let _ = b.enter_world(0, timeout).map_err(fail_msg)?;
        let sb_rmail = b.next_seq();
        b.bypass(&format!("_bbsmail view {mail_id}")).map_err(fail_msg)?;
        let brmail = wait_show_board(&mut b, sb_rmail, timeout).map_err(fail_msg)?;
        if !brmail.html.contains("HelloMail") || !brmail.html.contains("&lt;img src=x&gt;") {
            return Err(fail_ev("BBS mail did not persist across relog", brmail.html));
        }
        let sb_delmail = b.next_seq();
        b.bypass(&format!("_bbsmail del {mail_id}")).map_err(fail_msg)?;
        let bdelmail = wait_show_board(&mut b, sb_delmail, timeout).map_err(fail_msg)?;
        if !bdelmail.html.contains("Mail Deleted") {
            return Err(fail_ev("BBS mail delete confirmation missing", bdelmail.html));
        }
        let sb_inbox2 = b.next_seq();
        b.bypass("_bbsmail").map_err(fail_msg)?;
        let binbox2 = wait_show_board(&mut b, sb_inbox2, timeout).map_err(fail_msg)?;
        if binbox2.html.contains("HelloMail") {
            return Err(fail_ev("deleted BBS mail still listed", binbox2.html));
        }
        let s_rfav = a.next_seq();
        a.bypass("_bbsgetfav").map_err(fail_msg)?;
        let rfav = wait_show_board(&mut a, s_rfav, timeout).map_err(fail_msg)?;
        if !rfav.html.contains("Regions") {
            return Err(fail_ev("favorite did not persist across relog", rfav.html));
        }
        let s_rclan = a.next_seq();
        a.bypass(&format!("_bbsclan view {clan_id}")).map_err(fail_msg)?;
        let rclan = wait_show_board(&mut a, s_rclan, timeout).map_err(fail_msg)?;
        if !rclan.html.contains("&lt;script&gt;x&lt;/script&gt;") {
            return Err(fail_ev("clan notice did not persist across relog", rclan.html));
        }
        let s_delm = a.next_seq();
        a.bypass(&format!("_bbsmemo del {memo_id}")).map_err(fail_msg)?;
        let delm = wait_show_board(&mut a, s_delm, timeout).map_err(fail_msg)?;
        if !delm.html.contains("Memo Deleted") {
            return Err(fail_ev("memo delete confirmation missing", delm.html));
        }
        let s_rmemo2 = a.next_seq();
        a.bypass("_bbsmemo").map_err(fail_msg)?;
        let rmemo2 = wait_show_board(&mut a, s_rmemo2, timeout).map_err(fail_msg)?;
        if rmemo2.html.contains("TradeNote") {
            return Err(fail_ev("deleted memo still listed", rmemo2.html));
        }
        let _ = ui_a;
        Ok("Community Board 0x57->0x6e tabs, region list, friends, clan notice ACL/escaping, memos owner isolation, favorites, and relog persistence verified".to_string())
    })();
    a.logout_graceful(Duration::from_secs(2));
    b.logout_graceful(Duration::from_secs(2));
    res
}

fn check_d9_petitions_gm(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut p1, _) = login_or_create_char(game_port, "headless_pt1", "HeadlessPtOne", 0, timeout)
        .map_err(fail_msg)?;
    let (mut gm, _) = login_or_create_char(game_port, "headless_pt2", "HeadlessPtTwo", 0, timeout)
        .map_err(|e| {
            p1.logout_graceful(Duration::from_secs(2));
            fail_msg(e)
        })?;
    let res = (|| -> Result<String, (String, Option<String>)> {
        // 1. Empty GM list (702) and cancel without petition (ActionFailed + 738).
        let s_gm0 = p1.next_seq();
        p1.request_gm_list().map_err(fail_msg)?;
        let _ = wait_sysmsg_id(&mut p1, s_gm0, 702, timeout)
            .map_err(|e| fail_ev("empty GMList did not emit SystemMessage 702", e))?;

        let s_c0 = p1.next_seq();
        p1.request_petition_cancel().map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_c0, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("cancel without petition missing ActionFailed", e))?;
        let _ = wait_sysmsg_id(&mut p1, s_c0, 738, timeout)
            .map_err(|e| fail_ev("cancel without petition missing SystemMessage 738", e))?;

        // 2. Invalid petition submissions + non-GM queue access denied.
        let s_inv1 = p1.next_seq();
        p1.request_petition("   ", 3).map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_inv1, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("empty petition missing ActionFailed", e))?;
        let s_inv2 = p1.next_seq();
        p1.request_petition("bad type", 99).map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_inv2, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("invalid petition kind missing ActionFailed", e))?;
        let s_noadm = p1.next_seq();
        p1.bypass("petition-gm list").map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_noadm, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("non-GM petition-gm list was not denied", e))?;
        p1.pump(Duration::from_millis(150));
        if p1.packets_from(s_noadm).any(|p| p.opcode == Some(0x0f)) {
            return Err(fail_msg("non-GM petition-gm list leaked NpcHtml (0x0f)"));
        }
        let s_noduty = p1.next_seq();
        p1.bypass("admin-gm-duty on").map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_noduty, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("non-GM admin-gm-duty on was not denied", e))?;
        p1.pump(Duration::from_millis(150));
        if p1.packets_from(s_noduty).any(|p| {
            p.opcode == Some(0x4a)
                && decode_speak(&p.body).is_ok_and(|sp| sp.text.contains("GM duty enabled"))
        }) {
            return Err(fail_msg("non-GM admin-gm-duty on unexpectedly enabled GM duty"));
        }
        let s_gm_still_empty = p1.next_seq();
        p1.request_gm_list().map_err(fail_msg)?;
        let _ = wait_sysmsg_id(&mut p1, s_gm_still_empty, 702, timeout)
            .map_err(|e| fail_ev("GMList not empty after denied non-GM admin-gm-duty", e))?;

        // 3. GM goes on duty via .admin -> GMList (0x81) emits 703 + 704(HeadlessPtTwo).
        let s_adm = gm.next_seq();
        gm.say(".admin", 0, None).map_err(fail_msg)?;
        let _ = gm
            .wait_packet(s_adm, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev(".admin panel missing", e))?;
        let s_duty = gm.next_seq();
        gm.bypass("admin-gm-duty on").map_err(fail_msg)?;
        let _ = gm
            .wait_packet(s_duty, timeout, |p| {
                p.opcode == Some(0x4a)
                    && decode_speak(&p.body).is_ok_and(|sp| sp.text.contains("GM duty enabled"))
            })
            .map_err(|e| fail_ev("admin-gm-duty on confirmation missing", e))?;
        let s_gml = p1.next_seq();
        p1.request_gm_list().map_err(fail_msg)?;
        let _ = wait_sysmsg_id(&mut p1, s_gml, 703, timeout)
            .map_err(|e| fail_ev("GMList missing header 703", e))?;
        let gm_entry = wait_sysmsg_id(&mut p1, s_gml, 704, timeout)
            .map_err(|e| fail_ev("GMList missing entry 704", e))?;
        if !matches!(gm_entry.params.first(), Some(SysMsgParam::Text(name)) if name == "HeadlessPtTwo") {
            return Err(fail_ev("GMList 704 name mismatch", format!("{gm_entry:?}")));
        }

        // 4. Submit petition (0x7f) -> 389 + GM alert, duplicate guard -> ActionFailed + 390.
        let s_sub = p1.next_seq();
        let s_gm_alert = gm.next_seq();
        p1.request_petition("Stuck <here>", 3).map_err(fail_msg)?;
        let acc = wait_sysmsg_id(&mut p1, s_sub, 389, timeout)
            .map_err(|e| fail_ev("petition submit missing SystemMessage 389", e))?;
        let pet_id = match acc.params.first() {
            Some(SysMsgParam::Int { value, .. }) if *value > 0 => *value,
            other => return Err(fail_ev("petition 389 missing positive id", format!("{other:?}"))),
        };
        let _ = gm
            .wait_packet(s_gm_alert, timeout, |p| {
                p.opcode == Some(0x4a)
                    && decode_speak(&p.body).is_ok_and(|sp| {
                        sp.text.contains(&format!("#{pet_id}")) && sp.text.contains("HeadlessPtOne")
                    })
            })
            .map_err(|e| fail_ev("on-duty GM did not receive petition notification", e))?;

        let s_dup = p1.next_seq();
        p1.request_petition("Second active", 3).map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_dup, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("duplicate active petition missing ActionFailed", e))?;
        let _ = wait_sysmsg_id(&mut p1, s_dup, 390, timeout)
            .map_err(|e| fail_ev("duplicate active petition missing SystemMessage 390", e))?;

        // 5. GM inspects queue (escaped HTML) & accepts petition -> petitioner notified.
        // Non-GM cannot accept or close an active petition.
        let s_noacc = p1.next_seq();
        let s_gm_noacc = gm.next_seq();
        p1.bypass(&format!("petition-gm accept {pet_id}")).map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_noacc, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("non-GM petition-gm accept was not denied", e))?;
        let s_nocls = p1.next_seq();
        p1.bypass(&format!("petition-gm close {pet_id}")).map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_nocls, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("non-GM petition-gm close was not denied", e))?;
        p1.pump(Duration::from_millis(150));
        gm.pump(Duration::from_millis(150));
        if p1.packets_from(s_noacc).any(|p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|sp| sp.text.contains("accepted petition") || sp.text.contains("closed petition")))
            || gm.packets_from(s_gm_noacc).any(|p| p.opcode == Some(0x4a) && decode_speak(&p.body).is_ok_and(|sp| sp.text.contains("in_progress") || sp.text.contains("closed")))
        {
            return Err(fail_msg("non-GM petition-gm accept/close mutated petition state"));
        }
        let s_q = gm.next_seq();
        gm.bypass("petition-gm list 0").map_err(fail_msg)?;
        let q_pkt = gm
            .wait_packet(s_q, timeout, |p| p.opcode == Some(0x0f))
            .map_err(|e| fail_ev("petition-gm list HTML missing", e))?;
        let q_html = decode_npc_html_message(&q_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if !q_html.html.contains(&format!("#{pet_id} [pending]"))
            || q_html.html.contains("<here>")
            || !q_html.html.contains("Stuck &lt;here&gt;")
        {
            return Err(fail_ev("petition-gm list HTML mismatch or unescaped content", q_html.html));
        }
        let s_p1_acc = p1.next_seq();
        gm.bypass(&format!("petition-gm accept {pet_id}")).map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_p1_acc, timeout, |p| {
                p.opcode == Some(0x4a)
                    && decode_speak(&p.body)
                        .is_ok_and(|sp| sp.text.contains(&format!("accepted petition #{pet_id}")))
            })
            .map_err(|e| fail_ev("petitioner not notified on GM accept", e))?;

        // 6. Relog keeps petition active; cancel returns 736 with remaining=4.
        p1.restart_to_lobby(timeout).map_err(fail_msg)?;
        let _ = p1.enter_world(0, timeout).map_err(fail_msg)?;
        let s_can = p1.next_seq();
        p1.request_petition_cancel().map_err(fail_msg)?;
        let can_msg = wait_sysmsg_id(&mut p1, s_can, 736, timeout)
            .map_err(|e| fail_ev("petition cancel missing SystemMessage 736", e))?;
        if !matches!(can_msg.params.first(), Some(SysMsgParam::Int { value: 4, .. })) {
            return Err(fail_ev("expected remaining_today=4 after 1st cancel", format!("{can_msg:?}")));
        }

        // 7. Exhaust daily quota (5/day): 3 submit+cancel, 5th closed by GM, 6th rejected with 733(5).
        for step in 2..=4 {
            let s_s = p1.next_seq();
            p1.request_petition(&format!("P{step}"), 1).map_err(fail_msg)?;
            let _ = wait_sysmsg_id(&mut p1, s_s, 389, timeout).map_err(fail_msg)?;
            let s_k = p1.next_seq();
            p1.request_petition_cancel().map_err(fail_msg)?;
            let km = wait_sysmsg_id(&mut p1, s_k, 736, timeout).map_err(fail_msg)?;
            let expected_rem = 5 - step;
            if !matches!(km.params.first(), Some(SysMsgParam::Int { value, .. }) if *value == expected_rem) {
                return Err(fail_ev("remaining quota mismatch", format!("step={step} got={km:?}")));
            }
        }
        let s_s5 = p1.next_seq();
        p1.request_petition("P5", 2).map_err(fail_msg)?;
        let m5 = wait_sysmsg_id(&mut p1, s_s5, 389, timeout).map_err(fail_msg)?;
        let p5_id = match m5.params.first() {
            Some(SysMsgParam::Int { value, .. }) if *value > 0 => *value,
            other => return Err(fail_ev("petition #5 missing id", format!("{other:?}"))),
        };
        let s_p1_cls = p1.next_seq();
        gm.bypass(&format!("petition-gm close {p5_id}")).map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_p1_cls, timeout, |p| {
                p.opcode == Some(0x4a)
                    && decode_speak(&p.body)
                        .is_ok_and(|sp| sp.text.contains(&format!("closed petition #{p5_id}")))
            })
            .map_err(|e| fail_ev("petitioner not notified on GM close", e))?;

        let s_s6 = p1.next_seq();
        p1.request_petition("P6", 1).map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_s6, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("6th daily petition missing ActionFailed", e))?;
        let m6 = wait_sysmsg_id(&mut p1, s_s6, 733, timeout)
            .map_err(|e| fail_ev("6th daily petition missing SystemMessage 733", e))?;
        if !matches!(m6.params.first(), Some(SysMsgParam::Int { value: 5, .. })) {
            return Err(fail_ev("SystemMessage 733 expected limit=5", format!("{m6:?}")));
        }

        // 8. GM leaves duty -> GMList returns 702 again.
        let s_off = gm.next_seq();
        gm.bypass("admin-gm-duty off").map_err(fail_msg)?;
        let _ = gm
            .wait_packet(s_off, timeout, |p| {
                p.opcode == Some(0x4a)
                    && decode_speak(&p.body).is_ok_and(|sp| sp.text.contains("GM duty disabled"))
            })
            .map_err(|e| fail_ev("admin-gm-duty off confirmation missing", e))?;
        let s_gm_end = p1.next_seq();
        p1.request_gm_list().map_err(fail_msg)?;
        let _ = wait_sysmsg_id(&mut p1, s_gm_end, 702, timeout)
            .map_err(|e| fail_ev("GMList after duty off did not return 702", e))?;

        Ok("Petitions 0x7f-0x81 submit/duplicate/cancel/daily-cap-5, GMList empty/active, and GM queue ACL/accept/close verified".to_string())
    })();
    p1.logout_graceful(Duration::from_secs(2));
    gm.logout_graceful(Duration::from_secs(2));
    res
}

fn item_count_in_items_list(client: &mut C4WireClient, since_seq: u64, item_id: i32, timeout: Duration) -> Result<i64, String> {
    let pkt = client.wait_packet(since_seq, timeout, |p| p.opcode == Some(0x1b))?;
    let items = decode_items_list(&pkt.body).map_err(|e| format!("decode ItemsList: {e}"))?;
    let total = items
        .items
        .into_iter()
        .filter(|it| it.item_id == item_id)
        .fold(0i64, |acc, it| acc.saturating_add(i64::from(it.amount)));
    Ok(total)
}

fn wait_user_info_boat_id(
    client: &mut C4WireClient,
    since_seq: u64,
    expected_boat_id: i32,
    timeout: Duration,
) -> Result<(i32, i32, i32, i32), String> {
    let pkt = client.wait_packet(since_seq, timeout, |p| {
        p.opcode == Some(0x04)
            && decode_user_info(&p.body).is_ok_and(|ui| ui.boat_id == expected_boat_id)
    })?;
    let ui = decode_user_info(&pkt.body).map_err(|e| format!("decode UserInfo: {e}"))?;
    Ok((ui.boat_id, ui.x, ui.y, ui.z))
}

fn send_raw_i32s(client: &mut C4WireClient, opcode: u8, fields: &[i32]) -> Result<(), String> {
    let mut body = Vec::with_capacity(1 + fields.len() * 4);
    body.push(opcode);
    for &f in fields {
        body.extend_from_slice(&f.to_le_bytes());
    }
    client.send_raw(&body)
}

fn send_get_on_vehicle(client: &mut C4WireClient, vehicle_id: i32, x: i32, y: i32, z: i32) -> Result<(), String> {
    send_raw_i32s(client, 0x42, &[vehicle_id, x, y, z])
}

fn send_get_off_vehicle(client: &mut C4WireClient, vehicle_id: i32, x: i32, y: i32, z: i32) -> Result<(), String> {
    send_raw_i32s(client, 0x43, &[vehicle_id, x, y, z])
}

#[allow(clippy::too_many_arguments)]
fn send_move_in_vehicle(
    client: &mut C4WireClient,
    vehicle_id: i32,
    dst_x: i32,
    dst_y: i32,
    dst_z: i32,
    orig_x: i32,
    orig_y: i32,
    orig_z: i32,
) -> Result<(), String> {
    send_raw_i32s(client, 0x5c, &[vehicle_id, dst_x, dst_y, dst_z, orig_x, orig_y, orig_z])
}

fn send_stop_in_vehicle(
    client: &mut C4WireClient,
    vehicle_id: i32,
    x: i32,
    y: i32,
    z: i32,
    head: i32,
) -> Result<(), String> {
    send_raw_i32s(client, 0x5d, &[vehicle_id, x, y, z, head])
}

fn send_validate_position(client: &mut C4WireClient, x: i32, y: i32, z: i32, head: i32, vehicle_id: i32) -> Result<(), String> {
    let mut w = PacketWriter::new(0x48);
    w.write_d(x).write_d(y).write_d(z).write_d(head).write_d(vehicle_id);
    client.send_packet(w)
}

fn check_d4_boats_vehicles(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    const BOAT_TI_GLUDIN: i32 = 600_001;
    const BOAT_TI_GIRAN: i32 = 600_002;
    const WHARF_FIRON_TI: i32 = 7047;
    const WHARF_CLANCY_GLUDIN: i32 = 7387;
    const WHARF_FELTON_GIRAN: i32 = 7879;
    const FIRON_SPOT: (i32, i32, i32) = (-97_131, 258_946, -3_622);
    const CLANCY_SPOT: (i32, i32, i32) = (-91_792, 149_968, -3_629);
    const FELTON_SPOT: (i32, i32, i32) = (48_564, 186_548, -3_445);
    const TI_DOCK_X: i32 = -96_622;
    const TI_DOCK_SPOT: (i32, i32, i32) = (-96_041, 261_133, -3_484);
    const SEA_UNDERWATER_Z: i32 = -3_850;
    // Exceeds the removed 2_000 ms periodic check interval so any regression emitting 0x5b is caught.
    const SAIL_NO_0X5B_WINDOW: Duration = Duration::from_millis(2_400);
    const GLUDIN_DOCK: (i32, i32, i32) = (-95_686, 150_576, -3_610);
    const GLUDIN_DISEMBARK: (i32, i32, i32) = (-95_000, 150_576, -3_610);
    const TICKET_TI_GLUDIN: i32 = 1074;
    const TICKET_GLUDIN_TI: i32 = 1075;
    const ADENA_ID: i32 = 57;

    let (mut p1, p1_ui) = login_or_create_char(game_port, "headless_bt1", "HeadlessBoatOne", 0, timeout)
        .map_err(fail_msg)?;
    let (mut p2, p2_ui) = login_or_create_char(game_port, "headless_bt2", "HeadlessBoatTwo", 0, timeout)
        .map_err(|e| {
            p1.logout_graceful(Duration::from_secs(2));
            fail_msg(e)
        })?;
    let p1_id = p1_ui.actor_id;
    let p2_id = p2_ui.actor_id;

    let res = (|| -> Result<String, (String, Option<String>)> {
        // 1. Negative guards before talking/GM: non-GM admin-boat and ticket buy without NPC.
        let s_noadm = p2.next_seq();
        p2.bypass(&format!("admin-boat depart {BOAT_TI_GLUDIN}")).map_err(fail_msg)?;
        let _ = p2
            .wait_packet(s_noadm, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("non-GM admin-boat depart was not rejected with ActionFailed", e))?;
        let s_notalk = p2.next_seq();
        p2.bypass(&format!("boat-buy-ticket {TICKET_TI_GLUDIN}")).map_err(fail_msg)?;
        let _ = p2
            .wait_packet(s_notalk, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("boat-buy-ticket without Wharf Manager talk was not rejected", e))?;

        // 2. Fund p1, deterministically dock boat 600001 at TI Harbor (immune to suite uptime > 60s),
        //    verify Felton (7879) preserves Quest 35 link, and buy Boat Ticket 1074 from Firon (7047).
        admin_give_adena(&mut p1, "HeadlessBoatOne", 50_000, timeout).map_err(fail_msg)?;
        let s_dock = p1.next_seq();
        p1.bypass(&format!("admin-boat dock {BOAT_TI_GLUDIN} ab")).map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_dock, timeout, |p| {
                p.opcode == Some(0x4a)
                    && decode_speak(&p.body).is_ok_and(|sp| sp.text.contains("docked."))
            })
            .map_err(|e| fail_ev("admin-boat dock 600001 ab confirmation missing", e))?;
        let (_, felton_html) = talk_to_npc_at(&mut p1, WHARF_FELTON_GIRAN, FELTON_SPOT, timeout).map_err(fail_msg)?;
        // Quest 35 (Felton 7879) is currently excluded in l2-quest-core/src/registry.rs
        // (kill target 135 has no world spawn); wharf HTML injects `7879-quest` whenever
        // `quests::handles_npc(7879)` is true (unit-tested in `vehicles.rs`).
        if !felton_html.contains("boat-buy-ticket 3946") {
            return Err(fail_ev("Felton Wharf Manager HTML missing ticket 3946 offer", felton_html));
        }
        let (_, firon_html) = talk_to_npc_at(&mut p1, WHARF_FIRON_TI, FIRON_SPOT, timeout).map_err(fail_msg)?;
        if !firon_html.contains("boat-buy-ticket 1074") || !firon_html.contains("boat-buy-ticket 3945") {
            return Err(fail_ev("Firon Wharf Manager HTML missing expected ticket offers", firon_html));
        }

        // Wrong-harbor ticket negative control (Gludin->TI ticket 1075 cannot be bought from Firon).
        let s_wrong_tkt = p1.next_seq();
        p1.bypass(&format!("boat-buy-ticket {TICKET_GLUDIN_TI}")).map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_wrong_tkt, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("wrong-harbor ticket buy at Firon was not rejected", e))?;

        let s_buy = p1.next_seq();
        p1.bypass(&format!("boat-buy-ticket {TICKET_TI_GLUDIN}")).map_err(fail_msg)?;
        let buy_pkt = p1
            .wait_packet(s_buy, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("ticket purchase missing ItemsList", e))?;
        let inv_after_buy = decode_items_list(&buy_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        let ticket_qty: i64 = inv_after_buy
            .items
            .iter()
            .filter(|it| it.item_id == TICKET_TI_GLUDIN)
            .fold(0, |a, it| a + i64::from(it.amount));
        let adena_after_buy: i64 = inv_after_buy
            .items
            .iter()
            .filter(|it| it.item_id == ADENA_ID)
            .fold(0, |a, it| a + i64::from(it.amount));
        if ticket_qty != 1 || adena_after_buy != 48_000 {
            return Err(fail_ev(
                "unexpected ticket/adena balance after Firon ticket purchase",
                format!("ticket_qty={ticket_qty} adena={adena_after_buy}"),
            ));
        }

        // 3. Out-of-range boarding negative control (standing by Firon ~2761u from dock).
        let s_oor = p1.next_seq();
        send_get_on_vehicle(&mut p1, BOAT_TI_GLUDIN, 10, 20, 0).map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_oor, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("out-of-range GetOnVehicle was not rejected", e))?;
        p1.pump(Duration::from_millis(120));
        if p1.packets_from(s_oor).any(|p| p.opcode == Some(0x5c)) {
            return Err(fail_msg("out-of-range GetOnVehicle unexpectedly emitted S->C 0x5c"));
        }

        // 4. Teleport both players to TI dock and confirm VehicleInfo (0x59) for boat 600001.
        let s_p1_tp = admin_teleport_and_appear(&mut p1, TI_DOCK_SPOT.0, TI_DOCK_SPOT.1, TI_DOCK_SPOT.2, timeout)
            .map_err(fail_msg)?;
        let info_pkt = p1
            .wait_packet(s_p1_tp, timeout, |p| {
                p.opcode == Some(0x59)
                    && decode_vehicle_info(&p.body).is_ok_and(|v| v.object_id == BOAT_TI_GLUDIN)
            })
            .map_err(|e| fail_ev("VehicleInfo (0x59) for boat 600001 missing at TI dock", e))?;
        let vinfo = decode_vehicle_info(&info_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if (vinfo.x - (-96_622)).abs() > 10 || (vinfo.y - 261_660).abs() > 10 {
            return Err(fail_ev("unexpected docked TI boat coordinates", format!("{vinfo:?}")));
        }
        let _ = admin_teleport_and_appear(&mut p2, TI_DOCK_SPOT.0, TI_DOCK_SPOT.1, TI_DOCK_SPOT.2, timeout)
            .map_err(fail_msg)?;

        // 5. Invalid boat IDs, disembark-when-not-aboard, and move-in-vehicle-when-not-aboard guards.
        for bad_id in [0, 699_999] {
            let s_bad = p1.next_seq();
            send_get_on_vehicle(&mut p1, bad_id, 0, 0, 0).map_err(fail_msg)?;
            let _ = p1
                .wait_packet(s_bad, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev("invalid boat GetOnVehicle not rejected", format!("id={bad_id}: {e}")))?;
            p1.pump(Duration::from_millis(80));
            if p1.packets_from(s_bad).any(|p| p.opcode == Some(0x5c)) {
                return Err(fail_ev("invalid boat emitted S->C 0x5c", format!("id={bad_id}")));
            }
        }
        let s_off0 = p1.next_seq();
        send_get_off_vehicle(&mut p1, BOAT_TI_GLUDIN, TI_DOCK_SPOT.0, TI_DOCK_SPOT.1, TI_DOCK_SPOT.2).map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_off0, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("GetOffVehicle while not aboard not rejected", e))?;
        let s_mv0 = p1.next_seq();
        send_move_in_vehicle(&mut p1, BOAT_TI_GLUDIN, 20, 20, 0, 0, 0, 0).map_err(fail_msg)?;
        let _ = p1
            .wait_packet(s_mv0, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("MoveToLocationInVehicle while not aboard not rejected", e))?;

        // 6. Positive boarding: p1 (with ticket) and p2 (without ticket); p2 sees p1's 0x5c broadcast.
        let s_p1_on = p1.next_seq();
        let s_p2_watch = p2.next_seq();
        send_get_on_vehicle(&mut p1, BOAT_TI_GLUDIN, 12, -34, 5).map_err(fail_msg)?;
        let on1_pkt = p1
            .wait_packet(s_p1_on, timeout, |p| {
                p.opcode == Some(0x5c)
                    && decode_get_on_vehicle(&p.body)
                        .is_ok_and(|m| m.char_id == p1_id && m.vehicle_id == BOAT_TI_GLUDIN)
            })
            .map_err(|e| fail_ev("p1 GetOnVehicle (0x5c) response missing", e))?;
        let on1 = decode_get_on_vehicle(&on1_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if on1.char_id != p1_id || on1.vehicle_id != BOAT_TI_GLUDIN || on1.rel_x != 12 || on1.rel_y != -34 || on1.rel_z != 5 {
            return Err(fail_ev("p1 GetOnVehicle payload mismatch", format!("{on1:?}")));
        }
        let _ = wait_user_info_boat_id(&mut p1, s_p1_on, BOAT_TI_GLUDIN, timeout)
            .map_err(|e| fail_ev("p1 UserInfo boat_id not set after boarding", e))?;
        let _watch_on1 = p2
            .wait_packet(s_p2_watch, timeout, |p| {
                p.opcode == Some(0x5c)
                    && decode_get_on_vehicle(&p.body).is_ok_and(|m| m.char_id == p1_id && m.vehicle_id == BOAT_TI_GLUDIN)
            })
            .map_err(|e| fail_ev("p2 did not observe p1 GetOnVehicle broadcast", e))?;

        let s_p2_on = p2.next_seq();
        send_get_on_vehicle(&mut p2, BOAT_TI_GLUDIN, -15, 25, 0).map_err(fail_msg)?;
        let on2_pkt = p2
            .wait_packet(s_p2_on, timeout, |p| {
                p.opcode == Some(0x5c)
                    && decode_get_on_vehicle(&p.body)
                        .is_ok_and(|m| m.char_id == p2_id && m.vehicle_id == BOAT_TI_GLUDIN)
            })
            .map_err(|e| fail_ev("p2 GetOnVehicle (0x5c) response missing", e))?;
        let on2 = decode_get_on_vehicle(&on2_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if on2.char_id != p2_id || on2.vehicle_id != BOAT_TI_GLUDIN {
            return Err(fail_ev("p2 GetOnVehicle payload mismatch", format!("{on2:?}")));
        }
        let _ = wait_user_info_boat_id(&mut p2, s_p2_on, BOAT_TI_GLUDIN, timeout)
            .map_err(|e| fail_ev("p2 UserInfo boat_id not set after boarding", e))?;

        // 6b. Buff/effect refresh while aboard keeps UserInfo boat_id == 600001 (effects/progression path).
        open_admin_panel(&mut p1, timeout).map_err(fail_msg)?;
        let s_buff = p1.next_seq();
        p1.bypass("admin-full-buff").map_err(fail_msg)?;
        let _ = wait_user_info_boat_id(&mut p1, s_buff, BOAT_TI_GLUDIN, timeout)
            .map_err(|e| fail_ev("UserInfo lost boat_id during admin-full-buff while aboard boat", e))?;

        // 7. Duplicate board, wrong-boat disembark, vertical Z-warp disembark, and land move blocked while aboard.
        let s_zwarp = p1.next_seq();
        send_get_off_vehicle(&mut p1, BOAT_TI_GLUDIN, TI_DOCK_SPOT.0, TI_DOCK_SPOT.1, -3_000).map_err(fail_msg)?;
        let _ = p1.wait_packet(s_zwarp, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("vertical Z-warp GetOffVehicle not rejected", e))?;
        let s_dup = p1.next_seq();
        send_get_on_vehicle(&mut p1, BOAT_TI_GLUDIN, 0, 0, 0).map_err(fail_msg)?;
        let _ = p1.wait_packet(s_dup, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("duplicate GetOnVehicle not rejected", e))?;
        let s_wrong_off = p1.next_seq();
        send_get_off_vehicle(&mut p1, BOAT_TI_GIRAN, TI_DOCK_SPOT.0, TI_DOCK_SPOT.1, TI_DOCK_SPOT.2).map_err(fail_msg)?;
        let _ = p1.wait_packet(s_wrong_off, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("wrong-boat GetOffVehicle not rejected", e))?;
        let s_land = p1.next_seq();
        p1.move_to(TI_DOCK_SPOT.0 + 100, TI_DOCK_SPOT.1, TI_DOCK_SPOT.2, TI_DOCK_SPOT.0, TI_DOCK_SPOT.1, TI_DOCK_SPOT.2)
            .map_err(fail_msg)?;
        let _ = p1.wait_packet(s_land, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("land MoveToLocation while aboard boat not rejected", e))?;

        // 8. In-vehicle movement (C->S 0x5c 29B -> S->C 0x71 clamped + authoritative orig), stop (C->S 0x5d -> S->C 0x72), validate (0x73).
        let s_mv = p1.next_seq();
        let s_p2_mv = p2.next_seq();
        send_move_in_vehicle(&mut p1, BOAT_TI_GLUDIN, 900, -25, 0, 0, 0, 0).map_err(fail_msg)?;
        let mv_pkt = p1
            .wait_packet(s_mv, timeout, |p| {
                p.opcode == Some(0x71)
                    && decode_move_to_location_in_vehicle(&p.body)
                        .is_ok_and(|m| m.char_id == p1_id && m.vehicle_id == BOAT_TI_GLUDIN)
            })
            .map_err(|e| fail_ev("MoveToLocationInVehicle (0x71) missing", e))?;
        let mv = decode_move_to_location_in_vehicle(&mv_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if mv.dst_x != 400 || mv.dst_y != -25 || mv.orig_x != 12 || mv.orig_y != -34 || mv.orig_z != 5 {
            return Err(fail_ev("MoveToLocationInVehicle clamp/orig mismatch", format!("{mv:?}")));
        }
        let _ = p2
            .wait_packet(s_p2_mv, timeout, |p| {
                p.opcode == Some(0x71)
                    && decode_move_to_location_in_vehicle(&p.body).is_ok_and(|m| m.char_id == p1_id && m.dst_x == 400)
            })
            .map_err(|e| fail_ev("p2 did not observe p1 MoveToLocationInVehicle broadcast", e))?;

        let s_st = p1.next_seq();
        send_stop_in_vehicle(&mut p1, BOAT_TI_GLUDIN, 80, -25, 0, 12_345).map_err(fail_msg)?;
        let st_pkt = p1
            .wait_packet(s_st, timeout, |p| {
                p.opcode == Some(0x72)
                    && decode_stop_move_in_vehicle(&p.body)
                        .is_ok_and(|m| m.char_id == p1_id && m.vehicle_id == BOAT_TI_GLUDIN)
            })
            .map_err(|e| fail_ev("StopMoveInVehicle (0x72) missing", e))?;
        let st = decode_stop_move_in_vehicle(&st_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if st.x != 80 || st.y != -25 || st.z != 0 || st.heading != 12_345 {
            return Err(fail_ev("StopMoveInVehicle payload mismatch", format!("{st:?}")));
        }

        let s_val = p1.next_seq();
        send_validate_position(&mut p1, 0, 0, 0, 0, 0).map_err(fail_msg)?;
        let val_pkt = p1
            .wait_packet(s_val, timeout, |p| {
                p.opcode == Some(0x73)
                    && decode_validate_location_in_vehicle(&p.body)
                        .is_ok_and(|m| m.char_id == p1_id && m.vehicle_id == BOAT_TI_GLUDIN)
            })
            .map_err(|e| fail_ev("ValidateLocationInVehicle (0x73) missing", e))?;
        let val = decode_validate_location_in_vehicle(&val_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if val.vehicle_id != BOAT_TI_GLUDIN || val.x != 80 || val.y != -25 || val.z != 0 {
            return Err(fail_ev("ValidateLocationInVehicle did not return authoritative deck pos", format!("{val:?}")));
        }

        // 9. Departure: ticketless p2 kicked off to TI dock; ticketed p1 loses 1 ticket and sails.
        open_admin_panel(&mut p1, timeout).map_err(fail_msg)?;
        let s_p1_dep = p1.next_seq();
        let s_p2_dep = p2.next_seq();
        p1.bypass(&format!("admin-boat depart {BOAT_TI_GLUDIN}")).map_err(fail_msg)?;

        let dep1_pkt = p1
            .wait_packet(s_p1_dep, timeout, |p| {
                p.opcode == Some(0x5a)
                    && decode_vehicle_departure(&p.body)
                        .is_ok_and(|m| m.object_id == BOAT_TI_GLUDIN)
            })
            .map_err(|e| fail_ev("p1 VehicleDeparture (0x5a) missing", e))?;
        let dep1 = decode_vehicle_departure(&dep1_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if dep1.object_id != BOAT_TI_GLUDIN || dep1.move_speed != 350 || dep1.dst_x != -113_580 || dep1.dst_y != 260_000 {
            return Err(fail_ev("VehicleDeparture payload mismatch", format!("{dep1:?}")));
        }
        let tickets_after_dep = item_count_in_items_list(&mut p1, s_p1_dep, TICKET_TI_GLUDIN, timeout)
            .map_err(|e| fail_ev("p1 post-departure ItemsList missing", e))?;
        if tickets_after_dep != 0 {
            return Err(fail_ev("p1 boat ticket 1074 was not consumed on departure", format!("qty={tickets_after_dep}")));
        }
        let _ = wait_user_info_boat_id(&mut p1, s_p1_dep, BOAT_TI_GLUDIN, timeout)
            .map_err(|e| fail_ev("p1 lost boat_id after departure refresh", e))?;

        let kick2_pkt = p2
            .wait_packet(s_p2_dep, timeout, |p| {
                p.opcode == Some(0x5d)
                    && decode_get_off_vehicle(&p.body).is_ok_and(|m| m.char_id == p2_id && m.vehicle_id == BOAT_TI_GLUDIN)
            })
            .map_err(|e| fail_ev("ticketless p2 was not kicked with GetOffVehicle (0x5d) on departure", e))?;
        let kick2 = decode_get_off_vehicle(&kick2_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if kick2.x != TI_DOCK_SPOT.0 || kick2.y != TI_DOCK_SPOT.1 {
            return Err(fail_ev("ticketless p2 kick coordinates mismatch", format!("{kick2:?}")));
        }
        let _ = wait_user_info_boat_id(&mut p2, s_p2_dep, 0, timeout)
            .map_err(|e| fail_ev("ticketless p2 UserInfo boat_id not cleared", e))?;

        // 10. Negative guards while sailing: cannot board or disembark mid-voyage.
        let s_board_mv = p2.next_seq();
        send_get_on_vehicle(&mut p2, BOAT_TI_GLUDIN, 0, 0, 0).map_err(fail_msg)?;
        let _ = p2.wait_packet(s_board_mv, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("boarding moving boat was not rejected", e))?;
        let s_off_mv = p1.next_seq();
        send_get_off_vehicle(&mut p1, BOAT_TI_GLUDIN, TI_DOCK_SPOT.0, TI_DOCK_SPOT.1, TI_DOCK_SPOT.2).map_err(fail_msg)?;
        let _ = p1.wait_packet(s_off_mv, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("disembarking moving boat mid-voyage was not rejected", e))?;

        // 11. Sail westward past the old 2_000 ms check interval, assert non-C4 S->C 0x5b is
        //     never emitted, and confirm live tick-driven boat motion via admin-boat status.
        p1.pump(SAIL_NO_0X5B_WINDOW);
        p2.pump(Duration::from_millis(120));
        if p1.packets_from(s_p1_dep).any(|p| p.opcode == Some(0x5b))
            || p2.packets_from(s_p2_dep).any(|p| p.opcode == Some(0x5b))
        {
            return Err(fail_msg("server unexpectedly emitted non-C4 S->C 0x5b during voyage"));
        }
        let s_status = p1.next_seq();
        p1.bypass("admin-boat status").map_err(fail_msg)?;
        let boat_prefix = format!("{BOAT_TI_GLUDIN}: ");
        let status_pkt = p1
            .wait_packet(s_status, timeout, |p| {
                p.opcode == Some(0x4a)
                    && crate::wire_client::decode_speak(&p.body)
                        .is_ok_and(|sp| sp.text.contains(&boat_prefix))
            })
            .map_err(|e| fail_ev("admin-boat status reply missing", e))?;
        let status_text = crate::wire_client::decode_speak(&status_pkt.body)
            .map_err(|e| fail_msg(format!("{e}")))?
            .text;
        let boat_status = status_text
            .split(" | ")
            .find(|seg| seg.starts_with(&boat_prefix))
            .ok_or_else(|| fail_ev("boat 600001 missing from admin-boat status", status_text.clone()))?;
        if !boat_status.contains("[sailing]") {
            return Err(fail_ev("boat 600001 not in sailing phase during voyage", boat_status.to_string()));
        }
        let coords_str = boat_status
            .split('(')
            .nth(1)
            .and_then(|s| s.split(')').next())
            .ok_or_else(|| fail_ev("boat 600001 coordinates missing in status", boat_status.to_string()))?;
        let coords: Vec<i32> = coords_str
            .split(',')
            .map(|part| part.trim().parse::<i32>())
            .collect::<Result<_, _>>()
            .map_err(|e| fail_ev("failed to parse boat 600001 status coordinates", format!("{boat_status}: {e}")))?;
        let (sea_x, sea_y) = match coords.as_slice() {
            &[x, y, _z] => (x, y),
            _ => return Err(fail_ev("unexpected boat 600001 coordinate tuple", boat_status.to_string())),
        };
        if sea_x >= TI_DOCK_X {
            return Err(fail_ev(
                "live tick-driven boat did not advance westward past TI dock",
                format!("sea_x={sea_x} expected<{TI_DOCK_X} status={boat_status}"),
            ));
        }
        // Send StopMove (0x36) mid-voyage west of TI_DOCK_X with underwater Z: must reply 0x72
        // (NOT land 0x47) and must NOT persist mid-ocean coordinates to SQLite.
        let s_stop_sea = p1.next_seq();
        p1.stop_move(sea_x + 80, sea_y - 25, SEA_UNDERWATER_Z, 5_000).map_err(fail_msg)?;
        let sea_stop_pkt = p1
            .wait_packet(s_stop_sea, timeout, |p| {
                p.opcode == Some(0x72)
                    && decode_stop_move_in_vehicle(&p.body)
                        .is_ok_and(|m| m.char_id == p1_id && m.vehicle_id == BOAT_TI_GLUDIN)
            })
            .map_err(|e| fail_ev("mid-voyage StopMove (0x36) did not return StopMoveInVehicle (0x72)", e))?;
        let sea_stop = decode_stop_move_in_vehicle(&sea_stop_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if sea_stop.vehicle_id != BOAT_TI_GLUDIN || sea_stop.x != 80 || sea_stop.y != -25 || sea_stop.z != 0 {
            return Err(fail_ev("mid-voyage StopMoveInVehicle offset mismatch", format!("{sea_stop:?}")));
        }
        p1.pump(Duration::from_millis(120));
        if p1.packets_from(s_stop_sea).any(|p| p.opcode == Some(0x47)) {
            return Err(fail_msg("mid-voyage StopMove (0x36) unexpectedly emitted land StopMove (0x47)"));
        }
        let ro_conn = crate::oracles::open_db_readonly(db_path)
            .map_err(|e| fail_ev("open_db_readonly mid-voyage failed", e))?;
        let (db_x, db_y, db_z): (i64, i64, i64) = ro_conn
            .query_row(
                "SELECT locX, locY, locZ FROM characters WHERE name = ?1",
                ["HeadlessBoatOne"],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|e| fail_ev("query mid-voyage character position failed", format!("{e}")))?;
        if (db_x, db_y, db_z) != (i64::from(TI_DOCK_SPOT.0), i64::from(TI_DOCK_SPOT.1), i64::from(TI_DOCK_SPOT.2)) {
            return Err(fail_ev(
                "mid-voyage SQLite position deviated from dry-land TI dock",
                format!("got=({db_x}, {db_y}, {db_z}) expected={TI_DOCK_SPOT:?}"),
            ));
        }

        // 12. Position p2 at Gludin pier (within 2000u AOI radius; Clancy sits 3941u away),
        //     arrive at Gludin Harbor, confirm AOI + CharInfo(boat_id), disembark + viewer broadcast,
        //     reject double disembark, confirm relog persistence, and verify Clancy (7387) return offer.
        open_admin_panel(&mut p2, timeout).map_err(fail_msg)?;
        let _ = admin_teleport_and_appear(&mut p2, GLUDIN_DISEMBARK.0, GLUDIN_DISEMBARK.1, GLUDIN_DISEMBARK.2, timeout)
            .map_err(fail_msg)?;
        let s_arr = p1.next_seq();
        let s_p2_arr = p2.next_seq();
        p1.bypass(&format!("admin-boat arrive {BOAT_TI_GLUDIN}")).map_err(fail_msg)?;
        let _arr_pkt = p1
            .wait_packet(s_arr, timeout, |p| {
                p.opcode == Some(0x59)
                    && decode_vehicle_info(&p.body)
                        .is_ok_and(|c| c.object_id == BOAT_TI_GLUDIN && c.x == GLUDIN_DOCK.0 && c.y == GLUDIN_DOCK.1)
            })
            .map_err(|e| fail_ev("arrival VehicleInfo (0x59) at Gludin dock missing", e))?;
        if p1.packets_from(s_arr).any(|p| p.opcode == Some(0x5b)) {
            return Err(fail_msg("server unexpectedly emitted non-C4 S->C 0x5b on boat arrival"));
        }
        let _p1_sees_p2 = p1
            .wait_packet(s_arr, timeout, |p| {
                p.opcode == Some(0x03)
                    && crate::wire_client::decode_char_info(&p.body)
                        .is_ok_and(|ci| ci.actor_id == p2_id)
            })
            .map_err(|e| fail_ev("Gludin pier viewer p2 did not appear via AOI on arrival", e))?;
        let _p2_sees_p1_boat = p2
            .wait_packet(s_p2_arr, timeout, |p| {
                p.opcode == Some(0x03)
                    && crate::wire_client::decode_char_info(&p.body)
                        .is_ok_and(|ci| ci.actor_id == p1_id && ci.boat_id == BOAT_TI_GLUDIN)
            })
            .map_err(|e| fail_ev("p2 CharInfo on arrival missing p1 boat_id == 600001", e))?;
        if p2.packets_from(s_p2_arr).any(|p| p.opcode == Some(0x5b)) {
            return Err(fail_msg("viewer p2 unexpectedly received non-C4 S->C 0x5b on boat arrival"));
        }

        let s_dis = p1.next_seq();
        let s_p2_dis = p2.next_seq();
        send_get_off_vehicle(&mut p1, BOAT_TI_GLUDIN, GLUDIN_DISEMBARK.0, GLUDIN_DISEMBARK.1, GLUDIN_DISEMBARK.2)
            .map_err(fail_msg)?;
        let off1_pkt = p1
            .wait_packet(s_dis, timeout, |p| {
                p.opcode == Some(0x5d)
                    && decode_get_off_vehicle(&p.body)
                        .is_ok_and(|m| m.char_id == p1_id && m.vehicle_id == BOAT_TI_GLUDIN)
            })
            .map_err(|e| fail_ev("p1 GetOffVehicle (0x5d) at Gludin missing", e))?;
        let off1 = decode_get_off_vehicle(&off1_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if off1.char_id != p1_id || off1.vehicle_id != BOAT_TI_GLUDIN || off1.x != GLUDIN_DISEMBARK.0 || off1.y != GLUDIN_DISEMBARK.1 {
            return Err(fail_ev("p1 Gludin GetOffVehicle payload mismatch", format!("{off1:?}")));
        }
        let _ = wait_user_info_boat_id(&mut p1, s_dis, 0, timeout)
            .map_err(|e| fail_ev("p1 UserInfo boat_id not cleared after disembark", e))?;
        let _p2_saw_off1 = p2
            .wait_packet(s_p2_dis, timeout, |p| {
                p.opcode == Some(0x5d)
                    && decode_get_off_vehicle(&p.body)
                        .is_ok_and(|m| m.char_id == p1_id && m.vehicle_id == BOAT_TI_GLUDIN && m.x == GLUDIN_DISEMBARK.0)
            })
            .map_err(|e| fail_ev("p2 did not observe p1 GetOffVehicle broadcast at Gludin", e))?;

        let s_dis2 = p1.next_seq();
        send_get_off_vehicle(&mut p1, BOAT_TI_GLUDIN, GLUDIN_DISEMBARK.0, GLUDIN_DISEMBARK.1, GLUDIN_DISEMBARK.2)
            .map_err(fail_msg)?;
        let _ = p1.wait_packet(s_dis2, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("double GetOffVehicle not rejected", e))?;

        p1.restart_to_lobby(timeout).map_err(fail_msg)?;
        let s_relog = p1.next_seq();
        let relog_ui = p1.enter_world(0, timeout).map_err(fail_msg)?;
        if relog_ui.boat_id != 0
            || (relog_ui.x - GLUDIN_DISEMBARK.0).abs() > 100
            || (relog_ui.y - GLUDIN_DISEMBARK.1).abs() > 100
        {
            return Err(fail_ev(
                "Gludin disembark position/boat_id did not persist across relog",
                format!("boat_id={} pos=({}, {}, {})", relog_ui.boat_id, relog_ui.x, relog_ui.y, relog_ui.z),
            ));
        }
        let tickets_relog = item_count_in_items_list(&mut p1, s_relog, TICKET_TI_GLUDIN, timeout)
            .map_err(|e| fail_ev("relog ItemsList missing", e))?;
        if tickets_relog != 0 {
            return Err(fail_ev("consumed ticket 1074 reappeared after relog", format!("qty={tickets_relog}")));
        }

        // Confirm Gludin Wharf Manager Clancy (7387) serves the return ticket 1075 offer.
        open_admin_panel(&mut p1, timeout).map_err(fail_msg)?;
        let (_, clancy_html) = talk_to_npc_at(&mut p1, WHARF_CLANCY_GLUDIN, CLANCY_SPOT, timeout).map_err(fail_msg)?;
        if !clancy_html.contains("boat-buy-ticket 1075") {
            return Err(fail_ev("Clancy Wharf Manager HTML missing return ticket 1075 offer", clancy_html));
        }

        Ok(format!(
            "Boats & Vehicles 0x59/0x5a/0x5c/0x5d/0x71-0x73 verified (ticket buy/consume, ticketless kick, live sea tick x={sea_x}, no 0x5b, Gludin arrival 0x59 + AOI + CharInfo boat_id + disembark/relog + Clancy 1075, all negative guards)"
        ))
    })();
    p1.logout_graceful(Duration::from_secs(2));
    p2.logout_graceful(Duration::from_secs(2));
    res
}

// ---------------------------------------------------------------------------
// D1 economy/stat parity checks (isolated dedicated accounts, zero SQL writes)
// ---------------------------------------------------------------------------

const SYMBOL_MAKER_MARSDEN_ID: i32 = 8046;
const SYMBOL_MAKER_MARSDEN_SPOT: (i32, i32, i32) = (-81_520, 152_256, -3_120);
const WOODEN_ARROW_ID: i32 = 17;
const SHORT_SWORD_ID: i32 = 1;
const CRAFTED_DAGGER_ID: i32 = 1306;
const DYE_STR1_CON_MINUS3_ID: i32 = 4445;
const SYMBOL_STR1_CON_MINUS3_ID: i32 = 1;
const HUMAN_FIGHTER_CLASS_ID: i32 = 0;
const WARRIOR_CLASS_ID: i32 = 1;
const GLADIATOR_CLASS_ID: i32 = 2;
const HUMAN_MYSTIC_CLASS_ID: i32 = 10;
const HUMAN_WIZARD_CLASS_ID: i32 = 11;
const DWARVEN_FIGHTER_CLASS_ID: i32 = 53;
const SELF_HEAL_SKILL_ID: i32 = 1216;
const GROUP_HEAL_SKILL_ID: i32 = 1027;
const SYSMSG_INVENTORY_FULL_ID: i32 = 129;
const SYSMSG_WEIGHT_LIMIT_ID: i32 = 422;

fn open_db_ro(db_path: &Path) -> Result<rusqlite::Connection, String> {
    crate::oracles::open_db_readonly(db_path)
}

fn read_item_row_ro(db_path: &Path, char_name: &str, item_obj_id: i32) -> Result<Option<(i32, i64, bool)>, String> {
    let conn = open_db_ro(db_path)?;
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT i.selfId, i.amount, i.equipped FROM items i \
         JOIN characters c ON c.id = i.characterId \
         WHERE c.name = ?1 AND i.id = ?2",
        rusqlite::params![char_name, i64::from(item_obj_id)],
        |r| Ok((r.get::<_, i32>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)? != 0)),
    )
    .optional()
    .map_err(|e| format!("read_item_row_ro({char_name}, {item_obj_id}): {e}"))
}

fn read_char_item_slots_ro(db_path: &Path, char_name: &str) -> Result<usize, String> {
    let conn = open_db_ro(db_path)?;
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM items i \
             JOIN characters c ON c.id = i.characterId \
             WHERE c.name = ?1 AND i.amount > 0",
            rusqlite::params![char_name],
            |r| r.get(0),
        )
        .map_err(|e| format!("read_char_item_slots_ro({char_name}): {e}"))?;
    Ok(count.max(0) as usize)
}

fn read_account_wh_slots_ro(db_path: &Path, account_name: &str) -> Result<usize, String> {
    let conn = open_db_ro(db_path)?;
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM account_warehouse_items \
             WHERE accountName = ?1 COLLATE NOCASE AND amount > 0",
            rusqlite::params![account_name],
            |r| r.get(0),
        )
        .map_err(|e| format!("read_account_wh_slots_ro({account_name}): {e}"))?;
    Ok(count.max(0) as usize)
}

fn fetch_admin_shop_ids(
    cli: &mut C4WireClient,
    category: &str,
    timeout: Duration,
) -> Result<(i32, Vec<i32>), String> {
    open_admin_panel(cli, timeout)?;
    let seq = cli.next_seq();
    cli.bypass(&format!("admin-shop {category}"))?;
    let pkt = cli
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x11))
        .map_err(|e| format!("admin-shop '{category}' wait PurchaseList: {e}"))?;
    let pl = decode_purchase_list(&pkt.body).map_err(|e| format!("decode PurchaseList: {e}"))?;
    Ok((pl.list_id, pl.entries.into_iter().map(|(id, _)| id).collect()))
}

fn send_purchase_many_raw(
    cli: &mut C4WireClient,
    list_id: i32,
    lines: &[(i32, i32)],
) -> Result<(), String> {
    let mut buy = Vec::with_capacity(9 + lines.len() * 8);
    buy.push(0x1f);
    buy.extend_from_slice(&list_id.to_le_bytes());
    buy.extend_from_slice(&(lines.len() as i32).to_le_bytes());
    for &(self_id, amount) in lines {
        buy.extend_from_slice(&self_id.to_le_bytes());
        buy.extend_from_slice(&amount.to_le_bytes());
    }
    cli.send_raw(&buy)
}

fn admin_shop_buy_many(
    cli: &mut C4WireClient,
    category: &str,
    lines: &[(i32, i32)],
    timeout: Duration,
) -> Result<Vec<ItemListEntry>, String> {
    let (list_id, available) = fetch_admin_shop_ids(cli, category, timeout)?;
    for &(self_id, _) in lines {
        if !available.contains(&self_id) {
            return Err(format!("admin-shop '{category}' missing item {self_id}"));
        }
    }
    let seq = cli.next_seq();
    send_purchase_many_raw(cli, list_id, lines)?;
    let pkt = cli
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("admin-shop '{category}' multi-buy wait ItemsList: {e}"))?;
    decode_items_list(&pkt.body)
        .map(|il| il.items)
        .map_err(|e| format!("decode ItemsList: {e}"))
}

fn request_items_list(cli: &mut C4WireClient, timeout: Duration) -> Result<Vec<ItemListEntry>, String> {
    let seq = cli.next_seq();
    cli.send_raw(&[0x0f])?;
    let pkt = cli
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x1b))
        .map_err(|e| format!("wait ItemsList(0x1b): {e}"))?;
    decode_items_list(&pkt.body)
        .map(|il| il.items)
        .map_err(|e| format!("decode ItemsList: {e}"))
}

fn request_ex_storage_max(cli: &mut C4WireClient, timeout: Duration) -> Result<crate::wire_client::ExStorageMaxCountPacket, String> {
    let seq = cli.next_seq();
    cli.request_skill_list()?;
    let pkt = cli
        .wait_packet(seq, timeout, crate::wire_client::is_ex_storage_max_count)
        .map_err(|e| format!("wait ExStorageMaxCount(0xfe:0x2e): {e}"))?;
    decode_ex_storage_max_count(&pkt.body).map_err(|e| format!("decode ExStorageMaxCount: {e}"))
}

fn request_live_user_info(cli: &mut C4WireClient, actor_id: i32, timeout: Duration) -> Result<crate::wire_client::UserInfoPacket, String> {
    cli.pump(Duration::from_millis(80));
    request_user_info(cli, actor_id, timeout)
}

const TEMPLE_PRIEST_SYLVAIN_ID: i32 = 7070;
const TEMPLE_PRIEST_SYLVAIN_SPOT: (i32, i32, i32) = (15_795, 142_347, -2_680);
const GRAND_MASTER_HANNAVALT_ID: i32 = 7109;
const GRAND_MASTER_HANNAVALT_SPOT: (i32, i32, i32) = (85_655, 146_471, -3_399);
const OL_MAHUM_CAPTAIN_ID: i32 = 211;
const OL_MAHUM_CAPTAIN_SPOT: (i32, i32, i32) = (38_127, 112_086, -1_576);
const MONSTER_EYE_SEARCHER_ID: i32 = 265;
const MONSTER_EYE_SEARCHER_SPOT: (i32, i32, i32) = (18_327, 141_472, -3_214);
const SPELLBOOK_DRAIN_HEALTH_ID: i32 = 1097;

fn read_char_class_level_ro(db_path: &Path, char_name: &str) -> Result<(i32, i32, i64), String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT classId, level, sp FROM characters WHERE name = ?1 COLLATE NOCASE",
        [char_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .map_err(|e| format!("read class/level/sp for {char_name}: {e}"))
}

fn read_char_skills_ro(db_path: &Path, char_id: i64) -> Result<Vec<(i32, i32)>, String> {
    let conn = open_db_readonly(db_path)?;
    let mut stmt = conn
        .prepare("SELECT selfId, level FROM skills WHERE characterId = ?1 ORDER BY selfId")
        .map_err(|e| format!("prepare skills: {e}"))?;
    let rows = stmt
        .query_map([char_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| format!("query skills: {e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("collect skills: {e}"))
}

fn read_item_total_ro(db_path: &Path, char_id: i64, item_self_id: i32) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(amount), 0) FROM items WHERE characterId = ?1 AND selfId = ?2",
        rusqlite::params![char_id, i64::from(item_self_id)],
        |r| r.get(0),
    )
    .map_err(|e| format!("read item total {item_self_id}: {e}"))
}

fn request_skills_list(c: &mut C4WireClient, timeout: Duration) -> Result<Vec<(i32, i32)>, String> {
    let seq = c.next_seq();
    c.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x3f))?;
    let pkt = c
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x58))
        .map_err(|e| format!("wait SkillsList(0x58): {e}"))?;
    let sl = decode_skills_list(&pkt.body).map_err(|e| format!("decode SkillsList: {e}"))?;
    Ok(sl.skills.into_iter().map(|s| (s.id, s.level)).collect())
}

fn request_user_info(c: &mut C4WireClient, actor_id: i32, timeout: Duration) -> Result<crate::wire_client::UserInfoPacket, String> {
    // Toggle walk/run twice via ActionUse (0x45, id=1) so gait is unchanged while
    // forcing a fresh UserInfo (0x04) without relying on unsolicited Appearing (0x30).
    let seq1 = c.next_seq();
    c.action_use(1, false, false)?;
    let _ = c
        .wait_packet(seq1, timeout, |p| {
            p.opcode == Some(0x04)
                && decode_user_info(&p.body).is_ok_and(|u| u.actor_id == actor_id)
        })
        .map_err(|e| format!("wait 1st UserInfo(0x04) via walk/run toggle for actor {actor_id}: {e}"))?;
    let seq2 = c.next_seq();
    c.action_use(1, false, false)?;
    let pkt = c
        .wait_packet(seq2, timeout, |p| {
            p.opcode == Some(0x04)
                && decode_user_info(&p.body).is_ok_and(|u| u.actor_id == actor_id)
        })
        .map_err(|e| format!("wait UserInfo(0x04) for actor {actor_id}: {e}"))?;
    decode_user_info(&pkt.body).map_err(|e| format!("decode UserInfo: {e}"))
}

fn assert_trash_refused_ro(
    cli: &mut C4WireClient,
    db_path: &Path,
    owner_name: &str,
    item_obj_id: i32,
    count: i32,
    expect_row: Option<(i32, i64, bool)>,
    label: &str,
    timeout: Duration,
) -> Result<(), (String, Option<String>)> {
    let seq = cli.next_seq();
    cli.trash_item(item_obj_id, count).map_err(fail_msg)?;
    let _ = cli
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x25))
        .map_err(|e| fail_ev(format!("{label}: expected ActionFailed(0x25)"), e))?;
    let actual = read_item_row_ro(db_path, owner_name, item_obj_id).map_err(fail_msg)?;
    if actual != expect_row {
        return Err(fail_msg(format!(
            "{label}: DB row mutated on refused trash: actual={actual:?} expected={expect_row:?}"
        )));
    }
    Ok(())
}

fn eff_run_spd(ui: &crate::wire_client::UserInfoPacket) -> f64 {
    f64::from(ui.run_spd) * ui.move_speed_mul
}

fn check_d1_item_destroy(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut c1, ui1) = login_or_create_char(game_port, "headless_id1", "TrashHero1", HUMAN_FIGHTER_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let (mut c2, _ui2) = login_or_create_char(game_port, "headless_id2", "TrashHero2", HUMAN_FIGHTER_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let res = (|| -> Result<String, (String, Option<String>)> {
        admin_teleport_and_appear(&mut c1, WAREHOUSE_WILFORD_SPOT.0, WAREHOUSE_WILFORD_SPOT.1, WAREHOUSE_WILFORD_SPOT.2, timeout)
            .map_err(fail_msg)?;
        admin_teleport_and_appear(&mut c2, WAREHOUSE_WILFORD_SPOT.0 + 40, WAREHOUSE_WILFORD_SPOT.1, WAREHOUSE_WILFORD_SPOT.2, timeout)
            .map_err(fail_msg)?;
        admin_give_adena(&mut c1, "TrashHero1", 10_000, timeout).map_err(fail_msg)?;

        let items = admin_shop_buy(&mut c1, "supply-arrows", WOODEN_ARROW_ID, 10, timeout)
            .map_err(fail_msg)?;
        let arrow_obj = items
            .iter()
            .find(|i| i.item_id == WOODEN_ARROW_ID)
            .ok_or_else(|| fail_msg("missing Wooden Arrow after buy"))?
            .object_id;
        let items = admin_shop_buy(&mut c1, "weapon-none", SHORT_SWORD_ID, 1, timeout)
            .map_err(fail_msg)?;
        let sword_obj = items
            .iter()
            .find(|i| i.item_id == SHORT_SWORD_ID && !i.equipped)
            .ok_or_else(|| fail_msg("missing unequipped Short Sword after buy"))?
            .object_id;
        let items = admin_shop_buy(&mut c1, "weapon-none", CRAFTED_DAGGER_ID, 1, timeout)
            .map_err(fail_msg)?;
        let dagger_obj = items
            .iter()
            .find(|i| i.item_id == CRAFTED_DAGGER_ID && !i.equipped)
            .ok_or_else(|| fail_msg("missing unequipped Crafted Dagger after buy"))?
            .object_id;

        // Equip Short Sword so equipped-item refusal is exercised live.
        let seq_eq = c1.next_seq();
        c1.use_item(sword_obj).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(seq_eq, timeout, |p| {
                p.opcode == Some(0x1b)
                    && decode_items_list(&p.body)
                        .is_ok_and(|il| il.items.iter().any(|i| i.object_id == sword_obj && i.equipped))
            })
            .map_err(|e| fail_ev("equip Short Sword did not reflect in ItemsList", e))?;

        let arrow_row = Some((WOODEN_ARROW_ID, 10i64, false));
        let sword_row = Some((SHORT_SWORD_ID, 1i64, true));
        let dagger_row = Some((CRAFTED_DAGGER_ID, 1i64, false));

        // 1. Invalid target / count / non-stackable count / cross-player ownership guards.
        assert_trash_refused_ro(&mut c1, db_path, "TrashHero1", 999_999, 1, None, "nonexistent item", timeout)?;
        assert_trash_refused_ro(&mut c1, db_path, "TrashHero1", arrow_obj, 0, arrow_row, "count=0", timeout)?;
        assert_trash_refused_ro(&mut c1, db_path, "TrashHero1", arrow_obj, -1, arrow_row, "count=-1", timeout)?;
        assert_trash_refused_ro(&mut c1, db_path, "TrashHero1", arrow_obj, 11, arrow_row, "count>owned", timeout)?;
        assert_trash_refused_ro(&mut c1, db_path, "TrashHero1", dagger_obj, 2, dagger_row, "non-stackable count=2", timeout)?;
        assert_trash_refused_ro(&mut c2, db_path, "TrashHero1", arrow_obj, 1, arrow_row, "cross-player destroy", timeout)?;

        // 2. Equipped item refusal.
        assert_trash_refused_ro(&mut c1, db_path, "TrashHero1", sword_obj, 1, sword_row, "equipped item", timeout)?;

        // 3. Active P2P trade refusal.
        let s2 = c2.next_seq();
        let s1_start = c1.next_seq();
        let s2_start = c2.next_seq();
        let ui2_live = request_live_user_info(&mut c2, _ui2.actor_id, timeout).map_err(fail_msg)?;
        c1.trade_request(ui2_live.actor_id).map_err(fail_msg)?;
        let _ = c2
            .wait_packet(s2, timeout, |p| p.opcode == Some(0x5e))
            .map_err(|e| fail_ev("TradeRequest did not emit SendTradeRequest(0x5e)", e))?;
        c2.answer_trade_request(1).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(s1_start, timeout, |p| p.opcode == Some(0x1e))
            .map_err(|e| fail_ev("c1 missing TradeStart(0x1e)", e))?;
        let _ = c2
            .wait_packet(s2_start, timeout, |p| p.opcode == Some(0x1e))
            .map_err(|e| fail_ev("c2 missing TradeStart(0x1e)", e))?;
        assert_trash_refused_ro(&mut c1, db_path, "TrashHero1", arrow_obj, 1, arrow_row, "active P2P trade", timeout)?;
        let s1_td = c1.next_seq();
        let s2_td = c2.next_seq();
        c1.trade_done(0).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(s1_td, timeout, |p| p.opcode == Some(0x22))
            .map_err(|e| fail_ev("c1 missing TradeDone(0x22) after cancel", e))?;
        let _ = c2
            .wait_packet(s2_td, timeout, |p| p.opcode == Some(0x22))
            .map_err(|e| fail_ev("c2 missing TradeDone(0x22) after cancel", e))?;

        // 4. Active private store refusal.
        let seq_ps_open = c1.next_seq();
        c1.private_store_manage_buy().map_err(fail_msg)?;
        let _ = c1
            .wait_packet(seq_ps_open, timeout, |p| p.opcode == Some(0xb7))
            .map_err(|e| fail_ev("private_store_manage_buy missing manage list", e))?;
        let seq_ps_set = c1.next_seq();
        c1.set_private_store_list_buy(&[(WOODEN_ARROW_ID, 0, 1, 1)]).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(seq_ps_set, timeout, |p| {
                p.opcode == Some(0x04)
                    && decode_user_info(&p.body).is_ok_and(|u| u.actor_id == ui1.actor_id && u.store_type != 0)
            })
            .map_err(|e| fail_ev("set_private_store_list_buy did not set store_type!=0", e))?;
        assert_trash_refused_ro(&mut c1, db_path, "TrashHero1", arrow_obj, 1, arrow_row, "active private store", timeout)?;
        let seq_ps_quit = c1.next_seq();
        c1.private_store_quit_buy().map_err(fail_msg)?;
        let _ = c1
            .wait_packet(seq_ps_quit, timeout, |p| {
                p.opcode == Some(0x04)
                    && decode_user_info(&p.body).is_ok_and(|u| u.actor_id == ui1.actor_id && u.store_type == 0)
            })
            .map_err(|e| fail_ev("private_store_quit_buy did not clear store_type", e))?;

        // 5. Active warehouse refusal.
        let _ = talk_to_npc_at(&mut c1, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout)
            .map_err(fail_msg)?;
        let seq_wh = c1.next_seq();
        c1.bypass("warehouse deposit").map_err(fail_msg)?;
        let _ = c1
            .wait_packet(seq_wh, timeout, |p| p.opcode == Some(0x41))
            .map_err(|e| fail_ev("warehouse deposit did not open 0x41", e))?;
        assert_trash_refused_ro(&mut c1, db_path, "TrashHero1", arrow_obj, 1, arrow_row, "active warehouse", timeout)?;
        // Opening admin panel cleanly clears active_warehouse on the session.
        open_admin_panel(&mut c1, timeout).map_err(fail_msg)?;

        // 6. Positive controls: partial stack decrement, full stack delete, unequip + non-stackable delete.
        let seq_p = c1.next_seq();
        c1.trash_item(arrow_obj, 4).map_err(fail_msg)?;
        let il_p = c1
            .wait_packet(seq_p, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("partial trash missing ItemsList(0x1b)", e))?;
        let _ = c1
            .wait_packet(seq_p, timeout, |p| {
                p.opcode == Some(0x0e)
                    && decode_status_update(&p.body).is_ok_and(|su| su.object_id == ui1.actor_id)
            })
            .map_err(|e| fail_ev("partial trash missing load StatusUpdate(0x0e)", e))?;
        let rem = decode_items_list(&il_p.body)
            .map_err(|e| fail_msg(format!("decode partial ItemsList: {e}")))?
            .items
            .into_iter()
            .find(|i| i.object_id == arrow_obj)
            .map(|i| i.amount);
        if rem != Some(6) {
            return Err(fail_msg(format!("partial trash expected 6 arrows, got {rem:?}")));
        }
        if read_item_row_ro(db_path, "TrashHero1", arrow_obj).map_err(fail_msg)? != Some((WOODEN_ARROW_ID, 6, false)) {
            return Err(fail_msg("partial trash DB row mismatch"));
        }

        let seq_f = c1.next_seq();
        c1.trash_item(arrow_obj, 6).map_err(fail_msg)?;
        let il_f = c1
            .wait_packet(seq_f, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("full stack trash missing ItemsList(0x1b)", e))?;
        if decode_items_list(&il_f.body)
            .map_err(|e| fail_msg(format!("decode full ItemsList: {e}")))?
            .items
            .iter()
            .any(|i| i.object_id == arrow_obj)
        {
            return Err(fail_msg("full stack trash left arrow in ItemsList"));
        }
        if read_item_row_ro(db_path, "TrashHero1", arrow_obj).map_err(fail_msg)?.is_some() {
            return Err(fail_msg("full stack trash left arrow in DB"));
        }

        // Unequip Short Sword and destroy it + Crafted Dagger.
        let seq_uneq = c1.next_seq();
        c1.use_item(sword_obj).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(seq_uneq, timeout, |p| {
                p.opcode == Some(0x1b)
                    && decode_items_list(&p.body)
                        .is_ok_and(|il| il.items.iter().any(|i| i.object_id == sword_obj && !i.equipped))
            })
            .map_err(|e| fail_ev("unequip Short Sword failed", e))?;
        for (obj, label) in [(sword_obj, "unequipped sword"), (dagger_obj, "dagger")] {
            let seq_d = c1.next_seq();
            c1.trash_item(obj, 1).map_err(fail_msg)?;
            let il_d = c1
                .wait_packet(seq_d, timeout, |p| p.opcode == Some(0x1b))
                .map_err(|e| fail_ev(format!("{label} trash missing ItemsList(0x1b)"), e))?;
            if decode_items_list(&il_d.body)
                .map_err(|e| fail_msg(format!("decode {label} ItemsList: {e}")))?
                .items
                .iter()
                .any(|i| i.object_id == obj)
            {
                return Err(fail_msg(format!("{label} remained in ItemsList after trash")));
            }
            if read_item_row_ro(db_path, "TrashHero1", obj).map_err(fail_msg)?.is_some() {
                return Err(fail_msg(format!("{label} remained in DB after trash")));
            }
        }

        // 7. Relog persistence check.
        c1.logout_graceful(Duration::from_secs(2));
        let (mut c1_re, _) = login_or_create_char(game_port, "headless_id1", "TrashHero1", HUMAN_FIGHTER_CLASS_ID, timeout)
            .map_err(fail_msg)?;
        let re_items = request_items_list(&mut c1_re, timeout).map_err(fail_msg)?;
        for gone in [arrow_obj, sword_obj, dagger_obj] {
            if re_items.iter().any(|i| i.object_id == gone) {
                c1_re.close_now();
                return Err(fail_msg(format!("deleted item {gone} reappeared after relog")));
            }
        }
        c1 = c1_re;
        Ok("0x59 guards (invalid/count/non-stack/cross-player/equipped/P2P-trade/private-store/warehouse) + partial/full/unequipped destroy + relog persistence verified".to_string())
    })();
    c1.logout_graceful(Duration::from_secs(2));
    c2.logout_graceful(Duration::from_secs(2));
    res
}

fn set_wait_type(
    cli: &mut C4WireClient,
    actor_id: i32,
    wait_type: i32,
    timeout: Duration,
) -> Result<(), (String, Option<String>)> {
    cli.pump(Duration::from_millis(50));
    let seq = cli.next_seq();
    let mut pkt = vec![0x1d];
    pkt.extend_from_slice(&wait_type.to_le_bytes());
    cli.send_raw(&pkt).map_err(fail_msg)?;
    let _ = cli
        .wait_packet(seq, timeout, |p| {
            p.opcode == Some(0x2f)
                && p.body.len() >= 9
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == actor_id
                && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]) == wait_type
        })
        .map_err(|e| fail_ev(format!("wait ChangeWaitType(0x2f, wait_type={wait_type})"), e))?;
    let _ = cli
        .wait_packet(seq, timeout, |p| {
            p.opcode == Some(0x04)
                && decode_user_info(&p.body).is_ok_and(|u| u.actor_id == actor_id)
        })
        .map_err(|e| fail_ev(format!("wait UserInfo(0x04) after ChangeWaitType(wait_type={wait_type})"), e))?;
    Ok(())
}

fn cast_skill_wait_start(
    cli: &mut C4WireClient,
    actor_id: i32,
    skill_id: i32,
    label: &str,
    timeout: Duration,
) -> Result<crate::wire_client::MagicSkillUsePacket, (String, Option<String>)> {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let seq_cast = cli.next_seq();
        cli.skill_use(skill_id, false, false).map_err(fail_msg)?;
        match cli.wait_packet(seq_cast, timeout.min(Duration::from_secs(2)), |p| {
            (p.opcode == Some(0x48)
                && decode_magic_skill_use(&p.body).is_ok_and(|m| m.actor_id == actor_id))
                || p.opcode == Some(0x25)
        }) {
            Ok(pkt) if pkt.opcode == Some(0x48) => {
                return decode_magic_skill_use(&pkt.body)
                    .map_err(|e| fail_msg(format!("{label}: decode MagicSkillUse: {e}")));
            }
            Ok(_) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(750));
            }
            Ok(_) => {
                return Err(fail_msg(format!("{label}: skill {skill_id} stayed blocked/on cooldown past 30s")));
            }
            Err(e) => {
                let ops: Vec<String> = cli.packets_from(seq_cast).map(|p| format!("{:?}", p.opcode)).collect();
                return Err(fail_ev(format!("{label}: skill {skill_id} cast failed"), format!("{e} ops={ops:?}")));
            }
        }
    }
}

/// Samples seated MP regeneration over exactly 4 complete discrete 3.0s `0x0e` ticks
/// (anchoring on the first tick after sitting so any partial pre-anchor tick is discarded).
/// On Lv 19 Human Mystic (MEN 39, rev_mp 1.2, level_mod 1.08, seated 1.5x => 0.9590 MP/s):
/// 4 ticks (12.0s) yield grade 0 ~{11,12}, grades 1 & 3 ~{5,6}, grade 4 ~{1,2}.
fn measure_seated_mp_regen_delta(
    cli: &mut C4WireClient,
    actor_id: i32,
    seated: &mut bool,
    label: &str,
    timeout: Duration,
) -> Result<i32, (String, Option<String>)> {
    let cur = request_live_user_info(cli, actor_id, timeout).map_err(fail_msg)?;
    if cur.mp + 18 >= cur.max_mp {
        if *seated {
            set_wait_type(cli, actor_id, 1, timeout)?;
            *seated = false;
        }
        let msu = cast_skill_wait_start(cli, actor_id, GROUP_HEAL_SKILL_ID, label, timeout)?;
        let wait_ms = u64::try_from(msu.hit_time_ms.max(0)).unwrap_or(7000).saturating_add(500);
        cli.pump(Duration::from_millis(wait_ms));
    }
    if !*seated {
        set_wait_type(cli, actor_id, 0, timeout)?;
        *seated = true;
    }
    let u_check = request_live_user_info(cli, actor_id, timeout).map_err(fail_msg)?;
    if u_check.mp + 15 >= u_check.max_mp {
        return Err(fail_msg(format!(
            "{label}: insufficient MP headroom before seated regen sampling ({}/{})",
            u_check.mp, u_check.max_mp
        )));
    }
    const COMPLETE_TICKS: usize = 4;
    const MIN_TICK_GAP: Duration = Duration::from_millis(1500);
    let mut cursor = cli.next_seq();
    let mut samples: Vec<(u128, i32)> = Vec::with_capacity(COMPLETE_TICKS + 1);
    let mut last_tick_at: Option<Instant> = None;
    let t0 = Instant::now();
    let deadline = t0 + Duration::from_secs(24);
    while Instant::now() < deadline && samples.len() <= COMPLETE_TICKS {
        let _ = cli.poll_packet(Duration::from_millis(80));
        let next_cur = cli.next_seq();
        for p in cli.packets_from(cursor) {
            if p.opcode == Some(0x0e)
                && let Ok(su) = decode_status_update(&p.body)
                && su.object_id == actor_id
                && let Some(&(_, mp_val)) = su.attrs.iter().find(|&&(a, _)| a == 11)
            {
                let now = Instant::now();
                if last_tick_at.is_none_or(|prev| now.duration_since(prev) >= MIN_TICK_GAP) {
                    samples.push((t0.elapsed().as_millis(), mp_val as i32));
                    last_tick_at = Some(now);
                    if samples.len() > COMPLETE_TICKS {
                        break;
                    }
                }
            }
        }
        cursor = next_cur;
    }
    if samples.len() <= COMPLETE_TICKS {
        return Err(fail_ev(
            format!("{label}: insufficient discrete 0x0e MP ticks (got {}, want {})", samples.len(), COMPLETE_TICKS + 1),
            format!("samples={samples:?} max_mp={}", u_check.max_mp),
        ));
    }
    let mp_start = samples[0].1;
    let mp_end = samples[COMPLETE_TICKS].1;
    let delta = mp_end - mp_start;
    if label == "grade 0" && delta < 8 {
        return Err(fail_msg(format!(
            "{label}: mp {mp_start}->{mp_end} (max {}), lvl={}, men={}, con={}, sit={}, samples={samples:?}",
            u_check.max_mp, u_check.level, u_check.men, u_check.con, *seated
        )));
    }
    Ok(delta)
}

fn check_d1_weight_penalties(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // Human Mystic (class 10, CON 27) => max_load = 67620 = exact 11270 Wooden Arrows (mass 6).
    let (mut cli, ui0) = login_or_create_char(game_port, "headless_wp1", "WeightHero1", HUMAN_MYSTIC_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let res = (|| -> Result<String, (String, Option<String>)> {
        let actor_id = ui0.actor_id;
        // Lv 19 Human Mystic has Group Heal (1027, 43 MP) + Self Heal (1216) and keeps
        // CON 27 (max_load = 67620 = exact 11270 Wooden Arrows) with 0.959 MP/s seated regen.
        admin_set_level(&mut cli, 19, timeout).map_err(fail_msg)?;
        // Clear starter items so arrow counts map to exact 0%..100% load ratios.
        let starter_items = request_items_list(&mut cli, timeout).map_err(fail_msg)?;
        for it in starter_items {
            if it.equipped {
                let sq = cli.next_seq();
                cli.use_item(it.object_id).map_err(fail_msg)?;
                let _ = cli.wait_packet(sq, timeout, |p| {
                    p.opcode == Some(0x1b)
                        && decode_items_list(&p.body)
                            .is_ok_and(|il| il.items.iter().any(|x| x.object_id == it.object_id && !x.equipped))
                }).map_err(fail_msg)?;
            }
            let sq = cli.next_seq();
            cli.trash_item(it.object_id, it.amount as i32).map_err(fail_msg)?;
            let _ = cli.wait_packet(sq, timeout, |p| p.opcode == Some(0x1b)).map_err(fail_msg)?;
        }
        let ui_base = request_live_user_info(&mut cli, actor_id, timeout).map_err(fail_msg)?;
        if ui_base.con != 27 {
            return Err(fail_msg(format!("expected CON 27 at Lv 19, got {}", ui_base.con)));
        }
        let base_eff_spd = eff_run_spd(&ui_base);
        let mut seated = false;

        let buy_expect_grade_unchanged = |cli: &mut C4WireClient, add_arrows: i32, current_grade: i32, label: &str| -> Result<(crate::wire_client::UserInfoPacket, i32), (String, Option<String>)> {
            let seq = cli.next_seq();
            let items = admin_shop_buy(cli, "supply-arrows", WOODEN_ARROW_ID, add_arrows, timeout)
                .map_err(fail_msg)?;
            let arrow_obj = items
                .iter()
                .find(|i| i.item_id == WOODEN_ARROW_ID)
                .ok_or_else(|| fail_msg(format!("{label}: missing Wooden Arrow")))?
                .object_id;
            if let Ok(pkt) = cli.wait_packet(seq, Duration::from_millis(350), |p| p.opcode == Some(0xf3)) {
                let g = decode_etc_status_update(&pkt.body)
                    .map_err(|e| fail_msg(format!("{label}: decode EtcStatusUpdate: {e}")))?[1];
                if g != current_grade {
                    return Err(fail_msg(format!(
                        "{label}: prematurely shifted weight grade from {current_grade} to {g}"
                    )));
                }
            }
            let ui = request_live_user_info(cli, actor_id, timeout).map_err(fail_msg)?;
            Ok((ui, arrow_obj))
        };
        let buy_expect_grade_shift = |cli: &mut C4WireClient, add_arrows: i32, expected_grade: i32, label: &str| -> Result<(crate::wire_client::UserInfoPacket, i32), (String, Option<String>)> {
            let seq = cli.next_seq();
            let items = admin_shop_buy(cli, "supply-arrows", WOODEN_ARROW_ID, add_arrows, timeout)
                .map_err(fail_msg)?;
            let arrow_obj = items
                .iter()
                .find(|i| i.item_id == WOODEN_ARROW_ID)
                .ok_or_else(|| fail_msg(format!("{label}: missing Wooden Arrow")))?
                .object_id;
            let pkt = cli
                .wait_packet(seq, timeout, |p| p.opcode == Some(0xf3))
                .map_err(|e| fail_ev(format!("{label}: missing EtcStatusUpdate(0xf3) for grade {expected_grade}"), e))?;
            let got_grade = decode_etc_status_update(&pkt.body)
                .map_err(|e| fail_msg(format!("{label}: decode EtcStatusUpdate: {e}")))?[1];
            if got_grade != expected_grade {
                return Err(fail_msg(format!(
                    "{label}: expected weight grade {expected_grade}, got {got_grade}"
                )));
            }
            let ui = request_live_user_info(cli, actor_id, timeout).map_err(fail_msg)?;
            Ok((ui, arrow_obj))
        };

        // Just below 50%: 5634 arrows = 33804 / 67620 (49.991%) -> stays grade 0.
        let (ui_g0, arrow_obj) = buy_expect_grade_unchanged(&mut cli, 5634, 0, "49.99% (grade 0)")?;
        if (eff_run_spd(&ui_g0) - base_eff_spd).abs() > 1.0 {
            return Err(fail_msg(format!("49.99% altered eff_run_spd: {:.1} vs {base_eff_spd:.1}", eff_run_spd(&ui_g0))));
        }
        let mp_g0 = measure_seated_mp_regen_delta(&mut cli, actor_id, &mut seated, "grade 0", timeout)?;
        if mp_g0 < 8 {
            return Err(fail_msg(format!("grade 0 seated MP regen ({mp_g0}) below expected 9..=10")));
        }

        // Exact 50.000%: 5635 arrows = 33810 / 67620 -> grade 1 (full speed, 50% regen).
        let (ui_g1, _) = buy_expect_grade_shift(&mut cli, 1, 1, "50.00% (grade 1)")?;
        if (eff_run_spd(&ui_g1) - base_eff_spd).abs() > 1.0 {
            return Err(fail_msg(format!("grade 1 altered eff_run_spd: {:.1} vs {base_eff_spd:.1}", eff_run_spd(&ui_g1))));
        }
        let mp_g1 = measure_seated_mp_regen_delta(&mut cli, actor_id, &mut seated, "grade 1", timeout)?;
        if mp_g1 >= mp_g0 || mp_g1 * 100 < mp_g0 * 35 || mp_g1 * 100 > mp_g0 * 65 {
            return Err(fail_msg(format!("grade 1 MP regen ({mp_g1}) not ~50% of grade 0 ({mp_g0})")));
        }

        // Just below canonical 66.6% (333/500): 7505 arrows = 45030 / 67620 (66.593%) -> stays grade 1.
        let _ = buy_expect_grade_unchanged(&mut cli, 1870, 1, "66.593% (7505 arrows, stays grade 1)")?;

        // At/above canonical 66.6% (333/500): 7506 arrows = 45036 / 67620 (66.602%) -> grade 2 (~50% run_spd).
        let (ui_g2, _) = buy_expect_grade_shift(&mut cli, 1, 2, "66.602% (7506 arrows, grade 2)")?;
        let g2_eff = eff_run_spd(&ui_g2);
        if g2_eff >= base_eff_spd || (g2_eff * 2.0 - base_eff_spd).abs() > 2.5 {
            return Err(fail_msg(format!("grade 2 eff_run_spd {g2_eff:.1} not ~half of {base_eff_spd:.1}")));
        }

        // Just below 80%: 9015 arrows = 54090 / 67620 (79.991%) -> stays grade 2.
        let _ = buy_expect_grade_unchanged(&mut cli, 1509, 2, "79.991% (stays grade 2)")?;

        // Exact 80.000%: 9016 arrows = 54096 / 67620 -> grade 3 (~50% run_spd, canonical 50% regen).
        let (ui_g3, _) = buy_expect_grade_shift(&mut cli, 1, 3, "80.00% (grade 3)")?;
        if (eff_run_spd(&ui_g3) - g2_eff).abs() > 1.0 {
            return Err(fail_msg(format!("grade 3 eff_run_spd {:.1} != grade 2 {g2_eff:.1}", eff_run_spd(&ui_g3))));
        }
        // Canonical C4 v2.1 keeps 50% regen at grade 3 (distinguishing it from frozen-parity 10%).
        let mp_g3 = measure_seated_mp_regen_delta(&mut cli, actor_id, &mut seated, "grade 3", timeout)?;
        if mp_g3 >= mp_g0 || mp_g3 * 100 < mp_g0 * 35 || mp_g3 * 100 > mp_g0 * 65 {
            return Err(fail_msg(format!("grade 3 MP regen ({mp_g3}) not ~50% of grade 0 ({mp_g0})")));
        }

        // Stand back up before testing mobility at grade 3 (99.991%) and immobility at grade 4 (100%).
        if seated {
            set_wait_type(&mut cli, actor_id, 1, timeout)?;
            seated = false;
        }
        // Just below 100%: 11269 arrows = 67614 / 67620 (99.991%) -> stays grade 3 (still mobile!).
        let (ui_g3_hi, _) = buy_expect_grade_unchanged(&mut cli, 2253, 3, "99.991% (stays grade 3)")?;
        let seq_mv_g3 = cli.next_seq();
        cli.move_to(ui_g3_hi.x + 80, ui_g3_hi.y, ui_g3_hi.z, ui_g3_hi.x, ui_g3_hi.y, ui_g3_hi.z).map_err(fail_msg)?;
        let _ = cli
            .wait_packet(seq_mv_g3, timeout, |p| {
                p.opcode == Some(0x01)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == actor_id
            })
            .map_err(|e| fail_ev("grade 3 (99.99%) unexpectedly blocked move_to", e))?;

        // Exact 100.000%: 11270 arrows = 67620 / 67620 -> grade 4 (zero wire run speed, move blocked, 10% regen, cast allowed).
        let (ui_g4, _) = buy_expect_grade_shift(&mut cli, 1, 4, "100.00% (grade 4)")?;
        if ui_g4.move_speed_mul.abs() > 1e-6 || eff_run_spd(&ui_g4).abs() > 1e-6 {
            return Err(fail_msg(format!(
                "grade 4 UserInfo expected wire move_speed_mul=0.0, got run_spd={} move_speed_mul={}",
                ui_g4.run_spd, ui_g4.move_speed_mul
            )));
        }
        let seq_mv = cli.next_seq();
        cli.move_to(ui_g4.x + 250, ui_g4.y, ui_g4.z, ui_g4.x, ui_g4.y, ui_g4.z).map_err(fail_msg)?;
        let _ = cli
            .wait_packet(seq_mv, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("grade 4 move was not rejected with ActionFailed(0x25)", e))?;
        if cli.packets_from(seq_mv).any(|p| p.opcode == Some(0x01) && p.body.len() >= 5 && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == actor_id) {
            return Err(fail_msg("grade 4 unexpectedly emitted MoveToLocation(0x01)"));
        }
        let mp_g4 = measure_seated_mp_regen_delta(&mut cli, actor_id, &mut seated, "grade 4", timeout)?;
        if mp_g4 >= mp_g1 || mp_g4 >= mp_g3 || mp_g4 * 100 > mp_g0 * 25 {
            return Err(fail_msg(format!("grade 4 MP regen ({mp_g4}) not ~10% of grade 0 ({mp_g0}) (g1={mp_g1}, g3={mp_g3})")));
        }
        if seated {
            set_wait_type(&mut cli, actor_id, 1, timeout)?;
            seated = false;
        }
        let _ = seated;
        // C4 v2.1: skill cast remains allowed at grade 4.
        let msu_g4 = cast_skill_wait_start(&mut cli, actor_id, SELF_HEAL_SKILL_ID, "grade 4 cast allowed", timeout)?;
        let wait_g4_ms = u64::try_from(msu_g4.hit_time_ms.max(0)).unwrap_or(5000).saturating_add(400);
        cli.pump(Duration::from_millis(wait_g4_ms));

        // Shop buy over max_load refused.
        let (list_id, _) = fetch_admin_shop_ids(&mut cli, "supply-arrows", timeout).map_err(fail_msg)?;
        let seq_over = cli.next_seq();
        send_purchase_many_raw(&mut cli, list_id, &[(WOODEN_ARROW_ID, 1)]).map_err(fail_msg)?;
        let _ = cli
            .wait_packet(seq_over, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("overweight shop buy was not rejected with ActionFailed(0x25)", e))?;

        // Ground pickup refusal at >100% weight via -3 CON henna (CON 27 -> 24, max_load 67620 -> 62100).
        let seq_t1 = cli.next_seq();
        cli.trash_item(arrow_obj, 500).map_err(fail_msg)?; // 10770 arrows = 64620 load
        let _ = cli.wait_packet(seq_t1, timeout, |p| p.opcode == Some(0x1b)).map_err(fail_msg)?;
        admin_set_level(&mut cli, 20, timeout).map_err(fail_msg)?;
        admin_change_class(&mut cli, HUMAN_WIZARD_CLASS_ID, timeout).map_err(fail_msg)?;
        admin_give_adena(&mut cli, "WeightHero1", 100_000, timeout).map_err(fail_msg)?;
        let _ = admin_shop_buy(&mut cli, "tattoo-dyes", DYE_STR1_CON_MINUS3_ID, 10, timeout).map_err(fail_msg)?;
        let _ = talk_to_npc_at(&mut cli, SYMBOL_MAKER_MARSDEN_ID, SYMBOL_MAKER_MARSDEN_SPOT, timeout).map_err(fail_msg)?;
        let seq_h = cli.next_seq();
        cli.henna_equip(SYMBOL_STR1_CON_MINUS3_ID).map_err(fail_msg)?;
        let h_etc = cli
            .wait_packet(seq_h, timeout, |p| p.opcode == Some(0xf3))
            .map_err(|e| fail_ev("CON-3 henna equip did not trigger grade-4 EtcStatusUpdate", e))?;
        let h_grade = decode_etc_status_update(&h_etc.body)
            .map_err(|e| fail_msg(format!("CON-3 henna decode EtcStatusUpdate: {e}")))?[1];
        if h_grade != 4 {
            return Err(fail_msg(format!("CON-3 henna expected weight grade 4, got {h_grade}")));
        }
        let ui_henna = request_live_user_info(&mut cli, actor_id, timeout).map_err(fail_msg)?;
        let seq_drop = cli.next_seq();
        cli.drop_item(arrow_obj, 1, ui_henna.x, ui_henna.y, ui_henna.z).map_err(fail_msg)?;
        let drop_pkt = cli
            .wait_packet(seq_drop, timeout, |p| {
                p.opcode == Some(0x0b)
                    && decode_spawn_item(&p.body).is_ok_and(|d| d.item_id == WOODEN_ARROW_ID && d.amount == 1)
            })
            .map_err(|e| fail_ev("drop 1 arrow missing SpawnItem(0x0b)", e))?;
        let drop_info = decode_spawn_item(&drop_pkt.body).map_err(|e| fail_msg(format!("decode SpawnItem: {e}")))?;
        let seq_pk = cli.next_seq();
        cli.action(drop_info.object_id, drop_info.x, drop_info.y, drop_info.z, false).map_err(fail_msg)?;
        let _ = cli
            .wait_packet(seq_pk, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("overweight pickup was not rejected with ActionFailed(0x25)", e))?;
        let _ = cli
            .wait_packet(seq_pk, timeout, |p| {
                p.opcode == Some(0x64)
                    && decode_system_message(&p.body).is_ok_and(|m| m.message_id == SYSMSG_WEIGHT_LIMIT_ID)
            })
            .map_err(|e| fail_ev("overweight pickup missing SystemMessage(422)", e))?;

        // Positive control: trash 5770 arrows -> grade 0, run_spd restored, move & pickup succeed.
        let seq_clr = cli.next_seq();
        cli.trash_item(arrow_obj, 5770).map_err(fail_msg)?;
        let etc_clr = cli
            .wait_packet(seq_clr, timeout, |p| p.opcode == Some(0xf3))
            .map_err(|e| fail_ev("clearing overweight missing EtcStatusUpdate(0xf3)", e))?;
        if decode_etc_status_update(&etc_clr.body).map_err(|e| fail_msg(format!("decode 0xf3: {e}")))?[1] != 0 {
            return Err(fail_msg("weight grade did not return to 0 after trashing arrows"));
        }
        let ui_clr = request_live_user_info(&mut cli, actor_id, timeout).map_err(fail_msg)?;
        if (eff_run_spd(&ui_clr) - base_eff_spd).abs() > 1.0 {
            return Err(fail_msg(format!("eff_run_spd not restored after clearing weight: {:.1} vs {base_eff_spd:.1}", eff_run_spd(&ui_clr))));
        }
        let seq_mv_ok = cli.next_seq();
        cli.move_to(ui_clr.x + 120, ui_clr.y, ui_clr.z, ui_clr.x, ui_clr.y, ui_clr.z).map_err(fail_msg)?;
        let _ = cli
            .wait_packet(seq_mv_ok, timeout, |p| {
                p.opcode == Some(0x01)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == actor_id
            })
            .map_err(|e| fail_ev("move after clearing weight did not emit MoveToLocation(0x01)", e))?;
        let seq_pk_ok = cli.next_seq();
        cli.action(drop_info.object_id, drop_info.x, drop_info.y, drop_info.z, false).map_err(fail_msg)?;
        let _ = cli
            .wait_packet(seq_pk_ok, timeout, |p| {
                p.opcode == Some(0x64)
                    && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 30 || m.message_id == 53)
            })
            .map_err(|e| fail_ev("pickup after clearing weight failed", e))?;

        Ok(format!(
            "thresholds 49.99%/50%/66.59%/66.60%/79.99%/80%/99.99%/100% verified; seated_mp_10s g0={mp_g0} g1={mp_g1} g3={mp_g3} g4={mp_g4}; eff_run_spd base={base_eff_spd:.1} g2={g2_eff:.1} g4=0.0; move/shop/pickup blocked & restored"
        ))
    })();
    cli.logout_graceful(Duration::from_secs(2));
    res
}

fn check_d1_grade_penalties(
    game_port: u16,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut cli, ui0) = login_or_create_char(game_port, "headless_gp1", "GradeHero1", HUMAN_FIGHTER_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    let res = (|| -> Result<String, (String, Option<String>)> {
        let actor_id = ui0.actor_id;
        // One lightweight weapon + one lightweight armor/jewel per grade (None/D/C/B/A/S).
        let specs: [(&str, &str, i32, &str, i32); 6] = [
            ("none", "weapon-none", 1300, "armor-none", 112),
            ("d", "weapon-d", 1376, "armor-d", 847),
            ("c", "weapon-c", 4707, "armor-c", 119),
            ("b", "weapon-b", 243, "armor-b", 856),
            ("a", "weapon-a", 5608, "armor-a", 862),
            ("s", "weapon-s", 6366, "armor-s", 858),
        ];
        let mut gear: Vec<(&str, i32, i32)> = Vec::with_capacity(6);
        for (grade, wcat, wid, acat, aid) in specs {
            let il_w = admin_shop_buy(&mut cli, wcat, wid, 1, timeout).map_err(fail_msg)?;
            let w_obj = il_w.iter().find(|i| i.item_id == wid && !i.equipped)
                .ok_or_else(|| fail_msg(format!("missing {grade} weapon {wid}")))?.object_id;
            let il_a = admin_shop_buy(&mut cli, acat, aid, 1, timeout).map_err(fail_msg)?;
            let a_obj = il_a.iter().find(|i| i.item_id == aid && !i.equipped)
                .ok_or_else(|| fail_msg(format!("missing {grade} armor {aid}")))?.object_id;
            gear.push((grade, w_obj, a_obj));
        }

        let equip_measure_unequip = |cli: &mut C4WireClient, obj_id: i32, expect_pen: i32, label: &str| -> Result<crate::wire_client::UserInfoPacket, (String, Option<String>)> {
            let seq_e = cli.next_seq();
            cli.use_item(obj_id).map_err(fail_msg)?;
            let _ = cli
                .wait_packet(seq_e, timeout, |p| {
                    p.opcode == Some(0x1b)
                        && decode_items_list(&p.body)
                            .is_ok_and(|il| il.items.iter().any(|i| i.object_id == obj_id && i.equipped))
                })
                .map_err(|e| fail_ev(format!("{label}: equip did not reflect in ItemsList"), e))?;
            if expect_pen == 1 {
                let etc_pkt = cli
                    .wait_packet(seq_e, timeout, |p| p.opcode == Some(0xf3))
                    .map_err(|e| fail_ev(format!("{label}: missing EtcStatusUpdate(0xf3) setting expertisePenalty=1"), e))?;
                let flag = decode_etc_status_update(&etc_pkt.body)
                    .map_err(|e| fail_msg(format!("{label}: decode 0xf3: {e}")))?[4];
                if flag != 1 {
                    return Err(fail_msg(format!("{label}: expected expertisePenalty=1, got {flag}")));
                }
            } else if let Ok(etc_pkt) = cli.wait_packet(seq_e, Duration::from_millis(250), |p| p.opcode == Some(0xf3)) {
                let flag = decode_etc_status_update(&etc_pkt.body)
                    .map_err(|e| fail_msg(format!("{label}: decode 0xf3: {e}")))?[4];
                if flag != 0 {
                    return Err(fail_msg(format!("{label}: expected expertisePenalty=0, got {flag}")));
                }
            }
            let ui = request_live_user_info(cli, actor_id, timeout).map_err(fail_msg)?;
            let seq_u = cli.next_seq();
            cli.use_item(obj_id).map_err(fail_msg)?;
            let _ = cli
                .wait_packet(seq_u, timeout, |p| {
                    p.opcode == Some(0x1b)
                        && decode_items_list(&p.body)
                            .is_ok_and(|il| il.items.iter().any(|i| i.object_id == obj_id && !i.equipped))
                })
                .map_err(|e| fail_ev(format!("{label}: unequip did not reflect in ItemsList"), e))?;
            if expect_pen == 1 {
                let etc_u = cli
                    .wait_packet(seq_u, timeout, |p| p.opcode == Some(0xf3))
                    .map_err(|e| fail_ev(format!("{label}: missing EtcStatusUpdate(0xf3) clearing expertisePenalty"), e))?;
                let flag = decode_etc_status_update(&etc_u.body)
                    .map_err(|e| fail_msg(format!("{label}: decode unequip 0xf3: {e}")))?[4];
                if flag != 0 {
                    return Err(fail_msg(format!("{label}: unequip expected expertisePenalty=0, got {flag}")));
                }
            } else {
                cli.pump(Duration::from_millis(80));
            }
            Ok(ui)
        };

        // Ensure starter weapon is unequipped so only the item under test controls grade rank.
        let init_items = request_items_list(&mut cli, timeout).map_err(fail_msg)?;
        for it in init_items.into_iter().filter(|i| i.equipped) {
            let sq = cli.next_seq();
            cli.use_item(it.object_id).map_err(fail_msg)?;
            let _ = cli.wait_packet(sq, timeout, |p| p.opcode == Some(0x1b)).map_err(fail_msg)?;
        }
        let base_ui = request_live_user_info(&mut cli, actor_id, timeout).map_err(fail_msg)?;

        // Stage 0: Lv 1 (Expertise 0) — None OK, D/C/B/A/S weapon AND armor penalized to ~0.22x.
        let _ = equip_measure_unequip(&mut cli, gear[0].1, 0, "lv1 none weapon")?;
        let _ = equip_measure_unequip(&mut cli, gear[0].2, 0, "lv1 none armor")?;
        let mut pen_weapon = Vec::new();
        let mut pen_armor = Vec::new();
        for &(grade, w_obj, a_obj) in &gear[1..] {
            let uw = equip_measure_unequip(&mut cli, w_obj, 1, &format!("lv1 {grade} weapon"))?;
            let ua = equip_measure_unequip(&mut cli, a_obj, 1, &format!("lv1 {grade} armor"))?;
            let base_eff = eff_run_spd(&base_ui);
            let uw_eff = eff_run_spd(&uw);
            let ua_eff = eff_run_spd(&ua);
            if uw_eff > base_eff * 0.26 || ua_eff > base_eff * 0.26 {
                return Err(fail_msg(format!(
                    "lv1 {grade} did not drop eff_run_spd to ~0.22x: base={base_eff:.1} w={uw_eff:.1} a={ua_eff:.1}"
                )));
            }
            if ua.atk_spd * 100 > base_ui.atk_spd * 26 || ua.cast_spd * 100 > base_ui.cast_spd * 26 {
                return Err(fail_msg(format!(
                    "lv1 {grade} armor did not drop atk/cast spd to ~0.22x: base=({},{}) got=({},{})",
                    base_ui.atk_spd, base_ui.cast_spd, ua.atk_spd, ua.cast_spd
                )));
            }
            pen_weapon.push(uw);
            pen_armor.push(ua);
        }

        // Stages 1..5: unlock D (20 Warrior), C (40 Gladiator), B (52), A (61), S (76).
        let stages: [(usize, Option<i32>, i32); 5] = [
            (1, Some(WARRIOR_CLASS_ID), 20),
            (2, Some(GLADIATOR_CLASS_ID), 40),
            (3, None, 52),
            (4, None, 61),
            (5, None, 76),
        ];
        for (idx, class_opt, lvl) in stages {
            admin_set_level(&mut cli, lvl, timeout).map_err(fail_msg)?;
            if let Some(cid) = class_opt {
                admin_change_class(&mut cli, cid, timeout).map_err(fail_msg)?;
            }
            let (grade, w_obj, a_obj) = gear[idx];
            // Positive control: matching Expertise clears penalty and restores ~4.5x speed over penalized.
            let ok_w = equip_measure_unequip(&mut cli, w_obj, 0, &format!("lv{lvl} {grade} weapon ok"))?;
            let ok_a = equip_measure_unequip(&mut cli, a_obj, 0, &format!("lv{lvl} {grade} armor ok"))?;
            let base_eff = eff_run_spd(&base_ui);
            let ok_w_eff = eff_run_spd(&ok_w);
            let ok_a_eff = eff_run_spd(&ok_a);
            if ok_w_eff < base_eff * 0.90 || ok_a_eff < base_eff * 0.90 {
                return Err(fail_msg(format!(
                    "lv{lvl} matching Expertise for {grade} did not restore eff_run_spd: base={base_eff:.1} w={ok_w_eff:.1} a={ok_a_eff:.1}"
                )));
            }
            if ok_a.atk_spd <= pen_armor[idx - 1].atk_spd * 3 || ok_w.cast_spd <= pen_weapon[idx - 1].cast_spd * 3 {
                return Err(fail_msg(format!(
                    "lv{lvl} matching Expertise for {grade} did not clear atk/cast penalty"
                )));
            }
            // Next grade above Expertise must still penalize both weapon and armor.
            if let Some(&(next_grade, nw_obj, na_obj)) = gear.get(idx + 1) {
                let nw = equip_measure_unequip(&mut cli, nw_obj, 1, &format!("lv{lvl} {next_grade} weapon pen"))?;
                let na = equip_measure_unequip(&mut cli, na_obj, 1, &format!("lv{lvl} {next_grade} armor pen"))?;
                let base_eff = eff_run_spd(&base_ui);
                let nw_eff = eff_run_spd(&nw);
                let na_eff = eff_run_spd(&na);
                if nw_eff > base_eff * 0.26 || na_eff > base_eff * 0.26 {
                    return Err(fail_msg(format!(
                        "lv{lvl} {next_grade} lost grade penalty prematurely: base={base_eff:.1} w={nw_eff:.1} a={na_eff:.1}"
                    )));
                }
            }
        }

        Ok("D/C/B/A/S weapon & armor grade penalties (~0.22x atk_spd/cast_spd/run_spd + EtcStatusUpdate[4]=1) and matching Expertise lv20/40/52/61/76 positive controls verified".to_string())
    })();
    cli.logout_graceful(Duration::from_secs(2));
    res
}

fn check_d1_inventory_warehouse_slot_limits(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // 1. Human (race 0): 80 inventory / 100 personal warehouse.
    let (mut h, h_ui) = login_or_create_char(game_port, "headless_sl1", "SlotHuman1", HUMAN_FIGHTER_CLASS_ID, timeout)
        .map_err(fail_msg)?;
    // 2. Dwarf (race 4): 100 inventory / 120 personal warehouse.
    let (mut d, _d_ui) = login_or_create_char(game_port, "headless_sl2", "SlotDwarf1", DWARVEN_FIGHTER_CLASS_ID, timeout)
        .map_err(fail_msg)?;

    let res = (|| -> Result<String, (String, Option<String>)> {
        let h_ex = request_ex_storage_max(&mut h, timeout).map_err(fail_msg)?;
        let d_ex = request_ex_storage_max(&mut d, timeout).map_err(fail_msg)?;
        if h_ex.inventory != 80 || h_ex.warehouse != 100 {
            return Err(fail_msg(format!("Human ExStorageMaxCount expected (80,100), got ({},{})", h_ex.inventory, h_ex.warehouse)));
        }
        if d_ex.inventory != 100 || d_ex.warehouse != 120 {
            return Err(fail_msg(format!("Dwarf ExStorageMaxCount expected (100,120), got ({},{})", d_ex.inventory, d_ex.warehouse)));
        }

        // Pull lightweight (<=600 mass) non-stackable Armor/Jewel items so 100-121 items
        // stay far below max_load for both Human and Dwarf.
        let (_, an_ids) = fetch_admin_shop_ids(&mut h, "armor-none", timeout).map_err(fail_msg)?;
        let (_, ad_ids) = fetch_admin_shop_ids(&mut h, "armor-d", timeout).map_err(fail_msg)?;
        let (_, ac_ids) = fetch_admin_shop_ids(&mut h, "armor-c", timeout).map_err(fail_msg)?;
        let (_, ab_ids) = fetch_admin_shop_ids(&mut h, "armor-b", timeout).map_err(fail_msg)?;
        let light_none_allow: &[i32] = &[112, 113, 114, 115, 116, 118, 845, 846, 875, 876, 877, 878, 906, 907, 908, 909, 1506, 1507, 1508, 1509, 53, 54, 2490, 2491, 52, 624];
        let light_d_allow: &[i32] = &[847, 848, 849, 850, 851, 879, 880, 881, 882, 890, 910, 911, 912, 913, 914, 614, 615, 616, 617];
        let light_c_allow: &[i32] = &[119, 852, 853, 854, 855, 857, 883, 884, 885, 886, 888, 915, 916, 917, 919, 619, 620, 499, 618, 2492, 529, 531, 533, 535, 537, 539, 543, 545, 549, 551, 541, 608, 1149, 2414, 2456, 2458, 2460, 2461, 2462, 2468];
        let light_b_allow: &[i32] = &[117, 856, 859, 860, 861, 863, 864, 865, 866, 867, 869, 870, 873, 874, 887, 891, 892, 894, 895, 896, 897, 898, 900, 901, 904, 905, 918, 921, 922, 923, 925, 926, 927, 928, 929, 931, 932, 935, 936, 568, 621, 527, 528, 521, 524, 525, 526, 530, 532, 534, 536, 538, 540, 542, 544, 514, 519, 546, 548, 550, 552, 513, 523, 654, 656, 659, 661, 663, 665, 667, 669, 671, 642, 643, 645, 655, 657, 658, 660, 662, 664, 666, 668, 670, 672, 674, 522, 501, 505, 511, 2416, 2417, 2475, 2480, 2481, 2485, 2486, 5722, 5723, 5724, 503, 612, 2415, 2464, 2465, 2466, 2467, 2487, 5710, 5711, 5712, 5714, 5715, 5716, 5718, 5719, 5720];
        let pool_light_none: Vec<i32> = light_none_allow.iter().copied().filter(|id| an_ids.contains(id)).collect();
        let pool_light_d: Vec<i32> = light_d_allow.iter().copied().filter(|id| ad_ids.contains(id)).collect();
        let pool_light_c: Vec<i32> = light_c_allow.iter().copied().filter(|id| ac_ids.contains(id)).collect();
        let pool_light_b: Vec<i32> = light_b_allow.iter().copied().filter(|id| ab_ids.contains(id)).collect();

        // Exclude starter items from buy list; buy in category chunks.
        let buy_unique_non_stack = |cli: &mut C4WireClient, need: usize, already_used: &mut BTreeSet<i32>, label: &str| -> Result<Vec<ItemListEntry>, (String, Option<String>)> {
            let mut bought = request_items_list(cli, timeout).map_err(fail_msg)?;
            let mut rem = need;
            for (cat, pool) in [
                ("armor-none", &pool_light_none),
                ("armor-d", &pool_light_d),
                ("armor-c", &pool_light_c),
                ("armor-b", &pool_light_b),
            ] {
                if rem == 0 {
                    break;
                }
                let pick: Vec<(i32, i32)> = pool
                    .iter()
                    .copied()
                    .filter(|id| !already_used.contains(id) && !bought.iter().any(|b| b.item_id == *id))
                    .take(rem)
                    .map(|id| (id, 1))
                    .collect();
                if !pick.is_empty() {
                    for &(id, _) in &pick {
                        already_used.insert(id);
                    }
                    rem -= pick.len();
                    bought = admin_shop_buy_many(cli, cat, &pick, timeout)
                        .map_err(|e| fail_msg(format!("{label}: {e}")))?;
                }
            }
            if rem > 0 {
                return Err(fail_msg(format!("{label}: exhausted item pool with {rem} still needed")));
            }
            Ok(bought)
        };

        // --- HUMAN: 80 inventory cap ---
        let mut h_used = BTreeSet::new();
        let h_init = request_items_list(&mut h, timeout).map_err(fail_msg)?;
        let h_need_80 = 80usize.saturating_sub(h_init.len());
        let h_items_80 = buy_unique_non_stack(&mut h, h_need_80, &mut h_used, "Human fill 80")?;
        if h_items_80.len() != 80 {
            return Err(fail_msg(format!("Human expected 80 inventory slots, got {}", h_items_80.len())));
        }
        // 81st distinct item refused.
        let h_extra_id = pool_light_b.iter().copied().find(|id| !h_used.contains(id) && !h_items_80.iter().any(|b| b.item_id == *id))
            .ok_or_else(|| fail_msg("missing 81st Human test item"))?;
        let (lid_d, _) = fetch_admin_shop_ids(&mut h, "armor-b", timeout).map_err(fail_msg)?;
        let seq_h81 = h.next_seq();
        send_purchase_many_raw(&mut h, lid_d, &[(h_extra_id, 1)]).map_err(fail_msg)?;
        let _ = h.wait_packet(seq_h81, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("Human 81st item buy was not rejected with ActionFailed(0x25)", e))?;
        if read_char_item_slots_ro(db_path, "SlotHuman1").map_err(fail_msg)? != 80 {
            return Err(fail_msg("Human inventory exceeded 80 slots in DB"));
        }

        // Stackable merge positive control at 80/80 + pickup slot refusal at 80/80.
        let drop_cand = h_items_80.iter().find(|i| !i.equipped && h_used.contains(&i.item_id))
            .ok_or_else(|| fail_msg("missing unequipped non-adena item on Human"))?.object_id;
        let seq_dt = h.next_seq();
        h.trash_item(drop_cand, 1).map_err(fail_msg)?;
        let _ = h.wait_packet(seq_dt, timeout, |p| p.opcode == Some(0x1b)).map_err(fail_msg)?;
        let _ = admin_shop_buy(&mut h, "supply-arrows", WOODEN_ARROW_ID, 1, timeout).map_err(fail_msg)?;
        let h_merged = admin_shop_buy(&mut h, "supply-arrows", WOODEN_ARROW_ID, 1, timeout).map_err(fail_msg)?;
        if h_merged.len() != 80 || h_merged.iter().find(|i| i.item_id == WOODEN_ARROW_ID).map(|i| i.amount) != Some(2) {
            return Err(fail_msg("stackable merge at 80/80 did not preserve 80 slots & amount=2"));
        }
        // Ground pickup refusal at 80/80.
        let drop_cand2 = h_merged.iter().find(|i| !i.equipped && h_used.contains(&i.item_id))
            .ok_or_else(|| fail_msg("missing bought unequipped item on Human"))?.object_id;
        let seq_hd = h.next_seq();
        h.drop_item(drop_cand2, 1, h_ui.x, h_ui.y, h_ui.z).map_err(fail_msg)?;
        let hd_pkt = h.wait_packet(seq_hd, timeout, |p| {
            p.opcode == Some(0x0b) && decode_spawn_item(&p.body).is_ok_and(|x| x.amount == 1 && (x.x - h_ui.x).abs() <= 200)
        }).map_err(|e| {
            let ops: Vec<String> = h.packets_from(seq_hd).map(|p| format!("{:?}", p.opcode)).collect();
            fail_ev("Human drop for pickup-cap test failed", format!("{e} ops={ops:?}"))
        })?;
        let hd_info = decode_spawn_item(&hd_pkt.body).map_err(|e| fail_msg(format!("decode SpawnItem: {e}")))?;
        // Refill slot 80 with a new unique item, then try picking up the dropped item.
        let h_after_refill = buy_unique_non_stack(&mut h, 1, &mut h_used, "Human refill 80")?;
        if h_after_refill.len() != 80 {
            return Err(fail_msg("Human refill to 80 failed"));
        }
        let seq_hpk = h.next_seq();
        h.action(hd_info.object_id, hd_info.x, hd_info.y, hd_info.z, false).map_err(fail_msg)?;
        let _ = h.wait_packet(seq_hpk, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("Human pickup at 80/80 not rejected with ActionFailed(0x25)", e))?;
        let _ = h.wait_packet(seq_hpk, timeout, |p| {
            p.opcode == Some(0x64) && decode_system_message(&p.body).is_ok_and(|m| m.message_id == SYSMSG_INVENTORY_FULL_ID)
        }).map_err(|e| fail_ev("Human pickup at 80/80 missing SystemMessage(129)", e))?;

        // --- HUMAN: 100 warehouse cap ---
        // Trash the arrow stack to make room for adena (or adena takes 1 slot if missing).
        let h_arrow = h_after_refill.iter().find(|i| i.item_id == WOODEN_ARROW_ID).map(|i| i.object_id);
        if let Some(ao) = h_arrow {
            let sq = h.next_seq();
            h.trash_item(ao, 2).map_err(fail_msg)?;
            let _ = h.wait_packet(sq, timeout, |p| p.opcode == Some(0x1b)).map_err(fail_msg)?;
        }
        admin_give_adena(&mut h, "SlotHuman1", 50_000, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut h, WAREHOUSE_WILFORD_SPOT.0, WAREHOUSE_WILFORD_SPOT.1, WAREHOUSE_WILFORD_SPOT.2, timeout).map_err(fail_msg)?;
        let h_pre_dep = request_items_list(&mut h, timeout).map_err(fail_msg)?;
        let dep1: Vec<(i32, i32)> = h_pre_dep.iter()
            .filter(|i| !i.equipped && i.item_id != 57 && i.amount == 1)
            .map(|i| (i.object_id, 1))
            .collect();
        let dep1_len = dep1.len();
        let _ = talk_to_npc_at(&mut h, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout).map_err(fail_msg)?;
        let sq = h.next_seq();
        h.bypass("warehouse deposit").map_err(fail_msg)?;
        let _ = h.wait_packet(sq, timeout, |p| p.opcode == Some(0x41)).map_err(fail_msg)?;
        let sq = h.next_seq();
        h.warehouse_deposit_items(&dep1).map_err(fail_msg)?;
        let _ = h.wait_packet(sq, timeout, |p| p.opcode == Some(0x1b)).map_err(fail_msg)?;

        let need_wh_100 = 100usize.saturating_sub(dep1_len);
        let h_mid = buy_unique_non_stack(&mut h, need_wh_100, &mut h_used, "Human WH fill 100")?;
        let dep2: Vec<(i32, i32)> = h_mid.iter()
            .filter(|i| !i.equipped && i.item_id != 57 && i.amount == 1)
            .take(need_wh_100)
            .map(|i| (i.object_id, 1))
            .collect();
        let _ = talk_to_npc_at(&mut h, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout).map_err(fail_msg)?;
        let sq = h.next_seq();
        h.bypass("warehouse deposit").map_err(fail_msg)?;
        let _ = h.wait_packet(sq, timeout, |p| p.opcode == Some(0x41)).map_err(fail_msg)?;
        let sq = h.next_seq();
        h.warehouse_deposit_items(&dep2).map_err(fail_msg)?;
        let _ = h.wait_packet(sq, timeout, |p| p.opcode == Some(0x1b)).map_err(fail_msg)?;
        if read_account_wh_slots_ro(db_path, "headless_sl1").map_err(fail_msg)? != 100 {
            return Err(fail_msg("Human WH did not reach exactly 100 slots"));
        }

        // Refill Human inventory to 80 (now has 100 in WH and >=1 unequipped item in bag).
        // Non-stackable items occupy separate slots in both bag and WH even if an ID was
        // previously deposited; reserve 1 brand-new item ID not in `h_used` for the 101st deposit.
        let h_wh_used = h_used.clone();
        let h_cur = request_items_list(&mut h, timeout).map_err(fail_msg)?;
        let h_need_refill = 80usize.saturating_sub(h_cur.len());
        let mut h_refill_used = BTreeSet::new();
        let h_refill2 = if h_need_refill > 0 {
            let h_first = buy_unique_non_stack(&mut h, 1, &mut h_used, "Human 101st WH item")?;
            let rem = h_need_refill - 1;
            if rem > 0 {
                h_refill_used.extend(h_first.iter().filter(|i| !h_wh_used.contains(&i.item_id)).map(|i| i.item_id));
                buy_unique_non_stack(&mut h, rem, &mut h_refill_used, "Human refill 80 for WH checks")?
            } else {
                h_first
            }
        } else {
            h_cur
        };
        if h_refill2.len() != 80 {
            return Err(fail_msg(format!("Human refill 80 expected 80 slots, got {}", h_refill2.len())));
        }
        let wh_101_obj = h_refill2.iter().find(|i| !i.equipped && i.item_id != 57 && i.amount == 1 && !h_wh_used.contains(&i.item_id))
            .ok_or_else(|| fail_msg("missing 101st distinct WH deposit item"))?.object_id;
        // 101st warehouse deposit refused.
        let _ = talk_to_npc_at(&mut h, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout).map_err(fail_msg)?;
        let sq = h.next_seq();
        h.bypass("warehouse deposit").map_err(fail_msg)?;
        let _ = h.wait_packet(sq, timeout, |p| p.opcode == Some(0x41)).map_err(fail_msg)?;
        let sq = h.next_seq();
        h.warehouse_deposit_items(&[(wh_101_obj, 1)]).map_err(fail_msg)?;
        let _ = h.wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("Human 101st WH deposit not rejected with ActionFailed(0x25)", e))?;
        if read_account_wh_slots_ro(db_path, "headless_sl1").map_err(fail_msg)? != 100 {
            return Err(fail_msg("Human WH exceeded 100 slots in DB"));
        }

        // Warehouse withdraw refused at 80/80 inventory; succeeds after freeing 1 slot.
        let wh_first_id: i32 = open_db_ro(db_path).map_err(fail_msg)?
            .query_row(
                "SELECT id FROM account_warehouse_items WHERE accountName = 'headless_sl1' COLLATE NOCASE AND amount > 0 ORDER BY id LIMIT 1",
                [],
                |r| r.get(0),
            )
            .map_err(|e| fail_msg(format!("query first WH item: {e}")))?;
        let sq = h.next_seq();
        h.bypass("warehouse withdraw").map_err(fail_msg)?;
        let _ = h.wait_packet(sq, timeout, |p| p.opcode == Some(0x42)).map_err(fail_msg)?;
        let sq = h.next_seq();
        h.warehouse_withdraw_items(&[(wh_first_id, 1)]).map_err(fail_msg)?;
        let _ = h.wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("Human WH withdraw at 80/80 not rejected with ActionFailed(0x25)", e))?;
        let _ = h.wait_packet(sq, timeout, |p| {
            p.opcode == Some(0x64) && decode_system_message(&p.body).is_ok_and(|m| m.message_id == SYSMSG_INVENTORY_FULL_ID)
        }).map_err(|e| fail_ev("Human WH withdraw at 80/80 missing SystemMessage(129)", e))?;
        open_admin_panel(&mut h, timeout).map_err(fail_msg)?;
        let sq = h.next_seq();
        h.trash_item(wh_101_obj, 1).map_err(fail_msg)?;
        let _ = h.wait_packet(sq, timeout, |p| p.opcode == Some(0x1b)).map_err(fail_msg)?;
        let _ = talk_to_npc_at(&mut h, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout).map_err(fail_msg)?;
        let sq = h.next_seq();
        h.bypass("warehouse withdraw").map_err(fail_msg)?;
        let _ = h.wait_packet(sq, timeout, |p| p.opcode == Some(0x42)).map_err(fail_msg)?;
        let sq = h.next_seq();
        h.warehouse_withdraw_items(&[(wh_first_id, 1)]).map_err(fail_msg)?;
        let _ = h.wait_packet(sq, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("Human WH withdraw with 79/80 failed", e))?;
        if read_account_wh_slots_ro(db_path, "headless_sl1").map_err(fail_msg)? != 99 {
            return Err(fail_msg("Human WH count expected 99 after valid withdraw"));
        }

        // --- DWARF: 100 inventory cap / 120 warehouse cap ---
        let mut d_used = BTreeSet::new();
        let d_init = request_items_list(&mut d, timeout).map_err(fail_msg)?;
        let d_items_100 = buy_unique_non_stack(&mut d, 100usize.saturating_sub(d_init.len()), &mut d_used, "Dwarf fill 100")?;
        if d_items_100.len() != 100 {
            return Err(fail_msg(format!("Dwarf expected 100 inventory slots (above Human 80), got {}", d_items_100.len())));
        }
        let d_extra_id = pool_light_b.iter().copied().find(|id| !d_used.contains(id) && !d_items_100.iter().any(|b| b.item_id == *id))
            .ok_or_else(|| fail_msg("missing 101st Dwarf test item"))?;
        let (d_lid_d, _) = fetch_admin_shop_ids(&mut d, "armor-b", timeout).map_err(fail_msg)?;
        let sq = d.next_seq();
        send_purchase_many_raw(&mut d, d_lid_d, &[(d_extra_id, 1)]).map_err(fail_msg)?;
        let _ = d.wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("Dwarf 101st item buy not rejected with ActionFailed(0x25)", e))?;
        if read_char_item_slots_ro(db_path, "SlotDwarf1").map_err(fail_msg)? != 100 {
            return Err(fail_msg("Dwarf inventory exceeded 100 slots in DB"));
        }

        // Free 1 slot on Dwarf to hold adena, teleport to Wilford, deposit into WH up to 120.
        let d_drop_one = d_items_100.iter().find(|i| !i.equipped && i.item_id != 57 && i.amount == 1)
            .ok_or_else(|| fail_msg("missing unequipped item on Dwarf"))?.object_id;
        let sq = d.next_seq();
        d.trash_item(d_drop_one, 1).map_err(fail_msg)?;
        let _ = d.wait_packet(sq, timeout, |p| p.opcode == Some(0x1b)).map_err(fail_msg)?;
        admin_give_adena(&mut d, "SlotDwarf1", 50_000, timeout).map_err(fail_msg)?;
        admin_teleport_and_appear(&mut d, WAREHOUSE_WILFORD_SPOT.0, WAREHOUSE_WILFORD_SPOT.1, WAREHOUSE_WILFORD_SPOT.2, timeout).map_err(fail_msg)?;
        let d_pre_dep = request_items_list(&mut d, timeout).map_err(fail_msg)?;
        let d_dep1: Vec<(i32, i32)> = d_pre_dep.iter()
            .filter(|i| !i.equipped && i.item_id != 57 && i.amount == 1)
            .map(|i| (i.object_id, 1))
            .collect();
        let d_dep1_len = d_dep1.len();
        let _ = talk_to_npc_at(&mut d, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout).map_err(fail_msg)?;
        let sq = d.next_seq();
        d.bypass("warehouse deposit").map_err(fail_msg)?;
        let _ = d.wait_packet(sq, timeout, |p| p.opcode == Some(0x41)).map_err(fail_msg)?;
        let sq = d.next_seq();
        d.warehouse_deposit_items(&d_dep1).map_err(fail_msg)?;
        let _ = d.wait_packet(sq, timeout, |p| p.opcode == Some(0x1b)).map_err(fail_msg)?;

        let d_need_wh_120 = 120usize.saturating_sub(d_dep1_len);
        let d_wh_used = d_used.clone();
        // Reserve 1 brand-new item ID not in Dwarf WH for the 121st deposit check,
        // and fill the remaining `d_need_wh_120` slots with fresh non-stackable items.
        let d_first = buy_unique_non_stack(&mut d, 1, &mut d_used, "Dwarf 121st WH item")?;
        let d_121_obj = d_first.iter()
            .find(|i| !i.equipped && i.item_id != 57 && i.amount == 1 && !d_wh_used.contains(&i.item_id))
            .ok_or_else(|| fail_msg("missing 121st distinct Dwarf WH deposit item"))?
            .object_id;
        let mut d_refill_used = BTreeSet::new();
        d_refill_used.extend(d_first.iter().filter(|i| !d_wh_used.contains(&i.item_id)).map(|i| i.item_id));
        let d_mid = if d_need_wh_120 > 0 {
            buy_unique_non_stack(&mut d, d_need_wh_120, &mut d_refill_used, "Dwarf WH fill 120")?
        } else {
            d_first
        };
        let d_dep2_vec: Vec<(i32, i32)> = d_mid.iter()
            .filter(|i| !i.equipped && i.item_id != 57 && i.amount == 1 && i.object_id != d_121_obj)
            .take(d_need_wh_120)
            .map(|i| (i.object_id, 1))
            .collect();
        if d_dep2_vec.len() != d_need_wh_120 {
            return Err(fail_msg(format!(
                "Dwarf WH fill expected {d_need_wh_120} items, got {}",
                d_dep2_vec.len()
            )));
        }
        let d_dep2 = d_dep2_vec.as_slice();
        let _ = talk_to_npc_at(&mut d, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout).map_err(fail_msg)?;
        let sq = d.next_seq();
        d.bypass("warehouse deposit").map_err(fail_msg)?;
        let _ = d.wait_packet(sq, timeout, |p| p.opcode == Some(0x41)).map_err(fail_msg)?;
        let sq = d.next_seq();
        d.warehouse_deposit_items(d_dep2).map_err(fail_msg)?;
        let _ = d.wait_packet(sq, timeout, |p| p.opcode == Some(0x1b)).map_err(fail_msg)?;
        if read_account_wh_slots_ro(db_path, "headless_sl2").map_err(fail_msg)? != 120 {
            return Err(fail_msg("Dwarf WH did not reach exactly 120 slots (above Human 100)"));
        }
        // 121st Dwarf warehouse deposit refused.
        let _ = talk_to_npc_at(&mut d, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout).map_err(fail_msg)?;
        let sq = d.next_seq();
        d.bypass("warehouse deposit").map_err(fail_msg)?;
        let _ = d.wait_packet(sq, timeout, |p| p.opcode == Some(0x41)).map_err(fail_msg)?;
        let sq = d.next_seq();
        d.warehouse_deposit_items(&[(d_121_obj, 1)]).map_err(fail_msg)?;
        let _ = d.wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("Dwarf 121st WH deposit not rejected with ActionFailed(0x25)", e))?;
        if read_account_wh_slots_ro(db_path, "headless_sl2").map_err(fail_msg)? != 120 {
            return Err(fail_msg("Dwarf WH exceeded 120 slots in DB"));
        }

        Ok("ExStorageMaxCount + Human (80 inv / 100 WH) and Dwarf (100 inv / 120 WH) caps across shop/merge/pickup/deposit/withdraw verified".to_string())
    })();
    h.logout_graceful(Duration::from_secs(2));
    d.logout_graceful(Duration::from_secs(2));
    res
}

fn read_char_id_ro(db_path: &Path, char_name: &str) -> Result<i64, String> {
    let conn = open_db_ro(db_path)?;
    conn.query_row(
        "SELECT id FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| r.get(0),
    )
    .map_err(|e| format!("read_char_id_ro({char_name}): {e}"))
}

fn read_freight_rows_ro(
    db_path: &Path,
    owner_char_id: i64,
) -> Result<Vec<(i64, i32, i64, i64)>, String> {
    let conn = open_db_ro(db_path)?;
    let mut stmt = conn
        .prepare(
            "SELECT id, selfId, amount, senderCharacterId FROM freight_items              WHERE ownerCharacterId = ?1 AND amount > 0 ORDER BY id",
        )
        .map_err(|e| format!("prepare freight_items: {e}"))?;
    let rows = stmt
        .query_map(rusqlite::params![owner_char_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .map_err(|e| format!("query freight_items: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("collect freight_items: {e}"))?;
    Ok(rows)
}

fn read_castle_finance_ro(
    db_path: &Path,
    castle_id: i64,
) -> Result<(Option<i64>, Option<i64>, i64, i64), String> {
    let conn = open_db_ro(db_path)?;
    let raw: Option<String> = conn
        .query_row(
            "SELECT state FROM castle_sieges WHERE castleId = ?1",
            rusqlite::params![castle_id],
            |r| r.get(0),
        )
        .ok();
    let (owner, tax, treasury) = if let Some(json_raw) = raw {
        let val: Value =
            serde_json::from_str(&json_raw).map_err(|e| format!("castle state json: {e}"))?;
        let owner = val.get("ownerClanId").and_then(Value::as_i64);
        let res = val.get("residence");
        let tax = res.and_then(|r| r.get("tax")).and_then(Value::as_i64);
        let treasury = res
            .and_then(|r| r.get("treasury"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        (owner, tax, treasury)
    } else {
        (None, None, 0)
    };
    let income_sum: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(amount), 0) FROM castle_tax_income WHERE castleId = ?1",
            rusqlite::params![castle_id],
            |r| r.get(0),
        )
        .map_err(|e| format!("castle_tax_income sum: {e}"))?;
    Ok((owner, tax, treasury, income_sum))
}

fn read_clan_id_ro(db_path: &Path, clan_name: &str) -> Result<i64, String> {
    let conn = open_db_ro(db_path)?;
    conn.query_row(
        "SELECT id FROM clans WHERE name = ?1",
        rusqlite::params![clan_name],
        |r| r.get(0),
    )
    .map_err(|e| format!("read_clan_id_ro({clan_name}): {e}"))
}

fn wait_trailing_action_failed(
    cli: &mut C4WireClient,
    after_seq: u64,
    timeout: Duration,
    ctx: &str,
) -> Result<(), (String, Option<String>)> {
    cli.wait_packet(after_seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))
        .map(|_| ())
        .map_err(|e| fail_ev(format!("{ctx} missing trailing ActionFailed (0x25)"), e))
}

fn check_d1_freight_delivery(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    const ACC_1: &str = "headless_fg1";
    const CHAR_1A: &str = "HeadlessFg1a";
    const CHAR_1B: &str = "HeadlessFg1b";
    const ACC_2: &str = "headless_fg2";
    const CHAR_2A: &str = "HeadlessFg2a";
    const BALLIN_ID: i32 = 7322;
    const BALLIN_SPOT: (i32, i32, i32) = (-13_049, 124_737, -3_118);
    const ALDO_ID: i32 = 7057;
    const ALDO_SPOT: (i32, i32, i32) = (20_777, 144_971, -3_068);
    const SHORT_SWORD_ID: i32 = 1;
    const LONG_SWORD_ID: i32 = 2;
    const HEALING_POTION_ID: i32 = 1060;
    const FREIGHT_FEE_PER_SLOT: i64 = 1000;

    let (mut c1, ui1a) = login_or_create_char(game_port, ACC_1, CHAR_1A, 0, timeout)
        .map_err(|e| fail_ev("freight login CHAR_1A failed", e))?;
    let (mut c2, ui2a) = match login_or_create_char(game_port, ACC_2, CHAR_2A, 0, timeout) {
        Ok(pair) => pair,
        Err(e) => {
            c1.close_now();
            return Err(fail_ev("freight login CHAR_2A failed", e));
        }
    };
    let char_1a_id = i64::from(ui1a.actor_id);
    let char_2a_id = i64::from(ui2a.actor_id);

    let mut c1b_opt: Option<C4WireClient> = None;
    let res: Result<String, (String, Option<String>)> = (|| {
        // 1. Non-Freightman Warehouse Keeper Wilford (7005) refuses freight UI & opcodes.
        let sq_wilford = c1.next_seq();
        let (_, wilford_html) =
            talk_to_npc_at(&mut c1, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout)
                .map_err(fail_msg)?;
        let wilford_html_seq = c1
            .packets_from(sq_wilford)
            .filter(|p| p.opcode == Some(0x0f))
            .map(|p| p.seq)
            .last()
            .ok_or_else(|| fail_msg("Wilford talk did not log NpcHtmlMessage (0x0f)"))?;
        wait_trailing_action_failed(&mut c1, wilford_html_seq, timeout, "Wilford talk 0x0f")?;
        if wilford_html.contains("freight-deposit") || wilford_html.contains("freight-withdraw") {
            return Err(fail_msg("Wilford (non-Freightman) unexpectedly exposed freight links"));
        }
        let sq = c1.next_seq();
        c1.bypass("warehouse freight-deposit").map_err(fail_msg)?;
        let _ = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("Wilford freight-deposit not refused with 0x25", e))?;
        let sq = c1.next_seq();
        c1.request_package_sendable_item_list(ui2a.actor_id).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("Wilford 0x9e not refused with 0x25", e))?;
        let sq = c1.next_seq();
        c1.request_package_send(ui2a.actor_id, &[(1, 1)]).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("Wilford 0x9f not refused with 0x25", e))?;

        // 2. Single-character account at Freightman Ballin (7322): empty 0xc2 & self/cross-account 0x9e refused.
        let (_, ballin_html) =
            talk_to_npc_at(&mut c1, BALLIN_ID, BALLIN_SPOT, timeout).map_err(fail_msg)?;
        if !ballin_html.contains("warehouse freight-deposit")
            || !ballin_html.contains("warehouse freight-withdraw")
        {
            return Err(fail_ev("Ballin missing freight links", ballin_html));
        }
        let sq = c1.next_seq();
        c1.bypass("warehouse freight-deposit").map_err(fail_msg)?;
        let p_to0 = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0xc2))
            .map_err(|e| fail_ev("single-char freight-deposit missing PackageToList (0xc2)", e))?;
        wait_trailing_action_failed(&mut c1, p_to0.seq, timeout, "single-char freight-deposit 0xc2")?;
        let to0 = decode_package_to_list(&p_to0.body)
            .map_err(|e| fail_ev("decode empty 0xc2 failed", e.to_string()))?;
        if !to0.recipients.is_empty() {
            return Err(fail_ev("single-char account returned non-empty 0xc2", format!("{to0:?}")));
        }
        let sq = c1.next_seq();
        c1.request_package_sendable_item_list(ui1a.actor_id).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("self-target 0x9e not refused with 0x25", e))?;
        let sq = c1.next_seq();
        c1.request_package_sendable_item_list(ui2a.actor_id).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("cross-account 0x9e not refused with 0x25", e))?;

        // 3. Create second character CHAR_1B on same account ACC_1, then log back in as CHAR_1A.
        c1.logout_graceful(Duration::from_secs(2));
        let (mut cli_re, info0) =
            C4WireClient::connect_direct_zero_auth("127.0.0.1", game_port, ACC_1, timeout)
                .map_err(|e| fail_ev("ACC_1 reconnect failed", e))?;
        let info1 = cli_re
            .create_char(CHAR_1B, 0, 0, 0, 0, 0, 0, timeout)
            .map_err(|e| fail_ev("create CHAR_1B failed", e))?;
        let slot_1a = info1
            .chars
            .iter()
            .position(|ch| ch.name == CHAR_1A)
            .ok_or_else(|| fail_msg("CHAR_1A missing after creating CHAR_1B"))? as i32;
        if !info0.chars.iter().any(|ch| ch.name == CHAR_1A)
            || !info1.chars.iter().any(|ch| ch.name == CHAR_1B)
        {
            cli_re.close_now();
            return Err(fail_msg("ACC_1 lobby missing expected freight characters"));
        }
        let _ = cli_re
            .enter_world_wait_items(slot_1a, true, timeout)
            .map_err(|e| fail_ev("re-enter CHAR_1A failed", e))?;
        c1 = cli_re;
        let char_1b_id = read_char_id_ro(db_path, CHAR_1B).map_err(fail_msg)?;
        let char_1b_i32 = i32::try_from(char_1b_id).map_err(|_| fail_msg("char_1b_id overflow"))?;

        // Equip Long Sword (2), keep unequipped Short Sword (1) + 5 Healing Potions (1060).
        let _ = admin_shop_buy(&mut c1, "weapon-none", LONG_SWORD_ID, 1, timeout)
            .map_err(fail_msg)?;
        let inv_after_ls = request_items_list(&mut c1, timeout).map_err(fail_msg)?;
        let ls_obj = inv_after_ls
            .iter()
            .find(|it| it.item_id == LONG_SWORD_ID)
            .ok_or_else(|| fail_msg("missing purchased Long Sword (2)"))?
            .object_id;
        c1.use_item(ls_obj).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(150));

        let _ = admin_shop_buy(&mut c1, "weapon-none", SHORT_SWORD_ID, 1, timeout)
            .map_err(fail_msg)?;
        let inv_after_ss = request_items_list(&mut c1, timeout).map_err(fail_msg)?;
        let ss_obj = inv_after_ss
            .iter()
            .find(|it| it.item_id == SHORT_SWORD_ID && !it.equipped)
            .ok_or_else(|| fail_msg("missing unequipped Short Sword (1)"))?
            .object_id;
        let _ = admin_shop_buy(&mut c1, "supply-potions", HEALING_POTION_ID, 5, timeout)
            .map_err(fail_msg)?;
        let inv_ready = request_items_list(&mut c1, timeout).map_err(fail_msg)?;
        let hp_obj = inv_ready
            .iter()
            .find(|it| it.item_id == HEALING_POTION_ID && !it.equipped)
            .ok_or_else(|| fail_msg("missing Healing Potions (1060)"))?
            .object_id;

        // Set Adena to 1500 (enough for 1 slot fee, short of 2000 for 2 slots).
        let adena_cur = read_char_adena_ro(db_path, CHAR_1A).map_err(fail_msg)?;
        if adena_cur < 1500 {
            admin_give_adena(&mut c1, CHAR_1A, 1500 - adena_cur, timeout).map_err(fail_msg)?;
        }
        let adena_pre_neg = read_char_adena_ro(db_path, CHAR_1A).map_err(fail_msg)?;
        if !(1000..2000).contains(&adena_pre_neg) {
            return Err(fail_msg(format!(
                "expected CHAR_1A setup adena in [1000, 2000), got {adena_pre_neg}"
            )));
        }

        // 4. Positive 0xc2 lists CHAR_1B only; positive 0x9e returns 0xc3 excluding equipped weapon.
        let _ = talk_to_npc_at(&mut c1, BALLIN_ID, BALLIN_SPOT, timeout).map_err(fail_msg)?;
        let sq = c1.next_seq();
        c1.bypass("warehouse freight-deposit").map_err(fail_msg)?;
        let p_to = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0xc2))
            .map_err(|e| fail_ev("missing 0xc2 with CHAR_1B", e))?;
        wait_trailing_action_failed(&mut c1, p_to.seq, timeout, "freight-deposit 0xc2")?;
        let to = decode_package_to_list(&p_to.body)
            .map_err(|e| fail_ev("decode 0xc2 failed", e.to_string()))?;
        if to.recipients != vec![(char_1b_i32, CHAR_1B.to_string())] {
            return Err(fail_ev(
                "0xc2 recipients mismatch (expected CHAR_1B only)",
                format!("{to:?}"),
            ));
        }

        let sq = c1.next_seq();
        c1.request_package_sendable_item_list(char_1b_i32).map_err(fail_msg)?;
        let p_send = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0xc3))
            .map_err(|e| fail_ev("missing PackageSendableList (0xc3)", e))?;
        wait_trailing_action_failed(&mut c1, p_send.seq, timeout, "freight 0x9e -> 0xc3")?;
        let send_list = decode_package_sendable_list(&p_send.body)
            .map_err(|e| fail_ev("decode 0xc3 failed", e.to_string()))?;
        if send_list.target_char_id != char_1b_i32 || i64::from(send_list.adena) != adena_pre_neg {
            return Err(fail_ev("0xc3 header mismatch", format!("{send_list:?}")));
        }
        if send_list.items.iter().any(|it| it.object_id == ls_obj) {
            return Err(fail_msg("0xc3 unexpectedly included equipped Long Sword"));
        }
        if !send_list.items.iter().any(|it| it.object_id == ss_obj)
            || !send_list.items.iter().any(|it| it.object_id == hp_obj)
        {
            return Err(fail_ev("0xc3 missing sendable items", format!("{send_list:?}")));
        }

        // 5. Negative controls on 0x9f and 0x31: equipped, cross-account, over-qty, 0x31 hijack, insufficient fee.
        let sq = c1.next_seq();
        c1.request_package_send(char_1b_i32, &[(ls_obj, 1)]).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("equipped item 0x9f not refused with 0x25", e))?;
        let sq = c1.next_seq();
        c1.request_package_send(ui2a.actor_id, &[(ss_obj, 1)]).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("cross-account 0x9f not refused with 0x25", e))?;
        let sq = c1.next_seq();
        c1.request_package_send(char_1b_i32, &[(hp_obj, 99)]).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("over-qty 0x9f not refused with 0x25", e))?;
        let sq = c1.next_seq();
        c1.warehouse_deposit_items(&[(ss_obj, 1)]).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("0x31 during freight session not refused with 0x25", e))?;
        let sq = c1.next_seq();
        c1.request_package_send(char_1b_i32, &[(ss_obj, 1), (hp_obj, 5)]).map_err(fail_msg)?;
        let p_msg = c1
            .wait_packet(sq, timeout, |p| {
                p.opcode == Some(0x64)
                    && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 279)
            })
            .map_err(|e| fail_ev("insufficient fee 0x9f missing SYSMSG_NOT_ENOUGH_ADENA(279)", e))?;
        wait_trailing_action_failed(&mut c1, p_msg.seq, timeout, "insufficient fee 0x9f")?;
        if !read_freight_rows_ro(db_path, char_1b_id).map_err(fail_msg)?.is_empty()
            || read_char_adena_ro(db_path, CHAR_1A).map_err(fail_msg)? != adena_pre_neg
        {
            return Err(fail_msg("negative freight controls mutated freight_items or adena"));
        }

        // 6. Fund Adena, reopen freight-deposit -> 0x9e -> 0x9f positive 2-slot send (fee = 2000).
        admin_give_adena(&mut c1, CHAR_1A, 30_000, timeout).map_err(fail_msg)?;
        let adena_before_send = read_char_adena_ro(db_path, CHAR_1A).map_err(fail_msg)?;
        let _ = talk_to_npc_at(&mut c1, BALLIN_ID, BALLIN_SPOT, timeout).map_err(fail_msg)?;
        let sq = c1.next_seq();
        c1.bypass("warehouse freight-deposit").map_err(fail_msg)?;
        let p_to = c1.wait_packet(sq, timeout, |p| p.opcode == Some(0xc2)).map_err(fail_msg)?;
        wait_trailing_action_failed(&mut c1, p_to.seq, timeout, "positive freight-deposit 0xc2")?;
        let sq = c1.next_seq();
        c1.request_package_sendable_item_list(char_1b_i32).map_err(fail_msg)?;
        let p_send = c1.wait_packet(sq, timeout, |p| p.opcode == Some(0xc3)).map_err(fail_msg)?;
        wait_trailing_action_failed(&mut c1, p_send.seq, timeout, "positive freight 0x9e -> 0xc3")?;
        let sq = c1.next_seq();
        c1.request_package_send(char_1b_i32, &[(ss_obj, 1), (hp_obj, 5)]).map_err(fail_msg)?;
        let p_inv = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("positive 0x9f missing ItemsList (0x1b)", e))?;
        let inv_post_send = decode_items_list(&p_inv.body)
            .map_err(|e| fail_ev("decode 0x1b after 0x9f failed", e.to_string()))?;
        if inv_post_send
            .items
            .iter()
            .any(|it| it.object_id == ss_obj || it.object_id == hp_obj)
        {
            return Err(fail_msg("sent freight items remained in sender inventory"));
        }
        let adena_after_send = read_char_adena_ro(db_path, CHAR_1A).map_err(fail_msg)?;
        if adena_before_send - adena_after_send != 2 * FREIGHT_FEE_PER_SLOT {
            return Err(fail_msg(format!(
                "freight fee mismatch: {adena_before_send} -> {adena_after_send}, expected 2000"
            )));
        }
        let f_rows = read_freight_rows_ro(db_path, char_1b_id).map_err(fail_msg)?;
        if f_rows.len() != 2
            || !f_rows.iter().any(|r| r.1 == SHORT_SWORD_ID && r.2 == 1 && r.3 == char_1a_id)
            || !f_rows.iter().any(|r| r.1 == HEALING_POTION_ID && r.2 == 5 && r.3 == char_1a_id)
        {
            return Err(fail_ev("freight_items rows mismatch after deposit", format!("{f_rows:?}")));
        }

        // Fill recipient freight from 2 -> 20 distinct slots, assert 21st refused (0x25),
        // and assert merging 1 more Healing Potion (1060) succeeds at 20/20 (0 new slots).
        let (_wd_list, wd_ids) =
            fetch_admin_shop_ids(&mut c1, "weapon-d", timeout).map_err(fail_msg)?;
        let mut distinct_d = Vec::new();
        for sid in wd_ids {
            if sid != SHORT_SWORD_ID && sid != LONG_SWORD_ID && !distinct_d.contains(&sid) {
                distinct_d.push(sid);
                if distinct_d.len() == 19 {
                    break;
                }
            }
        }
        if distinct_d.len() != 19 {
            return Err(fail_msg(format!(
                "expected 19 distinct D-grade weapons for freight 20-slot test, got {}",
                distinct_d.len()
            )));
        }
        let d_lines: Vec<(i32, i32)> = distinct_d.iter().map(|&id| (id, 1)).collect();
        let inv_with_d = admin_shop_buy_many(&mut c1, "weapon-d", &d_lines, timeout)
            .map_err(fail_msg)?;
        let mut d_objs = Vec::with_capacity(19);
        for &sid in &distinct_d {
            let obj = inv_with_d
                .iter()
                .find(|it| it.item_id == sid && !it.equipped)
                .ok_or_else(|| fail_msg(format!("missing bought D-grade weapon {sid}")))?
                .object_id;
            d_objs.push(obj);
        }
        let _ = admin_shop_buy(&mut c1, "supply-potions", HEALING_POTION_ID, 1, timeout)
            .map_err(fail_msg)?;
        let inv_merge = request_items_list(&mut c1, timeout).map_err(fail_msg)?;
        let hp_merge_obj = inv_merge
            .iter()
            .find(|it| it.item_id == HEALING_POTION_ID && !it.equipped)
            .ok_or_else(|| fail_msg("missing extra Healing Potion for 20/20 merge"))?
            .object_id;

        let _ = talk_to_npc_at(&mut c1, BALLIN_ID, BALLIN_SPOT, timeout).map_err(fail_msg)?;
        let sq = c1.next_seq();
        c1.bypass("warehouse freight-deposit").map_err(fail_msg)?;
        let p_to = c1.wait_packet(sq, timeout, |p| p.opcode == Some(0xc2)).map_err(fail_msg)?;
        wait_trailing_action_failed(&mut c1, p_to.seq, timeout, "fill freight-deposit 0xc2")?;
        let sq = c1.next_seq();
        c1.request_package_sendable_item_list(char_1b_i32).map_err(fail_msg)?;
        let p_send = c1.wait_packet(sq, timeout, |p| p.opcode == Some(0xc3)).map_err(fail_msg)?;
        wait_trailing_action_failed(&mut c1, p_send.seq, timeout, "fill freight 0x9e -> 0xc3")?;
        let fill_18: Vec<(i32, i32)> = d_objs[..18].iter().map(|&oid| (oid, 1)).collect();
        let sq = c1.next_seq();
        c1.request_package_send(char_1b_i32, &fill_18).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("fill freight to 20 slots missing 0x1b", e))?;
        if read_freight_rows_ro(db_path, char_1b_id).map_err(fail_msg)?.len() != 20 {
            return Err(fail_msg("freight did not reach exactly 20 slots"));
        }

        // Reopen freight-deposit -> 0x9e: 21st distinct item MUST fail with 0x25.
        let _ = talk_to_npc_at(&mut c1, BALLIN_ID, BALLIN_SPOT, timeout).map_err(fail_msg)?;
        let sq = c1.next_seq();
        c1.bypass("warehouse freight-deposit").map_err(fail_msg)?;
        let p_to = c1.wait_packet(sq, timeout, |p| p.opcode == Some(0xc2)).map_err(fail_msg)?;
        wait_trailing_action_failed(&mut c1, p_to.seq, timeout, "cap freight-deposit 0xc2")?;
        let sq = c1.next_seq();
        c1.request_package_sendable_item_list(char_1b_i32).map_err(fail_msg)?;
        let p_send = c1.wait_packet(sq, timeout, |p| p.opcode == Some(0xc3)).map_err(fail_msg)?;
        wait_trailing_action_failed(&mut c1, p_send.seq, timeout, "cap freight 0x9e -> 0xc3")?;
        let sq = c1.next_seq();
        c1.request_package_send(char_1b_i32, &[(d_objs[18], 1)]).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("21st distinct freight slot not refused with 0x25", e))?;
        if read_freight_rows_ro(db_path, char_1b_id).map_err(fail_msg)?.len() != 20 {
            return Err(fail_msg("freight exceeded 20-slot C4 cap in DB"));
        }

        // Merging into existing Healing Potion stack at 20/20 MUST succeed (0 new slots).
        let sq = c1.next_seq();
        c1.request_package_send(char_1b_i32, &[(hp_merge_obj, 1)]).map_err(fail_msg)?;
        let _ = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("stack merge at 20/20 freight cap failed", e))?;
        let f_rows_20 = read_freight_rows_ro(db_path, char_1b_id).map_err(fail_msg)?;
        if f_rows_20.len() != 20
            || !f_rows_20.iter().any(|r| r.1 == HEALING_POTION_ID && r.2 == 6)
        {
            return Err(fail_ev("20/20 freight merge mismatch", format!("{f_rows_20:?}")));
        }

        // Sender cannot see recipient's freight.
        let _ = talk_to_npc_at(&mut c1, BALLIN_ID, BALLIN_SPOT, timeout).map_err(fail_msg)?;
        let sq = c1.next_seq();
        c1.bypass("warehouse freight-withdraw").map_err(fail_msg)?;
        let p_s_wd = c1
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x42))
            .map_err(|e| fail_ev("sender freight-withdraw missing 0x42", e))?;
        wait_trailing_action_failed(&mut c1, p_s_wd.seq, timeout, "sender freight-withdraw 0x42")?;
        let s_wd = decode_warehouse_list(&p_s_wd.body, 0x42)
            .map_err(|e| fail_ev("decode sender 0x42 failed", e.to_string()))?;
        if s_wd.wh_type != 4 || !s_wd.items.is_empty() {
            return Err(fail_ev("sender saw recipient freight or wrong wh_type", format!("{s_wd:?}")));
        }

        // 7. Relog as CHAR_1B at a DIFFERENT town's Freightman Aldo (7057, Dion).
        c1.logout_graceful(Duration::from_secs(2));
        let (mut c1b, info_b) =
            C4WireClient::connect_direct_zero_auth("127.0.0.1", game_port, ACC_1, timeout)
                .map_err(|e| fail_ev("ACC_1 login for CHAR_1B failed", e))?;
        let slot_1b = info_b
            .chars
            .iter()
            .position(|ch| ch.name == CHAR_1B)
            .ok_or_else(|| fail_msg("CHAR_1B missing in lobby"))? as i32;
        let _ = c1b
            .enter_world_wait_items(slot_1b, true, timeout)
            .map_err(|e| fail_ev("enter world CHAR_1B failed", e))?;
        c1b_opt = Some(c1b);
        let c1b = c1b_opt.as_mut().expect("set above");

        let _ = talk_to_npc_at(c1b, ALDO_ID, ALDO_SPOT, timeout).map_err(fail_msg)?;
        let sq = c1b.next_seq();
        c1b.bypass("warehouse freight-withdraw").map_err(fail_msg)?;
        let p_b_wd = c1b
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x42))
            .map_err(|e| fail_ev("recipient freight-withdraw missing 0x42", e))?;
        wait_trailing_action_failed(c1b, p_b_wd.seq, timeout, "recipient freight-withdraw 0x42")?;
        let b_wd = decode_warehouse_list(&p_b_wd.body, 0x42)
            .map_err(|e| fail_ev("decode recipient 0x42 failed", e.to_string()))?;
        if b_wd.wh_type != 4 || b_wd.items.len() != 20 {
            return Err(fail_ev("recipient 0x42 freight list mismatch (expected 20 slots)", format!("{b_wd:?}")));
        }
        let f_ss_id = b_wd
            .items
            .iter()
            .find(|it| it.item_id == SHORT_SWORD_ID && it.amount == 1)
            .ok_or_else(|| fail_msg("recipient 0x42 missing Short Sword"))?
            .object_id;
        let f_hp_id = b_wd
            .items
            .iter()
            .find(|it| it.item_id == HEALING_POTION_ID && it.amount == 6)
            .ok_or_else(|| fail_msg("recipient 0x42 missing Healing Potions (6)"))?
            .object_id;

        // Negative over-withdraw control.
        let sq = c1b.next_seq();
        c1b.warehouse_withdraw_items(&[(f_hp_id, 7)]).map_err(fail_msg)?;
        let _ = c1b
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| fail_ev("freight over-withdraw not refused with 0x25", e))?;
        if read_freight_rows_ro(db_path, char_1b_id).map_err(fail_msg)?.len() != 20 {
            return Err(fail_msg("freight over-withdraw mutated DB"));
        }

        // Partial withdraw 2 of 6 Healing Potions -> 4 left in freight.
        let sq = c1b.next_seq();
        c1b.warehouse_withdraw_items(&[(f_hp_id, 2)]).map_err(fail_msg)?;
        let p_b_inv = c1b
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("partial freight withdraw missing 0x1b", e))?;
        let p_b_wd2 = c1b
            .wait_packet(p_b_inv.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x42))
            .map_err(|e| fail_ev("partial freight withdraw missing 0x42", e))?;
        let b_wd2 = decode_warehouse_list(&p_b_wd2.body, 0x42)
            .map_err(|e| fail_ev("decode 0x42 after partial withdraw", e.to_string()))?;
        if b_wd2.wh_type != 4
            || !b_wd2
                .items
                .iter()
                .any(|it| it.object_id == f_hp_id && it.amount == 4)
        {
            return Err(fail_ev("partial freight withdraw remaining mismatch", format!("{b_wd2:?}")));
        }

        // Withdraw remaining 4 Healing Potions + 1 Short Sword (18 D-grade items remain).
        let sq = c1b.next_seq();
        c1b.warehouse_withdraw_items(&[(f_hp_id, 4), (f_ss_id, 1)]).map_err(fail_msg)?;
        let p_b_inv = c1b
            .wait_packet(sq, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("final freight withdraw missing 0x1b", e))?;
        let b_inv = decode_items_list(&p_b_inv.body)
            .map_err(|e| fail_ev("decode recipient 0x1b failed", e.to_string()))?;
        if !b_inv
            .items
            .iter()
            .any(|it| it.item_id == SHORT_SWORD_ID && it.amount == 1)
            || !b_inv
                .items
                .iter()
                .any(|it| it.item_id == HEALING_POTION_ID && it.amount == 6)
        {
            return Err(fail_ev("recipient inventory missing withdrawn freight items", format!("{b_inv:?}")));
        }
        if read_freight_rows_ro(db_path, char_1b_id).map_err(fail_msg)?.len() != 18 {
            return Err(fail_msg("expected 18 remaining freight rows after partial+full pickup"));
        }

        Ok(format!(
            "Freight 0x9e/0x9f/0xc2/0xc3 + 20-slot cap + 20/20 merge + pickup 0x42(type=4)/0x32 across Ballin(7322)->Aldo(7057) with 2000 adena fee and guards verified (sender={char_1a_id}, recipient={char_1b_id}, outsider={char_2a_id})"
        ))
    })();

    if let Some(mut c1b) = c1b_opt {
        c1b.logout_graceful(Duration::from_secs(2));
    } else {
        c1.logout_graceful(Duration::from_secs(2));
    }
    c2.logout_graceful(Duration::from_secs(2));
    res
}

fn check_d1_castle_shop_tax_live(
    config: &OracleConfig,
    ctx: &mut OracleCtx,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let (mut harness, game_port) = spawn_parity_harness(config, "l2-oracle-c4-tax-", false)
        .map_err(|e| fail_ev("castle_shop_tax_live spawn harness failed", e))?;
    let db_path = harness.db_path().to_path_buf();

    const ACC_1: &str = "headless_tx1";
    const CHAR_1: &str = "HeadlessTx1";
    const ACC_2: &str = "headless_tx2";
    const CHAR_2: &str = "HeadlessTx2";
    const GRAND_MASTER_BITZ_ID: i32 = 7026;
    const GRAND_MASTER_BITZ_SPOT: (i32, i32, i32) = (-83_326, 242_964, -3_718);
    const SIMPLON_ID: i32 = 7253;
    const SIMPLON_SPOT: (i32, i32, i32) = (-15_132, 123_282, -3_107);
    const GLUDIO_CHAMBERLAIN_ID: i32 = 12_252;
    const GLUDIO_CHAMBERLAIN_SPOT: (i32, i32, i32) = (-18_184, 108_816, -2_480);
    const ROUND_SHIELD_ID: i32 = 102;
    const BASE_PRICE: i64 = 8_532;
    const GLUDIO_ID: i64 = 1;
    const ADEN_ID: i64 = 5;

    let res: Result<String, (String, Option<String>)> = (|| {
        let (mut c1, _) = login_or_create_char(game_port, ACC_1, CHAR_1, 0, timeout)
            .map_err(|e| fail_ev("tax login CHAR_1 failed", e))?;
        let (mut c2, _) = match login_or_create_char(game_port, ACC_2, CHAR_2, 0, timeout) {
            Ok(pair) => pair,
            Err(e) => {
                c1.close_now();
                return Err(fail_ev("tax login CHAR_2 failed", e));
            }
        };

        let inner: Result<String, (String, Option<String>)> = (|| {
            admin_give_adena(&mut c1, CHAR_1, 2_000_000, timeout).map_err(fail_msg)?;
            admin_give_adena(&mut c2, CHAR_2, 2_000_000, timeout).map_err(fail_msg)?;

            // 1. Ownerless 0% baseline at Gludio merchant Simplon (7253).
            let ad0 = read_char_adena_ro(&db_path, CHAR_1).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut c1, SIMPLON_ID, SIMPLON_SPOT, timeout).map_err(fail_msg)?;
            let sq = c1.next_seq();
            c1.bypass("buy-shop npc").map_err(fail_msg)?;
            let p_list0 = c1
                .wait_packet(sq, timeout, |p| p.opcode == Some(0x11))
                .map_err(|e| fail_ev("Simplon ownerless 0x11 failed", e))?;
            wait_trailing_action_failed(&mut c1, p_list0.seq, timeout, "Simplon ownerless 0x11")?;
            let list0 = decode_purchase_list(&p_list0.body)
                .map_err(|e| fail_ev("decode Simplon 0x11 failed", e.to_string()))?;
            let p0 = list0
                .entries
                .iter()
                .find(|(id, _)| *id == ROUND_SHIELD_ID)
                .ok_or_else(|| fail_msg("Simplon missing Round Shield (102)"))?
                .1;
            if p0 != BASE_PRICE {
                return Err(fail_msg(format!(
                    "ownerless Simplon price for 102 expected {BASE_PRICE}, got {p0}"
                )));
            }
            let sq = c1.next_seq();
            send_purchase_many_raw(&mut c1, list0.list_id, &[(ROUND_SHIELD_ID, 1)])
                .map_err(fail_msg)?;
            let _ = c1
                .wait_packet(sq, timeout, |p| p.opcode == Some(0x1b))
                .map_err(|e| fail_ev("ownerless Simplon buy missing 0x1b", e))?;
            let ad0_after = read_char_adena_ro(&db_path, CHAR_1).map_err(fail_msg)?;
            let (own0, _, tr0, inc0) =
                read_castle_finance_ro(&db_path, GLUDIO_ID).map_err(fail_msg)?;
            if ad0 - ad0_after != BASE_PRICE || own0.is_some() || tr0 != 0 || inc0 != 0 {
                return Err(fail_msg(format!(
                    "ownerless baseline mismatch: delta={} own={own0:?} tr={tr0} inc={inc0}",
                    ad0 - ad0_after
                )));
            }

            // 2. Non-admin guard: active_admin_panel was cleared by NPC talk; admin-castle-owner MUST fail.
            let sq = c1.next_seq();
            c1.bypass("admin-castle-owner 1 15").map_err(fail_msg)?;
            let _ = c1
                .wait_packet(sq, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev("admin-castle-owner without .admin open not refused", e))?;

            // 3. Create TaxClanA via Bitz (7026), assign Gludio (1) with 15% tax via .admin sandbox.
            admin_set_level(&mut c1, 20, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut c1, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout)
                .map_err(fail_msg)?;
            let sq = c1.next_seq();
            c1.bypass("clan create TaxClanA").map_err(fail_msg)?;
            let p_clan_a = c1
                .wait_packet(sq, timeout, |p| p.opcode == Some(0x0f))
                .map_err(|e| fail_ev("clan create TaxClanA missing 0x0f reply", e))?;
            let h_clan_a = decode_npc_html_message(&p_clan_a.body)
                .map_err(|e| fail_ev("decode TaxClanA html", e.to_string()))?;
            if !h_clan_a.html.contains("TaxClanA") || !h_clan_a.html.contains("has been created") {
                return Err(fail_ev("TaxClanA creation HTML unexpected", h_clan_a.html));
            }
            let clan_a_id = read_clan_id_ro(&db_path, "TaxClanA").map_err(fail_msg)?;
            open_admin_panel(&mut c1, timeout).map_err(fail_msg)?;
            let sq = c1.next_seq();
            c1.bypass("admin-castle-owner 1 15").map_err(fail_msg)?;
            let _ = c1
                .wait_packet(sq, timeout, |p| p.opcode == Some(0x0f))
                .map_err(|e| fail_ev("admin-castle-owner 1 15 failed", e))?;
            let (own1, tax1, tr1, _) =
                read_castle_finance_ro(&db_path, GLUDIO_ID).map_err(fail_msg)?;
            if own1 != Some(clan_a_id) || tax1 != Some(15) || tr1 != 0 {
                return Err(fail_msg(format!(
                    "Gludio assignment mismatch: own={own1:?} tax={tax1:?} tr={tr1}"
                )));
            }

            // 4. Chamberlain (12252) authorization + Seven Signs limit checks.
            let _ = talk_to_npc_at(&mut c2, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout)
                .map_err(fail_msg)?;
            let sq = c2.next_seq();
            c2.bypass("castle-chamberlain tax 10").map_err(fail_msg)?;
            let p_out = c2
                .wait_packet(sq, timeout, |p| {
                    p.opcode == Some(0x0f)
                        && decode_npc_html_message(&p.body)
                            .is_ok_and(|h| h.html.contains("Only the castle owner clan"))
                })
                .map_err(|e| fail_ev("non-owner chamberlain tax 10 missing refusal HTML", e))?;
            let _ = c2
                .wait_packet(p_out.seq, timeout, |p| p.opcode == Some(0x25))
                .map_err(|e| fail_ev("non-owner chamberlain tax 10 missing ActionFailed(0x25)", e))?;
            let (_, tax_after_outsider, _, _) =
                read_castle_finance_ro(&db_path, GLUDIO_ID).map_err(fail_msg)?;
            if tax_after_outsider != Some(15) {
                return Err(fail_msg("non-owner changed Gludio tax rate"));
            }
            let (_, ch_html) =
                talk_to_npc_at(&mut c1, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout)
                    .map_err(fail_msg)?;
            if !ch_html.contains("Tax rate: 15%") {
                return Err(fail_ev("Chamberlain HTML missing 'Tax rate: 15%'", ch_html));
            }
            for bad_tax in ["16", "-1"] {
                let sq_bad = c1.next_seq();
                c1.bypass(&format!("castle-chamberlain tax {bad_tax}")).map_err(fail_msg)?;
                let p_bad = c1
                    .wait_packet(sq_bad, timeout, |p| {
                        p.opcode == Some(0x0f)
                            && decode_npc_html_message(&p.body).is_ok_and(|h| {
                                h.html.contains("outside the allowed Seven Signs limit")
                            })
                    })
                    .map_err(|e| fail_ev(format!("invalid tax {bad_tax} missing limit refusal HTML"), e))?;
                let _ = c1
                    .wait_packet(p_bad.seq, timeout, |p| p.opcode == Some(0x25))
                    .map_err(|e| fail_ev(format!("invalid tax {bad_tax} missing ActionFailed(0x25)"), e))?;
                let (_, tax_now, _, _) =
                    read_castle_finance_ro(&db_path, GLUDIO_ID).map_err(fail_msg)?;
                if tax_now != Some(15) {
                    return Err(fail_msg(format!("invalid tax {bad_tax} mutated DB to {tax_now:?}")));
                }
            }

            // 5. Simplon displays 15%-taxed unit price (> 8532).
            let _ = talk_to_npc_at(&mut c2, SIMPLON_ID, SIMPLON_SPOT, timeout).map_err(fail_msg)?;
            let sq = c2.next_seq();
            c2.bypass("buy-shop npc").map_err(fail_msg)?;
            let p_list15 = c2
                .wait_packet(sq, timeout, |p| p.opcode == Some(0x11))
                .map_err(|e| fail_ev("Simplon 15% 0x11 failed", e))?;
            wait_trailing_action_failed(&mut c2, p_list15.seq, timeout, "Simplon 15% 0x11")?;
            let list15 = decode_purchase_list(&p_list15.body)
                .map_err(|e| fail_ev("decode Simplon 15% 0x11", e.to_string()))?;
            let p15 = list15
                .entries
                .iter()
                .find(|(id, _)| *id == ROUND_SHIELD_ID)
                .ok_or_else(|| fail_msg("Simplon 15% missing 102"))?
                .1;
            let exp_p15 = BASE_PRICE + (BASE_PRICE * 15) / 100; // 9811
            if p15 != exp_p15 {
                return Err(fail_msg(format!("Simplon 15% price expected {exp_p15}, got {p15}")));
            }

            // 6. Stale-quote negative control: c1 changes tax 15% -> 10% while c2 holds 15% list open.
            let c2_adena_pre_stale = read_char_adena_ro(&db_path, CHAR_2).map_err(fail_msg)?;
            let sq = c1.next_seq();
            c1.bypass("castle-chamberlain tax 10").map_err(fail_msg)?;
            let p_tax10 = c1
                .wait_packet(sq, timeout, |p| p.opcode == Some(0x0f))
                .map_err(|e| fail_ev("chamberlain tax 10 failed", e))?;
            let h_tax10 = decode_npc_html_message(&p_tax10.body)
                .map_err(|e| fail_ev("decode chamberlain tax 10 html", e.to_string()))?;
            if !h_tax10.html.contains("Tax rate: 10%") {
                return Err(fail_ev("chamberlain did not switch to 10%", h_tax10.html));
            }
            let sq = c2.next_seq();
            send_purchase_many_raw(&mut c2, list15.list_id, &[(ROUND_SHIELD_ID, 1)])
                .map_err(fail_msg)?;
            let p_speak = c2
                .wait_packet(sq, timeout, |p| {
                    p.opcode == Some(0x4a)
                        && decode_speak(&p.body)
                            .is_ok_and(|sp| sp.text.contains("shop quote has changed"))
                })
                .map_err(|e| fail_ev("stale quote purchase missing Speak warning", e))?;
            wait_trailing_action_failed(&mut c2, p_speak.seq, timeout, "stale quote purchase 0x4a")?;
            let (_, _, tr_stale, inc_stale) =
                read_castle_finance_ro(&db_path, GLUDIO_ID).map_err(fail_msg)?;
            if read_char_adena_ro(&db_path, CHAR_2).map_err(fail_msg)? != c2_adena_pre_stale
                || tr_stale != 0
                || inc_stale != 0
            {
                return Err(fail_msg("stale quote purchase mutated buyer adena or treasury"));
            }

            // 7. Live 10%-taxed purchase (Aden ownerless -> 100% of tax goes to Gludio treasury).
            let _ = talk_to_npc_at(&mut c2, SIMPLON_ID, SIMPLON_SPOT, timeout).map_err(fail_msg)?;
            let sq = c2.next_seq();
            c2.bypass("buy-shop npc").map_err(fail_msg)?;
            let p_list10 = c2
                .wait_packet(sq, timeout, |p| p.opcode == Some(0x11))
                .map_err(|e| fail_ev("Simplon 10% 0x11 failed", e))?;
            wait_trailing_action_failed(&mut c2, p_list10.seq, timeout, "Simplon 10% 0x11")?;
            let list10 = decode_purchase_list(&p_list10.body)
                .map_err(|e| fail_ev("decode Simplon 10% 0x11", e.to_string()))?;
            let p10 = list10
                .entries
                .iter()
                .find(|(id, _)| *id == ROUND_SHIELD_ID)
                .ok_or_else(|| fail_msg("Simplon 10% missing 102"))?
                .1;
            let tax_10 = (BASE_PRICE * 10) / 100; // 853
            let charge_10 = BASE_PRICE + tax_10; // 9385
            if p10 != charge_10 {
                return Err(fail_msg(format!("Simplon 10% price expected {charge_10}, got {p10}")));
            }
            // C4 Gludio castle tax schedule: sysget_rate=40% (Aden unowned -> gross=511).
            let exp_gludio_10 = (tax_10 * (100 - 40)) / 100; // 511
            let c2_ad_pre = read_char_adena_ro(&db_path, CHAR_2).map_err(fail_msg)?;
            let sq = c2.next_seq();
            send_purchase_many_raw(&mut c2, list10.list_id, &[(ROUND_SHIELD_ID, 1)])
                .map_err(fail_msg)?;
            let _ = c2
                .wait_packet(sq, timeout, |p| p.opcode == Some(0x1b))
                .map_err(|e| fail_ev("10%-taxed Simplon buy missing 0x1b", e))?;
            let c2_ad_post = read_char_adena_ro(&db_path, CHAR_2).map_err(fail_msg)?;
            let (_, _, tr_10, inc_10) =
                read_castle_finance_ro(&db_path, GLUDIO_ID).map_err(fail_msg)?;
            if c2_ad_pre - c2_ad_post != charge_10 || tr_10 != exp_gludio_10 || inc_10 != exp_gludio_10 {
                return Err(fail_msg(format!(
                    "10% taxed buy mismatch: delta={} exp={charge_10} tr={tr_10} inc={inc_10} exp_tax={exp_gludio_10} (raw_tax={tax_10}, sysget=40%)",
                    c2_ad_pre - c2_ad_post
                )));
            }

            // 8. Live Aden tribute split: c2 creates TaxClanB and claims Aden (5) at 15%; c1 buys at Gludio (1, 10%).
            admin_set_level(&mut c2, 20, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut c2, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout)
                .map_err(fail_msg)?;
            let sq = c2.next_seq();
            c2.bypass("clan create TaxClanB").map_err(fail_msg)?;
            let p_clan_b = c2
                .wait_packet(sq, timeout, |p| p.opcode == Some(0x0f))
                .map_err(|e| fail_ev("clan create TaxClanB missing 0x0f reply", e))?;
            let h_clan_b = decode_npc_html_message(&p_clan_b.body)
                .map_err(|e| fail_ev("decode TaxClanB html", e.to_string()))?;
            if !h_clan_b.html.contains("TaxClanB") || !h_clan_b.html.contains("has been created") {
                return Err(fail_ev("TaxClanB creation HTML unexpected", h_clan_b.html));
            }
            let _clan_b_id = read_clan_id_ro(&db_path, "TaxClanB").map_err(fail_msg)?;
            open_admin_panel(&mut c2, timeout).map_err(fail_msg)?;
            let sq = c2.next_seq();
            c2.bypass("admin-castle-owner 5 15").map_err(fail_msg)?;
            let _ = c2
                .wait_packet(sq, timeout, |p| p.opcode == Some(0x0f))
                .map_err(|e| fail_ev("admin-castle-owner 5 15 failed", e))?;

            let c1_ad_pre = read_char_adena_ro(&db_path, CHAR_1).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut c1, SIMPLON_ID, SIMPLON_SPOT, timeout).map_err(fail_msg)?;
            let sq = c1.next_seq();
            c1.bypass("buy-shop npc").map_err(fail_msg)?;
            let p_list_trib = c1
                .wait_packet(sq, timeout, |p| p.opcode == Some(0x11))
                .map_err(|e| fail_ev("Simplon tribute buy 0x11 failed", e))?;
            wait_trailing_action_failed(&mut c1, p_list_trib.seq, timeout, "Simplon tribute 0x11")?;
            let list_trib = decode_purchase_list(&p_list_trib.body)
                .map_err(|e| fail_ev("decode tribute 0x11", e.to_string()))?;
            let sq = c1.next_seq();
            send_purchase_many_raw(&mut c1, list_trib.list_id, &[(ROUND_SHIELD_ID, 1)])
                .map_err(fail_msg)?;
            let _ = c1
                .wait_packet(sq, timeout, |p| p.opcode == Some(0x1b))
                .map_err(|e| fail_ev("tribute Simplon buy missing 0x1b", e))?;
            let c1_ad_post = read_char_adena_ro(&db_path, CHAR_1).map_err(fail_msg)?;
            // C4 Gludio->Aden schedule: sysget_rate=40% -> gross=511, tribute_rate=25% -> Aden=127, Gludio=384.
            let aden_credit = (exp_gludio_10 * 25) / 100; // 127
            let gludio_credit = exp_gludio_10 - aden_credit; // 384
            let exp_g_total = exp_gludio_10 + gludio_credit; // 895
            let (_, _, g_tr, g_inc) =
                read_castle_finance_ro(&db_path, GLUDIO_ID).map_err(fail_msg)?;
            let (_, _, a_tr, a_inc) =
                read_castle_finance_ro(&db_path, ADEN_ID).map_err(fail_msg)?;
            if c1_ad_pre - c1_ad_post != charge_10
                || g_tr != exp_g_total
                || g_inc != exp_g_total
                || a_tr != aden_credit
                || a_inc != aden_credit
            {
                return Err(fail_msg(format!(
                    "Aden tribute split mismatch: delta={} g_tr={g_tr} g_inc={g_inc} a_tr={a_tr} a_inc={a_inc} (exp g={exp_g_total}, a={aden_credit})",
                    c1_ad_pre - c1_ad_post,
                )));
            }

            Ok(format!(
                "Simplon(7253) ownerless 0%={BASE_PRICE} -> 15%={exp_p15} -> stale-quote refused -> 10%={charge_10} (raw_tax={tax_10}, net_gludio={exp_gludio_10} @40% sysget) -> Aden tribute split (Gludio +{gludio_credit}, Aden +{aden_credit} @25% tribute) verified live in castle_sieges & castle_tax_income"
            ))
        })();
        c1.logout_graceful(Duration::from_secs(2));
        c2.logout_graceful(Duration::from_secs(2));
        inner
    })();

    let tax_status = harness.stop_keep_db();
    if !tax_status.clean {
        let merged = match ctx.server_log_tail.take() {
            Some(prev) => format!("{prev}
--- castle_shop_tax_live harness ---
{}", tax_status.log_full),
            None => tax_status.log_full.clone(),
        };
        ctx.server_log_tail = Some(merged);
        return Err(fail_ev(
            "castle_shop_tax_live harness did not shut down cleanly",
            tax_status.log_full,
        ));
    }
    res
}

fn wait_npc_html_after_bypass(
    c: &mut C4WireClient,
    cmd: &str,
    timeout: Duration,
) -> Result<String, String> {
    let seq = c.next_seq();
    c.bypass(cmd)?;
    let pkt = c
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("bypass '{cmd}' wait NpcHtmlMessage(0x0f): {e}"))?;
    decode_npc_html_message(&pkt.body)
        .map(|h| h.html)
        .map_err(|e| format!("decode NpcHtmlMessage: {e}"))
}

fn load_npc_spawn_spots_from_data(
    data_dir: &Path,
    wanted_ids: &[i32],
) -> Result<std::collections::HashMap<i32, Vec<(i32, i32, i32)>>, String> {
    let wanted: HashSet<i32> = wanted_ids.iter().copied().collect();
    let mut out: std::collections::HashMap<i32, Vec<(i32, i32, i32)>> =
        std::collections::HashMap::new();
    let spawns_dir = data_dir.join("Npcs").join("Spawns");
    let entries = fs::read_dir(&spawns_dir)
        .map_err(|e| format!("read {}: {e}", spawns_dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let raw = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let zones = match val.as_array() {
            Some(arr) => arr.as_slice(),
            None => std::slice::from_ref(&val),
        };
        for zone in zones {
            let bounds_pt = zone
                .get("bounds")
                .and_then(Value::as_array)
                .and_then(|b| b.first())
                .and_then(|b| {
                    let x = b.get("locX").and_then(Value::as_i64)? as i32;
                    let y = b.get("locY").and_then(Value::as_i64)? as i32;
                    let min_z = b.get("minZ").and_then(Value::as_i64).unwrap_or(-3500) as i32;
                    let max_z = b.get("maxZ").and_then(Value::as_i64).unwrap_or(min_z as i64) as i32;
                    Some((x, y, (min_z + max_z) / 2))
                });
            let Some(spawns) = zone.get("spawns").and_then(Value::as_array) else {
                continue;
            };
            for sp in spawns {
                let Some(sid) = sp.get("selfId").and_then(Value::as_i64).map(|v| v as i32) else {
                    continue;
                };
                if !wanted.contains(&sid) {
                    continue;
                }
                let coords = sp.get("coords").and_then(Value::as_array);
                let mut added = false;
                if let Some(arr) = coords {
                    for c in arr {
                        if let (Some(x), Some(y), Some(z)) = (
                            c.get("locX").and_then(Value::as_i64),
                            c.get("locY").and_then(Value::as_i64),
                            c.get("locZ").and_then(Value::as_i64),
                        ) {
                            out.entry(sid).or_default().push((x as i32, y as i32, z as i32));
                            added = true;
                        }
                    }
                }
                if !added {
                    if let Some(pt) = bounds_pt {
                        out.entry(sid).or_default().push(pt);
                    }
                }
            }
        }
    }
    Ok(out)
}

fn npc_first_spot(
    spots: &std::collections::HashMap<i32, Vec<(i32, i32, i32)>>,
    npc_id: i32,
) -> Result<(i32, i32, i32), String> {
    spots
        .get(&npc_id)
        .and_then(|v| v.first().copied())
        .ok_or_else(|| format!("missing static spawn coordinate for NPC {npc_id}"))
}

fn quest_event_at(
    c: &mut C4WireClient,
    npc_id: i32,
    spot: (i32, i32, i32),
    quest_id: i32,
    event: &str,
    timeout: Duration,
) -> Result<String, String> {
    let html = open_quest_dialog_at(c, npc_id, spot, quest_id, timeout)?;
    let cmd = format!("bypass -h quest {quest_id} {event}");
    if !html.contains(&cmd) {
        return Err(format!("q{quest_id} at npc {npc_id} missing '{event}' link: {html}"));
    }
    let out = wait_npc_html_after_bypass(c, &format!("quest {quest_id} {event}"), timeout)?;
    c.pump(Duration::from_millis(120));
    Ok(out)
}

fn quest_cond_ro(db_path: &Path, cname: &str, quest_id: i32) -> Result<(String, i32), String> {
    let Some((state, vars_json)) = read_quest_state_ro(db_path, cname, quest_id)? else {
        return Ok(("created".to_string(), 0));
    };
    let cond = serde_json::from_str::<Value>(&vars_json)
        .ok()
        .and_then(|v| v.get("cond").and_then(|c| c.as_str().and_then(|s| s.parse::<i32>().ok()).or_else(|| c.as_i64().map(|n| n as i32))))
        .unwrap_or(0);
    Ok((state, cond))
}

fn locate_spawned_quest_mob(
    c: &mut C4WireClient,
    template_id: i32,
    center: (i32, i32, i32),
    since_seq: u64,
    excluded: &HashSet<i32>,
    max_secs: u64,
    timeout: Duration,
) -> Result<(i32, i32, i32, i32), String> {
    admin_teleport_and_appear(c, center.0, center.1, center.2, timeout)?;
    let deadline = Instant::now() + Duration::from_secs(max_secs);
    let mut mob_opt = None;
    while Instant::now() < deadline {
        c.pump(Duration::from_millis(150));
        let mut best: Option<(f64, i32, i32, i32, i32)> = None;
        for p in c.packets_from(since_seq) {
            if p.opcode == Some(0x16) {
                if let Ok(info) = decode_npc_info_header(&p.body) {
                    if info.template_id == template_id && !excluded.contains(&info.object_id) {
                        let d = dist_2d(info.x, info.y, center.0, center.1);
                        if d <= 3500.0 && best.is_none_or(|b| d < b.0) {
                            best = Some((d, info.object_id, info.x, info.y, info.z));
                        }
                    }
                }
            }
        }
        if let Some(b) = best {
            mob_opt = Some(b);
            break;
        }
    }
    let (_, oid, mx, my, mz) = mob_opt.ok_or_else(|| {
        format!("spawned quest mob {template_id} did not appear near {center:?}")
    })?;
    Ok((oid, mx, my, mz))
}

fn latest_abn_entries(c: &C4WireClient) -> Vec<(i32, i16, i32)> {
    c.packet_log()
        .iter()
        .rev()
        .find(|p| p.opcode == Some(0x7f))
        .and_then(|p| decode_abnormal_status_entries(&p.body).ok())
        .unwrap_or_default()
}

/// Cleanses Paralysis (4117) via Bishop Purify (1018) with bounded cooldown retries when a
/// healer is available, and waits out short Shock (4072/4073) so `Action (0x04)` is not
/// rejected with `ActionFailed (0x25)`.
fn clear_cc_debuffs(
    c: &mut C4WireClient,
    actor_id: i32,
    mut healer: Option<&mut C4WireClient>,
    tank_max_hp: i64,
    timeout: Duration,
) -> Result<(), String> {
    if latest_abn_entries(c).iter().any(|&(sid, _, _)| sid == 4117)
        && let Some(h) = healer.as_deref_mut()
    {
        let purify_budget = timeout.max(Duration::from_secs(20));
        let deadline = Instant::now() + purify_budget;
        let mut next_purify_at = Instant::now();
        let mut last_attempt_note = String::new();
        while latest_abn_entries(c).iter().any(|&(sid, _, _)| sid == 4117) {
            if Instant::now() >= deadline {
                return Err(format!(
                    "Bishop Purify (1018) did not cleanse Paralysis (4117) within {purify_budget:?}: last={last_attempt_note} abns={:?}",
                    latest_abn_entries(c)
                ));
            }
            if Instant::now() < next_purify_at {
                let _ = c.poll_packet(Duration::from_millis(120));
                let _ = h.poll_packet(Duration::from_millis(40));
                continue;
            }
            let seq_h = h.next_seq();
            let seq_c = c.next_seq();
            h.skill_use(1018, false, false)?;
            let h_ack = h.wait_packet(seq_h, timeout.min(Duration::from_secs(3)), |p| {
                p.opcode == Some(0x25)
                    || (p.opcode == Some(0x48)
                        && decode_magic_skill_use(&p.body).is_ok_and(|m| m.skill_id == 1018))
            });
            match h_ack {
                Ok(pkt) if pkt.opcode == Some(0x48) => {
                    let (hit_ms, reuse_ms) = decode_magic_skill_use(&pkt.body)
                        .map(|m| {
                            let h_ms = u64::try_from(m.hit_time_ms.max(0)).unwrap_or(4000).clamp(200, 8000);
                            let r_ms = u64::try_from(m.reuse_ms.max(0)).unwrap_or(15_000).clamp(h_ms, 20_000);
                            (h_ms, r_ms)
                        })
                        .unwrap_or((4000, 15_000));
                    next_purify_at = Instant::now() + Duration::from_millis(reuse_ms + 300);
                    let wait_res = c.wait_packet(
                        seq_c,
                        Duration::from_millis(hit_ms + 1500).min(deadline.saturating_duration_since(Instant::now()).max(Duration::from_millis(200))),
                        |p| {
                            p.opcode == Some(0x7f)
                                && decode_abnormal_status_entries(&p.body)
                                    .is_ok_and(|es| !es.iter().any(|&(sid, _, _)| sid == 4117))
                        },
                    );
                    last_attempt_note = match wait_res {
                        Ok(_) => "cleansed".to_string(),
                        Err(e) => format!("cast_0x48_no_clear({e})"),
                    };
                    h.pump(Duration::from_millis(200));
                }
                Ok(_) => {
                    last_attempt_note = "purify_0x25_cooldown_or_rejected".to_string();
                    next_purify_at = Instant::now() + Duration::from_millis(1000);
                    let _ = c.poll_packet(Duration::from_millis(120));
                }
                Err(e) => {
                    last_attempt_note = format!("purify_no_ack({e})");
                    next_purify_at = Instant::now() + Duration::from_millis(500);
                    let _ = c.poll_packet(Duration::from_millis(120));
                }
            }
        }
    }
    if let Some((_, _, stun_dur)) = latest_abn_entries(c)
        .iter()
        .find(|&&(sid, _, _)| matches!(sid, 4072 | 4073))
        .copied()
    {
        let wait_s = u64::try_from(stun_dur.clamp(1, 12)).unwrap_or(10) + 1;
        let stun_deadline = Instant::now() + Duration::from_secs(wait_s);
        let mut last_heal = Instant::now() - Duration::from_secs(10);
        while Instant::now() < stun_deadline {
            let _ = c.poll_packet(Duration::from_millis(200));
            if let Some(h) = healer.as_deref_mut() {
                h.pump(Duration::from_millis(20));
                if tank_max_hp > 0
                    && last_heal.elapsed() >= Duration::from_millis(3200)
                    && latest_hp_mp_for(c, actor_id, 0)
                        .0
                        .is_some_and(|hp| i64::from(hp) * 100 < tank_max_hp * 75)
                {
                    let _ = h.skill_use(1218, false, false);
                    last_heal = Instant::now();
                }
            }
            if !latest_abn_entries(c)
                .iter()
                .any(|&(sid, _, _)| matches!(sid, 4072 | 4073))
            {
                break;
            }
        }
    }
    Ok(())
}

fn kill_spawned_quest_mob(
    c: &mut C4WireClient,
    actor_id: i32,
    template_id: i32,
    mob: (i32, i32, i32, i32),
    excluded: &mut HashSet<i32>,
    max_secs: u64,
    timeout: Duration,
    mut healer: Option<&mut C4WireClient>,
) -> Result<i32, String> {
    let (oid, mx, my, mz) = mob;
    let (ax, ay, _) = c.actor_loc();
    if dist_2d(ax, ay, mx, my) > 120.0 {
        admin_teleport_and_appear(c, mx + 25, my, mz, timeout)?;
        c.pump(Duration::from_millis(120));
    }
    let tank_max_hp = latest_user_info_for(c, actor_id, 0)
        .map(|u| i64::from(u.max_hp))
        .unwrap_or(0);
    if let Some(h) = healer.as_deref_mut() {
        admin_teleport_and_appear(h, mx + 45, my, mz, timeout)
            .map_err(|e| format!("healer teleport for quest mob {template_id}: {e}"))?;
        h.pump(Duration::from_millis(200));
        let (tx, ty, tz) = c.actor_loc();
        select_target(h, actor_id, tx, ty, tz, timeout)
            .map_err(|e| format!("healer select actor {actor_id} for quest mob {template_id}: {e}"))?;
    }
    let seq_kill = c.next_seq();
    let mut last_sel_err = None;
    for attempt in 0..3 {
        clear_cc_debuffs(c, actor_id, healer.as_deref_mut(), tank_max_hp, timeout)
            .map_err(|e| format!("clear CC before selecting quest mob {template_id} oid={oid}: {e}"))?;
        match select_target(c, oid, mx, my, mz, timeout) {
            Ok(()) => {
                last_sel_err = None;
                break;
            }
            Err(e) => {
                let cc_active = latest_abn_entries(c)
                    .iter()
                    .any(|&(sid, _, _)| matches!(sid, 4072 | 4073 | 4117));
                last_sel_err = Some(e);
                if !cc_active || attempt == 2 {
                    break;
                }
            }
        }
    }
    if let Some(e) = last_sel_err {
        return Err(format!("select spawned quest mob {template_id} oid={oid}: {e}"));
    }
    let kill_deadline = Instant::now() + Duration::from_secs(max_secs);
    let mut last_send = Instant::now() - Duration::from_secs(5);
    let mut last_purify = Instant::now() - Duration::from_secs(20);
    let mut last_heal = Instant::now() - Duration::from_secs(10);
    while Instant::now() < kill_deadline {
        if last_send.elapsed() >= Duration::from_millis(2000) {
            c.attack(oid, mx, my, mz, false)?;
            last_send = Instant::now();
        }
        let _ = c.poll_packet(Duration::from_millis(140));
        if let Some(h) = healer.as_deref_mut() {
            h.pump(Duration::from_millis(20));
            let has_paralyze = c
                .packets_from(seq_kill)
                .filter(|p| p.opcode == Some(0x7f))
                .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
                .last()
                .is_some_and(|es| es.iter().any(|&(sid, _, _)| sid == 4117));
            if has_paralyze && last_purify.elapsed() >= Duration::from_secs(5) {
                let _ = h.skill_use(1018, false, false);
                last_purify = Instant::now();
            } else if tank_max_hp > 0
                && last_heal.elapsed() >= Duration::from_millis(3200)
                && latest_hp_mp_for(c, actor_id, seq_kill)
                    .0
                    .is_some_and(|hp| i64::from(hp) * 100 < tank_max_hp * 75)
            {
                let _ = h.skill_use(1218, false, false);
                last_heal = Instant::now();
            }
        }
        let (mob_died, actor_died) = {
            let mut md = false;
            let mut ad = false;
            for p in c.packets_from(seq_kill) {
                if p.opcode == Some(0x06) {
                    if let Ok(d) = decode_die(&p.body) {
                        if d.object_id == oid {
                            md = true;
                            break;
                        }
                        if d.object_id == actor_id {
                            ad = true;
                        }
                    }
                }
            }
            (md, ad)
        };
        if mob_died {
            excluded.insert(oid);
            c.pump(Duration::from_millis(200));
            return Ok(oid);
        }
        if actor_died {
            let mut sys_msgs: Vec<(i32, Vec<i32>)> = Vec::new();
            let mut attackers = HashSet::new();
            let mut atks: Vec<(i32, i32, i32)> = Vec::new();
            let mut skills_seen: Vec<(i32, i32)> = Vec::new();
            let mut last_abn_before_die: Vec<i32> = Vec::new();
            let mut die_seen = false;
            for p in c.packets_from(seq_kill) {
                if p.opcode == Some(0x06) && decode_die(&p.body).is_ok_and(|d| d.object_id == actor_id) {
                    die_seen = true;
                }
                if !die_seen
                    && p.opcode == Some(0x7f)
                    && let Ok(es) = decode_abnormal_status_entries(&p.body)
                {
                    last_abn_before_die = es.into_iter().map(|(sid, _, _)| sid).collect();
                }
                if p.opcode == Some(0x48)
                    && let Ok(m) = decode_magic_skill_use(&p.body)
                {
                    skills_seen.push((m.actor_id, m.skill_id));
                }
                if p.opcode == Some(0x64)
                    && let Ok(m) = decode_system_message(&p.body)
                {
                    let nums: Vec<i32> = m
                        .params
                        .iter()
                        .filter_map(|pr| match pr {
                            SysMsgParam::Int { value, .. } => Some(*value),
                            _ => None,
                        })
                        .collect();
                    sys_msgs.push((m.message_id, nums));
                }
                if p.opcode == Some(0x05) && p.body.len() >= 13 {
                    let atk = i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]);
                    let tgt = i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]]);
                    let dmg = i32::from_le_bytes([p.body[9], p.body[10], p.body[11], p.body[12]]);
                    if atk != actor_id {
                        attackers.insert(atk);
                    }
                    atks.push((atk, tgt, dmg));
                }
            }
            let recent_msgs: Vec<_> = sys_msgs.into_iter().rev().take(12).collect();
            let ui_diag = latest_user_info_for(c, actor_id, 0).map(|u| {
                (u.p_def, u.m_def, u.p_atk, u.max_hp)
            });
            let mob_hp = latest_hp_mp_for(c, oid, seq_kill).0;
            let my_hits: Vec<i32> = atks.iter().filter(|&&(a, t, _)| a == actor_id && t == oid).map(|&(_, _, d)| d).collect();
            let my_total_dmg: i64 = my_hits.iter().map(|&d| i64::from(d)).sum();
            let mob_skills: Vec<i32> = skills_seen.iter().filter(|&&(a, _)| a == oid).map(|&(_, s)| s).collect();
            let all_paralyze_4117 = skills_seen.iter().filter(|&&(_, s)| s == 4117).count();
            let all_drain_4152 = skills_seen.iter().filter(|&&(_, s)| s == 4152).count();
            return Err(format!(
                "actor died while fighting quest mob {template_id} (oid={oid}, loc={:?}, mob=({mx},{my},{mz}), attackers={}, my_hits={}, my_dmg={my_total_dmg}, mob_hp={mob_hp:?}, mob_skills={mob_skills:?}, n4117={all_paralyze_4117}, n4152={all_drain_4152}, pre_die_abn={last_abn_before_die:?}, ui={ui_diag:?}, tail_msgs={recent_msgs:?})",
                c.actor_loc(),
                attackers.len(),
                my_hits.len(),
            ));
        }
    }
    let mob_hp = latest_hp_mp_for(c, oid, seq_kill).0;
    let actor_hp = latest_hp_mp_for(c, actor_id, seq_kill).0;
    let ui_diag = latest_user_info_for(c, actor_id, 0).map(|u| (u.p_def, u.m_def, u.p_atk, u.atk_spd, u.max_hp));
    let sys_tail: Vec<(i32, Vec<i32>)> = c
        .packets_from(seq_kill)
        .filter(|p| p.opcode == Some(0x64))
        .filter_map(|p| {
            let m = decode_system_message(&p.body).ok()?;
            let nums: Vec<i32> = m.params.iter().filter_map(|pr| match pr { SysMsgParam::Int { value, .. } => Some(*value), _ => None }).collect();
            Some((m.message_id, nums))
        })
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .take(10)
        .collect();
    Err(format!(
        "timed out killing spawned quest mob {template_id} oid={oid} (mob_hp={mob_hp:?}, actor_hp={actor_hp:?}, ui={ui_diag:?}, tail_msgs={sys_tail:?})"
    ))
}

fn wait_and_kill_spawned_quest_mob(
    c: &mut C4WireClient,
    actor_id: i32,
    template_id: i32,
    center: (i32, i32, i32),
    since_seq: u64,
    excluded: &mut HashSet<i32>,
    max_secs: u64,
    timeout: Duration,
) -> Result<i32, String> {
    let mob = locate_spawned_quest_mob(c, template_id, center, since_seq, excluded, max_secs, timeout)?;
    kill_spawned_quest_mob(c, actor_id, template_id, mob, excluded, max_secs, timeout, None)
}

fn find_live_mob_any(
    c: &C4WireClient,
    template_ids: &[i32],
    excluded: &HashSet<i32>,
    max_dist: f64,
) -> Option<(i32, i32, i32, i32, i32)> {
    let (ax, ay, _) = c.actor_loc();
    let mut latest: std::collections::HashMap<i32, (i32, i32, i32, i32)> =
        std::collections::HashMap::new();
    let mut dead: HashSet<i32> = HashSet::new();
    for p in c.packets_from(0) {
        match p.opcode {
            Some(0x16) => {
                if let Ok(info) = decode_npc_info_header(&p.body) {
                    if template_ids.contains(&info.template_id) && !excluded.contains(&info.object_id) {
                        dead.remove(&info.object_id);
                        latest.insert(info.object_id, (info.template_id, info.x, info.y, info.z));
                    }
                }
            }
            Some(0x06) => {
                if let Ok(d) = decode_die(&p.body) {
                    dead.insert(d.object_id);
                }
            }
            Some(0x12) => {
                if let Ok(del) = decode_delete_object_id(&p.body) {
                    latest.remove(&del);
                }
            }
            _ => {}
        }
    }
    latest
        .into_iter()
        .filter(|(oid, _)| !dead.contains(oid))
        .map(|(oid, (tid, x, y, z))| (dist_2d(ax, ay, x, y), oid, tid, x, y, z))
        .filter(|&(d, _, _, _, _, _)| d <= max_dist)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, oid, tid, x, y, z)| (oid, tid, x, y, z))
}

#[allow(clippy::too_many_arguments)]
fn hunt_mobs_until(
    c: &mut C4WireClient,
    actor_id: i32,
    template_ids: &[i32],
    spots: &[(i32, i32, i32)],
    excluded: &mut HashSet<i32>,
    max_kills: usize,
    label: &str,
    timeout: Duration,
    on_after_kill: impl FnMut(&mut C4WireClient, &HashSet<i32>) -> Result<bool, String>,
) -> Result<usize, String> {
    hunt_mobs_until_inner(c, actor_id, template_ids, spots, excluded, max_kills, label, timeout, &[], false, None, on_after_kill)
}

#[allow(clippy::too_many_arguments)]
fn hunt_mobs_until_inner(
    c: &mut C4WireClient,
    actor_id: i32,
    template_ids: &[i32],
    spots: &[(i32, i32, i32)],
    excluded: &mut HashSet<i32>,
    max_kills: usize,
    label: &str,
    timeout: Duration,
    fight_pots: &[(i32, u64)],
    hop_spot_each_kill: bool,
    safe_rest_spot: Option<(i32, i32, i32)>,
    mut on_after_kill: impl FnMut(&mut C4WireClient, &HashSet<i32>) -> Result<bool, String>,
) -> Result<usize, String> {
    if spots.is_empty() {
        return Err(format!("{label}: no spawn spots configured for {template_ids:?}"));
    }
    let mut kills = 0usize;
    let mut spot_idx = 0usize;
    let mut empty_sweeps = 0usize;
    let mut last_tp = Instant::now() - Duration::from_secs(10);
    let mut pot_oids: Vec<(i32, u64, Option<i32>, Instant)> = fight_pots
        .iter()
        .map(|&(iid, iv)| (iid, iv, None, Instant::now() - Duration::from_secs(60)))
        .collect();
    let mut cur_hp: u32 = 0;
    let mut max_hp_seen: u32 = 0;
    for pkt in c.packets_from(0) {
        if pkt.opcode == Some(0x0e) {
            if let Ok(su) = decode_status_update(&pkt.body) {
                if su.object_id == actor_id {
                    for &(a, v) in &su.attrs {
                        if a == 0x09 && v > 0 {
                            cur_hp = v;
                            max_hp_seen = max_hp_seen.max(v);
                        } else if a == 0x0a && v > 0 {
                            max_hp_seen = max_hp_seen.max(v);
                        }
                    }
                }
            }
        }
    }
    if !pot_oids.is_empty() {
        if let Ok(inv) = request_items_list(c, timeout) {
            for entry in &mut pot_oids {
                entry.2 = inv.iter().find(|it| it.item_id == entry.0).map(|it| it.object_id);
            }
        }
    }
    while kills < max_kills {
        let mut target = find_live_mob_any(c, template_ids, excluded, 2200.0);
        if target.is_none() || last_tp.elapsed() > Duration::from_secs(45) {
            let sp = spots[spot_idx % spots.len()];
            spot_idx += 1;
            admin_teleport_and_appear(c, sp.0, sp.1, sp.2, timeout)?;
            c.pump(Duration::from_millis(260));
            last_tp = Instant::now();
            target = find_live_mob_any(c, template_ids, excluded, 3200.0);
        }
        let Some((oid, tid, mx, my, mz)) = target else {
            empty_sweeps += 1;
            if empty_sweeps >= spots.len().saturating_mul(2) {
                if empty_sweeps > spots.len().saturating_mul(6) + 20 {
                    return Err(format!("{label}: timed out waiting for respawn of {template_ids:?}"));
                }
                c.pump(Duration::from_millis(1200));
            }
            continue;
        };
        empty_sweeps = 0;
        let (ax, ay, _) = c.actor_loc();
        if dist_2d(ax, ay, mx, my) > 120.0 {
            admin_teleport_and_appear(c, mx + 25, my, mz, timeout)?;
            c.pump(Duration::from_millis(120));
        }
        let seq_kill = c.next_seq();
        if select_target(c, oid, mx, my, mz, timeout).is_err() {
            excluded.insert(oid);
            continue;
        }
        let deadline = Instant::now() + Duration::from_secs(if pot_oids.is_empty() { 30 } else { 60 });
        let mut last_send = Instant::now() - Duration::from_secs(2);
        let mut died = false;
        while Instant::now() < deadline {
            let hp_low = max_hp_seen > 0 && cur_hp > 0 && (cur_hp as i64) * 100 < (max_hp_seen as i64) * 85;
            for entry in &mut pot_oids {
                if let Some(poid) = entry.2 {
                    let eff_iv = if entry.0 == 5592 && hp_low { entry.1.min(2_000) } else { entry.1 };
                    if entry.3.elapsed() >= Duration::from_millis(eff_iv) {
                        let _ = c.use_item(poid);
                        entry.3 = Instant::now();
                    }
                }
            }
            if last_send.elapsed() >= Duration::from_millis(700) {
                c.attack(oid, mx, my, mz, false)?;
                last_send = Instant::now();
            }
            let _ = c.poll_packet(Duration::from_millis(50));
            for p in c.packets_from(seq_kill) {
                if p.opcode == Some(0x0e) {
                    if let Ok(su) = decode_status_update(&p.body) {
                        if su.object_id == actor_id {
                            for &(a, v) in &su.attrs {
                                if a == 0x09 && v > 0 {
                                    cur_hp = v;
                                    max_hp_seen = max_hp_seen.max(v);
                                } else if a == 0x0a && v > 0 {
                                    max_hp_seen = max_hp_seen.max(v);
                                }
                            }
                        }
                    }
                } else if p.opcode == Some(0x06) {
                    if let Ok(d) = decode_die(&p.body) {
                        if d.object_id == oid {
                            died = true;
                            break;
                        }
                        if d.object_id == actor_id {
                            return Err(format!("{label}: actor died killing mob {tid} oid={oid}"));
                        }
                    }
                }
            }
            if died {
                break;
            }
        }
        if !died {
            excluded.insert(oid);
            continue;
        }
        excluded.insert(oid);
        kills += 1;
        c.pump(Duration::from_millis(80));
        if hop_spot_each_kill {
            last_tp = Instant::now() - Duration::from_secs(60);
        }
        if let Some(rest) = safe_rest_spot {
            if max_hp_seen > 0 && cur_hp > 0 && (cur_hp as i64) * 100 < (max_hp_seen as i64) * 75 {
                let target_hp = ((max_hp_seen as u64) * 90 / 100) as u32;
                let _ = admin_teleport_and_appear(c, rest.0, rest.1, rest.2, timeout);
                let rest_start = Instant::now();
                let mut rest_seq = c.next_seq();
                while cur_hp < target_hp && rest_start.elapsed() < Duration::from_secs(45) {
                    for entry in &mut pot_oids {
                        if entry.0 == 1539 {
                            if let Some(poid) = entry.2 {
                                if entry.3.elapsed() >= Duration::from_millis(entry.1) {
                                    let _ = c.use_item(poid);
                                    entry.3 = Instant::now();
                                }
                            }
                        }
                    }
                    c.pump(Duration::from_millis(500));
                    for p in c.packets_from(rest_seq) {
                        if p.opcode == Some(0x0e) {
                            if let Ok(su) = decode_status_update(&p.body) {
                                if su.object_id == actor_id {
                                    for &(a, v) in &su.attrs {
                                        if a == 0x09 && v > 0 {
                                            cur_hp = v;
                                            max_hp_seen = max_hp_seen.max(v);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    rest_seq = c.next_seq();
                }
                last_tp = Instant::now() - Duration::from_secs(60);
            }
        }
        if kills % 20 == 0 {
            let _ = admin_full_buff(c, timeout);
        }
        if on_after_kill(c, excluded)? {
            return Ok(kills);
        }
    }
    Err(format!("{label}: reached max_kills={max_kills} without satisfying completion"))
}

fn collect_spots_for(
    all: &std::collections::HashMap<i32, Vec<(i32, i32, i32)>>,
    ids: &[i32],
    cap: usize,
) -> Vec<(i32, i32, i32)> {
    let mut out = Vec::new();
    for &id in ids {
        if let Some(v) = all.get(&id) {
            for &pt in v {
                if out.iter().all(|&e: &(i32, i32, i32)| dist_2d(e.0, e.1, pt.0, pt.1) > 450.0) {
                    out.push(pt);
                    if out.len() >= cap {
                        return out;
                    }
                }
            }
        }
    }
    out
}

fn equip_item_by_self_id(
    c: &mut C4WireClient,
    self_id: i32,
    timeout: Duration,
) -> Result<(), String> {
    let inv = request_items_list(c, timeout)?;
    let entry = inv
        .iter()
        .find(|it| it.item_id == self_id)
        .ok_or_else(|| format!("item {self_id} missing in inventory"))?;
    if !entry.equipped {
        c.use_item(entry.object_id)?;
        c.pump(Duration::from_millis(180));
    }
    Ok(())
}

fn use_item_by_self_id(
    c: &mut C4WireClient,
    self_id: i32,
    timeout: Duration,
) -> Result<(), String> {
    let inv = request_items_list(c, timeout)?;
    if let Some(entry) = inv.iter().find(|it| it.item_id == self_id) {
        c.use_item(entry.object_id)?;
        c.pump(Duration::from_millis(80));
    }
    Ok(())
}

fn learn_expertise_up_to(c: &mut C4WireClient, max_lv: i32, timeout: Duration) {
    for lv in 1..=max_lv {
        let s = c.next_seq();
        let _ = c.bypass("skill-learn");
        let _ = c.wait_packet(s, timeout, |p| p.opcode == Some(0x8a));
        let sa = c.next_seq();
        let _ = c.acquire_skill(239, lv, 0);
        let _ = c.wait_packet(sa, Duration::from_secs(2), |p| p.opcode == Some(0x64));
    }
}

fn check_d6_class_transfers_1_2_3(
    game_port: u16,
    db_path: &Path,
    data_dir: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // (account, char_name, base_class, first_class, second_class, third_class) across all 5 races.
    let routes: &[(&str, &str, i32, i32, i32, i32)] = &[
        ("headless_ct1", "HeadlessCtHu", 0, 1, 2, 88),    // Human: Fighter -> Warrior -> Gladiator -> Duelist
        ("headless_ct2", "HeadlessCtEl", 18, 19, 20, 99), // Elf: Fighter -> Knight -> Temple Knight -> Eva's Templar
        ("headless_ct3", "HeadlessCtDe", 31, 32, 33, 106),// Dark Elf: Fighter -> Palus -> SK -> Shillien Templar
        ("headless_ct4", "HeadlessCtOr", 44, 45, 46, 113),// Orc: Fighter -> Raider -> Destroyer -> Titan
        ("headless_ct5", "HeadlessCtDw", 53, 54, 55, 117),// Dwarf: Fighter -> Scavenger -> Bounty Hunter -> Fortune Seeker
    ];

    for (idx, &(acct, cname, base_c, c1_id, c2_id, c3_id)) in routes.iter().enumerate() {
        let (mut cli, ui0) = login_or_create_char(game_port, acct, cname, base_c, timeout)
            .map_err(|e| fail_ev(format!("login {cname} failed"), e))?;
        let res = (|| -> Result<(), (String, Option<String>)> {
            let aid = ui0.actor_id;
            let ch_id = read_char_ro(db_path, cname).map_err(fail_msg)?.id;

            // Human verifies Grand Master 7109 refuses direct questless transfer when autoClassMaster=false.
            if idx == 0 {
                admin_set_level(&mut cli, 20, timeout).map_err(fail_msg)?;
                let (_, gm_html) = talk_to_npc_at(
                    &mut cli,
                    GRAND_MASTER_HANNAVALT_ID,
                    GRAND_MASTER_HANNAVALT_SPOT,
                    timeout,
                )
                .map_err(fail_msg)?;
                if !gm_html.to_ascii_lowercase().contains("change-class") {
                    return Err(fail_msg("Grand Master 7109 missing change-class link"));
                }
                let gm_ref = wait_npc_html_after_bypass(&mut cli, "change-class 1 Warrior", timeout)
                    .map_err(fail_msg)?;
                let (cls_after_gm, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
                if cls_after_gm != base_c || !gm_ref.to_ascii_lowercase().contains("quest") {
                    return Err(fail_ev(
                        "Grand Master 7109 allowed questless transfer with autoClassMaster=false",
                        format!("class={cls_after_gm} html={gm_ref}"),
                    ));
                }
            }

            // Talk to Temple Priest Sylvain (7070) for all 1st/2nd/3rd checks.
            let (_, tp_html) = talk_to_npc_at(
                &mut cli,
                TEMPLE_PRIEST_SYLVAIN_ID,
                TEMPLE_PRIEST_SYLVAIN_SPOT,
                timeout,
            )
            .map_err(fail_msg)?;
            if idx == 0 {
                if !tp_html.to_ascii_lowercase().contains("change-class") {
                    return Err(fail_msg("Temple Priest 7070 missing change-class link"));
                }
                let menu_html = wait_npc_html_after_bypass(&mut cli, "change-class menu", timeout)
                    .map_err(fail_msg)?;
                if !menu_html.contains("quest 1001 offer") {
                    return Err(fail_ev(
                        "Temple Priest menu missing Third Profession Field Trial link",
                        menu_html,
                    ));
                }
            }

            // 1st transfer: refuse Lv19, wrong-race/skip branch (Human), promote at Lv20.
            admin_set_level(&mut cli, 19, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, &format!("change-class {c1_id}"), timeout)
                .map_err(fail_msg)?;
            let (cls19, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            if cls19 != base_c {
                return Err(fail_ev("1st transfer succeeded below Lv20", format!("{cname} -> {cls19}")));
            }
            admin_set_level(&mut cli, 20, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            if idx == 0 {
                let _ = wait_npc_html_after_bypass(&mut cli, "change-class 19 ElvenKnight", timeout)
                    .map_err(fail_msg)?;
                let _ = wait_npc_html_after_bypass(&mut cli, &format!("change-class {c2_id}"), timeout)
                    .map_err(fail_msg)?;
                let (cls_bad, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
                if cls_bad != base_c {
                    return Err(fail_ev(
                        "invalid cross-race or skipped-tier transfer succeeded",
                        format!("class={cls_bad}"),
                    ));
                }
            }
            let skills_before = read_char_skills_ro(db_path, ch_id).map_err(fail_msg)?.len();
            let seq_p1 = cli.next_seq();
            let _ = wait_npc_html_after_bypass(&mut cli, &format!("change-class {c1_id}"), timeout)
                .map_err(fail_msg)?;
            let saw_social = cli
                .packets_from(seq_p1)
                .filter(|p| p.opcode == Some(0x2d))
                .filter_map(|p| decode_social_action(&p.body).ok())
                .any(|sa| sa.object_id == aid && sa.action_id == 15);
            let ui1 = request_user_info(&mut cli, aid, timeout).map_err(fail_msg)?;
            let (db_c1, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            if ui1.class_id != c1_id || db_c1 != c1_id {
                return Err(fail_ev(
                    "1st transfer class_id mismatch",
                    format!("{cname} expected={c1_id} wire={} db={db_c1}", ui1.class_id),
                ));
            }
            if !saw_social {
                return Err(fail_msg(format!("{cname} 1st transfer missing SocialAction(15)")));
            }
            let skills_after = read_char_skills_ro(db_path, ch_id).map_err(fail_msg)?.len();
            if idx == 0 && skills_after != skills_before {
                return Err(fail_ev(
                    "Temple Priest auto-granted skills while autoLearnSkills=false",
                    format!("{skills_before} -> {skills_after}"),
                ));
            }

            // 2nd transfer: refuse Lv39, promote at Lv40.
            admin_set_level(&mut cli, 39, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, &format!("change-class {c2_id}"), timeout)
                .map_err(fail_msg)?;
            let (cls39, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            if cls39 != c1_id {
                return Err(fail_ev("2nd transfer succeeded below Lv40", format!("{cname} -> {cls39}")));
            }
            admin_set_level(&mut cli, 40, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, &format!("change-class {c2_id}"), timeout)
                .map_err(fail_msg)?;
            let ui2 = request_user_info(&mut cli, aid, timeout).map_err(fail_msg)?;
            let (db_c2, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            if ui2.class_id != c2_id || db_c2 != c2_id {
                return Err(fail_ev(
                    "2nd transfer class_id mismatch",
                    format!("{cname} expected={c2_id} wire={} db={db_c2}", ui2.class_id),
                ));
            }

            // 3rd transfer: refuse Lv75, promote at Lv76.
            admin_set_level(&mut cli, 75, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, &format!("change-class {c3_id}"), timeout)
                .map_err(fail_msg)?;
            let (cls75, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            if cls75 != c2_id {
                return Err(fail_ev("3rd transfer succeeded below Lv76", format!("{cname} -> {cls75}")));
            }
            admin_set_level(&mut cli, 76, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, &format!("change-class {c3_id}"), timeout)
                .map_err(fail_msg)?;
            let ui3 = request_user_info(&mut cli, aid, timeout).map_err(fail_msg)?;
            let (db_c3, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            if ui3.class_id != c3_id || db_c3 != c3_id {
                return Err(fail_ev(
                    "3rd transfer class_id mismatch",
                    format!("{cname} expected={c3_id} wire={} db={db_c3}", ui3.class_id),
                ));
            }
            Ok(())
        })();
        cli.logout_graceful(Duration::from_secs(2));
        res?;

        // Relog persistence check on Human and Dwarf (all 5 races already verified in DB).
        if idx == 0 || idx == 4 {
            let (mut relog, ui_r) = login_or_create_char(game_port, acct, cname, base_c, timeout)
                .map_err(|e| fail_ev(format!("relog {cname} failed"), e))?;
            relog.logout_graceful(Duration::from_secs(2));
            let (db_r, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            if ui_r.class_id != c3_id || db_r != c3_id {
                return Err(fail_ev(
                    "class_id did not persist across relog",
                    format!("{cname} expected={c3_id} wire={} db={db_r}", ui_r.class_id),
                ));
            }
        }
    }
    // =========================================================================
    // Part 2: Real Mystic branch via Temple Priest 7070 (Human Mystic -> Wizard -> Sorcerer -> Archmage)
    // =========================================================================
    {
        let (mut cli, ui0) = login_or_create_char(game_port, "headless_ctmw", "HeadlessCtMw", 10, timeout)
            .map_err(|e| fail_ev("login HeadlessCtMw failed", e))?;
        let aid = ui0.actor_id;
        let mres = (|| -> Result<(), (String, Option<String>)> {
            admin_set_level(&mut cli, 20, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, "change-class 11", timeout).map_err(fail_msg)?;
            admin_set_level(&mut cli, 40, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, "change-class 12", timeout).map_err(fail_msg)?;
            admin_set_level(&mut cli, 76, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, "change-class 94", timeout).map_err(fail_msg)?;
            let ui3 = request_user_info(&mut cli, aid, timeout).map_err(fail_msg)?;
            let (db_c, _, _) = read_char_class_level_ro(db_path, "HeadlessCtMw").map_err(fail_msg)?;
            if ui3.class_id != 94 || db_c != 94 {
                return Err(fail_ev("Mystic Wizard->Sorcerer->Archmage transfer mismatch", format!("wire={} db={db_c}", ui3.class_id)));
            }
            Ok(())
        })();
        cli.logout_graceful(Duration::from_secs(2));
        mres?;
    }

    // Load exact live NPC/mob coordinates from data/Npcs/Spawns/*.json (zero magic tables).
    let needed_ids: &[i32] = &[
        7109, 7293, 7424, 7428, // Q409 + GM
        7116, 7311, 7653, 7654, 7655, 190, 191, 200, 201, 144, 577, 578, 579, 580, 581, 582, 270, // Q212
        7473, 7658, 7327, 7674, 7661, 7665, // Q226
        7191, 7154, 7358, 7464, 7657, 7565, 7515, 7531, 7621, 7031, // Q217 NPCs
        36, 44, 13, 19, 550, 82, 84, 86, 157, 230, 553, 213, // Q217 mobs
        1109, 1112, 1301, 1302, // Q1001 assignment 0 (Phoenix Knight 90)
    ];
    let spawns = load_npc_spawn_spots_from_data(data_dir, needed_ids).map_err(fail_msg)?;
    let gm_spot = npc_first_spot(&spawns, 7109).map_err(fail_msg)?;

    // =========================================================================
    // Part 3: Real 1st-profession quest Q409 (Elven Mystic 25 -> Elven Oracle 29)
    //         earning Leaf of Oracle (1235) -> Grand Master mark-gated transfer
    // =========================================================================
    {
        let acct = "headless_cteo";
        let cname = "HeadlessCtEo";
        let (mut cli, ui0) = login_or_create_char(game_port, acct, cname, 25, timeout)
            .map_err(|e| fail_ev("login HeadlessCtEo failed", e))?;
        let aid = ui0.actor_id;
        let res_eo = (|| -> Result<(), (String, Option<String>)> {
            let s_manuel = npc_first_spot(&spawns, 7293).map_err(fail_msg)?;
            let s_allana = npc_first_spot(&spawns, 7424).map_err(fail_msg)?;
            let s_perrin = npc_first_spot(&spawns, 7428).map_err(fail_msg)?;

            admin_set_level(&mut cli, 19, timeout).map_err(fail_msg)?;
            admin_full_buff(&mut cli, timeout).map_err(fail_msg)?;
            admin_give_adena(&mut cli, cname, 1_000_000, timeout).map_err(fail_msg)?;
            let _ = admin_shop_buy(&mut cli, "weapon-none", 68, 1, timeout).map_err(fail_msg)?;
            let _ = admin_shop_buy(&mut cli, "armor-none", 23, 1, timeout).map_err(fail_msg)?;
            let _ = admin_shop_buy(&mut cli, "armor-none", 2386, 1, timeout).map_err(fail_msg)?;
            for iid in [68, 23, 2386] {
                equip_item_by_self_id(&mut cli, iid, timeout).map_err(fail_msg)?;
            }
            let _ = admin_shop_buy(&mut cli, "supply-soulshots", 1835, 300, timeout).map_err(fail_msg)?;
            let _ = cli.auto_soulshot(1835, true);

            // Negative control: Lv20 GM transfer without Leaf of Oracle (1235) refused.
            admin_set_level(&mut cli, 20, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, 7109, gm_spot, timeout).map_err(fail_msg)?;
            let ref_no_proof = wait_npc_html_after_bypass(&mut cli, "change-class 29", timeout).map_err(fail_msg)?;
            let (cls_np, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            if cls_np != 25 || !ref_no_proof.to_ascii_lowercase().contains("leaf of oracle") {
                return Err(fail_ev("GM allowed 1st-class without Leaf of Oracle or omitted item name", format!("cls={cls_np} html={ref_no_proof}")));
            }
            admin_set_level(&mut cli, 19, timeout).map_err(fail_msg)?;

            // Execute full real Q409 (Path to Elven Oracle) over TCP at Lv19.
            let (_, sp0) = {
                let r = read_char_ro(db_path, cname).map_err(fail_msg)?;
                (r.id, r.sp)
            };
            let _ = quest_event_at(&mut cli, 7293, s_manuel, 409, "start", timeout).map_err(fail_msg)?;
            let seq_liz = cli.next_seq();
            let _ = quest_event_at(&mut cli, 7424, s_allana, 409, "lizardmen", timeout).map_err(fail_msg)?;
            let mut ex = HashSet::new();
            let _ = wait_and_kill_spawned_quest_mob(&mut cli, aid, 5032, s_allana, seq_liz, &mut ex, 45, timeout).map_err(fail_msg)?;
            let _ = open_quest_dialog_at(&mut cli, 7424, s_allana, 409, timeout).map_err(fail_msg)?;
            admin_full_buff(&mut cli, timeout).map_err(fail_msg)?;
            let seq_tam = cli.next_seq();
            let _ = quest_event_at(&mut cli, 7428, s_perrin, 409, "tamato", timeout).map_err(fail_msg)?;
            let _ = wait_and_kill_spawned_quest_mob(&mut cli, aid, 5035, s_perrin, seq_tam, &mut ex, 45, timeout).map_err(fail_msg)?;
            let _ = open_quest_dialog_at(&mut cli, 7428, s_perrin, 409, timeout).map_err(fail_msg)?;
            let _ = open_quest_dialog_at(&mut cli, 7424, s_allana, 409, timeout).map_err(fail_msg)?;
            let _ = open_quest_dialog_at(&mut cli, 7293, s_manuel, 409, timeout).map_err(fail_msg)?;
            cli.pump(Duration::from_millis(200));

            let leaf_cnt = crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 1235).map_err(fail_msg)?;
            let (q409_state, _) = quest_cond_ro(db_path, cname, 409).map_err(fail_msg)?;
            let (cls_post_q409, _, sp1) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            if leaf_cnt != 1 || q409_state != "completed" || cls_post_q409 != 25 || sp1 <= sp0 {
                return Err(fail_ev(
                    "Q409 completion must grant Leaf of Oracle (1235) + SP without auto-promoting",
                    format!("leaf={leaf_cnt} state={q409_state} cls={cls_post_q409} sp={sp0}->{sp1}"),
                ));
            }

            // Negative control: Lv19 WITH 1235 -> GM refuses and keeps 1235.
            let _ = talk_to_npc_at(&mut cli, 7109, gm_spot, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, "change-class 29", timeout).map_err(fail_msg)?;
            let (cls_l19, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            let leaf_l19 = crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 1235).map_err(fail_msg)?;
            if cls_l19 != 25 || leaf_l19 != 1 {
                return Err(fail_ev("GM promoted Lv19 or consumed 1235", format!("cls={cls_l19} leaf={leaf_l19}")));
            }

            // Negative control: Lv20 wrong Mystic branch (26 Elven Wizard needs 1230) -> refused, keeps 1235.
            admin_set_level(&mut cli, 20, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, 7109, gm_spot, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, "change-class 26", timeout).map_err(fail_msg)?;
            let (cls_wb, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            let leaf_wb = crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 1235).map_err(fail_msg)?;
            if cls_wb != 25 || leaf_wb != 1 {
                return Err(fail_ev("GM allowed wrong Mystic branch 26 or consumed 1235", format!("cls={cls_wb} leaf={leaf_wb}")));
            }

            // Positive control: Lv20 GM mark-gated transfer 25 -> 29 consumes 1235 and emits SocialAction(15).
            let seq_gm1 = cli.next_seq();
            let _ = wait_npc_html_after_bypass(&mut cli, "change-class 29", timeout).map_err(fail_msg)?;
            let saw_sa1 = cli
                .packets_from(seq_gm1)
                .filter(|p| p.opcode == Some(0x2d))
                .filter_map(|p| decode_social_action(&p.body).ok())
                .any(|sa| sa.object_id == aid && sa.action_id == 15);
            let ui_eo = request_user_info(&mut cli, aid, timeout).map_err(fail_msg)?;
            let (cls_eo, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            let leaf_after = crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 1235).map_err(fail_msg)?;
            if ui_eo.class_id != 29 || cls_eo != 29 || leaf_after != 0 || !saw_sa1 {
                return Err(fail_ev(
                    "GM 1st-class transfer 25->29 failed",
                    format!("wire={} db={cls_eo} leaf_after={leaf_after} sa={saw_sa1}", ui_eo.class_id),
                ));
            }
            Ok(())
        })();
        cli.logout_graceful(Duration::from_secs(2));
        res_eo?;

        // Relog persistence check for Elven Oracle (29).
        let (mut cli_r, ui_r) = login_or_create_char(game_port, acct, cname, 25, timeout)
            .map_err(|e| fail_ev("relog HeadlessCtEo failed", e))?;
        let leaf_r = crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 1235).map_err(fail_msg)?;
        cli_r.logout_graceful(Duration::from_secs(2));
        if ui_r.class_id != 29 || leaf_r != 0 {
            return Err(fail_ev("HeadlessCtEo relog mismatch", format!("class={} leaf={leaf_r}", ui_r.class_id)));
        }
    }

    // =========================================================================
    // Part 4: Real 2nd-profession 3-mark flow (Q212 + Q226 + Q217) -> GM mark-gated
    //         Human Knight (4) -> Paladin (5), then real 3rd-profession quest Q1001
    //         -> Phoenix Knight (90) + relog persistence. Zero SQL writes!
    // =========================================================================
    {
        let acct = "headless_ctpk";
        let cname = "HeadlessCtPk";
        let (mut cli, ui0) = login_or_create_char(game_port, acct, cname, 0, timeout)
            .map_err(|e| fail_ev("login HeadlessCtPk failed", e))?;
        let aid = ui0.actor_id;
        let res_pk = (|| -> Result<(), (String, Option<String>)> {
            admin_set_level(&mut cli, 20, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, "change-class 4", timeout).map_err(fail_msg)?;
            admin_set_level(&mut cli, 40, timeout).map_err(fail_msg)?;
            admin_give_adena(&mut cli, cname, 50_000_000, timeout).map_err(fail_msg)?;
            let _ = admin_shop_buy(&mut cli, "weapon-d", 2499, 1, timeout).map_err(fail_msg)?;
            for iid in [352i32, 2378, 2411, 2425, 2449, 2493] {
                let _ = admin_shop_buy(&mut cli, "armor-d", iid, 1, timeout).map_err(fail_msg)?;
            }
            let _ = admin_shop_buy(&mut cli, "supply-soulshots", 1463, 6000, timeout).map_err(fail_msg)?;
            let _ = admin_shop_buy(&mut cli, "supply-soulshots", 1835, 300, timeout).map_err(fail_msg)?;
            let _ = admin_shop_buy(&mut cli, "supply-potions", 1539, 50, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            learn_expertise_up_to(&mut cli, 1, timeout);
            for iid in [2499, 352, 2378, 2411, 2425, 2449, 2493] {
                equip_item_by_self_id(&mut cli, iid, timeout).map_err(fail_msg)?;
            }
            let _ = cli.auto_soulshot(1463, true);
            admin_full_buff(&mut cli, timeout).map_err(fail_msg)?;

            // Negative control: 0 marks at Lv40 GM 7109 -> refused.
            let _ = talk_to_npc_at(&mut cli, 7109, gm_spot, timeout).map_err(fail_msg)?;
            let ref0 = wait_npc_html_after_bypass(&mut cli, "change-class 5", timeout).map_err(fail_msg)?;
            let (c0, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            if c0 != 4 || !ref0.to_ascii_lowercase().contains("mark of duty") {
                return Err(fail_ev("GM allowed Paladin with 0 marks or omitted Mark of Duty", format!("cls={c0} html={ref0}")));
            }

            let mut ex = HashSet::new();

            // --- Q212: Trial of Duty -> Mark of Duty (2633) ---
            let s7653 = npc_first_spot(&spawns, 7653).map_err(fail_msg)?;
            let s7654 = npc_first_spot(&spawns, 7654).map_err(fail_msg)?;
            let s7655 = npc_first_spot(&spawns, 7655).map_err(fail_msg)?;
            let s7116 = npc_first_spot(&spawns, 7116).map_err(fail_msg)?;
            let s7311 = npc_first_spot(&spawns, 7311).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7109, gm_spot, 212, "start", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7653, s7653, 212, "handin", timeout).map_err(fail_msg)?;
            // Hunt Skeleton Marauder/Raider (190/191) until Spirit of Sir Herod (5119) spawns, then equip 3027 to kill him.
            let skel_spots = collect_spots_for(&spawns, &[190, 191], 20);
            let _ = hunt_mobs_until(&mut cli, aid, &[190, 191], &skel_spots, &mut ex, 240, "Q212-herod-spawn", timeout, |c, ex_ro| {
                Ok(find_live_mob_any(c, &[5119], ex_ro, 4000.0).is_some())
            }).map_err(fail_msg)?;
            let herod_loc = find_live_mob_any(&cli, &[5119], &ex, 4000.0)
                .map(|(_, _, x, y, z)| (x, y, z))
                .unwrap_or_else(|| cli.actor_loc());
            equip_item_by_self_id(&mut cli, 3027, timeout).map_err(fail_msg)?;
            let _ = cli.auto_soulshot(1835, true);
            admin_full_buff(&mut cli, timeout).map_err(fail_msg)?;
            let _ = wait_and_kill_spawned_quest_mob(&mut cli, aid, 5119, herod_loc, 0, &mut ex, 120, timeout).map_err(fail_msg)?;
            equip_item_by_self_id(&mut cli, 2499, timeout).map_err(fail_msg)?;
            equip_item_by_self_id(&mut cli, 2493, timeout).map_err(fail_msg)?;
            let _ = cli.auto_soulshot(1463, true);
            let _ = quest_event_at(&mut cli, 7653, s7653, 212, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7654, s7654, 212, "handin", timeout).map_err(fail_msg)?;
            let sg_spots = collect_spots_for(&spawns, &[200, 201], 10);
            let _ = hunt_mobs_until(&mut cli, aid, &[200, 201], &sg_spots, &mut ex, 120, "Q212-report", timeout, |_, _| {
                Ok(crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 2639)? >= 1)
            }).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7654, s7654, 212, "handin", timeout).map_err(fail_msg)?;
            let hm_spots = collect_spots_for(&spawns, &[144], 10);
            let _ = hunt_mobs_until(&mut cli, aid, &[144], &hm_spots, &mut ex, 60, "Q212-talianus-spawn", timeout, |c, ex_ro| {
                Ok(find_live_mob_any(c, &[7656], ex_ro, 3500.0).is_some())
            }).map_err(fail_msg)?;
            let tal_loc = find_live_mob_any(&cli, &[7656], &ex, 3500.0)
                .map(|(_, _, x, y, z)| (x, y, z))
                .ok_or_else(|| fail_msg("Q212 Spirit of Sir Talianus (7656) disappeared"))?;
            let _ = quest_event_at(&mut cli, 7656, tal_loc, 212, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7654, s7654, 212, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7655, s7655, 212, "handin", timeout).map_err(fail_msg)?;
            let leto_spots = collect_spots_for(&spawns, &[577, 578, 579, 580, 581, 582], 12);
            let _ = hunt_mobs_until(&mut cli, aid, &[577, 578, 579, 580, 581, 582], &leto_spots, &mut ex, 60, "Q212-militas", timeout, |_, _| {
                Ok(crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 2641)? >= 20)
            }).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7655, s7655, 212, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7116, s7116, 212, "handin", timeout).map_err(fail_msg)?;
            let breka_spots = collect_spots_for(&spawns, &[270], 15);
            let _ = hunt_mobs_until(&mut cli, aid, &[270], &breka_spots, &mut ex, 80, "Q212-bones", timeout, |_, _| {
                Ok(quest_cond_ro(db_path, cname, 212)?.1 >= 15)
            }).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7116, s7116, 212, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7311, s7311, 212, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7116, s7116, 212, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7109, gm_spot, 212, "handin", timeout).map_err(fail_msg)?;
            if crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 2633).map_err(fail_msg)? != 1 {
                return Err(fail_msg("Q212 did not award Mark of Duty (2633)"));
            }

            // Negative control: 1 mark (2633) at GM 7109 -> refused, 2633 retained.
            let _ = talk_to_npc_at(&mut cli, 7109, gm_spot, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, "change-class 5", timeout).map_err(fail_msg)?;
            let (c1m, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            if c1m != 4 || crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 2633).map_err(fail_msg)? != 1 {
                return Err(fail_msg("GM promoted with 1/3 marks or consumed Mark of Duty"));
            }

            // --- Q226: Test of the Healer -> Mark of Healer (2820) ---
            let s7473 = npc_first_spot(&spawns, 7473).map_err(fail_msg)?;
            let s7428 = npc_first_spot(&spawns, 7428).map_err(fail_msg)?;
            let s7424 = npc_first_spot(&spawns, 7424).map_err(fail_msg)?;
            let s7658 = npc_first_spot(&spawns, 7658).map_err(fail_msg)?;
            let s7327 = npc_first_spot(&spawns, 7327).map_err(fail_msg)?;
            let s7674 = npc_first_spot(&spawns, 7674).map_err(fail_msg)?;
            let s7661 = npc_first_spot(&spawns, 7661).map_err(fail_msg)?;
            let s7665 = npc_first_spot(&spawns, 7665).map_err(fail_msg)?;
            admin_full_buff(&mut cli, timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7473, s7473, 226, "start", timeout).map_err(fail_msg)?;
            let sq = cli.next_seq();
            let _ = quest_event_at(&mut cli, 7428, s7428, 226, "challenge", timeout).map_err(fail_msg)?;
            let _ = wait_and_kill_spawned_quest_mob(&mut cli, aid, 5134, s7428, sq, &mut ex, 45, timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7428, s7428, 226, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7424, s7424, 226, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7658, s7658, 226, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7658, s7658, 226, "skip", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7327, s7327, 226, "handin", timeout).map_err(fail_msg)?;
            let sq = cli.next_seq();
            let _ = quest_event_at(&mut cli, 7674, s7674, 226, "challenge", timeout).map_err(fail_msg)?;
            let _ = wait_and_kill_spawned_quest_mob(&mut cli, aid, 5123, (-97441, 106585, -3405), sq, &mut ex, 45, timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7674, s7674, 226, "handin", timeout).map_err(fail_msg)?;
            for mob_id in [5124, 5125, 5127] {
                let sq = cli.next_seq();
                let _ = quest_event_at(&mut cli, 7661, s7661, 226, "challenge", timeout).map_err(fail_msg)?;
                let _ = wait_and_kill_spawned_quest_mob(&mut cli, aid, mob_id, s7661, sq, &mut ex, 45, timeout).map_err(fail_msg)?;
            }
            let _ = quest_event_at(&mut cli, 7661, s7661, 226, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7665, s7665, 226, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7327, s7327, 226, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7473, s7473, 226, "finish", timeout).map_err(fail_msg)?;
            if crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 2820).map_err(fail_msg)? != 1 {
                return Err(fail_msg("Q226 did not award Mark of Healer (2820)"));
            }

            // Negative control: 2 marks (2633 + 2820, missing 2734) at GM 7109 -> refused, both retained!
            let _ = talk_to_npc_at(&mut cli, 7109, gm_spot, timeout).map_err(fail_msg)?;
            let ref2m = wait_npc_html_after_bypass(&mut cli, "change-class 5", timeout).map_err(fail_msg)?;
            let (c2m, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            let m2633 = crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 2633).map_err(fail_msg)?;
            let m2820 = crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 2820).map_err(fail_msg)?;
            if c2m != 4 || m2633 != 1 || m2820 != 1 || !ref2m.to_ascii_lowercase().contains("mark of trust") {
                return Err(fail_ev("GM promoted with 2/3 marks or consumed held marks", format!("cls={c2m} 2633={m2633} 2820={m2820} html={ref2m}")));
            }

            // --- Q217: Testimony of Trust -> Mark of Trust (2734) ---
            let s7191 = npc_first_spot(&spawns, 7191).map_err(fail_msg)?;
            let s7154 = npc_first_spot(&spawns, 7154).map_err(fail_msg)?;
            let s7358 = npc_first_spot(&spawns, 7358).map_err(fail_msg)?;
            let s7464 = npc_first_spot(&spawns, 7464).map_err(fail_msg)?;
            let s7657 = npc_first_spot(&spawns, 7657).map_err(fail_msg)?;
            let s7565 = npc_first_spot(&spawns, 7565).map_err(fail_msg)?;
            let s7515 = npc_first_spot(&spawns, 7515).map_err(fail_msg)?;
            let s7531 = npc_first_spot(&spawns, 7531).map_err(fail_msg)?;
            let s7621 = npc_first_spot(&spawns, 7621).map_err(fail_msg)?;
            let s7031 = npc_first_spot(&spawns, 7031).map_err(fail_msg)?;
            admin_full_buff(&mut cli, timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7191, s7191, 217, "start", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7154, s7154, 217, "handin", timeout).map_err(fail_msg)?;
            let lir_spots = collect_spots_for(&spawns, &[36, 44], 8);
            let sq_a = cli.next_seq();
            let _ = hunt_mobs_until(&mut cli, aid, &[36, 44], &lir_spots, &mut ex, 20, "Q217-actea-spawn", timeout, |c, _| {
                let id_var = read_quest_state_ro(db_path, cname, 217)?.map(|(_, v)| v).unwrap_or_default();
                let attempts = serde_json::from_str::<Value>(&id_var).ok().and_then(|v| v.get("id").and_then(|x| x.as_str().and_then(|s| s.parse::<i32>().ok()))).unwrap_or(0);
                // Once attempts >= 4, spirit spawn is guaranteed at [9410, 50301, -3713].
                if attempts >= 4 || c.packets_from(sq_a).any(|p| p.opcode == Some(0x16) && decode_npc_info_header(&p.body).is_ok_and(|h| h.template_id == 5120)) {
                    return Ok(true);
                }
                Ok(false)
            }).map_err(fail_msg)?;
            let _ = wait_and_kill_spawned_quest_mob(&mut cli, aid, 5120, (9410, 50301, -3713), sq_a, &mut ex, 45, timeout).map_err(fail_msg)?;
            let dry_spots = collect_spots_for(&spawns, &[13, 19], 8);
            let sq_l = cli.next_seq();
            let _ = hunt_mobs_until(&mut cli, aid, &[13, 19], &dry_spots, &mut ex, 20, "Q217-luell-spawn", timeout, |c, _| {
                if c.packets_from(sq_l).any(|p| p.opcode == Some(0x16) && decode_npc_info_header(&p.body).is_ok_and(|h| h.template_id == 5121)) {
                    return Ok(true);
                }
                if quest_cond_ro(db_path, cname, 217)?.1 >= 3 {
                    return Ok(true);
                }
                let id_var = read_quest_state_ro(db_path, cname, 217)?.map(|(_, v)| v).unwrap_or_default();
                let attempts = serde_json::from_str::<Value>(&id_var).ok().and_then(|v| v.get("id").and_then(|x| x.as_str().and_then(|s| s.parse::<i32>().ok()))).unwrap_or(0);
                // Note attempts is cumulative across both spirits; after spirit 1 it's >= 1 and quickly hits 100%.
                Ok(attempts >= 8)
            }).map_err(fail_msg)?;
            let _ = wait_and_kill_spawned_quest_mob(&mut cli, aid, 5121, (16895, 47210, -3673), sq_l, &mut ex, 45, timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7154, s7154, 217, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7358, s7358, 217, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7464, s7464, 217, "handin", timeout).map_err(fail_msg)?;
            for (mobs, res_item, label) in [
                (&[550][..], 2752, "Q217-basilisk"),
                (&[82, 84, 86][..], 2753, "Q217-ants"),
                (&[157, 230][..], 2754, "Q217-stakato"),
            ] {
                let mspots = collect_spots_for(&spawns, mobs, 20);
                let _ = hunt_mobs_until(&mut cli, aid, mobs, &mspots, &mut ex, 40, label, timeout, |_, _| {
                    Ok(crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, res_item)? >= 1)
                }).map_err(fail_msg)?;
            }
            let _ = quest_event_at(&mut cli, 7464, s7464, 217, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7358, s7358, 217, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7191, s7191, 217, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7657, s7657, 217, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7565, s7565, 217, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7515, s7515, 217, "handin", timeout).map_err(fail_msg)?;
            let w_spots = collect_spots_for(&spawns, &[553], 10);
            let _ = hunt_mobs_until(&mut cli, aid, &[553], &w_spots, &mut ex, 80, "Q217-windsus", timeout, |_, _| {
                Ok(crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 2756)? >= 10)
            }).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7515, s7515, 217, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7565, s7565, 217, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7531, s7531, 217, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7621, s7621, 217, "handin", timeout).map_err(fail_msg)?;
            admin_full_buff(&mut cli, timeout).map_err(fail_msg)?;
            let _ = admin_shop_buy(&mut cli, "supply-potions", 5592, 25, timeout).map_err(fail_msg)?;
            let _ = use_item_by_self_id(&mut cli, 1539, timeout);
            let _ = use_item_by_self_id(&mut cli, 5592, timeout);
            let p_spots = collect_spots_for(&spawns, &[213], 15);
            let _ = cli.auto_soulshot(1463, true);
            let _ = hunt_mobs_until_inner(&mut cli, aid, &[213], &p_spots, &mut ex, 40, "Q217-porta", timeout, &[(1539, 9_500), (5592, 5_000)], true, Some(gm_spot), |_, _| {
                Ok(crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 2761)? >= 10)
            }).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7621, s7621, 217, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7531, s7531, 217, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7191, s7191, 217, "handin", timeout).map_err(fail_msg)?;
            let _ = quest_event_at(&mut cli, 7031, s7031, 217, "handin", timeout).map_err(fail_msg)?;
            if crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, 2734).map_err(fail_msg)? != 1 {
                return Err(fail_msg("Q217 did not award Mark of Trust (2734)"));
            }

            // Negative control: Lv39 WITH all 3 marks -> GM 7109 refuses and retains all 3 marks.
            admin_set_level(&mut cli, 39, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, 7109, gm_spot, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, "change-class 5", timeout).map_err(fail_msg)?;
            let (cls_l39, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            let held_l39: i64 = [2633, 2734, 2820]
                .iter()
                .try_fold(0i64, |acc, &mid| Ok::<i64, String>(acc + crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, mid)?))
                .map_err(fail_msg)?;
            if cls_l39 != 4 || held_l39 != 3 {
                return Err(fail_ev(
                    "GM promoted Lv39 2nd-class or consumed marks",
                    format!("cls={cls_l39} held_marks={held_l39}"),
                ));
            }
            // Positive control: Lv40 WITH all 3 marks -> GM 7109 promotes 4->5 and consumes all 3 marks.
            admin_set_level(&mut cli, 40, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, 7109, gm_spot, timeout).map_err(fail_msg)?;
            let seq_gm2 = cli.next_seq();
            let _ = wait_npc_html_after_bypass(&mut cli, "change-class 5", timeout).map_err(fail_msg)?;
            let saw_sa2 = cli
                .packets_from(seq_gm2)
                .filter(|p| p.opcode == Some(0x2d))
                .filter_map(|p| decode_social_action(&p.body).ok())
                .any(|sa| sa.object_id == aid && sa.action_id == 15);
            let ui_pal = request_user_info(&mut cli, aid, timeout).map_err(fail_msg)?;
            let (db_pal, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            let rem_marks: i64 = [2633, 2734, 2820]
                .iter()
                .try_fold(0i64, |acc, &mid| Ok::<i64, String>(acc + crate::oracles::c4_skills_buffs_ext::read_char_item_count_ro(db_path, cname, mid)?))
                .map_err(fail_msg)?;
            if ui_pal.class_id != 5 || db_pal != 5 || rem_marks != 0 || !saw_sa2 {
                return Err(fail_ev(
                    "GM 2nd-class transfer 4->5 failed",
                    format!("wire={} db={db_pal} rem_marks={rem_marks} sa={saw_sa2}", ui_pal.class_id),
                ));
            }

            // --- Q1001: Third Profession Field Trial -> Phoenix Knight (90) ---
            admin_set_level(&mut cli, 75, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, 7109, gm_spot, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, "change-class 90", timeout).map_err(fail_msg)?;
            let (cls_gm3, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            if cls_gm3 != 5 {
                return Err(fail_msg("GM allowed 3rd-class transfer without autoClassMaster"));
            }
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            let offer75 = wait_npc_html_after_bypass(&mut cli, "quest 1001 offer", timeout).map_err(fail_msg)?;
            if !offer75.contains("76") {
                return Err(fail_ev("Q1001 offer at Lv75 did not require Lv76", offer75));
            }

            admin_set_level(&mut cli, 76, timeout).map_err(fail_msg)?;
            let _ = admin_shop_buy(&mut cli, "weapon-s", 6364, 1, timeout).map_err(fail_msg)?;
            for iid in [6373i32, 6374, 6375, 6376, 6377, 6378] {
                let _ = admin_shop_buy(&mut cli, "armor-s", iid, 1, timeout).map_err(fail_msg)?;
            }
            let _ = admin_shop_buy(&mut cli, "supply-soulshots", 1467, 1500, timeout).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            learn_expertise_up_to(&mut cli, 5, timeout);
            for iid in [6364, 6373, 6374, 6375, 6376, 6377, 6378] {
                equip_item_by_self_id(&mut cli, iid, timeout).map_err(fail_msg)?;
            }
            let _ = cli.auto_soulshot(1467, true);
            admin_full_buff(&mut cli, timeout).map_err(fail_msg)?;

            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, "quest 1001 offer", timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, "quest 1001 start", timeout).map_err(fail_msg)?;

            let s1_spots = collect_spots_for(&spawns, &[1109, 1112], 8);
            let _ = hunt_mobs_until(&mut cli, aid, &[1109, 1112], &s1_spots, &mut ex, 20, "Q1001-stage1", timeout, |_, _| {
                let vars = read_quest_state_ro(db_path, cname, 1001)?.map(|(_, v)| v).unwrap_or_default();
                let k = serde_json::from_str::<Value>(&vars).ok().and_then(|v| v.get("kills").and_then(|x| x.as_str().and_then(|s| s.parse::<i32>().ok()))).unwrap_or(0);
                Ok(k >= 6)
            }).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, "quest 1001 offer", timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, "quest 1001 report", timeout).map_err(fail_msg)?;

            admin_full_buff(&mut cli, timeout).map_err(fail_msg)?;
            let _ = admin_shop_buy(&mut cli, "supply-potions", 1539, 30, timeout).map_err(fail_msg)?;
            let _ = admin_shop_buy(&mut cli, "supply-potions", 5592, 40, timeout).map_err(fail_msg)?;
            let _ = use_item_by_self_id(&mut cli, 1539, timeout);
            let _ = use_item_by_self_id(&mut cli, 5592, timeout);
            let s2_spots = collect_spots_for(&spawns, &[1301, 1302], 8);
            let _ = hunt_mobs_until_inner(&mut cli, aid, &[1301, 1302], &s2_spots, &mut ex, 20, "Q1001-stage2", timeout, &[(1539, 9_500), (5592, 3_500)], true, Some(gm_spot), |_, _| {
                let vars = read_quest_state_ro(db_path, cname, 1001)?.map(|(_, v)| v).unwrap_or_default();
                let k = serde_json::from_str::<Value>(&vars).ok().and_then(|v| v.get("kills").and_then(|x| x.as_str().and_then(|s| s.parse::<i32>().ok()))).unwrap_or(0);
                Ok(k >= 6)
            }).map_err(fail_msg)?;
            let _ = talk_to_npc_at(&mut cli, TEMPLE_PRIEST_SYLVAIN_ID, TEMPLE_PRIEST_SYLVAIN_SPOT, timeout).map_err(fail_msg)?;
            let _ = wait_npc_html_after_bypass(&mut cli, "quest 1001 offer", timeout).map_err(fail_msg)?;
            let seq_q1001 = cli.next_seq();
            let _ = wait_npc_html_after_bypass(&mut cli, "quest 1001 finish", timeout).map_err(fail_msg)?;
            let saw_sa3 = cli
                .packets_from(seq_q1001)
                .filter(|p| p.opcode == Some(0x2d))
                .filter_map(|p| decode_social_action(&p.body).ok())
                .any(|sa| sa.object_id == aid && sa.action_id == 15);
            let ui_pk = request_user_info(&mut cli, aid, timeout).map_err(fail_msg)?;
            let (db_pk, _, _) = read_char_class_level_ro(db_path, cname).map_err(fail_msg)?;
            let (q1001_st, _) = quest_cond_ro(db_path, cname, 1001).map_err(fail_msg)?;
            if ui_pk.class_id != 90 || db_pk != 90 || q1001_st != "completed" || !saw_sa3 {
                return Err(fail_ev(
                    "Q1001 3rd-class transfer 5->90 failed",
                    format!("wire={} db={db_pk} state={q1001_st} sa={saw_sa3}", ui_pk.class_id),
                ));
            }
            Ok(())
        })();
        cli.logout_graceful(Duration::from_secs(2));
        res_pk?;

        // Relog persistence check for Phoenix Knight (90).
        let (mut cli_r, ui_r) = login_or_create_char(game_port, acct, cname, 0, timeout)
            .map_err(|e| fail_ev("relog HeadlessCtPk failed", e))?;
        cli_r.logout_graceful(Duration::from_secs(2));
        if ui_r.class_id != 90 {
            return Err(fail_ev("HeadlessCtPk relog class mismatch", format!("expected=90 got={}", ui_r.class_id)));
        }
    }

    Ok("all 5 Fighter races + Mystic Wizard->Archmage, real Q409->GM(1235) Elven Oracle(29), real Q212+Q226+Q217->GM(2633/2734/2820) Paladin(5), real Q1001->Phoenix Knight(90), mark/level refusals, SocialAction(15), and relog persistence verified live".to_string())
}

fn check_d6_skill_trainer_learning(
    config: &OracleConfig,
    timeout: Duration,
    ctx: &mut OracleCtx,
) -> Result<String, (String, Option<String>)> {
    let ini = format!("{}\n[General]\nspRate = 65.0\n", oracle_base_ini_content());
    let env = oracle_env();
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(ini),
        temp_prefix: "l2-oracle-d6-trainer-",
        ..HarnessOptions::default()
    };
    let harness = ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(45),
        &env,
    )
    .map_err(fail_msg)?;
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();

    let acct = "headless_sk1";
    let cname = "HeadlessSkHero";
    let res = (|| -> Result<String, (String, Option<String>)> {
        let (mut cli, ui0) = login_or_create_char(game_port, acct, cname, 0, timeout)
            .map_err(fail_msg)?;
        let inner = (|| -> Result<String, (String, Option<String>)> {
            let aid = ui0.actor_id;
            let ch_id = read_char_ro(&db_path, cname).map_err(fail_msg)?.id;

            // Level Human Fighter (0) to 28 WITHOUT auto-learning starter skills (including
            // canonical C4 Expertise D 239 at Lv20), give Adena, buy Saber (123) and D-grade Soulshots (1463).
            open_admin_panel(&mut cli, timeout).map_err(fail_msg)?;
            let seq_lv28 = cli.next_seq();
            cli.bypass("admin-set-level 28 nolearn").map_err(fail_msg)?;
            let _ = cli
                .wait_packet(seq_lv28, timeout, |p| p.opcode == Some(0x04))
                .map_err(|e| fail_ev("admin-set-level 28 nolearn wait UserInfo failed", e))?;
            cli.pump(Duration::from_millis(120));
            admin_give_adena(&mut cli, cname, 5_000_000, timeout).map_err(fail_msg)?;
            let inv_w = admin_shop_buy(&mut cli, "weapon-d", 123, 1, timeout).map_err(fail_msg)?;
            let saber_oid = inv_w
                .iter()
                .find(|it| it.item_id == 123)
                .map(|it| it.object_id)
                .ok_or_else(|| fail_msg("Saber (123) missing after admin-shop buy"))?;
            let _ = admin_shop_buy(&mut cli, "supply-soulshots", 1463, 200, timeout).map_err(fail_msg)?;

            // Promote to Human Knight (4) via Temple Priest Sylvain (7070) with autoLearnSkills=false.
            let (_, tp_html) = talk_to_npc_at(
                &mut cli,
                TEMPLE_PRIEST_SYLVAIN_ID,
                TEMPLE_PRIEST_SYLVAIN_SPOT,
                timeout,
            )
            .map_err(fail_msg)?;
            if !tp_html.to_ascii_lowercase().contains("bypass -h skill-learn") {
                return Err(fail_msg("Temple Priest 7070 missing skill-learn link"));
            }
            let _ = wait_npc_html_after_bypass(&mut cli, "change-class 4", timeout).map_err(fail_msg)?;
            let skills_post_xfer = request_skills_list(&mut cli, timeout).map_err(fail_msg)?;
            if skills_post_xfer.iter().any(|&(id, _)| matches!(id, 70 | 92 | 147 | 239)) {
                return Err(fail_ev(
                    "Knight skills were auto-granted while autoLearnSkills=false",
                    format!("{skills_post_xfer:?}"),
                ));
            }

            // Equip Saber (123) BEFORE learning Expertise D (239) so learning 239 must clear the
            // grade penalty and emit EtcStatusUpdate (0xf3).
            cli.use_item(saber_oid).map_err(fail_msg)?;
            cli.pump(Duration::from_millis(200));
            let s_expd = cli.next_seq();
            cli.bypass("skill-learn").map_err(fail_msg)?;
            let _ = cli.wait_packet(s_expd, timeout, |p| p.opcode == Some(0x8a)).map_err(fail_msg)?;
            let s_learn_d = cli.next_seq();
            cli.acquire_skill(239, 1, 0).map_err(fail_msg)?;
            let _ = cli
                .wait_packet(s_learn_d, timeout, |p| {
                    p.opcode == Some(0x64)
                        && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 277)
                })
                .map_err(|e| fail_ev("learning Expertise D (239) missing SysMsg 277", e))?;
            let _ = cli
                .wait_packet(s_learn_d, timeout, |p| {
                    p.opcode == Some(0xf3)
                        && decode_etc_status_update(&p.body).is_ok_and(|u| u[4] == 0)
                })
                .map_err(|e| fail_ev("learning Expertise D (239) missing EtcStatusUpdate(0xf3)", e))?;
            cli.auto_soulshot(1463, true).map_err(fail_msg)?;
            cli.pump(Duration::from_millis(150));
            admin_full_buff(&mut cli, timeout).map_err(fail_msg)?;
            let ui_pre_kill = request_user_info(&mut cli, aid, timeout).map_err(fail_msg)?;

            // Earn authentic SP by killing an Ol Mahum Captain (211, Lv30, 110 base SP * 65 spRate = 7150 SP).
            let _ = admin_teleport_and_appear(
                &mut cli,
                OL_MAHUM_CAPTAIN_SPOT.0,
                OL_MAHUM_CAPTAIN_SPOT.1,
                OL_MAHUM_CAPTAIN_SPOT.2,
                timeout,
            )
            .map_err(fail_msg)?;
            let empty = HashSet::new();
            let mob = wait_for_mob(&mut cli, OL_MAHUM_CAPTAIN_ID, false, &empty, 2500.0, timeout)
                .map_err(|e| fail_ev("Ol Mahum Captain (211) spawn missing", e))?;
            let _ = admin_teleport_and_appear(&mut cli, mob.x + 30, mob.y, mob.z, timeout)
                .map_err(fail_msg)?;
            select_target(&mut cli, mob.object_id, mob.x, mob.y, mob.z, timeout).map_err(fail_msg)?;
            let seq_atk = cli.next_seq();
            cli.attack(mob.object_id, mob.x, mob.y, mob.z, false).map_err(fail_msg)?;
            let deadline = Instant::now() + Duration::from_secs(25);
            let mut sp_after_kill = 0i32;
            while Instant::now() < deadline {
                cli.pump(Duration::from_millis(250));
                let ui_last = cli
                    .packets_from(seq_atk)
                    .filter(|p| p.opcode == Some(0x04))
                    .filter_map(|p| decode_user_info(&p.body).ok())
                    .filter(|u| u.actor_id == aid)
                    .last();
                if let Some(ui) = ui_last {
                    sp_after_kill = sp_after_kill.max(ui.sp);
                    if ui.sp >= 6100 {
                        break;
                    }
                }
                if let Ok((_, _, db_sp)) = read_char_class_level_ro(&db_path, cname)
                    && db_sp >= 6100
                {
                    sp_after_kill = db_sp as i32;
                    break;
                }
            }
            if sp_after_kill < 6100 {
                let (_, _, db_sp) = read_char_class_level_ro(&db_path, cname).map_err(fail_msg)?;
                let die_seen = cli.packets_from(seq_atk).any(|p| p.opcode == Some(0x06));
                let hp_now = latest_hp_mp_for(&cli, aid, seq_atk);
                let sys_msgs: Vec<i32> = cli
                    .packets_from(seq_atk)
                    .filter(|p| p.opcode == Some(0x64))
                    .filter_map(|p| decode_system_message(&p.body).ok().map(|m| m.message_id))
                    .collect();
                return Err(fail_ev(
                    "failed to earn >=6100 SP from Ol Mahum Captain kill",
                    format!("sp={sp_after_kill} db_sp={db_sp} pAtk={} atkSpd={} die={die_seen} hp={hp_now:?} sys={sys_msgs:?}", ui_pre_kill.p_atk, ui_pre_kill.atk_spd),
                ));
            }
            // Refresh exact wire SP via Appeared after kill.
            let ui_sp0 = request_user_info(&mut cli, aid, timeout).map_err(fail_msg)?;
            let mut cur_sp = ui_sp0.sp;
            let mdef_before = ui_sp0.m_def;

            // Open trainer window at Temple Priest Sylvain (7070) -> AquireSkillList (0x8a).
            let _ = talk_to_npc_at(
                &mut cli,
                TEMPLE_PRIEST_SYLVAIN_ID,
                TEMPLE_PRIEST_SYLVAIN_SPOT,
                timeout,
            )
            .map_err(fail_msg)?;
            let seq_list = cli.next_seq();
            cli.bypass("skill-learn").map_err(fail_msg)?;
            let list_pkt = cli
                .wait_packet(seq_list, timeout, |p| p.opcode == Some(0x8a))
                .map_err(|e| fail_ev("skill-learn missing AquireSkillList(0x8a)", e))?;
            let list = decode_acquire_skill_list(&list_pkt.body)
                .map_err(|e| fail_msg(format!("decode 0x8a: {e}")))?;
            let entry_70 = list
                .entries
                .iter()
                .find(|e| e.id == 70 && e.next_level == 1)
                .ok_or_else(|| fail_ev("Drain Health (70) lv1 missing in 0x8a", format!("{list:?}")))?;
            let entry_92 = list
                .entries
                .iter()
                .find(|e| e.id == 92 && e.next_level == 1)
                .ok_or_else(|| fail_ev("Shield Stun (92) lv1 missing in 0x8a", format!("{list:?}")))?;
            let entry_147 = list
                .entries
                .iter()
                .find(|e| e.id == 147 && e.next_level == 1)
                .ok_or_else(|| fail_ev("Magic Resistance (147) lv1 missing in 0x8a", format!("{list:?}")))?;
            if entry_70.requirements != 1 || entry_70.sp_cost != 2300 || entry_92.sp_cost != 1500 || entry_147.sp_cost != 2300 {
                return Err(fail_ev(
                    "unexpected SP cost or spellbook flag in 0x8a",
                    format!("70={entry_70:?} 92={entry_92:?} 147={entry_147:?}"),
                ));
            }

            // 0x6b -> 0x8b info check for spellbook skill (70 -> requires item 1097 x1) and non-book skill (92).
            let seq_i70 = cli.next_seq();
            cli.acquire_skill_info(70, 1, 0).map_err(fail_msg)?;
            let i70_pkt = cli
                .wait_packet(seq_i70, timeout, |p| p.opcode == Some(0x8b))
                .map_err(|e| fail_ev("0x6b Drain Health missing 0x8b", e))?;
            let i70 = decode_acquire_skill_info(&i70_pkt.body)
                .map_err(|e| fail_msg(format!("decode 0x8b: {e}")))?;
            if i70.sp_cost != 2300 || i70.requirements != vec![(4, SPELLBOOK_DRAIN_HEALTH_ID, 1, 0)] {
                return Err(fail_ev("0x8b Drain Health mismatch", format!("{i70:?}")));
            }
            let seq_i92 = cli.next_seq();
            cli.acquire_skill_info(92, 1, 0).map_err(fail_msg)?;
            let i92_pkt = cli
                .wait_packet(seq_i92, timeout, |p| p.opcode == Some(0x8b))
                .map_err(|e| fail_ev("0x6b Shield Stun missing 0x8b", e))?;
            let i92 = decode_acquire_skill_info(&i92_pkt.body)
                .map_err(|e| fail_msg(format!("decode 0x8b: {e}")))?;
            if i92.sp_cost != 1500 || !i92.requirements.is_empty() {
                return Err(fail_ev("0x8b Shield Stun mismatch", format!("{i92:?}")));
            }

            // Negative guard 1: missing spellbook for Drain Health (70) -> SystemMessage 276, zero SP spent.
            let seq_neg_book = cli.next_seq();
            cli.acquire_skill(70, 1, 0).map_err(fail_msg)?;
            let nb_msg = cli
                .wait_packet(seq_neg_book, timeout, |p| p.opcode == Some(0x64))
                .map_err(|e| fail_ev("missing book guard did not emit SystemMessage(0x64)", e))?;
            let nb_dec = decode_system_message(&nb_msg.body).map_err(|e| fail_msg(format!("{e}")))?;
            if nb_dec.message_id != 276 {
                return Err(fail_ev("expected SystemMessage 276 for missing book", format!("{nb_dec:?}")));
            }
            let (_, _, db_sp_nb) = read_char_class_level_ro(&db_path, cname).map_err(fail_msg)?;
            if db_sp_nb != i64::from(cur_sp) {
                return Err(fail_ev("SP mutated on missing-book refusal", format!("{cur_sp} -> {db_sp_nb}")));
            }

            // Negative guard 2: out-of-class (1177 Wind Strike) and skipped level (92 lv3).
            for (bad_id, bad_lv, label) in [(1177, 1, "out_of_class"), (92, 3, "skipped_level")] {
                let s = cli.next_seq();
                cli.acquire_skill(bad_id, bad_lv, 0).map_err(fail_msg)?;
                let _ = cli
                    .wait_packet(s, timeout, |p| p.opcode == Some(0x64))
                    .map_err(|e| fail_ev(format!("{label} missing refusal 0x64"), e))?;
            }
            let skills_after_negs = read_char_skills_ro(&db_path, ch_id).map_err(fail_msg)?;
            if skills_after_negs.iter().any(|&(id, _)| matches!(id, 70 | 92 | 1177)) {
                return Err(fail_ev("negative guard leaked a skill into DB", format!("{skills_after_negs:?}")));
            }

            // Positive control 1: learn Shield Stun (92) lv1 (no book, 1500 SP) and Magic Resistance (147) lv1 (passive, 2300 SP).
            for (sk_id, cost) in [(92, 1500), (147, 2300)] {
                let s = cli.next_seq();
                cli.acquire_skill(sk_id, 1, 0).map_err(fail_msg)?;
                let sm = cli
                    .wait_packet(s, timeout, |p| {
                        p.opcode == Some(0x64)
                            && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 277)
                    })
                    .map_err(|e| fail_ev(format!("learning skill {sk_id} missing SysMsg 277"), e))?;
                let _ = sm;
                cur_sp -= cost;
            }
            let ui_mid = request_user_info(&mut cli, aid, timeout).map_err(fail_msg)?;
            if ui_mid.sp != cur_sp {
                return Err(fail_ev("SP mismatch after non-book learns", format!("expected={cur_sp} got={}", ui_mid.sp)));
            }
            if ui_mid.m_def <= mdef_before {
                return Err(fail_ev(
                    "learning passive Magic Resistance (147) did not increase M.Def",
                    format!("{mdef_before} -> {}", ui_mid.m_def),
                ));
            }

            // Buy Spellbook: Drain Health (1097) via admin-shop supply-spellbooks, then re-open trainer.
            let _ = admin_shop_buy(&mut cli, "supply-spellbooks", SPELLBOOK_DRAIN_HEALTH_ID, 2, timeout)
                .map_err(fail_msg)?;
            let books_before = read_item_total_ro(&db_path, ch_id, SPELLBOOK_DRAIN_HEALTH_ID).map_err(fail_msg)?;
            if books_before != 2 {
                return Err(fail_ev("expected 2 Drain Health spellbooks before learn", format!("got {books_before}")));
            }
            let _ = talk_to_npc_at(
                &mut cli,
                TEMPLE_PRIEST_SYLVAIN_ID,
                TEMPLE_PRIEST_SYLVAIN_SPOT,
                timeout,
            )
            .map_err(fail_msg)?;
            let s_reopen = cli.next_seq();
            cli.bypass("skill-learn").map_err(fail_msg)?;
            let _ = cli.wait_packet(s_reopen, timeout, |p| p.opcode == Some(0x8a)).map_err(fail_msg)?;

            // Positive control 2: learn spellbook skill Drain Health (70) lv1 (2300 SP + 1 book 1097).
            let seq_dh = cli.next_seq();
            cli.acquire_skill(70, 1, 0).map_err(fail_msg)?;
            let _ = cli
                .wait_packet(seq_dh, timeout, |p| {
                    p.opcode == Some(0x64)
                        && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 277)
                })
                .map_err(|e| fail_ev("learning Drain Health (70) missing SysMsg 277", e))?;
            cur_sp -= 2300;
            let books_after = read_item_total_ro(&db_path, ch_id, SPELLBOOK_DRAIN_HEALTH_ID).map_err(fail_msg)?;
            let (_, _, db_sp_after) = read_char_class_level_ro(&db_path, cname).map_err(fail_msg)?;
            if books_after != 1 || db_sp_after != i64::from(cur_sp) {
                return Err(fail_ev(
                    "spellbook consumption or SP deduction mismatch",
                    format!("books {books_before}->{books_after}, sp expected={cur_sp} db={db_sp_after}"),
                ));
            }

            // Negative guard 3: insufficient SP for Majesty (82, 4700 SP > remaining ~1050 SP).
            let seq_nosp = cli.next_seq();
            cli.acquire_skill(82, 1, 0).map_err(fail_msg)?;
            let nosp_pkt = cli
                .wait_packet(seq_nosp, timeout, |p| p.opcode == Some(0x64))
                .map_err(|e| fail_ev("insufficient SP guard missing 0x64", e))?;
            let nosp_dec = decode_system_message(&nosp_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
            if nosp_dec.message_id != 278 {
                return Err(fail_ev("expected SystemMessage 278 for insufficient SP", format!("{nosp_dec:?}")));
            }
            let (_, _, db_sp_nosp) = read_char_class_level_ro(&db_path, cname).map_err(fail_msg)?;
            if db_sp_nosp != i64::from(cur_sp) {
                return Err(fail_ev("SP mutated on insufficient-SP refusal", format!("{cur_sp} -> {db_sp_nosp}")));
            }

            // Live usability: cast learned Drain Health (70) on Monster Eye Searcher (265).
            let _ = admin_teleport_and_appear(
                &mut cli,
                MONSTER_EYE_SEARCHER_SPOT.0,
                MONSTER_EYE_SEARCHER_SPOT.1,
                MONSTER_EYE_SEARCHER_SPOT.2,
                timeout,
            )
            .map_err(fail_msg)?;
            let mob2 = wait_for_mob(&mut cli, MONSTER_EYE_SEARCHER_ID, false, &empty, 2500.0, timeout)
                .map_err(|e| fail_ev("Monster Eye Searcher (265) spawn missing", e))?;
            select_target(&mut cli, mob2.object_id, mob2.x, mob2.y, mob2.z, timeout).map_err(fail_msg)?;
            let seq_cast = cli.next_seq();
            cli.skill_use(70, false, false).map_err(fail_msg)?;
            let cast_pkt = cli
                .wait_packet(seq_cast, timeout, |p| {
                    p.opcode == Some(0x48)
                        && decode_magic_skill_use(&p.body)
                            .is_ok_and(|m| m.actor_id == aid && m.skill_id == 70)
                })
                .map_err(|e| fail_ev("learned Drain Health (70) did not emit MagicSkillUse(0x48)", e))?;
            let _ = cast_pkt;

            Ok(format!("0x6b/0x6c/0x8a/0x8b verified live: SP={cur_sp}, book=2->1, M.Def={mdef_before}->{}, Drain Health cast OK", ui_mid.m_def))
        })();
        cli.logout_graceful(Duration::from_secs(2));
        let summary = inner?;

        // Relog persistence check: skills 70/92/147, SP, and remaining 1 spellbook persist.
        let (mut relog, ui_r) = login_or_create_char(game_port, acct, cname, 0, timeout)
            .map_err(|e| fail_ev("skill trainer relog failed", e))?;
        let r_skills = request_skills_list(&mut relog, timeout).map_err(fail_msg)?;
        relog.logout_graceful(Duration::from_secs(2));
        let ch_id = read_char_ro(&db_path, cname).map_err(fail_msg)?.id;
        let books_relog = read_item_total_ro(&db_path, ch_id, SPELLBOOK_DRAIN_HEALTH_ID).map_err(fail_msg)?;
        if books_relog != 1
            || !r_skills.contains(&(70, 1))
            || !r_skills.contains(&(92, 1))
            || !r_skills.contains(&(147, 1))
        {
            return Err(fail_ev(
                "learned skills or consumed book lost on relog",
                format!("books={books_relog} sp={} has70={} has92={} has147={}", ui_r.sp, r_skills.contains(&(70, 1)), r_skills.contains(&(92, 1)), r_skills.contains(&(147, 1))),
            ));
        }
        Ok(format!("{summary}; relog persisted"))
    })();
    finalize_harness(ctx, harness);
    res
}

fn prepare_q235_bishop(
    game_port: u16,
    acct: &str,
    char_name: &str,
    timeout: Duration,
) -> Result<C4WireClient, String> {
    let (mut h, _) = login_or_create_char(game_port, acct, char_name, 10, timeout)?;
    admin_set_level(&mut h, 20, timeout)?;
    admin_change_class(&mut h, 15, timeout)?;
    admin_set_level(&mut h, 40, timeout)?;
    admin_change_class(&mut h, 16, timeout)?;
    admin_set_level(&mut h, 76, timeout)?;
    admin_change_class(&mut h, 97, timeout)?;
    admin_give_adena(&mut h, char_name, 100_000_000, timeout)?;
    let mut gear_oids = Vec::new();
    for armor_id in [6383, 6384, 6385, 6386, 920, 858, 858, 889, 889] {
        let inv = admin_shop_buy(&mut h, "armor-s", armor_id, 1, timeout)?;
        let oid = inv
            .iter()
            .find(|i| i.item_id == armor_id && !gear_oids.contains(&i.object_id))
            .map(|i| i.object_id)
            .ok_or_else(|| format!("missing S-grade armor/jewelry {armor_id} for Q235 Bishop"))?;
        h.use_item(oid)?;
        h.pump(Duration::from_millis(60));
        gear_oids.push(oid);
    }
    let wpn_inv = admin_shop_buy(&mut h, "weapon-s", 6579, 1, timeout)?;
    let am_oid = wpn_inv
        .iter()
        .find(|i| i.item_id == 6579)
        .map(|i| i.object_id)
        .ok_or_else(|| "missing Arcana Mace (6579) for Q235 Bishop".to_string())?;
    h.use_item(am_oid)?;
    d9_admin_give_item(&mut h, char_name, 3952, 200, timeout)?;
    h.auto_soulshot(3952, true)?;
    h.pump(Duration::from_millis(150));
    admin_full_buff(&mut h, timeout)?;
    Ok(h)
}

fn complete_q235_via_live_rpcs(
    cli: &mut C4WireClient,
    healer: &mut C4WireClient,
    actor_id: i32,
    char_name: &str,
    restore_saber_oid: i32,
    db_path: &Path,
    timeout: Duration,
) -> Result<(), (String, Option<String>)> {
    // Prerequisite items strictly from prior quests Q234 (5011 Star of Destiny) and Q373
    // (6019 Quicksilver, 6029 Lunargent). Q235's own mob drops (6322 Sage's Stone from Chimera
    // Piece 965 and 6318 Blood Fire from Bloody Guardian 1090) are obtained live via combat below.
    for item_id in [5011, 6019, 6029] {
        d9_admin_give_item(cli, char_name, item_id, 1, timeout).map_err(fail_msg)?;
    }
    let ladd_spot = (84_985, 15_991, -1_769);
    let wesley_spot = (85_655, 16_767, -4_271);
    let joan_spot = (84_985, 15_991, -2_285);
    let jar_spot = (85_515, 16_192, -4_272);
    let _ = quest_event_at(cli, 7721, ladd_spot, 235, "start", timeout).map_err(fail_msg)?;
    let _ = quest_event_at(cli, 7166, wesley_spot, 235, "wesley_tip", timeout).map_err(fail_msg)?;
    let _ = quest_event_at(cli, 8149, jar_spot, 235, "mix_silver", timeout).map_err(fail_msg)?;
    let _ = quest_event_at(cli, 7721, ladd_spot, 235, "show_silver", timeout).map_err(fail_msg)?;

    // Equip real Lv76 S-grade gear + Tateossian jewelry + 2H Heaven's Divider (6372) + shots for
    // Silent Valley (Chimera Piece 965 minion) and Antharas Lair (Bloody Guardian 1090), then
    // restore Saber (123) and unequip the temporary pieces afterwards so subclass grade-penalty
    // and base-skill snapshots remain unchanged.
    admin_give_adena(cli, char_name, 100_000_000, timeout).map_err(fail_msg)?;
    let mut temp_gear_oids = Vec::new();
    for armor_id in [6373, 6374, 6375, 6376, 6378, 920, 858, 858, 889, 889] {
        let inv = admin_shop_buy(cli, "armor-s", armor_id, 1, timeout).map_err(fail_msg)?;
        let oid = inv
            .iter()
            .find(|i| i.item_id == armor_id && !temp_gear_oids.contains(&i.object_id))
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg(format!("missing S-grade armor/jewelry {armor_id} for Q235")))?;
        cli.use_item(oid).map_err(fail_msg)?;
        cli.pump(Duration::from_millis(80));
        temp_gear_oids.push(oid);
    }
    let wpn_inv = admin_shop_buy(cli, "weapon-s", 6372, 1, timeout).map_err(fail_msg)?;
    let hd_oid = wpn_inv
        .iter()
        .find(|i| i.item_id == 6372)
        .map(|i| i.object_id)
        .ok_or_else(|| fail_msg("missing Heaven's Divider (6372) for Q235"))?;
    cli.use_item(hd_oid).map_err(fail_msg)?;
    d9_admin_give_item(cli, char_name, 1467, 100, timeout).map_err(fail_msg)?;
    cli.auto_soulshot(1467, true).map_err(fail_msg)?;
    cli.pump(Duration::from_millis(200));
    admin_full_buff(cli, timeout).map_err(fail_msg)?;
    // Activate authentic class tools in town before hunting Chimera Piece (965) and Bloody Guardian (1090):
    // Holy Blade (196, +30% vs undead 1090), Guard Stance (288, +256.5 P.Def), and
    // Eva's Templar Storm/Life Cubics (10 -> 1, 67 -> 3) using D-grade Crystals (1458).
    let known_skills: HashSet<i32> = request_skills_list(cli, timeout)
        .map_err(fail_msg)?
        .into_iter()
        .map(|(sid, _)| sid)
        .collect();
    let mut active_toggles = Vec::new();
    for toggle_id in [196, 288] {
        if known_skills.contains(&toggle_id) {
            cli.skill_use(toggle_id, false, false).map_err(fail_msg)?;
            cli.pump(Duration::from_millis(120));
            active_toggles.push(toggle_id);
        }
    }
    let want_storm = known_skills.contains(&10);
    let want_life = known_skills.contains(&67);
    if want_storm || want_life {
        d9_admin_give_item(cli, char_name, 1458, 30, timeout).map_err(fail_msg)?;
        for (want, skill_id, cubic_id) in [(want_storm, 10, 1), (want_life, 67, 3)] {
            if !want {
                continue;
            }
            let seq_cb = cli.next_seq();
            cli.skill_use(skill_id, false, false).map_err(fail_msg)?;
            let _ = cli
                .wait_packet(seq_cb, Duration::from_secs(12), |p| {
                    p.opcode == Some(0x04)
                        && decode_user_info(&p.body)
                            .is_ok_and(|ui| ui.actor_id == actor_id && ui.cubics.contains(&cubic_id))
                })
                .map_err(|e| fail_ev(&format!("cubic skill {skill_id} (-> {cubic_id}) did not appear in UserInfo"), e))?;
            cli.pump(Duration::from_millis(250));
        }
    }

    // Hunt Chimera Piece (965, minion of Black Shadow 966 in Silent Valley) naturally for Sage's
    // Stone (6322) while Q235 is at cond=3; keep Ultimate Defense (110) unused for Bloody Guardian.
    let mut excluded_965 = HashSet::new();
    let mut killed_965 = false;
    let mut cp_errs = Vec::new();
    for cp_spot in [
        (174_410, 55_831, -5_872), // aden23_2519_01 (7 Black Shadow leaders)
        (186_510, 48_839, -5_856), // aden23_2519_04 (7 Black Shadow leaders)
    ] {
        let seq_cp = cli.next_seq();
        let mob = match locate_spawned_quest_mob(
            cli,
            965,
            cp_spot,
            seq_cp,
            &excluded_965,
            45,
            timeout,
        ) {
            Ok(m) => m,
            Err(e) => {
                cp_errs.push(format!("{cp_spot:?}: {e}"));
                continue;
            }
        };
        let kill_res = kill_spawned_quest_mob(
            cli,
            actor_id,
            965,
            mob,
            &mut excluded_965,
            60,
            timeout,
            Some(healer),
        );
        if kill_res.is_ok() {
            admin_teleport_and_appear(cli, joan_spot.0, joan_spot.1, joan_spot.2, timeout)
                .map_err(fail_msg)?;
        }
        let _ = admin_teleport_and_appear(
            healer,
            DEVIL_POISON_OUTSIDE_SPOT.0,
            DEVIL_POISON_OUTSIDE_SPOT.1,
            DEVIL_POISON_OUTSIDE_SPOT.2,
            timeout,
        );
        match kill_res {
            Ok(_) => {
                killed_965 = true;
                break;
            }
            Err(e) => {
                let died = e.contains("actor died");
                cp_errs.push(format!("{cp_spot:?}: {e}"));
                if died {
                    break;
                }
            }
        }
    }
    if !killed_965 {
        return Err(fail_ev(
            "Q235 live walkthrough failed to locate/kill Chimera Piece (965) in Silent Valley",
            cp_errs.join(" | "),
        ));
    }
    let stone_total: i64 = read_item_counts_and_enchants_ro(db_path, char_name, 6322)
        .map_err(fail_msg)?
        .into_iter()
        .map(|(_, amt, _)| amt)
        .sum();
    if stone_total < 1 {
        return Err(fail_ev(
            "Q235 Chimera Piece (965) kill did not drop Sage's Stone (6322)",
            format!("stone_total={stone_total}"),
        ));
    }
    if latest_abn_entries(cli).iter().any(|&(sid, _, _)| sid == 4117) {
        admin_teleport_and_appear(healer, joan_spot.0 + 35, joan_spot.1, joan_spot.2, timeout)
            .map_err(fail_msg)?;
        select_target(healer, actor_id, joan_spot.0, joan_spot.1, joan_spot.2, timeout)
            .map_err(fail_msg)?;
    }
    clear_cc_debuffs(cli, actor_id, Some(healer), 0, timeout).map_err(fail_msg)?;
    let _ = admin_teleport_and_appear(
        healer,
        DEVIL_POISON_OUTSIDE_SPOT.0,
        DEVIL_POISON_OUTSIDE_SPOT.1,
        DEVIL_POISON_OUTSIDE_SPOT.2,
        timeout,
    );
    let _ = quest_event_at(cli, 7718, joan_spot, 235, "joan_gold", timeout).map_err(fail_msg)?;
    let _ = quest_event_at(cli, 7721, ladd_spot, 235, "show_gold", timeout).map_err(fail_msg)?;

    // Upper floor Bloody Guardian (1090) spots ordered by fewest nearby bloody_clan territories.
    // Locate 1090 first, then cast Ultimate Defense (110, +3600 P.Def / +2700 M.Def, 30s) once
    // immediately before engaging so the entire 30s window covers combat.
    let mut excluded_1090 = HashSet::new();
    let mut killed_1090 = false;
    let mut bg_errs = Vec::new();
    let mut ud_cast = false;
    let mut ud_at: Option<Instant> = None;
    let mut ud_ui: Option<(i32, i32, i32, i32)> = None;
    for bg_spot in [
        (149_033, 115_518, -3_662), // giran05_2421_p79 (13 mobs within 1200u)
        (148_398, 112_435, -3_665), // giran05_2421_p77 (16 mobs within 1200u)
        (153_882, 118_898, -3_745), // giran05_2421_p85 (19 mobs within 1200u)
    ] {
        let seq_bg = cli.next_seq();
        let mob = match locate_spawned_quest_mob(
            cli,
            1090,
            bg_spot,
            seq_bg,
            &excluded_1090,
            45,
            timeout,
        ) {
            Ok(m) => m,
            Err(e) => {
                bg_errs.push(format!("{bg_spot:?}: {e}"));
                continue;
            }
        };
        if !ud_cast {
            let seq_ud = cli.next_seq();
            cli.skill_use(110, false, false).map_err(fail_msg)?;
            let _ = cli
                .wait_packet(seq_ud, timeout, |p| {
                    p.opcode == Some(0x7f)
                        && decode_abnormal_status_entries(&p.body)
                            .is_ok_and(|es| es.iter().any(|&(sid, _, _)| sid == 110))
                })
                .map_err(|e| fail_ev("Ultimate Defense (110) did not apply before Q235 fight", e))?;
            ud_at = Some(Instant::now());
            cli.pump(Duration::from_millis(80));
            ud_ui = latest_user_info_for(cli, actor_id, seq_ud).map(|u| (u.p_def, u.m_def, u.p_atk, u.max_hp));
            ud_cast = true;
        }
        let kill_res = kill_spawned_quest_mob(
            cli,
            actor_id,
            1090,
            mob,
            &mut excluded_1090,
            90,
            timeout,
            Some(healer),
        );
        if kill_res.is_ok() {
            // Evacuate `cli` out of Antharas Lair immediately before evacuating `healer` so
            // lingering aggro mobs cannot kill `cli` unhealed between the two teleports.
            admin_teleport_and_appear(cli, jar_spot.0, jar_spot.1, jar_spot.2, timeout)
                .map_err(fail_msg)?;
        }
        let _ = admin_teleport_and_appear(
            healer,
            DEVIL_POISON_OUTSIDE_SPOT.0,
            DEVIL_POISON_OUTSIDE_SPOT.1,
            DEVIL_POISON_OUTSIDE_SPOT.2,
            timeout,
        );
        match kill_res {
            Ok(_) => {
                killed_1090 = true;
                break;
            }
            Err(e) => {
                let died = e.contains("actor died");
                let ud_elapsed = ud_at.map(|t| t.elapsed().as_millis());
                let abn_ids: Vec<(i32, i16)> = cli
                    .packet_log()
                    .iter()
                    .rev()
                    .find(|p| p.opcode == Some(0x7f))
                    .and_then(|p| decode_abnormal_status_entries(&p.body).ok())
                    .map(|es| es.into_iter().map(|(sid, lv, _)| (sid, lv)).collect())
                    .unwrap_or_default();
                bg_errs.push(format!("{bg_spot:?}: {e} [ud_ui={ud_ui:?}, ud_elapsed_ms={ud_elapsed:?}, abn={abn_ids:?}]"));
                if died {
                    break;
                }
            }
        }
    }
    if !killed_1090 {
        return Err(fail_ev(
            "Q235 live walkthrough failed to locate/kill Bloody Guardian (1090) in Antharas Lair",
            bg_errs.join(" | "),
        ));
    }
    // `cli` is already at `jar_spot`; cleanse Paralysis (4117, 120s) authentically with Bishop
    // Purify (1018) and wait out short Shock (4072/4073, 9s) before toggling stances,
    // unequipping gear, or talking to 8149.
    if latest_abn_entries(cli).iter().any(|&(sid, _, _)| sid == 4117) {
        admin_teleport_and_appear(healer, jar_spot.0 + 35, jar_spot.1, jar_spot.2, timeout)
            .map_err(fail_msg)?;
        select_target(healer, actor_id, jar_spot.0, jar_spot.1, jar_spot.2, timeout)
            .map_err(fail_msg)?;
    }
    clear_cc_debuffs(cli, actor_id, Some(healer), 0, timeout).map_err(fail_msg)?;
    cli.auto_soulshot(1467, false).map_err(fail_msg)?;
    for toggle_id in active_toggles {
        cli.skill_use(toggle_id, false, false).map_err(fail_msg)?;
        cli.pump(Duration::from_millis(80));
    }
    cli.use_item(restore_saber_oid).map_err(fail_msg)?;
    for oid in temp_gear_oids {
        cli.use_item(oid).map_err(fail_msg)?;
        cli.pump(Duration::from_millis(50));
    }
    cli.pump(Duration::from_millis(200));

    let _ = quest_event_at(cli, 8149, jar_spot, 235, "mix_elixir", timeout).map_err(fail_msg)?;
    let _ = quest_event_at(cli, 7721, ladd_spot, 235, "finish", timeout).map_err(fail_msg)?;
    let (q235_state, _) = quest_cond_ro(db_path, char_name, 235).map_err(fail_msg)?;
    if q235_state != "completed" {
        return Err(fail_ev("Q235 live walkthrough did not reach completed state", q235_state));
    }
    Ok(())
}

fn check_d6_subclass_system(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let acct1 = "headless_sub1";
    let char1 = "HeadlessSubHu";
    let (mut cli, ui0) = login_or_create_char(game_port, acct1, char1, 0, timeout)
        .map_err(fail_msg)?;
    let aid = ui0.actor_id;
    let res = (|| -> Result<String, (String, Option<String>)> {
        // Negative guard: 0th-class Lv76 Human Fighter (0) cannot add a subclass.
        admin_set_level(&mut cli, 76, timeout).map_err(fail_msg)?;
        let _ = talk_to_npc_at(
            &mut cli,
            GRAND_MASTER_HANNAVALT_ID,
            GRAND_MASTER_HANNAVALT_SPOT,
            timeout,
        )
        .map_err(fail_msg)?;
        let _ = wait_npc_html_after_bypass(&mut cli, "subclass add 12", timeout).map_err(fail_msg)?;
        let (c0, _, _) = read_char_class_level_ro(db_path, char1).map_err(fail_msg)?;
        if c0 != 0 {
            return Err(fail_ev("0th-class character allowed to add subclass", format!("class={c0}")));
        }

        // Prepare Lv76 Phoenix Knight (90) with equipped Saber (123).
        admin_set_level(&mut cli, 20, timeout).map_err(fail_msg)?;
        admin_change_class(&mut cli, 4, timeout).map_err(fail_msg)?;
        admin_set_level(&mut cli, 40, timeout).map_err(fail_msg)?;
        admin_change_class(&mut cli, 5, timeout).map_err(fail_msg)?;
        admin_set_level(&mut cli, 76, timeout).map_err(fail_msg)?;
        admin_change_class(&mut cli, 90, timeout).map_err(fail_msg)?;
        admin_set_level(&mut cli, 74, timeout).map_err(fail_msg)?;
        admin_give_adena(&mut cli, char1, 1_000_000, timeout).map_err(fail_msg)?;
        let inv = admin_shop_buy(&mut cli, "weapon-d", 123, 1, timeout).map_err(fail_msg)?;
        let saber_oid = inv
            .iter()
            .find(|i| i.item_id == 123)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("missing Saber 123"))?;
        cli.use_item(saber_oid).map_err(fail_msg)?;
        cli.pump(Duration::from_millis(200));

        // Talk to Grand Master Hannavalt (7109).
        let (_, gm_html) = talk_to_npc_at(
            &mut cli,
            GRAND_MASTER_HANNAVALT_ID,
            GRAND_MASTER_HANNAVALT_SPOT,
            timeout,
        )
        .map_err(fail_msg)?;
        if !gm_html.to_ascii_lowercase().contains("bypass -h subclass menu") {
            return Err(fail_msg("Grand Master 7109 missing subclass menu link"));
        }

        // Negative guard: Lv74 cannot add subclass.
        let _ = wait_npc_html_after_bypass(&mut cli, "subclass add 12", timeout).map_err(fail_msg)?;
        let (c74, l74, _) = read_char_class_level_ro(db_path, char1).map_err(fail_msg)?;
        if c74 != 90 || l74 != 74 {
            return Err(fail_ev("subclass allowed below Lv75", format!("class={c74} lv={l74}")));
        }

        // Raise base class to Lv76, snapshot base stats/skills, and positively assert base Knight skills 28 & 92 exist.
        admin_set_level(&mut cli, 76, timeout).map_err(fail_msg)?;
        let base_ui = request_user_info(&mut cli, aid, timeout).map_err(fail_msg)?;
        let base_skills = request_skills_list(&mut cli, timeout).map_err(fail_msg)?;
        if !base_skills.iter().any(|&(id, _)| id == 28) || !base_skills.iter().any(|&(id, _)| id == 92) {
            return Err(fail_ev(
                "positive control failed: base Lv76 Phoenix Knight missing skills 28/92",
                format!("{base_skills:?}"),
            ));
        }
        if base_skills.iter().any(|&(id, _)| id == 1230) {
            return Err(fail_msg("base Phoenix Knight unexpectedly knows Sorcerer Prominence (1230)"));
        }

        // Re-open 7109 after admin_set_level, navigate NPC menus, and test C4 restrictions.
        let _ = talk_to_npc_at(
            &mut cli,
            GRAND_MASTER_HANNAVALT_ID,
            GRAND_MASTER_HANNAVALT_SPOT,
            timeout,
        )
        .map_err(fail_msg)?;
        let sub_menu = wait_npc_html_after_bypass(&mut cli, "subclass menu", timeout).map_err(fail_msg)?;
        if !sub_menu.contains("subclass add-menu") || !sub_menu.contains("subclass change-menu") || !sub_menu.contains("subclass cancel-menu") {
            return Err(fail_ev("subclass menu missing sub-links", sub_menu));
        }

        // Negative guard: Lv76 Phoenix Knight WITHOUT Q235 (Mimir's Elixir) completed is refused on both add-menu and add.
        let unq_menu = wait_npc_html_after_bypass(&mut cli, "subclass add-menu", timeout).map_err(fail_msg)?;
        if !unq_menu.contains("Mimir's Elixir") {
            return Err(fail_ev("add-menu allowed without completed Q235 (Mimir's Elixir)", unq_menu));
        }
        let unq_add = wait_npc_html_after_bypass(&mut cli, "subclass add 12", timeout).map_err(fail_msg)?;
        if !unq_add.contains("Mimir's Elixir") {
            return Err(fail_ev("subclass add allowed without completed Q235 (Mimir's Elixir)", unq_add));
        }
        let (c_no_q235, _, _) = read_char_class_level_ro(db_path, char1).map_err(fail_msg)?;
        if c_no_q235 != 90 {
            return Err(fail_ev("subclass added without completed Q235", format!("class={c_no_q235}")));
        }

        // Complete Q235 (Mimir's Elixir) via real live NPC RPCs and a real Bloody Guardian (1090) kill
        // supported by a Lv76 Cardinal healer (Purify 1018 / GBH 1218, zero damage dealt; zero SQL seeding).
        let mut healer = prepare_q235_bishop(game_port, "headless_sh1", "HeadlessSh1", timeout).map_err(fail_msg)?;
        let q235_res = complete_q235_via_live_rpcs(&mut cli, &mut healer, aid, char1, saber_oid, db_path, timeout);
        healer.logout_graceful(Duration::from_secs(2));
        q235_res?;

        // Re-open Hannavalt (7109) now that Q235 is completed and proceed with subclass checks.
        let _ = talk_to_npc_at(
            &mut cli,
            GRAND_MASTER_HANNAVALT_ID,
            GRAND_MASTER_HANNAVALT_SPOT,
            timeout,
        )
        .map_err(fail_msg)?;
        let add_menu = wait_npc_html_after_bypass(&mut cli, "subclass add-menu", timeout).map_err(fail_msg)?;
        if !add_menu.contains(r#"bypass -h subclass add 12""#) {
            return Err(fail_ev("add-menu missing legal Sorcerer (12) option", add_menu));
        }
        for bad_cls in [51, 57, 6, 20, 5, 1] {
            if add_menu.contains(&format!(r#"bypass -h subclass add {bad_cls}""#)) {
                return Err(fail_ev("add-menu exposed forbidden subclass", format!("bad_cls={bad_cls}")));
            }
            let _ = wait_npc_html_after_bypass(&mut cli, &format!("subclass add {bad_cls}"), timeout)
                .map_err(fail_msg)?;
            let (cb, lb, _) = read_char_class_level_ro(db_path, char1).map_err(fail_msg)?;
            if cb != 90 || lb != 76 {
                return Err(fail_ev(
                    "forbidden subclass accepted",
                    format!("bad_cls={bad_cls} -> class={cb} lv={lb}"),
                ));
            }
        }

        // Buff base before adding subclass so we verify buffs are cleared and vitals clamped on switch.
        admin_full_buff(&mut cli, timeout).map_err(fail_msg)?;
        let _ = talk_to_npc_at(
            &mut cli,
            GRAND_MASTER_HANNAVALT_ID,
            GRAND_MASTER_HANNAVALT_SPOT,
            timeout,
        )
        .map_err(fail_msg)?;

        // Add slot 1: Sorcerer (12) -> starts Lv40, SP=0, isolated skills, recomputed stats, buffs cleared, EtcStatusUpdate emitted.
        let seq_add1 = cli.next_seq();
        let _ = wait_npc_html_after_bypass(&mut cli, "subclass add 12", timeout).map_err(fail_msg)?;
        let saw_etc_add1 = cli.packets_from(seq_add1).filter(|p| p.opcode == Some(0xf3)).filter_map(|p| decode_etc_status_update(&p.body).ok()).any(|u| u[4] > 0);
        if !saw_etc_add1 {
            return Err(fail_msg("switching from Lv76 Knight to Lv40 Sorcerer wearing Saber (123) did not emit EtcStatusUpdate(0xf3)"));
        }
        let saw_empty_abn = cli
            .packets_from(seq_add1)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .any(|entries| entries.is_empty());
        if !saw_empty_abn {
            return Err(fail_msg("subclass add did not emit empty AbnormalStatusUpdate(0x7f) clearing buffs"));
        }
        let sub1_ui = request_user_info(&mut cli, aid, timeout).map_err(fail_msg)?;
        let sub1_skills = request_skills_list(&mut cli, timeout).map_err(fail_msg)?;
        if sub1_ui.class_id != 12 || sub1_ui.level != 40 || sub1_ui.sp != 0 {
            return Err(fail_ev(
                "new subclass did not start at Lv40/SP=0",
                format!("class={} lv={} sp={}", sub1_ui.class_id, sub1_ui.level, sub1_ui.sp),
            ));
        }
        if sub1_ui.hp > sub1_ui.max_hp || sub1_ui.mp > sub1_ui.max_mp {
            return Err(fail_ev("subclass UserInfo vitals exceed max after buff clear", format!("{sub1_ui:?}")));
        }
        if sub1_ui.max_hp >= base_ui.max_hp {
            return Err(fail_ev(
                "subclass stats did not recompute from Lv76 Knight to Lv40 Sorcerer",
                format!("base_max_hp={} sub1_max_hp={}", base_ui.max_hp, sub1_ui.max_hp),
            ));
        }
        if sub1_skills.iter().any(|&(id, _)| id == 28 || id == 92) {
            return Err(fail_ev(
                "base Knight skills leaked into new Sorcerer subclass",
                format!("{sub1_skills:?}"),
            ));
        }

        // Negative guard: cannot add 2nd subclass while active subclass is Lv40.
        let _ = wait_npc_html_after_bypass(&mut cli, "subclass add 24", timeout).map_err(fail_msg)?;
        let (c_sub1, l_sub1, _) = read_char_class_level_ro(db_path, char1).map_err(fail_msg)?;
        if c_sub1 != 12 || l_sub1 != 40 {
            return Err(fail_ev("2nd subclass allowed at Lv40", format!("class={c_sub1} lv={l_sub1}")));
        }

        // Negative guard (Lv75 base-switch bypass): switch back to Lv76 base (slot 0) and confirm adding slot 2 is STILL refused while slot 1 is Lv40!
        let _ = wait_npc_html_after_bypass(&mut cli, "subclass change 0", timeout).map_err(fail_msg)?;
        let _ = wait_npc_html_after_bypass(&mut cli, "subclass add 24", timeout).map_err(fail_msg)?;
        let (c_bypass, _, _) = read_char_class_level_ro(db_path, char1).map_err(fail_msg)?;
        if c_bypass != 90 {
            return Err(fail_ev("Lv75 base-switch bypass allowed adding 2nd subclass while slot 1 was Lv40", format!("class={c_bypass}")));
        }

        let _ = wait_npc_html_after_bypass(&mut cli, "subclass change 1", timeout).map_err(fail_msg)?;

        // Level slot 1 to Lv75 so it holds real Sorcerer skill Prominence (1230), verify live change-menu shows Lv 75,
        // and verify 3rd-class transfer (94 Archmage) is refused on a subclass!
        admin_set_level(&mut cli, 75, timeout).map_err(fail_msg)?;
        let s1_lv75_skills = request_skills_list(&mut cli, timeout).map_err(fail_msg)?;
        if !s1_lv75_skills.iter().any(|&(id, _)| id == 1230) {
            return Err(fail_ev("positive control failed: Lv75 Sorcerer missing Prominence (1230)", format!("{s1_lv75_skills:?}")));
        }
        admin_set_level(&mut cli, 76, timeout).map_err(fail_msg)?;
        let _ = talk_to_npc_at(
            &mut cli,
            TEMPLE_PRIEST_SYLVAIN_ID,
            TEMPLE_PRIEST_SYLVAIN_SPOT,
            timeout,
        )
        .map_err(fail_msg)?;
        let _ = wait_npc_html_after_bypass(&mut cli, "change-class 94", timeout).map_err(fail_msg)?;
        let (c_sub3rd, _, _) = read_char_class_level_ro(db_path, char1).map_err(fail_msg)?;
        if c_sub3rd != 12 {
            return Err(fail_ev("subclass was allowed to perform 3rd-class transfer", format!("class={c_sub3rd}")));
        }
        admin_set_level(&mut cli, 75, timeout).map_err(fail_msg)?;
        let _ = talk_to_npc_at(
            &mut cli,
            GRAND_MASTER_HANNAVALT_ID,
            GRAND_MASTER_HANNAVALT_SPOT,
            timeout,
        )
        .map_err(fail_msg)?;
        let change_menu = wait_npc_html_after_bypass(&mut cli, "subclass change-menu", timeout).map_err(fail_msg)?;
        if !change_menu.contains("Sorcerer (Lv 75) [Active]") {
            return Err(fail_ev("change-menu rendered stale level for active slot 1", change_menu));
        }

        let _ = wait_npc_html_after_bypass(&mut cli, "subclass add 24", timeout).map_err(fail_msg)?;
        admin_set_level(&mut cli, 75, timeout).map_err(fail_msg)?;
        let _ = talk_to_npc_at(
            &mut cli,
            GRAND_MASTER_HANNAVALT_ID,
            GRAND_MASTER_HANNAVALT_SPOT,
            timeout,
        )
        .map_err(fail_msg)?;
        let _ = wait_npc_html_after_bypass(&mut cli, "subclass add 40", timeout).map_err(fail_msg)?;
        let (c_after_de, _, _) = read_char_class_level_ro(db_path, char1).map_err(fail_msg)?;
        if c_after_de != 24 {
            return Err(fail_ev("Dark Elf subclass allowed after Elf subclass", format!("class={c_after_de}")));
        }

        // Add slot 3 Bounty Hunter (55), level to 75, confirm 4th subclass (46) is refused.
        let _ = wait_npc_html_after_bypass(&mut cli, "subclass add 55", timeout).map_err(fail_msg)?;
        admin_set_level(&mut cli, 75, timeout).map_err(fail_msg)?;
        let _ = talk_to_npc_at(
            &mut cli,
            GRAND_MASTER_HANNAVALT_ID,
            GRAND_MASTER_HANNAVALT_SPOT,
            timeout,
        )
        .map_err(fail_msg)?;
        let _ = wait_npc_html_after_bypass(&mut cli, "subclass add 46", timeout).map_err(fail_msg)?;
        let (c_after_max, _, _) = read_char_class_level_ro(db_path, char1).map_err(fail_msg)?;
        if c_after_max != 55 {
            return Err(fail_ev("4th subclass allowed beyond MAX_SUBCLASSES=3", format!("class={c_after_max}")));
        }

        // Real clickable cancel-menu -> cancel-pick 3 -> cancel 3 23 flow (and slot 0 refusal).
        let cancel_menu = wait_npc_html_after_bypass(&mut cli, "subclass cancel-menu", timeout).map_err(fail_msg)?;
        if !cancel_menu.contains("bypass -h subclass cancel-pick 3") || !cancel_menu.contains("(Lv 75)") {
            return Err(fail_ev("cancel-menu missing clickable cancel-pick 3 link or live Lv 75 label", cancel_menu));
        }
        let cancel_pick = wait_npc_html_after_bypass(&mut cli, "subclass cancel-pick 3", timeout).map_err(fail_msg)?;
        if !cancel_pick.contains(r#"bypass -h subclass cancel 3 23""#) {
            return Err(fail_ev("cancel-pick 3 missing clickable cancel 3 23 link", cancel_pick));
        }
        let _ = wait_npc_html_after_bypass(&mut cli, "subclass cancel 0 23", timeout).map_err(fail_msg)?;
        let _ = wait_npc_html_after_bypass(&mut cli, "subclass cancel 3 23", timeout).map_err(fail_msg)?;
        let (c_rep, l_rep, _) = read_char_class_level_ro(db_path, char1).map_err(fail_msg)?;
        if c_rep != 23 || l_rep != 40 {
            return Err(fail_ev("subclass cancel/replace did not reset slot 3 to Plains Walker Lv40", format!("class={c_rep} lv={l_rep}")));
        }

        // Switch back to base (slot 0) and confirm Lv76 Phoenix Knight stats + skills restored (NO Prominence 1230!).
        let _ = wait_npc_html_after_bypass(&mut cli, "subclass change 0", timeout).map_err(fail_msg)?;
        let back_base_ui = request_user_info(&mut cli, aid, timeout).map_err(fail_msg)?;
        let back_base_skills = request_skills_list(&mut cli, timeout).map_err(fail_msg)?;
        if back_base_ui.class_id != 90
            || back_base_ui.level != 76
            || back_base_skills != base_skills
            || back_base_skills.iter().any(|&(id, _)| id == 1230)
        {
            return Err(fail_ev(
                "switch back to base class lost class/level/skills or leaked Prominence (1230)",
                format!("class={} lv={} skills_match={}", back_base_ui.class_id, back_base_ui.level, back_base_skills == base_skills),
            ));
        }

        // Switch to slot 1 (Sorcerer Lv75) and confirm Prominence (1230) restored before relog.
        let _ = wait_npc_html_after_bypass(&mut cli, "subclass change 1", timeout).map_err(fail_msg)?;
        let s1_ui = request_user_info(&mut cli, aid, timeout).map_err(fail_msg)?;
        let s1_skills = request_skills_list(&mut cli, timeout).map_err(fail_msg)?;
        if s1_ui.class_id != 12 || s1_ui.level != 75 || !s1_skills.iter().any(|&(id, _)| id == 1230) {
            return Err(fail_ev("switch to slot 1 lost class/level or Prominence (1230)", format!("class={} lv={}", s1_ui.class_id, s1_ui.level)));
        }
        Ok(format!("saber_oid={saber_oid}"))
    })();
    cli.logout_graceful(Duration::from_secs(2));
    let _ = res?;

    // Relog on slot 1: verify class_id=12, level=75, Prominence (1230) preserved, Knight skills absent, equipped Saber (123), and switch back to slot 0.
    let (mut relog, ui_r) = login_or_create_char(game_port, acct1, char1, 0, timeout)
        .map_err(|e| fail_ev("subclass relog failed", e))?;
    let relog_res = (|| -> Result<(), (String, Option<String>)> {
        if ui_r.class_id != 12 || ui_r.level != 75 {
            return Err(fail_ev(
                "active subclass did not persist across relog",
                format!("class={} lv={}", ui_r.class_id, ui_r.level),
            ));
        }
        let r_sub_skills = request_skills_list(&mut relog, timeout).map_err(fail_msg)?;
        if !r_sub_skills.iter().any(|&(id, _)| id == 1230) || r_sub_skills.iter().any(|&(id, _)| id == 28 || id == 92) {
            return Err(fail_ev(
                "subclass skills corrupted or not restored after relog",
                format!("{r_sub_skills:?}"),
            ));
        }
        let seq_inv = relog.next_seq();
        relog.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x0f)).map_err(fail_msg)?;
        let inv_pkt = relog
            .wait_packet(seq_inv, timeout, |p| p.opcode == Some(0x1b))
            .map_err(|e| fail_ev("relog ItemsList(0x1b) missing", e))?;
        let inv = decode_items_list(&inv_pkt.body).map_err(|e| fail_msg(format!("{e}")))?;
        if !inv.items.iter().any(|it| it.item_id == 123 && it.equipped) {
            return Err(fail_msg("equipped Saber (123) did not persist across subclass switch + relog"));
        }
        let _ = talk_to_npc_at(
            &mut relog,
            GRAND_MASTER_HANNAVALT_ID,
            GRAND_MASTER_HANNAVALT_SPOT,
            timeout,
        )
        .map_err(fail_msg)?;
        let _ = wait_npc_html_after_bypass(&mut relog, "subclass change 0", timeout).map_err(fail_msg)?;
        let post_ui = request_user_info(&mut relog, ui_r.actor_id, timeout).map_err(fail_msg)?;
        if post_ui.class_id != 90 || post_ui.level != 76 {
            return Err(fail_ev(
                "post-relog switch to base class failed",
                format!("class={} lv={}", post_ui.class_id, post_ui.level),
            ));
        }
        Ok(())
    })();
    relog.logout_graceful(Duration::from_secs(2));
    relog_res?;

    // Separate Elf 3rd-class character (Eva's Templar 99) verifies Elf base cannot take Dark Elf subclass (40) even after Q235.
    let (mut elf, elf_ui) = login_or_create_char(game_port, "headless_sub2", "HeadlessSubEl", 18, timeout)
        .map_err(fail_msg)?;
    let elf_res = (|| -> Result<(), (String, Option<String>)> {
        admin_set_level(&mut elf, 20, timeout).map_err(fail_msg)?;
        admin_change_class(&mut elf, 19, timeout).map_err(fail_msg)?;
        admin_set_level(&mut elf, 40, timeout).map_err(fail_msg)?;
        admin_change_class(&mut elf, 20, timeout).map_err(fail_msg)?;
        admin_set_level(&mut elf, 76, timeout).map_err(fail_msg)?;
        admin_change_class(&mut elf, 99, timeout).map_err(fail_msg)?;
        admin_give_adena(&mut elf, "HeadlessSubEl", 1_000_000, timeout).map_err(fail_msg)?;
        let elf_inv = admin_shop_buy(&mut elf, "weapon-d", 123, 1, timeout).map_err(fail_msg)?;
        let elf_saber_oid = elf_inv
            .iter()
            .find(|i| i.item_id == 123)
            .map(|i| i.object_id)
            .ok_or_else(|| fail_msg("missing Saber 123 for HeadlessSubEl"))?;
        elf.use_item(elf_saber_oid).map_err(fail_msg)?;
        elf.pump(Duration::from_millis(200));
        let mut healer = prepare_q235_bishop(game_port, "headless_sh2", "HeadlessSh2", timeout).map_err(fail_msg)?;
        let q235_res = complete_q235_via_live_rpcs(&mut elf, &mut healer, elf_ui.actor_id, "HeadlessSubEl", elf_saber_oid, db_path, timeout);
        healer.logout_graceful(Duration::from_secs(2));
        q235_res?;
        let _ = talk_to_npc_at(
            &mut elf,
            GRAND_MASTER_HANNAVALT_ID,
            GRAND_MASTER_HANNAVALT_SPOT,
            timeout,
        )
        .map_err(fail_msg)?;
        let de_resp = wait_npc_html_after_bypass(&mut elf, "subclass add 40", timeout).map_err(fail_msg)?;
        if !de_resp.contains("That class cannot be added as a sub class") {
            return Err(fail_ev("Elf subclass check did not return Elf/DE exclusion refusal", de_resp));
        }
        let (ec, el, _) = read_char_class_level_ro(db_path, "HeadlessSubEl").map_err(fail_msg)?;
        if ec != 99 || el != 76 {
            return Err(fail_ev("Elf base accepted Dark Elf subclass 40", format!("class={ec} lv={el}")));
        }
        Ok(())
    })();
    elf.logout_graceful(Duration::from_secs(2));
    elf_res?;

    Ok("Q235 gate (refusal + live completion), Lv75+ gate, Lv40 start, Overlord/Warsmith/group/Elf-DE bans, max-3 cap, cancel/replace, isolated skills, equipped-item + stat recomputation, and relog switching verified live".to_string())
}
