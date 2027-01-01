#![forbid(unsafe_code)]
//! Integration test for the Layer 1 hot-path profiler (`GET /observer/api/perf`).
//!
//! Runs both with default features (`bots`) and with `--no-default-features`
//! to guarantee `subsystems.bots.count == 0` when bots are disabled or absent.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use l2_c4_protocol::crypto::C4XorCipher;
use l2_c4_protocol::framing::frame_packet;
use l2_c4_protocol::wire::PacketWriter;
use l2_server::config::ServerConfig;
use l2_server::data_loader::LoadedWorldData;
use l2_server::observer::{ObserverServer, ObserverShared};
use l2_server::persistence::WorldStore;
use l2_server::ServerRuntime;
use serde_json::Value;

const GAME_PROTOCOL: i32 = 656;
const IO_TIMEOUT: Duration = Duration::from_secs(5);
static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "l2_perf_profiler_{tag}_{}_{}_{nanos}",
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read_l2_frame(stream: &mut TcpStream) -> Vec<u8> {
    let mut len_buf = [0u8; 2];
    stream.read_exact(&mut len_buf).expect("read frame length");
    let total = usize::from(u16::from_le_bytes(len_buf));
    assert!(total >= 2, "invalid L2 frame length {total}");
    let mut body = vec![0u8; total - 2];
    stream.read_exact(&mut body).expect("read frame body");
    body
}

struct TestGameClient {
    stream: TcpStream,
    cipher: C4XorCipher,
}

impl TestGameClient {
    fn connect(port: u16) -> Self {
        let stream = TcpStream::connect(("127.0.0.1", port)).expect("connect GameServer");
        stream.set_nodelay(true).expect("set_nodelay");
        stream.set_read_timeout(Some(IO_TIMEOUT)).expect("read timeout");
        stream.set_write_timeout(Some(IO_TIMEOUT)).expect("write timeout");
        Self {
            stream,
            cipher: C4XorCipher::new([0u8; 8]),
        }
    }

    fn send(&mut self, mut body: Vec<u8>) {
        if self.cipher.is_enabled() {
            self.cipher.encrypt_in_place(&mut body);
        }
        let framed = frame_packet(&body).expect("frame packet");
        self.stream.write_all(&framed).expect("write packet");
    }

    fn recv(&mut self) -> Vec<u8> {
        let mut body = read_l2_frame(&mut self.stream);
        if self.cipher.is_enabled() {
            self.cipher.decrypt_in_place(&mut body);
        }
        body
    }

    fn recv_until(&mut self, target_opcode: u8) -> Vec<u8> {
        for _ in 0..64 {
            let pkt = self.recv();
            if pkt.first().copied() == Some(target_opcode) {
                return pkt;
            }
        }
        panic!("did not receive opcode 0x{target_opcode:02x}");
    }

    fn protocol_version(&mut self) {
        let mut w = PacketWriter::new(0x00);
        w.write_d(GAME_PROTOCOL);
        self.send(w.finish(false));
        let init = self.recv();
        assert_eq!(init.first().copied(), Some(0x00), "expected CipherInit (0x00)");
        if init.len() >= 10 && init[2..10] != [0u8; 8] {
            let mut key = [0u8; 8];
            key.copy_from_slice(&init[2..10]);
            self.cipher = C4XorCipher::new(key);
            self.cipher.enable();
        }
    }
}

fn http_get_json(port: u16, path: &str) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect ObserverServer");
    stream.set_read_timeout(Some(IO_TIMEOUT)).expect("read timeout");
    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).expect("write http request");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read http response");
    let text = String::from_utf8(raw).expect("utf-8 http response");
    let (head, body) = text.split_once("\r\n\r\n").expect("http header/body split");
    let status: u16 = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .expect("parse http status");
    let json: Value = serde_json::from_str(body).expect("parse json body");
    (status, json)
}

#[test]
fn observer_perf_returns_zeroed_snapshot_without_collector() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root");
    let mut cfg = ServerConfig::default();
    cfg.observer.enabled = true;
    cfg.observer.hostname = "127.0.0.1".to_string();
    cfg.observer.port = 0;
    cfg.observer.static_dir = repo_root.join("src/WorldObserver/public");
    let world_data = Arc::new(LoadedWorldData::minimal_builtin());
    let (store, _) = WorldStore::open(Path::new(":memory:")).expect("in-memory store");
    let shared = ObserverShared::new(world_data, Arc::new(Mutex::new(store)), cfg.observer, 1_000);
    let mut obs = ObserverServer::start(shared).expect("start standalone observer");
    let (status, json) = http_get_json(obs.local_port(), "/observer/api/perf");
    obs.close();

    assert_eq!(status, 200);
    assert_eq!(json["botsEnabled"], false);
    assert_eq!(json["subsystems"]["tick_total"]["count"], 0);
    assert_eq!(json["subsystems"]["bots"]["count"], 0);
    assert_eq!(json["topOpcodes"].as_array().expect("topOpcodes").len(), 0);
}

