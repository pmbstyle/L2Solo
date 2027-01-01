//! Pure safe Rust live TCP base-game smoke suites replacing the 7 legacy JS smokes.

pub mod death_quest;
pub mod e2e;
pub mod echelon2;
pub mod exp;
pub mod no_bots;
pub mod npc_dialog;
pub mod party_trade;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::cli::SmokeSuite;
use crate::server_harness::{ExternalEndpoints, ScopedExternalEndpointsGuard};
use crate::wire_client::{
    decode_npc_info_header, decode_siege_npc_info, decode_system_message, decode_user_info_header,
    C4WireClient, LoggedPacket, NpcInfoHeader, SiegeNpcInfoPacket, SysMsgParam,
    SystemMessagePacket, UserInfoHeader,
};

/// Configuration shared across all smoke suites.
#[derive(Clone, Debug)]
pub struct SmokeConfig {
    pub repo_root: PathBuf,
    pub binary_path: PathBuf,
    pub data_dir: Option<PathBuf>,
    pub timeout: Duration,
    pub external_endpoints: Option<ExternalEndpoints>,
}

impl SmokeConfig {
    pub fn effective_data_dir(&self) -> PathBuf {
        self.data_dir
            .clone()
            .unwrap_or_else(|| self.repo_root.join("data"))
    }
}

/// One named check inside a smoke suite.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SmokeCheck {
    pub name: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Result of executing one smoke suite.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmokeSuiteReport {
    pub suite: String,
    pub ok: bool,
    pub elapsed_ms: u64,
    pub checks: Vec<SmokeCheck>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_log_tail: Option<String>,
}

/// Aggregate result for `--ci-smoke`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmokeRunReport {
    pub ok: bool,
    pub binary: String,
    pub suites: Vec<SmokeSuiteReport>,
    pub total_elapsed_ms: u64,
}

/// Context passed into each smoke suite to record checks uniformly.
pub struct SuiteCtx {
    pub checks: Vec<SmokeCheck>,
    pub quiet: bool,
    pub suite_name: &'static str,
}

impl SuiteCtx {
    pub fn new(suite_name: &'static str, quiet: bool) -> Self {
        Self {
            checks: Vec::new(),
            quiet,
            suite_name,
        }
    }

    pub fn pass(&mut self, name: impl Into<String>, detail: Option<String>) {
        let name = name.into();
        if !self.quiet {
            match &detail {
                Some(d) => println!("[PASS] {}: {} ({})", self.suite_name, name, d),
                None => println!("[PASS] {}: {}", self.suite_name, name),
            }
        }
        self.checks.push(SmokeCheck {
            name,
            ok: true,
            detail,
        });
    }
}

/// Runs the selected smoke suite(s) and returns the aggregate report.
pub fn run_smokes(config: &SmokeConfig, suite: SmokeSuite, json_mode: bool) -> SmokeRunReport {
    let _external_guard = config
        .external_endpoints
        .clone()
        .map(ScopedExternalEndpointsGuard::enter);
    let list: Vec<SmokeSuite> = match suite {
        SmokeSuite::All => vec![
            SmokeSuite::Exp,
            SmokeSuite::PartyTrade,
            SmokeSuite::NoBots,
            SmokeSuite::DeathQuest,
            SmokeSuite::Echelon2,
            SmokeSuite::E2e,
            SmokeSuite::NpcDialog,
        ],
        other => vec![other],
    };

    let overall_start = Instant::now();
    let mut reports = Vec::with_capacity(list.len());
    for item in list {
        let start = Instant::now();
        let mut ctx = SuiteCtx::new(item.as_str(), json_mode);
        let outcome = match item {
            SmokeSuite::Exp => exp::run(config, &mut ctx),
            SmokeSuite::PartyTrade => party_trade::run(config, &mut ctx),
            SmokeSuite::NoBots => no_bots::run(config, &mut ctx),
            SmokeSuite::DeathQuest => death_quest::run(config, &mut ctx),
            SmokeSuite::Echelon2 => echelon2::run(config, &mut ctx),
            SmokeSuite::E2e => e2e::run(config, &mut ctx),
            SmokeSuite::NpcDialog => npc_dialog::run(config, &mut ctx),
            SmokeSuite::All => unreachable!(),
        };
        let elapsed_ms = start.elapsed().as_millis() as u64;
        let report = match outcome {
            Ok(()) => {
                if !json_mode {
                    println!(
                        "GREEN: suite '{}' passed ({} checks, {} ms)",
                        item.as_str(),
                        ctx.checks.len(),
                        elapsed_ms
                    );
                }
                SmokeSuiteReport {
                    suite: item.as_str().to_string(),
                    ok: true,
                    elapsed_ms,
                    checks: ctx.checks,
                    error: None,
                    server_log_tail: None,
                }
            }
            Err((error, tail)) => {
                if !json_mode {
                    eprintln!(
                        "RED: suite '{}' failed ({} ms): {}",
                        item.as_str(),
                        elapsed_ms,
                        error
                    );
                    if let Some(t) = &tail {
                        if !t.is_empty() {
                            eprintln!("--- l2-server log tail ---\n{t}");
                        }
                    }
                }
                SmokeSuiteReport {
                    suite: item.as_str().to_string(),
                    ok: false,
                    elapsed_ms,
                    checks: ctx.checks,
                    error: Some(error),
                    server_log_tail: tail,
                }
            }
        };
        reports.push(report);
    }

    let ok = reports.iter().all(|r| r.ok);
    SmokeRunReport {
        ok,
        binary: config.binary_path.display().to_string(),
        suites: reports,
        total_elapsed_ms: overall_start.elapsed().as_millis() as u64,
    }
}

