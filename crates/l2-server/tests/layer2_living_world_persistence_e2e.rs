#![forbid(unsafe_code)]
#![cfg(feature = "bots")]
//! Layer 2 living-world persistence, reboot hydration, and
//! clan-hall auction settlement oracle.
//!
//! The auction and growth phases start empty. Recovery tests then use the
//! public WorldStore API on the stopped temporary world to exercise rare
//! save states without waiting for a random war, siege victory or boss kill.
//! All SQL probes are read-only. Neither restart modifies the save in between.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use l2_server::auth_server::SessionAdmissionBook;
use l2_server::config::{
    BotPopulationConfig, ClanSimulationConfig, ObserverConfig, RuntimeConfig, ServerConfig,
    SevenSignsConfig, SiegesConfig, StorageConfig,
};
use l2_server::data_loader::LoadedWorldData;
use l2_server::game_server::{GameServer, GameServerOptions, SimulationConfig};
use l2_server::persistence::WorldStore;
use l2_world_data::spawn::grand_boss_respawn_hours;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

const GAME_PROTOCOL: i32 = 656;
const ADENA_ITEM_ID: i64 = 57;
const DAY_SEC: i64 = 86_400;
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const READY_TIMEOUT: Duration = Duration::from_secs(60);
const STOP_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_INTERVAL: Duration = Duration::from_millis(500);
const REBOOT_POLL_INTERVAL: Duration = Duration::from_millis(50);
const PERSIST_GRACE: Duration = Duration::from_secs(3);
const REBOOT_SETTLE: Duration = Duration::from_secs(2);
const CH_BID_WAIT_AFTER_LV2: Duration = Duration::from_secs(40);
const CH_REBOOT_SETTLE: Duration = Duration::from_secs(2);

#[cfg(not(debug_assertions))]
const PHASE1_MILESTONE_TIMEOUT: Duration = Duration::from_secs(120);
#[cfg(debug_assertions)]
const PHASE1_MILESTONE_TIMEOUT: Duration = Duration::from_secs(180);

const FAST_PROGRESS_INI: &str = include_str!("fixtures/layer2-growth.ini");

const STDERR_FORBIDDEN_PATTERNS: &[&str] = &[
    "error",
    "panicked at",
    "panic:",
    "sqlite_busy",
    "sqlite_locked",
    "database is locked",
    "failed to hydrate",
    "failed to persist",
    "failed to clear",
    "lock poisoned",
];

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "l2_layer2_e2e_{tag}_{}_{}_{nanos}",
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("resolve repo root")
        .to_path_buf()
}

struct ServerGuard {
    child: Option<Child>,
    observer_port: u16,
    stderr_path: PathBuf,
}

impl ServerGuard {
    fn spawn(
        tag: &str,
        dir: &TempDirGuard,
        db_path: &Path,
        ini_body: &str,
        world_time_scale: &str,
    ) -> Self {
        let root = repo_root();
        let data_dir = root.join("data");
        let default_ini = root.join("config").join("default.ini");
        let override_ini = dir.path.join(format!("{tag}.ini"));
        let ready_file = dir.path.join(format!("{tag}.ready.json"));
        let stderr_path = dir.path.join(format!("{tag}.stderr.log"));
        let _ = fs::remove_file(&ready_file);
        fs::write(&override_ini, ini_body).expect("write override ini");
        let stderr_file = fs::File::create(&stderr_path).expect("create stderr log");

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_l2-server"));
        cmd.env_remove("L2NODE_SHARED_CONFIG_FILE")
            .env("L2NODE_CONFIG_FILE", &override_ini)
            .env("L2NODE_WORLD_TIME_SCALE", world_time_scale)
            .arg("--config")
            .arg(&default_ini)
            .arg("--data-dir")
            .arg(&data_dir)
            .arg("--db-path")
            .arg(db_path)
            .arg("--bind")
            .arg("127.0.0.1")
            .arg("--auth-port")
            .arg("0")
            .arg("--game-port")
            .arg("0")
            .arg("--observer-port")
            .arg("0")
            .arg("--advertised-ip")
            .arg("127.0.0.1")
            .arg("--allow-direct-zero-auth")
            .arg("--ready-file")
            .arg(&ready_file)
            .arg("--exit-on-stdin-eof")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::from(stderr_file));

        let child = cmd.spawn().expect("spawn l2-server");
        let mut guard = Self {
            child: Some(child),
            observer_port: 0,
            stderr_path,
        };
        let deadline = Instant::now() + READY_TIMEOUT;
        let observer_port = loop {
            if let Ok(raw) = fs::read_to_string(&ready_file)
                && let Ok(v) = serde_json::from_str::<Value>(&raw)
            {
                let gp = v.get("gamePort").and_then(Value::as_u64).unwrap_or(0) as u16;
                let op = v.get("observerPort").and_then(Value::as_u64).unwrap_or(0) as u16;
                if gp > 0 && op > 0 {
                    break op;
                }
            }
            if let Some(child) = guard.child.as_mut()
                && let Some(status) = child.try_wait().expect("poll child")
            {
                let err = fs::read_to_string(&guard.stderr_path).unwrap_or_default();
                guard.child = None;
                panic!("l2-server ({tag}) exited early ({status}): {err}");
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for ready file ({tag})"
            );
            std::thread::sleep(Duration::from_millis(50));
        };

        guard.observer_port = observer_port;
        guard
    }

    fn stop_clean(&mut self) -> (Option<i32>, bool, String) {
        let mut exit_code = None;
        let mut timed_out = false;
        if let Some(mut child) = self.child.take() {
            drop(child.stdin.take());
            let deadline = Instant::now() + STOP_TIMEOUT;
            loop {
                match child.try_wait().expect("poll child shutdown") {
                    Some(status) => {
                        exit_code = status.code();
                        break;
                    }
                    None if Instant::now() >= deadline => {
                        timed_out = true;
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                    None => std::thread::sleep(Duration::from_millis(50)),
                }
            }
        }
        let stderr = fs::read_to_string(&self.stderr_path).unwrap_or_default();
        (exit_code, timed_out, stderr)
    }

    fn kill_hard(&mut self) -> String {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        fs::read_to_string(&self.stderr_path).unwrap_or_default()
    }
}

impl Drop for ServerGuard {
    fn drop(&mut self) {
        let _ = self.stop_clean();
    }
}

fn check_stderr_lines_only(label: &str, stderr: &str, failures: &mut Vec<String>) {
    let bad_lines: Vec<&str> = stderr
        .lines()
        .filter(|line| {
            let lower = line.to_ascii_lowercase();
            STDERR_FORBIDDEN_PATTERNS
                .iter()
                .any(|pat| lower.contains(pat))
        })
        .collect();
    if !bad_lines.is_empty() {
        failures.push(format!(
            "{label}: stderr contains {} forbidden diagnostic line(s): {}",
            bad_lines.len(),
            bad_lines
                .into_iter()
                .take(5)
                .collect::<Vec<_>>()
                .join(" | ")
        ));
    }
}

fn check_stderr_hygiene(
    label: &str,
    exit_code: Option<i32>,
    timed_out: bool,
    stderr: &str,
    failures: &mut Vec<String>,
) {
    if timed_out {
        failures.push(format!(
            "{label}: server did not exit cleanly within {STOP_TIMEOUT:?} after stdin EOF"
        ));
    } else if exit_code != Some(0) {
        failures.push(format!(
            "{label}: server exited with non-zero status {exit_code:?}"
        ));
    }
    check_stderr_lines_only(label, stderr, failures);
}

fn open_db_ro_result(db_path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

fn open_db_ro(db_path: &Path) -> Connection {
    open_db_ro_result(db_path).expect("open SQLite read-only")
}

fn check_perf_and_market_telemetry(label: &str, observer_port: u16, failures: &mut Vec<String>) {
    #[cfg(target_os = "linux")]
    const MAX_VM_RSS_BYTES: u64 = 1_536 * 1024 * 1024;
    let Some(perf) = http_get_json_opt(observer_port, "/observer/api/perf") else {
        failures.push(format!("{label}: GET /observer/api/perf failed"));
        return;
    };
    #[cfg(target_os = "linux")]
    let rss = perf.pointer("/process/vmRssBytes").and_then(Value::as_u64);
    let db_bytes = perf.pointer("/process/sqliteDbBytes").and_then(Value::as_u64);
    let wal_bytes = perf.pointer("/process/sqliteWalBytes").and_then(Value::as_u64);
    #[cfg(target_os = "linux")]
    match rss {
        Some(bytes) if bytes > 0 && bytes <= MAX_VM_RSS_BYTES => {}
        other => failures.push(format!(
            "{label}: invalid /observer/api/perf process.vmRssBytes={other:?} (expected 1..={MAX_VM_RSS_BYTES})"
        )),
    }
    if !matches!(db_bytes, Some(b) if b > 0) {
        failures.push(format!(
            "{label}: invalid /observer/api/perf process.sqliteDbBytes={db_bytes:?} (expected > 0)"
        ));
    }
    if wal_bytes.is_none() {
        failures.push(format!(
            "{label}: missing /observer/api/perf process.sqliteWalBytes"
        ));
    }
    let Some(market) = http_get_json_opt(observer_port, "/observer/api/market") else {
        failures.push(format!("{label}: GET /observer/api/market failed"));
        return;
    };
    let Some(stores) = market.get("stores").and_then(Value::as_array) else {
        failures.push(format!("{label}: /observer/api/market missing stores array"));
        return;
    };
    if stores.is_empty() {
        failures.push(format!("{label}: /observer/api/market stores must not be empty"));
        return;
    }
    let mut live_afk_stores = 0usize;
    for store in stores {
        if store.get("source").and_then(Value::as_str) != Some("afk_trade") {
            continue;
        }
        live_afk_stores += 1;
        let Some(items) = store.get("items").and_then(Value::as_array) else {
            failures.push(format!(
                "{label}: live afk_trade store missing items array: {store}"
            ));
            return;
        };
        if items.is_empty() {
            failures.push(format!(
                "{label}: live afk_trade store has empty items array: {store}"
            ));
            return;
        }
        for item in items {
            if !matches!(item.get("enchant").and_then(Value::as_i64), Some(e) if e >= 0) {
                failures.push(format!(
                    "{label}: /observer/api/market afk_trade item missing non-negative integer enchant field: {item}"
                ));
                return;
            }
        }
    }
    if live_afk_stores == 0 {
        failures.push(format!(
            "{label}: /observer/api/market has 0 live afk_trade stores (only fixed/fallback stores present)"
        ));
    }
}

fn check_sqlite_integrity_ro(label: &str, db_path: &Path, failures: &mut Vec<String>) {
    let conn = open_db_ro(db_path);
    let result: Result<String, _> = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0));
    match result.as_deref() {
        Ok("ok") => {}
        other => failures.push(format!(
            "{label}: PRAGMA integrity_check returned {other:?} (expected \"ok\")"
        )),
    }
}

