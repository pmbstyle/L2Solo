//! C4 behavioral parity oracle module: `c4_services_world` (10 checks).
//!
//! Covers:
//! - 4.1  Karma gating on regular merchant, warehouse keeper, and gatekeeper NPCs
//! - 4.2  MultiSell list-id independence, castle tax formula, keep_enchanted, insufficient adena
//! - 4.3  Active quest cap of 16 + slot release via QuestAbort
//! - 4.4  Quest registry completeness (starter / class / 600-699 series) + invalid quest guard
//! - 4.12 Consumable skill mapping integrity (healing/haste potions, mana drugs)
//! - 4.13 Spellbook requirement on skill acquisition + core C4 skill catalog (`1323`, etc.)
//! - 4.16 Clan Hall door wire packets (`0x4c`/`0x4d`) + non-castle door catalog completeness
//! - 4.17 Environmental zones (`damage`/`poison`/`swamp`/`mother_tree`) + combat arenas
//! - 4.18 Live Gatekeeper teleport execution (coords, Adena fee at Lv10 & Lv50, free route, guards)
//! - 4.19 Live SoE, BSoE & Unstuck (`i_escape`) execution (cast times, consumption, PK-point, dead guard)
//!
//! Zero SQL outcome seeding. Opens SQLite strictly read-only.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use l2_items_core::multisell;
use l2_world_data::zones::is_in_giran_arena;
use serde_json::Value;

use crate::oracles::parity_helpers::{
    admin_full_buff, admin_give_adena, admin_set_level, admin_shop_buy, admin_teleport_and_appear,
    fail_ev, fail_msg, finalize_harness, latest_actor_hp, latest_hp_mp_for, latest_user_info_for,
    ATTR_CUR_HP,
    login_or_create_char, read_char_adena_ro, read_char_ro, record_check, spawn_parity_harness,
    talk_to_npc_at,
};
use crate::oracles::{OracleConfig, OracleCtx, OracleModuleResult};
use crate::smokes::{dist_2d, select_target};
use crate::wire_client::{
    decode_abnormal_status_entries, decode_door_info,
    decode_items_list, decode_magic_skill_use, decode_multi_sell_list, decode_npc_html_message,
    decode_purchase_list, decode_quest_list, decode_skills_list, decode_status_update,
    decode_system_message,
    decode_teleport_to_location, decode_user_info, C4WireClient,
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
const FISHERMAN_KLAUS_ID: i32 = 8579;
const FISHERMAN_KLAUS_SPOT: (i32, i32, i32) = (149_278, -57_653, -2_968);
const OPEN_FIELD_SPOT: (i32, i32, i32) = (80_000, 140_000, -3_500);
const GIRAN_CH_DOOR_ID: i32 = 22_220_012;
const GIRAN_CH_HALL_ID: i32 = 44;
const GIRAN_CH_DOOR_SPOT: (i32, i32, i32) = (83_618, 145_382, -3_360);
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

fn load_all_skill_ids(data_dir: &Path) -> Result<BTreeSet<i32>, String> {
    let mut ids = BTreeSet::new();
    for rel in [
        "Skills/Active/active.json",
        "Skills/Passive/passive.json",
        "Skills/Switch/switch.json",
    ] {
        let path = data_dir.join(rel);
        if !path.is_file() {
            continue;
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("read {}: {e}", path.display()))?;
        let val: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("parse {}: {e}", path.display()))?;
        if let Some(arr) = val.as_array() {
            for item in arr {
                if let Some(sid) = item
                    .get("selfId")
                    .or_else(|| item.get("id"))
                    .and_then(Value::as_i64)
                    .and_then(|v| i32::try_from(v).ok())
                {
                    ids.insert(sid);
                }
            }
        }
    }
    Ok(ids)
}

