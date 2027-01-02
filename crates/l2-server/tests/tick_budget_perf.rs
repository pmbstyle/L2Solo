#![forbid(unsafe_code)]
//! Deterministic, zero-sleep tick budget benchmark and regression test.
//!
//! Boots a real `GameServer` via `start_manual_with_sim` against freshly
//! bootstrapped isolated SQLite state, loads full C4 world data (33k+ NPCs) and
//! real `.l2j` geodata, connects real TCP players through protocol handshake
//! (`ProtocolVersion` -> `AuthLogin` -> `RequestCharCreate` -> `CharSelect` ->
//! `EnterWorld`), lets `LivingWorld` spawn 1,000 real autonomous bots (no SQL
//! outcome seeding), places observers at the densest naturally-formed bot
//! clusters (plus active player movement), and measures exact per-subsystem
//! tick latency (avg, p50, p95, p99, max in ms) across 65 virtual seconds at
//! 32 Hz (2,080 ticks) in release builds (20 virtual seconds / 640 ticks in
//! debug builds). Strict 50ms p95 wall-clock assertions are gated to release
//! (`#[cfg(not(debug_assertions))]`) so unoptimized `opt-level = 0` CI runs
//! still execute every functional positive and negative control without false
//! timing flakes.

#[cfg(feature = "bots")]
use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use l2_c4_protocol::crypto::C4XorCipher;
use l2_c4_protocol::framing::frame_packet;
use l2_c4_protocol::wire::{PacketReader, PacketWriter};
use l2_server::auth_server::SessionAdmissionBook;
use l2_server::config::ServerConfig;
use l2_server::data_loader::LoadedWorldData;
use l2_server::game_server::{GameServer, GameServerOptions, SimulationConfig, TickPhaseTimings};
use l2_server::persistence::WorldStore;

const GAME_PROTOCOL: i32 = 656;
const TICK_HZ: u32 = 32;
const DT_SEC: f32 = 1.0 / (TICK_HZ as f32);
const AOI_RADIUS: f64 = 2000.0;
#[cfg(not(debug_assertions))]
const P95_BUDGET_MS: f64 = 50.0;
#[cfg(not(debug_assertions))]
const MEASURE_VIRTUAL_SECS: u64 = 65;
#[cfg(debug_assertions)]
const MEASURE_VIRTUAL_SECS: u64 = 20;
const IO_TIMEOUT: Duration = Duration::from_secs(10);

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
            "l2_tick_budget_{tag}_{}_{}_{nanos}",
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

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("resolve repo root")
        .to_path_buf()
}

struct BenchPlayerClient {
    stream: TcpStream,
    cipher: C4XorCipher,
    drain_buf: [u8; 8192],
}

impl BenchPlayerClient {
    #[allow(clippy::too_many_arguments)]
    fn connect_and_enter(
        game_port: u16,
        admissions: &SessionAdmissionBook,
        store: &Arc<Mutex<WorldStore>>,
        account: &str,
        char_name: &str,
        race: i32,
        class_id: i32,
        key_seed: i32,
    ) -> Self {
        {
            let mut st = store.lock().expect("lock store");
            let _ = st
                .authenticate_account(account, "BenchPass1", true)
                .expect("auto-create bench account");
        }
        let key1 = 0x1020_3000 + key_seed;
        let key2 = 0x4050_6000 + key_seed;
        admissions.register(account.to_string(), key1, key2, 1);

        let stream = TcpStream::connect(("127.0.0.1", game_port)).expect("connect GameServer");
        stream.set_nodelay(true).expect("set_nodelay");
        stream.set_read_timeout(Some(IO_TIMEOUT)).expect("read timeout");
        stream.set_write_timeout(Some(IO_TIMEOUT)).expect("write timeout");

        let mut client = Self {
            stream,
            cipher: C4XorCipher::new([0u8; 8]),
            drain_buf: [0u8; 8192],
        };

        let mut w = PacketWriter::new(0x00);
        w.write_d(GAME_PROTOCOL);
        client.send(w.finish(false));
        let init = client.recv();
        assert_eq!(init.first().copied(), Some(0x00), "expected CipherInit");
        if init.len() >= 10 && init[2..10] != [0u8; 8] {
            let mut key = [0u8; 8];
            key.copy_from_slice(&init[2..10]);
            client.cipher = C4XorCipher::new(key);
            client.cipher.enable();
        }

        let mut w = PacketWriter::new(0x08);
        w.write_s(account)
            .write_d(key2)
            .write_d(key1)
            .write_d(key1)
            .write_d(key2)
            .write_d(0);
        client.send(w.finish(false));
        let _ = client.recv_until(0x13);

        let mut w = PacketWriter::new(0x0b);
        w.write_s(char_name)
            .write_d(race)
            .write_d(0)
            .write_d(class_id);
        for _ in 0..9 {
            w.write_d(0);
        }
        client.send(w.finish(false));
        let create_ok = client.recv();
        assert_eq!(create_ok.first().copied(), Some(0x19), "expected CharCreateSuccess");
        let sel_info = client.recv_until(0x13);
        let mut r = PacketReader::new(&sel_info);
        assert_eq!(r.read_d().expect("char count"), 1);

        let mut w = PacketWriter::new(0x0d);
        w.write_d(0);
        client.send(w.finish(false));
        let selected = client.recv_until(0x15);
        assert_eq!(selected.first().copied(), Some(0x15));

        client.send(PacketWriter::new(0x03).finish(false));
        let _ = client.recv_until(0x04);
        let _ = client.recv_until(0x1b);

        client
            .stream
            .set_nonblocking(true)
            .expect("set nonblocking for bench drain");
        client
    }