fn http_get_body(port: u16, path: &str) -> Result<Vec<u8>, String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .map_err(|e| format!("connect {path}: {e}"))?;
    stream
        .set_read_timeout(Some(IO_TIMEOUT))
        .map_err(|e| format!("set read timeout {path}: {e}"))?;
    stream
        .set_write_timeout(Some(IO_TIMEOUT))
        .map_err(|e| format!("set write timeout {path}: {e}"))?;
    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("write GET {path}: {e}"))?;
    let mut buf = Vec::new();
    stream
        .read_to_end(&mut buf)
        .map_err(|e| format!("read GET {path}: {e}"))?;
    let split = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| format!("missing HTTP header separator for {path}"))?;
    let status_line = std::str::from_utf8(&buf[..split])
        .map_err(|e| format!("non-UTF8 HTTP headers for {path}: {e}"))?
        .lines()
        .next()
        .unwrap_or("");
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok());
    if status_code != Some(200) {
        return Err(format!("GET {path} returned unexpected HTTP status: {status_line:?}"));
    }
    Ok(buf[split + 4..].to_vec())
}

fn http_get_json_opt(port: u16, path: &str) -> Option<Value> {
    let body = http_get_body(port, path).ok()?;
    serde_json::from_slice(&body).ok()
}

fn http_get_json(port: u16, path: &str) -> Value {
    let body = http_get_body(port, path).unwrap_or_else(|e| panic!("{e}"));
    serde_json::from_slice(&body).unwrap_or_else(|e| {
        panic!(
            "invalid JSON from {path}: {e}; body={}",
            String::from_utf8_lossy(&body)
        )
    })
}

fn json_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_f64().filter(|n| n.is_finite() && *n >= 0.0).map(|n| n as u64))
}

#[derive(Debug, Clone, Default)]
struct LiveSummary {
    generated_at_ms: i64,
    total_bots: u64,
    clans_total: usize,
    clans_lv2_plus: usize,
    war_pairs: BTreeSet<(i64, i64)>,
    war_clans_nonempty: usize,
    castle_owners: BTreeMap<i64, i64>,
    respawning_rbs: u64,
    raid_boss_respawns: BTreeMap<i64, i64>,
    native_runtime: bool,
}

fn fetch_live_summary(observer_port: u16) -> Option<LiveSummary> {
    let status = http_get_json_opt(observer_port, "/observer/api/world/status")?;
    let clans = http_get_json_opt(observer_port, "/observer/api/clans")?;
    let wars = http_get_json_opt(observer_port, "/observer/api/clans/wars")?;
    let sieges = http_get_json_opt(observer_port, "/observer/api/sieges")?;

    let generated_at_ms = status
        .get("generatedAt")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let total_bots = status
        .pointer("/population/total")
        .and_then(json_u64)
        .or_else(|| status.pointer("/runtime/bots").and_then(json_u64))
        .unwrap_or(0);
    let native_runtime = status
        .pointer("/runtime/native")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let respawning_rbs = status
        .pointer("/raidBosses/counts/respawning")
        .and_then(json_u64)
        .unwrap_or(0);

    let mut raid_boss_respawns = BTreeMap::new();
    if let Some(bosses) = status
        .pointer("/raidBosses/bosses")
        .and_then(Value::as_array)
    {
        for boss in bosses {
            if boss.get("status").and_then(Value::as_str) != Some("respawning") {
                continue;
            }
            if let (Some(boss_id), Some(respawn_at)) = (
                boss.get("id").and_then(Value::as_i64),
                boss.get("respawnAt")
                    .and_then(Value::as_i64)
                    .filter(|&ts| ts > 0),
            ) {
                raid_boss_respawns.insert(boss_id, respawn_at);
            }
        }
    }

    let clan_arr = clans.get("clans").and_then(Value::as_array);
    let clans_total = clan_arr.map_or(0, Vec::len);
    let clans_lv2_plus = clan_arr.map_or(0, |arr| {
        arr.iter()
            .filter(|c| c.get("level").and_then(Value::as_i64).unwrap_or(0) >= 2)
            .count()
    });
    let war_clans_nonempty = clan_arr.map_or(0, |arr| {
        arr.iter()
            .filter(|c| {
                c.get("atWarWith")
                    .and_then(Value::as_array)
                    .is_some_and(|w| !w.is_empty())
            })
            .count()
    });

    let mut war_pairs = BTreeSet::new();
    if let Some(decls) = wars.get("declarations").and_then(Value::as_array) {
        for decl in decls {
            let active = decl.get("active").and_then(Value::as_i64).unwrap_or(1);
            if active == 0 {
                continue;
            }
            if let (Some(from_id), Some(to_id)) = (
                decl.get("fromClanId").and_then(Value::as_i64),
                decl.get("toClanId").and_then(Value::as_i64),
            ) && from_id > 0
                && to_id > 0
            {
                war_pairs.insert((from_id, to_id));
            }
        }
    }

    let mut castle_owners = BTreeMap::new();
    if let Some(arr) = sieges.get("castles").and_then(Value::as_array) {
        for castle in arr {
            let Some(cid) = castle.get("id").and_then(Value::as_i64) else {
                continue;
            };
            if let Some(owner_id) = castle
                .pointer("/owner/id")
                .and_then(Value::as_i64)
                .filter(|&id| id > 0)
            {
                castle_owners.insert(cid, owner_id);
            }
        }
    }

    Some(LiveSummary {
        generated_at_ms,
        total_bots,
        clans_total,
        clans_lv2_plus,
        war_pairs,
        war_clans_nonempty,
        castle_owners,
        respawning_rbs,
        raid_boss_respawns,
        native_runtime,
    })
}

const OPEN_WORLD_GRAND_BOSS_IDS: [i64; 3] = [12001, 12052, 12169];
const KEY_GATED_COLD_GRAND_BOSS_IDS: [i64; 2] = [12372, 12374];
const ALLIANCE_GATED_GRAND_BOSS_IDS: [i64; 2] = [12211, 12899];

#[derive(Debug, Default)]
struct DbSnapshot {
    bot_count: i64,
    bot_ids: BTreeSet<i64>,
    clan_count: i64,
    clan_lv2_plus_count: i64,
    castle_rows: i64,
    castle_owners: BTreeMap<i64, i64>,
    castle_sample: String,
    clan_war_pairs: BTreeSet<(i64, i64)>,
    raid_boss_respawns: BTreeMap<i64, i64>,
    open_world_gb_respawns: BTreeMap<i64, i64>,
    key_gated_cold_gb_respawns: BTreeMap<i64, i64>,
    alliance_gated_gb_respawns: Vec<i64>,
    cwh_bot_rows: i64,
    cwh_bot_adena: i64,
    cwh_bot_duplicate_adena_stacks: i64,
    cwh_bot_by_key: BTreeMap<(i64, i64, i32), i64>,
    clan_halls_open_ids: BTreeSet<i64>,
    clan_halls_owned_by_bot: i64,
    clan_hall_auction_end_range: Option<(i64, i64)>,
    ch_bot_bids: BTreeMap<(i64, i64), (i64, i64)>,
    bot_enchanted_items: BTreeMap<i64, i32>,
    bot_pvp_chars: BTreeMap<i64, i32>,
}

fn read_db_snapshot(db_path: &Path) -> DbSnapshot {
    let conn = open_db_ro(db_path);
    read_db_snapshot_conn(&conn)
}

fn has_live_afk_trade_store(observer_port: u16) -> bool {
    http_get_json_opt(observer_port, "/observer/api/market")
        .and_then(|m| m.get("stores").and_then(Value::as_array).cloned())
        .is_some_and(|stores| {
            stores
                .iter()
                .any(|s| s.get("source").and_then(Value::as_str) == Some("afk_trade"))
        })
}

/// Copies a crashed WAL database (plus `-wal`/`-shm` sidecars if present) into a
/// disposable scratch directory so SQLite can recover WAL strictly on the copy
/// without touching the original crashed files left for the rebooting server.
fn snapshot_crashed_db(dir: &TempDirGuard, db_path: &Path) -> DbSnapshot {
    let copy_dir = dir.path.join("sigkill_pre_reboot_copy");
    match fs::remove_dir_all(&copy_dir) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => panic!("remove stale crashed-db scratch copy dir: {err}"),
    }
    fs::create_dir_all(&copy_dir).expect("create crashed-db scratch copy dir");
    let copy_db = copy_dir.join("world.sqlite");
    fs::copy(db_path, &copy_db).expect("copy crashed sqlite main db");
    for suffix in ["-wal", "-shm"] {
        let mut src_os = db_path.as_os_str().to_os_string();
        src_os.push(suffix);
        let src = PathBuf::from(src_os);
        let mut dst_os = copy_db.as_os_str().to_os_string();
        dst_os.push(suffix);
        let dst = PathBuf::from(dst_os);
        match fs::copy(&src, &dst) {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => panic!(
                "copy crashed sqlite sidecar {} -> {}: {err}",
                src.display(),
                dst.display()
            ),
        }
    }
    let conn = Connection::open(&copy_db).expect("open scratch copy of crashed sqlite db");
    let snap = read_db_snapshot_conn(&conn);
    drop(conn);
    let _ = fs::remove_dir_all(&copy_dir);
    snap
}