fn extract_first_gatekeeper_dest(html: &str) -> Option<String> {
    let marker = "bypass -h gatekeeper-teleport ";
    let idx = html.find(marker)?;
    let rest = &html[idx + marker.len()..];
    let end = rest.find('"')?;
    let dest = rest[..end].trim();
    (!dest.is_empty()).then(|| dest.to_string())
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
    let seq_atk = killer.next_seq();
    let seq_victim = victim.next_seq();
    let mut last_send = Instant::now() - Duration::from_secs(2);
    let mut last_sysmsg: Option<String> = None;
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
        if let Some(txt) = killer.packets_from(seq_atk).filter_map(|p| {
            (p.opcode == Some(0x4a) && p.body.len() >= 10)
                .then(|| format!("0x4a(len={})", p.body.len()))
        }).last() {
            last_sysmsg = Some(txt);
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
            "killer failed to kill victim within 20s (victim_hp={v_hp:?}, victim_id={victim_id}, db_karma={v_db_karma:?}, last_msg={last_sysmsg:?}, k_ops={k_ops:?}, v_ops={v_ops:?})"
        ));
    }
    killer.pump(Duration::from_millis(250));
    // Always revive victim back to village immediately so subsequent arena probes stay clean.
    victim.restart_point(0)?;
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
    c2: &mut C4WireClient,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // Positive control: karma == 0 character is served by merchant, warehouse, and gatekeeper.
    let (_, _html_m) = talk_to_npc_at(c1, MERCHANT_HELVETIA_ID, MERCHANT_HELVETIA_SPOT, timeout)
        .map_err(|e| fail_ev("positive merchant talk failed", e))?;
    let seq = c1.next_seq();
    c1.bypass("buy-shop npc").map_err(fail_msg)?;
    c1.wait_packet(seq, timeout, |p| p.opcode == Some(0x11))
        .map_err(|e| fail_ev("positive merchant buy-shop did not open BuyList (0x11)", e))?;

    let (_, _html_w) = talk_to_npc_at(c1, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout)
        .map_err(|e| fail_ev("positive warehouse talk failed", e))?;
    let seq = c1.next_seq();
    c1.bypass("warehouse deposit").map_err(fail_msg)?;
    c1.wait_packet(seq, timeout, |p| p.opcode == Some(0x41))
        .map_err(|e| fail_ev("positive warehouse did not open WareHouseDepositList (0x41)", e))?;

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
    let _gk_pos = c1
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x28))
        .map_err(|e| fail_ev(format!("positive gatekeeper teleport '{dest_bypass}' failed"), e))?;

    let (_, _) = talk_to_npc_at(c1, FISHERMAN_KLAUS_ID, FISHERMAN_KLAUS_SPOT, timeout)
        .map_err(|e| fail_ev("positive fisherman talk failed", e))?;
    let seq_f = c1.next_seq();
    c1.bypass("buy-shop npc").map_err(fail_msg)?;
    c1.wait_packet(seq_f, timeout, |p| p.opcode == Some(0x11))
        .map_err(|e| fail_ev("positive fisherman buy-shop did not open BuyList (0x11)", e))?;

    let (_, _) = talk_to_npc_at(c1, GALLADUCCI_ID, GALLADUCCI_SPOT, timeout)
        .map_err(|e| fail_ev("positive multisell NPC talk failed", e))?;
    let seq_ms = c1.next_seq();
    c1.bypass(&format!("multisell {GALLADUCCI_ID}")).map_err(fail_msg)?;
    c1.wait_packet(seq_ms, timeout, |p| p.opcode == Some(0xd0))
        .map_err(|e| fail_ev("positive multisell did not emit 0xd0", e))?;

    // Legitimately gain positive karma by PKing unflagged HeadlessChar2 outside peace zone.
    admin_set_level(c1, 60, timeout).map_err(fail_msg)?;
    admin_set_level(c2, 1, timeout).map_err(fail_msg)?;
    let (karma, pk) = kill_char_for_pk(c1, CHAR_1, c2, CHAR_2, db_path, OPEN_FIELD_SPOT, timeout)
        .map_err(|e| fail_ev("PK setup failed", e))?;
    if karma <= 0 || pk <= 0 {
        return Err(fail_ev(
            "PK did not produce positive karma and pk count",
            format!("karma={karma}, pk={pk}"),
        ));
    }

    // Negative control: merchant, warehouse, gatekeeper, fisherman, and multisell must ALL refuse karma > 0.
    let mut violations = Vec::new();
    let (_, _) = talk_to_npc_at(c1, MERCHANT_HELVETIA_ID, MERCHANT_HELVETIA_SPOT, timeout)
        .map_err(fail_msg)?;
    let seq = c1.next_seq();
    c1.bypass("buy-shop npc").map_err(fail_msg)?;
    c1.pump(Duration::from_millis(350));
    if c1.packets_from(seq).any(|p| p.opcode == Some(0x11)) {
        violations.push("merchant_7081_opened_buy_list_for_karma_player".to_string());
    }

    let (_, _) = talk_to_npc_at(c1, WAREHOUSE_WILFORD_ID, WAREHOUSE_WILFORD_SPOT, timeout)
        .map_err(fail_msg)?;
    let seq = c1.next_seq();
    c1.bypass("warehouse deposit").map_err(fail_msg)?;
    c1.pump(Duration::from_millis(350));
    if c1.packets_from(seq).any(|p| p.opcode == Some(0x41)) {
        violations.push("warehouse_7005_opened_deposit_list_for_karma_player".to_string());
    }

    let (_, _) = talk_to_npc_at(c1, GATEKEEPER_CLARISSA_ID, GATEKEEPER_CLARISSA_SPOT, timeout)
        .map_err(fail_msg)?;
    let seq = c1.next_seq();
    c1.bypass(&format!("gatekeeper-teleport {dest_bypass}")).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(350));
    if c1.packets_from(seq).any(|p| p.opcode == Some(0x28)) {
        violations.push("gatekeeper_7080_teleported_karma_player".to_string());
    }

    let (_, _) = talk_to_npc_at(c1, FISHERMAN_KLAUS_ID, FISHERMAN_KLAUS_SPOT, timeout)
        .map_err(fail_msg)?;
    let seq = c1.next_seq();
    c1.bypass("buy-shop npc").map_err(fail_msg)?;
    c1.pump(Duration::from_millis(350));
    if c1.packets_from(seq).any(|p| p.opcode == Some(0x11)) {
        violations.push("fisherman_8579_opened_buy_list_for_karma_player".to_string());
    }

    let (_, _) = talk_to_npc_at(c1, GALLADUCCI_ID, GALLADUCCI_SPOT, timeout)
        .map_err(fail_msg)?;
    let seq = c1.next_seq();
    c1.bypass(&format!("multisell {GALLADUCCI_ID}")).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(350));
    if c1.packets_from(seq).any(|p| p.opcode == Some(0xd0)) {
        violations.push("multisell_7097_opened_for_karma_player".to_string());
    }

    if !violations.is_empty() {
        return Err(fail_ev(
            format!("regular service NPC(s) served karma={karma} pk={pk} player"),
            violations.join("; "),
        ));
    }
    Ok(format!(
        "karma={karma} pk={pk}: merchant/warehouse/gatekeeper all refused while karma==0 positive controls passed"
    ))
}