pub type SmokeError = (String, Option<String>);
pub type SmokeResult<T = ()> = Result<T, SmokeError>;

pub fn err_msg(msg: impl Into<String>) -> SmokeError {
    (msg.into(), None)
}

pub fn with_tail(err: impl Into<String>, harness: &crate::server_harness::ServerHarness) -> SmokeError {
    (err.into(), Some(harness.log_tail()))
}

// --- SQLite helpers (rusqlite bundled, already in Cargo.lock) ---

pub(in crate::smokes) fn open_db(db_path: &Path) -> Result<Connection, String> {
    let conn = Connection::open(db_path)
        .map_err(|e| format!("Failed opening SQLite DB {}: {e}", db_path.display()))?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|e| format!("Failed setting SQLite busy_timeout: {e}"))?;
    Ok(conn)
}

#[derive(Clone, Debug, PartialEq)]
pub struct CharProgress {
    pub id: i64,
    pub name: String,
    pub class_id: i64,
    pub level: i64,
    pub exp: i64,
    pub sp: i64,
    pub hp: i64,
    pub max_hp: i64,
    pub mp: i64,
    pub max_mp: i64,
}

fn read_real_as_i64(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<i64> {
    let v: f64 = row.get(idx)?;
    if !v.is_finite() {
        return Err(rusqlite::Error::FromSqlConversionFailure(
            idx,
            rusqlite::types::Type::Real,
            format!("non-finite float in column {idx}: {v}").into(),
        ));
    }
    Ok(v.round() as i64)
}

pub fn get_char_id(db_path: &Path, name: &str) -> Result<i64, String> {
    let conn = open_db(db_path)?;
    conn.query_row(
        "SELECT id FROM characters WHERE name = ?1",
        params![name],
        |row| row.get::<_, i64>(0),
    )
    .optional()
    .map_err(|e| format!("Query char id '{name}': {e}"))?
    .ok_or_else(|| format!("Expected character '{name}' in DB"))
}

pub fn get_char_progress_by_name(db_path: &Path, name: &str) -> Result<Option<CharProgress>, String> {
    let conn = open_db(db_path)?;
    conn.query_row(
        "SELECT id, name, classId, level, exp, sp, hp, maxHp, mp, maxMp FROM characters WHERE name = ?1",
        params![name],
        |row| {
            Ok(CharProgress {
                id: row.get(0)?,
                name: row.get(1)?,
                class_id: row.get(2)?,
                level: row.get(3)?,
                exp: row.get(4)?,
                sp: row.get(5)?,
                hp: read_real_as_i64(row, 6)?,
                max_hp: read_real_as_i64(row, 7)?,
                mp: read_real_as_i64(row, 8)?,
                max_mp: read_real_as_i64(row, 9)?,
            })
        },
    )
    .optional()
    .map_err(|e| format!("Query char progress '{name}': {e}"))
}

pub fn get_char_progress_by_id(db_path: &Path, char_id: i64) -> Result<Option<CharProgress>, String> {
    let conn = open_db(db_path)?;
    conn.query_row(
        "SELECT id, name, classId, level, exp, sp, hp, maxHp, mp, maxMp FROM characters WHERE id = ?1",
        params![char_id],
        |row| {
            Ok(CharProgress {
                id: row.get(0)?,
                name: row.get(1)?,
                class_id: row.get(2)?,
                level: row.get(3)?,
                exp: row.get(4)?,
                sp: row.get(5)?,
                hp: read_real_as_i64(row, 6)?,
                max_hp: read_real_as_i64(row, 7)?,
                mp: read_real_as_i64(row, 8)?,
                max_mp: read_real_as_i64(row, 9)?,
            })
        },
    )
    .optional()
    .map_err(|e| format!("Query char progress id={char_id}: {e}"))
}

pub fn wait_for_char_progress<F>(
    db_path: &Path,
    name: &str,
    timeout: Duration,
    predicate: F,
) -> Result<CharProgress, String>
where
    F: Fn(&CharProgress) -> bool,
{
    let deadline = Instant::now() + timeout;
    let mut last = None;
    let mut last_err = None;
    while Instant::now() < deadline {
        match get_char_progress_by_name(db_path, name) {
            Ok(Some(row)) => {
                if predicate(&row) {
                    return Ok(row);
                }
                last = Some(row);
                last_err = None;
            }
            Ok(None) => {
                last = None;
                last_err = None;
            }
            Err(e) => {
                last_err = Some(e);
            }
        }
        thread::sleep(Duration::from_millis(150));
    }
    Err(format!(
        "Timed out waiting for SQLite progress of '{name}' (last={last:?}, last_err={last_err:?})"
    ))
}

pub fn wait_for_char_progress_id<F>(
    db_path: &Path,
    char_id: i64,
    timeout: Duration,
    predicate: F,
) -> Result<CharProgress, String>
where
    F: Fn(&CharProgress) -> bool,
{
    let deadline = Instant::now() + timeout;
    let mut last = None;
    let mut last_err = None;
    while Instant::now() < deadline {
        match get_char_progress_by_id(db_path, char_id) {
            Ok(Some(row)) => {
                if predicate(&row) {
                    return Ok(row);
                }
                last = Some(row);
                last_err = None;
            }
            Ok(None) => {
                last = None;
                last_err = None;
            }
            Err(e) => {
                last_err = Some(e);
            }
        }
        thread::sleep(Duration::from_millis(150));
    }
    Err(format!(
        "Timed out waiting for SQLite progress of char_id={char_id} (last={last:?}, last_err={last_err:?})"
    ))
}

pub(in crate::smokes) fn ensure_account(db_path: &Path, username: &str) -> Result<(), String> {
    let conn = open_db(db_path)?;
    conn.execute(
        "INSERT OR IGNORE INTO accounts(username, password) VALUES (?1, 'test')",
        params![username],
    )
    .map_err(|e| format!("Insert account '{username}': {e}"))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(in crate::smokes) fn set_char_state(
    db_path: &Path,
    char_id: i64,
    x: i32,
    y: i32,
    z: i32,
    level: i64,
    exp: i64,
    sp: i64,
    hp: i64,
    max_hp: i64,
    mp: i64,
    max_mp: i64,
) -> Result<(), String> {
    let conn = open_db(db_path)?;
    conn.execute(
        "UPDATE characters SET locX = ?1, locY = ?2, locZ = ?3, level = ?4, exp = ?5, sp = ?6, hp = ?7, maxHp = ?8, mp = ?9, maxMp = ?10 WHERE id = ?11",
        params![x, y, z, level, exp, sp, hp, max_hp, mp, max_mp, char_id],
    )
    .map_err(|e| format!("Update char state id={char_id}: {e}"))?;
    Ok(())
}

pub(in crate::smokes) fn set_char_location(db_path: &Path, char_id: i64, x: i32, y: i32, z: i32) -> Result<(), String> {
    let conn = open_db(db_path)?;
    conn.execute(
        "UPDATE characters SET locX = ?1, locY = ?2, locZ = ?3 WHERE id = ?4",
        params![x, y, z, char_id],
    )
    .map_err(|e| format!("Update char loc id={char_id}: {e}"))?;
    Ok(())
}

pub(in crate::smokes) fn insert_item(
    db_path: &Path,
    char_id: i64,
    self_id: i64,
    name: &str,
    amount: i64,
    equipped: bool,
    slot: i64,
) -> Result<i64, String> {
    let conn = open_db(db_path)?;
    conn.execute(
        "INSERT INTO items (selfId, name, amount, enchant, equipped, slot, characterId) VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6)",
        params![self_id, name, amount, i64::from(equipped), slot, char_id],
    )
    .map_err(|e| format!("Insert item {self_id} for char {char_id}: {e}"))?;
    Ok(conn.last_insert_rowid())
}

pub fn query_item_amount(db_path: &Path, char_id: i64, self_id: i64) -> Result<i64, String> {
    let conn = open_db(db_path)?;
    conn.query_row(
        "SELECT COALESCE(SUM(amount), 0) FROM items WHERE characterId = ?1 AND selfId = ?2",
        params![char_id, self_id],
        |row| row.get::<_, i64>(0),
    )
    .map_err(|e| format!("Query item amount {self_id} for char {char_id}: {e}"))
}

pub fn query_item_rows_count(db_path: &Path, char_id: i64, self_id: i64) -> Result<i64, String> {
    let conn = open_db(db_path)?;
    conn.query_row(
        "SELECT COUNT(*) FROM items WHERE characterId = ?1 AND selfId = ?2",
        params![char_id, self_id],
        |row| row.get::<_, i64>(0),
    )
    .map_err(|e| format!("Query item rows {self_id} for char {char_id}: {e}"))
}

pub fn query_item_object_id(db_path: &Path, char_id: i64, self_id: i64) -> Result<i32, String> {
    let conn = open_db(db_path)?;
    conn.query_row(
        "SELECT id FROM items WHERE characterId = ?1 AND selfId = ?2 AND equipped = 0 ORDER BY id LIMIT 1",
        params![char_id, self_id],
        |row| row.get::<_, i64>(0),
    )
    .optional()
    .map_err(|e| format!("Query item object_id {self_id} for char {char_id}: {e}"))?
    .map(|id| id as i32)
    .ok_or_else(|| format!("Expected item {self_id} for char {char_id}"))
}

// --- Common wire helpers ---

pub fn ensure_char(
    game_port: u16,
    account: &str,
    name: &str,
    timeout: Duration,
) -> Result<(), String> {
    let (mut client, info) =
        C4WireClient::connect_direct_zero_auth("127.0.0.1", game_port, account, timeout)?;
    if info.chars.is_empty() {
        let _ = client.create_char(name, 0, 0, 0, 0, 0, 0, timeout)?;
    }
    client.close_now();
    Ok(())
}

pub fn login_and_read(
    game_port: u16,
    account: &str,
    wait_items: bool,
    pump_ms: u64,
    timeout: Duration,
) -> Result<(C4WireClient, UserInfoHeader), String> {
    let (mut client, info) =
        C4WireClient::connect_direct_zero_auth("127.0.0.1", game_port, account, timeout)?;
    if info.chars.is_empty() {
        return Err(format!("login({account}): account has 0 characters"));
    }
    let _ = client.enter_world_wait_items(0, wait_items, timeout)?;
    client.pump(Duration::from_millis(pump_ms));
    let ui = latest_user_info(client.packet_log())
        .ok_or_else(|| format!("login({account}): no complete UserInfo received"))?;
    Ok((client, ui.1))
}

pub fn latest_user_info(packets: &[LoggedPacket]) -> Option<(u64, UserInfoHeader)> {
    for pkt in packets.iter().rev() {
        if pkt.opcode != Some(0x04) {
            continue;
        }
        if let Ok(hdr) = decode_user_info_header(&pkt.body) {
            if hdr.level.is_some() && hdr.exp.is_some() && hdr.sp.is_some() {
                return Some((pkt.seq, hdr));
            }
        }
    }
    None
}

pub fn console_messages(packets: &[LoggedPacket], since_seq: u64, text_id: Option<i32>) -> Vec<(u64, SystemMessagePacket)> {
    let mut out = Vec::new();
    for pkt in packets.iter().filter(|p| p.seq >= since_seq && p.opcode == Some(0x64)) {
        if let Ok(msg) = decode_system_message(&pkt.body) {
            if text_id.is_none_or(|id| msg.message_id == id) {
                out.push((pkt.seq, msg));
            }
        }
    }
    out
}

pub fn msg_int_args(msg: &SystemMessagePacket) -> Vec<i32> {
    msg.params
        .iter()
        .filter_map(|p| match p {
            SysMsgParam::Int { value, .. } => Some(*value),
            _ => None,
        })
        .collect()
}

pub fn dist_2d(ax: i32, ay: i32, bx: i32, by: i32) -> f64 {
    let dx = f64::from(ax) - f64::from(bx);
    let dy = f64::from(ay) - f64::from(by);
    dx.hypot(dy)
}

pub fn wait_for_mob(
    client: &mut C4WireClient,
    template_id: i32,
    attackable_only: bool,
    exclude_ids: &HashSet<i32>,
    max_dist: f64,
    timeout: Duration,
) -> Result<NpcInfoHeader, String> {
    let deadline = Instant::now().checked_add(timeout);
    loop {
        let mut dead = exclude_ids.clone();
        for pkt in client.packet_log() {
            if pkt.opcode == Some(0x06) && pkt.body.len() >= 5 {
                let id = i32::from_le_bytes([pkt.body[1], pkt.body[2], pkt.body[3], pkt.body[4]]);
                dead.insert(id);
            }
        }
        let (ax, ay, _) = client.actor_loc();
        let mut seen: HashMap<i32, (NpcInfoHeader, f64)> = HashMap::new();
        for pkt in client.packet_log() {
            if pkt.opcode != Some(0x16) {
                continue;
            }
            if let Ok(info) = decode_npc_info_header(&pkt.body) {
                if info.template_id != template_id {
                    continue;
                }
                if attackable_only && info.attackable != 1 {
                    continue;
                }
                if dead.contains(&info.object_id) {
                    continue;
                }
                let d = dist_2d(info.x, info.y, ax, ay);
                if d <= max_dist {
                    seen.insert(info.object_id, (info, d));
                }
            }
        }
        if let Some((best, _)) = seen
            .into_values()
            .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.object_id.cmp(&b.0.object_id)))
        {
            return Ok(best);
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(format!(
                "No live template {template_id} within {max_dist:.0} units of {:?}",
                client.actor_loc()
            ));
        }
        client.pump(Duration::from_millis(300));
    }
}

