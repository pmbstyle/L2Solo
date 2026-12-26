//! Clean-room live-TCP exhaustive doors & areas sweep oracle
//! (`exhaustive_sweeps::sweep_doors_areas`).
//!
//! Boots a fresh isolated 0-bot `l2-server`, connects `C4WireClient` sessions over live TCP
//! (zero SQL seeding), and verifies:
//! - Town/Clan Hall doors (Giran CH 44 door `22_220_012`: `DoorInfo 0x4c`, non-owner door refusal HTML + `0x25`)
//! - Castle doors (Gludio outer door `19_210_001`: `DoorInfo 0x4c`, non-owner chamberlain
//!   refusal, unseeded clan + `admin-castle-owner 1` -> live open & close via Chamberlain
//!   `12_252` broadcasting `DoorStatusUpdate 0x4d` to nearby viewer & AOI `DoorInfo 0x4c`)
//! - Dungeon doors (Garden of Eva `22_250_001`, Cruma `20_210_001`, Colosseum `24_190_001`,
//!   Four Sepulchers `25_150_001`, Valakas `24_210_004` `DoorInfo 0x4c` state & max_hp)
//! - Movement & zone transitions across all 6 C4 zone families:
//!   - Peace zone (Giran Town blocks PvP attack vs non-peace field allows PvP damage)
//!   - Water zone (`15024`: dry-land negative control -> submerged `SetupGauge 0x6d` color=2
//!     60s + underwater movement -> exit cancels `SetupGauge 0x6d` to 0)
//!   - Swamp zone (Sea of Spores run speed ~0.5x -> restores on exit to town)
//!   - Poison zone (Sea of Spores skill `4070` lv 1 in `0x7f` & `p_atk_spd` reduction)
//!   - Damage zone (`godad_fire_zone3` periodic HP loss in `0x0e` -> stops on exit to town)
//!   - Mother Tree zone (Human race negative control vs Elven race enter sysmsg `114` & leave)

use std::time::{Duration, Instant};

use crate::oracles::parity_helpers::{
    admin_give_adena, admin_set_level, admin_teleport_and_appear, fail_ev, fail_msg,
    latest_actor_hp, latest_user_info_for, login_or_create_char, open_admin_panel, record_check,
    spawn_parity_harness, stop_auto_attack, talk_to_npc_at, ATTR_CUR_HP,
};
use crate::oracles::{OracleConfig, OracleCtx};
use crate::smokes::select_target;
use crate::wire_client::{
    decode_abnormal_status_entries, decode_attack_packet, decode_delete_object_id, decode_door_info,
    decode_door_status_update, decode_npc_html_message, decode_speak, decode_status_update,
    decode_system_message, C4WireClient, UserInfoPacket,
};

pub(crate) const CHECK_ID: &str = "exhaustive_sweeps::sweep_doors_areas";
pub(crate) const GROUP: &str = "exhaustive_sweeps";

const GIRAN_TOWN_SPOT: (i32, i32, i32) = (83_400, 147_943, -3_404);
const FIELD_PVP_SPOT: (i32, i32, i32) = (80_000, 140_000, -3_500);

// Town / Clan Hall door (Giran CH 44)
const GIRAN_CH_DOOR_ID: i32 = 22_220_012;
const GIRAN_CH_DOOR_SPOT: (i32, i32, i32) = (83_618, 145_382, -3_360);
const GIRAN_CH_DOORMAN_ID: i32 = 8448;
const GIRAN_CH_DOORMAN_SPOT: (i32, i32, i32) = (83_680, 145_456, -3_400);

// Castle door & Chamberlain (Gludio Castle)
const GRAND_MASTER_BITZ_ID: i32 = 7026;
const GRAND_MASTER_BITZ_SPOT: (i32, i32, i32) = (-83_326, 242_964, -3_718);
const GLUDIO_CHAMBERLAIN_ID: i32 = 12_252;
const GLUDIO_CHAMBERLAIN_SPOT: (i32, i32, i32) = (-18_184, 108_816, -2_480);
const GLUDIO_OUTER_DOOR_ID: i32 = 19_210_001;
const GLUDIO_OUTER_DOOR_SPOT: (i32, i32, i32) = (-18_416, 113_065, -2_787);

// Dungeon doors
const GOE_DOOR_ID: i32 = 22_250_001;
const GOE_DOOR_SPOT: (i32, i32, i32) = (86_226, 247_063, -8_584);
const CRUMA_DOOR_ID: i32 = 20_210_001;
const CRUMA_DOOR_SPOT: (i32, i32, i32) = (17_624, 112_427, -6_456);
const COLOSSEUM_DOOR_ID: i32 = 24_190_001;
const COLOSSEUM_DOOR_SPOT: (i32, i32, i32) = (147_086, 46_721, -3_289);
const SEPULCHER_DOOR_ID: i32 = 25_150_001;
const SEPULCHER_DOOR_SPOT: (i32, i32, i32) = (179_516, -88_988, -7_068);
const VALAKAS_DOOR_ID: i32 = 24_210_004;
const VALAKAS_DOOR_SPOT: (i32, i32, i32) = (190_918, -115_529, -1_529);

