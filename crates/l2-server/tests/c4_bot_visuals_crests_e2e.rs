#![forbid(unsafe_code)]
#![cfg(feature = "bots")]
//! Unseeded live TCP E2E oracle for Layer 2 bot visual diversity (`P3-07`),
//! real clan/alliance crests from `data/crests/`, and bot shop/craft titles
//! (`P3-06`).
//!
//! Runs against a freshly bootstrapped isolated temp SQLite database and
//! ephemeral ports with **zero SQL writes** (SQLite is opened strictly
//! `SQLITE_OPEN_READ_ONLY`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use l2_c4_protocol::crypto::C4XorCipher;
use l2_c4_protocol::framing::frame_packet;
use l2_c4_protocol::wire::{PacketReader, PacketWriter};
use l2_clan_core::bmp_to_dxt1_dds;
use l2_cold_resolver_core::clan_core_services::validate_bmp_header;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::Value;

const GAME_PROTOCOL: i32 = 656;
const IO_TIMEOUT: Duration = Duration::from_secs(6);
const READY_TIMEOUT: Duration = Duration::from_secs(60);
const BOT_CLAN_LV3_TIMEOUT: Duration = Duration::from_secs(360);
const GIRAN_CENTER: (i32, i32, i32) = (81_920, 148_000, -3_464);
const GRAND_MASTER_HANNAVALT_ID: i32 = 7109;
const GRAND_MASTER_HANNAVALT_LOC: (i32, i32, i32) = (85_655, 146_471, -3_399);

const TEST_INI: &str = r#"
[General]
; Keep hunters in range of the level 60 Bloody Queen, the only source
; of the Blood Mark for clan level 3. Clans still pay for every promotion.
maxLevel = 64
progressionPreset = x50
expRate = 180.0
spRate = 500.0
adenaRate = 100.0
dropChanceRate = 1.0

[BotPopulation]
enabled = true
backgroundResolverEnabled = true
opportunisticRaidsEnabled = false
pvpAggression = 0
maxPlayingPopulation = 200
maxBots = 200
starterBotsPerRace = 20
; A Blood Mark expedition requires a tank, healer and buffer together.
classMix = humanFighter:10,humanMystic:8,elfFighter:18,elfMystic:12,darkFighter:18,darkMystic:14,orcMystic:12,dwarf:4

[ClanSimulation]
enabled = true
; Recruit established hunters across the full population so mark
; drops can be deposited by members instead of sitting outside a clan.
maxBotClans = 16
maxBotMemberShare = 1.0
founderMinLevel = 40
founderQuorum = 8
founderMinPartyHistory = 0
founderTopShare = 1.0
existingClanSuitabilityThreshold = 0.0
resolveBatchSize = 200
strategicManagementEnabled = false
resolveIntervalMs = 2000

[WorldObserver]
enabled = true
"#;

