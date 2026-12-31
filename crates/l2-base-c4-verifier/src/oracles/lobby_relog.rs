//! Group 1 live TCP oracle: `lobby_relog_macros_shortcuts`.
//!
//! Verifies against a freshly bootstrapped isolated zero-bot `l2-server`:
//! - Auth -> Game -> Char create -> EnterWorld (`UserInfo`, coords, HP/MP/CP, initial items)
//! - Shortcut bar create/persist/remove across relog (`0x33` / `0x44` / `0x45` / `0x35`) + negative control
//! - Macro create/persist/delete across relog (`0xc1` / `0xe7` / `0xc2`) + negative control
//! - Buff persistence in `characters.effects` across `.admin` -> `admin-full-buff` -> logout -> relogin
//!   (`AbnormalStatusUpdate 0x7f`, read-only SQLite inspection; fails loudly on missing column or SQL error)
//! - Separate checks for buff expiry/count parity (Part A), `Self Heal (1216)` cooldown persist/restore/block/expiry
//!   (Part B), and canonical `Soul Cry (1001)` toggle persistence across logout/relogin (Part C, `TON14/L2Solo#293`)
//! - Rapid 3-cycle relog persistence + 5 barrier-synced `Logout (0x09)` vs `AuthLogin (0x08)` race cycles
//!   on walked `hot_world` position (`TON14/L2Solo#485`) with exact adena/item conservation and 0 server errors

use std::path::Path;
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use l2_c4_protocol::wire::PacketWriter;
use serde_json::Value;

use crate::oracles::parity_helpers::{
    admin_give_adena, admin_set_level, admin_shop_buy,
};
use crate::oracles::{
    open_db_readonly, oracle_base_ini_content, oracle_env, OracleConfig, OracleCtx,
    OracleModuleResult,
};
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::login_and_read;
use crate::oracles::c4_services_world::wait_macro_batch;
use crate::wire_client::{
    authenticate_login_server, decode_change_wait_type, decode_items_list, decode_macro_list,
    decode_shortcut_init, decode_shortcut_register, decode_speak, decode_user_info, C4WireClient,
    DEFAULT_BLOWFISH_KEY,
};

const GROUP: &str = "lobby_relog_macros_shortcuts";
const ACCOUNT: &str = "headless_1";
const CHAR_NAME: &str = "HeadlessChar1";
const ACCOUNT_MAGE: &str = "headless_2";
const CHAR_MAGE: &str = "HeadlessChar2";
const ACCOUNT_TOGGLE: &str = "headless_3";
const CHAR_TOGGLE: &str = "HeadlessChar3";
const ACCOUNT_BUFF_EXP: &str = "headless_4";
const CHAR_BUFF_EXP: &str = "HeadlessChar4";
const ACCOUNT_RACE: &str = "headless_5";
const CHAR_RACE: &str = "HeadlessChar5";
const SELF_HEAL_SKILL_ID: i32 = 1216;
const SOUL_CRY_SKILL_ID: i32 = 1001;
const DASH_SKILL_ID: i32 = 4;
const ADENA_ITEM_ID: i32 = 57;
const RACE_CYCLES: usize = 5;
const RACE_ADENA_PER_CYCLE: i64 = 10_000;
const RACE_WALK_STEP: i32 = 120;
const AUTH_PASS: &str = "HeadlessPass1";
const WRONG_PASS: &str = "WrongPass999";
const SWORD_OF_REVOLUTION_ID: i32 = 129;
const ENCHANT_WEAPON_D_ID: i32 = 955;
const WOODEN_ARROW_ID: i32 = 17;

fn oracle_strict_auth_ini_content() -> String {
    oracle_base_ini_content().replace("allowDirectZeroAuth = true", "allowDirectZeroAuth = false")
}

fn read_char_count_for_account_ro(db_path: &Path, account: &str) -> Result<i64, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COUNT(*) FROM characters WHERE username = ?1 COLLATE NOCASE",
        rusqlite::params![account],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only char count for '{account}': {e}"))
}

fn read_char_vitals_ro(db_path: &Path, char_name: &str) -> Result<(i64, i64, i64), String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(exp, 0), COALESCE(sp, 0), COALESCE(level, 1) FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .map_err(|e| format!("read-only vitals query for '{char_name}': {e}"))
}

fn run_login_server_auth_and_races_lobby(
    config: &OracleConfig,
    ctx: &mut OracleCtx,
    timeout: Duration,
) {
    let env = oracle_env();
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(oracle_strict_auth_ini_content()),
        require_observer: false,
        temp_prefix: "l2-oracle-d0-auth-",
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
                "lobby_relog::login_server_auth",
                GROUP,
                Some("TON14/L2Solo#492"),
                None,
                "Failed spawning allowDirectZeroAuth=false server",
                Some(err.clone()),
            );
            ctx.fail(
                "lobby_relog::races_starter_classes_lobby",
                GROUP,
                Some("TON14/L2Solo#492"),
                None,
                "Failed spawning allowDirectZeroAuth=false server",
                Some(err),
            );
            return;
        }
    };

    let auth_port = harness.auth_port();
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();

    // --- Contract: d0.login_server_auth ---
    let auth_res = (|| -> Result<String, String> {
        let acct = "headless_a1";
        let cname = "HeadlessAuth1";
        // Negative 1: direct zero-auth to game_port MUST be rejected.
        if C4WireClient::connect_direct_zero_auth("127.0.0.1", game_port, acct, Duration::from_secs(3)).is_ok() {
            return Err("Negative 1 failed: direct zero-auth succeeded with allowDirectZeroAuth=false".to_string());
        }
        // Negative 3: bogus PlayOk keys sent directly to GameServer MUST be rejected.
        let mut bogus = C4WireClient::connect_game_server("127.0.0.1", game_port, timeout)?;
        let b_seq = bogus.next_seq();
        bogus.game_auth_login(acct, 123_456, 654_321)?;
        if bogus.wait_char_select(b_seq, Duration::from_secs(2)).is_ok() {
            bogus.close_now();
            return Err("Negative 3 failed: bogus PlayOk keys reached CharSelectInfo".to_string());
        }
        bogus.close_now();

        // Positive: full LoginServer handshake -> GameServer AuthLogin -> Create -> EnterWorld.
        let mut c1 = C4WireClient::authenticate(
            "127.0.0.1",
            auth_port,
            Some(game_port),
            acct,
            AUTH_PASS,
            timeout,
        )?;
        let info = c1.wait_char_select(0, timeout)?;
        if info.chars.is_empty() {
            let _ = c1.create_char(cname, 0, 0, 0, 0, 0, 0, timeout)?;
        }
        let ui1 = c1.enter_world_wait_items(0, true, timeout)?;
        if ui1.name != cname || ui1.level != 1 || ui1.hp <= 0 {
            c1.close_now();
            return Err(format!("Positive LoginServer EnterWorld mismatch: {ui1:?}"));
        }

        // Negative 2: wrong password MUST receive LoginFail code 3.
        match authenticate_login_server(
            "127.0.0.1",
            auth_port,
            acct,
            WRONG_PASS,
            DEFAULT_BLOWFISH_KEY,
            timeout,
        ) {
            Ok(_) => {
                c1.close_now();
                return Err("Negative 2 failed: wrong password obtained PlayOk".to_string());
            }
            Err(err) if err.contains("LoginFail code 3") => {}
            Err(err) => {
                c1.close_now();
                return Err(format!("Negative 2 unexpected error (expected LoginFail code 3): {err}"));
            }
        }

        // Duplicate login kick: second valid LoginServer login on same account kicks c1 cleanly.
        let mut c2 = C4WireClient::authenticate(
            "127.0.0.1",
            auth_port,
            Some(game_port),
            acct,
            AUTH_PASS,
            timeout,
        )?;
        let info2 = c2.wait_char_select(0, timeout)?;
        if info2.chars.len() != 1 {
            c1.close_now();
            c2.close_now();
            return Err(format!("Duplicate login saw {} chars instead of 1", info2.chars.len()));
        }
        let ui2 = c2.enter_world(0, timeout)?;
        let kick_deadline = Instant::now() + Duration::from_secs(3);
        let mut c1_kicked = false;
        while Instant::now() < kick_deadline {
            match c1.poll_packet(Duration::from_millis(250)) {
                Err(_) => {
                    c1_kicked = true;
                    break;
                }
                Ok(Some(_)) => continue,
                Ok(None) => {
                    // Probe the socket when idle; a force-closed peer fails on write/read.
                    if c1.walk(ui1.x + 10, ui1.y, ui1.z, ui1.x, ui1.y, ui1.z).is_err() {
                        c1_kicked = true;
                        break;
                    }
                }
            }
        }
        c1.close_now();
        if !c1_kicked {
            c2.close_now();
            return Err("Duplicate login did not disconnect stale client 1".to_string());
        }
        // Verify client 2 remains healthy and playable after kick.
        c2.walk(ui2.x + 80, ui2.y, ui2.z, ui2.x, ui2.y, ui2.z)?;
        c2.pump(Duration::from_millis(200));
        c2.logout_and_close_ack(timeout)?;

        let db_chars = read_char_count_for_account_ro(&db_path, acct)?;
        if db_chars != 1 {
            return Err(format!("Expected 1 char row in DB for '{acct}', got {db_chars}"));
        }
        if let Some(err_line) = harness.first_error_line() {
            return Err(format!("Server logged error during auth test: {err_line}"));
        }
        Ok(format!(
            "allowDirectZeroAuth=false enforced, bogus PlayOk rejected, wrong password returned LoginFail(3), full Blowfish/RSA/PlayOk ok, duplicate login cleanly kicked stale session (db_chars=1)"
        ))
    })();
    match auth_res {
        Ok(msg) => ctx.pass("lobby_relog::login_server_auth", GROUP, msg),
        Err(err) => ctx.fail(
            "lobby_relog::login_server_auth",
            GROUP,
            Some("TON14/L2Solo#492"),
            None,
            "LoginServer auth / duplicate-kick contract failed",
            Some(err),
        ),
    }

    // --- Contract: d0.races_starter_classes_lobby ---
    let races_res = (|| -> Result<String, String> {
        // (race, class_id, name, STR, DEX, CON, INT, WIT, MEN)
        const STARTERS: &[(i32, i32, &str, i32, i32, i32, i32, i32, i32)] = &[
            (0, 0, "HlHumFtr", 40, 30, 43, 21, 11, 25),
            (0, 10, "HlHumMys", 22, 21, 27, 41, 20, 39),
            (1, 18, "HlElfFtr", 36, 35, 36, 23, 14, 26),
            (1, 25, "HlElfMys", 21, 24, 25, 37, 23, 40),
            (2, 31, "HlDelFtr", 41, 34, 32, 25, 12, 26),
            (2, 38, "HlDelMys", 23, 23, 24, 44, 19, 37),
            (3, 44, "HlOrcFtr", 40, 26, 47, 18, 12, 27),
            (3, 49, "HlOrcMys", 27, 24, 31, 31, 15, 42),
            (4, 53, "HlDwfFtr", 39, 29, 45, 20, 10, 27),
        ];

        let mut race_spawns: std::collections::BTreeMap<i32, (i32, i32)> = std::collections::BTreeMap::new();
        let mut r1 = C4WireClient::authenticate(
            "127.0.0.1",
            auth_port,
            Some(game_port),
            "headless_r1",
            AUTH_PASS,
            timeout,
        )?;
        let _ = r1.wait_char_select(0, timeout)?;

        // Negative 3: invalid (race, class_id) combo rejected.
        let bad_combo_code = r1.create_char_expect_fail("HlBadCombo", 0, 0, 49, 0, 0, 0, timeout)?;
        if bad_combo_code < 0 {
            return Err(format!("Unexpected CharCreateFail code {bad_combo_code} for invalid race/class"));
        }

        // First 7 starter classes on headless_r1.
        for (slot, &(race, cid, cname, st, dx, cn, it, wt, mn)) in STARTERS[..7].iter().enumerate() {
            let info = r1.create_char(cname, race, 0, cid, 0, 0, 0, timeout)?;
            if info.chars.len() != slot + 1 {
                return Err(format!("Expected {} chars after creating {cname}, got {}", slot + 1, info.chars.len()));
            }
            let ui = r1.enter_world_wait_items(slot as i32, true, timeout)?;
            let got_stats = (ui.str_stat, ui.dex, ui.con, ui.int_stat, ui.wit, ui.men);
            let exp_stats = (st, dx, cn, it, wt, mn);
            if ui.race != race || ui.class_id != cid || got_stats != exp_stats {
                return Err(format!(
                    "{cname} mismatch: race={}/{race} class={}/{cid} stats={got_stats:?}/{exp_stats:?}",
                    ui.race, ui.class_id
                ));
            }
            let equipped_count = r1
                .packet_log()
                .iter()
                .rev()
                .find(|p| p.opcode == Some(0x1b))
                .and_then(|p| decode_items_list(&p.body).ok())
                .map_or(0, |il| il.items.iter().filter(|i| i.equipped).count());
            if equipped_count == 0 {
                return Err(format!("{cname} (class {cid}) entered world with 0 equipped starter items"));
            }
            race_spawns.entry(race).or_insert((ui.x, ui.y));
            if slot == 0 {
                // Live Restart (0x46) -> RestartResponse (0x5f) + CharSelectInfo (0x13).
                let back = r1.restart_to_lobby(timeout)?;
                if back.chars.len() != 1 {
                    return Err(format!("Restart after slot 0 returned {} chars", back.chars.len()));
                }
            } else {
                let _ = r1.restart_to_lobby(timeout)?;
            }
        }

        // Negative 1: 7-slot account cap rejects 8th char with code 1.
        let cap_code = r1.create_char_expect_fail("HlEighthCh", 0, 0, 0, 0, 0, 0, timeout)?;
        if cap_code != 1 {
            return Err(format!("Expected CharCreateFail(1 TOO_MANY) on 8th char, got {cap_code}"));
        }
        let db_r1 = read_char_count_for_account_ro(&db_path, "headless_r1")?;
        if db_r1 != 7 {
            return Err(format!("Expected 7 DB rows on headless_r1 after cap rejection, got {db_r1}"));
        }

        // Verify Restart (0x46) switching between slot 0 and slot 1.
        let ui_s0 = r1.enter_world(0, timeout)?;
        if ui_s0.class_id != 0 {
            return Err(format!("Expected slot 0 class 0, got {}", ui_s0.class_id));
        }
        let lobby_sw = r1.restart_to_lobby(timeout)?;
        if lobby_sw.chars.len() != 7 {
            return Err(format!("Restart from slot 0 returned {} chars, expected 7", lobby_sw.chars.len()));
        }
        let ui_s1 = r1.enter_world(1, timeout)?;
        if ui_s1.class_id != 10 {
            return Err(format!("Expected slot 1 class 10 after Restart switch, got {}", ui_s1.class_id));
        }
        let _ = r1.restart_to_lobby(timeout)?;

        // Live CharDelete (0x0c) slot 6 -> CharDeleteOk (0x23) + CharSelectInfo (6 chars).
        let deleted_name = lobby_sw
            .chars
            .get(6)
            .map(|c| c.name.clone())
            .ok_or_else(|| "Missing slot 6 character before CharDelete".to_string())?;
        let after_del = r1.delete_char(6, timeout)?;
        if after_del.chars.len() != 6 {
            return Err(format!("Expected 6 chars after deleting slot 6, got {}", after_del.chars.len()));
        }
        if after_del.chars.iter().any(|c| c.name == deleted_name) {
            return Err(format!("CharDelete(6) did not remove expected slot 6 character '{deleted_name}'"));
        }
        // Negative 2: duplicate name & case-variant rejected while slot is free.
        let dup_exact = r1.create_char_expect_fail("HlHumFtr", 0, 0, 0, 0, 0, 0, timeout)?;
        let dup_case = r1.create_char_expect_fail("hlhumftr", 0, 0, 0, 0, 0, 0, timeout)?;
        if dup_exact != 2 || dup_case != 2 {
            return Err(format!("Expected CharCreateFail(2 NAME_EXISTS) for exact/case dup, got {dup_exact}/{dup_case}"));
        }
        // Re-create 7th char in freed slot.
        let recreated = r1.create_char("HlOrcFtrB", 3, 0, 44, 0, 0, 0, timeout)?;
        if recreated.chars.len() != 7 {
            return Err(format!("Expected 7 chars after recreating slot 6, got {}", recreated.chars.len()));
        }
        r1.logout_and_close_ack(timeout)?;

        // Remaining 2 starter classes (Orc Mystic 49, Dwarf Fighter 53) on headless_r2.
        let mut r2 = C4WireClient::authenticate(
            "127.0.0.1",
            auth_port,
            Some(game_port),
            "headless_r2",
            AUTH_PASS,
            timeout,
        )?;
        let _ = r2.wait_char_select(0, timeout)?;
        for (slot, &(race, cid, cname, st, dx, cn, it, wt, mn)) in STARTERS[7..].iter().enumerate() {
            let _ = r2.create_char(cname, race, 0, cid, 0, 0, 0, timeout)?;
            let ui = r2.enter_world_wait_items(slot as i32, true, timeout)?;
            let got_stats = (ui.str_stat, ui.dex, ui.con, ui.int_stat, ui.wit, ui.men);
            let exp_stats = (st, dx, cn, it, wt, mn);
            if ui.race != race || ui.class_id != cid || got_stats != exp_stats {
                return Err(format!(
                    "{cname} mismatch: race={}/{race} class={}/{cid} stats={got_stats:?}/{exp_stats:?}",
                    ui.race, ui.class_id
                ));
            }
            let equipped_count = r2
                .packet_log()
                .iter()
                .rev()
                .find(|p| p.opcode == Some(0x1b))
                .and_then(|p| decode_items_list(&p.body).ok())
                .map_or(0, |il| il.items.iter().filter(|i| i.equipped).count());
            if equipped_count == 0 {
                return Err(format!("{cname} (class {cid}) entered world with 0 equipped starter items"));
            }
            race_spawns.entry(race).or_insert((ui.x, ui.y));
            let _ = r2.restart_to_lobby(timeout)?;
        }
        r2.logout_and_close_ack(timeout)?;

        // Verify all 5 races spawn in distinct starting towns (> 10,000u apart).
        if race_spawns.len() != 5 {
            return Err(format!("Expected 5 distinct race spawns, got {:?}", race_spawns.keys().collect::<Vec<_>>()));
        }
        let entries: Vec<(i32, (i32, i32))> = race_spawns.into_iter().collect();
        for i in 0..entries.len() {
            for j in (i + 1)..entries.len() {
                let (r_a, (ax, ay)) = entries[i];
                let (r_b, (bx, by)) = entries[j];
                let dist = ((f64::from(ax) - f64::from(bx)).powi(2)
                    + (f64::from(ay) - f64::from(by)).powi(2))
                .sqrt();
                if dist <= 10_000.0 {
                    return Err(format!(
                        "Races {r_a} and {r_b} spawned too close ({dist:.1}u <= 10000u): ({ax},{ay}) vs ({bx},{by})"
                    ));
                }
            }
        }
        let db_r1_final = read_char_count_for_account_ro(&db_path, "headless_r1")?;
        let db_r2_final = read_char_count_for_account_ro(&db_path, "headless_r2")?;
        if db_r1_final != 7 || db_r2_final != 2 {
            return Err(format!("Unexpected DB counts: r1={db_r1_final}/7 r2={db_r2_final}/2"));
        }
        if let Some(err_line) = harness.first_error_line() {
            return Err(format!("Server logged error during races/lobby suite: {err_line}"));
        }
        Ok(format!(
            "All 5 races & 9 starter classes verified (stats, distinct town spawns, equipped gear), 7-slot cap(1), dup/case name(2), invalid race/class, Restart(0x46->0x5f) & CharDelete(0x0c->0x23) ok"
        ))
    })();
    match races_res {
        Ok(msg) => ctx.pass("lobby_relog::races_starter_classes_lobby", GROUP, msg),
        Err(err) => ctx.fail(
            "lobby_relog::races_starter_classes_lobby",
            GROUP,
            Some("TON14/L2Solo#492"),
            None,
            "Races / starter classes / lobby contract failed",
            Some(err),
        ),
    }

    harness.shutdown();
}