#[test]
fn isolated_server_exposes_live_perf_metrics_and_zero_bots() {
    let tmp = TempDirGuard::new("live");
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root");

    let mut cfg = ServerConfig::default();
    cfg.runtime.data_dir = tmp.path().join("no_data_builtin");
    cfg.storage.db_path = tmp.path().join("perf.sqlite");
    cfg.auth.hostname = "127.0.0.1".to_string();
    cfg.auth.port = 0;
    cfg.auth.auto_create = true;
    cfg.game.hostname = "127.0.0.1".to_string();
    cfg.game.port = 0;
    cfg.game.allow_direct_zero_auth = true;
    cfg.observer.enabled = true;
    cfg.observer.hostname = "127.0.0.1".to_string();
    cfg.observer.port = 0;
    cfg.observer.static_dir = repo_root.join("src/WorldObserver/public");
    cfg.bot_population.enabled = false;
    cfg.runtime.tick_hz = 32;

    let mut server = ServerRuntime::start(cfg).expect("start isolated ServerRuntime");
    let game_port = server.game_port();
    let observer_port = server.observer_port().expect("observer port bound");

    // Drive a real TCP player session: ProtocolVersion -> AuthLogin -> CreateNewChar -> CharSelected -> EnterWorld -> MoveToLocation.
    let mut client = TestGameClient::connect(game_port);
    client.protocol_version();

    let mut auth = PacketWriter::new(0x08);
    auth.write_s("headless_1")
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0);
    client.send(auth.finish(false));
    let _char_select = client.recv_until(0x13);

    let mut create = PacketWriter::new(0x0b);
    // C4 character names are ASCII alphanumeric (no underscore).
    create
        .write_s("HeadlessChar1")
        .write_d(0) // race: Human
        .write_d(0) // sex: Male
        .write_d(0) // class_id: Human Fighter
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0)
        .write_d(0) // hair
        .write_d(0) // hair_color
        .write_d(0); // face
    client.send(create.finish(false));
    let _create_ok = client.recv_until(0x19);

    let mut select = PacketWriter::new(0x0d);
    select.write_d(0);
    client.send(select.finish(false));
    let _selected = client.recv_until(0x15);

    client.send(PacketWriter::new(0x03).finish(false));
    let _user_info = client.recv_until(0x04);

    let mut move_pkt = PacketWriter::new(0x01);
    move_pkt
        .write_d(-71_200)
        .write_d(258_100)
        .write_d(-3_100)
        .write_d(-71_300)
        .write_d(258_200)
        .write_d(-3_100)
        .write_d(1);
    client.send(move_pkt.finish(false));
    let _move_echo = client.recv_until(0x01);

    // Poll `/observer/api/perf` until ticks, packets, and movement commit populate.
    // Polling `/perf` alone must keep observer snapshot publishing completely idle.
    let deadline = Instant::now() + Duration::from_secs(5);
    let (mut status, mut json) = http_get_json(observer_port, "/observer/api/perf");
    while Instant::now() < deadline {
        let subs = &json["subsystems"];
        let ready = status == 200
            && subs["tick_total"]["count"].as_u64().unwrap_or(0) > 0
            && subs["packets"]["count"].as_u64().unwrap_or(0) > 0
            && subs["sqlite_writes"]["count"].as_u64().unwrap_or(0) > 0
            && subs["npc_lifecycle"]["count"].as_u64().unwrap_or(0) > 0
            && subs["npc_day_night_spawns"]["count"].as_u64().unwrap_or(0) > 0
            && subs["combat_skills_effects"]["count"].as_u64().unwrap_or(0) > 0;
        if ready {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        let next = http_get_json(observer_port, "/observer/api/perf");
        status = next.0;
        json = next.1;
    }
    assert_eq!(
        json["subsystems"]["observer"]["count"].as_u64(),
        Some(0),
        "idle observer (EnterWorld + ticks + /perf only) must skip snapshot publishing: {}",
        json["subsystems"]
    );

    // Positive control: first live HTTP request wakes the publisher and returns full player state.
    let (snap_status, snap_json) = http_get_json(observer_port, "/observer/api/snapshot");
    assert_eq!(snap_status, 200, "unexpected snapshot status: {snap_status}");
    assert_eq!(snap_json["runtime"]["native"], true, "got {snap_json}");
    assert_eq!(snap_json["runtime"]["players"], 1, "got {snap_json}");
    assert_eq!(
        snap_json["players"].as_array().map(Vec::len),
        Some(1),
        "connected observer must receive live player projection: {snap_json}"
    );
    let perf_deadline = Instant::now() + Duration::from_secs(1);
    let (mut next_status, mut next_json) = http_get_json(observer_port, "/observer/api/perf");
    while Instant::now() < perf_deadline
        && next_json["subsystems"]["observer"]["count"].as_u64().unwrap_or(0) == 0
    {
        std::thread::sleep(Duration::from_millis(20));
        let next = http_get_json(observer_port, "/observer/api/perf");
        next_status = next.0;
        next_json = next.1;
    }
    status = next_status;
    json = next_json;
    drop(client);
    let _ = server.shutdown();

    assert_eq!(status, 200, "unexpected HTTP status: {status}");
    assert_eq!(json["botsEnabled"], false);
    assert_eq!(json["tickHz"], 32);

    let subs = &json["subsystems"];
    assert!(
        subs["tick_total"]["count"].as_u64().unwrap_or(0) > 0,
        "expected tick_total.count > 0, got {subs}"
    );
    assert!(
        subs["tick_total"]["total_ms"].as_f64().unwrap_or(0.0) > 0.0,
        "expected tick_total.total_ms > 0, got {subs}"
    );
    assert!(
        subs["packets"]["count"].as_u64().unwrap_or(0) > 0,
        "expected packets.count > 0, got {subs}"
    );
    assert_eq!(
        subs["packet_wait"]["count"], subs["packets"]["count"],
        "every game request should include its world lock wait"
    );
    assert!(subs["packet_wait"]["max_ms"].as_f64().is_some_and(|ms| ms >= 0.));
    assert!(
        subs["sqlite_writes"]["count"].as_u64().unwrap_or(0) > 0,
        "expected sqlite_writes.count > 0, got {subs}"
    );
    assert!(
        subs["npc_lifecycle"]["count"].as_u64().unwrap_or(0) > 0,
        "expected npc_lifecycle.count > 0, got {subs}"
    );
    assert!(
        subs["npc_day_night_spawns"]["count"].as_u64().unwrap_or(0) > 0,
        "expected npc_day_night_spawns.count > 0, got {subs}"
    );
    assert!(
        subs["combat_skills_effects"]["count"].as_u64().unwrap_or(0) > 0,
        "expected combat_skills_effects.count > 0, got {subs}"
    );
    assert!(
        subs["observer"]["count"].as_u64().unwrap_or(0) > 0,
        "expected observer.count > 0, got {subs}"
    );
    assert_eq!(
        subs["bots"]["count"].as_u64(),
        Some(0),
        "bots.count must stay strictly 0 when bots are disabled: {subs}"
    );

    let top = json["topOpcodes"].as_array().expect("topOpcodes array");
    assert!(!top.is_empty(), "expected non-empty topOpcodes");
    assert!(
        top.iter()
            .any(|row| row["opcode"] == "MoveToLocation" && row["count"].as_u64().unwrap_or(0) > 0),
        "expected MoveToLocation in topOpcodes, got {top:?}"
    );
    assert!(
        top.iter()
            .any(|row| row["opcode"] == "EnterWorld" && row["count"].as_u64().unwrap_or(0) > 0),
        "expected EnterWorld in topOpcodes, got {top:?}"
    );
}

