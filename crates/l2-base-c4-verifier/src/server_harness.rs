//! Reusable isolated zero-bot `l2-server` harness for live TCP verification and perf probes.

use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use crate::checker::{current_env_map, resolve_default_tmp_base_from};

/// Validated external AuthServer + GameServer endpoint pair used to point live TCP
/// suites at an already-running server or MITM wire proxy without spawning `l2-server`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalEndpoints {
    pub auth_host: String,
    pub auth_port: u16,
    pub game_host: String,
    pub game_port: u16,
    pub db_path: Option<PathBuf>,
}

/// Parses and validates a `<host>:<port>` endpoint string (IPv4, bracketed IPv6 `[::1]:2106`,
/// or hostname like `localhost:2106`) with a non-zero port (`1..=65535`).
pub fn parse_host_port(raw: &str, flag_name: &str) -> Result<(String, u16), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("Empty endpoint for {flag_name} (expected <host:port>)"));
    }
    let (host, port_str) = if let Some(rest) = trimmed.strip_prefix('[') {
        let Some((h, after)) = rest.split_once("]:") else {
            return Err(format!(
                "Invalid IPv6 endpoint '{trimmed}' for {flag_name} (expected [host]:port)"
            ));
        };
        let h_trimmed = h.trim();
        if h_trimmed.parse::<std::net::Ipv6Addr>().is_err() {
            return Err(format!(
                "Invalid IPv6 address '[{h_trimmed}]' for {flag_name}"
            ));
        }
        (h_trimmed, after.trim())
    } else {
        let Some((h, p)) = trimmed.rsplit_once(':') else {
            return Err(format!(
                "Invalid endpoint '{trimmed}' for {flag_name} (expected <host:port>)"
            ));
        };
        if h.contains(':') {
            return Err(format!(
                "Invalid endpoint '{trimmed}' for {flag_name} (wrap IPv6 addresses in brackets: [addr]:port)"
            ));
        }
        (h.trim(), p.trim())
    };
    if host.is_empty() || host.chars().any(char::is_whitespace) {
        return Err(format!(
            "Invalid host in '{trimmed}' for {flag_name} (expected <host:port>)"
        ));
    }
    let port = port_str.parse::<u16>().map_err(|_| {
        format!("Invalid port '{port_str}' for {flag_name} (expected 1..=65535)")
    })?;
    if port == 0 {
        return Err(format!(
            "Invalid port 0 for {flag_name} (expected 1..=65535)"
        ));
    }
    Ok((host.to_string(), port))
}

impl ExternalEndpoints {
    pub fn parse(auth_raw: &str, game_raw: &str) -> Result<Self, String> {
        let (auth_host, auth_port) = parse_host_port(auth_raw, "--external-auth-addr")?;
        let (game_host, game_port) = parse_host_port(game_raw, "--external-game-addr")?;
        Ok(Self {
            auth_host,
            auth_port,
            game_host,
            game_port,
            db_path: None,
        })
    }

    pub fn with_db_path(mut self, db_path: Option<PathBuf>) -> Self {
        self.db_path = db_path;
        self
    }

    pub fn auth_addr_string(&self) -> String {
        if self.auth_host.contains(':') {
            format!("[{}]:{}", self.auth_host, self.auth_port)
        } else {
            format!("{}:{}", self.auth_host, self.auth_port)
        }
    }

    pub fn game_addr_string(&self) -> String {
        if self.game_host.contains(':') {
            format!("[{}]:{}", self.game_host, self.game_port)
        } else {
            format!("{}:{}", self.game_host, self.game_port)
        }
    }
}

static EXTERNAL_ENDPOINTS_OVERRIDE: OnceLock<Mutex<Option<ExternalEndpoints>>> = OnceLock::new();

fn external_override_slot() -> &'static Mutex<Option<ExternalEndpoints>> {
    EXTERNAL_ENDPOINTS_OVERRIDE.get_or_init(|| Mutex::new(None))
}

