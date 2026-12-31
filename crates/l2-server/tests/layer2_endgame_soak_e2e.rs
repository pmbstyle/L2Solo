#![forbid(unsafe_code)]
#![cfg(feature = "bots")]
//! Layer 2 unseeded live endgame soak and reboot persistence oracle.
//!
//! Spawns an isolated live `l2-server` process against a freshly bootstrapped
//! temporary SQLite database and ephemeral ports with **zero manual SQL writes**
//! (SQLite is opened strictly `SQLITE_OPEN_READ_ONLY`). Samples process `VmRSS`,
//! SQLite WAL size, and `/observer/api/perf` p95 tick latency while verifying:
//!   (a) cold craft / Luxury Shop / dual-sword / NPC-shop gear upgrades;
//!   (b) Seven Signs bot cabal registrations / seal stone contributions (honoring
//!       the authentic UTC period);
//!   (c) Manor state / castle leader config (honoring the authentic UTC open and
//!       lockout windows without faking wall time);
//!   (d) dynamic castle siege defender rallying and non-trivial siege scoring;
//!   (e) open-world Grand Boss (`12001`/`12052`/`12169`) snapshot coverage,
//!       key-gated cold epic (`12372`/`12374`) respawn bounds & persistence, and
//!       alliance-gated epic (`12211`/`12899`) exclusion;
//!   (f) `VmRSS < 1.5 GiB`, bounded WAL, `PRAGMA integrity_check == "ok"`, zero
//!       forbidden stderr lines, and clean reboot persistence.
//!
//! Tracked in TON14/L2Solo#289.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use l2_server::data_loader::LoadedWorldData;
use l2_server::game_server::perf::parse_vm_rss_bytes;
use l2_siege_core::manor::{is_manor_config_window_open, is_manor_lockout_window};
use l2_siege_core::seven_signs::{
    SevenSignsCycleState, ANCIENT_ADENA, SEAL_STONE_BLUE, SEAL_STONE_GREEN, SEAL_STONE_RED,
    SSQ_COMPETE,
};
use l2_world_data::spawn::grand_boss_respawn_hours;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

const ADENA_ITEM_ID: i64 = 57;
const OPEN_WORLD_GRAND_BOSS_IDS: [i64; 3] = [12001, 12052, 12169];
const KEY_GATED_COLD_GRAND_BOSS_IDS: [i64; 2] = [12372, 12374];
const ALLIANCE_GATED_GRAND_BOSS_IDS: [i64; 2] = [12211, 12899];

const MAX_VM_RSS_BYTES: u64 = 1_536 * 1024 * 1024;
const MAX_WAL_BYTES: u64 = 256 * 1024 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const READY_TIMEOUT: Duration = Duration::from_secs(60);
const STOP_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const REBOOT_POLL_INTERVAL: Duration = Duration::from_millis(50);
const PERSIST_GRACE: Duration = Duration::from_secs(3);
const REBOOT_SETTLE: Duration = Duration::from_secs(3);
const SOAK_MIN_DURATION: Duration = Duration::from_secs(30);
/// One full 180s cold SSQ/Manor review interval plus a 60s scheduling margin.
const MIN_OPEN_WINDOW_DWELL_MS: i64 = 240_000;

#[cfg(not(debug_assertions))]
const SOAK_MAX_DURATION: Duration = Duration::from_secs(180);
#[cfg(debug_assertions)]
const SOAK_MAX_DURATION: Duration = Duration::from_secs(240);

const SSQ_CHANGE_HOUR_UTC: u8 = 18;
const SSQ_PHASE_MINUTES: u32 = 0;

const SOAK_INI: &str = r#"
[General]
maxLevel = 78
progressionPreset = x50
expRate = 3.0
spRate = 3.0
adenaRate = 3.0
dropChanceRate = 0.3

[BotPopulation]
enabled = true
backgroundResolverEnabled = true
maxPlayingPopulation = 200
maxBots = 200
starterBotsPerRace = 10
classMix = humanFighter:6,humanMystic:5,elfFighter:4,elfMystic:3,darkFighter:4,darkMystic:3,orcFighter:2,orcMystic:2,dwarf:2
opportunisticRaidsEnabled = true

[ClanSimulation]
enabled = true
maxBotClans = 8
maxBotMemberShare = 0.80
founderMinLevel = 20
founderQuorum = 5
resolveIntervalMs = 5000

[ClanWars]
enabled = true

[Sieges]
enabled = true
botSieges = true
intervalDays = 0.02
registrationLeadMinutes = 5
durationMinutes = 10

[SevenSigns]
enabled = true
botParticipation = true
changeHour = 18
phaseMinutes = 0

[WorldObserver]
enabled = true
"#;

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
    "failed to reconcile",
    "failed to load manor",
];

const EXPECTED_TABLES: &[&str] = &[
    "characters",
    "items",
    "clans",
    "castle_sieges",
    "clan_wars",
    "clan_warehouse_items",
    "clan_halls",
    "clan_hall_bids",
    "raid_boss_state",
    "castle_manor_state",
    "castle_manor_production",
    "castle_manor_procure",
    "seven_signs_certificates",
    "seven_signs_festival_scores",
    "seven_signs_festival_prizes",
    "seven_signs_festival_pots",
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
            "l2_layer2_soak_{tag}_{}_{}_{nanos}",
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
    pid: u32,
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
        let pid = child.id();
        let mut guard = Self {
            child: Some(child),
            pid,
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
}

impl Drop for ServerGuard {
    fn drop(&mut self) {
        let _ = self.stop_clean();
    }
}

fn open_db_ro(db_path: &Path) -> Connection {
    Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .expect("open SQLite read-only")
}

fn current_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn read_proc_vm_rss_bytes(pid: u32) -> Option<u64> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    parse_vm_rss_bytes(&status)
}

fn read_wal_file_bytes(db_path: &Path) -> u64 {
    let mut wal_os = db_path.as_os_str().to_os_string();
    wal_os.push("-wal");
    fs::metadata(PathBuf::from(wal_os))
        .map(|m| m.len())
        .unwrap_or(0)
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
        return Err(format!(
            "GET {path} returned unexpected HTTP status: {status_line:?}"
        ));
    }
    Ok(buf[split + 4..].to_vec())
}

fn http_get_json_opt(port: u16, path: &str) -> Option<Value> {
    let body = http_get_body(port, path).ok()?;
    serde_json::from_slice(&body).ok()
}

fn json_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_f64().filter(|n| n.is_finite() && *n >= 0.0).map(|n| n as u64))
}

fn check_stderr_hygiene(
    label: &str,
    exit_code: Option<i32>,
    timed_out: bool,
    stderr: &str,
    failures: &mut Vec<String>,
) -> BTreeMap<&'static str, usize> {
    if timed_out {
        failures.push(format!(
            "{label}: server did not exit cleanly within {STOP_TIMEOUT:?} after stdin EOF"
        ));
    } else if exit_code != Some(0) {
        failures.push(format!(
            "{label}: server exited with non-zero status {exit_code:?}"
        ));
    }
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
                .take(8)
                .collect::<Vec<_>>()
                .join(" | ")
        ));
    }
    let mut tags = BTreeMap::new();
    for tag in [
        "[cold-economy]",
        "[cold-manor]",
        "[cold-seven-signs]",
        "[cold-epics]",
    ] {
        let count = stderr.lines().filter(|l| l.contains(tag)).count();
        tags.insert(tag, count);
    }
    tags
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

fn verify_table_schemas_ro(db_path: &Path, failures: &mut Vec<String>) -> BTreeMap<String, Vec<String>> {
    let conn = open_db_ro(db_path);
    let mut out = BTreeMap::new();
    for &table in EXPECTED_TABLES {
        let pragma = format!("PRAGMA table_info({table})");
        let mut stmt = match conn.prepare(&pragma) {
            Ok(s) => s,
            Err(err) => {
                failures.push(format!("schema: failed to inspect {table}: {err}"));
                continue;
            }
        };
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map(|iter| iter.filter_map(Result::ok).collect())
            .unwrap_or_default();
        if cols.is_empty() {
            failures.push(format!("schema: expected table {table} missing or empty table_info"));
        } else {
            out.insert(table.to_string(), cols);
        }
    }
    out
}

fn list_domain_tables_ro(db_path: &Path, like_pattern: &str) -> Vec<String> {
    let conn = open_db_ro(db_path);
    let Ok(mut stmt) = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE ?1 ORDER BY name",
    ) else {
        return Vec::new();
    };
    stmt.query_map([like_pattern], |r| r.get::<_, String>(0))
        .map(|iter| iter.filter_map(Result::ok).collect())
        .unwrap_or_default()
}

#[derive(Debug, Default)]
struct PerfSamples {
    samples: usize,
    peak_proc_rss_bytes: u64,
    peak_api_rss_bytes: u64,
    peak_file_wal_bytes: u64,
    peak_api_wal_bytes: u64,
    last_db_bytes: u64,
    last_wal_bytes: u64,
    tick_p95_samples_ms: Vec<f64>,
    peak_tick_p95_ms: f64,
    peak_tick_max_ms: f64,
    peak_bots_p95_ms: f64,
    peak_sqlite_p95_ms: f64,
    last_slow_ticks: u64,
    last_tick_avg_ms: f64,
    last_tick_p95_ms: f64,
    api_failures: usize,
}