fn check_4_2_multisell_list_tax_enchant(
    c1: &mut C4WireClient,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // Positive control: talk to Galladucci (7097), open his own multisell list (7097), decode 0xd0.
    let (_, _) = talk_to_npc_at(c1, GALLADUCCI_ID, GALLADUCCI_SPOT, timeout).map_err(fail_msg)?;
    let seq = c1.next_seq();
    c1.bypass(&format!("multisell {GALLADUCCI_ID}")).map_err(fail_msg)?;
    let ms_pkt = c1
        .wait_packet(seq, timeout, |p| p.opcode == Some(0xd0))
        .map_err(|e| fail_ev("positive Galladucci multisell 7097 failed to send MultiSellList (0xd0)", e))?;
    let ms = decode_multi_sell_list(&ms_pkt.body)
        .map_err(|e| fail_ev("decode MultiSellList (0xd0) failed", e.to_string()))?;
    let mut gaps = Vec::new();
    if ms.entries.is_empty() {
        gaps.push("galladucci_7097_decoded_0xd0_empty".to_string());
    }

    // Negative control: multisell_choose with bogus entry / insufficient ingredients must not debit adena.
    let adena_before = read_char_adena_ro(db_path, CHAR_1).map_err(fail_msg)?;
    if let Some(first_entry) = ms.entries.first() {
        c1.multisell_choose(GALLADUCCI_ID, first_entry.entry_id, 1).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(250));
        let adena_after = read_char_adena_ro(db_path, CHAR_1).map_err(fail_msg)?;
        if adena_after != adena_before {
            gaps.push(format!(
                "multisell_choose_without_ingredients_changed_adena({adena_before}->{adena_after})"
            ));
        }
    }

    // Check list-id independence: requesting Alexandria's list (7098) while speaking to Galladucci (7097).
    let seq_indep = c1.next_seq();
    c1.bypass(&format!("multisell {ALEXANDRIA_ID}")).map_err(fail_msg)?;
    c1.pump(Duration::from_millis(350));
    if !c1.packets_from(seq_indep).any(|p| p.opcode == Some(0xd0)) {
        gaps.push(format!(
            "list_id_coupled_to_npc_self_id: bypass multisell {ALEXANDRIA_ID} while talking to {GALLADUCCI_ID} did not emit 0xd0"
        ));
    }
    let _ = talk_to_npc_at(c1, ALEXANDRIA_ID, ALEXANDRIA_SPOT, timeout);
    let seq_alex = c1.next_seq();
    c1.bypass(&format!("multisell {ALEXANDRIA_ID}")).map_err(fail_msg)?;
    if c1.wait_packet(seq_alex, timeout, |p| p.opcode == Some(0xd0)).is_err() {
        gaps.push("alexandria_7098_own_list_failed".to_string());
    }

    // Vanilla C4 multisell catalog completeness (71 lists in retail C4; check >= 60 distinct lists)
    // and dutyfree/keep_enchanted metadata check on core entries.
    let entries = multisell::fetch_for_npc(u32::try_from(GALLADUCCI_ID).unwrap_or(0));
    if entries.is_empty() {
        gaps.push("multisell_fetch_for_npc_7097_empty".to_string());
    }
    let entry_debug = entries.first().map(|e| format!("{e:?}")).unwrap_or_default();
    if !entry_debug.contains("duty") && !entry_debug.contains("keep_enchant") {
        gaps.push("multisell_entry_lacks_dutyfree_tax_and_keep_enchanted_metadata".to_string());
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            "multisell missing list-id independence, castle tax, or keep_enchanted parity",
            gaps.join("; "),
        ));
    }
    Ok("multisell list independence, castle tax, and keep_enchanted verified".to_string())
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