fn read_db_snapshot_conn(conn: &Connection) -> DbSnapshot {
    let mut bot_ids = BTreeSet::new();
    {
        let mut stmt = conn
            .prepare("SELECT id FROM characters WHERE username LIKE 'bot\\_%' ESCAPE '\\' ORDER BY id")
            .expect("prepare bot_ids");
        let rows = stmt
            .query_map([], |r| r.get::<_, i64>(0))
            .expect("query bot_ids");
        for row in rows {
            bot_ids.insert(row.expect("bot id row"));
        }
    }
    let mut snap = DbSnapshot {
        bot_count: conn
            .query_row(
                "SELECT COUNT(*) FROM characters WHERE username LIKE 'bot\\_%' ESCAPE '\\'",
                [],
                |r| r.get(0),
            )
            .expect("query bot_count"),
        bot_ids,
        clan_count: conn
            .query_row("SELECT COUNT(*) FROM clans", [], |r| r.get(0))
            .expect("query clan_count"),
        clan_lv2_plus_count: conn
            .query_row("SELECT COUNT(*) FROM clans WHERE level >= 2", [], |r| r.get(0))
            .expect("query clan_lv2_plus_count"),
        ..DbSnapshot::default()
    };

    {
        let mut stmt = conn
            .prepare("SELECT castleId, state FROM castle_sieges ORDER BY castleId")
            .expect("prepare castle_sieges");
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .expect("query castle_sieges");
        for row in rows {
            let (castle_id, raw) = row.expect("castle_sieges row");
            snap.castle_rows += 1;
            if snap.castle_sample.is_empty() {
                snap.castle_sample = format!("castle {castle_id}: {raw}");
            }
            if let Ok(json) = serde_json::from_str::<Value>(&raw)
                && let Some(owner_id) = json
                    .get("ownerClanId")
                    .and_then(Value::as_i64)
                    .filter(|&id| id > 0)
            {
                snap.castle_owners.insert(castle_id, owner_id);
            }
        }
    }

    {
        let mut stmt = conn
            .prepare(
                "SELECT attackerClanId, defenderClanId FROM clan_wars \
                 ORDER BY attackerClanId, defenderClanId",
            )
            .expect("prepare clan_wars");
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .expect("query clan_wars");
        for row in rows {
            snap.clan_war_pairs.insert(row.expect("clan_wars row"));
        }
    }

    {
        let mut stmt = conn
            .prepare(
                "SELECT boss_id, respawn_at_ms FROM raid_boss_state \
                 WHERE respawn_at_ms > 0 ORDER BY boss_id",
            )
            .expect("prepare raid_boss_state");
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .expect("query raid_boss_state");
        for row in rows {
            let (boss_id, respawn_at_ms) = row.expect("raid_boss_state row");
            let is_grand_boss = u32::try_from(boss_id)
                .ok()
                .and_then(grand_boss_respawn_hours)
                .is_some();
            if ALLIANCE_GATED_GRAND_BOSS_IDS.contains(&boss_id) {
                snap.alliance_gated_gb_respawns.push(boss_id);
            } else if KEY_GATED_COLD_GRAND_BOSS_IDS.contains(&boss_id) {
                snap.key_gated_cold_gb_respawns
                    .insert(boss_id, respawn_at_ms);
            } else if OPEN_WORLD_GRAND_BOSS_IDS.contains(&boss_id) {
                snap.open_world_gb_respawns.insert(boss_id, respawn_at_ms);
            } else if is_grand_boss {
                snap.alliance_gated_gb_respawns.push(boss_id);
            } else {
                snap.raid_boss_respawns.insert(boss_id, respawn_at_ms);
            }
        }
    }

    {
        let mut stmt = conn
            .prepare(
                "SELECT w.clanId, w.selfId, w.enchant, SUM(w.amount), COUNT(*) \
                 FROM clan_warehouse_items w \
                 JOIN clans c ON c.id = w.clanId \
                 JOIN characters ch ON ch.id = c.leaderId \
                 WHERE ch.username LIKE 'bot\\_%' ESCAPE '\\' AND w.amount > 0 \
                 GROUP BY w.clanId, w.selfId, w.enchant \
                 ORDER BY w.clanId, w.selfId, w.enchant",
            )
            .expect("prepare cwh_bot_by_key");
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i32>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })
            .expect("query cwh_bot_by_key");
        for row in rows {
            let (clan_id, self_id, enchant, sum_amt, cnt) = row.expect("cwh row");
            snap.cwh_bot_rows += cnt;
            if self_id == ADENA_ITEM_ID {
                snap.cwh_bot_adena += sum_amt;
            }
            snap.cwh_bot_by_key
                .insert((clan_id, self_id, enchant), sum_amt);
        }
    }

    snap.cwh_bot_duplicate_adena_stacks = conn
        .query_row(
            "SELECT COUNT(*) FROM ( \
                 SELECT w.clanId \
                 FROM clan_warehouse_items w \
                 JOIN clans c ON c.id = w.clanId \
                 JOIN characters ch ON ch.id = c.leaderId \
                 WHERE ch.username LIKE 'bot\\_%' ESCAPE '\\' AND w.selfId = ?1 AND w.amount > 0 \
                 GROUP BY w.clanId \
                 HAVING COUNT(*) > 1 \
             )",
            [ADENA_ITEM_ID],
            |r| r.get(0),
        )
        .expect("query cwh_bot_duplicate_adena_stacks");

    {
        let mut stmt = conn
            .prepare("SELECT hallId FROM clan_halls WHERE state = 1 AND auctionEndAt > 0 ORDER BY hallId")
            .expect("prepare open clan_halls");
        let rows = stmt
            .query_map([], |r| r.get::<_, i64>(0))
            .expect("query open clan_halls");
        for row in rows {
            snap.clan_halls_open_ids.insert(row.expect("open hall id"));
        }
    }

    snap.clan_halls_owned_by_bot = conn
        .query_row(
            "SELECT COUNT(*) \
             FROM clan_halls h \
             JOIN clans c ON c.id = h.ownerClanId \
             JOIN characters ch ON ch.id = c.leaderId \
             WHERE ch.username LIKE 'bot\\_%' ESCAPE '\\'",
            [],
            |r| r.get(0),
        )
        .expect("query clan_halls_owned_by_bot");
    snap.clan_hall_auction_end_range = conn
        .query_row(
            "SELECT MIN(auctionEndAt), MAX(auctionEndAt) \
             FROM clan_halls WHERE state = 1 AND auctionEndAt > 0",
            [],
            |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?)),
        )
        .ok()
        .and_then(|(lo, hi)| lo.zip(hi));

    {
        let mut stmt = conn
            .prepare(
                "SELECT b.hallId, b.clanId, b.amount, b.placedAt \
                 FROM clan_hall_bids b \
                 JOIN clans c ON c.id = b.clanId \
                 JOIN characters ch ON ch.id = c.leaderId \
                 WHERE ch.username LIKE 'bot\\_%' ESCAPE '\\' \
                   AND c.level >= 2 \
                   AND b.amount > 0 \
                 ORDER BY b.hallId, b.clanId",
            )
            .expect("prepare clan_hall_bids");
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .expect("query clan_hall_bids");
        for row in rows {
            let (hall_id, clan_id, amount, placed_at) = row.expect("clan_hall_bids row");
            snap.ch_bot_bids
                .insert((hall_id, clan_id), (amount, placed_at));
        }
    }

    {
        let mut stmt = conn
            .prepare(
                "SELECT i.id, i.enchant \
                 FROM items i \
                 JOIN characters c ON c.id = i.characterId \
                 WHERE c.username LIKE 'bot\\_%' ESCAPE '\\' AND i.enchant > 0 \
                 ORDER BY i.id",
            )
            .expect("prepare bot_enchanted_items");
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i32>(1)?)))
            .expect("query bot_enchanted_items");
        for row in rows {
            let (item_id, enchant) = row.expect("bot enchanted item row");
            snap.bot_enchanted_items.insert(item_id, enchant);
        }
    }

    {
        let mut stmt = conn
            .prepare(
                "SELECT id, pvp FROM characters \
                 WHERE username LIKE 'bot\\_%' ESCAPE '\\' AND pvp > 0 \
                 ORDER BY id",
            )
            .expect("prepare bot_pvp_chars");
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i32>(1)?)))
            .expect("query bot_pvp_chars");
        for row in rows {
            let (char_id, pvp) = row.expect("bot pvp row");
            snap.bot_pvp_chars.insert(char_id, pvp);
        }
    }

    snap
}

fn current_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn check_grand_boss_respawn_bounds(
    test_label: &str,
    group_label: &str,
    respawns: &BTreeMap<i64, i64>,
    start_epoch_ms: i64,
    end_epoch_ms: i64,
    failures: &mut Vec<String>,
) {
    for (&boss_id, &respawn_at) in respawns {
        let Some((base_h, var_h)) = u32::try_from(boss_id)
            .ok()
            .and_then(grand_boss_respawn_hours)
        else {
            failures.push(format!(
                "{test_label}: {group_label} Grand Boss {boss_id} missing respawn schedule metadata"
            ));
            continue;
        };
        let min_respawn = start_epoch_ms + i64::from(base_h.saturating_sub(var_h)) * 3_600_000;
        let max_respawn = end_epoch_ms + i64::from(base_h.saturating_add(var_h) + 1) * 3_600_000;
        if respawn_at < min_respawn || respawn_at > max_respawn {
            failures.push(format!(
                "{test_label}: {group_label} Grand Boss {boss_id} respawn_at_ms={respawn_at} \
                 out of C4 bounds [{min_respawn}, {max_respawn}]"
            ));
        }
    }
}

fn build_manual_ch_settlement_config(data_dir: PathBuf, db_path: PathBuf) -> ServerConfig {
    let base = ServerConfig::default();
    ServerConfig {
        runtime: RuntimeConfig {
            data_dir,
            ..base.runtime
        },
        storage: StorageConfig {
            db_path,
            checkpoint_interval_ms: 0,
        },
        observer: ObserverConfig {
            enabled: false,
            ..base.observer
        },
        bot_population: BotPopulationConfig {
            enabled: false,
            ..base.bot_population
        },
        clan_simulation: ClanSimulationConfig {
            enabled: false,
            ..base.clan_simulation
        },
        sieges: SiegesConfig {
            enabled: false,
            ..base.sieges
        },
        seven_signs: SevenSignsConfig {
            enabled: false,
            ..base.seven_signs
        },
        ..base
    }
}

