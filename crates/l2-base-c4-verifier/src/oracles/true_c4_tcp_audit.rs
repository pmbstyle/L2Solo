#![forbid(unsafe_code)]
//! Real-TCP Chronicle 4 live deviation suite (`--module true_c4_tcp`).
//!
//! Runs 3 uncheated live TCP checks against freshly booted isolated `l2-server` instances:
//! 1. `true_c4_tcp::counter_talk_across_real_geodata` — talking & buying/selling across real
//!    shop/warehouse counters in Dion, Giran, and Gludio using real `.l2j` geodata (never
//!    teleporting onto the NPC's tile!), plus a 220u `MoveToPawn (0x60)` positive control.
//! 2. `true_c4_tcp::live_bot_wire_realism` — isolated bot-enabled `l2-server` where a real
//!    `C4WireClient` observer sniffs live TCP broadcasts (`CharInfo 0x03`, `MagicSkillUse 0x48`,
//!    `Attack 0x05`, `NpcInfo 0x16`) to catch illegal bot skill casts and Lv 20+ starter gear.
//! 3. `true_c4_tcp::geodata_door_and_counter_navigation` — real TCP `MoveBackwardToLocation (0x01)`
//!    walking into Dion Weapon Shop through the real doorway up to Sabrin's and Casey's counters
//!    without getting stuck or rubberbanding back to start.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use l2_c4_protocol::wire::{PacketReader, PacketWriter};
use l2_hot_combat_core::is_undead_trait;
use l2_skills_core::skill_rules::resolve_rule;
use serde_json::Value;

use crate::oracles::{
    open_db_readonly, oracle_base_ini_content, oracle_env_with_geodata, OracleConfig, OracleCtx,
    OracleModuleResult,
};
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{dist_2d, ensure_char, login_and_read};
use crate::wire_client::{
    decode_attack_packet, decode_magic_skill_use, decode_npc_html_message, decode_npc_info_header,
    decode_purchase_list, decode_teleport_to_location, decode_validate_location, C4WireClient,
    LoggedPacket,
};

pub const GROUP: &str = "true_c4_tcp";

pub const TRUE_C4_TCP_CHECK_IDS: &[&str] = &[
    "true_c4_tcp::counter_talk_across_real_geodata",
    "true_c4_tcp::live_bot_wire_realism",
    "true_c4_tcp::geodata_door_and_counter_navigation",
];

/// Starter Lv 1 weapon & armor IDs from `data/Templates/Items/items.json`.
const STARTER_WEAPON_IDS: &[i32] = &[6, 10, 2368, 2369, 2370];
const STARTER_ARMOR_IDS: &[i32] = &[425, 461, 1146, 1147];

/// Starter Lv 1 class IDs (non-starter classes are guaranteed Lv 20+).
const STARTER_CLASS_IDS: &[i32] = &[0, 10, 18, 25, 31, 38, 44, 49, 53];

/// 1-hour elemental seed combo skills + illegal bot casts.
const SEED_COMBO_SKILL_IDS: &[i32] = &[1288, 1289, 1290, 1291, 1292, 1293, 1294];
const UNDEAD_ONLY_EXPLICIT_IDS: &[i32] = &[49, 1028, 1031];
const LONG_REUSE_SPARK_IDS: &[i32] = &[1264, 1266];
const DEATH_SPIKE_SKILL_ID: i32 = 1148;

pub fn run(config: &OracleConfig) -> OracleModuleResult {
    let start = Instant::now();
    let mut ctx = OracleCtx::new("true_c4_tcp");
    ctx.set_progress(config.progress);

    let run_counter = config.matches_check("true_c4_tcp::counter_talk_across_real_geodata");
    let run_nav = config.matches_check("true_c4_tcp::geodata_door_and_counter_navigation");
    let run_bots = config.matches_check("true_c4_tcp::live_bot_wire_realism");

    if run_counter || run_nav {
        run_zero_bot_geodata_checks(config, &mut ctx, run_counter, run_nav);
    }

    if run_bots {
        run_live_bot_wire_realism(config, &mut ctx);
    }

    ctx.into_result(
        &[GROUP],
        u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
    )
}

// ---------------------------------------------------------------------------
// Shared TCP Helpers
// ---------------------------------------------------------------------------

fn is_self_teleport_pkt(pkt: &LoggedPacket, actor_id: Option<i32>) -> bool {
    if pkt.opcode != Some(0x28) {
        return false;
    }
    match (actor_id, decode_teleport_to_location(&pkt.body)) {
        (Some(aid), Ok(tp)) => tp.target_id == aid,
        _ => false,
    }
}

fn open_admin_panel(client: &mut C4WireClient, timeout: Duration) -> Result<(), String> {
    let seq = client.next_seq();
    client.say(".admin", 0, None)?;
    let html_pkt = client
        .wait_packet(seq, timeout, |p| p.opcode == Some(0x0f))
        .map_err(|e| format!(".admin did not return NpcHtml(0x0f): {e}"))?;
    let _ = client.wait_packet(
        html_pkt.seq.saturating_add(1),
        Duration::from_millis(400),
        |p| p.opcode == Some(0x25),
    );
    Ok(())
}

fn teleport_and_sync(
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
    let tp_pkt = client
        .wait_packet(seq_tp, timeout, |p| is_self_teleport_pkt(p, Some(actor_id)))
        .map_err(|e| format!("admin-teleport ({x},{y},{z}) did not return 0x28: {e}"))?;
    let seq_app = client.next_seq().max(tp_pkt.seq.saturating_add(1));
    client.send_packet(PacketWriter::new(0x30))?; // Appearing
    let _ = client
        .wait_packet(seq_app, timeout, |p| p.opcode == Some(0x04))
        .map_err(|e| format!("Appeared(0x30) after teleport did not return UserInfo(0x04): {e}"))?;
    // Brief pump to absorb surrounding NpcInfo / CharInfo packets.
    client.pump(Duration::from_millis(350));
    Ok(tp_pkt.seq)
}

fn find_npc_in_log(
    client: &C4WireClient,
    since_seq: u64,
    template_id: i32,
    expected_x: i32,
    expected_y: i32,
) -> Option<(i32, i32, i32, i32)> {
    client
        .packets_from(since_seq)
        .filter(|p| p.opcode == Some(0x16))
        .filter_map(|p| decode_npc_info_header(&p.body).ok())
        .filter(|h| h.template_id == template_id)
        .min_by(|a, b| {
            let da = dist_2d(a.x, a.y, expected_x, expected_y);
            let db = dist_2d(b.x, b.y, expected_x, expected_y);
            da.total_cmp(&db)
        })
        .map(|h| (h.object_id, h.x, h.y, h.z))
}

fn decode_dest_selected_id(body: &[u8]) -> Option<i32> {
    if body.len() < 5 || body[0] != 0xa6 {
        return None;
    }
    let mut r = PacketReader::new(body);
    r.read_d().ok()
}

