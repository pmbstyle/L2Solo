//! Reusable isolated zero-bot `l2-server` harness for live TCP verification and perf probes.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use crate::checker::{current_env_map, resolve_default_tmp_base_from};

const MAX_LOG_TAIL_BYTES: usize = 8192;
const LOG_ERROR_TAIL_BYTES: usize = 1200;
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

fn append_capped_log(buf: &Arc<Mutex<String>>, bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);
    let Ok(mut guard) = buf.lock() else {
        return;
    };
    guard.push_str(&text);
    if guard.len() > MAX_LOG_TAIL_BYTES {
        let mut cut = guard.len() - MAX_LOG_TAIL_BYTES;
        while cut < guard.len() && !guard.is_char_boundary(cut) {
            cut += 1;
        }
        guard.drain(..cut);
    }
}

fn spawn_log_drainer<R: Read + Send + 'static>(
    mut reader: R,
    sink: Arc<Mutex<String>>,
) -> mpsc::Receiver<()> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => append_capped_log(&sink, &chunk[..n]),
            }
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

fn tail_slice(log: &Arc<Mutex<String>>) -> String {
    let Ok(guard) = log.lock() else {
        return String::new();
    };
    if guard.len() <= LOG_ERROR_TAIL_BYTES {
        return guard.clone();
    }
    let mut start = guard.len() - LOG_ERROR_TAIL_BYTES;
    while start < guard.len() && !guard.is_char_boundary(start) {
        start += 1;
    }
    guard[start..].to_string()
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

/// Managed isolated `l2-server` child process with ephemeral ports and fresh SQLite DB.
///
/// Keeps `l2-server` in the caller's foreground process group and passes `--exit-on-stdin-eof`
/// so terminal `SIGINT`/`SIGTERM` (or parent exit closing stdin) shuts down the server cleanly
/// without orphaned processes, while staying `#![forbid(unsafe_code)]` with zero extra signal crates.
/// Guarantees graceful stdin-EOF -> SIGTERM -> SIGKILL shutdown and temp directory removal on drop.
pub struct ServerHarness {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    log_buf: Arc<Mutex<String>>,
    stdout_done: Option<mpsc::Receiver<()>>,
    stderr_done: Option<mpsc::Receiver<()>>,
    temp_dir: Option<PathBuf>,
    db_path: PathBuf,
    auth_port: u16,
    game_port: u16,
    observer_port: u16,
    server_pid: Option<u64>,
}

impl ServerHarness {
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
        if !binary_path.is_file() {
            return Err(format!(
                "l2-server binary not found at {}",
                binary_path.display()
            ));
        }

        let cwd = std::env::current_dir().unwrap_or_else(|_| repo_root.to_path_buf());
        let tmp_base = resolve_default_tmp_base_from(env, &cwd);
        let temp_dir = create_unique_temp_dir(&tmp_base, "l2-verify-base-c4-")?;

        let ini_path = temp_dir.join("base-c4.ini");
        let db_path = temp_dir.join("world.sqlite");
        let ready_file = temp_dir.join("ready.json");

        if let Err(err) = fs::write(&ini_path, base_game_ini_content()) {
            let _ = fs::remove_dir_all(&temp_dir);
            return Err(format!("Failed to write temp INI {}: {err}", ini_path.display()));
        }

        let data_dir = repo_root.join("data");
        let mut cmd = Command::new(binary_path);
        cmd.current_dir(repo_root)
            .args(["--config"])
            .arg(&ini_path)
            .args(["--data-dir"])
            .arg(&data_dir)
            .args(["--db-path"])
            .arg(&db_path)
            .args([
                "--auth-port",
                "0",
                "--game-port",
                "0",
                "--observer-port",
                "0",
                "--ready-file",
            ])
            .arg(&ready_file)
            .arg("--exit-on-stdin-eof")
            .env_clear()
            .envs(env)
            .env("L2NODE_CONFIG_FILE", &ini_path)
            .env("L2NODE_SHARED_CONFIG_FILE", "")
            .env_remove("L2NODE_WORLD_TIME_SCALE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                let _ = fs::remove_dir_all(&temp_dir);
                return Err(format!("Failed to spawn l2-server: {err}"));
            }
        };

        let stdin = child.stdin.take();
        let log_buf = Arc::new(Mutex::new(String::new()));
        let stdout_done = child
            .stdout
            .take()
            .map(|r| spawn_log_drainer(r, Arc::clone(&log_buf)));
        let stderr_done = child
            .stderr
            .take()
            .map(|r| spawn_log_drainer(r, Arc::clone(&log_buf)));

        let mut harness = Self {
            child: Some(child),
            stdin,
            log_buf,
            stdout_done,
            stderr_done,
            temp_dir: Some(temp_dir),
            db_path,
            auth_port: 0,
            game_port: 0,
            observer_port: 0,
            server_pid: None,
        };

        let deadline = Instant::now() + startup_timeout;
        loop {
            if let Some(child_ref) = harness.child.as_mut() {
                if let Ok(Some(status)) = child_ref.try_wait() {
                    let tail = harness.log_tail();
                    return Err(format!("l2-server exited early ({status}): {tail}"));
                }
            }
            if let Ok(raw) = fs::read_to_string(&ready_file) {
                if let Ok(json_val) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(obj) = json_val.as_object() {
                        if obj.contains_key("observerPort") && obj["observerPort"].is_null() {
                            let tail = harness.log_tail();
                            return Err(format!(
                                "ready.json reported observerPort=null (observer disabled or bind failed): {tail}"
                            ));
                        }
                    }
                    if let Ok(payload) = serde_json::from_value::<ReadyFilePayload>(json_val) {
                        if let (Some(auth_port), Some(game_port), Some(observer_port)) =
                            (payload.auth_port, payload.game_port, payload.observer_port)
                        {
                            if auth_port > 0 && game_port > 0 && observer_port > 0 {
                                harness.auth_port = auth_port;
                                harness.game_port = game_port;
                                harness.observer_port = observer_port;
                                harness.server_pid = payload.pid;
                                return Ok(harness);
                            }
                        }
                    }
                }
            }
            if Instant::now() >= deadline {
                let tail = harness.log_tail();
                return Err(format!(
                    "Timed out waiting for ready.json after {}ms: {tail}",
                    startup_timeout.as_millis()
                ));
            }
            thread::sleep(Duration::from_millis(100));
        }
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
        drop(self.stdin.take());
        if let Some(mut child) = self.child.take() {
            if !wait_for_exit(&mut child, Duration::from_secs(5)) {
                send_sigterm(child.id());
                if !wait_for_exit(&mut child, Duration::from_secs(3)) {
                    let _ = child.kill();
                    let _ = wait_for_exit(&mut child, Duration::from_secs(2));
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
}