/// Waits for a canonical `SiegeNpcInfo (0x8c)` matching `template_id` emitted at or after `since_seq`.
/// Fails immediately on malformed `0x8c` frames or any legacy `NpcInfo (0x16)` for `template_id`.
pub fn wait_for_siege_npc(
    client: &mut C4WireClient,
    since_seq: u64,
    template_id: i32,
    attackable_only: bool,
    exclude_ids: &HashSet<i32>,
    max_dist: f64,
    timeout: Duration,
) -> Result<SiegeNpcInfoPacket, String> {
    let want_npc_id = 1_000_000i32
        .checked_add(template_id)
        .ok_or_else(|| format!("siege template_id overflow: {template_id}"))?;
    let deadline = Instant::now().checked_add(timeout);
    loop {
        let mut dead = exclude_ids.clone();
        for pkt in client.packet_log() {
            if pkt.opcode == Some(0x06) && pkt.body.len() >= 5 {
                let id = i32::from_le_bytes([pkt.body[1], pkt.body[2], pkt.body[3], pkt.body[4]]);
                dead.insert(id);
            }
        }
        let (ax, ay, _) = client.actor_loc();
        let mut seen: HashMap<i32, (SiegeNpcInfoPacket, f64)> = HashMap::new();
        for pkt in client.packets_from(since_seq) {
            match pkt.opcode {
                Some(0x16) => {
                    if let Ok(info) = decode_npc_info_header(&pkt.body)
                        && info.template_id == template_id
                    {
                        return Err(format!(
                            "siege structure template {template_id} emitted legacy NpcInfo(0x16) instead of SiegeNpcInfo(0x8c)"
                        ));
                    }
                }
                Some(0x8c) => {
                    let info = decode_siege_npc_info(&pkt.body)
                        .map_err(|e| format!("malformed SiegeNpcInfo(0x8c): {e}"))?;
                    if info.npc_id != want_npc_id {
                        continue;
                    }
                    if attackable_only && !info.is_attackable {
                        continue;
                    }
                    if dead.contains(&info.object_id) {
                        continue;
                    }
                    let d = dist_2d(info.x, info.y, ax, ay);
                    if d <= max_dist {
                        seen.insert(info.object_id, (info, d));
                    }
                }
                _ => {}
            }
        }
        if let Some((best, _)) = seen
            .into_values()
            .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.object_id.cmp(&b.0.object_id)))
        {
            return Ok(best);
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(format!(
                "No live SiegeNpcInfo(0x8c) for template {template_id} (npc_id={want_npc_id}) within {max_dist:.0} units of {:?}",
                client.actor_loc()
            ));
        }
        client.pump(Duration::from_millis(300));
    }
}