fn decode_move_to_pawn_pair(body: &[u8]) -> Option<(i32, i32, i32)> {
    if body.len() < 13 || body[0] != 0x60 {
        return None;
    }
    let mut r = PacketReader::new(body);
    let src = r.read_d().ok()?;
    let dst = r.read_d().ok()?;
    let dist = r.read_d().ok()?;
    Some((src, dst, dist))
}

#[derive(Clone, Copy, Debug)]
struct MoveToLocationPkt {
    actor_id: i32,
    to_x: i32,
    to_y: i32,
    to_z: i32,
    from_x: i32,
    from_y: i32,
    from_z: i32,
}

fn decode_move_to_location(body: &[u8]) -> Option<MoveToLocationPkt> {
    if body.len() < 29 || body[0] != 0x01 {
        return None;
    }
    let mut r = PacketReader::new(body);
    Some(MoveToLocationPkt {
        actor_id: r.read_d().ok()?,
        to_x: r.read_d().ok()?,
        to_y: r.read_d().ok()?,
        to_z: r.read_d().ok()?,
        from_x: r.read_d().ok()?,
        from_y: r.read_d().ok()?,
        from_z: r.read_d().ok()?,
    })
}

/// Decodes `CharInfo (0x03)` extracting actor identity, class, position, and equipped paperdoll IDs.
#[derive(Clone, Debug)]
struct CharInfoEquipment {
    actor_id: i32,
    name: String,
    class_id: i32,
    weapon_id: i32,
    chest_id: i32,
    pants_id: i32,
}

fn decode_char_info_equipment(body: &[u8]) -> Option<CharInfoEquipment> {
    if body.first().copied() != Some(0x03) {
        return None;
    }
    let mut r = PacketReader::new(body);
    let _x = r.read_d().ok()?;
    let _y = r.read_d().ok()?;
    let _z = r.read_d().ok()?;
    let _boat_id = r.read_d().ok()?;
    let actor_id = r.read_d().ok()?;
    let name = r.read_s().ok()?;
    let _race = r.read_d().ok()?;
    let _sex = r.read_d().ok()?;
    let class_id = r.read_d().ok()?;
    // Matches `encode_char_info` in `crates/l2-c4-protocol/src/entity_responses.rs`:
    // hair_all(0), head, weapon, shield, hands, chest, pants, feet, back, two_hand, hair
    let _hair_all = r.read_d().ok()?;
    let _head = r.read_d().ok()?;
    let weapon_id = r.read_d().ok()?;
    let _shield = r.read_d().ok()?;
    let _hands = r.read_d().ok()?;
    let chest_id = r.read_d().ok()?;
    let pants_id = r.read_d().ok()?;
    Some(CharInfoEquipment {
        actor_id,
        name,
        class_id,
        weapon_id,
        chest_id,
        pants_id,
    })
}

// ---------------------------------------------------------------------------
// Zero-bot Geodata Server Checks (Checks 1 & 3)
// ---------------------------------------------------------------------------

struct CounterNpcCase {
    label: &'static str,
    template_id: i32,
    npc_xyz: (i32, i32, i32),
    player_xyz: (i32, i32, i32),
    bypass_cmd: &'static str,
    expected_resp_opcodes: &'static [u8],
}

const COUNTER_CASES: &[CounterNpcCase] = &[
    CounterNpcCase {
        label: "Dion Sabrin (Trader, ~68u across counter)",
        template_id: 7060,
        npc_xyz: (17_999, 144_484, -3_046),
        player_xyz: (18_036, 144_427, -3_048),
        bypass_cmd: "buy-shop npc",
        expected_resp_opcodes: &[0x11], // PurchaseList
    },
    CounterNpcCase {
        label: "Dion Casey (Trader, ~72u across counter)",
        template_id: 7061,
        npc_xyz: (17_948, 144_560, -3_046),
        player_xyz: (18_008, 144_600, -3_048),
        bypass_cmd: "buy-shop npc",
        expected_resp_opcodes: &[0x11],
    },
    CounterNpcCase {
        label: "Giran Graham (Weapons Trader, 80u across counter)",
        template_id: 7084,
        npc_xyz: (79_747, 146_492, -3_518),
        player_xyz: (79_747, 146_572, -3_520),
        bypass_cmd: "buy-shop npc",
        expected_resp_opcodes: &[0x11],
    },
    CounterNpcCase {
        label: "Giran Taurin (Warehouse Keeper, 80u front)",
        template_id: 7086,
        npc_xyz: (80_752, 146_400, -3_533),
        player_xyz: (80_752, 146_480, -3_528),
        bypass_cmd: "warehouse deposit",
        expected_resp_opcodes: &[0x41, 0x0f, 0x64], // WarehouseDepositList / NpcHtml / SysMsg
    },
    CounterNpcCase {
        label: "Gludio Simplon (Trader, ~96u across counter)",
        template_id: 7253,
        npc_xyz: (-15_132, 123_282, -3_107),
        player_xyz: (-15_095, 123_371, -3_104),
        bypass_cmd: "buy-shop npc",
        expected_resp_opcodes: &[0x11],
    },
    CounterNpcCase {
        label: "Gludio Rikadio (Warehouse Chief, 80u front)",
        template_id: 7503,
        npc_xyz: (-13_323, 124_989, -3_118),
        player_xyz: (-13_243, 124_989, -3_120),
        bypass_cmd: "warehouse deposit",
        expected_resp_opcodes: &[0x41, 0x0f, 0x64],
    },
];