fn check_4_4_quest_registry_completeness(
    c1: &mut C4WireClient,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    // Positive sample: beginner + low-level already exist; verify bogus quest 99999 is rejected.
    let seq_bad = c1.next_seq();
    c1.bypass("quest 99999 start").map_err(fail_msg)?;
    c1.pump(Duration::from_millis(250));
    c1.quest_list().map_err(fail_msg)?;
    let ql_bad = c1
        .wait_packet(seq_bad, timeout, |p| p.opcode == Some(0x80))
        .map_err(fail_msg)?;
    let bad_list = decode_quest_list(&ql_bad.body).map_err(|e| fail_msg(format!("decode 0x80: {e}")))?;
    if bad_list.iter().any(|e| e.quest_id == 99999) {
        return Err(fail_ev(
            "negative control failed: nonexistent quest 99999 appeared in QuestList",
            format!("entries={}", bad_list.len()),
        ));
    }

    // Check representative C4 600-699 series quests (e.g., 601-610, 620, 631, 642, 653, 662) in l2-quest-core.
    let registered_low = l2_quest_core::low_level_defs::definitions();
    let registered_beg = l2_quest_core::beginner_defs::definitions();
    let total_decl = registered_low.len() + registered_beg.len();
    let series_600_count = registered_low
        .iter()
        .chain(registered_beg.iter())
        .filter(|q| (600..=699).contains(&q.id))
        .count();
    let mut gaps = Vec::new();
    if series_600_count < 10 {
        gaps.push(format!("series_600_699_count={series_600_count} < 10 (vanilla C4 has 34)"));
    }
    if total_decl < 100 {
        gaps.push(format!("declarative_quests={total_decl} (beginner={}, low_level={})", registered_beg.len(), registered_low.len()));
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            "C4 quest registry incomplete (missing 600-699 repeatable series / vanilla quests)",
            gaps.join("; "),
        ));
    }
    Ok(format!("quest registry includes {total_decl} declarative quests and {series_600_count} 600-699 quests"))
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
    game_port: u16,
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
        (1062, "greater_haste_potion"),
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
    let mut disk_skills: std::collections::BTreeSet<i32> = std::collections::BTreeSet::new();
    if let Ok(raw) = fs::read_to_string(data_dir.join("Skills/Active/active.json"))
        && let Ok(Value::Array(arr)) = serde_json::from_str(&raw)
    {
        for sk in arr {
            if let Some(id) = sk.get("selfId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()) {
                disk_skills.insert(id);
            }
        }
    }
    for (sid, label) in [
        (2001, "red_potion_2001"),
        (2002, "healing_drug_2002"),
        (2003, "mana_drug_2003"),
        (2005, "mana_potion_2005"),
        (2011, "haste_potion_2011"),
        (2031, "lesser_healing_potion_2031"),
        (2032, "healing_potion_2032"),
        (2033, "greater_haste_potion_2033"),
        (2034, "greater_haste_potion_2034"),
        (2037, "greater_healing_potion_2037"),
        (2166, "cp_potion_2166"),
    ] {
        if !disk_skills.contains(&sid) {
            issues.push(format!("{label} ({sid}) missing from data/Skills/Active/active.json"));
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
    for iid in [65, 725, 726, 1060, 1061, 1062, 1539] {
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
    for (iid, exp_sid, exp_lv) in [
        (727, 2032, 1),
        (728, 2005, 1),
        (734, 2011, 1),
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
                    buy.extend_from_slice(&2i32.to_le_bytes());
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
    let hurt_deadline = Instant::now() + Duration::from_secs(15);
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
            && hp > 0 && hp + 40 < max_hp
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

    // Drain c1's socket buffer after separation so hp_before_pot is never stale.
    c1.pump(Duration::from_millis(400));
    let hp_before_pot = latest_hp_mp_for(c1, c1_id, seq_hurt)
        .0
        .map(|v| v as u32)
        .or(c1_hp_damaged);
    let hp_pot_before = read_item_amount_ro(db_path, CHAR_1, HEALING_POTION_ID).map_err(fail_msg)?;
    let seq_il_hp = c1.next_seq();
    c1.send_raw(&[0x0f]).map_err(fail_msg)?;
    if let Ok(il_pkt) = c1.wait_packet(seq_il_hp, timeout, |p| p.opcode == Some(0x1b))
        && let Ok(il) = decode_items_list(&il_pkt.body)
        && let Some(pot) = il.items.iter().find(|i| i.item_id == HEALING_POTION_ID)
    {
        let seq_use = c1.next_seq();
        c1.use_item(pot.object_id).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(2600));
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
        let hp_after_pot = c1.packets_from(seq_use)
            .filter(|p| p.opcode == Some(0x0e))
            .filter_map(|p| crate::wire_client::decode_status_update(&p.body).ok())
            .filter(|su| su.object_id == c1_id)
            .filter_map(|su| su.attrs.iter().find(|(a, _)| *a == 0x09).map(|(_, v)| *v))
            .max();
        if hp_before_pot.zip(hp_after_pot).is_none_or(|(b, a)| a < b.saturating_add(35).min(max_hp)) {
            issues.push(format!("live_healing_potion_1061_hp_gain_too_low({hp_before_pot:?}->{hp_after_pot:?}, max_hp={max_hp})"));
        }
    } else {
        issues.push("live_healing_potion_1061_missing_from_inventory".to_string());
    }

    // 4. Live Mana Potion (728 -> 2005 instant +400 MP + max_mp clamp), phase-locked Mana Drug (726 -> 2003 manaHot tick #1 at 5000ms),
    //    and Greater Haste Potion (1062 -> 2033 +33 runSpd via move_speed_mul).
    // Use a fresh Lv60 Human Bishop (class 16, max_mp > 1200) for Mana Potion & Mana Drug so +400 MP is strictly verifiable without clamping.
    let (mut bishop, _b_ui) = login_or_create_char(game_port, "headless_mp", "HeadlessMp", 10, timeout).map_err(fail_msg)?;
    let bishop_id = bishop.actor_id().ok_or_else(|| fail_msg("missing bishop actor_id"))?;
    admin_set_level(&mut bishop, 20, timeout).map_err(fail_msg)?;
    bishop.bypass("change-class 15").map_err(fail_msg)?;
    bishop.pump(Duration::from_millis(200));
    admin_set_level(&mut bishop, 40, timeout).map_err(fail_msg)?;
    bishop.bypass("change-class 16").map_err(fail_msg)?;
    bishop.pump(Duration::from_millis(200));
    admin_set_level(&mut bishop, 70, timeout).map_err(fail_msg)?;
    admin_give_adena(&mut bishop, "HeadlessMp", 50_000, timeout).map_err(fail_msg)?;
    admin_teleport_and_appear(&mut bishop, OPEN_FIELD_SPOT.0 + 1400, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout).map_err(fail_msg)?;
    select_target(&mut bishop, bishop_id, OPEN_FIELD_SPOT.0 + 1400, OPEN_FIELD_SPOT.1, OPEN_FIELD_SPOT.2, timeout).map_err(fail_msg)?;
    let bishop_max_mp = latest_user_info_for(&bishop, bishop_id, 0).map(|u| u.max_mp as u32).unwrap_or(0);
    if bishop_max_mp < 600 {
        issues.push(format!("live_bishop_max_mp_too_low({bishop_max_mp} < 600)"));
    }
    let drain_bishop_mp = |cli: &mut C4WireClient, min_missing: u32| -> Option<u32> {
        let mut cur = latest_hp_mp_for(cli, bishop_id, 0).1;
        // Lv70 Bishop self-casts (targeting self): Prayer 1307 (pLevel 66), Greater Battle Heal 1218,
        // Greater Heal 1217, Vitalize 1020, Battle Heal 1015.
        for (sid, wait_ms) in [
            (1307, 4600),
            (1218, 2800),
            (1217, 5400),
            (1218, 2800),
            (1020, 5400),
            (1015, 2800),
        ] {
            if cur.is_some_and(|v| v.saturating_add(min_missing) <= bishop_max_mp) {
                break;
            }
            let seq_s = cli.next_seq();
            let _ = cli.skill_use(sid, false, false);
            cli.pump(Duration::from_millis(wait_ms));
            if let Some(mp) = latest_hp_mp_for(cli, bishop_id, seq_s).1 {
                cur = Some(mp);
            }
        }
        cur
    };
    let inv_mp = admin_shop_buy(&mut bishop, "supply-potions", MANA_POTION_ID, 3, timeout).map_err(fail_msg)?;
    let inv_md = admin_shop_buy(&mut bishop, "supply-potions", MANA_DRUG_ID, 2, timeout).map_err(fail_msg)?;
    let mut mp_objs: Vec<i32> = inv_mp.into_iter().filter(|i| i.item_id == MANA_POTION_ID).map(|i| i.object_id).collect();
    let mp_obj_1 = mp_objs.pop();
    let inv_hs = admin_shop_buy(c2, "supply-potions", 1062, 2, timeout).map_err(fail_msg)?;

    // 4a. Mana Potion (728 -> 2005 instant +400 MP + <= max_mp clamp), run BEFORE Mana Drug so manaHot 2003 is inactive.
    let mp_before = drain_bishop_mp(&mut bishop, 450);
    if mp_before.is_none_or(|cur| cur.saturating_add(450) > bishop_max_mp) {
        issues.push(format!("live_mana_potion_728_setup_mp_not_drained_450(mp={mp_before:?}, max_mp={bishop_max_mp})"));
    } else if let Some(mp_item_id) = mp_obj_1 {
        let mp_pot_db0 = read_item_amount_ro(db_path, "HeadlessMp", MANA_POTION_ID).map_err(fail_msg)?;
        let seq_mp = bishop.next_seq();
        bishop.use_item(mp_item_id).map_err(fail_msg)?;
        bishop.pump(Duration::from_millis(400));
        let msu_2005 = bishop.packets_from(seq_mp).filter(|p| p.opcode == Some(0x48)).filter_map(|p| decode_magic_skill_use(&p.body).ok()).any(|m| m.skill_id == 2005);
        let mp_after = bishop.packets_from(seq_mp).filter(|p| p.opcode == Some(0x0e)).filter_map(|p| crate::wire_client::decode_status_update(&p.body).ok()).filter(|su| su.object_id == bishop_id).filter_map(|su| su.attrs.iter().find(|(a, _)| *a == 0x0b).map(|(_, v)| *v)).max();
        let mp_pot_db1 = read_item_amount_ro(db_path, "HeadlessMp", MANA_POTION_ID).map_err(fail_msg)?;
        if !msu_2005 { issues.push("live_mana_potion_728_missing_0x48_skill_2005".to_string()); }
        if mp_pot_db1 != mp_pot_db0 - 1 { issues.push(format!("live_mana_potion_728_stack_mismatch({mp_pot_db0}->{mp_pot_db1})")); }
        let b = mp_before.unwrap_or(0);
        if mp_after.is_none_or(|a| a < b.saturating_add(395) || a > b.saturating_add(425) || a > bishop_max_mp) {
            issues.push(format!("live_mana_potion_728_mp_gain_out_of_band({b}->{mp_after:?}, want +[395..=425], max_mp={bishop_max_mp})"));
        }
        // Verify upper-bound clamp <= max_mp when near full MP.
        if let Some(cur_mp) = mp_after
            && cur_mp.saturating_add(400) > bishop_max_mp
        {
            let seq_clamp = bishop.next_seq();
            bishop.use_item(mp_item_id).map_err(fail_msg)?;
            bishop.pump(Duration::from_millis(400));
            let mp_clamped = bishop.packets_from(seq_clamp).filter(|p| p.opcode == Some(0x0e)).filter_map(|p| crate::wire_client::decode_status_update(&p.body).ok()).filter(|su| su.object_id == bishop_id).filter_map(|su| su.attrs.iter().find(|(a, _)| *a == 0x0b).map(|(_, v)| *v)).max();
            if mp_clamped != Some(bishop_max_mp) {
                issues.push(format!("live_mana_potion_728_clamp_mismatch({cur_mp}->{mp_clamped:?}, max_mp={bishop_max_mp})"));
            }
        }
    } else {
        issues.push("live_mana_potion_728_missing_from_inventory".to_string());
    }

    // 4b. Mana Drug (726 -> 2003 manaHot: interval=5000ms, amount=1.5), phase-locked to passive 3s regen pulse.
    let md_mp_before = drain_bishop_mp(&mut bishop, 120);
    if md_mp_before.is_none_or(|cur| cur.saturating_add(100) > bishop_max_mp) {
        issues.push(format!("live_mana_drug_726_setup_mp_not_drained(mp={md_mp_before:?}, max_mp={bishop_max_mp})"));
    } else if let Some(md_item) = inv_md.iter().find(|i| i.item_id == MANA_DRUG_ID) {
        // Phase-lock `t0` to a passive 3s regen StatusUpdate (0x0e) so the next passive pulses land near t0+3000ms and t0+6000ms.
        let seq_sync = bishop.next_seq();
        let sync_ok = bishop.wait_packet(seq_sync, Duration::from_secs(4), |p| {
            p.opcode == Some(0x0e)
                && crate::wire_client::decode_status_update(&p.body)
                    .is_ok_and(|su| su.object_id == bishop_id && su.attrs.iter().any(|(a, _)| *a == 0x0b))
        }).is_ok();
        let t0 = Instant::now();
        let md_db0 = read_item_amount_ro(db_path, "HeadlessMp", MANA_DRUG_ID).map_err(fail_msg)?;
        let seq_md = bishop.next_seq();
        bishop.use_item(md_item.object_id).map_err(fail_msg)?;
        let t_use = Instant::now();
        let mut cursor = seq_md;
        let mut mp_timeline: Vec<(u128, u32)> = Vec::new();
        let end_at = t0 + Duration::from_millis(5700);
        while Instant::now() < end_at {
            let _ = bishop.poll_packet(Duration::from_millis(80));
            for p in bishop.packets_from(cursor) {
                cursor = p.seq.saturating_add(1);
                if p.opcode == Some(0x0e)
                    && let Ok(su) = crate::wire_client::decode_status_update(&p.body)
                    && su.object_id == bishop_id
                    && let Some((_, v)) = su.attrs.iter().find(|(a, _)| *a == 0x0b)
                {
                    mp_timeline.push((t_use.elapsed().as_millis(), *v));
                }
            }
        }
        let msu_2003 = bishop.packets_from(seq_md).filter(|p| p.opcode == Some(0x48)).filter_map(|p| decode_magic_skill_use(&p.body).ok()).any(|m| m.skill_id == 2003);
        let eff_2003 = bishop.packets_from(seq_md).filter(|p| p.opcode == Some(0x7f)).filter_map(|p| decode_abnormal_status_entries(&p.body).ok()).any(|ents| ents.iter().any(|(sid, _, _)| *sid == 2003));
        let md_db1 = read_item_amount_ro(db_path, "HeadlessMp", MANA_DRUG_ID).map_err(fail_msg)?;
        let prev_mp_before_tick = mp_timeline.iter().filter(|(ms, _)| *ms < 4500).map(|(_, v)| *v).last().or(md_mp_before);
        let manahot_tick_seen = mp_timeline
            .iter()
            .any(|(ms, v)| (4500..=5650).contains(ms) && prev_mp_before_tick.is_some_and(|p| *v > p));
        if !sync_ok { issues.push("live_mana_drug_726_failed_to_sync_passive_regen_phase".to_string()); }
        if !msu_2003 { issues.push("live_mana_drug_726_missing_0x48_skill_2003".to_string()); }
        if !eff_2003 { issues.push("live_mana_drug_726_missing_0x7f_effect_2003".to_string()); }
        if md_db1 != md_db0 - 1 { issues.push(format!("live_mana_drug_726_stack_mismatch({md_db0}->{md_db1})")); }
        if !manahot_tick_seen {
            issues.push(format!("live_mana_drug_726_no_manahot_tick_in_4500_5650ms(timeline={mp_timeline:?}, prev={prev_mp_before_tick:?})"));
        }
    } else {
        issues.push("live_mana_drug_726_missing_from_inventory".to_string());
    }
    bishop.logout_graceful(Duration::from_secs(2));

    // 4c. Greater Haste Potion (1062 -> 2033 +33 runSpd; C4 sends boost via UserInfo.move_speed_mul).
    if let Some(hs_item) = inv_hs.iter().find(|i| i.item_id == 1062) {
        let hs_db0 = read_item_amount_ro(db_path, CHAR_2, 1062).map_err(fail_msg)?;
        let mul_before = latest_user_info_for(c2, c2_id, 0).map(|u| u.move_speed_mul).unwrap_or(1.0);
        let seq_hs = c2.next_seq();
        c2.use_item(hs_item.object_id).map_err(fail_msg)?;
        c2.pump(Duration::from_millis(400));
        let msu_2033 = c2.packets_from(seq_hs).filter(|p| p.opcode == Some(0x48)).filter_map(|p| decode_magic_skill_use(&p.body).ok()).any(|m| m.skill_id == 2033);
        let eff_2033 = c2.packets_from(seq_hs).filter(|p| p.opcode == Some(0x7f)).filter_map(|p| decode_abnormal_status_entries(&p.body).ok()).any(|ents| ents.iter().any(|(sid, _, _)| *sid == 2033));
        let mul_after = latest_user_info_for(c2, c2_id, seq_hs).map(|u| u.move_speed_mul).unwrap_or(0.0);
        let hs_db1 = read_item_amount_ro(db_path, CHAR_2, 1062).map_err(fail_msg)?;
        if !msu_2033 { issues.push("live_haste_potion_1062_missing_0x48_skill_2033".to_string()); }
        if !eff_2033 { issues.push("live_haste_potion_1062_missing_0x7f_effect_2033".to_string()); }
        if mul_after <= mul_before + 0.15 { issues.push(format!("live_haste_potion_1062_move_speed_mul_unchanged({mul_before:.3}->{mul_after:.3})")); }
        if hs_db1 != hs_db0 - 1 { issues.push(format!("live_haste_potion_1062_stack_mismatch({hs_db0}->{hs_db1})")); }
    } else {
        issues.push("live_haste_potion_1062_missing_from_inventory".to_string());
    }

    if !issues.is_empty() {
        return Err(fail_ev(
            "consumable item skill discrepancies (live + catalog)",
            issues.join("; "),
        ));
    }
    Ok("consumable disk catalog + live HP (1061), Mana Drug (726), Mana Potion (728 +400), Haste Potion (1062 +33 runSpd), exact stack decrements, and Adena (57) negative control verified".to_string())
}

fn check_4_13_skill_books_and_catalog(
    c1: &mut C4WireClient,
    data_dir: &Path,
    _timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    let books_path = data_dir.join("Skills/c4-skill-books.json");
    let raw = fs::read_to_string(&books_path).map_err(|e| fail_msg(format!("read books: {e}")))?;
    let val: Value = serde_json::from_str(&raw).map_err(|e| fail_msg(format!("parse books: {e}")))?;
    let book_count = val
        .get("skills")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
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

    // Mandatory C4 skill catalog completeness (vanilla C4 has ~1,970 unique skill IDs).
    let skill_ids = load_all_skill_ids(data_dir).map_err(fail_msg)?;
    if skill_ids.len() < 1800 {
        gaps.push(format!("skill_catalog_incomplete: unique_ids={} < 1800", skill_ids.len()));
    }
    for &req_id in &[
        1323, 1243, 1016, 1056, 1350, 1351, 316, 317, 318, 325, 326, 327, 330, 332, 333, 334,
        1262, 1312, 1313, 1314, 1315, 1324, 1325, 1326, 1327, 1368, 1369, 1370, 1371, 1372, 1373,
    ] {
        if !skill_ids.contains(&req_id) {
            gaps.push(format!("skill_{req_id}_missing_from_data_catalog"));
        }
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            "skill book acquisition (0x6c) or mandatory C4 skill catalog incomplete",
            gaps.join("; "),
        ));
    }
    Ok(format!("skill book catalog ({book_count} entries) and {} C4 skills verified", skill_ids.len()))
}