impl PerfSamples {
    fn record(&mut self, pid: u32, db_path: &Path, observer_port: u16) {
        self.samples += 1;
        if let Some(rss) = read_proc_vm_rss_bytes(pid) {
            self.peak_proc_rss_bytes = self.peak_proc_rss_bytes.max(rss);
        }
        let file_wal = read_wal_file_bytes(db_path);
        self.peak_file_wal_bytes = self.peak_file_wal_bytes.max(file_wal);
        self.last_wal_bytes = file_wal;

        let Some(perf) = http_get_json_opt(observer_port, "/observer/api/perf") else {
            self.api_failures += 1;
            return;
        };
        if let Some(rss) = perf.pointer("/process/vmRssBytes").and_then(Value::as_u64) {
            self.peak_api_rss_bytes = self.peak_api_rss_bytes.max(rss);
        }
        if let Some(db_bytes) = perf.pointer("/process/sqliteDbBytes").and_then(Value::as_u64) {
            self.last_db_bytes = db_bytes;
        }
        if let Some(wal_bytes) = perf.pointer("/process/sqliteWalBytes").and_then(Value::as_u64) {
            self.peak_api_wal_bytes = self.peak_api_wal_bytes.max(wal_bytes);
            self.last_wal_bytes = wal_bytes;
        }
        if let Some(p95) = perf
            .pointer("/subsystems/tick_total/p95_ms")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
        {
            self.tick_p95_samples_ms.push(p95);
            self.peak_tick_p95_ms = self.peak_tick_p95_ms.max(p95);
            self.last_tick_p95_ms = p95;
        }
        if let Some(avg) = perf
            .pointer("/subsystems/tick_total/avg_ms")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
        {
            self.last_tick_avg_ms = avg;
        }
        if let Some(max_ms) = perf
            .pointer("/subsystems/tick_total/max_ms")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
        {
            self.peak_tick_max_ms = self.peak_tick_max_ms.max(max_ms);
        }
        if let Some(bots_p95) = perf
            .pointer("/subsystems/bots/p95_ms")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
        {
            self.peak_bots_p95_ms = self.peak_bots_p95_ms.max(bots_p95);
        }
        if let Some(sql_p95) = perf
            .pointer("/subsystems/sqlite_writes/p95_ms")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
        {
            self.peak_sqlite_p95_ms = self.peak_sqlite_p95_ms.max(sql_p95);
        }
        if let Some(slow) = perf.get("slowTicks").and_then(Value::as_u64) {
            self.last_slow_ticks = slow;
        }
    }

    fn peak_rss_bytes(&self) -> u64 {
        self.peak_proc_rss_bytes.max(self.peak_api_rss_bytes)
    }

    fn peak_wal_bytes(&self) -> u64 {
        self.peak_file_wal_bytes.max(self.peak_api_wal_bytes)
    }

    fn median_tick_p95_ms(&self) -> f64 {
        if self.tick_p95_samples_ms.is_empty() {
            return 0.0;
        }
        let mut sorted = self.tick_p95_samples_ms.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        sorted[sorted.len() / 2]
    }
}

#[derive(Debug, Default)]
struct ObservedEvents {
    seen: BTreeSet<(i64, String, String)>,
    by_type: BTreeMap<String, usize>,
    economy_by_channel: BTreeMap<String, usize>,
    economy_samples: Vec<String>,
    ssq_registered: usize,
    ssq_contributed: usize,
    ssq_out_of_window: Vec<(i64, String)>,
    ssq_samples: Vec<String>,
    manor_configured: usize,
    manor_out_of_window: Vec<(i64, String)>,
    manor_samples: Vec<String>,
    siege_attack: usize,
    siege_rally: usize,
    siege_capture: usize,
    siege_defend: usize,
    siege_no_capture: usize,
    siege_rally_samples: Vec<String>,
    epic_events: usize,
    epic_started: usize,
    epic_killed: usize,
    epic_samples: Vec<String>,
}

fn parse_epic_kv(summary: &str, key: &str) -> usize {
    summary
        .split(key)
        .nth(1)
        .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|digits| digits.parse::<usize>().ok())
        .unwrap_or(0)
}

impl ObservedEvents {
    fn ingest(&mut self, snapshot: &Value) {
        let Some(events) = snapshot.get("events").and_then(Value::as_array) else {
            return;
        };
        for ev in events {
            let kind = ev
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let summary = ev
                .get("summary")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let created_at = ev.get("createdAt").and_then(Value::as_i64).unwrap_or(0);
            if kind.is_empty() || summary.is_empty() {
                continue;
            }
            if !self.seen.insert((created_at, kind.clone(), summary.clone())) {
                continue;
            }
            *self.by_type.entry(kind.clone()).or_insert(0) += 1;
            match kind.as_str() {
                "economy" => {
                    if let Some(after_via) = summary.split(" via ").nth(1) {
                        if let Some(channel) = after_via.split_whitespace().next() {
                            *self
                                .economy_by_channel
                                .entry(channel.to_string())
                                .or_insert(0) += 1;
                        }
                    }
                    if self.economy_samples.len() < 5 {
                        self.economy_samples.push(summary);
                    }
                }
                "seven_signs" => {
                    if summary.contains(" registered for side ") {
                        self.ssq_registered += 1;
                    } else if summary.contains(" contributed ") {
                        self.ssq_contributed += 1;
                    }
                    if created_at <= 0 || authentic_ssq_period(created_at).1 != SSQ_COMPETE {
                        self.ssq_out_of_window.push((created_at, summary.clone()));
                    }
                    if self.ssq_samples.len() < 5 {
                        self.ssq_samples.push(summary);
                    }
                }
                "manor" => {
                    if summary.contains(" configured manor for castle ") {
                        self.manor_configured += 1;
                        if created_at <= 0
                            || !is_manor_config_window_open(created_at)
                            || is_manor_lockout_window(created_at)
                        {
                            self.manor_out_of_window.push((created_at, summary.clone()));
                        }
                    }
                    if self.manor_samples.len() < 5 {
                        self.manor_samples.push(summary);
                    }
                }
                "siege" => {
                    if summary.contains(" attacks castle ") {
                        self.siege_attack += 1;
                    } else if summary.contains(" rallied ") && summary.contains(" defenders for castle ") {
                        self.siege_rally += 1;
                        if self.siege_rally_samples.len() < 5 {
                            self.siege_rally_samples.push(summary);
                        }
                    } else if summary.contains(" captured castle ") {
                        self.siege_capture += 1;
                    } else if summary.contains(" defended castle ") {
                        self.siege_defend += 1;
                    } else if summary.contains(" ended without capture") {
                        self.siege_no_capture += 1;
                    }
                }
                "epic" => {
                    self.epic_events += 1;
                    self.epic_started += parse_epic_kv(&summary, "started=");
                    self.epic_killed += parse_epic_kv(&summary, "killed=");
                    if self.epic_samples.len() < 5 {
                        self.epic_samples.push(summary);
                    }
                }
                _ => {}
            }
        }
    }

    fn economy_total(&self) -> usize {
        self.by_type.get("economy").copied().unwrap_or(0)
    }

    fn ssq_total(&self) -> usize {
        self.by_type.get("seven_signs").copied().unwrap_or(0)
    }
}

#[derive(Debug, Clone, Default)]
struct LiveState {
    generated_at_ms: i64,
    native_runtime: bool,
    total_bots: u64,
    max_bot_level: i64,
    avg_bot_level: f64,
    parties: u64,
    clans_total: usize,
    clans_lv2_plus: usize,
    clans_lv4_plus: usize,
    war_pairs: BTreeSet<(i64, i64)>,
    castle_owners: BTreeMap<i64, i64>,
    active_sieges: usize,
    registrations_total: usize,
    respawning_rbs: u64,
    grand_boss_in_cold_rb_list: Vec<i64>,
    events_recorded: u64,
    afk_trade_stores: usize,
}