/// Returns the active scoped external endpoint override, if any.
pub fn active_external_endpoints() -> Option<ExternalEndpoints> {
    external_override_slot()
        .lock()
        .ok()
        .and_then(|g| g.clone())
}

/// RAII guard installing an external endpoint override for the duration of a smoke/oracle run.
pub struct ScopedExternalEndpointsGuard {
    prev: Option<ExternalEndpoints>,
}

impl ScopedExternalEndpointsGuard {
    pub fn enter(endpoints: ExternalEndpoints) -> Self {
        let mut slot = external_override_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev = slot.replace(endpoints);
        Self { prev }
    }
}

impl Drop for ScopedExternalEndpointsGuard {
    fn drop(&mut self) {
        let mut slot = external_override_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *slot = self.prev.take();
    }
}

const MAX_LOG_TAIL_BYTES: usize = 128 * 1024;
const LOG_ERROR_TAIL_BYTES: usize = 2000;
static TMP_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

/// Readiness payload emitted by `l2-server --ready-file <path>`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadyFilePayload {
    auth_port: Option<u16>,
    game_port: Option<u16>,
    observer_port: Option<u16>,
    #[serde(default)]
    pid: Option<u64>,
}

/// Minimal base-game (0 bots) INI configuration matching `scripts/verify-base-c4.mjs`.
pub fn base_game_ini_content() -> &'static str {
    "[WorldObserver]\n\
enabled = true\n\
hostname = 127.0.0.1\n\
port = 0\n\
\n\
[BotPopulation]\n\
enabled = false\n\
backgroundResolverEnabled = false\n\
backgroundPartyEnabled = false\n\
opportunisticRaidsEnabled = false\n\
starterBotsPerRace = 0\n\
maxPlayingPopulation = 0\n\
maxBots = 0\n\
generatedColdBatchSize = 0\n\
activationRadius = 0\n\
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

#[derive(Default)]
struct LogState {
    tail: String,
    saw_bots_disabled_ready: bool,
    first_error_line: Option<String>,
}

fn line_has_log_error(line: &str) -> bool {
    for needle in [
        "l2-server: failed",
        "l2-server: shutdown failed",
        "l2-server: world observer failed",
        "l2-server: observer server failed",
        "panicked",
    ] {
        if line.contains(needle) {
            return true;
        }
    }
    line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|tok| tok == "ERROR" || tok == "FATAL")
}

fn inspect_log_line(state: &mut LogState, line: &str) {
    if line.contains("l2-server ready: ") && line.contains("bots=disabled") {
        state.saw_bots_disabled_ready = true;
    }
    if state.first_error_line.is_none() && line_has_log_error(line) {
        let truncated = if line.len() > 400 {
            let mut end = 400;
            while end > 0 && !line.is_char_boundary(end) {
                end -= 1;
            }
            &line[..end]
        } else {
            line
        };
        state.first_error_line = Some(truncated.to_string());
    }
}

fn record_complete_line(buf: &Arc<Mutex<LogState>>, raw_line: &[u8]) {
    let decoded = String::from_utf8_lossy(raw_line);
    let line = decoded.trim_end_matches(&['\r', '\n'][..]);
    let Ok(mut guard) = buf.lock() else {
        return;
    };
    inspect_log_line(&mut guard, line);
}

fn append_capped_log(buf: &Arc<Mutex<LogState>>, bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);
    let Ok(mut guard) = buf.lock() else {
        return;
    };
    guard.tail.push_str(&text);
    if guard.tail.len() > MAX_LOG_TAIL_BYTES {
        let mut cut = guard.tail.len() - MAX_LOG_TAIL_BYTES;
        while cut < guard.tail.len() && !guard.tail.is_char_boundary(cut) {
            cut += 1;
        }
        guard.tail.drain(..cut);
    }
}

