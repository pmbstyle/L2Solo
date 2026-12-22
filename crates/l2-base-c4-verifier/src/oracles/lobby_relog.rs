//! Group 1 live TCP oracle: `lobby_relog_macros_shortcuts`.
//!
//! Verifies against a freshly bootstrapped isolated zero-bot `l2-server`:
//! - Auth -> Game -> Char create -> EnterWorld (`UserInfo`, coords, HP/MP/CP, initial items)
//! - Shortcut bar create/persist/remove across relog (`0x33` / `0x44` / `0x45` / `0x35`) + negative control
//! - Macro create/persist/delete across relog (`0xc1` / `0xe7` / `0xc2`) + negative control
//! - Buff persistence in `characters.effects` across `.admin` -> `admin-full-buff` -> logout -> relogin
//!   (`AbnormalStatusUpdate 0x7f`, read-only SQLite inspection; fails loudly on missing column or SQL error)
//! - Rapid 3-cycle relog persistence (`TON14/L2Solo#485`) with `item_count > 0` guard and 0 server errors

use std::path::Path;
use std::time::{Duration, Instant};

use l2_c4_protocol::wire::PacketWriter;
use serde_json::Value;

use crate::oracles::{
    open_db_readonly, oracle_base_ini_content, oracle_env, OracleConfig, OracleCtx,
    OracleModuleResult,
};
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{ensure_char, latest_user_info, login_and_read};
use crate::wire_client::{decode_items_list, decode_macro_list, decode_shortcut_init, C4WireClient};

const GROUP: &str = "lobby_relog_macros_shortcuts";
const ACCOUNT: &str = "headless_1";
const CHAR_NAME: &str = "HeadlessChar1";

fn send_add_shortcut(
    client: &mut C4WireClient,
    kind: i32,
    slot: i32,
    id: i32,
    unknown: i32,
) -> Result<(), String> {
    let mut w = PacketWriter::new(0x33);
    w.write_d(kind);
    w.write_d(slot);
    w.write_d(id);
    w.write_d(unknown);
    client.send_packet(w)
}

fn send_remove_shortcut(client: &mut C4WireClient, slot: i32) -> Result<(), String> {
    let mut w = PacketWriter::new(0x35);
    w.write_d(slot);
    client.send_packet(w)
}

fn send_macro_make(
    client: &mut C4WireClient,
    id: i32,
    name: &str,
    descr: &str,
    acronym: &str,
    icon: u8,
    commands: &[(u8, u8, i32, u8, &str)],
) -> Result<(), String> {
    let count = u8::try_from(commands.len())
        .map_err(|_| format!("macro command count exceeds u8: {}", commands.len()))?;
    let mut w = PacketWriter::new(0xc1);
    w.write_d(id);
    w.write_s(name);
    w.write_s(descr);
    w.write_s(acronym);
    w.write_c(icon);
    w.write_c(count);
    for &(entry, cmd_type, d1, d2, cmd) in commands {
        w.write_c(entry);
        w.write_c(cmd_type);
        w.write_d(d1);
        w.write_c(d2);
        w.write_s(cmd);
    }
    client.send_packet(w)
}

fn send_macro_delete(client: &mut C4WireClient, macro_id: i32) -> Result<(), String> {
    let mut w = PacketWriter::new(0xc2);
    w.write_d(macro_id);
    client.send_packet(w)
}

fn decode_shortcut_register(body: &[u8]) -> Option<(i32, i32, i32)> {
    if body.len() < 13 || body[0] != 0x44 {
        return None;
    }
    let kind = i32::from_le_bytes([body[1], body[2], body[3], body[4]]);
    let slot = i32::from_le_bytes([body[5], body[6], body[7], body[8]]);
    let id = i32::from_le_bytes([body[9], body[10], body[11], body[12]]);
    Some((kind, slot, id))
}

fn char_id_ro(db_path: &Path, char_name: &str) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT id FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only lookup char '{char_name}': {e}"))
}