fn epoch_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn ensure_char_with_class(
    game_port: u16,
    account: &str,
    name: &str,
    race: i32,
    class_id: i32,
    timeout: Duration,
) -> Result<(), String> {
    let (mut client, info) =
        C4WireClient::connect_direct_zero_auth("127.0.0.1", game_port, account, timeout)?;
    if info.chars.is_empty() {
        let _ = client.create_char(name, race, 0, class_id, 0, 0, 0, timeout)?;
    }
    client.close_now();
    Ok(())
}

fn read_char_adena_ro(db_path: &Path, char_name: &str) -> Result<i64, String> {
    let char_id = char_id_ro(db_path, char_name)?;
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(amount), 0) FROM items WHERE characterId = ?1 AND selfId = ?2 AND amount > 0",
        rusqlite::params![char_id, ADENA_ITEM_ID],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only adena query for '{char_name}': {e}"))
}

fn read_char_loc_ro(db_path: &Path, char_name: &str) -> Result<(i32, i32, i32), String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT locX, locY, locZ FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .map_err(|e| format!("read-only location query for '{char_name}': {e}"))
}

fn read_char_cooldowns_ro(db_path: &Path, char_name: &str) -> Result<String, String> {
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COALESCE(skillCooldowns, '') FROM characters WHERE name = ?1",
        rusqlite::params![char_name],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only query characters.skillCooldowns for '{char_name}': {e}"))
}

#[derive(Debug, PartialEq, Eq)]
struct PersistedCooldownRow {
    id: i64,
    level: i64,
    until_ms: u64,
    duration_ms: u64,
}

fn parse_cooldown_rows(raw: &str) -> Result<Vec<PersistedCooldownRow>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let val: Value = serde_json::from_str(trimmed)
        .map_err(|e| format!("invalid characters.skillCooldowns JSON: {e}"))?;
    let arr = val
        .as_array()
        .ok_or_else(|| format!("expected JSON array in characters.skillCooldowns, got {val}"))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let id = item
            .get("id")
            .and_then(Value::as_i64)
            .ok_or_else(|| format!("cooldown row missing integer id: {item}"))?;
        let level = item
            .get("level")
            .and_then(Value::as_i64)
            .ok_or_else(|| format!("cooldown row missing integer level: {item}"))?;
        let until_ms = item
            .get("until")
            .and_then(Value::as_u64)
            .ok_or_else(|| format!("cooldown row missing u64 until: {item}"))?;
        let duration_ms = item
            .get("duration")
            .and_then(Value::as_u64)
            .ok_or_else(|| format!("cooldown row missing u64 duration: {item}"))?;
        out.push(PersistedCooldownRow {
            id,
            level,
            until_ms,
            duration_ms,
        });
    }
    Ok(out)
}

#[derive(Debug, PartialEq, Eq)]
struct SkillCoolTimeEntry {
    skill_id: i32,
    level: i32,
    duration_sec: i32,
    remaining_sec: i32,
}

fn decode_skill_cool_time(body: &[u8]) -> Result<Vec<SkillCoolTimeEntry>, String> {
    if body.len() < 5 || body[0] != 0xc1 {
        return Err(format!("invalid SkillCoolTime header (len={})", body.len()));
    }
    let count_raw = i32::from_le_bytes([body[1], body[2], body[3], body[4]]);
    let count = usize::try_from(count_raw)
        .map_err(|_| format!("negative SkillCoolTime count: {count_raw}"))?;
    let needed = 5usize
        .checked_add(count.checked_mul(16).ok_or("SkillCoolTime length overflow")?)
        .ok_or("SkillCoolTime length overflow")?;
    if body.len() < needed {
        return Err(format!(
            "truncated SkillCoolTime packet: len={} expected>={needed}",
            body.len()
        ));
    }
    let mut entries = Vec::with_capacity(count);
    for idx in 0..count {
        let base = 5 + idx * 16;
        entries.push(SkillCoolTimeEntry {
            skill_id: i32::from_le_bytes([body[base], body[base + 1], body[base + 2], body[base + 3]]),
            level: i32::from_le_bytes([
                body[base + 4],
                body[base + 5],
                body[base + 6],
                body[base + 7],
            ]),
            duration_sec: i32::from_le_bytes([
                body[base + 8],
                body[base + 9],
                body[base + 10],
                body[base + 11],
            ]),
            remaining_sec: i32::from_le_bytes([
                body[base + 12],
                body[base + 13],
                body[base + 14],
                body[base + 15],
            ]),
        });
    }
    Ok(entries)
}

fn decode_magic_skill_use_header(body: &[u8]) -> Option<(i32, i32)> {
    if body.len() < 13 || body[0] != 0x48 {
        return None;
    }
    let caster_id = i32::from_le_bytes([body[1], body[2], body[3], body[4]]);
    let skill_id = i32::from_le_bytes([body[9], body[10], body[11], body[12]]);
    Some((caster_id, skill_id))
}

fn decode_abnormal_status_entries(body: &[u8]) -> Result<Vec<(i32, i16, i32)>, String> {
    if body.len() < 3 || body[0] != 0x7f {
        return Err(format!("invalid AbnormalStatusUpdate header (len={})", body.len()));
    }
    let count_raw = i16::from_le_bytes([body[1], body[2]]);
    let count = usize::try_from(count_raw)
        .map_err(|_| format!("negative AbnormalStatusUpdate count: {count_raw}"))?;
    let needed = 3usize
        .checked_add(count.checked_mul(10).ok_or("AbnormalStatusUpdate length overflow")?)
        .ok_or("AbnormalStatusUpdate length overflow")?;
    if body.len() < needed {
        return Err(format!(
            "truncated AbnormalStatusUpdate packet: len={} expected>={needed}",
            body.len()
        ));
    }
    let mut entries = Vec::with_capacity(count);
    for idx in 0..count {
        let base = 3 + idx * 10;
        let skill_id = i32::from_le_bytes([body[base], body[base + 1], body[base + 2], body[base + 3]]);
        let level = i16::from_le_bytes([body[base + 4], body[base + 5]]);
        let duration = i32::from_le_bytes([body[base + 6], body[base + 7], body[base + 8], body[base + 9]]);
        entries.push((skill_id, level, duration));
    }
    Ok(entries)
}