/// Grow a real population first. Bids, deposits, members, shops and equipment
/// must come from the server. Only the recovery scenarios need a prior history.
fn recovery_world(dir: &TempDirGuard, path: &Path, failures: &mut Vec<String>) {
    let mut world = ServerGuard::spawn("growth", dir, path, FAST_PROGRESS_INI, "100");
    let deadline = Instant::now() + PHASE1_MILESTONE_TIMEOUT;
    loop {
        if let Some(live) = fetch_live_summary(world.observer_port)
            && live.total_bots >= 180
            && live.clans_lv2_plus >= 2
            && find_earliest_bot_hall_auction(path).expect("read live bids").is_some()
            && has_live_afk_trade_store(world.observer_port)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "growth timed out: {:?}",
            fetch_live_summary(world.observer_port)
        );
        std::thread::sleep(POLL_INTERVAL);
    }
    let (code, timeout, stderr) = world.stop_clean();
    check_stderr_hygiene("growth", code, timeout, &stderr, failures);
    let grown = read_db_snapshot(path);
    assert!(grown.cwh_bot_adena > 0 && !grown.ch_bot_bids.is_empty());
    let (mut store, _) = WorldStore::open(path).expect("open isolated recovery fixture");
    let mut clans = store.fetch_clans();
    assert!(clans.len() >= 2, "missing clans after growth");
    clans.sort_by_key(|c| (std::cmp::Reverse(c.level), c.id));
    let (owner, rival) = (&clans[0], &clans[1]);
    assert!(rival.level >= 2);
    let now = current_epoch_ms();
    store.set_clan_level(owner.id, owner.level.max(4)).unwrap();
    store.set_clan_level(rival.id, rival.level.max(3)).unwrap();
    store.declare_clan_war_pair(owner.id, rival.id, now).unwrap();
    store.save_castle_ownership_atomic(1, owner.id, &[], None, None, false).unwrap();
    // Both the ordinary and epic cooldown must be visible in Observer after
    // reboot. Only combat tests attribute a kill or rewards to a party.
    for (id, hours) in [(10372, 6), (12001, grand_boss_respawn_hours(12001).unwrap().0)] {
        store.save_raid_boss_respawn(id, now + i64::from(hours) * 3_600_000, now).unwrap();
    }
    let leader = owner.leader_id;
    let kills = grown.bot_pvp_chars.get(&leader).copied().unwrap_or_default();
    store.update_character_pvp_pk_karma(leader, kills + 1, 0, 0).unwrap();
    let item = store.bot_equipped_enchant_items(leader).into_iter().next().expect("leader equipment");
    store.set_item_enchant(leader, item.id, item.enchant.max(1)).unwrap();
}