fn spawn_log_drainer<R: Read + Send + 'static>(
    mut reader: R,
    sink: Arc<Mutex<LogState>>,
) -> mpsc::Receiver<()> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        let mut line_buf: Vec<u8> = Vec::new();
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
                Ok(n) => {
                    let slice = &chunk[..n];
                    append_capped_log(&sink, slice);
                    line_buf.extend_from_slice(slice);
                    while let Some(pos) = line_buf.iter().position(|&b| b == b'\n') {
                        let raw_line: Vec<u8> = line_buf.drain(..=pos).collect();
                        record_complete_line(&sink, &raw_line);
                    }
                    if line_buf.len() > 8192 {
                        let overflow = std::mem::take(&mut line_buf);
                        record_complete_line(&sink, &overflow);
                    }
                }
            }
        }
        if !line_buf.is_empty() {
            record_complete_line(&sink, &line_buf);
        }
        let _ = tx.send(());
    });
    rx
}

fn create_unique_temp_dir(base: &Path, prefix: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(base)
        .map_err(|e| format!("Failed to create temp base dir {}: {e}", base.display()))?;
    let pid = std::process::id();
    for _ in 0..32 {
        let seq = TMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let candidate = base.join(format!("{prefix}{pid}-{seq}-{nanos}"));
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(format!(
                    "Failed to create temp dir {}: {e}",
                    candidate.display()
                ));
            }
        }
    }
    Err(format!(
        "Exhausted retries creating unique temp dir under {}",
        base.display()
    ))
}

fn tail_slice(log: &Arc<Mutex<LogState>>) -> String {
    let Ok(guard) = log.lock() else {
        return String::new();
    };
    if guard.tail.len() <= LOG_ERROR_TAIL_BYTES {
        return guard.tail.clone();
    }
    let mut start = guard.tail.len() - LOG_ERROR_TAIL_BYTES;
    while start < guard.tail.len() && !guard.tail.is_char_boundary(start) {
        start += 1;
    }
    guard.tail[start..].to_string()
}

fn wait_for_exit(child: &mut Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(_) => {
                let _ = child.kill();
                return false;
            }
        }
    }
    matches!(child.try_wait(), Ok(Some(_)))
}

#[cfg(unix)]
fn send_sigterm(pid: u32) {
    let _ = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(unix))]
fn send_sigterm(_pid: u32) {}

/// Configuration for spawning an isolated `l2-server` harness instance.
#[derive(Clone, Debug)]
pub struct HarnessOptions {
    pub data_dir: Option<PathBuf>,
    pub ini_content: Option<String>,
    pub config_path: Option<PathBuf>,
    pub require_observer: bool,
    pub temp_prefix: &'static str,
}

impl Default for HarnessOptions {
    fn default() -> Self {
        Self {
            data_dir: None,
            ini_content: None,
            config_path: None,
            require_observer: true,
            temp_prefix: "l2-verify-base-c4-",
        }
    }
}

/// Exit outcome returned by `stop_strict` / `stop_with_status`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerExitStatus {
    pub exit_code: Option<i32>,
    pub clean: bool,
    pub log_full: String,
    pub saw_bots_disabled_ready: bool,
    pub first_error_line: Option<String>,
}

/// Managed isolated `l2-server` child process with ephemeral ports and fresh SQLite DB.
///
/// Keeps `l2-server` in the caller's foreground process group and passes `--exit-on-stdin-eof`
/// so terminal `SIGINT`/`SIGTERM` (or parent exit closing stdin) shuts down the server cleanly
/// without orphaned processes, while staying `#![forbid(unsafe_code)]` with zero extra signal crates.
/// Guarantees graceful stdin-EOF -> SIGTERM -> SIGKILL shutdown and temp directory removal on drop.
pub struct ServerHarness {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    log_buf: Arc<Mutex<LogState>>,
    stdout_done: Option<mpsc::Receiver<()>>,
    stderr_done: Option<mpsc::Receiver<()>>,
    temp_dir: Option<PathBuf>,
    db_path: PathBuf,
    ini_path: PathBuf,
    ready_file: PathBuf,
    data_dir: PathBuf,
    binary_path: PathBuf,
    repo_root: PathBuf,
    require_observer: bool,
    env: HashMap<String, String>,
    external: bool,
    auth_host: String,
    game_host: String,
    auth_port: u16,
    game_port: u16,
    observer_port: u16,
    server_pid: Option<u64>,
}

