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
const ACCOUNT_MAGE: &str = "headless_2";
const CHAR_MAGE: &str = "HeadlessChar2";
const ACCOUNT_TOGGLE: &str = "headless_3";
const CHAR_TOGGLE: &str = "HeadlessChar3";
const ACCOUNT_BUFF_EXP: &str = "headless_4";
const CHAR_BUFF_EXP: &str = "HeadlessChar4";
const SELF_HEAL_SKILL_ID: i32 = 1216;
const SOUL_CRY_SKILL_ID: i32 = 1001;
const DASH_SKILL_ID: i32 = 4;
const ADENA_ITEM_ID: i32 = 57;
const RACE_CYCLES: usize = 5;
const RACE_ADENA_PER_CYCLE: i64 = 10_000;
const RACE_WALK_STEP: i32 = 120;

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
    let (mut orc, _ui) = login_and_read(game_port, ACCOUNT_TOGGLE, true, 250, timeout)?;
    let cast_seq = orc.next_seq();
    orc.skill_use(SOUL_CRY_SKILL_ID, false, false)?;
    let _live_abn_pkt = orc.wait_packet(cast_seq, timeout, |p| {
        p.opcode == Some(0x7f)
            && decode_abnormal_status_entries(&p.body)
                .is_ok_and(|entries| entries.iter().any(|&(sid, _, _)| sid == SOUL_CRY_SKILL_ID))
    })?;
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
    orc2.logout_and_close_ack(timeout)
        .map_err(|e| format!("orc toggle relogin logout failed: {e}"))?;

    if !db_has_toggle || !relogin_has_toggle {
        return Err(format!(
            "toggle Soul Cry ({SOUL_CRY_SKILL_ID}) dropped across logout/relogin (expected togglesPersisted=true per effect.expiry_persistence): db_has_toggle={db_has_toggle} relogin_has_toggle={relogin_has_toggle} db_effects={raw_db_effects:?}"
        ));
    }
    Ok(format!(
        "toggle Soul Cry ({SOUL_CRY_SKILL_ID}) persisted in DB and restored in 0x7f across relogin"
    ))
}