fn poll_live_state(observer_port: u16, events: &mut ObservedEvents) -> Option<LiveState> {
    // Fetch snapshot before world/status so status.generatedAt is never earlier than ingested events.
    let snapshot = http_get_json_opt(observer_port, "/observer/api/snapshot")?;
    let status = http_get_json_opt(observer_port, "/observer/api/world/status")?;
    let clans = http_get_json_opt(observer_port, "/observer/api/clans")?;
    let wars = http_get_json_opt(observer_port, "/observer/api/clans/wars")?;
    let sieges = http_get_json_opt(observer_port, "/observer/api/sieges")?;
    let market = http_get_json_opt(observer_port, "/observer/api/market");

    events.ingest(&snapshot);

    let generated_at_ms = status.get("generatedAt").and_then(Value::as_i64).unwrap_or(0);
    let native_runtime = status
        .pointer("/runtime/native")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let total_bots = status
        .pointer("/population/total")
        .and_then(json_u64)
        .or_else(|| status.pointer("/runtime/bots").and_then(json_u64))
        .unwrap_or(0);
    let parties = status
        .pointer("/runtime/parties")
        .and_then(json_u64)
        .unwrap_or(0);
    let events_recorded = status
        .pointer("/runtime/eventsRecorded")
        .and_then(json_u64)
        .unwrap_or(0);
    let respawning_rbs = status
        .pointer("/raidBosses/counts/respawning")
        .and_then(json_u64)
        .unwrap_or(0);

    let mut max_bot_level = 0i64;
    let mut sum_bot_level = 0i64;
    let mut count_bot_level = 0i64;
    if let Some(bots) = snapshot.get("bots").and_then(Value::as_array) {
        for bot in bots {
            if let Some(lv) = bot.get("level").and_then(Value::as_i64) {
                max_bot_level = max_bot_level.max(lv);
                sum_bot_level += lv;
                count_bot_level += 1;
            }
        }
    }
    let avg_bot_level = if count_bot_level > 0 {
        sum_bot_level as f64 / count_bot_level as f64
    } else {
        0.0
    };

    let mut grand_boss_in_cold_rb_list = Vec::new();
    if let Some(bosses) = status
        .pointer("/raidBosses/bosses")
        .and_then(Value::as_array)
    {
        for boss in bosses {
            if let Some(boss_id) = boss.get("id").and_then(Value::as_i64) {
                if u32::try_from(boss_id)
                    .ok()
                    .and_then(grand_boss_respawn_hours)
                    .is_some()
                {
                    grand_boss_in_cold_rb_list.push(boss_id);
                }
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
    let clans_lv4_plus = clan_arr.map_or(0, |arr| {
        arr.iter()
            .filter(|c| c.get("level").and_then(Value::as_i64).unwrap_or(0) >= 4)
            .count()
    });

    let mut war_pairs = BTreeSet::new();
    if let Some(decls) = wars.get("declarations").and_then(Value::as_array) {
        for decl in decls {
            if decl.get("active").and_then(Value::as_i64).unwrap_or(1) == 0 {
                continue;
            }
            if let (Some(a), Some(b)) = (
                decl.get("fromClanId").and_then(Value::as_i64),
                decl.get("toClanId").and_then(Value::as_i64),
            ) && a > 0
                && b > 0
            {
                war_pairs.insert((a, b));
            }
        }
    }

    let mut castle_owners = BTreeMap::new();
    let mut active_sieges = 0usize;
    let mut registrations_total = 0usize;
    if let Some(castles) = sieges.get("castles").and_then(Value::as_array) {
        for castle in castles {
            if castle.get("active").and_then(Value::as_bool) == Some(true) {
                active_sieges += 1;
            }
            if let Some(regs) = castle.get("registrations").and_then(Value::as_array) {
                registrations_total += regs.len();
            }
            if let (Some(cid), Some(owner_id)) = (
                castle.get("id").and_then(Value::as_i64),
                castle
                    .pointer("/owner/id")
                    .and_then(Value::as_i64)
                    .filter(|&id| id > 0),
            ) {
                castle_owners.insert(cid, owner_id);
            }
        }
    }

    let afk_trade_stores = market
        .and_then(|m| m.get("stores").and_then(Value::as_array).cloned())
        .map_or(0, |stores| {
            stores
                .iter()
                .filter(|s| s.get("source").and_then(Value::as_str) == Some("afk_trade"))
                .count()
        });

    Some(LiveState {
        generated_at_ms,
        native_runtime,
        total_bots,
        max_bot_level,
        avg_bot_level,
        parties,
        clans_total,
        clans_lv2_plus,
        clans_lv4_plus,
        war_pairs,
        castle_owners,
        active_sieges,
        registrations_total,
        respawning_rbs,
        grand_boss_in_cold_rb_list,
        events_recorded,
        afk_trade_stores,
    })
}

#[derive(Debug, Default)]
struct DbSnapshot {
    bot_count: i64,
    bot_ids: BTreeSet<i64>,
    max_bot_level: i64,
    clan_count: i64,
    clan_lv2_plus: i64,
    clan_lv4_plus: i64,
    castle_owners: BTreeMap<i64, i64>,
    clan_war_pairs: BTreeSet<(i64, i64)>,
    raid_boss_respawns: BTreeMap<i64, i64>,
    open_world_gb_respawns: BTreeMap<i64, i64>,
    key_gated_cold_gb_respawns: BTreeMap<i64, i64>,
    alliance_gated_gb_rows: Vec<i64>,
    cwh_bot_rows: i64,
    cwh_bot_adena: i64,
    cwh_dup_adena_stacks: i64,
    ch_open_count: i64,
    ch_owned_by_bot: i64,
    ch_bot_bids: i64,
    bot_item_rows: i64,
    bot_non_starter_equipped_items: i64,
    bot_non_starter_distinct_ids: usize,
    bot_enchanted_items: BTreeMap<i64, i32>,
    bot_pvp_chars: BTreeMap<i64, i32>,
    bot_seal_stone_total: i64,
    bot_ancient_adena_total: i64,
    manor_state_rows: i64,
    manor_state_approved: i64,
    manor_prod_period0: i64,
    manor_prod_period1: i64,
    manor_procure_period0: i64,
    manor_procure_period1: i64,
    ssq_certificates_rows: i64,
    ssq_festival_scores_rows: i64,
    ssq_festival_prizes_rows: i64,
    ssq_festival_pots_rows: i64,
}

fn read_db_snapshot(db_path: &Path, world: &LoadedWorldData) -> DbSnapshot {
    let conn = open_db_ro(db_path);
    let mut snap = DbSnapshot::default();

    {
        let mut stmt = conn
            .prepare(
                "SELECT id, classId, level, pvp FROM characters \
                 WHERE username LIKE 'bot\\_%' ESCAPE '\\' ORDER BY id",
            )
            .expect("prepare bot characters");
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i32>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i32>(3)?,
                ))
            })
            .expect("query bot characters");
        let mut bot_classes = BTreeMap::new();
        for row in rows {
            let (id, class_id, level, pvp) = row.expect("bot char row");
            snap.bot_ids.insert(id);
            snap.max_bot_level = snap.max_bot_level.max(level);
            if pvp > 0 {
                snap.bot_pvp_chars.insert(id, pvp);
            }
            bot_classes.insert(id, class_id.max(0) as u32);
        }
        snap.bot_count = snap.bot_ids.len() as i64;

        let mut starter_by_class: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        let mut non_starter_ids = BTreeSet::new();
        let mut item_stmt = conn
            .prepare(
                "SELECT i.id, i.characterId, i.selfId, i.amount, i.enchant, i.equipped \
                 FROM items i \
                 JOIN characters c ON c.id = i.characterId \
                 WHERE c.username LIKE 'bot\\_%' ESCAPE '\\' AND i.amount > 0 \
                 ORDER BY i.id",
            )
            .expect("prepare bot items");
        let item_rows = item_stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, u32>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i32>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })
            .expect("query bot items");
        for row in item_rows {
            let (item_id, char_id, self_id, amount, enchant, equipped) = row.expect("item row");
            snap.bot_item_rows += 1;
            if enchant > 0 {
                snap.bot_enchanted_items.insert(item_id, enchant);
            }
            if matches!(self_id, SEAL_STONE_BLUE | SEAL_STONE_GREEN | SEAL_STONE_RED) {
                snap.bot_seal_stone_total = snap.bot_seal_stone_total.saturating_add(amount);
            }
            if self_id == ANCIENT_ADENA {
                snap.bot_ancient_adena_total = snap.bot_ancient_adena_total.saturating_add(amount);
            }
            if equipped != 0 {
                if let Some(&cid) = bot_classes.get(&char_id) {
                    let starter = starter_by_class.entry(cid).or_insert_with(|| {
                        world
                            .starter_items_for_class(cid)
                            .iter()
                            .map(|s| s.self_id)
                            .collect()
                    });
                    if !starter.contains(&self_id) {
                        snap.bot_non_starter_equipped_items += 1;
                        non_starter_ids.insert(self_id);
                    }
                }
            }
        }
        snap.bot_non_starter_distinct_ids = non_starter_ids.len();
    }

    snap.clan_count = conn
        .query_row("SELECT COUNT(*) FROM clans", [], |r| r.get(0))
        .expect("query clan_count");
    snap.clan_lv2_plus = conn
        .query_row("SELECT COUNT(*) FROM clans WHERE level >= 2", [], |r| r.get(0))
        .expect("query clan_lv2_plus");
    snap.clan_lv4_plus = conn
        .query_row("SELECT COUNT(*) FROM clans WHERE level >= 4", [], |r| r.get(0))
        .expect("query clan_lv4_plus");

    {
        let mut stmt = conn
            .prepare("SELECT castleId, state FROM castle_sieges ORDER BY castleId")
            .expect("prepare castle_sieges");
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .expect("query castle_sieges");
        for row in rows {
            let (cid, raw) = row.expect("castle_sieges row");
            if let Ok(json) = serde_json::from_str::<Value>(&raw)
                && let Some(owner_id) = json
                    .get("ownerClanId")
                    .and_then(Value::as_i64)
                    .filter(|&id| id > 0)
            {
                snap.castle_owners.insert(cid, owner_id);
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
            .prepare("SELECT boss_id, respawn_at_ms FROM raid_boss_state ORDER BY boss_id")
            .expect("prepare raid_boss_state");
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .expect("query raid_boss_state");
        for row in rows {
            let (boss_id, respawn_at_ms) = row.expect("raid_boss_state row");
            if ALLIANCE_GATED_GRAND_BOSS_IDS.contains(&boss_id) {
                snap.alliance_gated_gb_rows.push(boss_id);
            } else if KEY_GATED_COLD_GRAND_BOSS_IDS.contains(&boss_id) {
                snap.key_gated_cold_gb_respawns
                    .insert(boss_id, respawn_at_ms);
            } else if OPEN_WORLD_GRAND_BOSS_IDS.contains(&boss_id) {
                snap.open_world_gb_respawns.insert(boss_id, respawn_at_ms);
            } else if respawn_at_ms > 0 {
                snap.raid_boss_respawns.insert(boss_id, respawn_at_ms);
            }
        }
    }

    snap.cwh_bot_rows = conn
        .query_row(
            "SELECT COUNT(*) FROM clan_warehouse_items w \
             JOIN clans c ON c.id = w.clanId \
             JOIN characters ch ON ch.id = c.leaderId \
             WHERE ch.username LIKE 'bot\\_%' ESCAPE '\\' AND w.amount > 0",
            [],
            |r| r.get(0),
        )
        .expect("query cwh_bot_rows");
    snap.cwh_bot_adena = conn
        .query_row(
            "SELECT COALESCE(SUM(w.amount), 0) FROM clan_warehouse_items w \
             JOIN clans c ON c.id = w.clanId \
             JOIN characters ch ON ch.id = c.leaderId \
             WHERE ch.username LIKE 'bot\\_%' ESCAPE '\\' AND w.selfId = ?1 AND w.amount > 0",
            [ADENA_ITEM_ID],
            |r| r.get(0),
        )
        .expect("query cwh_bot_adena");
    snap.cwh_dup_adena_stacks = conn
        .query_row(
            "SELECT COUNT(*) FROM ( \
                 SELECT w.clanId FROM clan_warehouse_items w \
                 JOIN clans c ON c.id = w.clanId \
                 JOIN characters ch ON ch.id = c.leaderId \
                 WHERE ch.username LIKE 'bot\\_%' ESCAPE '\\' AND w.selfId = ?1 AND w.amount > 0 \
                 GROUP BY w.clanId HAVING COUNT(*) > 1 \
             )",
            [ADENA_ITEM_ID],
            |r| r.get(0),
        )
        .expect("query cwh_dup_adena_stacks");

    snap.ch_open_count = conn
        .query_row(
            "SELECT COUNT(*) FROM clan_halls WHERE state = 1 AND auctionEndAt > 0",
            [],
            |r| r.get(0),
        )
        .expect("query ch_open_count");
    snap.ch_owned_by_bot = conn
        .query_row(
            "SELECT COUNT(*) FROM clan_halls h \
             JOIN clans c ON c.id = h.ownerClanId \
             JOIN characters ch ON ch.id = c.leaderId \
             WHERE ch.username LIKE 'bot\\_%' ESCAPE '\\'",
            [],
            |r| r.get(0),
        )
        .expect("query ch_owned_by_bot");
    snap.ch_bot_bids = conn
        .query_row(
            "SELECT COUNT(*) FROM clan_hall_bids b \
             JOIN clans c ON c.id = b.clanId \
             JOIN characters ch ON ch.id = c.leaderId \
             WHERE ch.username LIKE 'bot\\_%' ESCAPE '\\' AND c.level >= 2 AND b.amount > 0",
            [],
            |r| r.get(0),
        )
        .expect("query ch_bot_bids");

    snap.manor_state_rows = conn
        .query_row("SELECT COUNT(*) FROM castle_manor_state", [], |r| r.get(0))
        .expect("query manor_state_rows");
    snap.manor_state_approved = conn
        .query_row(
            "SELECT COUNT(*) FROM castle_manor_state WHERE approved != 0",
            [],
            |r| r.get(0),
        )
        .expect("query manor_state_approved");
    snap.manor_prod_period0 = conn
        .query_row(
            "SELECT COUNT(*) FROM castle_manor_production WHERE period = 0",
            [],
            |r| r.get(0),
        )
        .expect("query manor_prod_period0");
    snap.manor_prod_period1 = conn
        .query_row(
            "SELECT COUNT(*) FROM castle_manor_production WHERE period = 1",
            [],
            |r| r.get(0),
        )
        .expect("query manor_prod_period1");
    snap.manor_procure_period0 = conn
        .query_row(
            "SELECT COUNT(*) FROM castle_manor_procure WHERE period = 0",
            [],
            |r| r.get(0),
        )
        .expect("query manor_procure_period0");
    snap.manor_procure_period1 = conn
        .query_row(
            "SELECT COUNT(*) FROM castle_manor_procure WHERE period = 1",
            [],
            |r| r.get(0),
        )
        .expect("query manor_procure_period1");

    snap.ssq_certificates_rows = conn
        .query_row("SELECT COUNT(*) FROM seven_signs_certificates", [], |r| r.get(0))
        .expect("query ssq_certificates_rows");
    snap.ssq_festival_scores_rows = conn
        .query_row("SELECT COUNT(*) FROM seven_signs_festival_scores", [], |r| r.get(0))
        .expect("query ssq_festival_scores_rows");
    snap.ssq_festival_prizes_rows = conn
        .query_row("SELECT COUNT(*) FROM seven_signs_festival_prizes", [], |r| r.get(0))
        .expect("query ssq_festival_prizes_rows");
    snap.ssq_festival_pots_rows = conn
        .query_row("SELECT COUNT(*) FROM seven_signs_festival_pots", [], |r| r.get(0))
        .expect("query ssq_festival_pots_rows");

    snap
}

fn authentic_ssq_period(epoch_ms: i64) -> (i32, u8) {
    let mut state =
        SevenSignsCycleState::initial(epoch_ms, SSQ_PHASE_MINUTES, SSQ_CHANGE_HOUR_UTC);
    state.advance(epoch_ms, SSQ_PHASE_MINUTES, SSQ_CHANGE_HOUR_UTC);
    (state.cycle, state.period)
}

fn ssq_period_label(period: u8) -> &'static str {
    match period {
        0 => "Preparation",
        1 => "Competition",
        2 => "Results",
        _ => "SealValidation",
    }
}