fn has_shortcut_row_ro(
    db_path: &Path,
    char_name: &str,
    kind: i32,
    slot: i32,
    id: i32,
) -> Result<bool, String> {
    let char_id = char_id_ro(db_path, char_name)?;
    let conn = open_db_readonly(db_path)?;
    let cnt: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM shortcuts WHERE characterId = ?1 AND kind = ?2 AND slot = ?3 AND id = ?4",
            rusqlite::params![char_id, kind, slot, id],
            |r| r.get(0),
        )
        .map_err(|e| format!("read-only check shortcut row: {e}"))?;
    Ok(cnt > 0)
}

fn count_char_rows_ro(db_path: &Path, table: &str, char_name: &str) -> Result<i64, String> {
    let char_id = char_id_ro(db_path, char_name)?;
    let conn = open_db_readonly(db_path)?;
    let sql = match table {
        "items" => "SELECT COUNT(*) FROM items WHERE characterId = ?1",
        "macros" => "SELECT COUNT(*) FROM macros WHERE characterId = ?1",
        _ => return Err(format!("Unsupported table: {table}")),
    };
    conn.query_row(sql, rusqlite::params![char_id], |r| r.get(0))
        .map_err(|e| format!("read-only count {table}: {e}"))
}

fn read_char_effects_ro(db_path: &Path, char_name: &str) -> Result<String, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(effects, '') FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only query characters.effects for '{char_name}': {e}"))
}

fn count_effects_json_entries(raw: &str) -> Result<usize, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(0);
    }
    let val: Value =
        serde_json::from_str(trimmed).map_err(|e| format!("invalid characters.effects JSON: {e}"))?;
    match val {
        Value::Array(arr) => Ok(arr.len()),
        other => Err(format!(
            "expected JSON array in characters.effects, got {other}"
        )),
    }
}