#[test]
fn layer2_living_world_persists_and_hydrates_across_reboot() {
    let total_start = Instant::now();
    let dir = TempDirGuard::new("living_world_reboot");
    let db_path = dir.path.join("living_world.sqlite");
    let mut failures: Vec<String> = Vec::new();

    recovery_world(&dir, &db_path, &mut failures);
    let p1_start_epoch_ms = current_epoch_ms();
    let mut srv1 = ServerGuard::spawn("phase1", &dir, &db_path, FAST_PROGRESS_INI, "1");
    let p1_deadline = Instant::now() + PHASE1_MILESTONE_TIMEOUT;
    let mut milestones_hit = false;
    let mut last_has_afk_store = false;
    let mut last_live = LiveSummary::default();
    let mut next_log = Instant::now();

    while Instant::now() < p1_deadline {
        if let Some(live) = fetch_live_summary(srv1.observer_port) {
            let ch_bid_ready = live.clans_lv2_plus >= 1
                && db_path.exists()
                && matches!(find_earliest_bot_hall_auction(&db_path), Ok(Some(_)));
            let base_ready = live.clans_lv2_plus >= 2
                && (!live.war_pairs.is_empty() || live.war_clans_nonempty >= 1)
                && !live.castle_owners.is_empty()
                && live.respawning_rbs >= 2
                && live.raid_boss_respawns.contains_key(&12001)
                && ch_bid_ready;
            let has_afk_store = base_ready && has_live_afk_trade_store(srv1.observer_port);
            let ready = base_ready && has_afk_store;
            last_has_afk_store = has_afk_store;
            if Instant::now() >= next_log || ready {
                println!(
                    "[phase1 {:>5.1}s] bots={} clans={} (lv2+={}) warDecls={} warClans={} castlesOwned={} respRB={} afkStore={}",
                    total_start.elapsed().as_secs_f64(),
                    live.total_bots,
                    live.clans_total,
                    live.clans_lv2_plus,
                    live.war_pairs.len(),
                    live.war_clans_nonempty,
                    live.castle_owners.len(),
                    live.respawning_rbs,
                    has_afk_store
                );
                next_log = Instant::now() + Duration::from_secs(15);
            }
            last_live = live;
            if ready {
                milestones_hit = true;
                break;
            }
        }
        std::thread::sleep(POLL_INTERVAL);
    }

    if !milestones_hit {
        failures.push(format!(
            "Phase 1 live milestones not reached within {PHASE1_MILESTONE_TIMEOUT:?}: \
             clans_lv2+={}, war_decls={}, war_clans={}, castles_owned={}, respawning_rbs={}, afk_store={}",
            last_live.clans_lv2_plus,
            last_live.war_pairs.len(),
            last_live.war_clans_nonempty,
            last_live.castle_owners.len(),
            last_live.respawning_rbs,
            last_has_afk_store
        ));
    } else {
        check_perf_and_market_telemetry("Phase 1", srv1.observer_port, &mut failures);
        std::thread::sleep(PERSIST_GRACE);
        if let Some(live) = fetch_live_summary(srv1.observer_port) {
            last_live = live;
        }
    }
    let p1_stop_epoch_ms = last_live.generated_at_ms.max(current_epoch_ms());

    let (p1_code, p1_timeout, p1_stderr) = srv1.stop_clean();
    check_stderr_hygiene("Phase 1", p1_code, p1_timeout, &p1_stderr, &mut failures);

    let p1_db = read_db_snapshot(&db_path);
    println!(
        "[phase1 db] bots={} clans={} (lv2+={}) castleRows={} castleOwners={} wars={} rbRespawns={} \
         openWorldGB={:?} keyGatedColdGB={:?} allianceGatedGB={:?} \
         cwhRows={} cwhAdena={} cwhDupAdena={} chOpen={} chOwnedByBot={} chBids={} botEnchanted={} botPvp={}",
        p1_db.bot_count,
        p1_db.clan_count,
        p1_db.clan_lv2_plus_count,
        p1_db.castle_rows,
        p1_db.castle_owners.len(),
        p1_db.clan_war_pairs.len(),
        p1_db.raid_boss_respawns.len(),
        p1_db.open_world_gb_respawns,
        p1_db.key_gated_cold_gb_respawns,
        p1_db.alliance_gated_gb_respawns,
        p1_db.cwh_bot_rows,
        p1_db.cwh_bot_adena,
        p1_db.cwh_bot_duplicate_adena_stacks,
        p1_db.clan_halls_open_ids.len(),
        p1_db.clan_halls_owned_by_bot,
        p1_db.ch_bot_bids.len(),
        p1_db.bot_enchanted_items.len(),
        p1_db.bot_pvp_chars.len()
    );

    // Collect ALL 7 Phase 1 SQLite persistence assertions without early exit.
    if p1_db.castle_owners.is_empty() {
        failures.push(format!(
            "P1-1 castle_sieges: expected >= 1 row with positive integer ownerClanId in JSON state, \
             got 0/{} rows (live owned={}; sample={})",
            p1_db.castle_rows,
            last_live.castle_owners.len(),
            p1_db.castle_sample
        ));
    } else {
        for (&cid, &live_owner) in &last_live.castle_owners {
            if p1_db.castle_owners.get(&cid) != Some(&live_owner) {
                failures.push(format!(
                    "P1-1 castle_sieges: castle {cid} owner mismatch vs live snapshot \
                     (live={live_owner}, db={:?})",
                    p1_db.castle_owners.get(&cid)
                ));
            }
        }
    }

    if p1_db.clan_war_pairs.is_empty() {
        failures.push(format!(
            "P1-2 clan_wars: expected >= 1 persisted row, got 0 (live warDecls={}, warClans={})",
            last_live.war_pairs.len(),
            last_live.war_clans_nonempty
        ));
    }

    let p1_future_rb_count = p1_db
        .raid_boss_respawns
        .values()
        .filter(|&&ts| ts > p1_stop_epoch_ms.saturating_add(60_000))
        .count();
    if p1_future_rb_count == 0 {
        failures.push(format!(
            "P1-3 raid_boss_state: expected >= 1 row with respawn_at_ms > p1_stop_epoch_ms + 60_000 \
             ({}), got 0 (total_rows={}, live respawning={})",
            p1_stop_epoch_ms.saturating_add(60_000),
            p1_db.raid_boss_respawns.len(),
            last_live.respawning_rbs
        ));
    }
    if !p1_db.alliance_gated_gb_respawns.is_empty() {
        failures.push(format!(
            "P1-3 raid_boss_state: alliance-gated Grand Boss ID(s) collided into raid_boss_state: {:?}",
            p1_db.alliance_gated_gb_respawns
        ));
    }
    check_grand_boss_respawn_bounds(
        "P1-3 raid_boss_state",
        "open-world",
        &p1_db.open_world_gb_respawns,
        p1_start_epoch_ms,
        p1_stop_epoch_ms,
        &mut failures,
    );
    check_grand_boss_respawn_bounds(
        "P1-3 raid_boss_state",
        "key-gated cold",
        &p1_db.key_gated_cold_gb_respawns,
        p1_start_epoch_ms,
        p1_stop_epoch_ms,
        &mut failures,
    );

    if p1_db.cwh_bot_rows < 1 {
        failures.push(
            "P1-4 clan_warehouse_items: expected >= 1 row deposited by a bot clan (amount > 0), got 0"
                .to_string(),
        );
    } else if p1_db.cwh_bot_duplicate_adena_stacks > 0 {
        failures.push(format!(
            "P1-4 clan_warehouse_items: expected 0 duplicate adena stacks in Phase 1, got {}",
            p1_db.cwh_bot_duplicate_adena_stacks
        ));
    }

    if p1_db.ch_bot_bids.is_empty() {
        failures.push(format!(
            "P1-5 clan_hall_bids: expected >= 1 bid by an eligible bot clan (level >= 2, amount > 0), \
             got 0 (openAuctions={}, auctionEndRange={:?})",
            p1_db.clan_halls_open_ids.len(),
            p1_db.clan_hall_auction_end_range
        ));
    }

    if p1_db.bot_enchanted_items.is_empty() {
        failures.push(
            "P1-6 items: expected >= 1 bot-owned item with enchant > 0, got 0".to_string(),
        );
    }

    if p1_db.bot_pvp_chars.is_empty() {
        failures.push(
            "P1-7 characters: expected >= 1 bot character with pvp > 0, got 0".to_string(),
        );
    }

    // --- Phase 2: Reboot at 1x real time against the exact same SQLite DB ---
    let mut srv2 = ServerGuard::spawn("phase2_reboot", &dir, &db_path, FAST_PROGRESS_INI, "1");
    let boot_deadline = Instant::now() + READY_TIMEOUT;
    let mut p2_boot_live: Option<LiveSummary> = None;
    while Instant::now() < boot_deadline {
        if let Some(live) = fetch_live_summary(srv2.observer_port)
            && live.native_runtime
            && live.total_bots >= p1_db.bot_count as u64
            && live.respawning_rbs >= 2
        {
            p2_boot_live = Some(live);
            break;
        }
        std::thread::sleep(REBOOT_POLL_INTERVAL);
    }
    let Some(p2_boot_live) = p2_boot_live else {
        failures.push("Phase 2 reboot: observer did not publish hydrated bot population".to_string());
        let (p2_code, p2_timeout, p2_stderr) = srv2.stop_clean();
        check_stderr_hygiene("Phase 2", p2_code, p2_timeout, &p2_stderr, &mut failures);
        panic_with_failures(total_start.elapsed(), &failures);
    };

    std::thread::sleep(REBOOT_SETTLE);
    let p2_settled_live =
        fetch_live_summary(srv2.observer_port).unwrap_or_else(|| p2_boot_live.clone());
    println!(
        "[phase2 boot] bots={} clans={} (lv2+={}) warDecls={} warClans={} castlesOwned={} respRB={} genAt={}",
        p2_boot_live.total_bots,
        p2_boot_live.clans_total,
        p2_boot_live.clans_lv2_plus,
        p2_boot_live.war_pairs.len(),
        p2_boot_live.war_clans_nonempty,
        p2_boot_live.castle_owners.len(),
        p2_boot_live.respawning_rbs,
        p2_boot_live.generated_at_ms
    );
    println!(
        "[phase2 settled] bots={} clans={} (lv2+={}) warDecls={} warClans={} castlesOwned={} respRB={} genAt={}",
        p2_settled_live.total_bots,
        p2_settled_live.clans_total,
        p2_settled_live.clans_lv2_plus,
        p2_settled_live.war_pairs.len(),
        p2_settled_live.war_clans_nonempty,
        p2_settled_live.castle_owners.len(),
        p2_settled_live.respawning_rbs,
        p2_settled_live.generated_at_ms
    );

    let (p2_code, p2_timeout, p2_stderr) = srv2.stop_clean();
    check_stderr_hygiene("Phase 2", p2_code, p2_timeout, &p2_stderr, &mut failures);

    let p2_db = read_db_snapshot(&db_path);
    println!(
        "[phase2 db] bots={} clans={} (lv2+={}) castleRows={} castleOwners={} wars={} rbRespawns={} \
         openWorldGB={:?} keyGatedColdGB={:?} allianceGatedGB={:?} \
         cwhRows={} cwhAdena={} cwhDupAdena={} chOpen={} chOwnedByBot={} chBids={} botEnchanted={} botPvp={}",
        p2_db.bot_count,
        p2_db.clan_count,
        p2_db.clan_lv2_plus_count,
        p2_db.castle_rows,
        p2_db.castle_owners.len(),
        p2_db.clan_war_pairs.len(),
        p2_db.raid_boss_respawns.len(),
        p2_db.open_world_gb_respawns,
        p2_db.key_gated_cold_gb_respawns,
        p2_db.alliance_gated_gb_respawns,
        p2_db.cwh_bot_rows,
        p2_db.cwh_bot_adena,
        p2_db.cwh_bot_duplicate_adena_stacks,
        p2_db.clan_halls_open_ids.len(),
        p2_db.clan_halls_owned_by_bot,
        p2_db.ch_bot_bids.len(),
        p2_db.bot_enchanted_items.len(),
        p2_db.bot_pvp_chars.len()
    );

    // Phase 2 reboot hydration assertions (per-key / exact equality at 1x real time).
    if p1_db.castle_owners.is_empty() {
        println!("[phase2 skip] castle_sieges reboot check blocked by Phase 1=0");
    } else {
        for (&cid, &expected_owner) in &p1_db.castle_owners {
            if p2_boot_live.castle_owners.get(&cid) != Some(&expected_owner) {
                failures.push(format!(
                    "P2-1 castle_sieges (live boot): castle {cid} owner mismatch \
                     (phase1_db={expected_owner}, phase2_boot_live={:?})",
                    p2_boot_live.castle_owners.get(&cid)
                ));
            }
            if p2_db.castle_owners.get(&cid) != Some(&expected_owner) {
                failures.push(format!(
                    "P2-1 castle_sieges (db): castle {cid} owner mismatch after reboot \
                     (phase1_db={expected_owner}, phase2_db={:?})",
                    p2_db.castle_owners.get(&cid)
                ));
            }
        }
    }

    if p1_db.clan_war_pairs.is_empty() {
        println!("[phase2 skip] clan_wars reboot check blocked by Phase 1=0");
    } else {
        if !p1_db.clan_war_pairs.is_subset(&p2_boot_live.war_pairs) {
            let missing: Vec<(i64, i64)> = p1_db
                .clan_war_pairs
                .difference(&p2_boot_live.war_pairs)
                .copied()
                .take(5)
                .collect();
            failures.push(format!(
                "P2-2 clan_wars (live boot): Phase 1 wars missing from /observer/api/clans/wars \
                 (p1={}, p2_live={}, sample_missing={missing:?})",
                p1_db.clan_war_pairs.len(),
                p2_boot_live.war_pairs.len()
            ));
        }
        if !p1_db.clan_war_pairs.is_subset(&p2_db.clan_war_pairs) {
            let missing: Vec<(i64, i64)> = p1_db
                .clan_war_pairs
                .difference(&p2_db.clan_war_pairs)
                .copied()
                .take(5)
                .collect();
            failures.push(format!(
                "P2-2 clan_wars (db): Phase 1 war pairs missing after reboot \
                 (p1={}, p2_db={}, sample_missing={missing:?})",
                p1_db.clan_war_pairs.len(),
                p2_db.clan_war_pairs.len()
            ));
        }
    }

    if p1_db.raid_boss_respawns.is_empty() {
        println!("[phase2 skip] raid_boss_state reboot check blocked by Phase 1=0");
    } else {
        let still_dead_at_boot: BTreeMap<i64, i64> = p1_db
            .raid_boss_respawns
            .iter()
            .filter(|&(_, &respawn_at)| respawn_at > p2_boot_live.generated_at_ms)
            .map(|(&boss_id, &respawn_at)| (boss_id, respawn_at))
            .collect();
        if still_dead_at_boot.is_empty() {
            failures.push(format!(
                "P2-3 raid_boss_state: expected >= 1 boss still respawning at boot epoch {} \
                 (phase1_rows={})",
                p2_boot_live.generated_at_ms,
                p1_db.raid_boss_respawns.len()
            ));
        }
        let mut db_mismatches = Vec::new();
        let mut boot_live_mismatches = Vec::new();
        let mut settled_live_mismatches = Vec::new();
        for (&boss_id, &expected_ts) in &still_dead_at_boot {
            if p2_db.raid_boss_respawns.get(&boss_id) != Some(&expected_ts) {
                db_mismatches.push((boss_id, expected_ts, p2_db.raid_boss_respawns.get(&boss_id).copied()));
            }
            if p2_boot_live.raid_boss_respawns.get(&boss_id) != Some(&expected_ts) {
                boot_live_mismatches.push((
                    boss_id,
                    expected_ts,
                    p2_boot_live.raid_boss_respawns.get(&boss_id).copied(),
                ));
            }
            if expected_ts > p2_settled_live.generated_at_ms
                && p2_settled_live.raid_boss_respawns.get(&boss_id) != Some(&expected_ts)
            {
                settled_live_mismatches.push((
                    boss_id,
                    expected_ts,
                    p2_settled_live.raid_boss_respawns.get(&boss_id).copied(),
                ));
            }
        }
        if !db_mismatches.is_empty() {
            failures.push(format!(
                "P2-3 raid_boss_state (db): {} respawn timestamp mismatch(es) across reboot: {:?}",
                db_mismatches.len(),
                &db_mismatches[..db_mismatches.len().min(5)]
            ));
        }
        if !boot_live_mismatches.is_empty() {
            failures.push(format!(
                "P2-3 raid_boss_state (live boot): {} boss(es) missing or respawnAt mismatched: {:?}",
                boot_live_mismatches.len(),
                &boot_live_mismatches[..boot_live_mismatches.len().min(5)]
            ));
        }
        if !settled_live_mismatches.is_empty() {
            failures.push(format!(
                "P2-3 raid_boss_state (live settled): {} boss(es) missing or respawnAt mismatched: {:?}",
                settled_live_mismatches.len(),
                &settled_live_mismatches[..settled_live_mismatches.len().min(5)]
            ));
        }
    }
    for (&boss_id, &expected_ts) in &p1_db.open_world_gb_respawns {
        if p2_boot_live.raid_boss_respawns.get(&boss_id) != Some(&expected_ts) {
            failures.push(format!("P2-3 Observer: Grand Boss {boss_id} expected {expected_ts}, got {:?}",
                p2_boot_live.raid_boss_respawns.get(&boss_id)));
        }
        if expected_ts > p2_boot_live.generated_at_ms
            && p2_db.open_world_gb_respawns.get(&boss_id) != Some(&expected_ts)
        {
            failures.push(format!(
                "P2-3 open_world_gb raid_boss_state (db): boss {boss_id} expected respawn_at_ms={expected_ts}, got {:?}",
                p2_db.open_world_gb_respawns.get(&boss_id).copied()
            ));
        }
    }
    for (&boss_id, &expected_ts) in &p1_db.key_gated_cold_gb_respawns {
        if expected_ts > p2_boot_live.generated_at_ms
            && p2_db.key_gated_cold_gb_respawns.get(&boss_id) != Some(&expected_ts)
        {
            failures.push(format!(
                "P2-3 key_gated_cold_gb raid_boss_state (db): boss {boss_id} expected respawn_at_ms={expected_ts}, got {:?}",
                p2_db.key_gated_cold_gb_respawns.get(&boss_id).copied()
            ));
        }
    }
    if !p2_db.alliance_gated_gb_respawns.is_empty() {
        failures.push(format!(
            "P2-3 raid_boss_state: alliance-gated Grand Boss ID(s) collided after reboot: {:?}",
            p2_db.alliance_gated_gb_respawns
        ));
    }

    if p1_db.cwh_bot_by_key.is_empty() {
        println!("[phase2 skip] clan_warehouse_items reboot check blocked by Phase 1=0");
    } else {
        if p2_db.cwh_bot_duplicate_adena_stacks != 0 {
            failures.push(format!(
                "P2-4 clan_warehouse_items: expected 0 duplicate adena stacks after reboot, got {}",
                p2_db.cwh_bot_duplicate_adena_stacks
            ));
        }
        for (key, &p1_amt) in &p1_db.cwh_bot_by_key {
            match p2_db.cwh_bot_by_key.get(key).copied() {
                None => failures.push(format!(
                    "P2-4 clan_warehouse_items: key {key:?} (amount={p1_amt}) wiped after reboot"
                )),
                Some(p2_amt) if p2_amt < p1_amt => failures.push(format!(
                    "P2-4 clan_warehouse_items: key {key:?} shrank after reboot ({p1_amt} -> {p2_amt})"
                )),
                Some(p2_amt) if p1_amt > 0 && p2_amt == p1_amt.saturating_mul(2) => {
                    failures.push(format!(
                        "P2-4 clan_warehouse_items: key {key:?} doubled exactly after reboot ({p1_amt} -> {p2_amt})"
                    ))
                }
                Some(_) => {}
            }
        }
    }

    if p1_db.ch_bot_bids.is_empty() {
        println!("[phase2 skip] clan_hall_bids reboot check blocked by Phase 1=0");
    } else {
        for (&(hall_id, clan_id), &(p1_amt, p1_placed)) in &p1_db.ch_bot_bids {
            if p2_db.clan_halls_open_ids.contains(&hall_id) {
                match p2_db.ch_bot_bids.get(&(hall_id, clan_id)).copied() {
                    Some((p2_amt, p2_placed)) if p2_amt == p1_amt && p2_placed == p1_placed => {}
                    other => failures.push(format!(
                        "P2-5 clan_hall_bids: open hall {hall_id} clan {clan_id} bid mismatch after reboot \
                         (phase1=({p1_amt}, {p1_placed}), phase2={other:?})"
                    )),
                }
            } else if p2_db.clan_halls_owned_by_bot <= p1_db.clan_halls_owned_by_bot {
                failures.push(format!(
                    "P2-5 clan_hall_bids: hall {hall_id} closed across reboot without bot clan ownership increase"
                ));
            }
        }
    }

    if p1_db.bot_enchanted_items.is_empty() {
        println!("[phase2 skip] items.enchant reboot check blocked by Phase 1=0");
    } else {
        for (&item_id, &p1_enc) in &p1_db.bot_enchanted_items {
            match p2_db.bot_enchanted_items.get(&item_id).copied() {
                Some(p2_enc) if p2_enc >= p1_enc => {}
                other => failures.push(format!(
                    "P2-6 items: item {item_id} enchant regressed or wiped across reboot \
                     (phase1={p1_enc}, phase2={other:?})"
                )),
            }
        }
    }

    if p1_db.bot_pvp_chars.is_empty() {
        println!("[phase2 skip] characters.pvp reboot check blocked by Phase 1=0");
    } else {
        for (&char_id, &p1_pvp) in &p1_db.bot_pvp_chars {
            match p2_db.bot_pvp_chars.get(&char_id).copied() {
                Some(p2_pvp) if p2_pvp >= p1_pvp => {}
                other => failures.push(format!(
                    "P2-7 characters: bot char {char_id} pvp regressed or wiped across reboot \
                     (phase1={p1_pvp}, phase2={other:?})"
                )),
            }
        }
    }

    if !failures.is_empty() {
        panic_with_failures(total_start.elapsed(), &failures);
    }
    println!(
        "PASS layer2_living_world_persists_and_hydrates_across_reboot in {:.2}s",
        total_start.elapsed().as_secs_f64()
    );
}