// Environmental zones
const BREATH_GAUGE_COLOR: i32 = 2;
const WATER_15024_SUBMERGED: (i32, i32, i32) = (-55_683, 79_105, -4_199);
const WATER_15024_SWIM_TO: (i32, i32, i32) = (-55_650, 79_120, -4_199);
const WATER_15024_DRY_ABOVE: (i32, i32, i32) = (-55_683, 79_105, -2_500);
const SWAMP_POISON_SPOT: (i32, i32, i32) = (43_817, 17_329, -4_293);
const DAMAGE_ZONE_SPOT: (i32, i32, i32) = (172_328, -115_430, -4_378);
const MOTHER_TREE_SPOT: (i32, i32, i32) = (45_366, 49_529, -3_021);
const ELVEN_FIGHTER_CLASS_ID: i32 = 18;

fn decode_setup_gauge(body: &[u8]) -> Option<(i32, i32, i32)> {
    if body.len() < 13 || body[0] != 0x6d {
        return None;
    }
    let color = i32::from_le_bytes([body[1], body[2], body[3], body[4]]);
    let cur = i32::from_le_bytes([body[5], body[6], body[7], body[8]]);
    let max = i32::from_le_bytes([body[9], body[10], body[11], body[12]]);
    Some((color, cur, max))
}

fn send_bypass_html(c: &mut C4WireClient, cmd: &str, timeout: Duration) -> Result<String, String> {
    let seq = c.next_seq();
    c.bypass(cmd)?;
    let pkt = c
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!("bypass {cmd} missing NpcHtmlMessage 0x0f: {e}"))?;
    let html = decode_npc_html_message(&pkt.body).map_err(|e| format!("decode 0x0f: {e}"))?;
    Ok(html.html)
}

#[allow(clippy::cast_possible_truncation)]
fn eff_run_spd(ui: &UserInfoPacket) -> i32 {
    (f64::from(ui.run_spd) * ui.move_speed_mul).round() as i32
}