fn run_zero_bot_geodata_checks(
    config: &OracleConfig,
    ctx: &mut OracleCtx,
    run_counter: bool,
    run_nav: bool,
) {
    let _slot = config.acquire_server_slot();
    let env = oracle_env_with_geodata(&config.data_dir);
    if !env.contains_key("L2NODE_GEODATA_DIR") {
        let msg = format!(
            "Real .l2j geodata files missing under {}/Geodata",
            config.data_dir.display()
        );
        if run_counter {
            ctx.fail(
                "true_c4_tcp::counter_talk_across_real_geodata",
                GROUP,
                Some("TON14/L2Solo#492"),
                None,
                msg.clone(),
                None,
            );
        }
        if run_nav {
            ctx.fail(
                "true_c4_tcp::geodata_door_and_counter_navigation",
                GROUP,
                Some("TON14/L2Solo#492"),
                None,
                msg,
                None,
            );
        }
        return;
    }

    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(oracle_base_ini_content().to_string()),
        require_observer: true,
        temp_prefix: "l2-true-c4-tcp-geo-",
        ..HarnessOptions::default()
    };
    let mut harness = match ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(30),
        &env,
    ) {
        Ok(h) => h,
        Err(err) => {
            if run_counter {
                ctx.fail(
                    "true_c4_tcp::counter_talk_across_real_geodata",
                    GROUP,
                    Some("TON14/L2Solo#492"),
                    None,
                    format!("Failed spawning 0-bot geodata server: {err}"),
                    None,
                );
            }
            if run_nav {
                ctx.fail(
                    "true_c4_tcp::geodata_door_and_counter_navigation",
                    GROUP,
                    Some("TON14/L2Solo#492"),
                    None,
                    format!("Failed spawning 0-bot geodata server: {err}"),
                    None,
                );
            }
            return;
        }
    };

    let game_port = harness.game_port();
    let timeout = config.timeout;

    if let Err(err) = ensure_char(game_port, "headless_1", "HeadlessChar1", timeout) {
        if run_counter {
            ctx.fail(
                "true_c4_tcp::counter_talk_across_real_geodata",
                GROUP,
                Some("TON14/L2Solo#492"),
                None,
                format!("ensure_char failed: {err}"),
                Some(harness.log_tail()),
            );
        }
        if run_nav {
            ctx.fail(
                "true_c4_tcp::geodata_door_and_counter_navigation",
                GROUP,
                Some("TON14/L2Solo#492"),
                None,
                format!("ensure_char failed: {err}"),
                Some(harness.log_tail()),
            );
        }
        harness.shutdown();
        return;
    }

    let (mut client, _ui) = match login_and_read(game_port, "headless_1", true, 150, timeout) {
        Ok(pair) => pair,
        Err(err) => {
            if run_counter {
                ctx.fail(
                    "true_c4_tcp::counter_talk_across_real_geodata",
                    GROUP,
                    Some("TON14/L2Solo#492"),
                    None,
                    format!("login failed: {err}"),
                    Some(harness.log_tail()),
                );
            }
            if run_nav {
                ctx.fail(
                    "true_c4_tcp::geodata_door_and_counter_navigation",
                    GROUP,
                    Some("TON14/L2Solo#492"),
                    None,
                    format!("login failed: {err}"),
                    Some(harness.log_tail()),
                );
            }
            harness.shutdown();
            return;
        }
    };

    if let Err(err) = open_admin_panel(&mut client, timeout) {
        if run_counter {
            ctx.fail(
                "true_c4_tcp::counter_talk_across_real_geodata",
                GROUP,
                Some("TON14/L2Solo#492"),
                None,
                format!("open_admin_panel failed: {err}"),
                Some(harness.log_tail()),
            );
        }
        if run_nav {
            ctx.fail(
                "true_c4_tcp::geodata_door_and_counter_navigation",
                GROUP,
                Some("TON14/L2Solo#492"),
                None,
                format!("open_admin_panel failed: {err}"),
                Some(harness.log_tail()),
            );
        }
        let _ = client.logout_and_close_ack(timeout);
        harness.shutdown();
        return;
    }

    if run_counter {
        match verify_counter_talk_across_geodata(&mut client, timeout) {
            Ok(summary) => ctx.pass(
                "true_c4_tcp::counter_talk_across_real_geodata",
                GROUP,
                summary,
            ),
            Err(err) => ctx.fail(
                "true_c4_tcp::counter_talk_across_real_geodata",
                GROUP,
                Some("TON14/L2Solo#492"),
                None,
                err,
                Some(harness.log_tail()),
            ),
        }
    }

    if run_nav {
        match verify_geodata_door_and_counter_navigation(&mut client, timeout) {
            Ok(summary) => ctx.pass(
                "true_c4_tcp::geodata_door_and_counter_navigation",
                GROUP,
                summary,
            ),
            Err(err) => ctx.fail(
                "true_c4_tcp::geodata_door_and_counter_navigation",
                GROUP,
                Some("TON14/L2Solo#492"),
                None,
                err,
                Some(harness.log_tail()),
            ),
        }
    }

    let _ = client.logout_and_close_ack(timeout);
    ctx.server_log_tail = Some(harness.log_tail());
    harness.shutdown();
}