#[cfg(feature = "bots")]
#[test]
fn isolated_server_with_bots_enabled_records_bots_metric() {
    let tmp = TempDirGuard::new("bots_enabled");
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root");

    let mut cfg = ServerConfig::default();
    cfg.runtime.data_dir = tmp.path().join("no_data_builtin");
    cfg.storage.db_path = tmp.path().join("perf_bots.sqlite");
    cfg.auth.hostname = "127.0.0.1".to_string();
    cfg.auth.port = 0;
    cfg.game.hostname = "127.0.0.1".to_string();
    cfg.game.port = 0;
    cfg.observer.enabled = true;
    cfg.observer.hostname = "127.0.0.1".to_string();
    cfg.observer.port = 0;
    cfg.observer.static_dir = repo_root.join("src/WorldObserver/public");
    cfg.bot_population.enabled = true;
    cfg.bot_population.max_playing_population = 5;
    cfg.runtime.tick_hz = 32;

    let mut server = ServerRuntime::start(cfg).expect("start isolated ServerRuntime with bots");
    let observer_port = server.observer_port().expect("observer port bound");

    let deadline = Instant::now() + Duration::from_secs(5);
    let (mut status, mut json) = http_get_json(observer_port, "/observer/api/perf");
    while Instant::now() < deadline {
        if status == 200 && json["subsystems"]["bots"]["count"].as_u64().unwrap_or(0) > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        let next = http_get_json(observer_port, "/observer/api/perf");
        status = next.0;
        json = next.1;
    }
    let _ = server.shutdown();

    assert_eq!(status, 200, "unexpected HTTP status: {status}");
    assert_eq!(json["botsEnabled"], true);
    assert!(
        json["subsystems"]["bots"]["count"].as_u64().unwrap_or(0) > 0,
        "expected bots.count > 0 when bot_population.enabled = true, got {}",
        json["subsystems"]
    );
}