fn run_concurrent_logout_race_probe(
    game_port: u16,
    db_path: &Path,
    timeout: Duration,
) -> Result<String, String> {
    let initial_adena = read_char_adena_ro(db_path, CHAR_NAME)?;
    let initial_items = count_char_rows_ro(db_path, "items", CHAR_NAME)?;
    let expected_items = if initial_adena > 0 {
        initial_items
    } else {
        initial_items.saturating_add(1)
    };
    let mut pre_walk_x = 0i32;
    let mut last_walk_direction = 1i32;
    let mut race_notes = Vec::new();

    for cycle in 1..=RACE_CYCLES {
        let (mut c, ui) = login_and_read(game_port, ACCOUNT, true, 120, timeout)
            .map_err(|e| format!("cycle {cycle} login failed: {e}"))?;
        let adm_seq = c.next_seq();
        c.say(".admin", 0, None)?;
        let html_pkt = c.wait_packet(adm_seq, timeout, |p| p.opcode == Some(0x0f))?;
        c.wait_packet(html_pkt.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))
            .map_err(|e| format!("cycle {cycle} missing .admin ActionFailed (0x25) barrier: {e}"))?;
        let give_seq = c.next_seq();
        c.bypass(&format!("admin-give-adena {CHAR_NAME} {RACE_ADENA_PER_CYCLE}"))?;
        c.wait_packet(give_seq, timeout, |p| {
            p.opcode == Some(0x1b)
                || (p.opcode == Some(0x4a)
                    && crate::wire_client::decode_speak(&p.body)
                        .is_ok_and(|sp| sp.text.contains("Received") && sp.text.contains("Adena")))
        })
        .map_err(|e| format!("cycle {cycle} admin-give-adena produced no ack: {e}"))?;

        // Mutate TRUE logout-flushed state: walk via MoveBackwardToLocation (0x01), which updates
        // hot_world immediately and is only flushed to SQLite by despawn_session_actor.
        let dir = if cycle % 2 == 1 { 1i32 } else { -1i32 };
        last_walk_direction = dir;
        pre_walk_x = read_char_loc_ro(db_path, CHAR_NAME)?.0;
        let to_x = ui.x.saturating_add(dir * RACE_WALK_STEP);
        c.walk(to_x, ui.y, ui.z, ui.x, ui.y, ui.z)
            .map_err(|e| format!("cycle {cycle} walk failed: {e}"))?;
        c.pump(Duration::from_millis(650));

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
            racer_sock.game_auth_login(ACCOUNT, 0, 0)?;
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
            race_notes.push(format!("c{cycle}:auth_won({send_err})"));
        } else {
            race_notes.push(format!("c{cycle}:logout_sent"));
        }

        racer_handle
            .join()
            .map_err(|_| format!("cycle {cycle} racer thread panicked"))?
            .map_err(|e| format!("cycle {cycle} concurrent AuthLogin/EnterWorld failed: {e}"))?;

        let post_db_x = read_char_loc_ro(db_path, CHAR_NAME)?.0;
        let moved_delta = i64::from(post_db_x) - i64::from(pre_walk_x);
        if (dir > 0 && moved_delta <= 0) || (dir < 0 && moved_delta >= 0) {
            return Err(format!(
                "cycle {cycle}: walked hot_world position was lost/not flushed on logout/AuthLogin race (pre_db_x={pre_walk_x} post_db_x={post_db_x} dir={dir})"
            ));
        }
    }

    let expected_adena = initial_adena.saturating_add(RACE_ADENA_PER_CYCLE * (RACE_CYCLES as i64));
    let db_adena = read_char_adena_ro(db_path, CHAR_NAME)?;
    let db_loc = read_char_loc_ro(db_path, CHAR_NAME)?;
    let final_items = count_char_rows_ro(db_path, "items", CHAR_NAME)?;

    let (verify_client, vui) = login_and_read(game_port, ACCOUNT, true, 200, timeout)?;
    let wire_adena = items_list_adena_total(&verify_client)?;
    let wire_loc = (vui.x, vui.y, vui.z);
    verify_client
        .logout_and_close_ack(timeout)
        .map_err(|e| format!("verify_client logout failed: {e}"))?;

    let final_delta = i64::from(db_loc.0) - i64::from(pre_walk_x);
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
            "state/conservation mismatch after {RACE_CYCLES} Logout-vs-AuthLogin race cycles: db_adena={db_adena} wire_adena={wire_adena} expected_adena={expected_adena} items={final_items}/{expected_items} pre_walk_x={pre_walk_x} db_loc={db_loc:?} wire_loc={wire_loc:?} dir={last_walk_direction}"
        ));
    }

    Ok(format!(
        "{RACE_CYCLES} barrier-synced Logout(0x09)-vs-AuthLogin(0x08) cycles conserved adena={db_adena}, items={final_items}, and flushed walked loc={db_loc:?} ({})",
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

    // Relog to verify shortcut & macro persistence (strict LogoutSuccess 0x7e barrier)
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
    let s_adm = client.next_seq();
    let buff_send = client
        .say(".admin", 0, None)
        .and_then(|()| {
            let html_pkt = client.wait_packet(s_adm, timeout, |p| p.opcode == Some(0x0f))?;
            let _ = client.wait_packet(html_pkt.seq.saturating_add(1), timeout, |p| p.opcode == Some(0x25))?;
            let s_buff = client.next_seq();
            client.bypass("admin-full-buff")?;
            let _ = client.wait_packet(s_buff, timeout, |p| p.opcode == Some(0x7f))?;
            Ok(())
        });
    let buff_logout_res = client.logout_and_close_ack(timeout);
    if let Err(err) = buff_logout_res {
        cleanup_errors.push(format!("logout_and_close_ack before DB read failed: {err}"));
    }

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
                        .wait_packet(0, timeout, |p| p.opcode == Some(0x7f))
                        .ok()
                        .and_then(|p| decode_abnormal_status_entries(&p.body).ok())
                        .map(|entries| entries.len());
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