fn verify_counter_talk_across_geodata(
    client: &mut C4WireClient,
    timeout: Duration,
) -> Result<String, String> {
    let my_id = client
        .actor_id()
        .ok_or_else(|| "missing actor_id".to_string())?;
    let click_wait = Duration::from_millis(1800).min(timeout);

    let mut passed_labels = Vec::new();
    let mut failures = Vec::new();

    for case in COUNTER_CASES {
        let (px, py, pz) = case.player_xyz;
        let (nx, ny, _nz) = case.npc_xyz;
        let seq_tp = teleport_and_sync(client, px, py, pz, timeout)?;
        let Some((npc_obj, obs_nx, obs_ny, _obs_nz)) =
            find_npc_in_log(client, seq_tp, case.template_id, nx, ny)
        else {
            failures.push(format!(
                "{}: NpcInfo(0x16) for template {} not received at ({px},{py},{pz})",
                case.label, case.template_id
            ));
            continue;
        };
        let actual_dist = dist_2d(px, py, obs_nx, obs_ny);

        // First click -> DestSelected (0xa6)
        let seq_sel = client.next_seq();
        client.action(npc_obj, px, py, pz, false)?;
        let sel_res = client.wait_packet(seq_sel, click_wait, |p| {
            decode_dest_selected_id(&p.body) == Some(npc_obj)
        });
        if let Err(e) = sel_res {
            failures.push(format!(
                "{}: 1st Action(0x04) at {:.1}u did not emit DestSelected(0xa6) for obj={npc_obj}: {e}",
                case.label, actual_dist
            ));
            continue;
        }

        // Second click -> MUST emit NpcHtml (0x0f) directly across counter (NOT MoveToPawn 0x60 or ActionFailed 0x25!)
        let seq_talk = client.next_seq();
        client.action(npc_obj, px, py, pz, false)?;
        let talk_pkt = client.wait_packet(seq_talk, click_wait, |p| {
            p.opcode == Some(0x0f)
                || p.opcode == Some(0x25)
                || decode_move_to_pawn_pair(&p.body)
                    .is_some_and(|(src, dst, _)| src == my_id && dst == npc_obj)
        });
        let html = match talk_pkt {
            Ok(pkt) if pkt.opcode == Some(0x0f) => decode_npc_html_message(&pkt.body)
                .map(|m| m.html)
                .map_err(|e| format!("{}: decode NpcHtml failed: {e:?}", case.label))?,
            Ok(pkt) if pkt.opcode == Some(0x60) => {
                let (_, _, req_d) = decode_move_to_pawn_pair(&pkt.body).unwrap_or((0, 0, 0));
                failures.push(format!(
                    "{}: 2nd Action(0x04) at {:.1}u across counter emitted MoveToPawn(0x60, dist={req_d}) instead of NpcHtml(0x0f) (TALK_RANGE too small!)",
                    case.label, actual_dist
                ));
                continue;
            }
            Ok(pkt) if pkt.opcode == Some(0x25) => {
                failures.push(format!(
                    "{}: 2nd Action(0x04) at {:.1}u across counter emitted ActionFailed(0x25) instead of NpcHtml(0x0f) (TALK_RANGE too small, approach blocked by counter!)",
                    case.label, actual_dist
                ));
                continue;
            }
            Ok(other) => {
                failures.push(format!(
                    "{}: unexpected packet opcode={:?} on 2nd click",
                    case.label, other.opcode
                ));
                continue;
            }
            Err(e) => {
                failures.push(format!(
                    "{}: 2nd Action(0x04) at {:.1}u produced neither NpcHtml(0x0f) nor MoveToPawn(0x60)/ActionFailed(0x25): {e}",
                    case.label, actual_dist
                ));
                continue;
            }
        };

        if html.trim().is_empty() {
            failures.push(format!("{}: received empty NpcHtml(0x0f)", case.label));
            continue;
        }

        // Execute real shop/service RequestBypassToServer (0x21)
        let seq_bp = client.next_seq();
        client.bypass(case.bypass_cmd)?;
        let bp_pkt = client.wait_packet(seq_bp, click_wait, |p| {
            p.opcode
                .is_some_and(|op| case.expected_resp_opcodes.contains(&op))
        });
        match bp_pkt {
            Ok(pkt) => {
                if pkt.opcode == Some(0x11)
                    && let Err(e) = decode_purchase_list(&pkt.body)
                {
                    failures.push(format!(
                        "{}: PurchaseList(0x11) decode error: {e:?}",
                        case.label
                    ));
                    continue;
                }
                // Also verify sell-shop -> SellList (0x10) on Sabrin
                if case.template_id == 7060 {
                    let seq_sell = client.next_seq();
                    client.bypass("sell-shop")?;
                    if let Err(e) =
                        client.wait_packet(seq_sell, click_wait, |p| p.opcode == Some(0x10))
                    {
                        failures.push(format!(
                            "{}: bypass 'sell-shop' did not emit SellList(0x10): {e}",
                            case.label
                        ));
                        continue;
                    }
                }
                passed_labels.push(format!("{}@{:.0}u", case.template_id, actual_dist));
            }
            Err(e) => {
                failures.push(format!(
                    "{}: bypass '{}' at {:.1}u did not emit expected {:?}: {e}",
                    case.label, case.bypass_cmd, actual_dist, case.expected_resp_opcodes
                ));
            }
        }
    }

    // Positive control: stand ~221u away from Sabrin on open shop floor (18220, 144496, -3048).
    // Double-clicking Sabrin MUST emit MoveToPawn(0x60) and MUST NOT open NpcHtml(0x0f) immediately!
    let far_x = 18_220;
    let far_y = 144_496;
    let far_z = -3_048;
    let seq_far = teleport_and_sync(client, far_x, far_y, far_z, timeout)?;
    if let Some((sabrin_obj, sx, sy, _sz)) =
        find_npc_in_log(client, seq_far, 7060, 17_999, 144_484)
    {
        let far_dist = dist_2d(far_x, far_y, sx, sy);
        let seq_c1 = client.next_seq();
        client.action(sabrin_obj, far_x, far_y, far_z, false)?;
        let _ = client.wait_packet(seq_c1, click_wait, |p| {
            decode_dest_selected_id(&p.body) == Some(sabrin_obj)
        });
        let seq_c2 = client.next_seq();
        client.action(sabrin_obj, far_x, far_y, far_z, false)?;
        let far_resp = client.wait_packet(seq_c2, click_wait, |p| {
            p.opcode == Some(0x0f)
                || p.opcode == Some(0x25)
                || decode_move_to_pawn_pair(&p.body)
                    .is_some_and(|(src, dst, _)| src == my_id && dst == sabrin_obj)
                || decode_move_to_location(&p.body).is_some_and(|m| m.actor_id == my_id)
        });
        match far_resp {
            Ok(pkt) if pkt.opcode == Some(0x60) => {
                // Good: server requires approaching from 221u away.
                // Confirm NpcHtml did not open instantaneously while still 221u away.
                client.pump(Duration::from_millis(250));
                let premature_html = client
                    .packets_from(seq_c2)
                    .any(|p| p.opcode == Some(0x0f));
                if premature_html {
                    failures.push(format!(
                        "Positive control (Sabrin at {:.1}u): NpcHtml(0x0f) opened prematurely from >200u away",
                        far_dist
                    ));
                } else {
                    // Walk up to Sabrin's counter (18036, 144427, -3048) and confirm NpcHtml opens!
                    client.walk(18_036, 144_427, -3_048, far_x, far_y, far_z)?;
                    client.pump(Duration::from_millis(1600));
                    client.validate_position(18_036, 144_427, -3_048, 0, 0)?;
                    client.pump(Duration::from_millis(300));
                    let seq_after = client.next_seq();
                    client.action(sabrin_obj, 18_036, 144_427, -3_048, false)?;
                    if client
                        .wait_packet(seq_after, click_wait, |p| p.opcode == Some(0x0f))
                        .is_err()
                    {
                        failures.push(
                            "Positive control: after walking up to Sabrin's counter from 221u, NpcHtml(0x0f) did not open"
                                .to_string(),
                        );
                    }
                }
            }
            Ok(pkt) if pkt.opcode == Some(0x0f) => {
                failures.push(format!(
                    "Positive control (Sabrin at {:.1}u): NpcHtml(0x0f) opened from 221u away without MoveToPawn(0x60)",
                    far_dist
                ));
            }
            Ok(pkt) if pkt.opcode == Some(0x01) || pkt.opcode == Some(0x25) => {
                failures.push(format!(
                    "Positive control (Sabrin at {:.1}u): emitted opcode=0x{:02x} instead of MoveToPawn(0x60) (approach stop-point blocked by counter at TALK_RANGE=36)",
                    far_dist,
                    pkt.opcode.unwrap_or(0)
                ));
            }
            other => {
                failures.push(format!(
                    "Positive control (Sabrin at {:.1}u): expected MoveToPawn(0x60), got {other:?}",
                    far_dist
                ));
            }
        }
    } else {
        failures.push(
            "Positive control: Sabrin(7060) not visible from Dion shop floor (18220,144496,-3048)"
                .to_string(),
        );
    }

    if failures.is_empty() {
        Ok(format!(
            "All {} counter-talk cases passed ({}) + 221u MoveToPawn positive control verified",
            passed_labels.len(),
            passed_labels.join(", ")
        ))
    } else {
        Err(format!(
            "{} counter-talk failure(s) (passed: [{}]): {}",
            failures.len(),
            passed_labels.join(", "),
            failures.join(" | ")
        ))
    }
}