/// Scans packets at or after `since_seq` for a spawned `SiegeNpcInfo (0x8c)` matching `template_id`.
/// Fails on malformed `0x8c` frames or any legacy `NpcInfo (0x16)` for `template_id`.
pub fn find_spawned_siege_npc(
    client: &C4WireClient,
    since_seq: u64,
    template_id: i32,
    exclude_oid: Option<i32>,
) -> Result<Option<SiegeNpcInfoPacket>, String> {
    let want_npc_id = 1_000_000i32
        .checked_add(template_id)
        .ok_or_else(|| format!("siege template_id overflow: {template_id}"))?;
    let mut found = None;
    for pkt in client.packets_from(since_seq) {
        match pkt.opcode {
            Some(0x16) => {
                if let Ok(info) = decode_npc_info_header(&pkt.body)
                    && info.template_id == template_id
                {
                    return Err(format!(
                        "siege structure template {template_id} emitted legacy NpcInfo(0x16) instead of SiegeNpcInfo(0x8c)"
                    ));
                }
            }
            Some(0x8c) => {
                let info = decode_siege_npc_info(&pkt.body)
                    .map_err(|e| format!("malformed SiegeNpcInfo(0x8c): {e}"))?;
                if info.npc_id == want_npc_id && Some(info.object_id) != exclude_oid && found.is_none() {
                    found = Some(info);
                }
            }
            _ => {}
        }
    }
    Ok(found)
}