fn run_doors_sweep(game_port: u16, timeout: Duration) -> Result<String, String> {
    let (mut owner, _) = login_or_create_char(game_port, "sw_dr_own", "SwDrOwn", 0, timeout)?;
    let (mut viewer, _) = login_or_create_char(game_port, "sw_dr_vw", "SwDrVw", 0, timeout)?;
    let res = (|| -> Result<String, String> {
        // 1. Town/Clan Hall door: Giran CH 44 DoorInfo (0x4c) closed + non-owner toggle refused.
        let seq_ch = admin_teleport_and_appear(
            &mut viewer,
            GIRAN_CH_DOOR_SPOT.0,
            GIRAN_CH_DOOR_SPOT.1,
            GIRAN_CH_DOOR_SPOT.2,
            timeout,
        )?;
        let ch_info = viewer
            .packets_from(seq_ch)
            .filter(|p| p.opcode == Some(0x4c))
            .filter_map(|p| decode_door_info(&p.body).ok())
            .find(|d| d.door_id == GIRAN_CH_DOOR_ID)
            .ok_or("Giran CH door 22220012 missing DoorInfo (0x4c)")?;
        if ch_info.is_open != Some(false) || ch_info.max_hp != Some(126_600) {
            return Err(format!("Giran CH door unexpected state: {ch_info:?}"));
        }
        talk_to_npc_at(&mut viewer, GIRAN_CH_DOORMAN_ID, GIRAN_CH_DOORMAN_SPOT, timeout)?;
        let seq_ch_neg = viewer.next_seq();
        viewer.bypass("clan-hall door 44")?;
        viewer
            .wait_packet(seq_ch_neg, timeout, |p| {
                p.opcode == Some(0x0f)
                    && decode_npc_html_message(&p.body)
                        .is_ok_and(|m| m.html.contains("Only authorized members of the owning clan"))
            })
            .map_err(|e| format!("non-owner Giran CH door 22220012 missing refusal HTML (0x0f): {e}"))?;
        viewer
            .wait_packet(seq_ch_neg, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("non-owner Giran CH door 22220012 missing ActionFailed (0x25): {e}"))?;
        let bad_ch_open = viewer.packets_from(seq_ch_neg).any(|p| {
            p.opcode == Some(0x4d)
                && decode_door_status_update(&p.body)
                    .is_ok_and(|ds| ds.door_id == GIRAN_CH_DOOR_ID && ds.is_open)
        });
        if bad_ch_open {
            return Err("non-owner wrongly opened Giran CH door 22220012".to_string());
        }

        // 2. Dungeon doors: Garden of Eva, Cruma, Colosseum, Four Sepulchers, Valakas DoorInfo (0x4c).
        let dungeon_targets: [(&str, i32, (i32, i32, i32), Option<bool>); 5] = [
            ("garden_of_eva", GOE_DOOR_ID, GOE_DOOR_SPOT, None),
            ("cruma", CRUMA_DOOR_ID, CRUMA_DOOR_SPOT, Some(false)),
            ("colosseum", COLOSSEUM_DOOR_ID, COLOSSEUM_DOOR_SPOT, Some(true)),
            ("sepulcher", SEPULCHER_DOOR_ID, SEPULCHER_DOOR_SPOT, Some(false)),
            ("valakas", VALAKAS_DOOR_ID, VALAKAS_DOOR_SPOT, Some(false)),
        ];
        for (label, door_id, spot, want_open) in dungeon_targets {
            let seq = admin_teleport_and_appear(&mut viewer, spot.0, spot.1, spot.2, timeout)?;
            let info = viewer
                .packets_from(seq)
                .filter(|p| p.opcode == Some(0x4c))
                .filter_map(|p| decode_door_info(&p.body).ok())
                .find(|d| d.door_id == door_id)
                .ok_or_else(|| format!("dungeon {label} door {door_id} missing DoorInfo (0x4c)"))?;
            if info.max_hp.unwrap_or(0) <= 0 {
                return Err(format!("dungeon {label} door {door_id} invalid max_hp: {info:?}"));
            }
            if let Some(expected_open) = want_open
                && info.is_open != Some(expected_open)
            {
                return Err(format!(
                    "dungeon {label} door {door_id} expected open={expected_open}, got {info:?}"
                ));
            }
        }

        // 3. Castle doors (Gludio outer door 19210001): initial closed DoorInfo (0x4c),
        // non-owner chamberlain refusal, then owner open -> DoorStatusUpdate (0x4d open=true)
        // + AOI DoorInfo (0x4c open=true) -> owner close -> DoorStatusUpdate (0x4d open=false).
        let seq_gl = admin_teleport_and_appear(
            &mut viewer,
            GLUDIO_OUTER_DOOR_SPOT.0,
            GLUDIO_OUTER_DOOR_SPOT.1,
            GLUDIO_OUTER_DOOR_SPOT.2,
            timeout,
        )?;
        let gl_info = viewer
            .packets_from(seq_gl)
            .filter(|p| p.opcode == Some(0x4c))
            .filter_map(|p| decode_door_info(&p.body).ok())
            .find(|d| d.door_id == GLUDIO_OUTER_DOOR_ID)
            .ok_or("Gludio outer door 19210001 missing DoorInfo (0x4c)")?;
        let gl_oid = gl_info.object_id;
        if gl_info.is_open != Some(false) || gl_info.max_hp.unwrap_or(0) <= 0 {
            return Err(format!("Gludio outer door initial state unexpected: {gl_info:?}"));
        }

        // Negative control: non-owner cannot open Gludio Castle doors via Chamberlain (12252).
        talk_to_npc_at(&mut owner, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout)?;
        let seq_neg_own = owner.next_seq();
        let seq_neg_vw = viewer.next_seq();
        owner.bypass("castle-chamberlain door open all")?;
        owner
            .wait_packet(seq_neg_own, timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("non-owner chamberlain door open missing ActionFailed 0x25: {e}"))?;
        viewer.pump(Duration::from_millis(250));
        if viewer.packets_from(seq_neg_vw).any(|p| {
            p.opcode == Some(0x4d)
                && decode_door_status_update(&p.body)
                    .is_ok_and(|ds| ds.door_id == GLUDIO_OUTER_DOOR_ID && ds.is_open)
        }) {
            return Err("non-owner chamberlain open wrongly emitted open 0x4d to viewer".to_string());
        }

        // Positive control: create clan at Grand Master Bitz (7026), assign Gludio Castle via .admin,
        // open & close all castle doors via Chamberlain (12252), verifying viewer 0x4d + AOI 0x4c!
        admin_set_level(&mut owner, 20, timeout)?;
        admin_give_adena(&mut owner, "SwDrOwn", 1_000_000, timeout)?;
        talk_to_npc_at(&mut owner, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT, timeout)?;
        let _ = send_bypass_html(&mut owner, "clan create SweepDoorClan", timeout)?;
        open_admin_panel(&mut owner, timeout)?;
        let seq_co = owner.next_seq();
        owner.bypass("admin-castle-owner 1")?;
        owner
            .wait_packet(seq_co, timeout, |p| p.opcode == Some(0x4a) || p.opcode == Some(0x0f))
            .map_err(|e| format!("admin-castle-owner 1 reply missing: {e}"))?;
        owner.pump(Duration::from_millis(150));

        talk_to_npc_at(&mut owner, GLUDIO_CHAMBERLAIN_ID, GLUDIO_CHAMBERLAIN_SPOT, timeout)?;
        let seq_open_vw = viewer.next_seq();
        let open_html = send_bypass_html(&mut owner, "castle-chamberlain door open all", timeout)?;
        if !open_html.contains("Updated ") {
            return Err(format!("owner chamberlain door open unexpected HTML: {open_html}"));
        }
        let ds_open_pkt = viewer
            .wait_packet(seq_open_vw, timeout, |p| {
                p.opcode == Some(0x4d)
                    && decode_door_status_update(&p.body)
                        .is_ok_and(|ds| ds.door_id == GLUDIO_OUTER_DOOR_ID && ds.is_open)
            })
            .map_err(|e| format!("viewer missing DoorStatusUpdate (0x4d open=true): {e}"))?;
        let ds_open = decode_door_status_update(&ds_open_pkt.body)
            .map_err(|e| format!("decode 0x4d open: {e}"))?;
        if ds_open.object_id != gl_oid || !ds_open.is_open {
            return Err(format!("open DoorStatusUpdate mismatch: {ds_open:?}"));
        }

        // Leave & re-enter AOI to confirm DoorInfo (0x4c) reflects open=true.
        let seq_leave = admin_teleport_and_appear(
            &mut viewer,
            GIRAN_TOWN_SPOT.0,
            GIRAN_TOWN_SPOT.1,
            GIRAN_TOWN_SPOT.2,
            timeout,
        )?;
        viewer
            .wait_packet(seq_leave, timeout, |p| {
                decode_delete_object_id(&p.body).ok() == Some(gl_oid)
            })
            .map_err(|e| format!("viewer leaving Gludio AOI missing DeleteObject: {e}"))?;
        let seq_reenter = admin_teleport_and_appear(
            &mut viewer,
            GLUDIO_OUTER_DOOR_SPOT.0,
            GLUDIO_OUTER_DOOR_SPOT.1,
            GLUDIO_OUTER_DOOR_SPOT.2,
            timeout,
        )?;
        let re_open = viewer
            .packets_from(seq_reenter)
            .filter(|p| p.opcode == Some(0x4c))
            .filter_map(|p| decode_door_info(&p.body).ok())
            .find(|d| d.door_id == GLUDIO_OUTER_DOOR_ID)
            .ok_or("viewer AOI re-entry missing open DoorInfo (0x4c)")?;
        if re_open.is_open != Some(true) {
            return Err(format!("AOI re-entry expected open=true, got {re_open:?}"));
        }

        // Owner closes castle doors -> viewer receives DoorStatusUpdate (0x4d open=false).
        let seq_close_vw = viewer.next_seq();
        let close_html = send_bypass_html(&mut owner, "castle-chamberlain door close all", timeout)?;
        if !close_html.contains("Updated ") {
            return Err(format!("owner chamberlain door close unexpected HTML: {close_html}"));
        }
        viewer
            .wait_packet(seq_close_vw, timeout, |p| {
                p.opcode == Some(0x4d)
                    && decode_door_status_update(&p.body)
                        .is_ok_and(|ds| ds.door_id == GLUDIO_OUTER_DOOR_ID && !ds.is_open)
            })
            .map_err(|e| format!("viewer missing DoorStatusUpdate (0x4d open=false): {e}"))?;

        Ok("doors(town_ch=0x4c+neg,dungeons=5x0x4c,castle_gludio=open+aoi_0x4c+close_0x4d)".to_string())
    })();
    owner.logout_graceful(Duration::from_secs(2));
    viewer.logout_graceful(Duration::from_secs(2));
    res
}