fn verify_geodata_door_and_counter_navigation(
    client: &mut C4WireClient,
    timeout: Duration,
) -> Result<String, String> {
    let my_id = client
        .actor_id()
        .ok_or_else(|| "missing actor_id".to_string())?;
    let wait_leg = Duration::from_millis(2000).min(timeout);

    // Start outside Dion Weapon Shop doorway on verified walkable street tile (18180, 144700, -3048).
    let start_xyz = (18_180, 144_700, -3_048);
    let _ = teleport_and_sync(client, start_xyz.0, start_xyz.1, start_xyz.2, timeout)?;

    // Walk through real doorway -> shop center -> Sabrin's counter -> east around counter -> Casey's floor.
    let legs: &[(&str, (i32, i32, i32))] = &[
        ("through Dion Weapon Shop doorway", (18_128, 144_608, -3_048)),
        ("across shop floor", (18_112, 144_512, -3_048)),
        ("up to Sabrin counter", (18_036, 144_427, -3_048)),
        ("step east around Sabrin counter", (18_112, 144_448, -3_048)),
        ("across shop floor toward Casey counter", (18_040, 144_592, -3_048)),
    ];

    let mut cur = start_xyz;
    let mut trace = Vec::new();

    for &(label, dst) in legs {
        let orig_dist = dist_2d(cur.0, cur.1, dst.0, dst.1);
        let seq_walk = client.next_seq();
        client.walk(dst.0, dst.1, dst.2, cur.0, cur.1, cur.2)?;
        let mtl_pkt = client
            .wait_packet(seq_walk, wait_leg, |p| {
                decode_move_to_location(&p.body).is_some_and(|m| m.actor_id == my_id)
            })
            .map_err(|e| format!("Leg '{label}': server did not emit MoveToLocation(0x01): {e}"))?;
        let mtl = decode_move_to_location(&mtl_pkt.body)
            .ok_or_else(|| format!("Leg '{label}': failed decoding MoveToLocation(0x01)"))?;
        let approved_travel = dist_2d(mtl.from_x, mtl.from_y, mtl.to_x, mtl.to_y);
        let remaining_to_dst = dist_2d(mtl.to_x, mtl.to_y, dst.0, dst.1);
        if approved_travel < 16.0 || remaining_to_dst > orig_dist * 0.65 {
            return Err(format!(
                "Leg '{label}' blocked/clamped at start: from=({},{},{}) approved_to=({},{},{}) target=({},{},{}) travel={:.1}u rem={:.1}u",
                mtl.from_x, mtl.from_y, mtl.from_z,
                mtl.to_x, mtl.to_y, mtl.to_z,
                dst.0, dst.1, dst.2,
                approved_travel, remaining_to_dst
            ));
        }

        // Wait realistic travel duration (~run speed ~115-150 u/s) and send ValidatePosition(0x48).
        let travel_ms = ((approved_travel / 115.0) * 1000.0).clamp(500.0, 2200.0) as u64;
        client.pump(Duration::from_millis(travel_ms));
        let seq_val = client.next_seq();
        client.validate_position(mtl.to_x, mtl.to_y, mtl.to_z, 0, 0)?;
        client.pump(Duration::from_millis(300));

        // Check if server rubberbanded us back toward start via ValidateLocation(0x61).
        if let Some(vl) = client
            .packets_from(seq_val)
            .filter(|p| p.opcode == Some(0x61))
            .filter_map(|p| decode_validate_location(&p.body).ok())
            .filter(|v| v.object_id == my_id)
            .last()
        {
            let snap_to_start = dist_2d(vl.x, vl.y, start_xyz.0, start_xyz.1);
            let snap_to_dst = dist_2d(vl.x, vl.y, mtl.to_x, mtl.to_y);
            if snap_to_dst > 96.0 && snap_to_start < dist_2d(mtl.to_x, mtl.to_y, start_xyz.0, start_xyz.1) - 48.0 {
                return Err(format!(
                    "Leg '{label}' rubberbanded back toward start: ValidateLocation=({},{},{}) vs approved=({},{},{})",
                    vl.x, vl.y, vl.z, mtl.to_x, mtl.to_y, mtl.to_z
                ));
            }
            cur = (vl.x, vl.y, vl.z);
        } else {
            cur = (mtl.to_x, mtl.to_y, mtl.to_z);
        }
        trace.push(format!("{label}({:.0}u)", approved_travel));

        // Negative control right after arriving at Sabrin's counter (18036, 144427, -3048):
        // attempting to walk straight THROUGH Sabrin's solid counter onto Sabrin's tile
        // (17999, 144484, -3046) MUST be blocked or clamped on the player side (dist > 36u)!
        if label == "up to Sabrin counter" {
            let seq_neg = client.next_seq();
            client.walk(17_999, 144_484, -3_046, cur.0, cur.1, cur.2)?;
            client.pump(Duration::from_millis(600));
            if let Some(bad_mtl) = client
                .packets_from(seq_neg)
                .filter_map(|p| decode_move_to_location(&p.body))
                .find(|m| m.actor_id == my_id && dist_2d(m.to_x, m.to_y, 17_999, 144_484) <= 36.0)
            {
                return Err(format!(
                    "Negative control failed: walk straight through Sabrin's solid counter was approved to ({},{},{}) within 36u of Sabrin",
                    bad_mtl.to_x, bad_mtl.to_y, bad_mtl.to_z
                ));
            }
            trace.push("counter-clip-blocked(neg-ctrl)".to_string());
        }
    }

    Ok(format!(
        "Dion Weapon Shop doorway + counter navigation passed all {} legs: {}",
        legs.len(),
        trace.join(" -> ")
    ))
}

// ---------------------------------------------------------------------------
// Check 2: live_bot_wire_realism (Isolated Bot-Enabled Server)
// ---------------------------------------------------------------------------

fn bot_realism_ini_content() -> &'static str {
    "[AuthServer]\n\
     hostname = 127.0.0.1\n\
     port = 0\n\
     \n\
     [GameServer]\n\
     hostname = 127.0.0.1\n\
     port = 0\n\
     allowDirectZeroAuth = true\n\
     \n\
     [General]\n\
     autoLearnSkills = true\n\
     autoClassMaster = true\n\
     \n\
     [WorldObserver]\n\
     enabled = true\n\
     hostname = 127.0.0.1\n\
     port = 0\n\
     \n\
     [BotPopulation]\n\
     enabled = true\n\
     backgroundResolverEnabled = true\n\
     backgroundPartyEnabled = false\n\
     opportunisticRaidsEnabled = false\n\
     starterBotsPerRace = 10\n\
     maxPlayingPopulation = 120\n\
     maxBots = 120\n\
     generatedColdBatchSize = 40\n\
     generatedColdSeedDelayMs = 2000\n\
     \n\
     [ClanSimulation]\n\
     enabled = false\n\
     \n\
     [ClanWars]\n\
     enabled = false\n\
     \n\
     [Sieges]\n\
     enabled = false\n\
     botSieges = false\n\
     \n\
     [SevenSigns]\n\
     botParticipation = false\n"
}