#[derive(Debug)]
struct EligibleBotHallBid {
    hall_id: i64,
    auction_end_at: i64,
    winner_clan_id: i64,
    winner_is_eligible_bot: bool,
    bid_count: usize,
}

fn find_earliest_bot_hall_auction(db_path: &Path) -> Result<Option<EligibleBotHallBid>, rusqlite::Error> {
    let conn = open_db_ro_result(db_path)?;
    let mut stmt = conn.prepare(
        "SELECT b.hallId, h.auctionEndAt, b.clanId, b.amount, b.placedAt, \
                COALESCE(c.level, 0), COALESCE(ch.username, '') \
         FROM clan_hall_bids b \
         JOIN clan_halls h ON h.hallId = b.hallId \
         LEFT JOIN clans c ON c.id = b.clanId \
         LEFT JOIN characters ch ON ch.id = c.leaderId \
         WHERE h.state = 1 AND h.auctionEndAt > 0 \
         ORDER BY h.auctionEndAt ASC, b.hallId ASC, b.amount DESC, b.placedAt ASC, b.clanId ASC",
    )?;
    let mut rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, String>(6)?,
        ))
    })?;

    let mut current_hall: Option<(i64, i64, i64, bool, bool, usize)> = None;
    for row in rows.by_ref() {
        let (hall_id, auction_end_at, clan_id, amount, _placed_at, clan_level, leader_user) = row?;
        let is_eligible_bot = leader_user.starts_with("bot_") && clan_level >= 2 && amount > 0;
        match current_hall {
            None => {
                current_hall = Some((hall_id, auction_end_at, clan_id, is_eligible_bot, is_eligible_bot, 1));
            }
            Some((cur_id, cur_end, win_clan, win_ok, any_bot, cnt)) if cur_id == hall_id => {
                current_hall = Some((cur_id, cur_end, win_clan, win_ok, any_bot || is_eligible_bot, cnt + 1));
            }
            Some((cur_id, cur_end, win_clan, win_ok, any_bot, cnt)) => {
                if any_bot {
                    return Ok(Some(EligibleBotHallBid {
                        hall_id: cur_id,
                        auction_end_at: cur_end,
                        winner_clan_id: win_clan,
                        winner_is_eligible_bot: win_ok,
                        bid_count: cnt,
                    }));
                }
                current_hall = Some((hall_id, auction_end_at, clan_id, is_eligible_bot, is_eligible_bot, 1));
            }
        }
    }
    Ok(current_hall.and_then(|(hall_id, auction_end_at, win_clan, win_ok, any_bot, cnt)| {
        any_bot.then_some(EligibleBotHallBid {
            hall_id,
            auction_end_at,
            winner_clan_id: win_clan,
            winner_is_eligible_bot: win_ok,
            bid_count: cnt,
        })
    }))
}