impl ServerHarness {
    /// Attaches a non-spawning harness directly to external Auth/Game TCP endpoints
    /// (for example, a MITM wire proxy sitting in front of an isolated `l2-server`).
    pub fn connect_external(endpoints: ExternalEndpoints) -> Self {
        Self {
            child: None,
            stdin: None,
            log_buf: Arc::new(Mutex::new(LogState::default())),
            stdout_done: None,
            stderr_done: None,
            temp_dir: None,
            db_path: endpoints.db_path.unwrap_or_default(),
            ini_path: PathBuf::new(),
            ready_file: PathBuf::new(),
            data_dir: PathBuf::new(),
            binary_path: PathBuf::new(),
            repo_root: PathBuf::new(),
            require_observer: false,
            env: HashMap::new(),
            external: true,
            auth_host: endpoints.auth_host,
            game_host: endpoints.game_host,
            auth_port: endpoints.auth_port,
            game_port: endpoints.game_port,
            observer_port: 0,
            server_pid: None,
        }
    }

    /// Spawns an isolated zero-bot `l2-server` instance using `repo_root/data` and waits for `ready.json`.
    pub fn spawn(
        repo_root: &Path,
        binary_path: &Path,
        startup_timeout: Duration,
    ) -> Result<Self, String> {
        let env = current_env_map();
        Self::spawn_with_env(repo_root, binary_path, startup_timeout, &env)
    }

    /// Spawns an isolated zero-bot `l2-server` instance with an explicit environment map.
    pub fn spawn_with_env(
        repo_root: &Path,
        binary_path: &Path,
        startup_timeout: Duration,
        env: &HashMap<String, String>,
    ) -> Result<Self, String> {
        Self::spawn_custom(
            repo_root,
            binary_path,
            HarnessOptions::default(),
            startup_timeout,
            env,
        )
    }

    /// Spawns an isolated `l2-server` instance with custom INI content, config path, or data dir.
    ///
    /// When an external Auth/Game endpoint override is active via [`ScopedExternalEndpointsGuard`],
    /// attaches directly to those endpoints without spawning a child `l2-server`.
    pub fn spawn_custom(
        repo_root: &Path,
        binary_path: &Path,
        opts: HarnessOptions,
        startup_timeout: Duration,
        env: &HashMap<String, String>,
    ) -> Result<Self, String> {
        if let Some(endpoints) = active_external_endpoints() {
            return Ok(Self::connect_external(endpoints));
        }
        if !binary_path.is_file() {
            return Err(format!(
                "l2-server binary not found at {}",
                binary_path.display()
            ));
        }

        let cwd = std::env::current_dir().unwrap_or_else(|_| repo_root.to_path_buf());
        let tmp_base = resolve_default_tmp_base_from(env, &cwd);
        let temp_dir = create_unique_temp_dir(&tmp_base, opts.temp_prefix)?;

        let db_path = temp_dir.join("world.sqlite");
        let ready_file = temp_dir.join("ready.json");
        let ini_path = match opts.config_path {
            Some(path) => path,
            None => {
                let p = temp_dir.join("base-c4.ini");
                let body = opts
                    .ini_content
                    .unwrap_or_else(|| base_game_ini_content().to_string());
                if let Err(err) = fs::write(&p, body) {
                    let _ = fs::remove_dir_all(&temp_dir);
                    return Err(format!("Failed to write temp INI {}: {err}", p.display()));
                }
                p
            }
        };
        let data_dir = opts.data_dir.unwrap_or_else(|| repo_root.join("data"));

        let mut harness = Self {
            child: None,
            stdin: None,
            log_buf: Arc::new(Mutex::new(LogState::default())),
            stdout_done: None,
            stderr_done: None,
            temp_dir: Some(temp_dir),
            db_path,
            ini_path,
            ready_file,
            data_dir,
            binary_path: binary_path.to_path_buf(),
            repo_root: repo_root.to_path_buf(),
            require_observer: opts.require_observer,
            env: env.clone(),
            external: false,
            auth_host: "127.0.0.1".to_string(),
            game_host: "127.0.0.1".to_string(),
            auth_port: 0,
            game_port: 0,
            observer_port: 0,
            server_pid: None,
        };
        harness.start_process(startup_timeout)?;
        Ok(harness)
    }