#[test]
fn accelerated_100x_observer_idle_skips_and_throttles_real_time() {
    let tmp = TempDirGuard::new("idle_100x");
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root");

    let mut cfg = ServerConfig::default();
    cfg.runtime.data_dir = tmp.path().join("no_data_builtin");
    cfg.storage.db_path = tmp.path().join("perf_100x.sqlite");
    cfg.auth.hostname = "127.0.0.1".to_string();
    cfg.auth.port = 0;
    cfg.game.hostname = "127.0.0.1".to_string();
    cfg.game.port = 0;
    cfg.observer.enabled = true;
    cfg.observer.hostname = "127.0.0.1".to_string();
    cfg.observer.port = 0;
    cfg.observer.static_dir = repo_root.join("src/WorldObserver/public");
    cfg.bot_population.enabled = false;
    cfg.runtime.tick_hz = 32;
    cfg.runtime.world_time_scale = 100.0;

    let mut server = ServerRuntime::start(cfg).expect("start isolated 100x ServerRuntime");
    let observer_port = server.observer_port().expect("observer port bound");

    // Let >= 16 ticks (~500ms real = ~50s virtual) run with 0 live observer clients.
    let deadline = Instant::now() + Duration::from_secs(5);
    let (mut status, mut perf) = http_get_json(observer_port, "/observer/api/perf");
    while Instant::now() < deadline {
        if status == 200
            && perf["subsystems"]["tick_total"]["count"].as_u64().unwrap_or(0) >= 16
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        let next = http_get_json(observer_port, "/observer/api/perf");
        status = next.0;
        perf = next.1;
    }
    assert_eq!(status, 200);
    assert!(
        perf["subsystems"]["tick_total"]["count"].as_u64().unwrap_or(0) >= 16,
        "expected >= 16 ticks, got {}",
        perf["subsystems"]
    );
    assert_eq!(
        perf["subsystems"]["observer"]["count"].as_u64(),
        Some(0),
        "100x idle server must skip observer publishing completely: {}",
        perf["subsystems"]
    );
    assert_eq!(perf["subsystems"]["observer"]["avg_ms"].as_f64(), Some(0.0));

    // Positive control: first live request wakes publisher immediately.
    let (ws_status, ws_json) = http_get_json(observer_port, "/observer/api/world/status");
    assert_eq!(ws_status, 200);
    assert_eq!(ws_json["runtime"]["native"], true, "got {ws_json}");
    let wake_deadline = Instant::now() + Duration::from_secs(1);
    let (_, mut after_wake) = http_get_json(observer_port, "/observer/api/perf");
    while Instant::now() < wake_deadline
        && after_wake["subsystems"]["observer"]["count"].as_u64().unwrap_or(0) == 0
    {
        std::thread::sleep(Duration::from_millis(20));
        after_wake = http_get_json(observer_port, "/observer/api/perf").1;
    }
    let count_after_wake = after_wake["subsystems"]["observer"]["count"]
        .as_u64()
        .unwrap_or(0);
    assert!(count_after_wake >= 1, "got {}", after_wake["subsystems"]);

    // While active at 100x, publishing stays throttled to real-time ~500ms cadence
    // instead of firing every 31.25ms tick (~24 ticks in 750ms).
    let ticks_before = after_wake["subsystems"]["tick_total"]["count"]
        .as_u64()
        .unwrap_or(0);
    std::thread::sleep(Duration::from_millis(750));
    let (_, after_wait) = http_get_json(observer_port, "/observer/api/perf");
    let ticks_delta = after_wait["subsystems"]["tick_total"]["count"]
        .as_u64()
        .unwrap_or(0)
        .saturating_sub(ticks_before);
    let pub_delta = after_wait["subsystems"]["observer"]["count"]
        .as_u64()
        .unwrap_or(0)
        .saturating_sub(count_after_wake);
    let _ = server.shutdown();

    assert!(
        ticks_delta >= 12,
        "expected >= 12 ticks during 750ms wait, got {ticks_delta}"
    );
    assert!(
        (1..=4).contains(&pub_delta),
        "expected real-time 500ms cadence (1..=4 publishes in 750ms), got pub_delta={pub_delta} across ticks_delta={ticks_delta}"
    );
}