const STDERR_FORBIDDEN: &[&str] = &[
    "panicked at",
    "panic:",
    "sqlite_busy",
    "sqlite_locked",
    "database is locked",
    "failed to backfill",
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
            "l2_bot_visuals_e2e_{tag}_{}_{}_{nanos}",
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

struct ServerGuard {
    child: Option<Child>,
    game_port: u16,
    observer_port: u16,
    db_path: PathBuf,
    stderr_path: PathBuf,
}

impl ServerGuard {
    fn spawn(tag: &str, dir: &TempDirGuard) -> Self {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("resolve repo root");
        let data_dir = repo_root.join("data");
        let default_ini = repo_root.join("config").join("default.ini");
        let override_ini = dir.path.join(format!("{tag}.ini"));
        let db_path = dir.path.join(format!("{tag}.sqlite"));
        let ready_file = dir.path.join(format!("{tag}.ready.json"));
        let stderr_path = dir.path.join(format!("{tag}.stderr.log"));
        fs::write(&override_ini, TEST_INI).expect("write override ini");
        let stderr_file = fs::File::create(&stderr_path).expect("create stderr log");

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_l2-server"));
        cmd.env_remove("L2NODE_SHARED_CONFIG_FILE")
            .env("L2NODE_CONFIG_FILE", &override_ini)
            .env("L2NODE_WORLD_TIME_SCALE", "100.0")
            .arg("--config")
            .arg(&default_ini)
            .arg("--data-dir")
            .arg(&data_dir)
            .arg("--db-path")
            .arg(&db_path)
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

        let mut child = cmd.spawn().expect("spawn l2-server");
        let deadline = Instant::now() + READY_TIMEOUT;
        let (game_port, observer_port) = loop {
            if let Ok(raw) = fs::read_to_string(&ready_file)
                && let Ok(v) = serde_json::from_str::<Value>(&raw)
            {
                let gp = v.get("gamePort").and_then(Value::as_u64).unwrap_or(0) as u16;
                let op = v.get("observerPort").and_then(Value::as_u64).unwrap_or(0) as u16;
                if gp > 0 && op > 0 {
                    break (gp, op);
                }
            }
            if let Some(status) = child.try_wait().expect("poll child") {
                let err = fs::read_to_string(&stderr_path).unwrap_or_default();
                panic!("l2-server exited early ({status}): {err}");
            }
            assert!(Instant::now() < deadline, "timed out waiting for ready file");
            std::thread::sleep(Duration::from_millis(50));
        };

        Self {
            child: Some(child),
            game_port,
            observer_port,
            db_path,
            stderr_path,
        }
    }

    fn stop(&mut self) -> String {
        if let Some(mut child) = self.child.take() {
            drop(child.stdin.take());
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if child.try_wait().ok().flatten().is_some() {
                    break;
                }
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        fs::read_to_string(&self.stderr_path).unwrap_or_default()
    }
}

impl Drop for ServerGuard {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("resolve repo root")
        .to_path_buf()
}

fn open_db_ro(db_path: &Path) -> Connection {
    Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .expect("open SQLite read-only")
}

struct LiveClient {
    stream: TcpStream,
    xor: C4XorCipher,
    actor_id: i32,
    logged: Vec<Vec<u8>>,
}

impl LiveClient {
    fn login_direct(game_port: u16, account: &str, char_name: &str) -> Self {
        let mut stream = TcpStream::connect(("127.0.0.1", game_port)).expect("connect game");
        stream
            .set_read_timeout(Some(Duration::from_millis(250)))
            .unwrap();
        stream.set_nodelay(true).unwrap();

        let mut pv = PacketWriter::new(0x00);
        pv.write_d(GAME_PROTOCOL);
        Self::write_raw_frame(&mut stream, &pv.finish(true));

        let init = Self::read_raw_frame(&mut stream, IO_TIMEOUT).expect("KeyPacket (0x00)");
        assert!(init.first().copied() == Some(0x00) && init.len() >= 10);
        let mut key = [0u8; 8];
        key.copy_from_slice(&init[2..10]);
        let mut xor = C4XorCipher::new(key);
        if key != [0u8; 8] {
            xor.enable();
        }

        let mut client = Self {
            stream,
            xor,
            actor_id: 0,
            logged: Vec::new(),
        };

        let mut al = PacketWriter::new(0x08);
        al.write_s(account)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0);
        client.send(&al.finish(false));

        let csi = client
            .wait_opcode(0x13, IO_TIMEOUT)
            .expect("CharSelectInfo (0x13)");
        let count = i32::from_le_bytes([csi[1], csi[2], csi[3], csi[4]]);
        if count == 0 {
            // Human intentionally chooses (hair=0, hair_color=0, face=0) so we
            // verify bot appearance backfill never alters a human player row.
            let mut cc = PacketWriter::new(0x0b);
            cc.write_s(char_name)
                .write_d(0)
                .write_d(0)
                .write_d(0)
                .write_d(40)
                .write_d(43)
                .write_d(30)
                .write_d(21)
                .write_d(11)
                .write_d(25)
                .write_d(0)
                .write_d(0)
                .write_d(0);
            client.send(&cc.finish(false));
            let _ = client
                .wait_opcode(0x19, IO_TIMEOUT)
                .expect("CharCreateOk (0x19)");
            let _ = client
                .wait_opcode(0x13, IO_TIMEOUT)
                .expect("CharSelectInfo after create");
        }

        let mut sel = PacketWriter::new(0x0d);
        sel.write_d(0).write_h(0).write_d(0).write_d(0).write_d(0);
        client.send(&sel.finish(false));
        let _ = client
            .wait_opcode(0x15, IO_TIMEOUT)
            .expect("CharSelected (0x15)");

        client.send(&PacketWriter::new(0x03).finish(false));
        let ui = client
            .wait_opcode(0x04, IO_TIMEOUT)
            .expect("UserInfo (0x04)");
        client.actor_id = i32::from_le_bytes([ui[17], ui[18], ui[19], ui[20]]);
        client.pump(Duration::from_millis(300));
        client
    }

    fn write_raw_frame(stream: &mut TcpStream, body: &[u8]) {
        let framed = frame_packet(body).expect("frame packet");
        stream.write_all(&framed).expect("write frame");
    }

    fn read_raw_frame(stream: &mut TcpStream, timeout: Duration) -> Option<Vec<u8>> {
        let deadline = Instant::now() + timeout;
        let mut hdr = [0u8; 2];
        let mut got = 0;
        while got < 2 {
            match stream.read(&mut hdr[got..]) {
                Ok(0) => return None,
                Ok(n) => got += n,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if Instant::now() >= deadline {
                        return None;
                    }
                }
                Err(_) => return None,
            }
        }
        let len = u16::from_le_bytes(hdr) as usize;
        if len < 2 {
            return None;
        }
        let mut body = vec![0u8; len - 2];
        let mut off = 0;
        while off < body.len() {
            match stream.read(&mut body[off..]) {
                Ok(0) => return None,
                Ok(n) => off += n,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if Instant::now() >= deadline {
                        return None;
                    }
                }
                Err(_) => return None,
            }
        }
        Some(body)
    }

    fn send(&mut self, body: &[u8]) {
        let mut enc = body.to_vec();
        self.xor.encrypt_in_place(&mut enc);
        Self::write_raw_frame(&mut self.stream, &enc);
    }

    fn send_bypass(&mut self, cmd: &str) {
        let mut w = PacketWriter::new(0x21);
        w.write_s(cmd);
        self.send(&w.finish(false));
    }

    fn say_all(&mut self, text: &str) {
        let mut w = PacketWriter::new(0x38);
        w.write_s(text).write_d(0);
        self.send(&w.finish(false));
    }

    fn action(&mut self, obj_id: i32, x: i32, y: i32, z: i32) {
        let mut w = PacketWriter::new(0x04);
        w.write_d(obj_id).write_d(x).write_d(y).write_d(z).write_c(0);
        self.send(&w.finish(false));
    }

    fn pump(&mut self, dur: Duration) {
        let deadline = Instant::now() + dur;
        while Instant::now() < deadline {
            if let Some(mut body) = Self::read_raw_frame(&mut self.stream, Duration::from_millis(80))
            {
                self.xor.decrypt_in_place(&mut body);
                self.logged.push(body);
            }
        }
    }

    fn wait_opcode(&mut self, op: u8, timeout: Duration) -> Option<Vec<u8>> {
        let start = self.logged.len();
        self.wait_opcode_from(start, op, timeout)
    }

    fn wait_opcode_from(&mut self, from: usize, op: u8, timeout: Duration) -> Option<Vec<u8>> {
        let deadline = Instant::now() + timeout;
        let mut cursor = from;
        while Instant::now() < deadline {
            while cursor < self.logged.len() {
                if self.logged[cursor].first().copied() == Some(op) {
                    return Some(self.logged[cursor].clone());
                }
                cursor += 1;
            }
            if let Some(mut body) =
                Self::read_raw_frame(&mut self.stream, Duration::from_millis(120))
            {
                self.xor.decrypt_in_place(&mut body);
                self.logged.push(body);
            }
        }
        None
    }

    fn open_admin(&mut self) {
        let from = self.logged.len();
        self.say_all(".admin");
        let _ = self
            .wait_opcode_from(from, 0x0f, IO_TIMEOUT)
            .expect(".admin HTML");
        let _ = self.wait_opcode_from(from, 0x25, Duration::from_millis(300));
    }

    fn teleport(&mut self, loc: (i32, i32, i32)) -> usize {
        let from = self.logged.len();
        self.send_bypass(&format!("admin-teleport {} {} {}", loc.0, loc.1, loc.2));
        let _ = self
            .wait_opcode_from(from, 0x28, IO_TIMEOUT)
            .expect("TeleportToLocation (0x28)");
        let app_from = self.logged.len();
        self.send(&PacketWriter::new(0x30).finish(false));
        let _ = self
            .wait_opcode_from(app_from, 0x04, IO_TIMEOUT)
            .expect("UserInfo after Appearing (0x30)");
        self.pump(Duration::from_millis(450));
        from
    }
}