fn run_zones_sweep(game_port: u16, timeout: Duration) -> Result<String, String> {
    let (mut c_hum, _) = login_or_create_char(game_port, "sw_zn_hum", "SwZnHum", 0, timeout)?;
    let (mut c_tgt, _) = login_or_create_char(game_port, "sw_zn_tgt", "SwZnTgt", 0, timeout)?;
    let (mut c_elf, _) =
        login_or_create_char(game_port, "sw_zn_elf", "SwZnElf", ELVEN_FIGHTER_CLASS_ID, timeout)?;
    let res = (|| -> Result<String, String> {
        let hum_id = c_hum.actor_id().ok_or("missing human actor_id")?;
        let tgt_id = c_tgt.actor_id().ok_or("missing target actor_id")?;
        admin_set_level(&mut c_hum, 30, timeout)?;
        admin_set_level(&mut c_elf, 30, timeout)?;

        // 1. Peace Zone (Giran Town) negative control vs Non-Peace Field positive control.
        admin_teleport_and_appear(&mut c_hum, GIRAN_TOWN_SPOT.0, GIRAN_TOWN_SPOT.1, GIRAN_TOWN_SPOT.2, timeout)?;
        admin_teleport_and_appear(&mut c_tgt, GIRAN_TOWN_SPOT.0 + 40, GIRAN_TOWN_SPOT.1, GIRAN_TOWN_SPOT.2, timeout)?;
        c_hum.pump(Duration::from_millis(200));
        select_target(&mut c_hum, tgt_id, GIRAN_TOWN_SPOT.0 + 40, GIRAN_TOWN_SPOT.1, GIRAN_TOWN_SPOT.2, timeout)?;
        let hp_peace_before = latest_actor_hp(&c_tgt, tgt_id, 0).ok_or("missing peace target HP")?;
        let seq_peace = c_hum.next_seq();
        c_hum.attack(tgt_id, GIRAN_TOWN_SPOT.0, GIRAN_TOWN_SPOT.1, GIRAN_TOWN_SPOT.2, true)?;
        c_hum
            .wait_packet(seq_peace, timeout, |p| {
                p.opcode == Some(0x4a)
                    && decode_speak(&p.body)
                        .is_ok_and(|s| s.text.to_ascii_lowercase().contains("peace zone"))
            })
            .map_err(|e| format!("attack inside Giran peace zone missing peace refusal Speak (0x4a): {e}"))?;
        c_tgt.pump(Duration::from_millis(350));
        if c_hum.packets_from(seq_peace).any(|p| p.opcode == Some(0x05)) {
            return Err("peace zone wrongly emitted Attack (0x05) packet".to_string());
        }
        let hp_peace_after = latest_actor_hp(&c_tgt, tgt_id, 0).unwrap_or(hp_peace_before);
        if hp_peace_after < hp_peace_before {
            return Err(format!(
                "peace zone allowed HP damage ({hp_peace_before} -> {hp_peace_after})"
            ));
        }

        // Positive control: outside peace zone (open field), forced attack emits Attack (0x05)
        // and deals PvP CP/HP damage.
        admin_teleport_and_appear(&mut c_hum, FIELD_PVP_SPOT.0, FIELD_PVP_SPOT.1, FIELD_PVP_SPOT.2, timeout)?;
        let seq_tgt_tp = admin_teleport_and_appear(&mut c_tgt, FIELD_PVP_SPOT.0 + 35, FIELD_PVP_SPOT.1, FIELD_PVP_SPOT.2, timeout)?;
        c_hum.pump(Duration::from_millis(200));
        select_target(&mut c_hum, tgt_id, FIELD_PVP_SPOT.0 + 35, FIELD_PVP_SPOT.1, FIELD_PVP_SPOT.2, timeout)?;
        let tgt_ui_before = latest_user_info_for(&c_tgt, tgt_id, seq_tgt_tp)
            .or_else(|| latest_user_info_for(&c_tgt, tgt_id, 0))
            .ok_or("missing field target UserInfo")?;
        let hp_fld_before = u32::try_from(tgt_ui_before.hp.max(0)).unwrap_or(0);
        let cp_fld_before = u32::try_from(tgt_ui_before.cp.max(0)).unwrap_or(0);
        let seq_atk = c_hum.next_seq();
        let seq_tgt_hit = c_tgt.next_seq();
        let mut last_send = Instant::now() - Duration::from_secs(2);
        let mut saw_attack_dmg: i32 = 0;
        let mut cp_or_hp_dropped = false;
        let dmg_deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < dmg_deadline {
            if last_send.elapsed() >= Duration::from_millis(1600) {
                c_hum.attack(tgt_id, FIELD_PVP_SPOT.0 + 35, FIELD_PVP_SPOT.1, FIELD_PVP_SPOT.2, true)?;
                last_send = Instant::now();
            }
            c_tgt.pump(Duration::from_millis(200));
            c_hum.pump(Duration::from_millis(120));
            for p in c_hum.packets_from(seq_atk) {
                if p.opcode == Some(0x05)
                    && let Ok(atk) = decode_attack_packet(&p.body)
                    && atk.attacker_id == hum_id
                    && let Some(&(_, dmg, _)) = atk.hits.iter().find(|&&(tid, d, _)| tid == tgt_id && d > 0)
                {
                    saw_attack_dmg = dmg;
                }
            }
            let mut max_seen_cp = cp_fld_before;
            let mut max_seen_hp = hp_fld_before;
            for p in c_tgt.packets_from(seq_tgt_hit) {
                if p.opcode == Some(0x0e)
                    && let Ok(su) = decode_status_update(&p.body)
                    && su.object_id == tgt_id
                {
                    for (attr, val) in su.attrs {
                        if attr == ATTR_CUR_HP {
                            if val < max_seen_hp {
                                cp_or_hp_dropped = true;
                            } else if val > max_seen_hp {
                                max_seen_hp = val;
                            }
                        } else if attr == 33 {
                            if val < max_seen_cp {
                                cp_or_hp_dropped = true;
                            } else if val > max_seen_cp {
                                max_seen_cp = val;
                            }
                        }
                    }
                }
            }
            if saw_attack_dmg > 0 && cp_or_hp_dropped {
                break;
            }
        }
        let _ = stop_auto_attack(&mut c_hum, FIELD_PVP_SPOT);
        if saw_attack_dmg <= 0 || !cp_or_hp_dropped {
            let hum_ops: Vec<String> = c_hum
                .packets_from(seq_atk)
                .map(|p| {
                    if p.opcode == Some(0x4a) {
                        format!("0x4a({:?})", decode_speak(&p.body).ok().map(|s| s.text))
                    } else if p.opcode == Some(0x05) {
                        format!("0x05({:?})", decode_attack_packet(&p.body).ok())
                    } else {
                        format!("{:?}", p.opcode.map(|o| format!("0x{o:02x}")))
                    }
                })
                .collect();
            let su_dbg: Vec<Vec<(i32, u32)>> = c_tgt
                .packets_from(seq_tgt_hit)
                .filter(|p| p.opcode == Some(0x0e))
                .filter_map(|p| decode_status_update(&p.body).ok().map(|s| s.attrs))
                .collect();
            return Err(format!(
                "non-peace field positive control did not deal PvP damage (atk_dmg={saw_attack_dmg}, dropped={cp_or_hp_dropped}, hp0={hp_fld_before}, cp0={cp_fld_before}, hum_ops={hum_ops:?}, tgt_0x0e={su_dbg:?})"
            ));
        }

        // 2. Water Zone (15024): dry-land negative control -> submerge emits SetupGauge 0x6d (color=2, 60000ms)
        // -> swim movement succeeds -> exit to dry land cancels SetupGauge (0, 0).
        if c_hum.packets_from(0).any(|p| {
            p.opcode == Some(0x6d)
                && decode_setup_gauge(&p.body)
                    .is_some_and(|(color, cur, _)| color == BREATH_GAUGE_COLOR && cur > 0)
        }) {
            return Err("breath gauge unexpectedly active on dry land before water zone".to_string());
        }
        let seq_w_in = c_hum.next_seq();
        admin_teleport_and_appear(
            &mut c_hum,
            WATER_15024_SUBMERGED.0,
            WATER_15024_SUBMERGED.1,
            WATER_15024_SUBMERGED.2,
            timeout,
        )?;
        let enter_gauge = c_hum
            .packets_from(seq_w_in)
            .filter(|p| p.opcode == Some(0x6d))
            .filter_map(|p| decode_setup_gauge(&p.body))
            .find(|&(color, cur, _)| color == BREATH_GAUGE_COLOR && cur > 0);
        let Some((_, cur_ms, max_ms)) = enter_gauge else {
            return Err("water zone 15024 missing SetupGauge (0x6d, color=2)".to_string());
        };
        if cur_ms != 60_000 || max_ms != 60_000 {
            return Err(format!("water breath gauge unexpected: cur={cur_ms}, max={max_ms}"));
        }
        let seq_swim = c_hum.next_seq();
        c_hum.walk(
            WATER_15024_SWIM_TO.0,
            WATER_15024_SWIM_TO.1,
            WATER_15024_SWIM_TO.2,
            WATER_15024_SUBMERGED.0,
            WATER_15024_SUBMERGED.1,
            WATER_15024_SUBMERGED.2,
        )?;
        c_hum
            .wait_packet(seq_swim, timeout, |p| {
                p.opcode == Some(0x01)
                    && p.body.len() >= 5
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == hum_id
            })
            .map_err(|e| format!("swimming MoveToLocation (0x01) for actor {hum_id} failed inside water zone: {e}"))?;
        let seq_w_out = c_hum.next_seq();
        admin_teleport_and_appear(
            &mut c_hum,
            WATER_15024_DRY_ABOVE.0,
            WATER_15024_DRY_ABOVE.1,
            WATER_15024_DRY_ABOVE.2,
            timeout,
        )?;
        let exit_gauge = c_hum.packets_from(seq_w_out).any(|p| {
            p.opcode == Some(0x6d)
                && decode_setup_gauge(&p.body)
                    .is_some_and(|(color, cur, max)| color == BREATH_GAUGE_COLOR && cur == 0 && max == 0)
        });
        if !exit_gauge {
            return Err("exiting water zone 15024 did not cancel SetupGauge (0x6d, 0, 0)".to_string());
        }

        // 3 & 4. Swamp + Poison Zone (Sea of Spores): run speed drops ~0.5x + poison skill 4070 lv 1 in 0x7f
        // + p_atk_spd drops; returning to Giran town restores run speed.
        let seq_town = admin_teleport_and_appear(
            &mut c_hum,
            GIRAN_TOWN_SPOT.0,
            GIRAN_TOWN_SPOT.1,
            GIRAN_TOWN_SPOT.2,
            timeout,
        )?;
        let ui_out = latest_user_info_for(&c_hum, hum_id, seq_town)
            .ok_or("missing UserInfo in Giran town before swamp")?;
        let spd_out = eff_run_spd(&ui_out);
        let atk_out = ui_out.atk_spd;

        let seq_sw = admin_teleport_and_appear(
            &mut c_hum,
            SWAMP_POISON_SPOT.0,
            SWAMP_POISON_SPOT.1,
            SWAMP_POISON_SPOT.2,
            timeout,
        )?;
        c_hum.pump(Duration::from_millis(800));
        let ui_sw = latest_user_info_for(&c_hum, hum_id, seq_sw)
            .ok_or("missing UserInfo in Sea of Spores swamp/poison zone")?;
        let spd_sw = eff_run_spd(&ui_sw);
        if spd_sw >= spd_out {
            return Err(format!("swamp zone did not slow run speed ({spd_out} -> {spd_sw})"));
        }
        let saw_poison_4070 = c_hum
            .packets_from(seq_sw)
            .filter(|p| p.opcode == Some(0x7f))
            .filter_map(|p| decode_abnormal_status_entries(&p.body).ok())
            .any(|es| es.iter().any(|&(sid, lvl, _)| sid == 4070 && lvl == 1));
        if !saw_poison_4070 {
            return Err("poison zone missing skill 4070 lv 1 in AbnormalStatusUpdate (0x7f)".to_string());
        }
        if ui_sw.atk_spd >= atk_out {
            return Err(format!(
                "poison zone skill 4070 did not reduce p_atk_spd ({atk_out} -> {})",
                ui_sw.atk_spd
            ));
        }

        let seq_rest = admin_teleport_and_appear(
            &mut c_hum,
            GIRAN_TOWN_SPOT.0,
            GIRAN_TOWN_SPOT.1,
            GIRAN_TOWN_SPOT.2,
            timeout,
        )?;
        c_hum.pump(Duration::from_millis(250));
        let spd_rest = latest_user_info_for(&c_hum, hum_id, seq_rest)
            .map(|u| eff_run_spd(&u))
            .ok_or("missing UserInfo after exiting swamp")?;
        if spd_rest != spd_out {
            return Err(format!("swamp run speed did not restore ({spd_out} -> {spd_sw} -> {spd_rest})"));
        }

        // 5. Damage Zone (godad_fire_zone3): HP drops periodically, then stops on exit to Giran town.
        let seq_dz_base = admin_teleport_and_appear(
            &mut c_hum,
            DAMAGE_ZONE_SPOT.0,
            DAMAGE_ZONE_SPOT.1,
            DAMAGE_ZONE_SPOT.2,
            timeout,
        )?;
        let hp_dz_start = latest_user_info_for(&c_hum, hum_id, seq_dz_base)
            .and_then(|u| u32::try_from(u.hp).ok())
            .or_else(|| latest_actor_hp(&c_hum, hum_id, 0))
            .ok_or("missing HP entering damage zone")?;
        let mut hp_dz_min = hp_dz_start;
        let dz_deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < dz_deadline {
            c_hum.pump(Duration::from_millis(500));
            if let Some(cur) = latest_actor_hp(&c_hum, hum_id, seq_dz_base)
                && cur < hp_dz_min
            {
                hp_dz_min = cur;
                break;
            }
        }
        if hp_dz_min >= hp_dz_start {
            return Err(format!("damage zone did not reduce HP (start={hp_dz_start}, min={hp_dz_min})"));
        }
        // Exit damage zone to Giran town -> no further HP drop.
        let seq_dz_exit = admin_teleport_and_appear(
            &mut c_hum,
            GIRAN_TOWN_SPOT.0,
            GIRAN_TOWN_SPOT.1,
            GIRAN_TOWN_SPOT.2,
            timeout,
        )?;
        let hp_after_exit = latest_user_info_for(&c_hum, hum_id, seq_dz_exit)
            .and_then(|u| u32::try_from(u.hp).ok())
            .unwrap_or(hp_dz_min);
        c_hum.pump(Duration::from_millis(5500));
        let hp_safe = latest_actor_hp(&c_hum, hum_id, seq_dz_exit).unwrap_or(hp_after_exit);
        if hp_safe < hp_after_exit {
            return Err(format!(
                "damage zone continued draining HP after exit to town ({hp_after_exit} -> {hp_safe})"
            ));
        }

        // 6. Mother Tree Zone: Human negative control (no sysmsg 114) vs Elven positive control (sysmsg 114 on enter + 115 on leave).
        let seq_mt_h = admin_teleport_and_appear(
            &mut c_hum,
            MOTHER_TREE_SPOT.0,
            MOTHER_TREE_SPOT.1,
            MOTHER_TREE_SPOT.2,
            timeout,
        )?;
        c_hum.pump(Duration::from_millis(450));
        let human_mt_msg = c_hum.packets_from(seq_mt_h).any(|p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 114)
        });
        if human_mt_msg {
            return Err("Mother Tree wrongly sent enter sysmsg 114 to Human character".to_string());
        }

        admin_teleport_and_appear(&mut c_elf, GIRAN_TOWN_SPOT.0, GIRAN_TOWN_SPOT.1, GIRAN_TOWN_SPOT.2, timeout)?;
        let seq_mt_e = admin_teleport_and_appear(
            &mut c_elf,
            MOTHER_TREE_SPOT.0,
            MOTHER_TREE_SPOT.1,
            MOTHER_TREE_SPOT.2,
            timeout,
        )?;
        c_elf.pump(Duration::from_millis(450));
        let elf_enter_114 = c_elf.packets_from(seq_mt_e).any(|p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 114)
        });
        if !elf_enter_114 {
            return Err("Mother Tree did not send enter sysmsg 114 to Elven character".to_string());
        }
        let seq_mt_leave = admin_teleport_and_appear(
            &mut c_elf,
            GIRAN_TOWN_SPOT.0,
            GIRAN_TOWN_SPOT.1,
            GIRAN_TOWN_SPOT.2,
            timeout,
        )?;
        c_elf.pump(Duration::from_millis(350));
        let elf_leave_115 = c_elf.packets_from(seq_mt_leave).any(|p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body).is_ok_and(|m| m.message_id == 115)
        });
        if !elf_leave_115 {
            return Err("Mother Tree did not send leave sysmsg 115 on Elven exit".to_string());
        }

        Ok(format!(
            "zones(peace+field,water_15024=60s_on/off,swamp={spd_out}->{spd_sw}->{spd_rest},poison_4070={atk_out}->{},dmg={hp_dz_start}->{hp_dz_min},mother_tree=elf_114/115_hum_neg)",
            ui_sw.atk_spd
        ))
    })();
    c_hum.logout_graceful(Duration::from_secs(2));
    c_tgt.logout_graceful(Duration::from_secs(2));
    c_elf.logout_graceful(Duration::from_secs(2));
    res
}