fn load_npc_undead_map(data_dir: &Path) -> HashMap<i32, bool> {
    let mut map = HashMap::new();
    let npcs_dir = data_dir.join("Npcs");
    let Ok(entries) = fs::read_dir(&npcs_dir) else {
        return map;
    };
    for entry in entries.filter_map(Result::ok) {
        let p = entry.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.extension().and_then(|e| e.to_str()) != Some("json")
            || name.starts_with('.')
            || matches!(
                name,
                "ai.json"
                    | "aggro-ranges.json"
                    | "wander-exclusions.json"
                    | "c4_goddard_rune_source.json"
            )
            || name.contains("shops")
        {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&p) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(arr) = val.as_array() else {
            continue;
        };
        for row in arr {
            let Some(sid) = row
                .get("selfId")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
            else {
                continue;
            };
            let traits = row.get("traits");
            let flag = traits
                .and_then(|t| t.get("undead"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let race = traits
                .and_then(|t| t.get("race"))
                .and_then(Value::as_str);
            map.insert(sid, is_undead_trait(flag, race.unwrap_or("")));
        }
    }
    map
}

fn http_get_json(port: u16, path: &str, timeout: Duration) -> Option<Value> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, timeout).ok()?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).ok()?;
    let mut buf = Vec::new();
    let _ = stream.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);
    let (_, body) = text.split_once("\r\n\r\n")?;
    serde_json::from_str(body).ok()
}

#[derive(Clone, Debug)]
struct LiveBotSpot {
    id: i32,
    class_id: i32,
    level: i32,
    x: i32,
    y: i32,
    z: i32,
    hunting: bool,
}

fn is_mage_caster_class(class_id: i32) -> bool {
    matches!(
        class_id,
        10..=17
            | 25..=30
            | 38..=43
            | 49..=52
            | 94..=98
            | 103..=105
            | 110..=112
            | 115
            | 116
    )
}

fn query_live_bot_spots(observer_port: u16, db_path: &Path) -> Vec<LiveBotSpot> {
    let mut out = Vec::new();

    // Primary: live in-memory snapshot from WorldObserver HTTP API.
    if let Some(snap) = http_get_json(observer_port, "/observer/api/snapshot", Duration::from_secs(2))
        && let Some(actors) = snap
            .get("actors")
            .or_else(|| snap.get("bots"))
            .and_then(Value::as_array)
    {
        for a in actors {
            let is_bot = a
                .get("isBot")
                .or_else(|| a.get("bot"))
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if !is_bot {
                continue;
            }
            let id = a
                .get("id")
                .or_else(|| a.get("charId"))
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(0);
            let name = a
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let level = a
                .get("level")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(1);
            let class_id = a
                .get("classId")
                .and_then(Value::as_i64)
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(0);
            let loc = a.get("loc");
            let x = a
                .get("x")
                .or_else(|| a.get("locX"))
                .or_else(|| loc.and_then(|l| l.get("locX")))
                .or_else(|| loc.and_then(|l| l.get("x")))
                .and_then(Value::as_f64)
                .map(|v| v.round() as i32);
            let y = a
                .get("y")
                .or_else(|| a.get("locY"))
                .or_else(|| loc.and_then(|l| l.get("locY")))
                .or_else(|| loc.and_then(|l| l.get("y")))
                .and_then(Value::as_f64)
                .map(|v| v.round() as i32);
            let z = a
                .get("z")
                .or_else(|| a.get("locZ"))
                .or_else(|| loc.and_then(|l| l.get("locZ")))
                .or_else(|| loc.and_then(|l| l.get("z")))
                .and_then(Value::as_f64)
                .map(|v| v.round() as i32)
                .unwrap_or(-3000);
            let state_s = a
                .get("mode")
                .or_else(|| a.get("intent"))
                .or_else(|| a.get("state"))
                .or_else(|| a.get("activity"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            let hunting = state_s.contains("hunt")
                || state_s.contains("combat")
                || state_s.contains("farm")
                || state_s.contains("fight")
                || state_s.contains("exp");
            // Ignore the static fallback merchant bot (`id >= 9_000_000_000` overflows i32 -> 0).
            if let (Some(x), Some(y)) = (x, y)
                && id > 0
                && name != "HeadlessChar2"
            {
                out.push(LiveBotSpot {
                    id,
                    class_id,
                    level,
                    x,
                    y,
                    z,
                    hunting,
                });
            }
        }
    }

    // Fallback/supplement: read-only SQLite characters table (zero SQL writes!).
    if out.is_empty()
        && let Ok(conn) = open_db_readonly(db_path)
        && let Ok(mut stmt) = conn.prepare(
            "SELECT id, classId, level, locX, locY, locZ FROM characters WHERE name != 'HeadlessChar2' ORDER BY level DESC LIMIT 200",
        )
        && let Ok(rows) = stmt.query_map([], |r| {
            Ok(LiveBotSpot {
                id: r.get::<_, i64>(0)? as i32,
                class_id: r.get::<_, i64>(1)? as i32,
                level: r.get::<_, i64>(2)? as i32,
                x: r.get::<_, f64>(3)?.round() as i32,
                y: r.get::<_, f64>(4)?.round() as i32,
                z: r.get::<_, f64>(5)?.round() as i32,
                hunting: true,
            })
        })
    {
        for row in rows.flatten() {
            out.push(row);
        }
    }

    out
}

fn read_char_levels_readonly(db_path: &Path) -> HashMap<i32, i32> {
    let mut map = HashMap::new();
    let Ok(conn) = open_db_readonly(db_path) else {
        return map;
    };
    let Ok(mut stmt) = conn.prepare("SELECT id, level FROM characters") else {
        return map;
    };
    let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)? as i32, r.get::<_, i64>(1)? as i32)))
    else {
        return map;
    };
    for (id, lv) in rows.flatten() {
        map.insert(id, lv);
    }
    map
}