    fn send(&mut self, mut body: Vec<u8>) {
        if self.cipher.is_enabled() {
            self.cipher.encrypt_in_place(&mut body);
        }
        let framed = frame_packet(&body).expect("frame packet");
        self.stream.write_all(&framed).expect("write packet");
    }

    fn recv(&mut self) -> Vec<u8> {
        let mut len_buf = [0u8; 2];
        self.stream.read_exact(&mut len_buf).expect("read len");
        let total = usize::from(u16::from_le_bytes(len_buf));
        assert!(total >= 2, "invalid frame len {total}");
        let mut body = vec![0u8; total - 2];
        self.stream.read_exact(&mut body).expect("read body");
        if self.cipher.is_enabled() {
            self.cipher.decrypt_in_place(&mut body);
        }
        body
    }

    fn recv_until(&mut self, target: u8) -> Vec<u8> {
        for _ in 0..1024 {
            let pkt = self.recv();
            if pkt.first().copied() == Some(target) {
                return pkt;
            }
        }
        panic!("did not receive opcode 0x{target:02x}");
    }

    fn drain_nonblocking(&mut self) {
        loop {
            match self.stream.read(&mut self.drain_buf) {
                Ok(0) => break,
                Ok(_) => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Stats {
    avg_ms: f64,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    max_ms: f64,
}

fn summarize_us(samples: &[u64]) -> Stats {
    if samples.is_empty() {
        return Stats {
            avg_ms: 0.0,
            p50_ms: 0.0,
            p95_ms: 0.0,
            p99_ms: 0.0,
            max_ms: 0.0,
        };
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    let sum: u128 = sorted.iter().map(|&v| u128::from(v)).sum();
    let pct = |p: usize| sorted[((n - 1) * p) / 100] as f64 / 1000.0;
    Stats {
        avg_ms: (sum as f64) / (n as f64) / 1000.0,
        p50_ms: pct(50),
        p95_ms: pct(95),
        p99_ms: pct(99),
        max_ms: sorted[n - 1] as f64 / 1000.0,
    }
}

fn print_report(label: &str, samples: &[TickPhaseTimings], warmup_ms: u64) -> (Stats, Stats) {
    let base_due: Vec<&TickPhaseTimings> = samples.iter().filter(|s| s.was_base_due).collect();
    let total_all: Vec<u64> = samples.iter().map(|s| s.total_us).collect();
    let total_1hz: Vec<u64> = base_due.iter().map(|s| s.total_us).collect();
    let all_s = summarize_us(&total_all);
    let hz_s = summarize_us(&total_1hz);
    let last = samples.last().copied().unwrap_or_default();
    let peak_hot = samples.iter().map(|s| s.hot_bots).max().unwrap_or(0);
    let peak_tracked = samples.iter().map(|s| s.tracked_bots).max().unwrap_or(0);

    println!("\n=== TICK BUDGET REPORT: {label} ===");
    println!(
        "warmup={warmup_ms}ms ticks={} (base_due_1hz={}) npcs={} players={} bots={} peak_hot={} peak_tracked={} geo_regions={}",
        samples.len(),
        base_due.len(),
        last.npc_count,
        last.players_online,
        last.bots_total,
        peak_hot,
        peak_tracked,
        last.geo_regions_loaded
    );
    println!(
        "ALL ticks: avg={:.3}ms p50={:.3}ms p95={:.3}ms p99={:.3}ms max={:.3}ms",
        all_s.avg_ms, all_s.p50_ms, all_s.p95_ms, all_s.p99_ms, all_s.max_ms
    );
    println!(
        "1Hz ticks: avg={:.3}ms p50={:.3}ms p95={:.3}ms p99={:.3}ms max={:.3}ms",
        hz_s.avg_ms, hz_s.p50_ms, hz_s.p95_ms, hz_s.p99_ms, hz_s.max_ms
    );

    let subsystems: &[(&str, fn(&TickPhaseTimings) -> u64)] = &[
        ("hot_world", |s| s.hot_world_us),
        ("env_and_pickups", |s| s.env_and_pickups_us),
        ("combat_skills_effects", |s| s.combat_skills_effects_us),
        ("bots_combat", |s| s.bots_combat_us),
        ("world_misc", |s| s.world_misc_us),
        ("npc_day_night_spawns", |s| s.npc_day_night_spawns_us),
        ("npc_lifecycle", |s| s.npc_lifecycle_us),
        ("npc_wander", |s| s.npc_wander_us),
        ("bots_living_world", |s| s.bots_living_world_us),
        ("bots_sync_visible", |s| s.bots_sync_visible_us),
        ("siege_manor_festival", |s| s.siege_manor_festival_us),
        ("aoi_refresh", |s| s.aoi_refresh_us),
        ("clan_siege_structs", |s| s.clan_siege_structs_us),
        ("sqlite_writes", |s| s.sqlite_writes_us),
    ];
    println!(
        "{:<24} {:>9} {:>9} {:>9} | {:>9} {:>9} {:>9}",
        "subsystem", "all_avg", "all_p95", "all_max", "1hz_avg", "1hz_p95", "1hz_max"
    );
    for &(name, extract) in subsystems {
        let av: Vec<u64> = samples.iter().map(extract).collect();
        let hv: Vec<u64> = base_due.iter().map(|s| extract(s)).collect();
        let a = summarize_us(&av);
        let h = summarize_us(&hv);
        println!(
            "{name:<24} {:>8.3}m {:>8.3}m {:>8.3}m | {:>8.3}m {:>8.3}m {:>8.3}m",
            a.avg_ms, a.p95_ms, a.max_ms, h.avg_ms, h.p95_ms, h.max_ms
        );
    }

    let mut worst: Vec<(usize, &TickPhaseTimings)> = samples.iter().enumerate().collect();
    worst.sort_by(|a, b| b.1.total_us.cmp(&a.1.total_us));
    println!("Top 5 slowest ticks:");
    for (idx, t) in worst.into_iter().take(5) {
        println!(
            "  tick#{idx} (1hz={}) total={:.3}ms hot={:.3} combat={:.3} b_combat={:.3} wander={:.3} b_lw={:.3} b_sync={:.3} aoi={:.3} css={:.3} sql={:.3} hot_b={} trk_b={}",
            t.was_base_due,
            t.total_us as f64 / 1000.0,
            t.hot_world_us as f64 / 1000.0,
            t.combat_skills_effects_us as f64 / 1000.0,
            t.bots_combat_us as f64 / 1000.0,
            t.npc_wander_us as f64 / 1000.0,
            t.bots_living_world_us as f64 / 1000.0,
            t.bots_sync_visible_us as f64 / 1000.0,
            t.aoi_refresh_us as f64 / 1000.0,
            t.clan_siege_structs_us as f64 / 1000.0,
            t.sqlite_writes_us as f64 / 1000.0,
            t.hot_bots,
            t.tracked_bots,
        );
    }
    (all_s, hz_s)
}

#[cfg(feature = "bots")]
fn top_bot_clusters(db_path: &Path, max_clusters: usize) -> Vec<(i32, i32, i32)> {
    let conn = rusqlite::Connection::open_with_flags(
        db_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .expect("open temp db read-only");
    let mut stmt = conn
        .prepare("SELECT locX, locY, locZ FROM characters WHERE username LIKE ?1")
        .expect("prepare cluster query");
    let mut buckets: HashMap<(i32, i32), (usize, i64, i64, i64)> = HashMap::new();
    let rows = stmt
        .query_map(["bot_pop_%"], |row| {
            Ok((
                row.get::<_, i32>(0)?,
                row.get::<_, i32>(1)?,
                row.get::<_, i32>(2)?,
            ))
        })
        .expect("query bot locs");
    for row in rows {
        let (x, y, z) = row.expect("read bot loc");
        let key = (x.div_euclid(4096), y.div_euclid(4096));
        let e = buckets.entry(key).or_default();
        e.0 += 1;
        e.1 += i64::from(x);
        e.2 += i64::from(y);
        e.3 += i64::from(z);
    }
    let mut ranked: Vec<((i32, i32), (usize, i64, i64, i64))> = buckets.into_iter().collect();
    ranked.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then_with(|| a.0.cmp(&b.0)));
    ranked
        .into_iter()
        .take(max_clusters)
        .map(|(_, (cnt, sx, sy, sz))| {
            let c = cnt as i64;
            ((sx / c) as i32, (sy / c) as i32, (sz / c) as i32)
        })
        .collect()
}

fn base_server_config(data_dir: &Path, db_path: &Path, bots_enabled: bool) -> ServerConfig {
    let mut cfg = ServerConfig::default();
    cfg.runtime.data_dir = data_dir.to_path_buf();
    cfg.storage.db_path = db_path.to_path_buf();
    cfg.storage.checkpoint_interval_ms = 0;
    cfg.observer.enabled = false;
    cfg.runtime.tick_hz = TICK_HZ;
    cfg.sieges.enabled = true;
    cfg.seven_signs.enabled = true;
    cfg.clan_simulation.enabled = bots_enabled;
    cfg.clan_wars.enabled = true;
    cfg.bot_population.enabled = bots_enabled;
    if bots_enabled {
        cfg.bot_population.starter_bots_per_race = 200; // 200 * 5 = 1,000 real bots
        cfg.bot_population.max_bots = 1000;
        cfg.bot_population.max_playing_population = 1000;
        cfg.bot_population.activation_radius = 7600.0;
        cfg.bot_population.background_resolver_enabled = true;
        cfg.bot_population.background_party_enabled = true;
        cfg.bot_population.opportunistic_raids_enabled = true;
    }
    cfg
}

fn connect_players(
    count: usize,
    game_port: u16,
    admissions: &SessionAdmissionBook,
    store: &Arc<Mutex<WorldStore>>,
) -> Vec<BenchPlayerClient> {
    let races: &[(i32, i32)] = &[(0, 0), (1, 18), (2, 31), (3, 44), (4, 53)];
    (0..count)
        .map(|i| {
            let (race, cls) = races[i % races.len()];
            let acc = format!("headless_{}", i + 1);
            let name = format!("HeadlessChar{}", i + 1);
            BenchPlayerClient::connect_and_enter(
                game_port,
                admissions,
                store,
                &acc,
                &name,
                race,
                cls,
                (i as i32) + 1,
            )
        })
        .collect()
}

fn assert_tick_budget(label: &str, all_s: Stats, hz_s: Stats) {
    assert!(
        all_s.p95_ms.is_finite() && all_s.p95_ms >= 0.0,
        "{label} ALL p95 must be finite non-negative, got {}",
        all_s.p95_ms
    );
    assert!(
        hz_s.p95_ms.is_finite() && hz_s.p95_ms >= 0.0,
        "{label} 1Hz p95 must be finite non-negative, got {}",
        hz_s.p95_ms
    );
    #[cfg(not(debug_assertions))]
    {
        assert!(
            all_s.p95_ms < P95_BUDGET_MS,
            "{label} ALL p95 {:.3}ms >= {P95_BUDGET_MS}ms",
            all_s.p95_ms
        );
        assert!(
            hz_s.p95_ms < P95_BUDGET_MS,
            "{label} 1Hz p95 {:.3}ms >= {P95_BUDGET_MS}ms",
            hz_s.p95_ms
        );
    }
    #[cfg(debug_assertions)]
    println!(
        "{label}: debug mode (opt-level=0) skips strict 50ms release p95 budget (ALL p95={:.3}ms, 1Hz p95={:.3}ms)",
        all_s.p95_ms, hz_s.p95_ms
    );
}

fn run_measured_loop(
    gs: &GameServer,
    players: &mut [BenchPlayerClient],
    start_vnow: u64,
) -> Vec<TickPhaseTimings> {
    let total_ticks = (MEASURE_VIRTUAL_SECS * u64::from(TICK_HZ)) as usize;
    let mut samples = Vec::with_capacity(total_ticks);
    for i in 0..total_ticks {
        if i % 16 == 0 {
            let dir = if (i / 16) % 2 == 0 { 120.0 } else { -120.0 };
            gs.bench_nudge_players(dir, 0.0);
        }
        let t_ms = start_vnow + ((i as u64) * 1_000) / u64::from(TICK_HZ);
        if let Some(s) = gs.step_tick_manual(DT_SEC, t_ms) {
            samples.push(s);
        }
        if i % 32 == 0 {
            for p in players.iter_mut() {
                p.drain_nonblocking();
            }
        }
    }
    samples
}

#[test]
fn layer1_33k_npcs_zero_bots_tick_budget() {
    let tmp = TempDirGuard::new("layer1");
    let root = repo_root();
    let data_dir = root.join("data");
    let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load C4 world data"));
    let db_path = tmp.path().join("layer1.sqlite");
    let (mut store, _recovery) = WorldStore::open(&db_path).expect("open fresh store");
    store.set_world_data(Arc::clone(&world_data));
    let store = Arc::new(Mutex::new(store));
    let admissions = SessionAdmissionBook::new();
    let cfg = base_server_config(&data_dir, &db_path, false);
    let sim_cfg = SimulationConfig::from_server(&cfg);
    let opts = GameServerOptions {
        hostname: "127.0.0.1".to_string(),
        port: 0,
        protocol: GAME_PROTOCOL,
        tick_hz: TICK_HZ,
        aoi_radius: AOI_RADIUS,
        checkpoint_interval_ms: 0,
        show_monster_level: true,
        ..GameServerOptions::default()
    };
    let mut gs = GameServer::start_manual_with_sim(
        opts,
        world_data,
        Arc::clone(&store),
        admissions.clone(),
        sim_cfg,
    )
    .expect("start manual GameServer");
    let mut players = connect_players(5, gs.local_port(), &admissions, &store);

    let warmup_start = Instant::now();
    let mut vnow = 1_000u64;
    for _ in 0..3 {
        let _ = gs.step_tick_manual(DT_SEC, vnow);
        vnow += 1_000;
    }
    let warmup_ms = warmup_start.elapsed().as_millis() as u64;

    let samples = run_measured_loop(&gs, &mut players, vnow);
    drop(players);
    gs.close();

    let (all_s, hz_s) = print_report("Layer 1 (0 bots, 33k+ NPCs, 5 moving players)", &samples, warmup_ms);
    let last = samples.last().copied().expect("non-empty samples");
    assert_eq!(last.bots_total, 0, "Layer 1 negative control: bots must be 0");
    assert!(last.npc_count >= 30_000, "expected >=30k NPCs, got {}", last.npc_count);
    assert_eq!(last.players_online, 5, "expected 5 online players");
    assert_tick_budget("Layer 1", all_s, hz_s);
}

#[cfg(feature = "bots")]
#[test]
fn living_world_1000_bots_33k_npcs_tick_budget() {
    let tmp = TempDirGuard::new("1000bots");
    let root = repo_root();
    let data_dir = root.join("data");
    let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load C4 world data"));
    let db_path = tmp.path().join("bots1000.sqlite");
    let (mut store, _recovery) = WorldStore::open(&db_path).expect("open fresh store");
    store.set_world_data(Arc::clone(&world_data));
    let store = Arc::new(Mutex::new(store));
    let admissions = SessionAdmissionBook::new();
    let cfg = base_server_config(&data_dir, &db_path, true);
    let sim_cfg = SimulationConfig::from_server(&cfg);
    let has_geodata_files = sim_cfg
        .geodata_dir
        .read_dir()
        .map(|it| it.filter_map(Result::ok).any(|e| e.path().extension().is_some_and(|x| x == "l2j")))
        .unwrap_or(false);

    let opts = GameServerOptions {
        hostname: "127.0.0.1".to_string(),
        port: 0,
        protocol: GAME_PROTOCOL,
        tick_hz: TICK_HZ,
        aoi_radius: AOI_RADIUS,
        checkpoint_interval_ms: 0,
        show_monster_level: true,
        ..GameServerOptions::default()
    };
    let mut gs = GameServer::start_manual_with_sim(
        opts,
        world_data,
        Arc::clone(&store),
        admissions.clone(),
        sim_cfg,
    )
    .expect("start manual GameServer");
    let mut players = connect_players(12, gs.local_port(), &admissions, &store);

    // Warm-up: let LivingWorld::drain_pending_spawns create 1,000 real bots
    // (MAX_SPAWNS_PER_TICK = 8 -> ~126 1Hz steps) with zero SQL outcome seeding.
    let warmup_start = Instant::now();
    let mut vnow = 1_000u64;
    let mut last_warm = TickPhaseTimings::default();
    for _ in 0..200 {
        if let Some(s) = gs.step_tick_manual(DT_SEC, vnow) {
            last_warm = s;
        }
        vnow += 1_000;
        for p in &mut players {
            p.drain_nonblocking();
        }
        if last_warm.bots_total >= 1000 {
            break;
        }
    }

    // Read-only cluster discovery so observers stand at the actual busiest hubs/spots
    // where LivingWorld placed the 1,000 bots (Giran, Dion, Gludio, top hunting spots).
    let clusters = top_bot_clusters(&db_path, players.len());
    let moved = gs.bench_spread_players_to_coords(&clusters);
    println!("Spread {moved}/{} real players to top bot clusters: {:?}", players.len(), clusters);

    // Settle a few 1Hz ticks so hot/cold promotion + geodata worker load all active regions.
    for _ in 0..4 {
        if let Some(s) = gs.step_tick_manual(DT_SEC, vnow) {
            last_warm = s;
        }
        vnow += 1_000;
    }
    if has_geodata_files {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut prev_geo = last_warm.geo_regions_loaded;
        while Instant::now() < deadline {
            if let Some(s) = gs.step_tick_manual(DT_SEC, vnow) {
                last_warm = s;
            }
            vnow += 1_000;
            if last_warm.geo_regions_loaded >= 4 && last_warm.geo_regions_loaded == prev_geo {
                break;
            }
            prev_geo = last_warm.geo_regions_loaded;
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let warmup_ms = warmup_start.elapsed().as_millis() as u64;

    // Measured loop: ZERO external sleeps. 65 virtual seconds at 32 Hz = 2,080 ticks.
    let samples = run_measured_loop(&gs, &mut players, vnow);
    drop(players);
    gs.close();

    let (all_s, hz_s) = print_report(
        "1000 Living Bots + 33k+ NPCs + 12 moving players at top clusters",
        &samples,
        warmup_ms,
    );
    let first = samples.first().copied().expect("non-empty samples");
    let last = samples.last().copied().expect("non-empty samples");
    let min_npcs = samples.iter().map(|s| s.npc_count).min().unwrap_or(first.npc_count);
    let peak_hot = samples.iter().map(|s| s.hot_bots).max().unwrap_or(0);
    let peak_tracked = samples.iter().map(|s| s.tracked_bots).max().unwrap_or(0);
    println!("pve_npc_delta={} (first={} min={} last={})", first.npc_count.saturating_sub(min_npcs), first.npc_count, min_npcs, last.npc_count);

    assert!(last.npc_count >= 30_000, "expected >=30k NPCs, got {}", last.npc_count);
    assert!(
        min_npcs < first.npc_count,
        "positive control: expected live PvE bot kills to reduce active NPC count (first={}, min={min_npcs})",
        first.npc_count
    );
    assert!(
        last.bots_total >= 950,
        "expected >=950 live bots (target 1000), got {}",
        last.bots_total
    );
    assert_eq!(last.players_online, 12, "expected 12 online players");
    assert!(peak_hot >= 100, "positive control: expected >=100 hot_bots at top clusters, got {peak_hot}");
    assert!(
        peak_tracked >= 50,
        "positive control: expected >=50 tracked_bots synced into hot_world/AoI, got {peak_tracked}"
    );
    if has_geodata_files {
        assert!(
            last.geo_regions_loaded > 0,
            "positive control: expected real geodata regions loaded"
        );
    }
    assert_tick_budget("1000-bot", all_s, hz_s);
}