#[derive(Debug, Clone)]
struct CharInfoVisuals {
    char_id: i32,
    name: String,
    sex: i32,
    hair: i32,
    hair_color: i32,
    face: i32,
    clan_id: i32,
    clan_crest_id: i32,
    ally_id: i32,
    ally_crest_id: i32,
}

fn decode_char_info_visuals(buf: &[u8]) -> Option<CharInfoVisuals> {
    if buf.first().copied() != Some(0x03) || buf.len() < 40 {
        return None;
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let _x = r.read_d().ok()?;
    let _y = r.read_d().ok()?;
    let _z = r.read_d().ok()?;
    let _boat = r.read_d().ok()?;
    let char_id = r.read_d().ok()?;
    let name = r.read_s().ok()?;
    // 28 ints: race(0), sex(1), class(2), ..., swim_speeds(27)
    let mut pre = [0i32; 28];
    for slot in &mut pre {
        *slot = r.read_d().ok()?;
    }
    let sex = pre[1];
    // 4 doubles: move_mult, atk_spd_mult, radius, size
    for _ in 0..4 {
        r.read_f().ok()?;
    }
    let hair = r.read_d().ok()?;
    let hair_color = r.read_d().ok()?;
    let face = r.read_d().ok()?;
    let _title = r.read_s().ok()?;
    let clan_id = r.read_d().ok()?;
    let clan_crest_id = r.read_d().ok()?;
    let ally_id = r.read_d().ok()?;
    let ally_crest_id = r.read_d().ok()?;
    Some(CharInfoVisuals {
        char_id,
        name,
        sex,
        hair,
        hair_color,
        face,
        clan_id,
        clan_crest_id,
        ally_id,
        ally_crest_id,
    })
}

fn decode_shop_msg(buf: &[u8]) -> Option<(u8, i32, String)> {
    let op = buf.first().copied()?;
    if !matches!(op, 0x9c | 0xb9 | 0xdb) || buf.len() < 7 {
        return None;
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let actor_id = r.read_d().ok()?;
    let title = r.read_s().ok()?;
    Some((op, actor_id, title))
}

fn decode_npc_info_id_and_loc(buf: &[u8]) -> Option<(i32, i32, i32, i32, i32)> {
    if buf.first().copied() != Some(0x16) || buf.len() < 32 {
        return None;
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let obj_id = r.read_d().ok()?;
    let npc_type_id = r.read_d().ok()?;
    let _attackable = r.read_d().ok()?;
    let x = r.read_d().ok()?;
    let y = r.read_d().ok()?;
    let z = r.read_d().ok()?;
    Some((obj_id, npc_type_id, x, y, z))
}

fn decode_pledge_info_update(buf: &[u8]) -> Option<(i32, i32, i32, i32, i32)> {
    if buf.first().copied() != Some(0x88) || buf.len() < 45 {
        return None;
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let clan_id = r.read_d().ok()?;
    let crest_id = r.read_d().ok()?;
    let level = r.read_d().ok()?;
    let _castle = r.read_d().ok()?;
    let _ch = r.read_d().ok()?;
    let _u1 = r.read_d().ok()?;
    let _leader_lv = r.read_d().ok()?;
    let _dissolving = r.read_d().ok()?;
    let _u2 = r.read_d().ok()?;
    let ally_id = r.read_d().ok()?;
    let _ally_name = r.read_s().ok()?;
    let ally_crest_id = r.read_d().ok()?;
    Some((clan_id, crest_id, level, ally_id, ally_crest_id))
}

fn decode_crest_reply(buf: &[u8], expected_op: u8) -> Option<(i32, Vec<u8>)> {
    if buf.first().copied() != Some(expected_op) || buf.len() < 9 {
        return None;
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let crest_id = r.read_d().ok()?;
    let len = r.read_d().ok()?;
    if len < 0 || 9 + len as usize > buf.len() {
        return None;
    }
    let bytes = buf[9..9 + len as usize].to_vec();
    Some((crest_id, bytes))
}

fn load_real_crest_set(kind: &str) -> HashSet<Vec<u8>> {
    let dir = repo_root().join("data/crests").join(kind);
    let mut set = HashSet::new();
    for entry in fs::read_dir(&dir).expect("read data/crests dir") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|e| e.to_str()) == Some("bmp") {
            set.insert(fs::read(&path).expect("read crest bmp"));
        }
    }
    set
}

#[test]
fn c4_bot_visuals_crests_and_shop_titles_live_e2e() {
    let dir = TempDirGuard::new("visuals");
    let mut server = ServerGuard::spawn("visuals", &dir);
    let _observer_port = server.observer_port;
    let real_clan_bmps = load_real_crest_set("clan");
    assert_eq!(real_clan_bmps.len(), 240);

    // Wait for organically formed/leveled bot clans (zero SQL writes).
    let deadline = Instant::now() + BOT_CLAN_LV3_TIMEOUT;
    let ro = open_db_ro(&server.db_path);
    let (lv3_clan_id, lv3_crest_id) = loop {
        let ready = ro
            .query_row(
                "SELECT c.id, c.crestId \
                 FROM clans c JOIN bot_life_state l ON l.characterId = c.leaderId \
                 WHERE c.level >= 3 AND c.crestId >= 268435456 ORDER BY c.id LIMIT 1",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i32>(1)?)),
            )
            .optional()
            .expect("read bot clan crest progress");
        if let Some(row) = ready {
            break row;
        }
        if Instant::now() >= deadline {
            let (clans, level, holders, banked): (i64, i64, i64, i64) = ro
                .query_row(
                    "SELECT COUNT(*), COALESCE(MAX(level), 0), \
                     (SELECT COUNT(DISTINCT characterId) FROM items WHERE selfId = 1419), \
                     (SELECT COUNT(*) FROM clan_warehouse_items WHERE selfId = 1419) FROM clans",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .expect("read clan levels and Blood Mark progress");
            panic!(
                "no organic level 3+ bot crest: clans={clans}, highest level={level}, \
                 Blood Mark holders={holders}, warehouse stacks={banked}"
            );
        }
        std::thread::sleep(Duration::from_millis(500));
    };

    // At x100 the leader can leave the saved location before Appearing. Use
    // the actual roster, preferring seated merchants, and include CharInfo
    // already received in Giran. Identify members independently of wire clan IDs.
    let members = ro
        .prepare(
            "SELECT l.characterId FROM bot_life_state l \
             JOIN characters c ON c.id = l.characterId WHERE c.clanId = ?1 \
             ORDER BY (l.activity = 'merchant') DESC, l.characterId",
        )
        .expect("prepare bot clan roster")
        .query_map([lv3_clan_id], |r| r.get::<_, i32>(0))
        .expect("read bot clan roster")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("bot clan member IDs");
    assert!(!members.is_empty(), "empty bot roster for clan {lv3_clan_id}");

    let mut client = LiveClient::login_direct(server.game_port, "visual_tester", "CrestTester");
    client.open_admin();

    // 1. Enter Giran and collect CharInfo (0x03) + shop title packets for spawned bots.
    let giran_from = client.teleport(GIRAN_CENTER);
    client.pump(Duration::from_millis(1200));

    // 2. Real in-game alliance creation & RequestAllyCrest (0x88) -> AllyCrest (0xae)
    //    while safely in Giran before visiting high-level hunting zones.
    client.send_bypass("admin-set-level 50");
    client.send_bypass("admin-give-sp CrestTester 10000000");
    client.send_bypass("admin-give-adena CrestTester 20000000");
    for proof_id in [1419, 3874, 3870] {
        client.send_bypass(&format!("admin-give-item CrestTester {proof_id} 1"));
    }
    client.pump(Duration::from_millis(500));

    let npc_from = client.teleport(GRAND_MASTER_HANNAVALT_LOC);
    let hannavalt = client.logged[npc_from..]
        .iter()
        .filter_map(|p| decode_npc_info_id_and_loc(p))
        .find(|&(_, npc_type, _, _, _)| npc_type == 1_000_000 + GRAND_MASTER_HANNAVALT_ID)
        .expect("Grand Master Hannavalt (7109) NpcInfo");
    // First Action selects the NPC; second Action opens its HTML dialog.
    let talk_from = client.logged.len();
    client.action(hannavalt.0, hannavalt.2, hannavalt.3, hannavalt.4);
    client.pump(Duration::from_millis(120));
    if !client.logged[talk_from..].iter().any(|p| p.first().copied() == Some(0x0f)) {
        client.action(hannavalt.0, hannavalt.2, hannavalt.3, hannavalt.4);
    }
    let _ = client
        .wait_opcode_from(talk_from, 0x0f, IO_TIMEOUT)
        .expect("7109 HTML");

    client.send_bypass("clan create WireCrestClan");
    client.pump(Duration::from_millis(400));
    for _ in 0..5 {
        client.send_bypass("clan level-up");
        client.pump(Duration::from_millis(250));
    }
    client.send_bypass("clan ally-create WireCrestAlly");
    client.pump(Duration::from_millis(400));

    let ally_bmp = fs::read(repo_root().join("data/crests/ally/crest-001.bmp"))
        .expect("read real ally crest BMP");
    assert!(validate_bmp_header(&ally_bmp, "ally").is_ok());
    let up_from = client.logged.len();
    let mut set_ally = PacketWriter::new(0x87);
    set_ally.write_d(ally_bmp.len() as i32).write_b(&ally_bmp);
    client.send(&set_ally.finish(false));
    let info_pkt = client
        .wait_opcode_from(up_from, 0x88, IO_TIMEOUT)
        .expect("PledgeShowInfoUpdate (0x88) after ally crest upload");
    let (_, _, clan_lv, ally_id, ally_crest_id) =
        decode_pledge_info_update(&info_pkt).expect("decode PledgeShowInfoUpdate");
    assert_eq!(clan_lv, 5, "player clan must be level 5");
    assert!(ally_id > 0 && ally_crest_id >= 0x1000_0000);

    let ally_req_from = client.logged.len();
    let mut ally_req = PacketWriter::new(0x88);
    ally_req.write_d(ally_crest_id);
    client.send(&ally_req.finish(false));
    let ally_pkt = client
        .wait_opcode_from(ally_req_from, 0xae, IO_TIMEOUT)
        .expect("AllyCrest (0xae)");
    let (reply_ally_id, wire_ally_bytes) =
        decode_crest_reply(&ally_pkt, 0xae).expect("decode AllyCrest");
    assert_eq!(reply_ally_id, ally_crest_id);
    let expected_ally_dds = bmp_to_dxt1_dds(&ally_bmp).expect("transcode ally BMP to DXT1 DDS");
    assert_eq!(&wire_ally_bytes[0..4], b"DDS ");
    assert_eq!(&wire_ally_bytes[84..88], b"DXT1");
    assert_eq!(wire_ally_bytes, expected_ally_dds);

    // Negative controls: nonexistent ally crest id & cross-kind pledge crest id -> ActionFailed.
    for bad_id in [999_998, lv3_crest_id] {
        let nf = client.logged.len();
        let mut r = PacketWriter::new(0x88);
        r.write_d(bad_id);
        client.send(&r.finish(false));
        assert!(
            client.wait_opcode_from(nf, 0x25, IO_TIMEOUT).is_some(),
            "bad/cross-kind ally crest request {bad_id} must reply ActionFailed"
        );
    }

    // 3. Visit a level<3 bot clan leader (if still < 3).
    let low_clan_member_loc = ro
        .query_row(
            "SELECT c.id, c.leaderId, l.locX, l.locY, l.locZ \
             FROM clans c JOIN bot_life_state l ON l.characterId = c.leaderId \
             WHERE c.level < 3 ORDER BY c.id LIMIT 1",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .expect("read current low-level clan leader position");
    if let Some((low_cid, low_leader_id, lx, ly, lz)) = low_clan_member_loc {
        let low_from = client.teleport((lx, ly, lz));
        client.pump(Duration::from_millis(800));
        let cur_level: i32 = ro
            .query_row("SELECT level FROM clans WHERE id = ?1", [low_cid], |r| r.get(0))
            .unwrap_or(0);
        for pkt in &client.logged[low_from..] {
            if let Some(info) = decode_char_info_visuals(pkt)
                && info.char_id == low_leader_id as i32
            {
                if cur_level < 3 {
                    assert_eq!(
                        info.clan_crest_id, 0,
                        "level < 3 bot clan leader must have crest_id = 0"
                    );
                } else {
                    assert!(
                        info.clan_crest_id == 0 || info.clan_crest_id >= 0x1000_0000,
                        "bot clan leveled to {cur_level} carried invalid crest_id {}",
                        info.clan_crest_id
                    );
                }
            }
        }
    }

    let mut seen_bots: HashMap<i32, CharInfoVisuals> = HashMap::new();
    let mut seen_appearances = HashSet::new();
    let mut seen_shop_titles = Vec::new();
    let mut from = giran_from;
    let mut candidates = members.iter();
    let lv3_info = loop {
        for pkt in &client.logged[from..] {
            if let Some(info) = decode_char_info_visuals(pkt) {
                if info.char_id != client.actor_id {
                    seen_appearances.insert((info.hair, info.hair_color, info.face));
                    seen_bots.insert(info.char_id, info);
                }
            } else if let Some((_op, _actor, title)) = decode_shop_msg(pkt) {
                seen_shop_titles.push(title);
            }
        }
        if let Some(info) = members.iter().find_map(|id| seen_bots.get(id)) {
            break info;
        }
        let Some(&id) = candidates.next() else {
            panic!(
                "no CharInfo for clan {lv3_clan_id}, roster {members:?}, saw {:?}",
                seen_bots.keys()
            );
        };
        let loc = ro
            .query_row(
                "SELECT locX, locY, locZ FROM bot_life_state WHERE characterId = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .expect("current bot clan member position");
        from = client.teleport(loc);
        client.pump(Duration::from_millis(1200));
    };

    // Verify appearance bounds & diversity across all observed bots and match SQLite.
    assert!(
        seen_bots.len() >= 4,
        "expected >= 4 live bots in CharInfo, saw {}",
        seen_bots.len()
    );
    assert!(
        seen_appearances.len() >= 3,
        "expected diverse bot appearances, saw {:?}",
        seen_appearances
    );
    for info in seen_bots.values() {
        let max_hair = if info.sex == 1 { 6 } else { 4 };
        assert!(
            (0..=2).contains(&info.face),
            "bot {} face {} out of NA chargrp bounds",
            info.name,
            info.face
        );
        assert!(
            (0..=max_hair).contains(&info.hair),
            "bot {} (sex={}) hair {} out of NA hairgrp bounds 0..={max_hair}",
            info.name,
            info.sex,
            info.hair
        );
        assert!(
            (0..=3).contains(&info.hair_color),
            "bot {} hair_color {} out of bounds",
            info.name,
            info.hair_color
        );
        if info.ally_id == 0 {
            assert_eq!(
                info.ally_crest_id, 0,
                "bot {} without alliance must have ally_crest_id = 0",
                info.name
            );
        }
        let (db_face, db_hair, db_hair_color): (i32, i32, i32) = ro
            .query_row(
                "SELECT face, hair, hairColor FROM characters WHERE id = ?1",
                [i64::from(info.char_id)],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .expect("bot row in SQLite");
        assert_eq!(
            (db_face, db_hair, db_hair_color),
            (info.face, info.hair, info.hair_color),
            "CharInfo appearance must match persisted SQLite for bot {}",
            info.name
        );
    }
    // Human appearance created at (0, 0, 0) must stay untouched.
    let human_app: (i32, i32, i32) = ro
        .query_row(
            "SELECT face, hair, hairColor FROM characters WHERE id = ?1",
            [i64::from(client.actor_id)],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("human row");
    assert_eq!(human_app, (0, 0, 0), "human appearance must stay (0, 0, 0)");

    // If Giran center had no seated shop bots in AoI yet, visit a naturally opened AFK shop
    // from read-only SQLite (zero seeding) so the live shop-title check is never vacuous.
    if seen_shop_titles.is_empty() {
        let deadline = Instant::now() + Duration::from_secs(15);
        while seen_shop_titles.is_empty() && Instant::now() < deadline {
            let shop_loc: Option<(i32, i32, i32)> = ro
                .query_row(
                    "SELECT locX, locY, locZ FROM afk_trade_shops LIMIT 1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .ok()
                .or_else(|| {
                    ro.query_row(
                        "SELECT locX, locY, locZ FROM bot_life_state WHERE activity = 'merchant' LIMIT 1",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .ok()
                });
            if let Some(loc) = shop_loc {
                let s_from = client.teleport(loc);
                client.pump(Duration::from_millis(800));
                for pkt in &client.logged[s_from..] {
                    if let Some((_op, _actor, title)) = decode_shop_msg(pkt) {
                        seen_shop_titles.push(title);
                    }
                }
            } else {
                client.pump(Duration::from_millis(500));
            }
        }
    }
    assert!(
        !seen_shop_titles.is_empty(),
        "expected at least one live bot shop/craft title packet (0x9c/0xb9/0xdb)"
    );
    // Verify all observed live shop/craft titles fit 29 ASCII chars with no truncation marker.
    for title in &seen_shop_titles {
        assert!(!title.is_empty());
        assert!(title.is_ascii(), "non-ASCII shop title: {title:?}");
        assert!(
            title.len() <= 29,
            "live bot shop title {title:?} exceeds 29 chars ({})",
            title.len()
        );
        assert!(
            !title.ends_with("..."),
            "live bot shop title {title:?} looks truncated"
        );
    }

    // 4. Verify live bot clan crest in CharInfo (0x03) + RequestPledgeCrest (0x68) -> PledgeCrest (0x6c).
    assert_eq!(lv3_info.clan_id, lv3_clan_id as i32);
    assert_eq!(lv3_info.clan_crest_id, lv3_crest_id);
    assert!(lv3_info.clan_crest_id >= 0x1000_0000);

    let stored_clan_bmp: Vec<u8> = ro
        .query_row(
            "SELECT data FROM clan_crests WHERE id = ?1 AND kind = 'pledge'",
            [lv3_crest_id],
            |r| r.get(0),
        )
        .expect("stored bot clan crest BMP");
    assert!(
        validate_bmp_header(&stored_clan_bmp, "clan").is_ok(),
        "stored bot clan crest must have valid 16x12 8-bit BMP header"
    );
    assert!(
        real_clan_bmps.contains(&stored_clan_bmp),
        "stored bot clan crest must come from data/crests/clan/"
    );

    let req_from = client.logged.len();
    let mut req = PacketWriter::new(0x68);
    req.write_d(lv3_crest_id);
    client.send(&req.finish(false));
    let crest_pkt = client
        .wait_opcode_from(req_from, 0x6c, IO_TIMEOUT)
        .expect("PledgeCrest (0x6c)");
    let (reply_id, wire_bytes) = decode_crest_reply(&crest_pkt, 0x6c).expect("decode PledgeCrest");
    assert_eq!(reply_id, lv3_crest_id);
    let expected_dds = bmp_to_dxt1_dds(&stored_clan_bmp).expect("transcode real BMP to DXT1 DDS");
    assert_eq!(&wire_bytes[0..4], b"DDS ");
    assert_eq!(&wire_bytes[84..88], b"DXT1");
    assert_eq!(wire_bytes, expected_dds);

    // Negative control: unknown pledge crest id -> ActionFailed (0x25).
    let neg_from = client.logged.len();
    let mut bad_req = PacketWriter::new(0x68);
    bad_req.write_d(999_999);
    client.send(&bad_req.finish(false));
    assert!(
        client.wait_opcode_from(neg_from, 0x25, IO_TIMEOUT).is_some(),
        "unknown pledge crest must reply ActionFailed"
    );

    eprintln!(
        "[e2e] OK: bots={} distinct_appearances={} shop_titles={} lv3_clan={lv3_clan_id} lv3_crest={lv3_crest_id} ally_crest={ally_crest_id}",
        seen_bots.len(),
        seen_appearances.len(),
        seen_shop_titles.len()
    );

    drop(ro);
    let stderr = server.stop();
    let lower = stderr.to_ascii_lowercase();
    for pat in STDERR_FORBIDDEN {
        assert!(
            !lower.contains(pat),
            "forbidden stderr pattern {pat:?} found:\n{stderr}"
        );
    }
}