/// Executes the exhaustive live-TCP doors & areas sweep and records its verdict on `ctx`.
pub fn run_into(config: &OracleConfig, ctx: &mut OracleCtx) {
    if !config.matches_check(CHECK_ID) {
        return;
    }
    let _slot = config.acquire_server_slot();
    let timeout = config.timeout.max(Duration::from_secs(8));
    let started = Instant::now();
    let (mut harness, game_port) = match spawn_parity_harness(config, "l2-sweep-doors-areas-", false) {
        Ok(h) => h,
        Err(err) => {
            record_check(
                ctx,
                CHECK_ID,
                GROUP,
                Err(fail_msg(format!("spawn server failed: {err}"))),
            );
            return;
        }
    };

    let mut summaries = Vec::new();
    let mut failures = Vec::new();

    for (name, outcome) in [
        ("doors_sweep", run_doors_sweep(game_port, timeout)),
        ("zones_sweep", run_zones_sweep(game_port, timeout)),
    ] {
        match outcome {
            Ok(msg) => summaries.push(msg),
            Err(err) => failures.push(format!("{name}: {err}")),
        }
    }

    let exit = harness.stop_strict(CHECK_ID);
    match exit {
        Ok(st) if !st.clean => {
            failures.push("server did not exit cleanly".to_string());
            ctx.server_log_tail = Some(st.log_full);
        }
        Err(err) => failures.push(format!("server stop_strict failed: {err}")),
        Ok(_) => {}
    }

    let verdict = if failures.is_empty() {
        Ok(format!(
            "live TCP doors & areas sweep passed ({} ms): {}",
            started.elapsed().as_millis(),
            summaries.join(", ")
        ))
    } else {
        Err(fail_ev(
            format!("live TCP doors & areas sweep had {} failure(s)", failures.len()),
            failures.join("; "),
        ))
    };
    record_check(ctx, CHECK_ID, GROUP, verdict);
}