#[test]
fn layer2_bot_clan_hall_bid_settles_and_survives_reboot() {
    let total_start = Instant::now();
    let dir = TempDirGuard::new("clan_hall_settle");
    let db_path = dir.path.join("clan_hall_settle.sqlite");
    let mut failures: Vec<String> = Vec::new();

    // Phase A: Live unseeded server earns adena, deposits CWH, and places a real bot CH bid
    // against the untouched 7-day C4 auction schedule.
    let mut srv1 = ServerGuard::spawn("ch_phase_a", &dir, &db_path, FAST_PROGRESS_INI, "100");
    let lv2_deadline = Instant::now() + PHASE1_MILESTONE_TIMEOUT;
    let mut bid_deadline: Option<Instant> = None;
    let mut has_live_snapshot = false;
    let mut saw_bid = false;
    let mut last_live = LiveSummary::default();

    loop {
        if let Some(live) = fetch_live_summary(srv1.observer_port) {
            has_live_snapshot = true;
            if bid_deadline.is_none() && live.clans_lv2_plus >= 1 {
                println!(
                    "[ch-phaseA {:>5.1}s] clans lv2+ reached ({}); waiting up to {CH_BID_WAIT_AFTER_LV2:?} for a real bot CH bid",
                    total_start.elapsed().as_secs_f64(),
                    live.clans_lv2_plus
                );
                bid_deadline = Some(Instant::now() + CH_BID_WAIT_AFTER_LV2);
            }
            last_live = live;
        }
        if has_live_snapshot
            && db_path.exists()
            && matches!(find_earliest_bot_hall_auction(&db_path), Ok(Some(_)))
        {
            saw_bid = true;
            break;
        }
        if let Some(deadline) = bid_deadline {
            if Instant::now() >= deadline {
                break;
            }
        } else if Instant::now() >= lv2_deadline {
            break;
        }
        std::thread::sleep(POLL_INTERVAL);
    }

    let (p1_code, p1_timeout, p1_stderr) = srv1.stop_clean();
    check_stderr_hygiene("CH Phase A", p1_code, p1_timeout, &p1_stderr, &mut failures);

    let db_after_a = read_db_snapshot(&db_path);
    let auction = match find_earliest_bot_hall_auction(&db_path)
        .expect("query final Phase A clan_hall_bids")
    {
        Some(a) => a,
        None => {
            failures.push(format!(
                "CH-1 clan_hall_bids: no bot clan placed a real bid on an open 7-day auction \
                 (saw_bid={saw_bid}, live_clans_lv2+={}, db_clans_lv2+={}, cwh_rows={}, \
                 open_auctions={}, auction_end_range={:?})",
                last_live.clans_lv2_plus,
                db_after_a.clan_lv2_plus_count,
                db_after_a.cwh_bot_rows,
                db_after_a.clan_halls_open_ids.len(),
                db_after_a.clan_hall_auction_end_range
            ));
            panic_with_failures(total_start.elapsed(), &failures);
        }
    };
    println!(
        "[ch-phaseA] real bot bid found: hall={} winner_clan={} eligible_bot={} bids={} auctionEndAt={}",
        auction.hall_id,
        auction.winner_clan_id,
        auction.winner_is_eligible_bot,
        auction.bid_count,
        auction.auction_end_at
    );

    if !auction.winner_is_eligible_bot {
        failures.push(format!(
            "CH-1 clan_hall_bids: winning bid on hall {} belongs to ineligible/non-bot clan {}",
            auction.hall_id, auction.winner_clan_id
        ));
        panic_with_failures(total_start.elapsed(), &failures);
    }

    let now_sec = current_epoch_ms() / 1000;
    let min_expected_end = now_sec.saturating_add(6 * DAY_SEC);
    let max_expected_end = now_sec.saturating_add(8 * DAY_SEC);
    if !(min_expected_end..=max_expected_end).contains(&auction.auction_end_at) {
        failures.push(format!(
            "CH-1 clan_halls: hall {} auctionEndAt={} outside authentic 7-day window [{min_expected_end}, {max_expected_end}]",
            auction.hall_id, auction.auction_end_at
        ));
        panic_with_failures(total_start.elapsed(), &failures);
    }

    // Phase B: Settle the expired auction through the real GameServer tick_clan_halls path
    // using an authentic future virtual timestamp (auctionEndAt + 60s), leaving the
    // 7-day C4 default untouched in the DB.
    let before_start_epoch_ms = current_epoch_ms();
    let target_epoch_ms = auction.auction_end_at.saturating_add(60).saturating_mul(1000);
    let Ok(virtual_now_ms) = u64::try_from(target_epoch_ms.saturating_sub(before_start_epoch_ms))
    else {
        failures.push(format!(
            "CH-2 settlement: target_epoch_ms={target_epoch_ms} is not after current epoch {before_start_epoch_ms}"
        ));
        panic_with_failures(total_start.elapsed(), &failures);
    };

    let root = repo_root();
    let data_dir = root.join("data");
    let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load C4 world data"));
    let (store, _recovery) = WorldStore::open(&db_path).expect("reopen DB for settlement");
    let store = Arc::new(Mutex::new(store));
    let cfg = build_manual_ch_settlement_config(data_dir, db_path.clone());
    let sim_cfg = SimulationConfig::from_server(&cfg);
    let opts = GameServerOptions {
        hostname: "127.0.0.1".to_string(),
        port: 0,
        protocol: GAME_PROTOCOL,
        tick_hz: 10,
        checkpoint_interval_ms: 0,
        ..GameServerOptions::default()
    };
    let mut gs = GameServer::start_manual_with_sim(
        opts,
        world_data,
        Arc::clone(&store),
        SessionAdmissionBook::new(),
        sim_cfg,
    )
    .expect("start manual GameServer for CH settlement");
    let _ = gs.step_tick_manual(0.1, virtual_now_ms);
    gs.close();
    store
        .lock()
        .expect("lock store for shutdown")
        .shutdown()
        .expect("shutdown WorldStore after CH settlement");
    drop(store);

    let (owner_after_settle, state_after_settle, end_after_settle, bids_after_settle) =
        query_hall_settlement_row(&db_path, auction.hall_id);
    if owner_after_settle != auction.winner_clan_id
        || state_after_settle != 0
        || end_after_settle != 0
        || bids_after_settle != 0
    {
        failures.push(format!(
            "CH-2 settlement mismatch for hall {}: owner={} (expected {}), state={} (expected 0), \
             auctionEndAt={} (expected 0), bidsLeft={} (expected 0)",
            auction.hall_id,
            owner_after_settle,
            auction.winner_clan_id,
            state_after_settle,
            end_after_settle,
            bids_after_settle
        ));
    }

    // Phase C: Reboot live l2-server against the exact same DB and verify ownership and
    // settled auction state survive cleanly.
    let mut srv_reboot = ServerGuard::spawn("ch_phase_c_reboot", &dir, &db_path, FAST_PROGRESS_INI, "1");
    let _ = http_get_json(srv_reboot.observer_port, "/observer/api/world/status");
    std::thread::sleep(CH_REBOOT_SETTLE);
    let (p3_code, p3_timeout, p3_stderr) = srv_reboot.stop_clean();
    check_stderr_hygiene("CH Phase C reboot", p3_code, p3_timeout, &p3_stderr, &mut failures);

    let (owner_after_reboot, state_after_reboot, end_after_reboot, bids_after_reboot) =
        query_hall_settlement_row(&db_path, auction.hall_id);
    if owner_after_reboot != auction.winner_clan_id
        || state_after_reboot != 0
        || end_after_reboot != 0
        || bids_after_reboot != 0
    {
        failures.push(format!(
            "CH-3 reboot persistence mismatch for hall {}: owner={} (expected {}), \
             state={} (expected 0), auctionEndAt={} (expected 0), bidsLeft={} (expected 0)",
            auction.hall_id,
            owner_after_reboot,
            auction.winner_clan_id,
            state_after_reboot,
            end_after_reboot,
            bids_after_reboot
        ));
    }

    if !failures.is_empty() {
        panic_with_failures(total_start.elapsed(), &failures);
    }
    println!(
        "PASS layer2_bot_clan_hall_bid_settles_and_survives_reboot in {:.2}s (hall={} owner={})",
        total_start.elapsed().as_secs_f64(),
        auction.hall_id,
        owner_after_reboot
    );
}