fn run_live_bot_wire_realism(config: &OracleConfig, ctx: &mut OracleCtx) {
    let _slot = config.acquire_server_slot();
    let env = oracle_env_with_geodata(&config.data_dir);
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(bot_realism_ini_content().to_string()),
        require_observer: true,
        temp_prefix: "l2-true-c4-tcp-bots-",
        ..HarnessOptions::default()
    };

    let mut harness = match ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(35),
        &env,
    ) {
        Ok(h) => h,
        Err(err) => {
            ctx.fail(
                "true_c4_tcp::live_bot_wire_realism",
                GROUP,
                Some("TON14/L2Solo#492"),
                None,
                format!("Failed spawning bot-enabled server: {err}"),
                None,
            );
            return;
        }
    };

    let startup_tail = harness.log_tail();
    if harness.saw_bots_disabled_ready() || startup_tail.contains("bots=disabled") {
        ctx.fail(
            "true_c4_tcp::live_bot_wire_realism",
            GROUP,
            Some("TON14/L2Solo#492"),
            None,
            format!(
                "Binary '{}' was compiled with bots disabled (bots=disabled); pass a full bot-enabled l2-server binary via --binary",
                config.binary_path.display()
            ),
            Some(startup_tail),
        );
        harness.shutdown();
        return;
    }

    let game_port = harness.game_port();
    let obs_port = harness.observer_port();
    let db_path = harness.db_path().to_path_buf();
    let timeout = config.timeout;

    if let Err(err) = ensure_char(game_port, "headless_2", "HeadlessChar2", timeout) {
        ctx.fail(
            "true_c4_tcp::live_bot_wire_realism",
            GROUP,
            Some("TON14/L2Solo#492"),
            None,
            format!("ensure_char failed: {err}"),
            Some(harness.log_tail()),
        );
        harness.shutdown();
        return;
    }

    let (mut client, _ui) = match login_and_read(game_port, "headless_2", true, 150, timeout) {
        Ok(pair) => pair,
        Err(err) => {
            ctx.fail(
                "true_c4_tcp::live_bot_wire_realism",
                GROUP,
                Some("TON14/L2Solo#492"),
                None,
                format!("login failed: {err}"),
                Some(harness.log_tail()),
            );
            harness.shutdown();
            return;
        }
    };

    if let Err(err) = open_admin_panel(&mut client, timeout) {
        ctx.fail(
            "true_c4_tcp::live_bot_wire_realism",
            GROUP,
            Some("TON14/L2Solo#492"),
            None,
            format!("open_admin_panel failed: {err}"),
            Some(harness.log_tail()),
        );
        let _ = client.logout_and_close_ack(timeout);
        harness.shutdown();
        return;
    }

    let npc_undead_map = load_npc_undead_map(&config.data_dir);

    // Wait up to 7s for cold bots to seed & populate in Dion/Gludio hunting grounds.
    let wait_deadline = Instant::now() + Duration::from_secs(7);
    let mut bot_spots = Vec::new();
    while Instant::now() < wait_deadline {
        bot_spots = query_live_bot_spots(obs_port, &db_path);
        if bot_spots.iter().any(|b| b.level >= 20) && bot_spots.len() >= 20 {
            break;
        }
        client.pump(Duration::from_millis(400));
    }

    // Choose up to 4 distinct bot clusters prioritizing Lv 20+ hunting mage/caster bots
    // in Dion/Gludio hunting grounds so we reliably observe both Lv 20+ CharInfo and MagicSkillUse(0x48).
    let mut watch_points: Vec<(i32, i32, i32)> = Vec::new();
    let mut ranked = bot_spots.clone();
    ranked.sort_by_key(|b| {
        let in_dion_gludio = (-30_000..=45_000).contains(&b.x) && (100_000..=170_000).contains(&b.y);
        let lv20 = b.level >= 20;
        let is_mage = is_mage_caster_class(b.class_id);
        (
            std::cmp::Reverse(lv20 && is_mage && b.hunting),
            std::cmp::Reverse(lv20 && b.hunting),
            std::cmp::Reverse(is_mage && b.hunting),
            std::cmp::Reverse(lv20),
            std::cmp::Reverse(in_dion_gludio),
            std::cmp::Reverse(b.level),
        )
    });
    for b in &ranked {
        if watch_points
            .iter()
            .all(|&(wx, wy, _)| dist_2d(wx, wy, b.x, b.y) > 1500.0)
        {
            watch_points.push((b.x, b.y, b.z));
            if watch_points.len() >= 4 {
                break;
            }
        }
    }
    if watch_points.is_empty() {
        // Fallback known Dion & Gludio hunting grounds if snapshot hadn't exposed bots yet.
        watch_points.push((17_500, 148_500, -3_200)); // Dion Hills
        watch_points.push((-18_500, 134_500, -3_700)); // Gludio outskirts
    }

    let my_id = client.actor_id().unwrap_or(0);
    let mut observed_bots: BTreeMap<i32, CharInfoEquipment> = BTreeMap::new();
    let mut npc_obj_to_tpl: HashMap<i32, i32> = HashMap::new();
    let mut bot_casts: Vec<(i32, i32, i32, i32)> = Vec::new(); // (actor, target, skill_id, level)
    let mut bot_attacks: usize = 0;

    let sniff_per_spot = Duration::from_millis(4500);
    let total_sniff_deadline = Instant::now() + Duration::from_secs(20);

    for &(wx, wy, wz) in &watch_points {
        if Instant::now() >= total_sniff_deadline {
            break;
        }
        let Ok(seq_spot) = teleport_and_sync(&mut client, wx, wy, wz, timeout) else {
            continue;
        };
        let spot_end = (Instant::now() + sniff_per_spot).min(total_sniff_deadline);
        let mut cursor = seq_spot;
        while Instant::now() < spot_end {
            client.pump(Duration::from_millis(250));
            for pkt in client.packets_from(cursor) {
                cursor = pkt.seq.saturating_add(1);
                match pkt.opcode {
                    Some(0x03) => {
                        if let Some(ci) = decode_char_info_equipment(&pkt.body)
                            && ci.actor_id != my_id
                        {
                            observed_bots.insert(ci.actor_id, ci);
                        }
                    }
                    Some(0x16) => {
                        if let Ok(nh) = decode_npc_info_header(&pkt.body) {
                            npc_obj_to_tpl.insert(nh.object_id, nh.template_id);
                        }
                    }
                    Some(0x48) => {
                        if let Ok(msu) = decode_magic_skill_use(&pkt.body)
                            && msu.actor_id != my_id
                            && observed_bots.contains_key(&msu.actor_id)
                        {
                            bot_casts.push((
                                msu.actor_id,
                                msu.target_id,
                                msu.skill_id,
                                msu.skill_level,
                            ));
                        }
                    }
                    Some(0x05) => {
                        if let Ok(atk) = decode_attack_packet(&pkt.body)
                            && atk.attacker_id != my_id
                            && observed_bots.contains_key(&atk.attacker_id)
                        {
                            bot_attacks += 1;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // Gather read-only character levels from SQLite + observer snapshot for observed CharInfo bots.
    let mut levels_by_id = read_char_levels_readonly(&db_path);
    for b in &bot_spots {
        levels_by_id.entry(b.id).or_insert(b.level);
    }

    let mut violations = Vec::new();

    // 1. Positive controls (anti-vacuous): MUST observe BOTH >= 1 real bot MagicSkillUse(0x48)
    //    cast AND >= 1 Lv 20+ bot in CharInfo(0x03) — fail explicitly as inconclusive otherwise!
    if bot_casts.is_empty() {
        violations.push(format!(
            "inconclusive sniff: observed {} bots in CharInfo(0x03) and {} Attack(0x05) swings across {} spot(s) but 0 MagicSkillUse(0x48) casts",
            observed_bots.len(),
            bot_attacks,
            watch_points.len()
        ));
    }

    // 2. Check every observed bot MagicSkillUse(0x48) cast for illegal C4 skills!
    let mut illegal_casts: HashSet<String> = HashSet::new();
    for &(actor_id, target_id, skill_id, skill_lv) in &bot_casts {
        let bot_name = observed_bots
            .get(&actor_id)
            .map(|b| b.name.as_str())
            .unwrap_or("?");
        let semantic = resolve_rule(skill_id, skill_lv, "", 0.0, 0.0, true, 600.0);

        // Undead-only skill cast at non-undead mob
        if (UNDEAD_ONLY_EXPLICIT_IDS.contains(&skill_id) || semantic.undead_only)
            && let Some(&tpl_id) = npc_obj_to_tpl.get(&target_id)
        {
            let is_undead = npc_undead_map.get(&tpl_id).copied().unwrap_or(false);
            if !is_undead {
                illegal_casts.insert(format!(
                    "bot {bot_name}({actor_id}) cast undead-only skill {skill_id} at non-undead npc tpl={tpl_id}"
                ));
            }
        }
        // 1-hour elemental seed combo skills (1288..=1294)
        if SEED_COMBO_SKILL_IDS.contains(&skill_id)
            || semantic
                .condition
                .as_ref()
                .is_some_and(|c| !c.elemental_seeds.is_empty())
        {
            illegal_casts.insert(format!(
                "bot {bot_name}({actor_id}) cast seed-combo skill {skill_id}"
            ));
        }
        // Death Spike (1148)
        if skill_id == DEATH_SPIKE_SKILL_ID {
            illegal_casts.insert(format!(
                "bot {bot_name}({actor_id}) cast Death Spike (1148)"
            ));
        }
        // 30s reuse Shadow Spark (1266) / Solar Spark (1264)
        if LONG_REUSE_SPARK_IDS.contains(&skill_id) {
            illegal_casts.insert(format!(
                "bot {bot_name}({actor_id}) cast 30s-reuse Spark skill {skill_id}"
            ));
        }
    }
    for msg in illegal_casts.into_iter().take(12) {
        violations.push(msg);
    }

    // 3. Check every observed Lv 20+ bot in CharInfo(0x03) for starter Lv 1 weapon/armor!
    let mut lv20_bots_checked = 0usize;
    let mut starter_gear_bots = Vec::new();
    for ci in observed_bots.values() {
        let is_non_starter_class = !STARTER_CLASS_IDS.contains(&ci.class_id);
        let db_lv = levels_by_id.get(&ci.actor_id).copied().unwrap_or(0);
        let is_lv20_plus = db_lv >= 20 || is_non_starter_class;
        if !is_lv20_plus {
            continue;
        }
        lv20_bots_checked += 1;
        let starter_weapon = ci.weapon_id == 0 || STARTER_WEAPON_IDS.contains(&ci.weapon_id);
        let starter_chest = ci.chest_id == 0 || STARTER_ARMOR_IDS.contains(&ci.chest_id);
        let starter_pants = ci.pants_id != 0 && STARTER_ARMOR_IDS.contains(&ci.pants_id);
        if starter_weapon || starter_chest || starter_pants {
            starter_gear_bots.push(format!(
                "{}(id={},cls={},lv={},wpn={},chest={},pants={})",
                ci.name, ci.actor_id, ci.class_id, db_lv, ci.weapon_id, ci.chest_id, ci.pants_id
            ));
        }
    }
    if lv20_bots_checked == 0 {
        violations.push(format!(
            "inconclusive sniff: observed {} bots in CharInfo(0x03) across {} spot(s) but 0 Lv 20+ bots",
            observed_bots.len(),
            watch_points.len()
        ));
    }
    if !starter_gear_bots.is_empty() {
        violations.push(format!(
            "{}/{} Lv 20+ bots wearing starter/empty Lv 1 gear in CharInfo(0x03): {}",
            starter_gear_bots.len(),
            lv20_bots_checked,
            starter_gear_bots
                .iter()
                .take(8)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }

    let _ = client.logout_and_close_ack(timeout);
    let tail = harness.log_tail();
    harness.shutdown();

    if violations.is_empty() {
        ctx.pass(
            "true_c4_tcp::live_bot_wire_realism",
            GROUP,
            format!(
                "Observed {} bots ({} Lv 20+), {} MagicSkillUse(0x48) casts, {} Attack(0x05) swings across {} spot(s): 0 illegal casts, 0 starter-gear Lv 20+ bots",
                observed_bots.len(),
                lv20_bots_checked,
                bot_casts.len(),
                bot_attacks,
                watch_points.len()
            ),
        );
    } else {
        ctx.fail(
            "true_c4_tcp::live_bot_wire_realism",
            GROUP,
            Some("TON14/L2Solo#492"),
            None,
            format!(
                "Live bot wire realism caught {} violation(s) [bots={}, lv20+={}, casts={}, attacks={}]: {}",
                violations.len(),
                observed_bots.len(),
                lv20_bots_checked,
                bot_casts.len(),
                bot_attacks,
                violations.join(" | ")
            ),
            Some(tail),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_char_info_equipment_reads_paperdoll_ids() {
        let mut ints = [0i32; l2_c4_protocol::entity_responses::CHAR_INFO_INTS_LEN];
        ints[0] = 17_500;
        ints[1] = 148_500;
        ints[2] = -3_200;
        ints[4] = 9001;
        ints[7] = 12; // Sorcerer
        ints[9] = 6; // Apprentice's Wand
        ints[12] = 425; // Apprentice's Tunic
        ints[13] = 461; // Apprentice's Stockings
        let f64s = [1.0, 1.0, 8.0, 23.0];
        let body = l2_c4_protocol::entity_responses::encode_char_info(
            &ints,
            &f64s,
            "BotMage",
            "",
            &[],
        );
        let decoded = decode_char_info_equipment(&body).expect("decode char_info");
        assert_eq!(decoded.actor_id, 9001);
        assert_eq!(decoded.name, "BotMage");
        assert_eq!(decoded.class_id, 12);
        assert_eq!(decoded.weapon_id, 6);
        assert_eq!(decoded.chest_id, 425);
        assert_eq!(decoded.pants_id, 461);

        let ds = l2_c4_protocol::game_responses::encode_dest_selected(555, -2);
        assert_eq!(decode_dest_selected_id(&ds), Some(555));
        let mtp = l2_c4_protocol::game_responses::encode_move_to_pawn(
            10, 20, 54, 1, 2, 3,
        );
        assert_eq!(decode_move_to_pawn_pair(&mtp), Some((10, 20, 54)));
        let mtl = l2_c4_protocol::game_responses::encode_move_to_location(
            10, 100, 200, -3000, 10, 20, -3000,
        );
        let dm = decode_move_to_location(&mtl).expect("decode move_to_location");
        assert_eq!((dm.actor_id, dm.to_x, dm.to_y, dm.from_x), (10, 100, 200, 10));
    }
}