pub fn run(config: &OracleConfig) -> OracleModuleResult {
    let start = Instant::now();
    let mut ctx = OracleCtx::new("lobby_relog");
    let env = oracle_env();
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(oracle_base_ini_content().to_string()),
        require_observer: false,
        temp_prefix: "l2-oracle-lobby-",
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
            ctx.fail(
                "lobby_relog::server_boot",
                GROUP,
                None,
                None,
                "Failed to spawn isolated base-game l2-server",
                Some(err),
            );
            return ctx.into_result(
                &[GROUP],
                u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    };

    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();
    let timeout = config.timeout;

    // 1. Auth -> Game -> Create char -> EnterWorld
    if let Err(err) = ensure_char(game_port, ACCOUNT, CHAR_NAME, timeout) {
        ctx.fail(
            "lobby_relog::char_create",
            GROUP,
            None,
            None,
            "Failed to create character over TCP",
            Some(err),
        );
        ctx.server_log_tail = Some(harness.log_tail());
        harness.shutdown();
        return ctx.into_result(
            &[GROUP],
            u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        );
    }

    let (mut client, ui) = match login_and_read(game_port, ACCOUNT, true, 400, timeout) {
        Ok(pair) => pair,
        Err(err) => {
            ctx.fail(
                "lobby_relog::enter_world",
                GROUP,
                None,
                None,
                "EnterWorld failed",
                Some(err),
            );
            ctx.server_log_tail = Some(harness.log_tail());
            harness.shutdown();
            return ctx.into_result(
                &[GROUP],
                u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    };

    let base_loc = (ui.x, ui.y, ui.z);
    let base_hp = ui.hp.unwrap_or(0);
    let base_mp = ui.mp.unwrap_or(0);
    let item_count = client
        .packet_log()
        .iter()
        .rev()
        .find(|p| p.opcode == Some(0x1b))
        .and_then(|p| decode_items_list(&p.body).ok())
        .map_or(0, |il| il.items.len());

    if ui.level == Some(1) && base_hp > 0 && base_mp > 0 && item_count > 0 {
        ctx.pass(
            "lobby_relog::enter_world",
            GROUP,
            format!(
                "EnterWorld ok: level=1 hp={base_hp} mp={base_mp} loc={base_loc:?} items={item_count}"
            ),
        );
    } else {
        ctx.fail(
            "lobby_relog::enter_world",
            GROUP,
            None,
            None,
            "Unexpected initial EnterWorld state",
            Some(format!(
                "level={:?} hp={base_hp} mp={base_mp} items={item_count}",
                ui.level
            )),
        );
    }

    // 2. Shortcut bar negative control + register (FIFO barrier: send invalid 120 immediately before valid slot 0)
    let seq_sc = client.next_seq();
    let sc_neg_send = send_add_shortcut(&mut client, 3, 120, 0, 0);
    let sc_pos_res = sc_neg_send
        .and_then(|()| send_add_shortcut(&mut client, 3, 0, 2, 0))
        .and_then(|()| {
            client.wait_packet(seq_sc, timeout, |p| {
                p.opcode == Some(0x44) && decode_shortcut_register(&p.body) == Some((3, 0, 2))
            })
        });
    let mut invalid_sc_replies = Vec::new();
    for p in client.packets_from(seq_sc).filter(|p| p.opcode == Some(0x44)) {
        match decode_shortcut_register(&p.body) {
            Some((3, 0, 2)) => {}
            Some(other) => invalid_sc_replies.push(format!("unexpected_0x44={other:?}")),
            None => invalid_sc_replies.push(format!("malformed_0x44(len={})", p.body.len())),
        }
    }
    if invalid_sc_replies.is_empty() && sc_pos_res.is_ok() {
        ctx.pass(
            "lobby_relog::shortcut_invalid_slot_rejected",
            GROUP,
            "Invalid shortcut slot 120 rejected (no 0x44 before valid slot 0 barrier)",
        );
    } else {
        ctx.fail(
            "lobby_relog::shortcut_invalid_slot_rejected",
            GROUP,
            None,
            None,
            "Invalid shortcut slot 120 check failed",
            Some(format!(
                "invalid_replies={invalid_sc_replies:?} pos_res={sc_pos_res:?}"
            )),
        );
    }
    let shortcut_created = match sc_pos_res.and_then(|p| {
        decode_shortcut_register(&p.body)
            .ok_or_else(|| "Malformed ShortCutRegister (0x44)".to_string())
    }) {
        Ok((3, 0, 2)) => {
            ctx.pass(
                "lobby_relog::shortcut_register",
                GROUP,
                "ShortCutRegister (0x44) confirmed kind=3 slot=0 id=2",
            );
            true
        }
        Ok(got) => {
            ctx.fail(
                "lobby_relog::shortcut_register",
                GROUP,
                None,
                None,
                "ShortCutRegister field mismatch",
                Some(format!("expected (3,0,2), got {got:?}")),
            );
            false
        }
        Err(err) => {
            ctx.fail(
                "lobby_relog::shortcut_register",
                GROUP,
                None,
                None,
                "Failed to register shortcut over TCP",
                Some(err),
            );
            false
        }
    };

    // 3. Macro negative control + create (FIFO barrier: send invalid empty-name macro immediately before valid macro)
    let seq_mac = client.next_seq();
    let mac_neg_send = send_macro_make(&mut client, 0, "", "empty name", "EMP", 0, &[]);
    let created_macro = mac_neg_send
        .and_then(|()| {
            send_macro_make(
                &mut client,
                0,
                "OracleMac",
                "Verifier macro",
                "ORA",
                2,
                &[(1, 3, 0, 0, "/target HeadlessChar1")],
            )
        })
        .and_then(|()| client.wait_packet(seq_mac, timeout, |p| p.opcode == Some(0xe7)))
        .and_then(|p| decode_macro_list(&p.body).map_err(|e| format!("decode MacroList: {e:?}")));

    let mut invalid_mac_replies = Vec::new();
    for p in client.packets_from(seq_mac).filter(|p| p.opcode == Some(0xe7)) {
        match decode_macro_list(&p.body) {
            Ok(pkt) => {
                if pkt
                    .entry
                    .as_ref()
                    .is_none_or(|e| e.name.is_empty() || e.descr == "empty name")
                {
                    invalid_mac_replies.push(match pkt.entry {
                        Some(e) => format!("id={} name={:?}", e.id, e.name),
                        None => "entry=None".to_string(),
                    });
                }
            }
            Err(err) => {
                invalid_mac_replies.push(format!("malformed_0xe7({err:?}, len={})", p.body.len()));
            }
        }
    }
    if invalid_mac_replies.is_empty() && created_macro.is_ok() {
        ctx.pass(
            "lobby_relog::macro_invalid_rejected",
            GROUP,
            "Invalid empty-name macro ignored (no 0xe7 before valid macro barrier)",
        );
    } else {
        ctx.fail(
            "lobby_relog::macro_invalid_rejected",
            GROUP,
            None,
            None,
            "Invalid empty-name macro check failed",
            Some(format!(
                "invalid_replies={invalid_mac_replies:?} pos_ok={}",
                created_macro.is_ok()
            )),
        );
    }

    let created_macro_id = match created_macro {
        Ok(pkt) => {
            if let Some(entry) = pkt.entry.as_ref().filter(|e| {
                e.id >= 1000
                    && e.name == "OracleMac"
                    && e.commands
                        .iter()
                        .any(|c| c.cmd_type == 3 && c.command == "/target HeadlessChar1")
            }) {
                ctx.pass(
                    "lobby_relog::macro_create",
                    GROUP,
                    format!("MacroList (0xe7) confirmed id={} name=OracleMac", entry.id),
                );
                Some(entry.id)
            } else {
                ctx.fail(
                    "lobby_relog::macro_create",
                    GROUP,
                    None,
                    None,
                    "MacroList payload did not match created macro",
                    Some(format!("count={} entry={:?}", pkt.count, pkt.entry)),
                );
                None
            }
        }
        Err(err) => {
            ctx.fail(
                "lobby_relog::macro_create",
                GROUP,
                None,
                None,
                "Failed to create macro over TCP",
                Some(err),
            );
            None
        }
    };

    // Relog to verify shortcut & macro persistence
    let _ = client.logout_and_close(timeout);
    let (mut client, _ui2) = match login_and_read(game_port, ACCOUNT, true, 400, timeout) {
        Ok(pair) => pair,
        Err(err) => {
            ctx.fail(
                "lobby_relog::relogin_persistence",
                GROUP,
                Some("TON14/L2Solo#485"),
                None,
                "Relogin failed after creating shortcut & macro",
                Some(err),
            );
            ctx.server_log_tail = Some(harness.log_tail());
            harness.shutdown();
            return ctx.into_result(
                &[GROUP],
                u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    };

    let restored_sc = client
        .packet_log()
        .iter()
        .rev()
        .find(|p| p.opcode == Some(0x45))
        .and_then(|p| decode_shortcut_init(&p.body).ok())
        .is_some_and(|init| {
            init.shortcuts
                .iter()
                .any(|s| s.kind == 3 && s.slot == 0 && s.id == 2)
        });
    if restored_sc {
        ctx.pass(
            "lobby_relog::shortcut_relog_persist",
            GROUP,
            "ShortCutInit (0x45) restored kind=3 slot=0 id=2 after relog",
        );
    } else {
        ctx.fail(
            "lobby_relog::shortcut_relog_persist",
            GROUP,
            None,
            None,
            "Shortcut kind=3 slot=0 id=2 did not survive relog",
            None,
        );
    }

    let restored_macro = created_macro_id.is_some_and(|mid| {
        client
            .packet_log()
            .iter()
            .filter(|p| p.opcode == Some(0xe7))
            .filter_map(|p| decode_macro_list(&p.body).ok())
            .filter_map(|pkt| pkt.entry)
            .any(|e| e.id == mid && e.name == "OracleMac")
    });
    if restored_macro {
        ctx.pass(
            "lobby_relog::macro_relog_persist",
            GROUP,
            "MacroList (0xe7) restored OracleMac after relog",
        );
    } else {
        ctx.fail(
            "lobby_relog::macro_relog_persist",
            GROUP,
            None,
            None,
            "Macro OracleMac did not survive relog",
            None,
        );
    }

    // Remove shortcut & delete macro, collecting all cleanup errors into a single verdict.
    let mut cleanup_errors = Vec::new();
    if !shortcut_created || !restored_sc {
        cleanup_errors.push(format!(
            "shortcut precondition failed (created={shortcut_created}, restored={restored_sc})"
        ));
    } else if let Err(err) = send_remove_shortcut(&mut client, 0) {
        cleanup_errors.push(format!("RemoveShortcut (0x35) send failed: {err}"));
    }
    if !restored_macro {
        cleanup_errors.push(format!(
            "macro precondition failed (created={}, restored={restored_macro})",
            created_macro_id.is_some()
        ));
    } else if let Some(mid) = created_macro_id {
        let seq_del = client.next_seq();
        if let Err(err) = send_macro_delete(&mut client, mid)
            .and_then(|()| client.wait_packet(seq_del, timeout, |p| p.opcode == Some(0xe7)).map(|_| ()))
        {
            cleanup_errors.push(format!("MacroDelete (0xc2) failed: {err}"));
        }
    }
    client.pump(Duration::from_millis(200));

    // 4. Buff persistence via real `.admin` -> `admin-full-buff` -> logout -> inspect `characters.effects` -> relogin `0x7f`
    let pre_buff_effects = read_char_effects_ro(&db_path, CHAR_NAME)
        .and_then(|raw| count_effects_json_entries(&raw).map(|n| (raw, n)));
    let buff_send = client
        .say(".admin", 0, None)
        .and_then(|()| {
            client.pump(Duration::from_millis(250));
            client.bypass("admin-full-buff")
        });
    client.pump(Duration::from_millis(450));
    let _ = client.logout_and_close(timeout);

    if shortcut_created {
        match has_shortcut_row_ro(&db_path, CHAR_NAME, 3, 0, 2) {
            Ok(false) => {}
            Ok(true) => cleanup_errors.push("shortcut (kind=3, slot=0, id=2) still present after delete".to_string()),
            Err(err) => cleanup_errors.push(format!("shortcut read-only check failed: {err}")),
        }
    }
    if created_macro_id.is_some() {
        match count_char_rows_ro(&db_path, "macros", CHAR_NAME) {
            Ok(0) => {}
            Ok(n) => cleanup_errors.push(format!("expected 0 macro rows after delete, found {n}")),
            Err(err) => cleanup_errors.push(format!("macro read-only check failed: {err}")),
        }
    }
    if cleanup_errors.is_empty() {
        ctx.pass(
            "lobby_relog::cleanup_persisted",
            GROUP,
            "Deleted shortcut (kind=3, slot=0, id=2) and macro removed from SQLite (read-only verified)",
        );
    } else {
        ctx.fail(
            "lobby_relog::cleanup_persisted",
            GROUP,
            None,
            None,
            "Shortcut or macro cleanup persistence check failed",
            Some(cleanup_errors.join("; ")),
        );
    }

    let post_buff_effects = read_char_effects_ro(&db_path, CHAR_NAME)
        .and_then(|raw| count_effects_json_entries(&raw).map(|n| (raw, n)));

    // 5. Rapid 3-cycle relog persistence check (TON14/L2Solo#485); also capture AbnormalStatusUpdate (0x7f) on cycle 1.
    let mut rapid_ok = true;
    let mut rapid_err = None;
    let mut relogin_abn_count: Option<usize> = None;
    for cycle in 1..=3 {
        match login_and_read(game_port, ACCOUNT, true, 150, timeout) {
            Ok((mut c, _)) => {
                if latest_user_info(c.packet_log()).is_none() {
                    rapid_ok = false;
                    rapid_err = Some(format!("cycle {cycle}: missing UserInfo"));
                }
                if cycle == 1 {
                    relogin_abn_count = c
                        .wait_packet(0, timeout, |p| p.opcode == Some(0x7f) && p.body.len() >= 3)
                        .ok()
                        .and_then(|p| {
                            let count = i16::from_le_bytes([p.body[1], p.body[2]]);
                            let count_usize = usize::try_from(count).ok()?;
                            let min_len = 3usize.checked_add(count_usize.checked_mul(10)?)?;
                            (p.body.len() >= min_len).then_some(count_usize)
                        });
                }
                c.close_now();
            }
            Err(err) => {
                rapid_ok = false;
                rapid_err = Some(format!("cycle {cycle}: {err}"));
                break;
            }
        }
    }

    match (pre_buff_effects, buff_send, post_buff_effects, relogin_abn_count) {
        (Err(err), _, _, _) => {
            ctx.fail(
                "lobby_relog::admin_buff_persisted",
                GROUP,
                Some("TON14/L2Solo#293"),
                Some("effect.expiry_persistence"),
                "Failed reading pre-buff characters.effects read-only",
                Some(err),
            );
        }
        (Ok((pre_raw, pre_n)), _, _, _) if pre_n != 0 => {
            ctx.fail(
                "lobby_relog::admin_buff_persisted",
                GROUP,
                Some("TON14/L2Solo#293"),
                Some("effect.expiry_persistence"),
                "Expected empty characters.effects before admin-full-buff",
                Some(format!("pre_count={pre_n} effects={pre_raw:?}")),
            );
        }
        (Ok(_), Err(err), _, _) => {
            ctx.fail(
                "lobby_relog::admin_buff_persisted",
                GROUP,
                Some("TON14/L2Solo#293"),
                Some("effect.expiry_persistence"),
                "Failed triggering admin-full-buff over TCP",
                Some(err),
            );
        }
        (Ok(_), Ok(()), Err(err), _) => {
            ctx.fail(
                "lobby_relog::admin_buff_persisted",
                GROUP,
                Some("TON14/L2Solo#293"),
                Some("effect.expiry_persistence"),
                "Failed reading post-buff characters.effects read-only",
                Some(err),
            );
        }
        (Ok(_), Ok(()), Ok((raw, count)), Some(abn)) if count > 0 && abn > 0 => {
            ctx.pass_with_rule(
                "lobby_relog::admin_buff_persisted",
                GROUP,
                "effect.expiry_persistence",
                format!(
                    "admin-full-buff transitioned characters.effects 0 -> {count} (len={}) and relogin restored AbnormalStatusUpdate(0x7f) count={abn}",
                    raw.len()
                ),
            );
        }
        (Ok(_), Ok(()), Ok((raw, count)), abn) => {
            ctx.fail(
                "lobby_relog::admin_buff_persisted",
                GROUP,
                Some("TON14/L2Solo#293"),
                Some("effect.expiry_persistence"),
                "admin-full-buff did not persist and restore buffs across logout+relogin",
                Some(format!("post_count={count} relogin_0x7f={abn:?} effects={raw:?}")),
            );
        }
    }

    ctx.gap(
        "lobby_relog::buff_and_effect_relog_persistence",
        GROUP,
        Some("TON14/L2Solo#293"),
        Some("effect.expiry_persistence"),
        "Full DoT/debuff/cooldown expiry relogin persistence matrix remains unverified",
        None,
    );
    let final_items_res = count_char_rows_ro(&db_path, "items", CHAR_NAME);
    let expected_items = i64::try_from(item_count).unwrap_or(i64::MAX);
    match final_items_res {
        Ok(final_items)
            if rapid_ok
                && item_count > 0
                && final_items == expected_items
                && harness.first_error_line().is_none() =>
        {
            ctx.pass(
                "lobby_relog::rapid_relog_3x",
                GROUP,
                format!("3-cycle rapid relog conserved {final_items} item rows with 0 server errors"),
            );
        }
        other => {
            ctx.fail(
                "lobby_relog::rapid_relog_3x",
                GROUP,
                Some("TON14/L2Solo#485"),
                None,
                "Rapid relog persistence or inventory conservation check failed",
                Some(format!(
                    "rapid_ok={rapid_ok} items={other:?}/{expected_items} err={rapid_err:?} server_err={:?}",
                    harness.first_error_line()
                )),
            );
        }
    }

    ctx.gap(
        "lobby_relog::concurrent_logout_race",
        GROUP,
        Some("TON14/L2Solo#485"),
        None,
        "Concurrent enter_world/logout persistence race under load remains tracked in TON14/L2Solo#485",
        None,
    );

    let stop = harness.stop_keep_db();
    if !stop.clean || stop.first_error_line.is_some() {
        ctx.fail(
            "lobby_relog::clean_shutdown",
            GROUP,
            None,
            None,
            "Server shutdown was not clean",
            Some(format!(
                "exit={:?} err={:?}",
                stop.exit_code, stop.first_error_line
            )),
        );
        ctx.server_log_tail = Some(harness.log_tail());
    } else {
        ctx.pass(
            "lobby_relog::clean_shutdown",
            GROUP,
            "Isolated server shut down cleanly (exit 0)",
        );
    }
    harness.shutdown();

    ctx.into_result(
        &[GROUP],
        u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
    )
}