fn items_list_adena_total(client: &C4WireClient) -> Result<i64, String> {
    let pkt = client
        .packet_log()
        .iter()
        .rev()
        .find(|p| p.opcode == Some(0x1b))
        .ok_or_else(|| "missing ItemsList (0x1b) packet".to_string())?;
    let il = decode_items_list(&pkt.body)
        .map_err(|e| format!("failed decoding ItemsList (0x1b): {e:?}"))?;
    Ok(il
        .items
        .iter()
        .filter(|it| it.item_id == ADENA_ITEM_ID)
        .fold(0i64, |acc, it| acc.saturating_add(i64::from(it.amount))))
}

fn parse_effects_summary(raw: &str, now_ms: u64) -> Result<(usize, usize, usize), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok((0, 0, 0));
    }
    let val: Value =
        serde_json::from_str(trimmed).map_err(|e| format!("invalid characters.effects JSON: {e}"))?;
    let arr = val
        .as_array()
        .ok_or_else(|| format!("expected JSON array in characters.effects, got {val}"))?;
    let mut active = 0usize;
    let mut expired = 0usize;
    let mut toggles = 0usize;
    for item in arr {
        let is_toggle = item.get("toggle").and_then(Value::as_bool) == Some(true);
        if is_toggle {
            toggles += 1;
        }
        match item.get("expiresAt") {
            Some(Value::Null) if is_toggle => {
                active += 1;
            }
            Some(v) => {
                let expires_at = v
                    .as_f64()
                    .ok_or_else(|| format!("effect entry has non-numeric expiresAt: {item}"))?;
                if !expires_at.is_finite() || expires_at <= now_ms as f64 {
                    expired += 1;
                } else {
                    active += 1;
                }
            }
            None if is_toggle => {
                active += 1;
            }
            None => {
                return Err(format!("effect entry missing expiresAt: {item}"));
            }
        }
    }
    Ok((active, expired, toggles))
}

fn check_buff_expiry_relog_parity(
    game_port: u16,
    db_path: &Path,
    relogin_abn_count: Option<usize>,
    timeout: Duration,
) -> Result<String, String> {
    let now_before = epoch_now_ms();
    let raw = read_char_effects_ro(db_path, CHAR_NAME)?;
    let (active, expired, toggles) = parse_effects_summary(&raw, now_before)?;
    if active == 0 || expired > 0 || relogin_abn_count != Some(active) {
        return Err(format!(
            "Part A effects mismatch: active={active} expired={expired} toggles={toggles} relogin_0x7f={relogin_abn_count:?}"
        ));
    }

    // Real live short-buff persistence + expiry pruning cycle using Rogue Dash (4, 15s duration).
    ensure_char_with_class(game_port, ACCOUNT_BUFF_EXP, CHAR_BUFF_EXP, 0, 0, timeout)?;
    let (mut rogue, _ui) = login_and_read(game_port, ACCOUNT_BUFF_EXP, true, 250, timeout)?;
    let adm_seq = rogue.next_seq();
    rogue.say(".admin", 0, None)?;
    let html_pkt = rogue.wait_packet(adm_seq, timeout, |p| p.opcode == Some(0x0f))?;
    rogue.wait_packet(html_pkt.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))?;
    let lvl_seq = rogue.next_seq();
    rogue.bypass("admin-set-level 20")?;
    rogue.wait_packet(lvl_seq, timeout, |p| p.opcode == Some(0x58))?;
    let cc_seq = rogue.next_seq();
    rogue.bypass("change-class 7 Rogue")?;
    rogue.wait_packet(cc_seq, timeout, |p| p.opcode == Some(0x58))?;

    let cast_seq = rogue.next_seq();
    rogue.skill_use(DASH_SKILL_ID, false, false)?;
    rogue.wait_packet(cast_seq, timeout, |p| {
        p.opcode == Some(0x7f)
            && decode_abnormal_status_entries(&p.body)
                .is_ok_and(|entries| entries.iter().any(|&(sid, _, _)| sid == DASH_SKILL_ID))
    })?;
    rogue
        .logout_and_close_ack(timeout)
        .map_err(|e| format!("rogue logout after Dash failed: {e}"))?;

    let db_dash_raw = read_char_effects_ro(db_path, CHAR_BUFF_EXP)?;
    let db_dash_val: Value = serde_json::from_str(db_dash_raw.trim())
        .map_err(|e| format!("invalid rogue characters.effects JSON: {e}"))?;
    let db_dash_arr = db_dash_val
        .as_array()
        .ok_or_else(|| format!("expected array in rogue characters.effects, got {db_dash_val}"))?;
    let dash_expires_ms = db_dash_arr
        .iter()
        .find(|row| row.get("id").and_then(Value::as_i64) == Some(i64::from(DASH_SKILL_ID)))
        .and_then(|row| row.get("expiresAt"))
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("Dash ({DASH_SKILL_ID}) not persisted with expiresAt: {db_dash_raw}"))?;
    let now_after = epoch_now_ms();
    if !dash_expires_ms.is_finite() || dash_expires_ms <= now_after as f64 {
        return Err(format!(
            "Dash ({DASH_SKILL_ID}) persisted with non-future expiresAt={dash_expires_ms} at {now_after}"
        ));
    }
    let diff_ms = (dash_expires_ms - now_after as f64).ceil();
    let remaining_ms = if diff_ms <= 0.0 {
        0u64
    } else if diff_ms >= 20_000.0 {
        20_000u64
    } else {
        format!("{diff_ms:.0}")
            .parse::<u64>()
            .map_err(|e| format!("failed parsing remaining Dash ms '{diff_ms}': {e}"))?
    };
    std::thread::sleep(Duration::from_millis(remaining_ms.saturating_add(750)));

    let (mut rogue2, _ui2) = login_and_read(game_port, ACCOUNT_BUFF_EXP, true, 200, timeout)?;
    let dash_still_on_wire = match rogue2.wait_packet(0, Duration::from_secs(2), |p| p.opcode == Some(0x7f)) {
        Ok(pkt) => decode_abnormal_status_entries(&pkt.body)
            .map_err(|e| format!("invalid post-expiry 0x7f packet: {e}"))?
            .iter()
            .any(|&(sid, _, _)| sid == DASH_SKILL_ID),
        Err(e) if e.contains("Timed out") => false,
        Err(e) => {
            rogue2.close_now();
            return Err(format!("post-expiry 0x7f transport error: {e}"));
        }
    };
    rogue2
        .logout_and_close_ack(timeout)
        .map_err(|e| format!("rogue post-expiry logout failed: {e}"))?;
    let post_exp_raw = read_char_effects_ro(db_path, CHAR_BUFF_EXP)?;
    let post_exp_val: Value = serde_json::from_str(post_exp_raw.trim())
        .map_err(|e| format!("invalid post-expiry rogue characters.effects JSON: {e}"))?;
    let post_exp_arr = post_exp_val
        .as_array()
        .ok_or_else(|| format!("expected JSON array in post-expiry characters.effects, got {post_exp_val}"))?;
    if post_exp_arr
        .iter()
        .any(|row| row.get("id").and_then(Value::as_i64) == Some(i64::from(DASH_SKILL_ID)))
    {
        return Err(format!(
            "expired Dash ({DASH_SKILL_ID}) remained in characters.effects after relogin: {post_exp_raw}"
        ));
    }
    if dash_still_on_wire {
        return Err(format!(
            "expired Dash ({DASH_SKILL_ID}) buff was NOT pruned on relogin after {}ms",
            remaining_ms.saturating_add(750)
        ));
    }
    Ok(format!(
        "active_effects={active} expired_effects=0 0x7f={active}; Dash(4) persisted then pruned after {remaining_ms}ms expiry"
    ))
}