    fn start_process(&mut self, startup_timeout: Duration) -> Result<(), String> {
        let _ = fs::remove_file(&self.ready_file);
        self.auth_port = 0;
        self.game_port = 0;
        self.observer_port = 0;
        self.server_pid = None;
        self.log_buf = Arc::new(Mutex::new(LogState::default()));

        let mut cmd = Command::new(&self.binary_path);
        cmd.current_dir(&self.repo_root)
            .args(["--config"])
            .arg(&self.ini_path)
            .args(["--data-dir"])
            .arg(&self.data_dir)
            .args(["--db-path"])
            .arg(&self.db_path)
            .args(["--auth-host", "127.0.0.1", "--game-host", "127.0.0.1"])
            .args(["--auth-port", "0", "--game-port", "0"]);
        if self.require_observer {
            cmd.args(["--observer-port", "0"]);
        }
        cmd.arg("--ready-file")
            .arg(&self.ready_file)
            .arg("--exit-on-stdin-eof")
            .env_clear();
        // Winsock needs SystemRoot to load its service providers (WSAEPROVIDERFAILEDINIT).
        #[cfg(windows)]
        if let Some(root) = std::env::var_os("SystemRoot") {
            cmd.env("SystemRoot", root);
        }
        cmd.envs(&self.env)
            .env("L2NODE_CONFIG_FILE", &self.ini_path)
            .env("L2NODE_SHARED_CONFIG_FILE", "")
            .env_remove("L2NODE_WORLD_TIME_SCALE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|err| format!("Failed to spawn l2-server: {err}"))?;

        self.stdin = child.stdin.take();
        self.stdout_done = child
            .stdout
            .take()
            .map(|r| spawn_log_drainer(r, Arc::clone(&self.log_buf)));
        self.stderr_done = child
            .stderr
            .take()
            .map(|r| spawn_log_drainer(r, Arc::clone(&self.log_buf)));
        self.child = Some(child);

        let deadline = Instant::now() + startup_timeout;
        loop {
            if let Some(child_ref) = self.child.as_mut() {
                if let Ok(Some(status)) = child_ref.try_wait() {
                    let tail = self.log_tail();
                    return Err(format!("l2-server exited early ({status}): {tail}"));
                }
            }
            if let Ok(raw) = fs::read_to_string(&self.ready_file) {
                if let Ok(json_val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if self.require_observer {
                        if let Some(obj) = json_val.as_object() {
                            if obj.contains_key("observerPort") && obj["observerPort"].is_null() {
                                let tail = self.log_tail();
                                return Err(format!(
                                    "ready.json reported observerPort=null (observer disabled or bind failed): {tail}"
                                ));
                            }
                        }
                    }
                    if let Ok(payload) = serde_json::from_value::<ReadyFilePayload>(json_val) {
                        if let (Some(auth_port), Some(game_port)) =
                            (payload.auth_port, payload.game_port)
                        {
                            let obs_ok = !self.require_observer
                                || payload.observer_port.is_some_and(|p| p > 0);
                            if auth_port > 0 && game_port > 0 && obs_ok {
                                self.auth_port = auth_port;
                                self.game_port = game_port;
                                self.observer_port = payload.observer_port.unwrap_or(0);
                                self.server_pid = payload.pid;
                                return Ok(());
                            }
                        }
                    }
                }
            }
            if Instant::now() >= deadline {
                let tail = self.log_tail();
                return Err(format!(
                    "Timed out waiting for ready.json after {}ms: {tail}",
                    startup_timeout.as_millis()
                ));
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// Gracefully stops the server process without deleting `temp_dir` or `db_path`.
    /// Returns strict exit status (`clean == true` iff exited via stdin quit/EOF with code 0).
    pub fn stop_keep_db(&mut self) -> ServerExitStatus {
        if self.external {
            return ServerExitStatus {
                exit_code: Some(0),
                clean: true,
                log_full: String::new(),
                saw_bots_disabled_ready: false,
                first_error_line: None,
            };
        }
        if let Some(mut stdin) = self.stdin.take() {
            let _ = stdin.write_all(b"quit\n");
            let _ = stdin.flush();
            drop(stdin);
        }
        let mut exit_code = None;
        let mut clean = false;
        if let Some(mut child) = self.child.take() {
            if wait_for_exit(&mut child, Duration::from_secs(15)) {
                if let Ok(Some(status)) = child.try_wait() {
                    exit_code = status.code();
                    clean = status.success();
                }
            } else {
                send_sigterm(child.id());
                if !wait_for_exit(&mut child, Duration::from_secs(3)) {
                    let _ = child.kill();
                    let _ = wait_for_exit(&mut child, Duration::from_secs(2));
                }
                if let Ok(Some(status)) = child.try_wait() {
                    exit_code = status.code();
                }
            }
        }
        let drain_deadline = Instant::now().checked_add(Duration::from_secs(2));
        for done in [self.stdout_done.take(), self.stderr_done.take()]
            .into_iter()
            .flatten()
        {
            let remaining = match drain_deadline {
                Some(d) => d.saturating_duration_since(Instant::now()),
                None => Duration::from_secs(2),
            };
            let _ = done.recv_timeout(remaining);
        }
        let (saw_bots_disabled_ready, first_error_line) = self
            .log_buf
            .lock()
            .map(|g| (g.saw_bots_disabled_ready, g.first_error_line.clone()))
            .unwrap_or((false, None));
        ServerExitStatus {
            exit_code,
            clean,
            log_full: self.log_full(),
            saw_bots_disabled_ready,
            first_error_line,
        }
    }

    /// Stops the server process while preserving `temp_dir`/`db_path`, failing if exit was not clean code 0.
    pub fn stop_strict(&mut self, label: &str) -> Result<ServerExitStatus, String> {
        let status = self.stop_keep_db();
        if !status.clean {
            let tail = self.log_tail();
            return Err(format!(
                "{label}: expected clean exit code 0, got {:?}; log tail: {tail}",
                status.exit_code
            ));
        }
        Ok(status)
    }

    /// Rewrites the managed temp INI file and restarts `l2-server` over the same temp database.
    pub fn rewrite_ini_and_restart(
        &mut self,
        ini_content: &str,
        startup_timeout: Duration,
    ) -> Result<(), String> {
        if self.external {
            return Err("Cannot rewrite INI or restart an external server endpoint".to_string());
        }
        if self.child.is_some() {
            let _ = self.stop_keep_db();
        }
        fs::write(&self.ini_path, ini_content)
            .map_err(|err| format!("Failed to rewrite temp INI {}: {err}", self.ini_path.display()))?;
        self.start_process(startup_timeout)
    }

    /// Restarts `l2-server` over the same temp database after `stop_keep_db`/`stop_strict`.
    pub fn restart(&mut self, startup_timeout: Duration) -> Result<(), String> {
        if self.external {
            return Err("Cannot restart an external server endpoint".to_string());
        }
        if self.child.is_some() {
            let _ = self.stop_keep_db();
        }
        self.start_process(startup_timeout)
    }

    /// Full buffered stdout+stderr captured so far (capped at 128 KiB).
    pub fn log_full(&self) -> String {
        self.log_buf
            .lock()
            .map(|g| g.tail.clone())
            .unwrap_or_default()
    }

    /// Sticky full-session check across all lines of the current boot (even past 128 KiB).
    pub fn saw_bots_disabled_ready(&self) -> bool {
        self.log_buf
            .lock()
            .is_ok_and(|g| g.saw_bots_disabled_ready)
    }

    /// Sticky first error/panic line seen across all lines of the current boot (even past 128 KiB).
    pub fn first_error_line(&self) -> Option<String> {
        self.log_buf
            .lock()
            .ok()
            .and_then(|g| g.first_error_line.clone())
    }

    /// Clears captured logs and sticky flags for the current boot.
    pub fn clear_logs(&self) {
        if let Ok(mut guard) = self.log_buf.lock() {
            *guard = LogState::default();
        }
    }

    pub fn is_external(&self) -> bool {
        self.external
    }

    pub fn auth_host(&self) -> &str {
        &self.auth_host
    }

    pub fn game_host(&self) -> &str {
        &self.game_host
    }

    pub fn auth_port(&self) -> u16 {
        self.auth_port
    }

    pub fn game_port(&self) -> u16 {
        self.game_port
    }

    pub fn observer_port(&self) -> u16 {
        self.observer_port
    }

    pub fn server_pid(&self) -> Option<u64> {
        self.server_pid
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn temp_dir(&self) -> Option<&Path> {
        self.temp_dir.as_deref()
    }

    pub fn log_tail(&self) -> String {
        tail_slice(&self.log_buf)
    }

    /// Gracefully stops the server via stdin EOF, escalating to SIGTERM then SIGKILL, and cleans temp dir.
    pub fn shutdown(&mut self) {
        let _ = self.stop_keep_db();
        if let Some(dir) = self.temp_dir.take() {
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

impl Drop for ServerHarness {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn spawn_with_env_applies_custom_env_and_sanitizes_overrides() {
        struct TempDirGuard(PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let base = std::env::temp_dir().join(format!(
            "l2-harness-env-test-{}-{}",
            std::process::id(),
            TMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&base).unwrap();
        let _guard = TempDirGuard(base.clone());
        let script = base.join("fake-server.sh");
        let capture = base.join("captured.env");
        let script_body = format!(
            "#!/bin/sh\n\
             ready=\"\"\n\
             while [ $# -gt 0 ]; do\n\
               if [ \"$1\" = \"--ready-file\" ]; then ready=\"$2\"; shift 2; else shift; fi\n\
             done\n\
             env > \"{}\"\n\
             printf '{{\"authPort\":10001,\"gamePort\":10002,\"observerPort\":10003,\"pid\":%s}}\\n' \"$$\" > \"$ready\"\n\
             cat >/dev/null\n",
            capture.display()
        );
        fs::write(&script, script_body).unwrap();
        let mut perms = fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script, perms).unwrap();

        let mut env = HashMap::new();
        env.insert("PATH".to_string(), "/usr/bin:/bin".to_string());
        env.insert("CUSTOM_HARNESS_MARKER".to_string(), "present_123".to_string());
        env.insert("L2NODE_WORLD_TIME_SCALE".to_string(), "999".to_string());
        env.insert("L2NODE_SHARED_CONFIG_FILE".to_string(), "/bad/path".to_string());

        let mut harness =
            ServerHarness::spawn_with_env(&base, &script, Duration::from_secs(5), &env).unwrap();
        assert_eq!(harness.auth_port(), 10001);
        assert_eq!(harness.game_port(), 10002);
        assert_eq!(harness.observer_port(), 10003);
        let captured = fs::read_to_string(&capture).unwrap();
        harness.shutdown();

        assert!(captured.contains("CUSTOM_HARNESS_MARKER=present_123"));
        assert!(!captured.contains("L2NODE_WORLD_TIME_SCALE="));
        assert!(captured.contains("L2NODE_SHARED_CONFIG_FILE=\n"));
        assert!(captured.contains("L2NODE_CONFIG_FILE="));
    }

    #[test]
    fn per_stream_log_drainers_do_not_merge_interleaved_partial_lines() {
        let sink = Arc::new(Mutex::new(LogState::default()));
        let stdout_partial = std::io::Cursor::new(b"l2-server ready: auth=1 ".to_vec());
        let stderr_partial = std::io::Cursor::new(b"bots=disabled\n".to_vec());
        let rx1 = spawn_log_drainer(stdout_partial, Arc::clone(&sink));
        let rx2 = spawn_log_drainer(stderr_partial, Arc::clone(&sink));
        rx1.recv_timeout(Duration::from_secs(2)).unwrap();
        rx2.recv_timeout(Duration::from_secs(2)).unwrap();
        let guard = sink.lock().unwrap();
        assert!(
            !guard.saw_bots_disabled_ready,
            "interleaved stdout + stderr partial lines must not merge into a fake ready line"
        );
        assert!(guard.first_error_line.is_none());
        drop(guard);

        // Positive control: complete line on a single stream sets the sticky flag.
        let single = std::io::Cursor::new(
            b"l2-server ready: auth=127.0.0.1:1 game=127.0.0.1:2 bots=disabled\n".to_vec(),
        );
        let rx3 = spawn_log_drainer(single, Arc::clone(&sink));
        rx3.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(sink.lock().unwrap().saw_bots_disabled_ready);
    }

    static EXTERNAL_OVERRIDE_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn external_endpoints_attach_without_spawning_and_validate_host_port() {
        let _lock = EXTERNAL_OVERRIDE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let ep = ExternalEndpoints::parse("127.0.0.1:2106", "[::1]:7777").unwrap();
        assert_eq!(ep.auth_host, "127.0.0.1");
        assert_eq!(ep.auth_port, 2106);
        assert_eq!(ep.game_host, "::1");
        assert_eq!(ep.game_port, 7777);
        assert_eq!(ep.auth_addr_string(), "127.0.0.1:2106");
        assert_eq!(ep.game_addr_string(), "[::1]:7777");

        // Negative controls on malformed endpoints (including non-IPv6 bracketed host).
        assert!(ExternalEndpoints::parse("127.0.0.1:0", "127.0.0.1:7777").is_err());
        assert!(ExternalEndpoints::parse("127.0.0.1", "127.0.0.1:7777").is_err());
        assert!(ExternalEndpoints::parse(":2106", "127.0.0.1:7777").is_err());
        assert!(ExternalEndpoints::parse("::1:2106", "127.0.0.1:7777").is_err());
        assert!(ExternalEndpoints::parse("[not-ipv6]:2106", "127.0.0.1:7777").is_err());

        // Scoped override makes spawn_custom attach without requiring a binary on disk.
        {
            let _guard = ScopedExternalEndpointsGuard::enter(ep);
            let mut h = ServerHarness::spawn_custom(
                Path::new("/nonexistent"),
                Path::new("/nonexistent/l2-server"),
                HarnessOptions::default(),
                Duration::from_secs(1),
                &HashMap::new(),
            )
            .expect("attach external");
            assert!(h.is_external());
            assert_eq!(h.auth_host(), "127.0.0.1");
            assert_eq!(h.auth_port(), 2106);
            assert_eq!(h.game_host(), "::1");
            assert_eq!(h.game_port(), 7777);
            assert!(h.restart(Duration::from_secs(1)).is_err());
            let st = h.stop_strict("external").expect("clean no-op stop");
            assert!(st.clean);
            h.shutdown();
        }
        assert!(active_external_endpoints().is_none());
    }
}