/// Waits for a canonical `SiegeNpcInfo (0x8c)` matching `target_oid` at or after `since_seq`.
/// Fails immediately on malformed `0x8c` frames or any legacy `NpcInfo (0x16)` for `target_oid`.
pub fn wait_for_siege_npc_oid(
    client: &mut C4WireClient,
    since_seq: u64,
    target_oid: i32,
    timeout: Duration,
) -> Result<SiegeNpcInfoPacket, String> {
    let deadline = Instant::now().checked_add(timeout);
    loop {
        let mut found = None;
        for pkt in client.packets_from(since_seq) {
            match pkt.opcode {
                Some(0x16) => {
                    if let Ok(info) = decode_npc_info_header(&pkt.body)
                        && info.object_id == target_oid
                    {
                        return Err(format!(
                            "siege structure oid={target_oid} emitted legacy NpcInfo(0x16) instead of SiegeNpcInfo(0x8c)"
                        ));
                    }
                }
                Some(0x8c) => {
                    let info = decode_siege_npc_info(&pkt.body)
                        .map_err(|e| format!("malformed SiegeNpcInfo(0x8c): {e}"))?;
                    if info.object_id == target_oid {
                        found = Some(info);
                    }
                }
                _ => {}
            }
        }
        if let Some(info) = found {
            return Ok(info);
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(format!(
                "timed out waiting for SiegeNpcInfo(0x8c) for oid={target_oid}"
            ));
        }
        let _ = client.poll_packet(Duration::from_millis(120));
    }
}