fn run_cooldown_relog_cycle_probe(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, String> {
    ensure_char_with_class(game_port, ACCOUNT_MAGE, CHAR_MAGE, 0, 10, timeout)?;
    let (mut mage, _ui) = login_and_read(game_port, ACCOUNT_MAGE, true, 250, timeout)?;
    let mage_id = mage
        .actor_id()
        .ok_or_else(|| "missing actor_id for HeadlessChar2".to_string())?;
    let cast_seq = mage.next_seq();
    let cast_started = Instant::now();
    mage.skill_use(SELF_HEAL_SKILL_ID, false, false)?;
    mage.wait_packet(cast_seq, timeout, |p| {
        decode_magic_skill_use_header(&p.body) == Some((mage_id, SELF_HEAL_SKILL_ID))
    })?;
    let cool_seq = mage.next_seq();
    mage.send_packet(PacketWriter::new(0x9d))?;
    let live_cool = decode_skill_cool_time(
        &mage
            .wait_packet(cool_seq, timeout, |p| p.opcode == Some(0xc1))?
            .body,
    )?;
    if !live_cool
        .iter()
        .any(|e| e.skill_id == SELF_HEAL_SKILL_ID && e.remaining_sec >= 1)
    {
        mage.close_now();
        return Err(format!(
            "expected live Self Heal ({SELF_HEAL_SKILL_ID}) cooldown after cast, got {live_cool:?}"
        ));
    }
    mage.logout_and_close_ack(timeout)
        .map_err(|e| format!("mage logout 1 failed: {e}"))?;

    let db_cool_raw = read_char_cooldowns_ro(db_path, CHAR_MAGE)?;
    let db_cool_rows = parse_cooldown_rows(&db_cool_raw)?;
    let now_after_logout = epoch_now_ms();
    let Some(cd_row) = db_cool_rows.iter().find(|r| r.id == i64::from(SELF_HEAL_SKILL_ID)) else {
        return Err(format!(
            "missing Self Heal ({SELF_HEAL_SKILL_ID}) in characters.skillCooldowns: {db_cool_raw}"
        ));
    };
    if cd_row.level != 1 || cd_row.until_ms <= now_after_logout || cd_row.duration_ms == 0 {
        return Err(format!(
            "invalid persisted cooldown row {cd_row:?} at epoch_ms={now_after_logout}"
        ));
    }

    // Immediate relogin must restore SkillCoolTime (0xc1) and block recasting via ActionFailed (0x25).
    let (mut mage2, _ui2) = login_and_read(game_port, ACCOUNT_MAGE, true, 200, timeout)?;
    let mage2_id = mage2
        .actor_id()
        .ok_or_else(|| "missing actor_id for HeadlessChar2 relogin 1".to_string())?;
    let restored_pkt = mage2.wait_packet(0, timeout, |p| p.opcode == Some(0xc1))?;
    let restored_cool = decode_skill_cool_time(&restored_pkt.body)?;
    if !restored_cool.iter().any(|e| {
        e.skill_id == SELF_HEAL_SKILL_ID
            && e.level == 1
            && e.duration_sec >= e.remaining_sec
            && e.remaining_sec >= 1
    }) {
        mage2.close_now();
        return Err(format!(
            "relogin did not restore Self Heal ({SELF_HEAL_SKILL_ID}) cooldown: {restored_cool:?}"
        ));
    }
    let recast_seq = mage2.next_seq();
    mage2.skill_use(SELF_HEAL_SKILL_ID, false, false)?;
    mage2.wait_packet(recast_seq, timeout, |p| p.opcode == Some(0x25))?;
    // Pump briefly after ActionFailed (0x25) so any delayed trailing MagicSkillUse (0x48) is caught.
    mage2.pump(Duration::from_millis(200));
    if mage2.packets_from(recast_seq).any(|p| {
        decode_magic_skill_use_header(&p.body) == Some((mage2_id, SELF_HEAL_SKILL_ID))
    }) {
        mage2.close_now();
        return Err(format!(
            "recast of Self Heal ({SELF_HEAL_SKILL_ID}) unexpectedly emitted 0x48 while cooldown active"
        ));
    }
    mage2.logout_and_close_ack(timeout)
        .map_err(|e| format!("mage logout 2 failed: {e}"))?;

    // Wait past the persisted cooldown expiry, then verify expiry clears on relogin and recast works.
    let wait_ms = cd_row
        .until_ms
        .saturating_sub(epoch_now_ms())
        .saturating_add(750)
        .min(15_000);
    std::thread::sleep(Duration::from_millis(wait_ms));
    let (mut mage3, _ui3) = login_and_read(game_port, ACCOUNT_MAGE, true, 200, timeout)?;
    let mage3_id = mage3
        .actor_id()
        .ok_or_else(|| "missing actor_id for HeadlessChar2 relogin 2".to_string())?;
    let post_cool_seq = mage3.next_seq();
    mage3.send_packet(PacketWriter::new(0x9d))?;
    let post_cool = decode_skill_cool_time(
        &mage3
            .wait_packet(post_cool_seq, timeout, |p| p.opcode == Some(0xc1))?
            .body,
    )?;
    if post_cool.iter().any(|e| e.skill_id == SELF_HEAL_SKILL_ID) {
        mage3.close_now();
        return Err(format!(
            "expired Self Heal ({SELF_HEAL_SKILL_ID}) cooldown was NOT cleared after {}ms: {post_cool:?}",
            cast_started.elapsed().as_millis()
        ));
    }
    let pos_recast_seq = mage3.next_seq();
    mage3.skill_use(SELF_HEAL_SKILL_ID, false, false)?;
    mage3.wait_packet(pos_recast_seq, timeout, |p| {
        decode_magic_skill_use_header(&p.body) == Some((mage3_id, SELF_HEAL_SKILL_ID))
    })?;
    mage3.logout_and_close_ack(timeout)
        .map_err(|e| format!("mage logout 3 failed: {e}"))?;
    Ok(format!(
        "cooldown 1216 persisted (dur={}ms), restored, blocked recast (0x25, no trailing 0x48), cleared after expiry, recast ok (0x48)",
        cd_row.duration_ms
    ))
}

/// Canonical toggle persistence policy (`effects.json:restore-toggles-no-expiry` &
/// `restore-persist-all-policy-audit` expect `togglesPersisted: true`).
/// Fresh Orc Mystic (race=3, class=49) knows Soul Cry (1001) at level 1.
fn run_toggle_relog_persistence_probe(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, String> {
    ensure_char_with_class(game_port, ACCOUNT_TOGGLE, CHAR_TOGGLE, 3, 49, timeout)?;
    let (mut orc, _ui_base) = login_and_read(game_port, ACCOUNT_TOGGLE, true, 250, timeout)?;
    let orc_id = orc
        .actor_id()
        .ok_or_else(|| "missing actor_id for toggle char".to_string())?;
    let latest_patk = |client: &C4WireClient, id: i32| -> Option<i32> {
        client
            .packet_log()
            .iter()
            .rev()
            .find_map(|p| {
                (p.opcode == Some(0x04))
                    .then(|| decode_user_info(&p.body).ok())
                    .flatten()
                    .filter(|u| u.actor_id == id)
                    .map(|u| u.p_atk)
            })
    };
    let patk_base = latest_patk(&orc, orc_id)
        .ok_or_else(|| "missing base UserInfo p_atk for toggle char".to_string())?;
    let cast_seq = orc.next_seq();
    orc.skill_use(SOUL_CRY_SKILL_ID, false, false)?;
    let _live_abn_pkt = orc.wait_packet(cast_seq, timeout, |p| {
        p.opcode == Some(0x7f)
            && decode_abnormal_status_entries(&p.body)
                .is_ok_and(|entries| entries.iter().any(|&(sid, _, _)| sid == SOUL_CRY_SKILL_ID))
    })?;
    orc.pump(Duration::from_millis(120));
    let patk_active = latest_patk(&orc, orc_id).unwrap_or(patk_base);
    orc.logout_and_close_ack(timeout)
        .map_err(|e| format!("orc toggle logout failed: {e}"))?;

    let raw_db_effects = read_char_effects_ro(db_path, CHAR_TOGGLE)?;
    let db_has_toggle = match raw_db_effects.trim() {
        "" => false,
        s => {
            let parsed: Value = serde_json::from_str(s)
                .map_err(|e| format!("invalid toggle char characters.effects JSON: {e}"))?;
            let arr = parsed
                .as_array()
                .ok_or_else(|| format!("expected JSON array in characters.effects, got {parsed}"))?;
            arr.iter().any(|row| {
                row.get("id").and_then(Value::as_i64) == Some(i64::from(SOUL_CRY_SKILL_ID))
            })
        }
    };

    let (mut orc2, _ui2) = login_and_read(game_port, ACCOUNT_TOGGLE, true, 200, timeout)?;
    let orc2_id = orc2.actor_id().unwrap_or(orc_id);
    // Server only emits AbnormalStatusUpdate (0x7f) on login when restored effects are non-empty,
    // so a timeout means zero effects were restored (not a transport error).
    let relogin_has_toggle = match orc2.wait_packet(0, Duration::from_secs(2), |p| p.opcode == Some(0x7f)) {
        Ok(pkt) => decode_abnormal_status_entries(&pkt.body)
            .map_err(|e| format!("invalid relogin 0x7f packet: {e}"))?
            .iter()
            .any(|&(sid, _, _)| sid == SOUL_CRY_SKILL_ID),
        Err(e) if e.contains("Timed out") => false,
        Err(e) => {
            orc2.close_now();
            return Err(format!("relogin 0x7f wait transport error: {e}"));
        }
    };
    let patk_relog = latest_patk(&orc2, orc2_id).unwrap_or(0);
    orc2.logout_and_close_ack(timeout)
        .map_err(|e| format!("orc toggle relogin logout failed: {e}"))?;

    if !db_has_toggle || !relogin_has_toggle {
        return Err(format!(
            "toggle Soul Cry ({SOUL_CRY_SKILL_ID}) dropped across logout/relogin (expected togglesPersisted=true per effect.expiry_persistence): db_has_toggle={db_has_toggle} relogin_has_toggle={relogin_has_toggle} db_effects={raw_db_effects:?}"
        ));
    }
    if patk_relog <= patk_base || patk_relog != patk_active {
        return Err(format!(
            "toggle Soul Cry ({SOUL_CRY_SKILL_ID}) stat modifier not restored on relogin: base_pAtk={patk_base} active_pAtk={patk_active} relogin_pAtk={patk_relog}"
        ));
    }
    Ok(format!(
        "toggle Soul Cry ({SOUL_CRY_SKILL_ID}) persisted in DB, restored in 0x7f, and pAtk {patk_base}->{patk_active}->{patk_relog} across relogin"
    ))
}

fn run_concurrent_logout_race_probe(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, String> {
    // Use a dedicated unbuffed character so earlier admin-full-buff checks (20-min Wind Walk /
    // Haste / Berserker Spirit on CHAR_NAME) cannot accelerate walking across DURABLE_MOVE_STEP_SQ
    // before the Logout-vs-AuthLogin race barrier.
    ensure_char_with_class(game_port, ACCOUNT_RACE, CHAR_RACE, 0, 0, timeout)?;
    let initial_adena = read_char_adena_ro(db_path, CHAR_RACE)?;
    let initial_items = count_char_rows_ro(db_path, "items", CHAR_RACE)?;
    let expected_items = if initial_adena > 0 {
        initial_items
    } else {
        initial_items.saturating_add(1)
    };
    let mut pre_walk_x = 0i32;
    let mut pre_barrier_db_x = 0i32;
    let mut last_walk_direction = 1i32;
    let mut unflushed_cycles = 0usize;
    let mut race_notes = Vec::new();

    for cycle in 1..=RACE_CYCLES {
        let (mut c, ui) = login_and_read(game_port, ACCOUNT_RACE, true, 120, timeout)
            .map_err(|e| format!("cycle {cycle} login failed: {e}"))?;
        let adm_seq = c.next_seq();
        c.say(".admin", 0, None)?;
        let html_pkt = c.wait_packet(adm_seq, timeout, |p| p.opcode == Some(0x0f))?;
        c.wait_packet(html_pkt.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("cycle {cycle} missing .admin ActionFailed (0x25) barrier: {e}"))?;
        let give_seq = c.next_seq();
        c.bypass(&format!("admin-give-adena {CHAR_RACE} {RACE_ADENA_PER_CYCLE}"))?;
        c.wait_packet(give_seq, timeout, |p| {
            p.opcode == Some(0x1b)
                || (p.opcode == Some(0x4a)
                    && crate::wire_client::decode_speak(&p.body)
                        .is_ok_and(|sp| sp.text.contains("Received") && sp.text.contains("Adena")))
        })
        .map_err(|e| format!("cycle {cycle} admin-give-adena produced no ack: {e}"))?;

        // Mutate TRUE logout-flushed state: the server tick commits movement to SQLite only on
        // arrival or once displacement reaches DURABLE_MOVE_STEP_SQ (16u). On an unbuffed Lv 1
        // Human Fighter (~126.5 u/s at 32 Hz), pausing ~45ms after MoveToLocation (0x01) advances
        // hot_world >0u (~1-2 ticks, ~4-8u) while leaving ample headroom below 16u (~126ms) so
        // SQLite still holds pre_walk_x until despawn_session_actor flushes it on Logout (0x09)
        // or stale-session AuthLogin (0x08).
        let dir = if cycle % 2 == 1 { 1i32 } else { -1i32 };
        last_walk_direction = dir;
        pre_walk_x = read_char_loc_ro(db_path, CHAR_RACE)?.0;
        let to_x = ui.x.saturating_add(dir * RACE_WALK_STEP);
        let actor_id = ui
            .object_id
            .ok_or_else(|| format!("cycle {cycle} UserInfo missing object_id"))?;
        let walk_seq = c.next_seq();
        c.walk(to_x, ui.y, ui.z, ui.x, ui.y, ui.z)
            .map_err(|e| format!("cycle {cycle} walk failed: {e}"))?;
        c.wait_packet(walk_seq, timeout, |p| {
            p.opcode == Some(0x01)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == actor_id
        })
        .map_err(|e| {
            format!("cycle {cycle} walk missing MoveToLocation (0x01) for actor {actor_id}: {e}")
        })?;
        c.pump(Duration::from_millis(45));
        pre_barrier_db_x = read_char_loc_ro(db_path, CHAR_RACE)?.0;
        let pre_unflushed = pre_barrier_db_x == pre_walk_x;
        if pre_unflushed {
            unflushed_cycles += 1;
        }

        // Connect second socket WITHOUT AuthLogin yet so `c` remains alive in state.sessions;
        // then barrier-sync `c`'s Logout (0x09)/close against `racer_sock`'s AuthLogin (0x08),
        // which synchronously runs despawn_session_actor on the stale session.
        let mut racer_sock = C4WireClient::connect_game_server("127.0.0.1", game_port, timeout)
            .map_err(|e| format!("cycle {cycle} racer TCP connect failed: {e}"))?;

        let barrier = Arc::new(Barrier::new(2));
        let racer_barrier = Arc::clone(&barrier);
        let racer_handle = std::thread::spawn(move || -> Result<(), String> {
            racer_barrier.wait();
            let since = racer_sock.next_seq();
            racer_sock.game_auth_login(ACCOUNT_RACE, 0, 0)?;
            let info = racer_sock.wait_char_select(since, timeout)?;
            if info.chars.is_empty() {
                racer_sock.close_now();
                return Err("racer saw 0 characters on CharSelect".to_string());
            }
            let _ui = racer_sock.enter_world(0, timeout)?;
            racer_sock.pump(Duration::from_millis(120));
            racer_sock
                .logout_and_close_ack(timeout)
                .map_err(|e| format!("racer logout failed: {e}"))
        });

        barrier.wait();
        let logout_send = c.send_packet(PacketWriter::new(0x09));
        c.close_now();
        if let Err(send_err) = logout_send {
            // Expected when racer's AuthLogin (0x08) beat 0x09 to the server lock and closed `c`.
            race_notes.push(format!("c{cycle}:auth_won(unflushed={pre_unflushed},{send_err})"));
        } else {
            race_notes.push(format!("c{cycle}:logout_sent(unflushed={pre_unflushed})"));
        }

        racer_handle
            .join()
            .map_err(|_| format!("cycle {cycle} racer thread panicked"))?
            .map_err(|e| format!("cycle {cycle} concurrent AuthLogin/EnterWorld failed: {e}"))?;

        let post_db_x = read_char_loc_ro(db_path, CHAR_RACE)?.0;
        let moved_delta = i64::from(post_db_x) - i64::from(pre_barrier_db_x);
        if (dir > 0 && moved_delta <= 0) || (dir < 0 && moved_delta >= 0) {
            return Err(format!(
                "cycle {cycle}: walked hot_world position was lost/not flushed on logout/AuthLogin race (pre_walk_x={pre_walk_x} pre_barrier_db_x={pre_barrier_db_x} post_db_x={post_db_x} dir={dir})"
            ));
        }
        if !pre_unflushed {
            return Err(format!(
                "cycle {cycle}: walk pre-committed to SQLite before race barrier (pre_walk_x={pre_walk_x} pre_barrier_db_x={pre_barrier_db_x} post_db_x={post_db_x} dir={dir})"
            ));
        }
    }

    let expected_adena = initial_adena.saturating_add(RACE_ADENA_PER_CYCLE * (RACE_CYCLES as i64));
    let db_adena = read_char_adena_ro(db_path, CHAR_RACE)?;
    let db_loc = read_char_loc_ro(db_path, CHAR_RACE)?;
    let final_items = count_char_rows_ro(db_path, "items", CHAR_RACE)?;

    let (verify_client, vui) = login_and_read(game_port, ACCOUNT_RACE, true, 200, timeout)?;
    let wire_adena = items_list_adena_total(&verify_client)?;
    let wire_loc = (vui.x, vui.y, vui.z);
    verify_client
        .logout_and_close_ack(timeout)
        .map_err(|e| format!("verify_client logout failed: {e}"))?;

    let final_delta = i64::from(db_loc.0) - i64::from(pre_barrier_db_x);
    let walked_ok = (last_walk_direction > 0 && final_delta > 0)
        || (last_walk_direction < 0 && final_delta < 0);
    let loc_synced = (i64::from(wire_loc.0) - i64::from(db_loc.0)).abs() <= 10
        && (i64::from(wire_loc.1) - i64::from(db_loc.1)).abs() <= 10;

    if db_adena != expected_adena
        || wire_adena != expected_adena
        || final_items != expected_items
        || !walked_ok
        || !loc_synced
    {
        return Err(format!(
            "state/conservation mismatch after {RACE_CYCLES} Logout-vs-AuthLogin race cycles: db_adena={db_adena} wire_adena={wire_adena} expected_adena={expected_adena} items={final_items}/{expected_items} pre_walk_x={pre_walk_x} pre_barrier_db_x={pre_barrier_db_x} db_loc={db_loc:?} wire_loc={wire_loc:?} dir={last_walk_direction}"
        ));
    }

    Ok(format!(
        "{RACE_CYCLES} barrier-synced Logout(0x09)-vs-AuthLogin(0x08) cycles conserved adena={db_adena}, items={final_items}, unflushed={unflushed_cycles}/{RACE_CYCLES}, and flushed walked loc={db_loc:?} ({})",
        race_notes.join(",")
    ))
}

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

fn count_shortcut_slot_ro(db_path: &Path, char_name: &str, slot: i32) -> Result<i64, String> {
    let char_id = char_id_ro(db_path, char_name)?;
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COUNT(*) FROM shortcuts WHERE characterId = ?1 AND slot = ?2",
        rusqlite::params![char_id, slot],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only count shortcut slot {slot}: {e}"))
}

fn count_invalid_shortcuts_ro(db_path: &Path, char_name: &str) -> Result<i64, String> {
    let char_id = char_id_ro(db_path, char_name)?;
    let conn = open_db_readonly(db_path)?;
    conn.query_row(
        "SELECT COUNT(*) FROM shortcuts WHERE characterId = ?1 AND (slot < 0 OR slot >= 120 OR kind NOT IN (1,2,3,4,5) OR id < 0 OR slot IN (5,6,7))",
        rusqlite::params![char_id],
        |r| r.get(0),
    )
    .map_err(|e| format!("read-only invalid shortcut count: {e}"))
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
    ctx.set_progress(config.progress);
    let all_ids = [
        "lobby_relog::login_server_auth",
        "lobby_relog::races_starter_classes_lobby",
        "lobby_relog::enter_world",
        "lobby_relog::shortcut_invalid_slot_rejected",
        "lobby_relog::shortcut_register",
        "lobby_relog::macro_invalid_rejected",
        "lobby_relog::macro_create",
        "lobby_relog::shortcut_relog_persist",
        "lobby_relog::macro_relog_persist",
        "lobby_relog::cleanup_persisted",
        "lobby_relog::admin_buff_persisted",
        "lobby_relog::rapid_relog_3x",
        "lobby_relog::buff_expiry_relog_parity",
        "lobby_relog::skill_cooldown_relog_cycle",
        "lobby_relog::buff_and_effect_relog_persistence",
        "lobby_relog::concurrent_logout_race",
        "lobby_relog::clean_shutdown",
    ];
    if !all_ids.iter().any(|id| config.matches_check(id)) {
        return ctx.into_result(
            &[GROUP],
            u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        );
    }
    let need_shortcut_macro = [
        "lobby_relog::shortcut_invalid_slot_rejected",
        "lobby_relog::shortcut_register",
        "lobby_relog::shortcut_relog_persist",
        "lobby_relog::cleanup_persisted",
        "lobby_relog::macro_invalid_rejected",
        "lobby_relog::macro_create",
        "lobby_relog::macro_relog_persist",
    ]
    .iter()
    .any(|id| config.matches_check(id));
    let need_buff_expiry = config.matches_check("lobby_relog::buff_expiry_relog_parity");
    let need_cooldown = config.matches_check("lobby_relog::skill_cooldown_relog_cycle");
    let need_toggle = config.matches_check("lobby_relog::buff_and_effect_relog_persistence");
    let need_race = config.matches_check("lobby_relog::concurrent_logout_race");
    let need_rapid = config.matches_check("lobby_relog::rapid_relog_3x")
        || config.matches_check("lobby_relog::admin_buff_persisted")
        || need_buff_expiry;
    let need_admin_buff = need_rapid;
    let need_auth_races = config.matches_check("lobby_relog::login_server_auth")
        || config.matches_check("lobby_relog::races_starter_classes_lobby");
    let need_main_server = need_shortcut_macro
        || need_admin_buff
        || need_rapid
        || need_buff_expiry
        || need_cooldown
        || need_toggle
        || need_race
        || config.matches_check("lobby_relog::enter_world")
        || config.matches_check("lobby_relog::clean_shutdown");
    let timeout = config.timeout;
    let _slot = config.acquire_server_slot();
    if need_main_server {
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

    let auth_port = harness.auth_port();
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();
    // 1. Real LoginServer PlayOk -> Game -> Create char -> EnterWorld (full C4 initial state check)
    let enter_res = (|| -> Result<(C4WireClient, crate::wire_client::UserInfoPacket, usize), String> {
        let mut c = C4WireClient::authenticate(
            "127.0.0.1",
            auth_port,
            Some(game_port),
            ACCOUNT,
            AUTH_PASS,
            timeout,
        )?;
        let info = c.wait_char_select(0, timeout)?;
        if info.chars.is_empty() {
            let _ = c.create_char(CHAR_NAME, 0, 0, 0, 0, 0, 0, timeout)?;
        }
        let ui = c.enter_world_wait_items(0, true, timeout)?;
        c.pump(Duration::from_millis(300));
        let il = c
            .packet_log()
            .iter()
            .rev()
            .find(|p| p.opcode == Some(0x1b))
            .and_then(|p| decode_items_list(&p.body).ok())
            .ok_or_else(|| "missing ItemsList (0x1b) on EnterWorld".to_string())?;
        let equipped = il.items.iter().filter(|i| i.equipped).count();
        let base_stats = (ui.str_stat, ui.dex, ui.con, ui.int_stat, ui.wit, ui.men);
        let in_ti = (ui.x - (-72_662)).abs() <= 5_000 && (ui.y - 258_431).abs() <= 5_000;
        if ui.level != 1
            || ui.race != 0
            || ui.class_id != 0
            || base_stats != (40, 30, 43, 21, 11, 25)
            || ui.hp <= 0
            || ui.mp <= 0
            || ui.exp != 0
            || ui.sp != 0
            || ui.pvp != 0
            || ui.pk != 0
            || ui.karma != 0
            || ui.pvp_flag != 0
            || !in_ti
            || equipped == 0
        {
            c.close_now();
            return Err(format!(
                "EnterWorld initial state mismatch: lvl={} race={} class={} stats={base_stats:?} hp={} mp={} exp={} sp={} pvp={} pk={} karma={} flag={} loc=({},{},{}) equipped={equipped}",
                ui.level, ui.race, ui.class_id, ui.hp, ui.mp, ui.exp, ui.sp, ui.pvp, ui.pk, ui.karma, ui.pvp_flag, ui.x, ui.y, ui.z
            ));
        }
        Ok((c, ui, il.items.len()))
    })();

    let (mut client, ui, item_count) = match enter_res {
        Ok(triple) => triple,
        Err(err) => {
            ctx.fail(
                "lobby_relog::enter_world",
                GROUP,
                Some("TON14/L2Solo#492"),
                None,
                "Authenticated EnterWorld failed",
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
    let base_hp = ui.hp;
    let base_mp = ui.mp;
    ctx.pass(
        "lobby_relog::enter_world",
        GROUP,
        format!(
            "Authenticated LoginServer PlayOk EnterWorld ok: lvl=1 race=0 class=0 stats=(40,30,43,21,11,25) hp={base_hp} mp={base_mp} loc={base_loc:?} items={item_count}"
        ),
    );

    if need_shortcut_macro {
    // 2. Shortcut bar negative controls + overwrite away from starter id=2 (2 -> 3 -> 0 Sit/Stand, kept across relog) + live execution.
    let seq_sc = client.next_seq();
    let sc_pos_res = send_add_shortcut(&mut client, 3, 120, 0, 0)
        .and_then(|()| send_add_shortcut(&mut client, 3, -1, 0, 0))
        .and_then(|()| send_add_shortcut(&mut client, 0, 5, 2, 0))
        .and_then(|()| send_add_shortcut(&mut client, 6, 5, 2, 0))
        .and_then(|()| send_add_shortcut(&mut client, 3, 6, -1, 0))
        .and_then(|()| send_add_shortcut(&mut client, 2, 7, 99_999, 0))
        .and_then(|()| send_add_shortcut(&mut client, 3, 0, 3, 0))
        .and_then(|()| {
            client.wait_packet(seq_sc, timeout, |p| {
                p.opcode == Some(0x44)
                    && decode_shortcut_register(&p.body).is_ok_and(|e| {
                        (e.kind, e.slot, e.id, e.level, e.unknown) == (3, 0, 3, None, 0)
                    })
            })
        });
    let mut invalid_sc_replies = Vec::new();
    for p in client.packets_from(seq_sc).filter(|p| p.opcode == Some(0x44)) {
        match decode_shortcut_register(&p.body) {
            Ok(e) if (e.kind, e.slot, e.id, e.level, e.unknown) == (3, 0, 3, None, 0) => {}
            Ok(other) => invalid_sc_replies.push(format!("unexpected_0x44={other:?}")),
            Err(err) => invalid_sc_replies.push(format!("malformed_0x44({err:?}, len={})", p.body.len())),
        }
    }
    let sc_overwrite_res = sc_pos_res.as_ref().map_err(Clone::clone).and_then(|_| {
        // Overwrite slot 0 from (3,0,3,0) to (3,0,0,7) (Action 0 = Sit/Stand), distinct from starter id=2 and id=3, and keep it across relog.
        let s_ow = client.next_seq();
        send_add_shortcut(&mut client, 3, 0, 0, 7)?;
        let e_ow = client
            .wait_packet(s_ow, timeout, |p| p.opcode == Some(0x44))
            .and_then(|p| decode_shortcut_register(&p.body).map_err(|e| format!("{e}")))?;
        if (e_ow.kind, e_ow.slot, e_ow.id, e_ow.level, e_ow.unknown) != (3, 0, 0, None, 7) {
            return Err(format!("slot 0 overwrite to Sit/Stand mismatch: {e_ow:?}"));
        }
        Ok(e_ow)
    });
    let action_exec_res = sc_overwrite_res.as_ref().map_err(Clone::clone).and_then(|reg| {
        let s_sit = client.next_seq();
        client.action_use(reg.id, false, false)?;
        let _ = client.wait_packet(s_sit, timeout, |p| {
            p.opcode == Some(0x2f)
                && decode_change_wait_type(&p.body).is_ok_and(|(oid, wt)| oid == ui.actor_id && wt == 0)
        })?;
        let s_stand = client.next_seq();
        client.action_use(reg.id, false, false)?;
        let _ = client.wait_packet(s_stand, timeout, |p| {
            p.opcode == Some(0x2f)
                && decode_change_wait_type(&p.body).is_ok_and(|(oid, wt)| oid == ui.actor_id && wt == 1)
        })?;
        Ok(())
    });
    if invalid_sc_replies.is_empty() && sc_pos_res.is_ok() && action_exec_res.is_ok() {
        ctx.pass(
            "lobby_relog::shortcut_invalid_slot_rejected",
            GROUP,
            "Invalid shortcuts (slot 120/-1, kind 0/6, id -1, unlearned skill 99999) rejected before FIFO barrier (3,0,3,0) + overwritten Sit/Stand ActionUse(reg.id=0) verified",
        );
    } else {
        ctx.fail(
            "lobby_relog::shortcut_invalid_slot_rejected",
            GROUP,
            None,
            None,
            "Invalid shortcut rejection / action execution check failed",
            Some(format!(
                "invalid_replies={invalid_sc_replies:?} pos_res={sc_pos_res:?} action_exec={action_exec_res:?}"
            )),
        );
    }

    // 3. Macro negative controls (9 C4 bounds) + create + overwrite + 48-cap + kind=4 shortcut.
    let desc_33 = "d".repeat(33);
    let cmd_256 = "x".repeat(256);
    let cmd_128a = "a".repeat(128);
    let cmd_128b = "b".repeat(128);
    let thirteen_cmds: Vec<(u8, u8, i32, u8, &str)> =
        (1u8..=13).map(|i| (i, 3u8, 0i32, 0u8, "/x")).collect();
    let seq_mac = client.next_seq();
    let mac_neg_send = send_macro_make(&mut client, -1, "BadId", "", "", 0, &[])
        .and_then(|()| send_macro_make(&mut client, 0, "", "empty name", "EMP", 0, &[]))
        .and_then(|()| send_macro_make(&mut client, 0, "ABCDEFGHIJKLM", "", "", 0, &[]))
        .and_then(|()| send_macro_make(&mut client, 0, "BadDesc", &desc_33, "", 0, &[]))
        .and_then(|()| send_macro_make(&mut client, 0, "BadAcr", "", "ABCDE", 0, &[]))
        .and_then(|()| send_macro_make(&mut client, 0, "BadType", "", "", 0, &[(1, 2, 0, 0, "/sit")]))
        .and_then(|()| send_macro_make(&mut client, 0, "BadCnt", "", "", 0, &thirteen_cmds))
        .and_then(|()| send_macro_make(&mut client, 0, "BadLen", "", "", 0, &[(1, 3, 0, 0, &cmd_256)]))
        .and_then(|()| {
            send_macro_make(
                &mut client,
                0,
                "BadTot",
                "",
                "",
                0,
                &[(1, 3, 0, 0, &cmd_128a), (2, 3, 0, 0, &cmd_128b)],
            )
        });
    let created_macro = mac_neg_send
        .and_then(|()| {
            send_macro_make(
                &mut client,
                0,
                "OracleMac",
                "Verifier macro",
                "ORA",
                2,
                &[(1, 3, 0, 0, "lobby-mac-ping"), (2, 1, 0, 0, "/sit")],
            )
        })
        .and_then(|()| wait_macro_batch(&mut client, seq_mac, 1, timeout));

    let mut invalid_mac_replies = Vec::new();
    for p in client.packets_from(seq_mac).filter(|p| p.opcode == Some(0xe7)) {
        match decode_macro_list(&p.body) {
            Ok(pkt) => {
                if pkt
                    .entry
                    .as_ref()
                    .is_none_or(|e| e.name != "OracleMac" || e.descr != "Verifier macro")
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
            "Invalid macros (neg id, empty/13-char name, 33-char desc, 5-char acronym, bad cmd_type, 13 cmds, >255 cmd/total) rejected before valid FIFO barrier",
        );
    } else {
        ctx.fail(
            "lobby_relog::macro_invalid_rejected",
            GROUP,
            None,
            None,
            "Invalid macro boundary check failed",
            Some(format!(
                "invalid_replies={invalid_mac_replies:?} pos_res={created_macro:?}"
            )),
        );
    }

    let mut extra_macro_ids = Vec::new();
    let macro_create_res = created_macro.and_then(|(rev_init, entries)| {
        let entry = entries
            .first()
            .filter(|e| {
                let cmds: Vec<(u8, &str)> =
                    e.commands.iter().map(|c| (c.cmd_type, c.command.as_str())).collect();
                e.id >= 1000
                    && e.name == "OracleMac"
                    && e.descr == "Verifier macro"
                    && e.acronym == "ORA"
                    && e.icon == 2
                    && cmds == vec![(3, "lobby-mac-ping"), (1, "/sit")]
            })
            .ok_or_else(|| format!("initial OracleMac mismatch: {entries:?}"))?;
        let mid = entry.id;

        // Overwrite in place by id and confirm strict revision bump.
        let s_ow = client.next_seq();
        send_macro_make(
            &mut client,
            mid,
            "OracleMac2",
            "Updated macro",
            "OR2",
            5,
            &[(1, 3, 0, 0, "lobby-mac-upd"), (2, 1, 0, 0, "/sit")],
        )?;
        let (rev_ow, ow_entries) = wait_macro_batch(&mut client, s_ow, 1, timeout)?;
        let ow_cmds: Vec<(u8, &str)> = ow_entries[0]
            .commands
            .iter()
            .map(|c| (c.cmd_type, c.command.as_str()))
            .collect();
        if rev_ow <= rev_init
            || ow_entries[0].id != mid
            || ow_entries[0].name != "OracleMac2"
            || ow_entries[0].descr != "Updated macro"
            || ow_entries[0].acronym != "OR2"
            || ow_entries[0].icon != 5
            || ow_cmds != vec![(3, "lobby-mac-upd"), (1, "/sit")]
        {
            return Err(format!("macro overwrite mismatch: rev={rev_init}->{rev_ow} entry={:?}", ow_entries[0]));
        }

        // Fill to exact C4 48-macro cap, reject 49th, and allow overwrite at 48/48.
        for idx in 2..=48 {
            let sq = client.next_seq();
            send_macro_make(&mut client, 0, &format!("M{idx}"), "", "", 1, &[(1, 3, 0, 0, "ok")])?;
            let (_, batch) = wait_macro_batch(&mut client, sq, idx, timeout)?;
            if idx == 48 {
                let unique: std::collections::BTreeSet<i32> = batch.iter().map(|m| m.id).collect();
                if unique.len() != 48 {
                    return Err(format!("expected 48 unique macro IDs at cap, got {}", unique.len()));
                }
            }
        }
        send_macro_make(&mut client, 0, "Cap49", "", "", 1, &[(1, 3, 0, 0, "no")])?;
        let s_cap = client.next_seq();
        send_macro_make(
            &mut client,
            mid,
            "OracleMac",
            "Updated macro",
            "OR2",
            5,
            &[(1, 3, 0, 0, "lobby-mac-upd"), (2, 1, 0, 0, "/sit")],
        )?;
        let (_, at_cap) = wait_macro_batch(&mut client, s_cap, 48, timeout)?;
        if at_cap.iter().any(|m| m.name == "Cap49") {
            return Err("49th macro bypassed the C4 48-macro cap".to_string());
        }
        if !at_cap.iter().any(|m| m.id == mid && m.name == "OracleMac" && m.icon == 5) {
            return Err("overwrite at 48/48 failed".to_string());
        }
        extra_macro_ids = at_cap.into_iter().map(|m| m.id).filter(|&id| id != mid).collect();
        Ok(mid)
    });

    let created_macro_id = match macro_create_res {
        Ok(mid) => {
            ctx.pass(
                "lobby_relog::macro_create",
                GROUP,
                format!("MacroList (0xe7) confirmed create id={mid}, in-place overwrite rev bump, and 48/48 cap (49th rejected)"),
            );
            Some(mid)
        }
        Err(err) => {
            ctx.fail(
                "lobby_relog::macro_create",
                GROUP,
                None,
                None,
                "Macro create / overwrite / 48-cap check failed",
                Some(err),
            );
            None
        }
    };

    // Register kind=4 macro shortcut on slot 2 alongside overwritten action slot 0.
    let macro_sc_res = created_macro_id
        .ok_or_else(|| "missing created macro id for kind=4 shortcut".to_string())
        .and_then(|mid| {
            let s_msc = client.next_seq();
            send_add_shortcut(&mut client, 4, 2, mid, 0)?;
            let em = client
                .wait_packet(s_msc, timeout, |p| p.opcode == Some(0x44))
                .and_then(|p| decode_shortcut_register(&p.body).map_err(|e| format!("{e}")))?;
            if (em.kind, em.slot, em.id, em.level, em.unknown) != (4, 2, mid, None, 0) {
                return Err(format!("macro ShortCutRegister mismatch: {em:?}"));
            }
            Ok(mid)
        });
    let ack_ok = sc_overwrite_res.is_ok() && macro_sc_res.is_ok();

    // Relog to verify shortcut & all-48 macro persistence + live execution (strict LogoutSuccess 0x7e barrier)
    if let Err(err) = client.logout_and_close_ack(timeout) {
        ctx.fail(
            "lobby_relog::relogin_persistence",
            GROUP,
            Some("TON14/L2Solo#485"),
            None,
            "Logout before shortcut & macro relogin persistence failed",
            Some(err),
        );
        harness.shutdown();
        return ctx.into_result(
            &[GROUP],
            u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        );
    }
    let (mut client, ui2) = match login_and_read(game_port, ACCOUNT, true, 400, timeout) {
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

    let relog_sc_init = client
        .packet_log()
        .iter()
        .rev()
        .find(|p| p.opcode == Some(0x45))
        .and_then(|p| decode_shortcut_init(&p.body).ok());
    let slot0_entries: Vec<_> = relog_sc_init
        .as_ref()
        .map(|init| init.shortcuts.iter().filter(|s| s.slot == 0).cloned().collect())
        .unwrap_or_default();
    let slot2_entries: Vec<_> = relog_sc_init
        .as_ref()
        .map(|init| init.shortcuts.iter().filter(|s| s.slot == 2).cloned().collect())
        .unwrap_or_default();
    let bad_slots: Vec<i32> = relog_sc_init
        .as_ref()
        .map(|init| {
            init.shortcuts
                .iter()
                .filter(|s| matches!(s.slot, -1 | 5 | 6 | 7 | 120))
                .map(|s| s.slot)
                .collect()
        })
        .unwrap_or_default();
    let has_untouched_starters = relog_sc_init.as_ref().is_some_and(|init| {
        init.shortcuts
            .iter()
            .any(|s| (s.kind, s.slot, s.id, s.level, s.unknown) == (3, 3, 5, None, 1))
            && init
                .shortcuts
                .iter()
                .any(|s| (s.kind, s.slot, s.id, s.level, s.unknown) == (3, 9, 0, None, 1))
    });
    // Slot 0 must contain exactly ONE entry matching the overwritten Sit/Stand (3,0,0,7), never starter id=2 or intermediate id=3.
    let restored_action = if slot0_entries.len() == 1
        && (
            slot0_entries[0].kind,
            slot0_entries[0].slot,
            slot0_entries[0].id,
            slot0_entries[0].level,
            slot0_entries[0].unknown,
        ) == (3, 0, 0, None, 7)
    {
        Some(slot0_entries[0].clone())
    } else {
        None
    };
    let restored_macro_sc = created_macro_id.and_then(|mid| {
        if slot2_entries.len() == 1
            && (
                slot2_entries[0].kind,
                slot2_entries[0].slot,
                slot2_entries[0].id,
                slot2_entries[0].level,
                slot2_entries[0].unknown,
            ) == (4, 2, mid, None, 0)
        {
            Some(slot2_entries[0].clone())
        } else {
            None
        }
    });
    let restored_sc = restored_action.is_some()
        && restored_macro_sc.is_some()
        && bad_slots.is_empty()
        && has_untouched_starters;
    let shortcut_created = if ack_ok && restored_sc {
        let mid = restored_macro_sc.as_ref().map(|e| e.id).unwrap_or(0);
        ctx.pass(
            "lobby_relog::shortcut_register",
            GROUP,
            format!("ShortCutRegister (0x44) + relog ShortCutInit (0x45) confirmed unique overwritten slot 0 (3,0,0,u=7 vs starter id=2/id=3) and slot 2 macro (4,2,{mid})"),
        );
        true
    } else {
        ctx.fail(
            "lobby_relog::shortcut_register",
            GROUP,
            None,
            None,
            "Shortcut register / overwrite / relog uniqueness check failed",
            Some(format!(
                "overwrite={sc_overwrite_res:?} macro_sc={macro_sc_res:?} slot0={slot0_entries:?} slot2={slot2_entries:?} bad_slots={bad_slots:?} starters={has_untouched_starters}"
            )),
        );
        false
    };

    let relog_macros_res = if restored_macro_sc.is_some() || created_macro_id.is_some() {
        wait_macro_batch(&mut client, 0, 48, timeout)
    } else {
        Err("missing restored macro shortcut and created_macro_id before relog".to_string())
    };
    // Resolve the relogged macro strictly via the restored slot-2 shortcut entry id.
    let restored_macro_entry = match (&relog_macros_res, restored_macro_sc.as_ref()) {
        (Ok((_rev, list)), Some(macro_sc)) => {
            if list.iter().any(|m| m.name == "Cap49") {
                None
            } else {
                list.iter()
                    .find(|e| {
                        let cmds: Vec<(u8, &str)> =
                            e.commands.iter().map(|c| (c.cmd_type, c.command.as_str())).collect();
                        e.id == macro_sc.id
                            && e.name == "OracleMac"
                            && e.descr == "Updated macro"
                            && e.acronym == "OR2"
                            && e.icon == 5
                            && cmds == vec![(3, "lobby-mac-upd"), (1, "/sit")]
                    })
                    .cloned()
            }
        }
        _ => None,
    };
    let restored_macro = restored_macro_entry.is_some();

    // Live execution of restored slot-0 action id + macro resolved via restored slot-2 shortcut id.
    let relog_exec_res = (|| -> Result<(), String> {
        let relog_actor_id = ui2
            .object_id
            .ok_or_else(|| "missing object_id on relog UserInfo".to_string())?;
        if relog_actor_id != ui.actor_id {
            return Err(format!("relog object_id drifted: {} != {}", relog_actor_id, ui.actor_id));
        }
        let action_sc = restored_action
            .as_ref()
            .ok_or_else(|| "missing restored slot-0 action shortcut for execution".to_string())?;
        let entry = restored_macro_entry
            .as_ref()
            .ok_or_else(|| "missing restored OracleMac resolved from slot-2 shortcut".to_string())?;
        // Execute the exact action id restored in slot 0 (Sit/Stand = 0).
        let s_sit = client.next_seq();
        client.action_use(action_sc.id, false, false)?;
        let _ = client.wait_packet(s_sit, timeout, |p| {
            p.opcode == Some(0x2f)
                && decode_change_wait_type(&p.body).is_ok_and(|(oid, wt)| oid == relog_actor_id && wt == 0)
        })?;
        let s_stand = client.next_seq();
        client.action_use(action_sc.id, false, false)?;
        let _ = client.wait_packet(s_stand, timeout, |p| {
            p.opcode == Some(0x2f)
                && decode_change_wait_type(&p.body).is_ok_and(|(oid, wt)| oid == relog_actor_id && wt == 1)
        })?;
        // Macro commands (chat ping + /sit -> stand).
        for cmd in &entry.commands {
            match cmd.cmd_type {
                3 => {
                    let s_say = client.next_seq();
                    client.say(&cmd.command, 0, None)?;
                    let _ = client.wait_packet(s_say, timeout, |p| {
                        p.opcode == Some(0x4a)
                            && decode_speak(&p.body).is_ok_and(|sp| {
                                sp.speaker_id == relog_actor_id
                                    && sp.kind == 0
                                    && sp.text == "lobby-mac-upd"
                            })
                    })?;
                }
                1 if cmd.command == "/sit" => {
                    let sm_sit = client.next_seq();
                    client.change_wait_type(0)?;
                    let _ = client.wait_packet(sm_sit, timeout, |p| {
                        p.opcode == Some(0x2f)
                            && decode_change_wait_type(&p.body)
                                .is_ok_and(|(oid, wt)| oid == relog_actor_id && wt == 0)
                    })?;
                    let sm_stand = client.next_seq();
                    client.change_wait_type(1)?;
                    let _ = client.wait_packet(sm_stand, timeout, |p| {
                        p.opcode == Some(0x2f)
                            && decode_change_wait_type(&p.body)
                                .is_ok_and(|(oid, wt)| oid == relog_actor_id && wt == 1)
                    })?;
                }
                other => return Err(format!("unexpected restored macro command: {other} {:?}", cmd.command)),
            }
        }
        Ok(())
    })();

    if restored_sc && relog_exec_res.is_ok() {
        ctx.pass(
            "lobby_relog::shortcut_relog_persist",
            GROUP,
            "ShortCutInit (0x45) restored unique overwritten action (3,0,0,u=7) and macro (4,2,mid), excluded invalid slots, preserved starters, and executed restored ids live after relog",
        );
    } else {
        ctx.fail(
            "lobby_relog::shortcut_relog_persist",
            GROUP,
            None,
            None,
            "Shortcut relog persistence / execution check failed",
            Some(format!("restored_sc={restored_sc} exec={relog_exec_res:?}")),
        );
    }

    if restored_macro && relog_exec_res.is_ok() {
        ctx.pass(
            "lobby_relog::macro_relog_persist",
            GROUP,
            "MacroList (0xe7) restored all 48 macros (excl. Cap49) with overwritten OracleMac fields and executed both commands live after relog",
        );
    } else {
        ctx.fail(
            "lobby_relog::macro_relog_persist",
            GROUP,
            None,
            None,
            "Macro 48-cap relog persistence / execution check failed",
            Some(format!(
                "restored_macro={restored_macro} batch_err={:?} exec={relog_exec_res:?}",
                relog_macros_res.as_ref().err()
            )),
        );
    }

    // Remove slot 0 and delete OracleMac (without manually removing slot 2 to prove cascade delete),
    // then delete all 47 remaining cap macros so DB cleanup is complete.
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
        let expected_after_mid = extra_macro_ids.len();
        if let Err(err) = send_macro_delete(&mut client, mid)
            .and_then(|()| wait_macro_batch(&mut client, seq_del, expected_after_mid, timeout).map(|_| ()))
        {
            cleanup_errors.push(format!("MacroDelete (0xc2) for {mid} failed: {err}"));
        }
        let mut remaining = extra_macro_ids.len();
        for extra_id in &extra_macro_ids {
            remaining = remaining.saturating_sub(1);
            let sq = client.next_seq();
            if let Err(err) = send_macro_delete(&mut client, *extra_id)
                .and_then(|()| wait_macro_batch(&mut client, sq, remaining, timeout).map(|_| ()))
            {
                cleanup_errors.push(format!("MacroDelete (0xc2) for cap macro {extra_id} failed: {err}"));
                break;
            }
        }
    }
    client.pump(Duration::from_millis(200));

    // Flush shortcut/macro deletes via logout before read-only SQLite checks.
    if let Err(err) = client.logout_and_close_ack(timeout) {
        cleanup_errors.push(format!("logout_and_close_ack before DB read failed: {err}"));
    }

    if shortcut_created {
        match count_shortcut_slot_ro(&db_path, CHAR_NAME, 0) {
            Ok(0) => {}
            Ok(n) => cleanup_errors.push(format!("expected 0 rows in slot 0 after RemoveShortcut(0), found {n}")),
            Err(err) => cleanup_errors.push(format!("slot 0 read-only check failed: {err}")),
        }
        for &(skind, sslot, sid) in &[(3, 3, 5), (3, 9, 0)] {
            match has_shortcut_row_ro(&db_path, CHAR_NAME, skind, sslot, sid) {
                Ok(true) => {}
                Ok(false) => cleanup_errors.push(format!("untouched starter shortcut ({skind},{sslot},{sid}) missing after cleanup")),
                Err(err) => cleanup_errors.push(format!("starter shortcut ({skind},{sslot},{sid}) read-only check failed: {err}")),
            }
        }
        match count_invalid_shortcuts_ro(&db_path, CHAR_NAME) {
            Ok(0) => {}
            Ok(n) => cleanup_errors.push(format!("expected 0 invalid shortcut rows, found {n}")),
            Err(err) => cleanup_errors.push(format!("invalid shortcut read-only check failed: {err}")),
        }
    }
    if let Some(mid) = created_macro_id {
        match count_shortcut_slot_ro(&db_path, CHAR_NAME, 2) {
            Ok(0) => {}
            Ok(n) => cleanup_errors.push(format!("expected 0 rows in slot 2 after cascade delete of macro {mid}, found {n}")),
            Err(err) => cleanup_errors.push(format!("cascade slot 2 read-only check failed: {err}")),
        }
        match count_char_rows_ro(&db_path, "macros", CHAR_NAME) {
            Ok(0) => {}
            Ok(n) => cleanup_errors.push(format!("expected 0 macro rows after deleting all 48, found {n}")),
            Err(err) => cleanup_errors.push(format!("macro read-only check failed: {err}")),
        }
    }
    if cleanup_errors.is_empty() {
        ctx.pass(
            "lobby_relog::cleanup_persisted",
            GROUP,
            "Cleared slot 0 (0 rows), cascade-deleted slot 2 macro shortcut (0 rows), preserved untouched starters (3,3,5) and (3,9,0), rejected invalid rows, and deleted all 48 macros (SQLite read-only verified)",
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
    } else {
        let _ = client.logout_and_close_ack(timeout);
    }

    // 4. Buff persistence via real `.admin` -> `admin-full-buff` -> logout -> inspect `characters.effects` -> relogin `0x7f`
    let (pre_buff_effects, buff_send, post_buff_effects) = if need_admin_buff {
        let pre = read_char_effects_ro(&db_path, CHAR_NAME)
            .and_then(|raw| count_effects_json_entries(&raw).map(|n| (raw, n)));
        let send = login_and_read(game_port, ACCOUNT, true, 200, timeout).and_then(|(mut bc, _)| {
            let s_adm = bc.next_seq();
            let res = bc.say(".admin", 0, None).and_then(|()| {
                let html_pkt = bc.wait_packet(s_adm, timeout, |p| p.opcode == Some(0x0f))?;
                let _ = bc.wait_packet(html_pkt.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))?;
                let s_buff = bc.next_seq();
                bc.bypass("admin-full-buff")?;
                let _ = bc.wait_packet(s_buff, timeout, |p| p.opcode == Some(0x7f))?;
                Ok(())
            });
            let logout_res = bc.logout_and_close_ack(timeout);
            res.and(logout_res)
        });
        let post = read_char_effects_ro(&db_path, CHAR_NAME)
            .and_then(|raw| count_effects_json_entries(&raw).map(|n| (raw, n)));
        (Some(pre), Some(send), Some(post))
    } else {
        (None, None, None)
    };

    // 5. Upgraded rapid 3-cycle relog conservation check: verifies adena, arrow stack (25),
    //    weapon enchant (+1), active buffs (0x7f), HP/MP/CP, EXP/SP, walked (x,y,z), and DB parity.
    let mut relogin_abn_count: Option<usize> = None;
    let rapid_res = if need_rapid { Some((|| -> Result<String, String> {
        let (mut prep, prep_ui) = login_and_read(game_port, ACCOUNT, true, 200, timeout)?;
        // Raise to Lv 2 so EXP/level conservation proves non-trivial values (not hardcoded 0/1).
        admin_set_level(&mut prep, 2, timeout)?;
        let prep_after_lvl = prep
            .packet_log()
            .iter()
            .rev()
            .find(|p| p.opcode == Some(0x04))
            .and_then(|p| decode_user_info(&p.body).ok())
            .ok_or_else(|| "missing UserInfo (0x04) after admin-set-level 2".to_string())?;
        let prep_abn_ids: std::collections::BTreeSet<i32> = prep
            .wait_packet(0, timeout, |p| p.opcode == Some(0x7f))
            .ok()
            .and_then(|p| decode_abnormal_status_entries(&p.body).ok())
            .map(|entries| entries.into_iter().map(|(sid, _, _)| sid).collect())
            .unwrap_or_default();
        if prep_abn_ids.is_empty() {
            prep.close_now();
            return Err("missing active buffs (0x7f) before rapid 3x relog".to_string());
        }
        admin_give_adena(&mut prep, CHAR_NAME, 50_000, timeout)?;
        let arrow_items = admin_shop_buy(&mut prep, "supply-arrows", WOODEN_ARROW_ID, 25, timeout)?;
        let arrow_qty: u32 = arrow_items
            .iter()
            .filter(|i| i.item_id == WOODEN_ARROW_ID)
            .map(|i| i.amount)
            .sum();
        if arrow_qty < 25 {
            prep.close_now();
            return Err(format!("expected >=25 Wooden Arrows after buy, got {arrow_qty}"));
        }
        let wpn_items = admin_shop_buy(&mut prep, "weapon-d", SWORD_OF_REVOLUTION_ID, 1, timeout)?;
        let wpn_obj_id = wpn_items
            .iter()
            .find(|i| i.item_id == SWORD_OF_REVOLUTION_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| "Sword of Revolution missing after admin-shop buy".to_string())?;
        let scr_items = admin_shop_buy(
            &mut prep,
            "enchant-weapon-normal",
            ENCHANT_WEAPON_D_ID,
            1,
            timeout,
        )?;
        let scr_obj_id = scr_items
            .iter()
            .find(|i| i.item_id == ENCHANT_WEAPON_D_ID)
            .map(|i| i.object_id)
            .ok_or_else(|| "Enchant Weapon (D) scroll missing after admin-shop buy".to_string())?;
        let seq_arm = prep.next_seq();
        prep.use_item(scr_obj_id)?;
        prep.wait_packet(seq_arm, timeout, |p| p.opcode == Some(0x6f))?;
        let seq_enc = prep.next_seq();
        prep.enchant_item(wpn_obj_id)?;
        let enc_pkt = prep.wait_packet(seq_enc, timeout, |p| p.opcode == Some(0x81))?;
        let enc_code = (enc_pkt.body.len() >= 5).then(|| {
            i32::from_le_bytes([
                enc_pkt.body[1],
                enc_pkt.body[2],
                enc_pkt.body[3],
                enc_pkt.body[4],
            ])
        });
        if enc_code != Some(0) {
            prep.close_now();
            return Err(format!("expected safe +1 EnchantResult(0), got {enc_code:?}"));
        }
        // Walk from base position so hot_world coordinates must be flushed across all 3 relogs.
        let target_x = prep_ui.x.saturating_add(150);
        let target_y = prep_ui.y.saturating_add(80);
        prep.walk(target_x, target_y, prep_ui.z, prep_ui.x, prep_ui.y, prep_ui.z)?;
        prep.pump(Duration::from_millis(850));
        let exp_adena = items_list_adena_total(&prep)?;
        prep.logout_and_close_ack(timeout)?;

        let exp_loc = read_char_loc_ro(&db_path, CHAR_NAME)?;
        if (i64::from(exp_loc.0) - i64::from(prep_ui.x)).abs() <= 10
            && (i64::from(exp_loc.1) - i64::from(prep_ui.y)).abs() <= 10
        {
            return Err(format!(
                "walk did not flush before relog: exp_loc={exp_loc:?} stayed at start ({}, {})",
                prep_ui.x, prep_ui.y
            ));
        }
        let (exp_xp, exp_sp, exp_lvl) = read_char_vitals_ro(&db_path, CHAR_NAME)?;
        if exp_lvl < 2 || exp_xp <= 0 {
            return Err(format!("expected non-trivial lvl>=2/exp>0 before relog, got lvl={exp_lvl} exp={exp_xp}"));
        }
        let exp_rows = count_char_rows_ro(&db_path, "items", CHAR_NAME)?;
        let mut last_ui_hp_mp_cp = Some((prep_after_lvl.hp, prep_after_lvl.mp, prep_after_lvl.cp));

        for cycle in 1..=3 {
            let mut c = C4WireClient::authenticate(
                "127.0.0.1",
                auth_port,
                Some(game_port),
                ACCOUNT,
                AUTH_PASS,
                timeout,
            )?;
            let _ = c.wait_char_select(0, timeout)?;
            let cui = c.enter_world_wait_items(0, true, timeout)?;
            let abn_entries = c
                .wait_packet(0, timeout, |p| p.opcode == Some(0x7f))
                .map_err(|e| format!("cycle {cycle} missing 0x7f: {e}"))
                .and_then(|p| decode_abnormal_status_entries(&p.body))?;
            // Read the final post-effect UserInfo (0x04) emitted on EnterWorld (carries computed max/cur CP).
            c.pump(Duration::from_millis(80));
            let cui = c
                .packet_log()
                .iter()
                .rev()
                .find(|p| p.opcode == Some(0x04))
                .and_then(|p| decode_user_info(&p.body).ok())
                .unwrap_or(cui);
            let abn_ids: std::collections::BTreeSet<i32> =
                abn_entries.iter().map(|&(sid, _, _)| sid).collect();
            if cycle == 1 {
                relogin_abn_count = Some(abn_entries.len());
            }
            if abn_ids != prep_abn_ids {
                c.close_now();
                return Err(format!("cycle {cycle} buff IDs drifted: got={abn_ids:?} expected={prep_abn_ids:?}"));
            }
            let il = c
                .packet_log()
                .iter()
                .rev()
                .find(|p| p.opcode == Some(0x1b))
                .and_then(|p| decode_items_list(&p.body).ok())
                .ok_or_else(|| format!("cycle {cycle} missing ItemsList (0x1b)"))?;
            let got_adena: i64 = il
                .items
                .iter()
                .filter(|i| i.item_id == ADENA_ITEM_ID)
                .fold(0i64, |acc, i| acc.saturating_add(i64::from(i.amount)));
            let got_arrows: u32 = il
                .items
                .iter()
                .filter(|i| i.item_id == WOODEN_ARROW_ID)
                .map(|i| i.amount)
                .sum();
            let got_enchant = il
                .items
                .iter()
                .find(|i| i.object_id == wpn_obj_id && i.item_id == SWORD_OF_REVOLUTION_ID)
                .map(|i| i.enchant);
            if got_adena != exp_adena
                || got_arrows != arrow_qty
                || got_enchant != Some(1)
                || i64::try_from(il.items.len()).unwrap_or(i64::MAX) != exp_rows
            {
                c.close_now();
                return Err(format!(
                    "cycle {cycle} inventory mismatch: adena={got_adena}/{exp_adena} arrows={got_arrows}/{arrow_qty} enchant={got_enchant:?}/Some(1) rows={}/{exp_rows}",
                    il.items.len()
                ));
            }
            if (i64::from(cui.x) - i64::from(exp_loc.0)).abs() > 10
                || (i64::from(cui.y) - i64::from(exp_loc.1)).abs() > 10
                || i64::from(cui.exp) != exp_xp
                || i64::from(cui.sp) != exp_sp
                || i64::from(cui.level) != exp_lvl
                || cui.hp <= 0
                || cui.mp <= 0
                || cui.cp <= 0
            {
                c.close_now();
                return Err(format!(
                    "cycle {cycle} state mismatch: loc=({},{})/{exp_loc:?} exp={}/{exp_xp} sp={}/{exp_sp} lvl={}/{exp_lvl} hp={} mp={} cp={}",
                    cui.x, cui.y, cui.exp, cui.sp, cui.level, cui.hp, cui.mp, cui.cp
                ));
            }
            if let Some((ehp, emp, ecp)) = last_ui_hp_mp_cp {
                if (cui.hp - ehp).abs() > 5 || (cui.mp - emp).abs() > 5 || (cui.cp - ecp).abs() > 5 {
                    c.close_now();
                    return Err(format!(
                        "cycle {cycle} vitals drifted: got=({},{},{}) expected=({ehp},{emp},{ecp})",
                        cui.hp, cui.mp, cui.cp
                    ));
                }
            } else {
                last_ui_hp_mp_cp = Some((cui.hp, cui.mp, cui.cp));
            }
            c.logout_and_close_ack(timeout)?;
        }

        let db_adena = read_char_adena_ro(&db_path, CHAR_NAME)?;
        let db_rows = count_char_rows_ro(&db_path, "items", CHAR_NAME)?;
        if db_adena != exp_adena || db_rows != exp_rows || harness.first_error_line().is_some() {
            return Err(format!(
                "post-relog DB mismatch: adena={db_adena}/{exp_adena} rows={db_rows}/{exp_rows} server_err={:?}",
                harness.first_error_line()
            ));
        }
        Ok(format!(
            "3-cycle authenticated relog conserved adena={exp_adena}, arrows={arrow_qty}, +1 SwordOfRev, {} buffs, EXP/SP=({exp_xp},{exp_sp}), HP/MP/CP={last_ui_hp_mp_cp:?}, walked loc={exp_loc:?}, rows={exp_rows}, 0 server errors",
            prep_abn_ids.len()
        ))
    })()) } else { None };

    if let (Some(pre_buff_effects), Some(buff_send), Some(post_buff_effects)) =
        (pre_buff_effects, buff_send, post_buff_effects)
    {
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
        (Ok(_), Ok(()), Ok((raw, count)), Some(abn)) if count > 0 && abn == count => {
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

    }

    if let Some(rapid_res) = rapid_res {
        match rapid_res {
            Ok(msg) => ctx.pass("lobby_relog::rapid_relog_3x", GROUP, msg),
            Err(err) => ctx.fail(
                "lobby_relog::rapid_relog_3x",
                GROUP,
                Some("TON14/L2Solo#485"),
                None,
                "Rapid 3-cycle relog persistence check failed",
                Some(err),
            ),
        }
    }

    if need_buff_expiry {
        match check_buff_expiry_relog_parity(game_port, &db_path, relogin_abn_count, timeout) {
            Ok(msg) => {
                ctx.pass_with_rule(
                    "lobby_relog::buff_expiry_relog_parity",
                    GROUP,
                    "effect.expiry_persistence",
                    msg,
                );
            }
            Err(err) => {
                ctx.fail(
                    "lobby_relog::buff_expiry_relog_parity",
                    GROUP,
                    Some("TON14/L2Solo#293"),
                    Some("effect.expiry_persistence"),
                    "Buff expiry/count parity failed across relogin",
                    Some(err),
                );
            }
        }
    }

    if need_cooldown {
        match run_cooldown_relog_cycle_probe(game_port, &db_path, timeout) {
            Ok(msg) => {
                ctx.pass_with_rule(
                    "lobby_relog::skill_cooldown_relog_cycle",
                    GROUP,
                    "effect.expiry_persistence",
                    msg,
                );
            }
            Err(err) => {
                ctx.fail(
                    "lobby_relog::skill_cooldown_relog_cycle",
                    GROUP,
                    Some("TON14/L2Solo#293"),
                    Some("effect.expiry_persistence"),
                    "Skill cooldown persistence/expiry cycle failed across relogin",
                    Some(err),
                );
            }
        }
    }

    if need_toggle {
        match run_toggle_relog_persistence_probe(game_port, &db_path, timeout) {
            Ok(msg) => {
                ctx.pass_with_rule(
                    "lobby_relog::buff_and_effect_relog_persistence",
                    GROUP,
                    "effect.expiry_persistence",
                    msg,
                );
            }
            Err(err) => {
                ctx.fail(
                    "lobby_relog::buff_and_effect_relog_persistence",
                    GROUP,
                    Some("TON14/L2Solo#293"),
                    Some("effect.expiry_persistence"),
                    "Toggle persistence across logout/relogin failed",
                    Some(err),
                );
            }
        }
    }

    if need_race {
        match run_concurrent_logout_race_probe(game_port, &db_path, timeout) {
            Ok(msg) if harness.first_error_line().is_none() => {
                ctx.pass("lobby_relog::concurrent_logout_race", GROUP, msg);
            }
            Ok(msg) => {
                ctx.fail(
                    "lobby_relog::concurrent_logout_race",
                    GROUP,
                    Some("TON14/L2Solo#485"),
                    None,
                    "Concurrent Logout-vs-AuthLogin race saw server error line",
                    Some(format!("{msg}; server_err={:?}", harness.first_error_line())),
                );
            }
            Err(err) => {
                ctx.fail(
                    "lobby_relog::concurrent_logout_race",
                    GROUP,
                    Some("TON14/L2Solo#485"),
                    None,
                    "Concurrent Logout-vs-AuthLogin persistence race check failed",
                    Some(format!("{err}; server_err={:?}", harness.first_error_line())),
                );
            }
        }
    }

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
    }

    // Isolated allowDirectZeroAuth=false server for LoginServer auth + 5-race/9-class lobby contracts.
    if need_auth_races {
        run_login_server_auth_and_races_lobby(config, &mut ctx, timeout);
    }

    if config.check_filter.is_some() {
        ctx.checks.retain(|c| {
            c.status == crate::oracles::OracleStatus::Fail || config.matches_check(&c.id)
        });
    }

    ctx.into_result(
        &[GROUP],
        u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_effects_summary_splits_active_expired_and_toggles() {
        let raw = r#"[
            {"id":1040,"expiresAt":2000},
            {"id":1068,"expiresAt":900},
            {"id":1204,"expiresAt":1000,"toggle":true},
            {"id":1001,"expiresAt":null,"toggle":true}
        ]"#;
        assert_eq!(parse_effects_summary(raw, 1000), Ok((2, 2, 2)));
        assert_eq!(parse_effects_summary("", 1000), Ok((0, 0, 0)));
        assert!(parse_effects_summary(r#"[{"id":1}]"#, 1000).is_err());
        assert!(parse_effects_summary("{}", 1000).is_err());
    }

    #[test]
    fn parse_cooldown_rows_and_decode_skill_cool_time() {
        let raw = r#"[{"id":1216,"level":1,"until":50000,"duration":10000}]"#;
        assert_eq!(
            parse_cooldown_rows(raw),
            Ok(vec![PersistedCooldownRow {
                id: 1216,
                level: 1,
                until_ms: 50_000,
                duration_ms: 10_000,
            }])
        );
        assert!(parse_cooldown_rows(r#"[{"id":1216}]"#).is_err());

        let mut buf = vec![0xc1];
        buf.extend_from_slice(&1i32.to_le_bytes());
        buf.extend_from_slice(&1216i32.to_le_bytes());
        buf.extend_from_slice(&1i32.to_le_bytes());
        buf.extend_from_slice(&10i32.to_le_bytes());
        buf.extend_from_slice(&7i32.to_le_bytes());
        assert_eq!(
            decode_skill_cool_time(&buf),
            Ok(vec![SkillCoolTimeEntry {
                skill_id: 1216,
                level: 1,
                duration_sec: 10,
                remaining_sec: 7,
            }])
        );
        assert!(decode_skill_cool_time(&buf[..10]).is_err());
    }

    #[test]
    fn decode_magic_skill_use_and_abnormal_status_entries() {
        let mut msu = vec![0x48];
        msu.extend_from_slice(&42i32.to_le_bytes());
        msu.extend_from_slice(&99i32.to_le_bytes());
        msu.extend_from_slice(&1216i32.to_le_bytes());
        assert_eq!(decode_magic_skill_use_header(&msu), Some((42, 1216)));
        assert_eq!(decode_magic_skill_use_header(&msu[..8]), None);

        let mut abn = vec![0x7f];
        abn.extend_from_slice(&1i16.to_le_bytes());
        abn.extend_from_slice(&1001i32.to_le_bytes());
        abn.extend_from_slice(&1i16.to_le_bytes());
        abn.extend_from_slice(&(-1i32).to_le_bytes());
        assert_eq!(
            decode_abnormal_status_entries(&abn),
            Ok(vec![(1001, 1, -1)])
        );
        assert!(decode_abnormal_status_entries(&abn[..8]).is_err());
    }
}