fn world_spawn_boss_presence(world: &LoadedWorldData) -> (BTreeSet<i64>, BTreeSet<i64>) {
    let mut open_world = BTreeSet::new();
    let mut key_gated = BTreeSet::new();
    for area in &world.npc_spawns {
        for sp in &area.spawns {
            let sid = i64::from(sp.self_id);
            if OPEN_WORLD_GRAND_BOSS_IDS.contains(&sid) {
                open_world.insert(sid);
            }
            if KEY_GATED_COLD_GRAND_BOSS_IDS.contains(&sid)
                || ALLIANCE_GATED_GRAND_BOSS_IDS.contains(&sid)
            {
                key_gated.insert(sid);
            }
        }
    }
    (open_world, key_gated)
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn panic_with_failures(elapsed: Duration, failures: &[String]) -> ! {
    let mut msg = format!(
        "Layer 2 endgame soak oracle FAILED after {:.2}s ({} failure(s)):\n",
        elapsed.as_secs_f64(),
        failures.len()
    );
    for (i, f) in failures.iter().enumerate() {
        msg.push_str(&format!("  [{}] {f}\n", i + 1));
    }
    panic!("{msg}");
}

#[test]
fn layer2_endgame_soak_live_unseeded_and_reboot() {
    let total_start = Instant::now();
    let dir = TempDirGuard::new("endgame_soak");
    let db_path = dir.path.join("endgame_soak.sqlite");
    let data_dir = repo_root().join("data");
    let world = LoadedWorldData::load_from_dir(&data_dir).expect("load C4 world data");
    let (open_world_spawns, key_gated_spawns) = world_spawn_boss_presence(&world);
    let mut failures: Vec<String> = Vec::new();

    for id in OPEN_WORLD_GRAND_BOSS_IDS {
        if !open_world_spawns.contains(&id) {
            failures.push(format!(
                "(e) static world spawns missing open-world Grand Boss {id}"
            ));
        }
    }

    // --- Phase 1: Unseeded live accelerated soak (maxBots=200, 100x clock) ---
    let soak_start_epoch_ms = current_epoch_ms();
    let (start_ssq_cycle, start_ssq_period) = authentic_ssq_period(soak_start_epoch_ms);
    let mut saw_ssq_compete = start_ssq_period == SSQ_COMPETE;
    let mut saw_manor_config_open = is_manor_config_window_open(soak_start_epoch_ms)
        && !is_manor_lockout_window(soak_start_epoch_ms);
    let mut saw_manor_lockout = is_manor_lockout_window(soak_start_epoch_ms);

    println!(
        "[soak init] startEpochMs={soak_start_epoch_ms} ssq=({start_ssq_cycle}:{}:{}) manorConfigOpen={saw_manor_config_open} manorLockout={saw_manor_lockout} openWorldSpawns={open_world_spawns:?} keyGatedSpawns={key_gated_spawns:?}",
        start_ssq_period,
        ssq_period_label(start_ssq_period)
    );

    let mut srv1 = ServerGuard::spawn("soak_p1", &dir, &db_path, SOAK_INI, "100");
    let p1_start = Instant::now();
    let p1_deadline = p1_start + SOAK_MAX_DURATION;
    let mut next_log = p1_start;
    let mut events = ObservedEvents::default();
    let mut p1_perf = PerfSamples::default();
    let mut last_live = LiveState::default();
    let mut peak_owned_castles = 0usize;
    let mut peak_active_sieges = 0usize;
    let mut peak_registrations = 0usize;
    let mut peak_clans_lv4 = 0usize;
    let mut peak_afk_stores = 0usize;
    let mut seen_owner_transitions = 0usize;
    let mut last_owners: BTreeMap<i64, i64> = BTreeMap::new();
    let mut all_milestones_hit = false;
    let mut soak_last_virtual_ms = soak_start_epoch_ms;
    let mut ssq_compete_open_ms = 0i64;
    let mut manor_config_open_ms = 0i64;
    let mut prev_ssq_eligible = false;
    let mut prev_manor_eligible = false;

    fn advance_windows(
        live: &LiveState,
        soak_last_virtual_ms: &mut i64,
        saw_ssq_compete: &mut bool,
        ssq_compete_open_ms: &mut i64,
        prev_ssq_eligible: &mut bool,
        saw_manor_lockout: &mut bool,
        saw_manor_config_open: &mut bool,
        manor_config_open_ms: &mut i64,
        prev_manor_eligible: &mut bool,
        accrue_dwell: bool,
    ) {
        let prev_ms = *soak_last_virtual_ms;
        if live.generated_at_ms > *soak_last_virtual_ms {
            *soak_last_virtual_ms = live.generated_at_ms;
        }
        let dt_ms = soak_last_virtual_ms.saturating_sub(prev_ms);
        let (_, cur_ssq_period) = authentic_ssq_period(*soak_last_virtual_ms);
        let cur_ssq_eligible = cur_ssq_period == SSQ_COMPETE && live.total_bots >= 180;
        if cur_ssq_period == SSQ_COMPETE {
            *saw_ssq_compete = true;
        }
        // Only accrue dwell when both endpoints of the sampled interval were open and
        // eligible, so crossing a boundary during a sleep/stall never overcounts dwell.
        if accrue_dwell && *prev_ssq_eligible && cur_ssq_eligible {
            *ssq_compete_open_ms = ssq_compete_open_ms.saturating_add(dt_ms);
        }
        *prev_ssq_eligible = cur_ssq_eligible;

        let cur_lockout = is_manor_lockout_window(*soak_last_virtual_ms);
        let cur_config_open = is_manor_config_window_open(*soak_last_virtual_ms) && !cur_lockout;
        let cur_manor_eligible = cur_config_open && !live.castle_owners.is_empty();
        *saw_manor_lockout |= cur_lockout;
        *saw_manor_config_open |= cur_config_open;
        if accrue_dwell && *prev_manor_eligible && cur_manor_eligible {
            *manor_config_open_ms = manor_config_open_ms.saturating_add(dt_ms);
        }
        *prev_manor_eligible = cur_manor_eligible;
    }

    while Instant::now() < p1_deadline {
        p1_perf.record(srv1.pid, &db_path, srv1.observer_port);
        if let Some(live) = poll_live_state(srv1.observer_port, &mut events) {
            advance_windows(
                &live,
                &mut soak_last_virtual_ms,
                &mut saw_ssq_compete,
                &mut ssq_compete_open_ms,
                &mut prev_ssq_eligible,
                &mut saw_manor_lockout,
                &mut saw_manor_config_open,
                &mut manor_config_open_ms,
                &mut prev_manor_eligible,
                true,
            );

            if !live.grand_boss_in_cold_rb_list.is_empty() {
                failures.push(format!(
                    "(e) Grand Boss ID(s) collided into /observer/api/world/status raidBosses: {:?}",
                    live.grand_boss_in_cold_rb_list
                ));
            }
            for (&cid, &owner) in &live.castle_owners {
                if let Some(&prev) = last_owners.get(&cid)
                    && prev != owner
                {
                    seen_owner_transitions += 1;
                }
            }
            last_owners = live.castle_owners.clone();
            peak_owned_castles = peak_owned_castles.max(live.castle_owners.len());
            peak_active_sieges = peak_active_sieges.max(live.active_sieges);
            peak_registrations = peak_registrations.max(live.registrations_total);
            peak_clans_lv4 = peak_clans_lv4.max(live.clans_lv4_plus);
            peak_afk_stores = peak_afk_stores.max(live.afk_trade_stores);

            let economy_ok = events.economy_total() >= 1;
            let ssq_ok = ssq_compete_open_ms < MIN_OPEN_WINDOW_DWELL_MS || events.ssq_total() >= 1;
            let siege_rally_ok = events.siege_rally >= 1
                && (events.siege_capture >= 1 || events.siege_defend >= 1 || events.siege_no_capture >= 1);
            let manor_ok =
                manor_config_open_ms < MIN_OPEN_WINDOW_DWELL_MS || events.manor_configured >= 1;
            let epic_ok = events.epic_killed >= 1;
            let base_ok = live.total_bots >= 180
                && live.clans_lv2_plus >= 2
                && !live.war_pairs.is_empty()
                && peak_owned_castles >= 1
                && live.respawning_rbs >= 1
                && live.afk_trade_stores >= 1;
            let ready = p1_start.elapsed() >= SOAK_MIN_DURATION
                && base_ok
                && economy_ok
                && ssq_ok
                && siege_rally_ok
                && manor_ok
                && epic_ok;

            if Instant::now() >= next_log || ready {
                println!(
                    "[soak {:>5.1}s] bots={} lv(avg={:.1},max={}) parties={} clans={}(lv2+={},lv4+={}) wars={} castlesOwned={} activeSieges={} rally={} cap={} def={} econ={} ssq={} manor={} epic={} respRB={} afk={} rss={:.1}MiB wal={:.2}MiB p95={:.2}ms",
                    p1_start.elapsed().as_secs_f64(),
                    live.total_bots,
                    live.avg_bot_level,
                    live.max_bot_level,
                    live.parties,
                    live.clans_total,
                    live.clans_lv2_plus,
                    live.clans_lv4_plus,
                    live.war_pairs.len(),
                    live.castle_owners.len(),
                    live.active_sieges,
                    events.siege_rally,
                    events.siege_capture,
                    events.siege_defend,
                    events.economy_total(),
                    events.ssq_total(),
                    events.manor_configured,
                    events.epic_events,
                    live.respawning_rbs,
                    live.afk_trade_stores,
                    mib(p1_perf.peak_rss_bytes()),
                    mib(p1_perf.peak_wal_bytes()),
                    p1_perf.last_tick_p95_ms
                );
                next_log = Instant::now() + Duration::from_secs(15);
            }
            last_live = live;
            if ready {
                all_milestones_hit = true;
                break;
            }
        }
        std::thread::sleep(POLL_INTERVAL);
    }

    if !all_milestones_hit {
        println!(
            "[soak stop] reached max duration {:?} (virtualEndMs={soak_last_virtual_ms})",
            p1_start.elapsed()
        );
    }
    std::thread::sleep(PERSIST_GRACE);
    p1_perf.record(srv1.pid, &db_path, srv1.observer_port);
    if let Some(live) = poll_live_state(srv1.observer_port, &mut events) {
        // Do not attribute the 3s (300s virtual at 100x) PERSIST_GRACE sleep to open-window dwell.
        advance_windows(
            &live,
            &mut soak_last_virtual_ms,
            &mut saw_ssq_compete,
            &mut ssq_compete_open_ms,
            &mut prev_ssq_eligible,
            &mut saw_manor_lockout,
            &mut saw_manor_config_open,
            &mut manor_config_open_ms,
            &mut prev_manor_eligible,
            false,
        );
        peak_owned_castles = peak_owned_castles.max(live.castle_owners.len());
        peak_afk_stores = peak_afk_stores.max(live.afk_trade_stores);
        last_live = live;
    }

    let (p1_code, p1_timeout, p1_stderr) = srv1.stop_clean();
    let p1_cold_stderr = check_stderr_hygiene("Phase 1", p1_code, p1_timeout, &p1_stderr, &mut failures);
    check_sqlite_integrity_ro("Phase 1", &db_path, &mut failures);
    let schemas = verify_table_schemas_ro(&db_path, &mut failures);
    let ssq_tables = list_domain_tables_ro(&db_path, "seven_signs%");
    let manor_tables = list_domain_tables_ro(&db_path, "%manor%");
    let p1_db = read_db_snapshot(&db_path, &world);

    let (end_ssq_cycle, end_ssq_period) = authentic_ssq_period(soak_last_virtual_ms);
    let end_manor_lockout = is_manor_lockout_window(soak_last_virtual_ms);
    let end_manor_config_open =
        is_manor_config_window_open(soak_last_virtual_ms) && !end_manor_lockout;

    println!("\n=== Phase 1 Live Soak Summary ===");
    println!(
        "duration={:.2}s samples={} apiFailures={} virtualSpanMs={} ({} -> {})",
        p1_start.elapsed().as_secs_f64(),
        p1_perf.samples,
        p1_perf.api_failures,
        soak_last_virtual_ms.saturating_sub(soak_start_epoch_ms),
        soak_start_epoch_ms,
        soak_last_virtual_ms
    );
    println!(
        "perf: peakProcRss={:.2}MiB peakApiRss={:.2}MiB peakFileWal={:.2}MiB peakApiWal={:.2}MiB finalDb={:.2}MiB finalWal={:.2}MiB tickAvg={:.2}ms tickP95(last={:.2},med={:.2},peak={:.2})ms tickMax={:.2}ms botsP95Peak={:.2}ms sqliteP95Peak={:.2}ms slowTicks={}",
        mib(p1_perf.peak_proc_rss_bytes),
        mib(p1_perf.peak_api_rss_bytes),
        mib(p1_perf.peak_file_wal_bytes),
        mib(p1_perf.peak_api_wal_bytes),
        mib(p1_perf.last_db_bytes),
        mib(p1_perf.last_wal_bytes),
        p1_perf.last_tick_avg_ms,
        p1_perf.last_tick_p95_ms,
        p1_perf.median_tick_p95_ms(),
        p1_perf.peak_tick_p95_ms,
        p1_perf.peak_tick_max_ms,
        p1_perf.peak_bots_p95_ms,
        p1_perf.peak_sqlite_p95_ms,
        p1_perf.last_slow_ticks
    );
    println!("coldStderrCounts={p1_cold_stderr:?}");
    println!("schemaTablesVerified={} ssqTables={ssq_tables:?} manorTables={manor_tables:?}", schemas.len());
    println!("eventsByType={:?}", events.by_type);
    println!(
        "(a) economy: events={} channels={:?} samples={:?} dbNonStarterEquipped={} (distinctIds={}) botItems={} botEnchanted={}",
        events.economy_total(),
        events.economy_by_channel,
        events.economy_samples,
        p1_db.bot_non_starter_equipped_items,
        p1_db.bot_non_starter_distinct_ids,
        p1_db.bot_item_rows,
        p1_db.bot_enchanted_items.len()
    );
    println!(
        "(b) seven_signs: start=({start_ssq_cycle}:{}:{}) end=({end_ssq_cycle}:{}:{}) sawCompete={saw_ssq_compete} events={} (reg={}, contrib={}) samples={:?} dbCert={} dbScores={} dbPrizes={} dbPots={} botSealStones={} botAncientAdena={}",
        start_ssq_period,
        ssq_period_label(start_ssq_period),
        end_ssq_period,
        ssq_period_label(end_ssq_period),
        events.ssq_total(),
        events.ssq_registered,
        events.ssq_contributed,
        events.ssq_samples,
        p1_db.ssq_certificates_rows,
        p1_db.ssq_festival_scores_rows,
        p1_db.ssq_festival_prizes_rows,
        p1_db.ssq_festival_pots_rows,
        p1_db.bot_seal_stone_total,
        p1_db.bot_ancient_adena_total
    );
    println!(
        "(c) manor: sawConfigOpen={saw_manor_config_open} openDwellMs={manor_config_open_ms} sawLockout={saw_manor_lockout} endConfigOpen={end_manor_config_open} endLockout={end_manor_lockout} configEvents={} samples={:?} dbState={} (approved={}) prod(p0={},p1={}) procure(p0={},p1={})",
        events.manor_configured,
        events.manor_samples,
        p1_db.manor_state_rows,
        p1_db.manor_state_approved,
        p1_db.manor_prod_period0,
        p1_db.manor_prod_period1,
        p1_db.manor_procure_period0,
        p1_db.manor_procure_period1
    );
    println!(
        "(d) siege: peakOwned={peak_owned_castles} peakActive={peak_active_sieges} peakRegs={peak_registrations} peakClansLv4={peak_clans_lv4} ownerTransitions={seen_owner_transitions} attack={} rally={} capture={} defend={} noCapture={} rallySamples={:?} dbOwners={:?}",
        events.siege_attack,
        events.siege_rally,
        events.siege_capture,
        events.siege_defend,
        events.siege_no_capture,
        events.siege_rally_samples,
        p1_db.castle_owners
    );
    println!(
        "(e) epics: openWorldSpawns={open_world_spawns:?} keyGatedSpawns={key_gated_spawns:?} epicEvents={} (started={}, killed={}) samples={:?} dbOpenWorldGB={:?} dbKeyGatedColdGB={:?} dbAllianceGatedGB={:?} dbColdRbs={}",
        events.epic_events,
        events.epic_started,
        events.epic_killed,
        events.epic_samples,
        p1_db.open_world_gb_respawns,
        p1_db.key_gated_cold_gb_respawns,
        p1_db.alliance_gated_gb_rows,
        p1_db.raid_boss_respawns.len()
    );
    println!(
        "(base) bots={} maxBotLv={} clans={}(lv2+={},lv4+={}) wars={} cwhRows={} cwhAdena={} cwhDupAdena={} chOpen={} chOwnedByBot={} chBids={} pvpChars={} afkStores={} liveEventsRecorded={}",
        p1_db.bot_count,
        p1_db.max_bot_level,
        p1_db.clan_count,
        p1_db.clan_lv2_plus,
        p1_db.clan_lv4_plus,
        p1_db.clan_war_pairs.len(),
        p1_db.cwh_bot_rows,
        p1_db.cwh_bot_adena,
        p1_db.cwh_dup_adena_stacks,
        p1_db.ch_open_count,
        p1_db.ch_owned_by_bot,
        p1_db.ch_bot_bids,
        p1_db.bot_pvp_chars.len(),
        last_live.afk_trade_stores,
        last_live.events_recorded
    );

    // --- Evaluate Phase 1 subsystem assertions (collect all failures) ---
    if p1_perf.peak_rss_bytes() == 0 || p1_perf.peak_rss_bytes() >= MAX_VM_RSS_BYTES {
        failures.push(format!(
            "(f) Phase 1 peak VmRSS {:.2} MiB out of bounds (expected 0 < rss < 1536 MiB)",
            mib(p1_perf.peak_rss_bytes())
        ));
    }
    if p1_perf.peak_wal_bytes() > MAX_WAL_BYTES {
        failures.push(format!(
            "(f) Phase 1 peak WAL {:.2} MiB exceeded 256 MiB bound",
            mib(p1_perf.peak_wal_bytes())
        ));
    }
    if p1_perf.tick_p95_samples_ms.is_empty() {
        failures.push("(f) Phase 1 captured 0 /observer/api/perf tick_total.p95_ms samples".to_string());
    }
    if p1_perf.api_failures > 2 || p1_perf.api_failures.saturating_mul(20) > p1_perf.samples {
        failures.push(format!(
            "(f) Phase 1 /observer/api/perf had too many failures ({}/{})",
            p1_perf.api_failures, p1_perf.samples
        ));
    }
    if p1_db.cwh_dup_adena_stacks > 0 {
        failures.push(format!(
            "(f) Phase 1 clan_warehouse_items has {} duplicate Adena stacks",
            p1_db.cwh_dup_adena_stacks
        ));
    }
    if p1_db.bot_count < 180 {
        failures.push(format!(
            "(base) expected >=180 persisted bots after soak, got {}",
            p1_db.bot_count
        ));
    }
    if p1_db.clan_lv2_plus < 2 {
        failures.push(format!(
            "(base) expected >=2 clans at lv2+, got {}",
            p1_db.clan_lv2_plus
        ));
    }
    if p1_db.clan_war_pairs.is_empty() {
        failures.push("(base) expected >=1 active clan war pair".to_string());
    }
    if last_live.respawning_rbs == 0 && p1_db.raid_boss_respawns.is_empty() {
        failures.push("(base) expected >=1 cold raid boss kill/respawn".to_string());
    }
    if peak_afk_stores == 0 {
        failures.push("(base) expected >=1 AFK merchant store during soak".to_string());
    }

    if events.economy_total() == 0 {
        failures.push(format!(
            "(a) economy: 0 live 'economy' events observed during {:.1}s soak (maxBotLv={}, botItems={}, nonStarterEquipped={})",
            p1_start.elapsed().as_secs_f64(),
            p1_db.max_bot_level,
            p1_db.bot_item_rows,
            p1_db.bot_non_starter_equipped_items
        ));
    }
    if p1_db.bot_item_rows == 0 || p1_db.bot_non_starter_equipped_items == 0 {
        failures.push(format!(
            "(a) economy: expected persisted upgraded items in SQLite, got botItems={} nonStarterEquipped={}",
            p1_db.bot_item_rows, p1_db.bot_non_starter_equipped_items
        ));
    }

    if !events.ssq_out_of_window.is_empty() {
        failures.push(format!(
            "(b) seven_signs: {} bot event(s) had createdAt outside Competition period: {:?}",
            events.ssq_out_of_window.len(),
            &events.ssq_out_of_window[..events.ssq_out_of_window.len().min(3)]
        ));
    }
    if ssq_compete_open_ms >= MIN_OPEN_WINDOW_DWELL_MS && events.ssq_total() == 0 {
        failures.push(format!(
            "(b) seven_signs: eligible Competition window remained open for {}ms (>= {}ms) with botParticipation=true, but 0 'seven_signs' events fired (maxBotLv={}, botSealStones={})",
            ssq_compete_open_ms,
            MIN_OPEN_WINDOW_DWELL_MS,
            p1_db.max_bot_level,
            p1_db.bot_seal_stone_total
        ));
    }

    if !events.manor_out_of_window.is_empty() {
        failures.push(format!(
            "(c) manor: {} castle config event(s) had createdAt outside UTC manor config window: {:?}",
            events.manor_out_of_window.len(),
            &events.manor_out_of_window[..events.manor_out_of_window.len().min(3)]
        ));
    }
    if manor_config_open_ms >= MIN_OPEN_WINDOW_DWELL_MS && events.manor_configured == 0 {
        failures.push(format!(
            "(c) manor: UTC config window remained open with owned castle(s) for {}ms (>= {}ms), but 0 'manor' config events fired",
            manor_config_open_ms, MIN_OPEN_WINDOW_DWELL_MS
        ));
    }
    if events.manor_configured > 0
        && (p1_db.manor_state_approved == 0
            || (p1_db.manor_prod_period1 == 0 && p1_db.manor_procure_period1 == 0))
    {
        failures.push(format!(
            "(c) manor: {} config event(s) emitted but DB lacks approved period-1 state (approved={}, prodP1={}, procureP1={})",
            events.manor_configured,
            p1_db.manor_state_approved,
            p1_db.manor_prod_period1,
            p1_db.manor_procure_period1
        ));
    }

    if p1_db.castle_owners.is_empty() {
        failures.push("(d) siege: 0 castles captured/owned during soak".to_string());
    }
    if events.siege_rally == 0
        || (events.siege_capture == 0 && events.siege_defend == 0 && events.siege_no_capture == 0)
    {
        failures.push(format!(
            "(d) siege: missing defender rally or battle resolution (peakOwned={peak_owned_castles}, peakActive={peak_active_sieges}, peakClansLv4={peak_clans_lv4}, attacks={}, rally={}, captures={}, defends={}, noCapture={})",
            events.siege_attack,
            events.siege_rally,
            events.siege_capture,
            events.siege_defend,
            events.siege_no_capture
        ));
    }

    if !p1_db.alliance_gated_gb_rows.is_empty() {
        failures.push(format!(
            "(e) alliance-gated Grand Boss ID(s) mutated into raid_boss_state: {:?}",
            p1_db.alliance_gated_gb_rows
        ));
    }
    if events.epic_killed == 0 || p1_db.open_world_gb_respawns.is_empty() {
        failures.push(format!(
            "(e) epics: require >=1 live Grand Boss kill and persisted raid_boss_state row during {:.1}s soak, got events={} started={} killed={} dbOpenWorldGB={:?} (openWorldSpawns={open_world_spawns:?})",
            p1_start.elapsed().as_secs_f64(),
            events.epic_events,
            events.epic_started,
            events.epic_killed,
            p1_db.open_world_gb_respawns
        ));
    }
    for (label, respawns) in [
        ("open-world", &p1_db.open_world_gb_respawns),
        ("key-gated cold", &p1_db.key_gated_cold_gb_respawns),
    ] {
        for (&boss_id, &respawn_at) in respawns {
            let Some((base_h, var_h)) = grand_boss_respawn_hours(boss_id as u32) else {
                failures.push(format!(
                    "(e) {label} Grand Boss {boss_id} missing respawn schedule metadata"
                ));
                continue;
            };
            let min_respawn =
                soak_start_epoch_ms + i64::from(base_h.saturating_sub(var_h)) * 3_600_000;
            let max_respawn =
                soak_last_virtual_ms + i64::from(base_h.saturating_add(var_h) + 1) * 3_600_000;
            if respawn_at < min_respawn || respawn_at > max_respawn {
                failures.push(format!(
                    "(e) {label} Grand Boss {boss_id} respawn_at_ms={respawn_at} out of C4 bounds [{min_respawn}, {max_respawn}]"
                ));
            }
        }
    }

    // --- Phase 2: Clean reboot at 1x real time against the exact same SQLite DB ---
    let mut srv2 = ServerGuard::spawn("soak_p2_reboot", &dir, &db_path, SOAK_INI, "1");
    let boot_deadline = Instant::now() + READY_TIMEOUT;
    let mut p2_perf = PerfSamples::default();
    let mut p2_events = ObservedEvents::default();
    let mut p2_boot_live: Option<LiveState> = None;
    let mut p2_last_live: Option<LiveState> = None;
    while Instant::now() < boot_deadline {
        if let Some(live) = poll_live_state(srv2.observer_port, &mut p2_events)
            && live.native_runtime
        {
            let hydrated = live.total_bots >= p1_db.bot_count.max(0) as u64
                && live.clans_total >= p1_db.clan_count.max(0) as usize;
            p2_last_live = Some(live);
            if hydrated {
                p2_boot_live = p2_last_live.clone();
                break;
            }
        }
        std::thread::sleep(REBOOT_POLL_INTERVAL);
    }
    let Some(p2_boot_live) = p2_boot_live else {
        failures.push(format!(
            "(f) Phase 2 reboot: failed to hydrate bots>={} clans>={} (last={p2_last_live:?})",
            p1_db.bot_count, p1_db.clan_count
        ));
        let (p2_code, p2_timeout, p2_stderr) = srv2.stop_clean();
        let _ = check_stderr_hygiene("Phase 2", p2_code, p2_timeout, &p2_stderr, &mut failures);
        panic_with_failures(total_start.elapsed(), &failures);
    };
    p2_perf.record(srv2.pid, &db_path, srv2.observer_port);
    std::thread::sleep(REBOOT_SETTLE);
    p2_perf.record(srv2.pid, &db_path, srv2.observer_port);

    let (p2_code, p2_timeout, p2_stderr) = srv2.stop_clean();
    let p2_cold_stderr = check_stderr_hygiene("Phase 2", p2_code, p2_timeout, &p2_stderr, &mut failures);
    check_sqlite_integrity_ro("Phase 2", &db_path, &mut failures);
    let p2_db = read_db_snapshot(&db_path, &world);

    println!("\n=== Phase 2 Reboot Persistence Diff ===");
    println!(
        "perf: peakRss={:.2}MiB peakWal={:.2}MiB finalDb={:.2}MiB tickP95={:.2}ms coldStderrCounts={p2_cold_stderr:?}",
        mib(p2_perf.peak_rss_bytes()),
        mib(p2_perf.peak_wal_bytes()),
        mib(p2_perf.last_db_bytes),
        p2_perf.last_tick_p95_ms
    );
    println!(
        "bots: {} -> {} (liveBoot={}), clans: {} -> {}, lv2+: {} -> {}, lv4+: {} -> {}",
        p1_db.bot_count,
        p2_db.bot_count,
        p2_boot_live.total_bots,
        p1_db.clan_count,
        p2_db.clan_count,
        p1_db.clan_lv2_plus,
        p2_db.clan_lv2_plus,
        p1_db.clan_lv4_plus,
        p2_db.clan_lv4_plus
    );
    println!(
        "castleOwners: {} -> {}, wars: {} -> {}, coldRbs: {} -> {}, openWorldGB: {} -> {}, keyGatedColdGB: {} -> {}, allianceGatedGB: {} -> {}",
        p1_db.castle_owners.len(),
        p2_db.castle_owners.len(),
        p1_db.clan_war_pairs.len(),
        p2_db.clan_war_pairs.len(),
        p1_db.raid_boss_respawns.len(),
        p2_db.raid_boss_respawns.len(),
        p1_db.open_world_gb_respawns.len(),
        p2_db.open_world_gb_respawns.len(),
        p1_db.key_gated_cold_gb_respawns.len(),
        p2_db.key_gated_cold_gb_respawns.len(),
        p1_db.alliance_gated_gb_rows.len(),
        p2_db.alliance_gated_gb_rows.len()
    );
    println!(
        "items: {} -> {}, nonStarterEq: {} -> {}, enchanted: {} -> {}, pvpChars: {} -> {}, sealStones: {} -> {}, ancientAdena: {} -> {}",
        p1_db.bot_item_rows,
        p2_db.bot_item_rows,
        p1_db.bot_non_starter_equipped_items,
        p2_db.bot_non_starter_equipped_items,
        p1_db.bot_enchanted_items.len(),
        p2_db.bot_enchanted_items.len(),
        p1_db.bot_pvp_chars.len(),
        p2_db.bot_pvp_chars.len(),
        p1_db.bot_seal_stone_total,
        p2_db.bot_seal_stone_total,
        p1_db.bot_ancient_adena_total,
        p2_db.bot_ancient_adena_total
    );
    println!(
        "cwh: rows {} -> {}, adena {} -> {}, dupAdena {} -> {}, chBids: {} -> {}, chOwnedBot: {} -> {}",
        p1_db.cwh_bot_rows,
        p2_db.cwh_bot_rows,
        p1_db.cwh_bot_adena,
        p2_db.cwh_bot_adena,
        p1_db.cwh_dup_adena_stacks,
        p2_db.cwh_dup_adena_stacks,
        p1_db.ch_bot_bids,
        p2_db.ch_bot_bids,
        p1_db.ch_owned_by_bot,
        p2_db.ch_owned_by_bot
    );
    println!(
        "manor: state {} -> {}, approved {} -> {}, prod(p0/p1) {}/{} -> {}/{}, procure(p0/p1) {}/{} -> {}/{}",
        p1_db.manor_state_rows,
        p2_db.manor_state_rows,
        p1_db.manor_state_approved,
        p2_db.manor_state_approved,
        p1_db.manor_prod_period0,
        p1_db.manor_prod_period1,
        p2_db.manor_prod_period0,
        p2_db.manor_prod_period1,
        p1_db.manor_procure_period0,
        p1_db.manor_procure_period1,
        p2_db.manor_procure_period0,
        p2_db.manor_procure_period1
    );
    println!(
        "ssqDb: cert {} -> {}, scores {} -> {}, prizes {} -> {}, pots {} -> {}",
        p1_db.ssq_certificates_rows,
        p2_db.ssq_certificates_rows,
        p1_db.ssq_festival_scores_rows,
        p2_db.ssq_festival_scores_rows,
        p1_db.ssq_festival_prizes_rows,
        p2_db.ssq_festival_prizes_rows,
        p1_db.ssq_festival_pots_rows,
        p2_db.ssq_festival_pots_rows
    );

    if p2_perf.peak_rss_bytes() == 0 || p2_perf.peak_rss_bytes() >= MAX_VM_RSS_BYTES {
        failures.push(format!(
            "(f) Phase 2 peak VmRSS {:.2} MiB out of bounds (expected 0 < rss < 1536 MiB)",
            mib(p2_perf.peak_rss_bytes())
        ));
    }
    if p2_perf.peak_wal_bytes() > MAX_WAL_BYTES {
        failures.push(format!(
            "(f) Phase 2 peak WAL {:.2} MiB exceeded 256 MiB bound",
            mib(p2_perf.peak_wal_bytes())
        ));
    }
    if !p1_db.bot_ids.is_subset(&p2_db.bot_ids) {
        failures.push("(f) reboot lost committed bot IDs".to_string());
    }
    if p2_db.clan_count < p1_db.clan_count
        || p2_db.clan_lv2_plus < p1_db.clan_lv2_plus
        || p2_db.clan_lv4_plus < p1_db.clan_lv4_plus
    {
        failures.push(format!(
            "(f) reboot lost clans (total {} -> {}, lv2+ {} -> {}, lv4+ {} -> {})",
            p1_db.clan_count,
            p2_db.clan_count,
            p1_db.clan_lv2_plus,
            p2_db.clan_lv2_plus,
            p1_db.clan_lv4_plus,
            p2_db.clan_lv4_plus
        ));
    }
    if p2_db.castle_owners != p1_db.castle_owners {
        failures.push(format!(
            "(f) reboot castle_owners mismatch ({:?} -> {:?})",
            p1_db.castle_owners, p2_db.castle_owners
        ));
    }
    if !p1_db.clan_war_pairs.is_subset(&p2_db.clan_war_pairs) {
        failures.push(format!(
            "(f) reboot lost clan_wars ({} -> {})",
            p1_db.clan_war_pairs.len(),
            p2_db.clan_war_pairs.len()
        ));
    }
    if p2_db.bot_item_rows < p1_db.bot_item_rows
        || p2_db.bot_non_starter_equipped_items < p1_db.bot_non_starter_equipped_items
        || p2_db.bot_non_starter_equipped_items == 0
    {
        failures.push(format!(
            "(f) reboot regressed bot items (rows {} -> {}, nonStarterEq {} -> {})",
            p1_db.bot_item_rows,
            p2_db.bot_item_rows,
            p1_db.bot_non_starter_equipped_items,
            p2_db.bot_non_starter_equipped_items
        ));
    }
    if p2_db.bot_seal_stone_total < p1_db.bot_seal_stone_total
        || p2_db.bot_ancient_adena_total < p1_db.bot_ancient_adena_total
    {
        failures.push(format!(
            "(f) reboot regressed SSQ currency (sealStones {} -> {}, ancientAdena {} -> {})",
            p1_db.bot_seal_stone_total,
            p2_db.bot_seal_stone_total,
            p1_db.bot_ancient_adena_total,
            p2_db.bot_ancient_adena_total
        ));
    }
    if p2_db.manor_state_approved < p1_db.manor_state_approved
        || p2_db.manor_prod_period1 < p1_db.manor_prod_period1
        || p2_db.manor_procure_period1 < p1_db.manor_procure_period1
    {
        failures.push(format!(
            "(f) reboot regressed manor state (approved {} -> {}, prodP1 {} -> {}, procureP1 {} -> {})",
            p1_db.manor_state_approved,
            p2_db.manor_state_approved,
            p1_db.manor_prod_period1,
            p2_db.manor_prod_period1,
            p1_db.manor_procure_period1,
            p2_db.manor_procure_period1
        ));
    }
    if p2_db.cwh_bot_rows < p1_db.cwh_bot_rows
        || (p1_db.cwh_bot_rows > 0 && p2_db.cwh_bot_adena != p1_db.cwh_bot_adena)
    {
        failures.push(format!(
            "(f) reboot regressed CWH (rows {} -> {}, adena {} -> {})",
            p1_db.cwh_bot_rows, p2_db.cwh_bot_rows, p1_db.cwh_bot_adena, p2_db.cwh_bot_adena
        ));
    }
    if p2_db.ch_bot_bids < p1_db.ch_bot_bids || p2_db.ch_owned_by_bot < p1_db.ch_owned_by_bot {
        failures.push(format!(
            "(f) reboot regressed clan hall state (bids {} -> {}, owned {} -> {})",
            p1_db.ch_bot_bids, p2_db.ch_bot_bids, p1_db.ch_owned_by_bot, p2_db.ch_owned_by_bot
        ));
    }
    for (&boss_id, &respawn_at) in &p1_db.raid_boss_respawns {
        if respawn_at > p2_boot_live.generated_at_ms
            && p2_db.raid_boss_respawns.get(&boss_id) != Some(&respawn_at)
        {
            failures.push(format!(
                "(f) reboot cold RB {boss_id} respawn_at mismatch ({respawn_at} -> {:?})",
                p2_db.raid_boss_respawns.get(&boss_id)
            ));
        }
    }
    if p2_db.open_world_gb_respawns.is_empty() {
        failures.push("(f) reboot has 0 persisted open-world Grand Boss respawn rows".to_string());
    }
    for (&boss_id, &respawn_at) in &p1_db.open_world_gb_respawns {
        if respawn_at > p2_boot_live.generated_at_ms
            && p2_db.open_world_gb_respawns.get(&boss_id) != Some(&respawn_at)
        {
            failures.push(format!(
                "(f) reboot open-world Grand Boss {boss_id} respawn_at mismatch ({respawn_at} -> {:?})",
                p2_db.open_world_gb_respawns.get(&boss_id)
            ));
        }
    }
    for (&boss_id, &respawn_at) in &p1_db.key_gated_cold_gb_respawns {
        if respawn_at > p2_boot_live.generated_at_ms
            && p2_db.key_gated_cold_gb_respawns.get(&boss_id) != Some(&respawn_at)
        {
            failures.push(format!(
                "(f) reboot key-gated cold Grand Boss {boss_id} respawn_at mismatch ({respawn_at} -> {:?})",
                p2_db.key_gated_cold_gb_respawns.get(&boss_id)
            ));
        }
    }
    if !p2_db.alliance_gated_gb_rows.is_empty() {
        failures.push(format!(
            "(e)/(f) post-reboot alliance-gated Grand Boss ID(s) appeared in raid_boss_state: {:?}",
            p2_db.alliance_gated_gb_rows
        ));
    }
    for (&item_id, &enc) in &p1_db.bot_enchanted_items {
        if p2_db.bot_enchanted_items.get(&item_id).copied().unwrap_or(0) < enc {
            failures.push(format!(
                "(f) reboot bot item {item_id} enchant regressed ({enc} -> {:?})",
                p2_db.bot_enchanted_items.get(&item_id)
            ));
        }
    }
    for (&char_id, &pvp) in &p1_db.bot_pvp_chars {
        if p2_db.bot_pvp_chars.get(&char_id).copied().unwrap_or(0) < pvp {
            failures.push(format!(
                "(f) reboot bot {char_id} pvp regressed ({pvp} -> {:?})",
                p2_db.bot_pvp_chars.get(&char_id)
            ));
        }
    }
    if p2_db.cwh_dup_adena_stacks > 0 {
        failures.push(format!(
            "(f) reboot introduced {} duplicate CWH Adena stack(s)",
            p2_db.cwh_dup_adena_stacks
        ));
    }

    if !failures.is_empty() {
        panic_with_failures(total_start.elapsed(), &failures);
    }
    println!(
        "\nPASS layer2_endgame_soak_live_unseeded_and_reboot in {:.2}s",
        total_start.elapsed().as_secs_f64()
    );
}