pub fn select_target(
    client: &mut C4WireClient,
    object_id: i32,
    x: i32,
    y: i32,
    z: i32,
    timeout: Duration,
) -> Result<(), String> {
    let since = client.next_seq();
    client.action(object_id, x, y, z, false)?;
    let _ = client
        .wait_packet(since, timeout, |p| {
            p.opcode == Some(0xa6)
                && p.body.len() >= 5
                && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == object_id
        })
        .map_err(|e| {
            let ops: Vec<String> = client
                .packets_from(since)
                .filter_map(|p| p.opcode.map(|op| format!("0x{op:02x}")))
                .collect();
            format!("{e} (target_id={object_id} pos=({x},{y},{z}) observed_ops={ops:?})")
        })?;
    Ok(())
}

pub fn kill_mob(
    client: &mut C4WireClient,
    target: &NpcInfoHeader,
    die_timeout: Duration,
    settle_ms: u64,
) -> Result<(u64, LoggedPacket), String> {
    select_target(
        client,
        target.object_id,
        target.x,
        target.y,
        target.z,
        Duration::from_secs(4),
    )?;
    let seq_attack = client.next_seq();
    client.attack(target.object_id, target.x, target.y, target.z, false)?;
    let die = client.wait_packet(seq_attack, die_timeout, |p| {
        p.opcode == Some(0x06)
            && p.body.len() >= 5
            && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == target.object_id
    })?;
    client.pump(Duration::from_millis(settle_ms));
    Ok((seq_attack, die))
}