fn query_hall_settlement_row(db_path: &Path, hall_id: i64) -> (i64, i64, i64, i64) {
    let conn = open_db_ro(db_path);
    let row: (i64, i64, i64) = conn
        .query_row(
            "SELECT ownerClanId, state, auctionEndAt FROM clan_halls WHERE hallId = ?1",
            [hall_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("query clan_hall settlement row");
    let bids_left: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM clan_hall_bids WHERE hallId = ?1",
            [hall_id],
            |r| r.get(0),
        )
        .expect("query remaining clan_hall_bids");
    (row.0, row.1, row.2, bids_left)
}

fn panic_with_failures(elapsed: Duration, failures: &[String]) -> ! {
    let mut msg = format!(
        "Layer 2 persistence oracle FAILED after {:.2}s ({} failure(s)):\n",
        elapsed.as_secs_f64(),
        failures.len()
    );
    for (i, f) in failures.iter().enumerate() {
        msg.push_str(&format!("  [{}] {f}\n", i + 1));
    }
    panic!("{msg}");
}

#[test]
fn layer2_sigkill_crash_recovery_preserves_integrity_and_telemetry() {
    let total_start = Instant::now();
    let dir = TempDirGuard::new("sigkill_recovery");
    let db_path = dir.path.join("sigkill_world.sqlite");
    let mut failures: Vec<String> = Vec::new();

    recovery_world(&dir, &db_path, &mut failures);
    let p1_start_epoch_ms = current_epoch_ms();
    let mut srv1 = ServerGuard::spawn("sigkill_p1", &dir, &db_path, FAST_PROGRESS_INI, "1");
    let deadline = Instant::now() + PHASE1_MILESTONE_TIMEOUT;
    let mut reached = false;
    let mut p1_last_virtual_ms = p1_start_epoch_ms;
    while Instant::now() < deadline {
        if let Some(live) = fetch_live_summary(srv1.observer_port) {
            p1_last_virtual_ms = p1_last_virtual_ms.max(live.generated_at_ms);
            if live.total_bots >= 40
                && live.clans_total >= 1
                && (!live.war_pairs.is_empty() || live.war_clans_nonempty >= 1)
                && live.respawning_rbs >= 2
                && live.raid_boss_respawns.contains_key(&12001)
                && db_path.exists()
                && has_live_afk_trade_store(srv1.observer_port)
            {
                reached = true;
                break;
            }
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    if !reached {
        failures.push(
            "SIGKILL Phase 1: failed to reach >= 40 bots, >= 1 clan, wars, respawning RB, and live afk_trade store before kill".to_string(),
        );
    } else {
        std::thread::sleep(PERSIST_GRACE);
        if let Some(live) = fetch_live_summary(srv1.observer_port) {
            p1_last_virtual_ms = p1_last_virtual_ms.max(live.generated_at_ms);
        }
    }
    let p1_end_epoch_ms = p1_last_virtual_ms.max(current_epoch_ms());
    check_perf_and_market_telemetry("SIGKILL Phase 1", srv1.observer_port, &mut failures);

    // Hard kill (SIGKILL) with zero graceful shutdown.
    let p1_stderr = srv1.kill_hard();
    check_stderr_lines_only("SIGKILL Phase 1", &p1_stderr, &mut failures);

    // Capture exact committed pre-reboot state from a disposable copy so the
    // original crashed DB + `-wal`/`-shm` remain untouched for srv2 recovery.
    let pre_reboot_db = snapshot_crashed_db(&dir, &db_path);
    if pre_reboot_db.bot_count < 40 {
        failures.push(format!(
            "SIGKILL pre-reboot DB: expected >= 40 bots, got {}",
            pre_reboot_db.bot_count
        ));
    }
    if pre_reboot_db.clan_count < 1 {
        failures.push(format!(
            "SIGKILL pre-reboot DB: expected >= 1 clan, got {}",
            pre_reboot_db.clan_count
        ));
    }
    if pre_reboot_db.clan_war_pairs.is_empty() {
        failures.push(
            "SIGKILL pre-reboot DB: expected >= 1 persisted clan_wars row before kill".to_string(),
        );
    }
    if pre_reboot_db.raid_boss_respawns.is_empty() {
        failures.push(
            "SIGKILL pre-reboot DB: expected >= 1 persisted raid_boss_state row before kill"
                .to_string(),
        );
    }
    if !pre_reboot_db.alliance_gated_gb_respawns.is_empty() {
        failures.push(format!(
            "SIGKILL pre-reboot DB: alliance-gated Grand Boss ID(s) collided into raid_boss_state: {:?}",
            pre_reboot_db.alliance_gated_gb_respawns
        ));
    }
    check_grand_boss_respawn_bounds(
        "SIGKILL pre-reboot DB",
        "open-world",
        &pre_reboot_db.open_world_gb_respawns,
        p1_start_epoch_ms,
        p1_end_epoch_ms,
        &mut failures,
    );
    check_grand_boss_respawn_bounds(
        "SIGKILL pre-reboot DB",
        "key-gated cold",
        &pre_reboot_db.key_gated_cold_gb_respawns,
        p1_start_epoch_ms,
        p1_end_epoch_ms,
        &mut failures,
    );

    // Phase 2: 1x reboot against the untouched crashed DB (with surviving -wal/-shm sidecars).
    let mut srv2 = ServerGuard::spawn("sigkill_p2_reboot", &dir, &db_path, FAST_PROGRESS_INI, "1");
    let boot_deadline = Instant::now() + READY_TIMEOUT;
    let mut boot_live: Option<LiveSummary> = None;
    let mut last_boot_live: Option<LiveSummary> = None;
    while Instant::now() < boot_deadline {
        if let Some(live) = fetch_live_summary(srv2.observer_port)
            && live.native_runtime
        {
            let hydrated_all = live.total_bots >= pre_reboot_db.bot_count as u64
                && live.clans_total >= pre_reboot_db.clan_count as usize
                && live.respawning_rbs >= 2
                // Market publication follows the first population snapshot.
                && has_live_afk_trade_store(srv2.observer_port);
            last_boot_live = Some(live.clone());
            if hydrated_all {
                boot_live = Some(live);
                break;
            }
        }
        std::thread::sleep(REBOOT_POLL_INTERVAL);
    }
    let Some(boot_live) = boot_live else {
        failures.push(format!(
            "SIGKILL Phase 2: observer did not hydrate all committed bots/clans after crash reboot \
             (expected bots>={}, clans>={}, last={last_boot_live:?})",
            pre_reboot_db.bot_count, pre_reboot_db.clan_count
        ));
        let (code, timed_out, stderr) = srv2.stop_clean();
        check_stderr_hygiene("SIGKILL Phase 2", code, timed_out, &stderr, &mut failures);
        panic_with_failures(total_start.elapsed(), &failures);
    };
    std::thread::sleep(REBOOT_SETTLE);
    check_perf_and_market_telemetry("SIGKILL Phase 2", srv2.observer_port, &mut failures);

    let (p2_code, p2_timeout, p2_stderr) = srv2.stop_clean();
    check_stderr_hygiene("SIGKILL Phase 2", p2_code, p2_timeout, &p2_stderr, &mut failures);

    check_sqlite_integrity_ro("SIGKILL Phase 2", &db_path, &mut failures);
    let post_db = read_db_snapshot(&db_path);
    if !pre_reboot_db.bot_ids.is_subset(&post_db.bot_ids) {
        let missing: Vec<i64> = pre_reboot_db
            .bot_ids
            .difference(&post_db.bot_ids)
            .copied()
            .take(5)
            .collect();
        failures.push(format!(
            "SIGKILL continuity: committed bot IDs missing after reboot (sample={missing:?})"
        ));
    }
    if post_db.clan_count < pre_reboot_db.clan_count {
        failures.push(format!(
            "SIGKILL continuity: clan_count shrank ({} -> {})",
            pre_reboot_db.clan_count, post_db.clan_count
        ));
    }
    for (&cid, &owner) in &pre_reboot_db.castle_owners {
        if post_db.castle_owners.get(&cid) != Some(&owner) {
            failures.push(format!(
                "SIGKILL continuity: castle {cid} owner changed ({owner} -> {:?})",
                post_db.castle_owners.get(&cid)
            ));
        }
    }
    if !pre_reboot_db.clan_war_pairs.is_subset(&boot_live.war_pairs) {
        failures.push(format!(
            "SIGKILL continuity (live boot): clan_wars missing after reboot ({} -> {})",
            pre_reboot_db.clan_war_pairs.len(),
            boot_live.war_pairs.len()
        ));
    }
    if !pre_reboot_db.clan_war_pairs.is_subset(&post_db.clan_war_pairs) {
        failures.push(format!(
            "SIGKILL continuity (db): clan_wars regressed ({} -> {})",
            pre_reboot_db.clan_war_pairs.len(),
            post_db.clan_war_pairs.len()
        ));
    }
    let mut sigkill_rb_still_dead = 0usize;
    for (&boss_id, &respawn_at) in &pre_reboot_db.raid_boss_respawns {
        if respawn_at > boot_live.generated_at_ms {
            sigkill_rb_still_dead += 1;
            if boot_live.raid_boss_respawns.get(&boss_id) != Some(&respawn_at) {
                failures.push(format!(
                    "SIGKILL continuity (live boot): raid boss {boss_id} missing or respawnAt mismatched ({respawn_at} -> {:?})",
                    boot_live.raid_boss_respawns.get(&boss_id)
                ));
            }
            if post_db.raid_boss_respawns.get(&boss_id) != Some(&respawn_at) {
                failures.push(format!(
                    "SIGKILL continuity (db): raid boss {boss_id} respawn_at changed ({respawn_at} -> {:?})",
                    post_db.raid_boss_respawns.get(&boss_id)
                ));
            }
        }
    }
    if sigkill_rb_still_dead == 0 {
        failures.push(format!(
            "SIGKILL continuity: expected >= 1 raid boss still respawning at boot epoch {} (pre_reboot_rows={})",
            boot_live.generated_at_ms,
            pre_reboot_db.raid_boss_respawns.len()
        ));
    }
    for (&boss_id, &respawn_at) in &pre_reboot_db.open_world_gb_respawns {
        if boot_live.raid_boss_respawns.get(&boss_id) != Some(&respawn_at) {
            failures.push(format!("SIGKILL Observer: Grand Boss {boss_id} expected {respawn_at}, got {:?}",
                boot_live.raid_boss_respawns.get(&boss_id)));
        }
        if respawn_at > boot_live.generated_at_ms
            && post_db.open_world_gb_respawns.get(&boss_id) != Some(&respawn_at)
        {
            failures.push(format!(
                "SIGKILL continuity (db): open-world Grand Boss {boss_id} respawn_at changed ({respawn_at} -> {:?})",
                post_db.open_world_gb_respawns.get(&boss_id)
            ));
        }
    }
    for (&boss_id, &respawn_at) in &pre_reboot_db.key_gated_cold_gb_respawns {
        if respawn_at > boot_live.generated_at_ms
            && post_db.key_gated_cold_gb_respawns.get(&boss_id) != Some(&respawn_at)
        {
            failures.push(format!(
                "SIGKILL continuity (db): key-gated cold Grand Boss {boss_id} respawn_at changed ({respawn_at} -> {:?})",
                post_db.key_gated_cold_gb_respawns.get(&boss_id)
            ));
        }
    }
    if !post_db.alliance_gated_gb_respawns.is_empty() {
        failures.push(format!(
            "SIGKILL continuity (db): alliance-gated Grand Boss ID(s) collided after reboot: {:?}",
            post_db.alliance_gated_gb_respawns
        ));
    }
    for (key, &amt) in &pre_reboot_db.cwh_bot_by_key {
        match post_db.cwh_bot_by_key.get(key).copied() {
            Some(post_amt) if post_amt >= amt && !(amt > 0 && post_amt == amt.saturating_mul(2)) => {}
            other => failures.push(format!(
                "SIGKILL continuity: cwh key {key:?} corrupted ({amt} -> {other:?})"
            )),
        }
    }
    for (&item_id, &enc) in &pre_reboot_db.bot_enchanted_items {
        if post_db.bot_enchanted_items.get(&item_id).copied().unwrap_or(0) < enc {
            failures.push(format!(
                "SIGKILL continuity: enchanted item {item_id} regressed ({enc} -> {:?})",
                post_db.bot_enchanted_items.get(&item_id)
            ));
        }
    }
    for (&char_id, &pvp) in &pre_reboot_db.bot_pvp_chars {
        if post_db.bot_pvp_chars.get(&char_id).copied().unwrap_or(0) < pvp {
            failures.push(format!(
                "SIGKILL continuity: bot {char_id} pvp regressed ({pvp} -> {:?})",
                post_db.bot_pvp_chars.get(&char_id)
            ));
        }
    }
    println!(
        "[sigkill] pre_bots={} post_bots={} live_boot_bots={} clans={}->{} openWorldGB={:?}->{:?} keyGatedColdGB={:?}->{:?} allianceGatedGB={:?}->{:?}",
        pre_reboot_db.bot_count,
        post_db.bot_count,
        boot_live.total_bots,
        pre_reboot_db.clan_count,
        post_db.clan_count,
        pre_reboot_db.open_world_gb_respawns,
        post_db.open_world_gb_respawns,
        pre_reboot_db.key_gated_cold_gb_respawns,
        post_db.key_gated_cold_gb_respawns,
        pre_reboot_db.alliance_gated_gb_respawns,
        post_db.alliance_gated_gb_respawns
    );

    if !failures.is_empty() {
        panic_with_failures(total_start.elapsed(), &failures);
    }
    println!(
        "PASS layer2_sigkill_crash_recovery_preserves_integrity_and_telemetry in {:.2}s",
        total_start.elapsed().as_secs_f64()
    );
}