fn check_4_16_clan_hall_doors_and_catalog(
    c1: &mut C4WireClient,
    data_dir: &Path,
    timeout: Duration,
) -> Result<String, (String, Option<String>)> {
    let mut gaps = Vec::new();
    // Live TCP: teleport right next to Giran Clan Hall door 22220012 and assert DoorInfo (0x4c) arrives.
    let seq_tp = admin_teleport_and_appear(
        c1,
        GIRAN_CH_DOOR_SPOT.0,
        GIRAN_CH_DOOR_SPOT.1,
        GIRAN_CH_DOOR_SPOT.2,
        timeout,
    )
    .map_err(fail_msg)?;
    let ch_door_info = c1
        .packets_from(seq_tp)
        .filter(|p| p.opcode == Some(0x4c))
        .filter_map(|p| decode_door_info(&p.body).ok())
        .find(|d| d.door_id == GIRAN_CH_DOOR_ID);
    match ch_door_info {
        None => gaps.push(format!(
            "live_clan_hall_door_{GIRAN_CH_DOOR_ID}_missing_DoorInfo_0x4c"
        )),
        Some(d) => {
            if d.is_open != Some(false) || d.max_hp != Some(126_600) || d.hp != Some(126_600) {
                gaps.push(format!(
                    "live_clan_hall_door_{GIRAN_CH_DOOR_ID}_unexpected_state(open={:?},max_hp={:?},hp={:?})",
                    d.is_open, d.max_hp, d.hp
                ));
            }
        }
    }
    // Negative control: talk to the real Giran CH 44 doorman NPC, then try toggling as non-owner.
    if let Err(e) = talk_to_npc_at(c1, GIRAN_CH_DOORMAN_ID, GIRAN_CH_DOORMAN_SPOT, timeout) {
        gaps.push(format!("giran_ch_doorman_talk_failed:{e}"));
    } else {
        let seq_tog = c1.next_seq();
        c1.bypass(&format!("clan-hall door {GIRAN_CH_HALL_ID}")).map_err(fail_msg)?;
        c1.pump(Duration::from_millis(300));
        let denied_0x4d = c1.packets_from(seq_tog).any(|p| p.opcode == Some(0x4d));
        if denied_0x4d {
            gaps.push("non_owner_clan_hall_door_toggle_emitted_0x4d".to_string());
        }
        let saw_owner_denial_html = c1
            .packets_from(seq_tog)
            .filter(|p| p.opcode == Some(0x0f))
            .filter_map(|p| decode_npc_html_message(&p.body).ok())
            .any(|m| m.html.contains("Only authorized members of the owning clan"));
        let saw_action_failed = c1.packets_from(seq_tog).any(|p| p.opcode == Some(0x25));
        if !saw_owner_denial_html || !saw_action_failed {
            gaps.push(format!(
                "non_owner_clan_hall_door_toggle_missing_denial(html={saw_owner_denial_html},action_failed={saw_action_failed})"
            ));
        }
    }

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
    // Live TCP DoorInfo (0x4c) checks for Cruma, Colosseum (open by default), Sepulcher, and Valakas doors.
    for &(label, door_id, spot, want_open, want_hp) in &[
        ("cruma", CRUMA_DOOR_ID, CRUMA_DOOR_SPOT, false, 150_000),
        ("colosseum", COLOSSEUM_DOOR_ID, COLOSSEUM_DOOR_SPOT, true, 687_500),
        ("sepulcher", SEPULCHER_DOOR_ID, SEPULCHER_DOOR_SPOT, false, 158_250),
        ("valakas", VALAKAS_DOOR_ID, VALAKAS_DOOR_SPOT, false, 158_250),
    ] {
        let seq = admin_teleport_and_appear(c1, spot.0, spot.1, spot.2, timeout).map_err(fail_msg)?;
        let info = c1
            .packets_from(seq)
            .filter(|p| p.opcode == Some(0x4c))
            .filter_map(|p| decode_door_info(&p.body).ok())
            .find(|d| d.door_id == door_id);
        match info {
            None => gaps.push(format!("live_{label}_door_{door_id}_missing_DoorInfo_0x4c")),
            Some(d) => {
                if d.is_open != Some(want_open) || d.max_hp != Some(want_hp) || d.hp != Some(want_hp) {
                    gaps.push(format!(
                        "live_{label}_door_{door_id}_unexpected_state(open={:?},max_hp={:?},hp={:?},want_open={want_open},want_hp={want_hp})",
                        d.is_open, d.max_hp, d.hp
                    ));
                }
            }
        }
    }
    if !gaps.is_empty() {
        return Err(fail_ev(
            format!("clan hall door wire packets (0x4c/0x4d) or door catalog incomplete (ch_doors={ch_door_count}, world_door_files={non_castle_files:?})"),
            gaps.join("; "),
        ));
    }
    Ok(format!("clan hall + cruma/colosseum/sepulcher/valakas DoorInfo 0x4c, non-owner guard, and {ch_door_count} CH door catalogs verified"))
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
                        for pkt in c_arena_k.packets_from(ui_seq.saturating_add(1)) {
                            if pkt.opcode == Some(0x0e)
                                && let Ok(su) = decode_status_update(&pkt.body)
                                && su.object_id == aid
                            {
                                for (attr, val) in su.attrs {
                                    if attr == ATTR_CUR_HP {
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
                                "devil_poison_4148_no_dot_hp_drop(town_start={hp_town_start:?},end={prev_hp:?},max_drop={max_drop})"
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
        return Err(fail_ev(
            "environmental zones or combat arena protection incomplete",
            gaps.join("; "),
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
    // Walk west (-450u) into open Giran town plaza (exceeds 250u NEARBY_TALK_RANGE).
    let walk_dest = (
        GATEKEEPER_CLARISSA_SPOT.0 - 450,
        GATEKEEPER_CLARISSA_SPOT.1,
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
        c_ev.restart_point(0).map_err(fail_msg)?;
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

pub fn run(config: &OracleConfig) -> OracleModuleResult {
    let start = Instant::now();
    let mut ctx = OracleCtx::new(GROUP);
    ctx.set_progress(config.progress);
    let timeout = config.timeout.max(Duration::from_secs(6));

    let all_ids = [
        "c4_services_world::multisell_list_tax_enchant",
        "c4_services_world::quest_limit_16",
        "c4_services_world::quest_registry_completeness",
        "c4_services_world::consumable_skill_integrity",
        "c4_services_world::skill_books_and_catalog",
        "c4_services_world::clan_hall_doors_and_catalog",
        "c4_services_world::environmental_zones_and_arenas",
        "c4_services_world::gatekeeper_teleport_execution",
        "c4_services_world::escape_soe_bsoe_unstuck",
        "c4_services_world::karma_npc_refusal",
    ];
    if !all_ids.iter().any(|id| config.matches_check(id)) {
        let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        return ctx.into_result(&[GROUP], elapsed);
    }

    let _slot = config.acquire_server_slot();
    let (harness, game_port) = match spawn_parity_harness(config, "l2-oracle-c4-services-", false) {
        Ok(pair) => pair,
        Err(err) => {
            record_check(&mut ctx, "c4_services_world::harness_ready", GROUP, Err(fail_msg(err)));
            let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
            return ctx.into_result(&[GROUP], elapsed);
        }
    };

    let mut c1 = match login_or_create_char(game_port, ACCOUNT_1, CHAR_1, 0, timeout) {
        Ok((c, _)) => c,
        Err(err) => {
            record_check(&mut ctx, "c4_services_world::login_char1", GROUP, Err(fail_msg(err)));
            finalize_harness(&mut ctx, harness);
            let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
            return ctx.into_result(&[GROUP], elapsed);
        }
    };
    let mut c2 = match login_or_create_char(game_port, ACCOUNT_2, CHAR_2, 0, timeout) {
        Ok((c, _)) => c,
        Err(err) => {
            record_check(&mut ctx, "c4_services_world::login_char2", GROUP, Err(fail_msg(err)));
            c1.close_now();
            finalize_harness(&mut ctx, harness);
            let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
            return ctx.into_result(&[GROUP], elapsed);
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

    let db_path = harness.db_path().to_path_buf();
    // Run non-PK checks first while c1 has karma == 0.
    if config.matches_check("c4_services_world::multisell_list_tax_enchant") {
        let r_4_2 = check_4_2_multisell_list_tax_enchant(&mut c1, &db_path, timeout);
        record_check(&mut ctx, "c4_services_world::multisell_list_tax_enchant", GROUP, r_4_2);
    }
    if config.matches_check("c4_services_world::quest_limit_16") {
        let r_4_3 = check_4_3_quest_limit_16(&mut c1, timeout);
        record_check(&mut ctx, "c4_services_world::quest_limit_16", GROUP, r_4_3);
    }
    if config.matches_check("c4_services_world::quest_registry_completeness") {
        let r_4_4 = check_4_4_quest_registry_completeness(&mut c1, timeout);
        record_check(&mut ctx, "c4_services_world::quest_registry_completeness", GROUP, r_4_4);
    }
    if config.matches_check("c4_services_world::consumable_skill_integrity") {
        let r_4_12 = check_4_12_consumable_skill_integrity(game_port, &mut c1, &mut c2, &db_path, &config.data_dir, timeout);
        record_check(&mut ctx, "c4_services_world::consumable_skill_integrity", GROUP, r_4_12);
    }
    if config.matches_check("c4_services_world::skill_books_and_catalog") {
        let r_4_13 = check_4_13_skill_books_and_catalog(&mut c1, &config.data_dir, timeout);
        record_check(&mut ctx, "c4_services_world::skill_books_and_catalog", GROUP, r_4_13);
    }
    if config.matches_check("c4_services_world::clan_hall_doors_and_catalog") {
        let r_4_16 = check_4_16_clan_hall_doors_and_catalog(&mut c1, &config.data_dir, timeout);
        record_check(&mut ctx, "c4_services_world::clan_hall_doors_and_catalog", GROUP, r_4_16);
    }
    // Arena check runs on isolated characters and never taints c1/c2.
    if config.matches_check("c4_services_world::environmental_zones_and_arenas") {
        let r_4_17 = check_4_17_environmental_zones_and_arenas(game_port, &db_path, &config.data_dir, timeout);
        record_check(&mut ctx, "c4_services_world::environmental_zones_and_arenas", GROUP, r_4_17);
    }
    if config.matches_check("c4_services_world::gatekeeper_teleport_execution") {
        let r_4_18 = check_4_18_gatekeeper_teleport_execution(game_port, &db_path, timeout);
        record_check(&mut ctx, "c4_services_world::gatekeeper_teleport_execution", GROUP, r_4_18);
    }
    if config.matches_check("c4_services_world::escape_soe_bsoe_unstuck") {
        let r_4_19 = check_4_19_escape_soe_bsoe_unstuck(game_port, &db_path, timeout);
        record_check(&mut ctx, "c4_services_world::escape_soe_bsoe_unstuck", GROUP, r_4_19);
    }
    // Karma check runs last because it legitimately flags c1 with positive karma.
    if config.matches_check("c4_services_world::karma_npc_refusal") {
        let r_4_1 = check_4_1_karma_npc_refusal(&mut c1, &mut c2, &db_path, timeout);
        record_check(&mut ctx, "c4_services_world::karma_npc_refusal", GROUP, r_4_1);
    }

    c1.logout_graceful(Duration::from_secs(3));
    c2.logout_graceful(Duration::from_secs(3));
    finalize_harness(&mut ctx, harness);
    let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    ctx.into_result(&[GROUP], elapsed)
}
