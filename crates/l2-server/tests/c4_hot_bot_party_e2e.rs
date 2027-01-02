#![forbid(unsafe_code)]
#![cfg(feature = "bots")]
//! Unseeded live TCP E2E oracle for Track 4 hot player-party bot gameplay.
//!
//! Runs against a freshly bootstrapped isolated SQLite DB and ephemeral ports
//! with ZERO SQL writes (read-only SQLite checks only):
//! 1. Boots Phase A with `worldTimeScale = 100` so autonomous bots naturally
//!    hunt, level, and promote into real support (healer/buffer) + combat bots.
//! 2. Restarts Phase B on the same DB at real time (`worldTimeScale = 1`) and
//!    connects a live TCP human client.
//! 3. Verifies:
//!    - Negative control: inviting nonexistent name returns `JoinParty(0)` + sysmsg `152`.
//!    - Positive control: inviting a real naturally-promoted healer bot
//!      emits `JoinParty(1)` + `PartySmallWindowAdd (0x4f)`, casts a real buff
//!      (`MagicSkillUse 0x48` -> `MagicSkillLaunched 0x76` matching skill_id ->
//!      `AbnormalStatusUpdate 0x7f`), and does NOT spam-recast that active buff.
//!    - Positive control: real combat damage from a spawned mob triggers the
//!      support bot to heal the human player (`MagicSkillUse 0x48` -> `StatusUpdate 0x0e`
//!      increasing HP), and co-op combat kills the mob (`Attack 0x05` / `0x76`,
//!      shot-charge flash `0x48`, `Die 0x06`) with both human and bot gaining EXP
//!      through the real party split pipeline (strictly bounded below 200% solo EXP).
//!    - Positive control: inviting a naturally spawned non-merchant `shopping`/`town`
//!      bot emits the `CHAT_PARTY` town-errand prompt without leaving the party.
//!    - Disband releases party companions cleanly back to `hunting`.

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
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

const GAME_PROTOCOL: i32 = 656;
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const READY_TIMEOUT: Duration = Duration::from_secs(75);
const SHOT_SKILL_IDS: &[i32] = &[
    2039, 2047, 2061, 2150, 2151, 2152, 2153, 2154, 2155, 2156, 2157, 2158, 2159, 2160, 2161,
    2162, 2163, 2164, 2008, 2009, 2010,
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
            "l2_hot_bot_party_e2e_{tag}_{}_{}_{nanos}",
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
    fn spawn(tag: &str, dir: &TempDirGuard, db_name: &str, ini_body: &str) -> Self {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir
            .parent()
            .and_then(Path::parent)
            .expect("resolve repo root");
        let data_dir = repo_root.join("data");
        let default_ini = repo_root.join("config").join("default.ini");
        let override_ini = dir.path.join(format!("{tag}.ini"));
        let db_path = dir.path.join(db_name);
        let ready_file = dir.path.join(format!("{tag}.ready.json"));
        let stderr_path = dir.path.join(format!("{tag}.stderr.log"));
        fs::write(&override_ini, ini_body).expect("write override ini");
        let stderr_file = fs::File::create(&stderr_path).expect("create stderr log");

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_l2-server"));
        cmd.env_remove("L2NODE_SHARED_CONFIG_FILE")
            .env("L2NODE_CONFIG_FILE", &override_ini)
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
            if let Ok(raw) = fs::read_to_string(&ready_file) {
                if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                    let gp = v.get("gamePort").and_then(Value::as_u64).unwrap_or(0) as u16;
                    let op = v.get("observerPort").and_then(Value::as_u64).unwrap_or(0) as u16;
                    if gp > 0 && op > 0 {
                        break (gp, op);
                    }
                }
            }
            if let Some(status) = child.try_wait().expect("poll child") {
                let err = fs::read_to_string(&stderr_path).unwrap_or_default();
                panic!("l2-server ({tag}) exited early ({status}): {err}");
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for ready file ({tag})"
            );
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

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            drop(child.stdin.take());
            let deadline = Instant::now() + Duration::from_secs(8);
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
    }
}

impl Drop for ServerGuard {
    fn drop(&mut self) {
        self.stop();
    }
}

fn open_db_ro(db_path: &Path) -> Connection {
    Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .expect("open SQLite read-only")
}

fn http_get_json(port: u16, path: &str) -> Value {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect observer");
    stream.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).expect("write HTTP GET");
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).expect("read HTTP response");
    let split = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("HTTP header separator");
    serde_json::from_slice(&buf[split + 4..]).expect("observer JSON")
}

fn assert_stderr_clean(stderr_path: &Path, tag: &str) {
    let err = fs::read_to_string(stderr_path).unwrap_or_default();
    for line in err.lines() {
        let lower = line.to_ascii_lowercase();
        assert!(
            !lower.contains("panic") && !lower.contains("fatal") && !lower.contains("backtrace"),
            "unexpected fatal stderr line ({tag}): {line}"
        );
    }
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

    fn attack_request(&mut self, obj_id: i32, x: i32, y: i32, z: i32) {
        let mut w = PacketWriter::new(0x0a);
        w.write_d(obj_id).write_d(x).write_d(y).write_d(z).write_c(0);
        self.send(&w.finish(false));
    }

    fn invite_party(&mut self, target_name: &str, distribution: i32) {
        let mut w = PacketWriter::new(0x29);
        w.write_s(target_name).write_d(distribution);
        self.send(&w.finish(false));
    }

    fn withdraw_party(&mut self) {
        self.send(&PacketWriter::new(0x2b).finish(false));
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
        let _ = self.wait_opcode_from(from, 0x25, Duration::from_millis(400));
    }

    fn companion_order(&mut self, command: &str) {
        let from = self.logged.len();
        self.say_all(".companions");
        self.wait_opcode_from(from, 0x0f, IO_TIMEOUT).expect("companion panel");
        let from = self.logged.len();
        self.send_bypass(&format!("companion-control {command}"));
        self.wait_opcode_from(from, 0x0f, IO_TIMEOUT)
            .unwrap_or_else(|| panic!("missing companion panel after {command}"));
    }

    fn set_level(&mut self, level: i32) {
        let from = self.logged.len();
        self.send_bypass(&format!("admin-set-level {level}"));
        let _ = self.wait_opcode_from(from, 0x04, IO_TIMEOUT);
        self.pump(Duration::from_millis(200));
    }

    fn teleport(&mut self, x: i32, y: i32, z: i32) -> usize {
        let from = self.logged.len();
        self.send_bypass(&format!("admin-teleport {x} {y} {z}"));
        // Nearby actors can teleport in the same tick. Only acknowledge ours.
        let deadline = Instant::now() + IO_TIMEOUT;
        let mut cursor = from;
        loop {
            let packet = self
                .wait_opcode_from(cursor, 0x28, deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|| panic!("missing TeleportToLocation (0x28) for {x},{y},{z}"));
            if packet.get(1..5) == Some(self.actor_id.to_le_bytes().as_slice()) {
                break;
            }
            cursor = self.logged.len();
        }
        let app_from = self.logged.len();
        self.send(&PacketWriter::new(0x30).finish(false));
        let _ = self
            .wait_opcode_from(app_from, 0x04, IO_TIMEOUT)
            .expect("UserInfo after Appearing (0x30)");
        self.pump(Duration::from_millis(400));
        from
    }
}

fn decode_char_info_id(buf: &[u8]) -> Option<i32> {
    if buf.first().copied() != Some(0x03) || buf.len() < 21 {
        return None;
    }
    Some(i32::from_le_bytes([buf[17], buf[18], buf[19], buf[20]]))
}

fn decode_join_party(buf: &[u8]) -> Option<i32> {
    if buf.first().copied() != Some(0x3a) || buf.len() < 5 {
        return None;
    }
    Some(i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]))
}

fn decode_party_small_window_add_id(buf: &[u8]) -> Option<(i32, i32, String)> {
    if buf.first().copied() != Some(0x4f) {
        return None;
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let leader_id = r.read_d().ok()?;
    let _dist = r.read_d().ok()?;
    let member_id = r.read_d().ok()?;
    let name = r.read_s().ok()?;
    Some((leader_id, member_id, name))
}

fn decode_magic_skill_use(buf: &[u8]) -> Option<(i32, i32, i32, i32)> {
    if buf.first().copied() != Some(0x48) || buf.len() < 17 {
        return None;
    }
    Some((
        i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]),
        i32::from_le_bytes([buf[5], buf[6], buf[7], buf[8]]),
        i32::from_le_bytes([buf[9], buf[10], buf[11], buf[12]]),
        i32::from_le_bytes([buf[13], buf[14], buf[15], buf[16]]),
    ))
}

fn decode_abnormal_status_ids(buf: &[u8]) -> Option<Vec<i32>> {
    if buf.first().copied() != Some(0x7f) {
        return None;
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let count = r.read_h().ok()? as usize;
    let mut ids = Vec::with_capacity(count);
    for _ in 0..count {
        ids.push(r.read_d().ok()?);
        let _lvl = r.read_h().ok()?;
        let _dur = r.read_d().ok()?;
    }
    Some(ids)
}

fn decode_status_update_hp(buf: &[u8]) -> Option<(i32, Option<i32>)> {
    if buf.first().copied() != Some(0x0e) || buf.len() < 9 {
        return None;
    }
    let oid = i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]);
    let count = i32::from_le_bytes([buf[5], buf[6], buf[7], buf[8]]).max(0) as usize;
    let mut hp = None;
    let mut off = 9;
    for _ in 0..count {
        if off + 8 > buf.len() {
            break;
        }
        let attr = i32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]);
        let val = i32::from_le_bytes([buf[off + 4], buf[off + 5], buf[off + 6], buf[off + 7]]);
        if attr == 9 {
            hp = Some(val);
        }
        off += 8;
    }
    Some((oid, hp))
}

fn decode_npc_info_id_and_pos(buf: &[u8]) -> Option<(i32, i32, i32, i32, i32)> {
    if buf.first().copied() != Some(0x16) || buf.len() < 32 {
        return None;
    }
    let oid = i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]);
    let tmpl = i32::from_le_bytes([buf[5], buf[6], buf[7], buf[8]]) - 1_000_000;
    let x = i32::from_le_bytes([buf[13], buf[14], buf[15], buf[16]]);
    let y = i32::from_le_bytes([buf[17], buf[18], buf[19], buf[20]]);
    let z = i32::from_le_bytes([buf[21], buf[22], buf[23], buf[24]]);
    Some((oid, tmpl, x, y, z))
}

fn decode_say2(buf: &[u8]) -> Option<(i32, i32, String, String)> {
    if buf.first().copied() != Some(0x4a) {
        return None;
    }
    let mut r = PacketReader::new_from_offset(buf, 1);
    let oid = r.read_d().ok()?;
    let kind = r.read_d().ok()?;
    let speaker = r.read_s().ok()?;
    let text = r.read_s().ok()?;
    Some((oid, kind, speaker, text))
}

fn is_healer_class(class_id: i64) -> bool {
    matches!(class_id, 15 | 16 | 29 | 30 | 42 | 43 | 97 | 105 | 112)
}

fn load_npc_exp_table() -> HashMap<i32, (i32, f64, f64)> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let data_dir = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .join("data");
    let world = l2_server::data_loader::LoadedWorldData::load_from_dir(&data_dir)
        .expect("load world data for exact NPC EXP bounds");
    world
        .npc_templates
        .iter()
        .map(|(&sid, t)| (sid as i32, (t.level, t.exp, t.strong_type_max_hp_mul)))
        .collect()
}

#[derive(Clone)]
struct BotCandidate {
    id: i32,
    name: String,
    class_id: i64,
    level: i64,
    exp: i64,
    x: i32,
    y: i32,
    z: i32,
}

fn find_bot_in_snapshot(snap: &Value, pred: impl Fn(&Value) -> bool) -> Option<BotCandidate> {
    snap.get("bots")
        .and_then(Value::as_array)?
        .iter()
        .filter(|b| pred(b))
        .filter_map(|b| {
            let loc = b.get("loc")?;
            Some(BotCandidate {
                id: b.get("id").and_then(Value::as_i64)? as i32,
                name: b.get("name").and_then(Value::as_str)?.to_string(),
                class_id: b.get("classId").and_then(Value::as_i64)?,
                level: b.get("level").and_then(Value::as_i64)?,
                exp: b.get("exp").and_then(Value::as_i64).unwrap_or(0),
                x: loc.get("locX").and_then(Value::as_i64)? as i32,
                y: loc.get("locY").and_then(Value::as_i64)? as i32,
                z: loc.get("locZ").and_then(Value::as_i64)? as i32,
            })
        })
        .min_by_key(|b| (b.level, b.id))
}

fn ready_healer(b: &Value, skills: &Connection) -> bool {
    let cid = b.get("classId").and_then(Value::as_i64).unwrap_or(0);
    matches!(b["mode"].as_str(), Some("hunting" | "traveling"))
        && b.get("trade").is_none_or(Value::is_null)
        && b.get("party").is_none_or(Value::is_null)
        && b.get("vitals")
            .and_then(|v| v.get("hpPct"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            >= 85.0
        // Natural hunting spends MP. Invite a healer able to cast
        // both the initial buffs and a heal without resting first.
        && b["vitals"]["mpPct"].as_f64().unwrap_or_default() >= 45.0
        && is_healer_class(cid)
        && (20..=25).contains(&b.get("level").and_then(Value::as_i64).unwrap_or(0))
        // Class promotion and paid skill training are separate steps.
        && skills.query_row(
            "SELECT EXISTS(SELECT 1 FROM skills WHERE characterId=?1 AND selfId IN (1068,1204))
                AND EXISTS(SELECT 1 FROM skills WHERE characterId=?1 AND selfId IN (1011,1015,1027))",
            [b["id"].as_i64().unwrap_or_default()],
            |row| row.get::<_, bool>(0),
        ).expect("read trained healer skills")
}

#[test]
fn hot_bot_party_support_combat_exp_e2e() {
    let dir = TempDirGuard::new("hot_party");
    let db_name = "hot_party.sqlite";

    // Phase A: let autonomous bots naturally hunt, level, and promote into real support classes.
    let phase_a_ini = r#"
[General]
maxLevel = 78
; All hunters start at level one. Speed up only the promotion phase.
progressionPreset = x50
expRate = 10.0
spRate = 10.0
adenaRate = 10.0
worldTimeScale = 100
autoLearnSkills = true
autoClassMaster = true

[BotPopulation]
enabled = true
backgroundResolverEnabled = true
backgroundPartyEnabled = false
starterBotsPerRace = 16
maxBots = 80
classMix = humanFighter:12,elfFighter:10,darkFighter:10,darkMystic:36,orcFighter:10,dwarf:10
"#;
    let mut srv_a = ServerGuard::spawn("hot_party_a", &dir, db_name, phase_a_ini);
    let npc_exp_table = load_npc_exp_table();
    let wait_a = Instant::now() + Duration::from_secs(90);
    // Promotion precedes paid training. Wait for several candidates because
    // on reboot some of them will open a store or go shopping in real time.
    let skills = open_db_ro(&srv_a.db_path);
    let support_seed = loop {
        let snap = http_get_json(srv_a.observer_port, "/observer/api/snapshot");
        let ready: HashSet<_> = snap["bots"]
            .as_array()
            .expect("observer bots")
            .iter()
            .filter(|b| ready_healer(b, &skills))
            .filter_map(|b| b["id"].as_i64())
            .collect();
        if ready.len() >= 3 || Instant::now() >= wait_a {
            break find_bot_in_snapshot(&snap, |b| {
                b["id"].as_i64().is_some_and(|id| ready.contains(&id))
            })
            .expect("living world at 100x must naturally promote a trained Lv20+ healer");
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    drop(skills);
    println!(
        "Phase A promoted support bot: id={} name={} class={} lv={} pos=({},{},{})",
        support_seed.id,
        support_seed.name,
        support_seed.class_id,
        support_seed.level,
        support_seed.x,
        support_seed.y,
        support_seed.z
    );
    srv_a.stop();
    assert_stderr_clean(&srv_a.stderr_path, "hot_party_a");

    // Phase B: reboot on the exact same DB at real time (worldTimeScale = 1) for honest wire timing.
    let phase_b_ini = r#"
[General]
maxLevel = 78
progressionPreset = x10
worldTimeScale = 1
autoLearnSkills = true
autoClassMaster = true

[BotPopulation]
enabled = true
backgroundResolverEnabled = true
backgroundPartyEnabled = false
starterBotsPerRace = 16
maxBots = 80
classMix = humanFighter:12,elfFighter:10,darkFighter:10,darkMystic:36,orcFighter:10,dwarf:10
"#;
    let mut srv_b = ServerGuard::spawn("hot_party_b", &dir, db_name, phase_b_ini);
    let wait_b = Instant::now() + Duration::from_secs(120);
    let skills = open_db_ro(&srv_b.db_path);
    let support = loop {
        let snap_b = http_get_json(srv_b.observer_port, "/observer/api/snapshot");
        if let Some(found) = find_bot_in_snapshot(&snap_b, |b| ready_healer(b, &skills)) {
            break found;
        }
        if Instant::now() >= wait_b {
            let snap_dbg = http_get_json(srv_b.observer_port, "/observer/api/snapshot");
            let healers: Vec<Value> = snap_dbg
                .get("bots")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter(|b| is_healer_class(b.get("classId").and_then(Value::as_i64).unwrap_or(0)))
                        .map(|b| serde_json::json!({
                            "id": b.get("id"),
                            "name": b.get("name"),
                            "classId": b.get("classId"),
                            "level": b.get("level"),
                            "mode": b.get("mode"),
                            "hp": b.get("vitals").and_then(|v| v.get("hp")),
                            "trade": b.get("trade"),
                            "party": b.get("party"),
                        }))
                        .collect()
                })
                .unwrap_or_default();
            panic!("promoted healer bot not available after Phase B reboot; healers={healers:?}");
        }
        std::thread::sleep(Duration::from_millis(400));
    };
    drop(skills);
    println!("Party healer: {} class={} level={}", support.name, support.class_id, support.level);
    let support_exp_before_join = support.exp;
    let mut client = LiveClient::login_direct(srv_b.game_port, "hot_party_acct", "PartyOracle");
    client.open_admin();
    client.set_level(support.level as i32);
    // Equip a real D-grade sword (Sword of Revolution, 129) so PartyOracle fights properly instead of bare-handed.
    let w_from = client.logged.len();
    client.send_bypass("admin-give-item PartyOracle 129 1");
    let _ = client.wait_opcode_from(w_from, 0x1b, IO_TIMEOUT);
    if let Ok(sword_obj) = open_db_ro(&srv_b.db_path).query_row(
        "SELECT i.id FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = 'PartyOracle' AND i.selfId = 129 LIMIT 1",
        [],
        |r| r.get::<_, i32>(0),
    ) {
        let mut use_pkt = Vec::with_capacity(9);
        use_pkt.push(0x14);
        use_pkt.extend_from_slice(&sword_obj.to_le_bytes());
        use_pkt.extend_from_slice(&0i32.to_le_bytes());
        client.send(&use_pkt);
        client.pump(Duration::from_millis(120));
    }

    // Negative control 1: inviting nonexistent character returns JoinParty(0) + sysmsg 152.
    let neg_from = client.logged.len();
    client.invite_party("NoSuchHotBot99", 0);
    assert_eq!(
        client
            .wait_opcode_from(neg_from, 0x3a, IO_TIMEOUT)
            .and_then(|p| decode_join_party(&p)),
        Some(0)
    );
    client.pump(Duration::from_millis(150));
    assert!(
        client.logged[neg_from..].iter().any(|p| {
            p.len() >= 5 && p[0] == 0x64 && i32::from_le_bytes([p[1], p[2], p[3], p[4]]) == 152
        }),
        "missing party invite must emit SystemMessage 152"
    );

    // Positive control 1: invite naturally promoted support bot -> buff lands via real wire packets.
    // Login and equipment setup take several ticks. The hunter may already
    // have left the coordinates observed before the client connected.
    let current = http_get_json(srv_b.observer_port, "/observer/api/snapshot");
    let nearby = find_bot_in_snapshot(&current, |b| b["id"] == support.id)
        .expect("invited healer is still online");
    let tp_from = client.teleport(nearby.x, nearby.y, nearby.z);
    let mut saw_support_ci = false;
    let mut seen_mobs: Vec<(i32, i32, i32, i32)> = Vec::new();
    let mut scan = tp_from;
    let find_deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < find_deadline && !saw_support_ci {
        client.pump(Duration::from_millis(300));
        while scan < client.logged.len() {
            let pkt = &client.logged[scan];
            scan += 1;
            if decode_char_info_id(pkt) == Some(support.id) {
                saw_support_ci = true;
            }
            if let Some((oid, tmpl, mx, my, mz)) = decode_npc_info_id_and_pos(pkt) {
                if (20_000..30_000).contains(&tmpl) || tmpl < 7_000 {
                    if !seen_mobs.iter().any(|m| m.0 == oid) {
                        seen_mobs.push((oid, mx, my, mz));
                    }
                }
            }
        }
    }
    assert!(
        saw_support_ci,
        "client must observe CharInfo (0x03) for support bot {} ({})",
        support.name, support.id
    );

    let inv_from = client.logged.len();
    client.invite_party(&support.name, 0);
    assert_eq!(
        client
            .wait_opcode_from(inv_from, 0x3a, IO_TIMEOUT)
            .and_then(|p| decode_join_party(&p)),
        Some(1),
        "support bot {} must accept party invite",
        support.name
    );
    assert_eq!(
        client
            .wait_opcode_from(inv_from, 0x4f, IO_TIMEOUT)
            .and_then(|p| decode_party_small_window_add_id(&p)),
        Some((client.actor_id, support.id, support.name.clone()))
    );

    // Use the open field from the town services TCP test. Random hunting
    // locations include dungeons with stacked floors and aggressive mobs.
    client.open_admin();
    client.teleport(90_000, 147_900, -3_888);
    client.companion_order("regroup");
    // Wait for real buff cast (0x48 -> 0x76 matching skill_id -> 0x7f) onto human player.
    let mut started = HashMap::new();
    let mut launched = HashMap::new();
    let mut active_buffs = Vec::new();
    let mut buff_scan = inv_from;
    let buff_deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < buff_deadline
        && !active_buffs.iter().any(|id| launched.contains_key(id))
    {
        client.pump(Duration::from_millis(250));
        while buff_scan < client.logged.len() {
            let pkt = &client.logged[buff_scan];
            buff_scan += 1;
            if let Some((caster, target, skill, _)) = decode_magic_skill_use(pkt) {
                if caster == support.id {
                    started.insert(skill, target);
                }
            }
            if pkt.first().copied() == Some(0x76) && pkt.len() >= 13 {
                let caster = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                let skill_id = i32::from_le_bytes([pkt[5], pkt[6], pkt[7], pkt[8]]);
                if caster == support.id
                    && pkt.get(17..).is_some_and(|targets| {
                        targets.chunks_exact(4).any(|id| id == client.actor_id.to_le_bytes())
                    })
                {
                    if let Some(target) = started.remove(&skill_id) {
                        launched.insert(skill_id, target);
                    }
                }
            }
            if let Some(ids) = decode_abnormal_status_ids(pkt) {
                active_buffs = ids;
            }
        }
    }
    // A cast already in flight during teleport can lack its start packet.
    // Require one complete cast sequence on the player after the invitation.
    let (buff_id, buff_target) = active_buffs.iter()
        .find_map(|id| launched.get(id).map(|target| (*id, *target)))
        .unwrap_or_else(|| {
            let snap = http_get_json(srv_b.observer_port, "/observer/api/snapshot");
            let pos = find_bot_in_snapshot(&snap, |b| b["id"] == support.id)
                .map(|b| (b.x, b.y, b.z));
            panic!("missing player buff sequence: started={started:?}, launched={launched:?}, active={active_buffs:?}, bot={pos:?}");
        });

    // A single-target buff on the healer after buffing the player is legitimate.
    // For group spells the initial cast itself targets the healer.
    let no_spam_from = client.logged.len();
    client.pump(Duration::from_secs(6));
    let no_spam_casts: Vec<(i32, i32, i32)> = client.logged[no_spam_from..]
        .iter()
        .filter_map(|p| decode_magic_skill_use(p))
        .filter(|&(caster, _, _, _)| caster == support.id)
        .map(|(caster, tgt, sid, _)| (caster, tgt, sid))
        .collect();
    let spammed = no_spam_casts.iter().any(|&(_, tgt, sid)| {
        tgt == buff_target && sid == buff_id
    });
    println!("NO_SPAM_CHECK: buff_id={buff_id} casts={no_spam_casts:?} spammed={spammed}");
    assert!(
        !spammed,
        "support bot {} must NOT spam-recast active buff {buff_id} (casts={no_spam_casts:?})",
        support.name
    );

    // Positive control 2 & 3: engage a real mob alongside the support companion;
    // verify assist Attack/MagicSkillLaunched, shot-charge flash, mob Die (0x06),
    // and real party EXP credit to BOTH human AND bot companion.
    // Note: if the randomly promoted support bot is a pure healer parked at a sparse
    // camp (< 2 mobs) that spends the entire pull healing, fall through cleanly to a
    // naturally spawned combat hunting bot (lv 3..=22) so co-op kill/shot-flash/EXP
    // stays deterministic without SQL seeding.
    let mut human_exp_before: i64 = {
        let conn = open_db_ro(&srv_b.db_path);
        conn.query_row(
            "SELECT exp FROM characters WHERE name = ?1",
            ["PartyOracle"],
            |r| r.get(0),
        )
        .expect("read pre-combat human exp")
    };
    let snap_pre = http_get_json(srv_b.observer_port, "/observer/api/snapshot");
    let mut combat_bot = support.clone();
    let mut combat_bot_exp_before = find_bot_in_snapshot(&snap_pre, |b| {
        b.get("id").and_then(Value::as_i64) == Some(i64::from(support.id))
    })
    .map(|b| b.exp)
    .unwrap_or(support_exp_before_join);
    println!(
        "PRE-COMBAT: seen_mobs={} human_exp={human_exp_before} bot_exp={combat_bot_exp_before} (boot_exp={support_exp_before_join})",
        seen_mobs.len()
    );
    let mut dead_or_deleted: HashSet<i32> = HashSet::new();
    let mut killed_oids: HashSet<i32> = HashSet::new();
    let mut seen_mobs_live: HashMap<i32, (i32, i32, i32, i32)> = seen_mobs
        .into_iter()
        .map(|(id, x, y, z)| (id, (0, x, y, z)))
        .collect();
    // Seed exact template IDs for initial seen mobs from NpcInfo (0x16) packets.
    for pkt in &client.logged[tp_from..no_spam_from] {
        if let Some((oid, tmpl, x, y, z)) = decode_npc_info_id_and_pos(pkt) {
            if let Some(entry) = seen_mobs_live.get_mut(&oid) {
                *entry = (tmpl, x, y, z);
            }
        }
    }
    let mut scan_m = no_spam_from;
    let mut saw_companion_action = false;
    let mut saw_shot_flash = false;
    let mut saw_mob_die = false;
    let mut saw_human_heal = false;
    // Also track human max_hp from UserInfo/StatusUpdate so we draw aggro until damaged < 82%.
    let mut human_max_hp: Option<i32> = None;
    let mut last_human_hp: Option<i32> = None;
    let mut last_heal_cast_at: Option<Instant> = None;
    let mut killed_mob_tmpls: Vec<i32> = Vec::new();
    let mut npc_tmpls: HashMap<i32, i32> = seen_mobs_live
        .iter()
        .map(|(&oid, &(tmpl, _, _, _))| (oid, tmpl))
        .collect();

    // Helper: run one combat pull with `combat_bot` against the nearest alive mob.
    let run_pull = |client: &mut LiveClient,
                        bot: &BotCandidate,
                        mobs: &mut HashMap<i32, (i32, i32, i32, i32)>,
                        tmpls: &mut HashMap<i32, i32>,
                        dead: &mut HashSet<i32>,
                        k_oids: &mut HashSet<i32>,
                        killed: &mut Vec<i32>,
                        scan_idx: &mut usize,
                        saw_act: &mut bool,
                        saw_shot: &mut bool,
                        saw_die: &mut bool,
                        saw_heal: &mut bool,
                        last_hp: &mut Option<i32>,
                        max_hp_out: &mut Option<i32>,
                        last_heal_cast: &mut Option<Instant>,
                        wait_for_heal: bool| {
        let mut started_heal_skills: HashSet<i32> = HashSet::new();
        let mut hp_gain_at: Option<Instant> = None;
        let mut resumed_assist = false;
        // The outer loop already handles up to three live guard waves.
        let attempts = if wait_for_heal { 1 } else { 3 };
        for _attempt in 0..attempts {
            let snap_now = http_get_json(srv_b.observer_port, "/observer/api/snapshot");
            let (bx, by, _bz) = find_bot_in_snapshot(&snap_now, |b| {
                b.get("id").and_then(Value::as_i64) == Some(i64::from(bot.id))
            })
            .map(|b| (b.x, b.y, b.z))
            .unwrap_or((bot.x, bot.y, bot.z));
            let mob_pick = mobs
                .iter()
                .filter(|(oid, _)| !dead.contains(oid))
                .min_by_key(|&(_, &(_, mx, my, _))| {
                    let dx = i64::from(mx - bx);
                    let dy = i64::from(my - by);
                    dx * dx + dy * dy
                })
                .map(|(&oid, &(tmpl, mx, my, mz))| (oid, (tmpl, mx, my, mz)));
            let Some((mob_oid, (mob_tmpl, mx, my, mz))) = mob_pick else {
                client.pump(Duration::from_millis(600));
                while *scan_idx < client.logged.len() {
                    let pkt = &client.logged[*scan_idx];
                    *scan_idx += 1;
                    if let Some((oid, tmpl, x, y, z)) = decode_npc_info_id_and_pos(pkt) {
                        tmpls.insert(oid, tmpl);
                        if ((20_000..30_000).contains(&tmpl) || tmpl < 7_000)
                            && !dead.contains(&oid)
                        {
                            mobs.insert(oid, (tmpl, x, y, z));
                        }
                    }
                }
                continue;
            };
            if !wait_for_heal {
                // A previous kill must neither suppress swings nor satisfy this
                // pull. Keep the full kill ledger for the cumulative EXP check.
                *saw_die = false;
                *saw_act = false;
                *saw_shot = false;
                let _ = client.teleport(mx + 30, my, mz);
            }
            tmpls.entry(mob_oid).or_insert(mob_tmpl);
            client.action(mob_oid, mx, my, mz);
            let mut active_target = (mob_oid, mx, my, mz);
            let mut diag_casts: Vec<(i32, i32, i32)> = Vec::new();
            let mut diag_atks = 0usize;
            let mut diag_min_hp: Option<i32> = *last_hp;
            let mut empty_mobs_since: Option<Instant> = None;
            let c_deadline = Instant::now() + if wait_for_heal {
                Duration::from_secs(45)
            } else {
                Duration::from_secs(25)
            };
            let pull_start = Instant::now();
            while Instant::now() < c_deadline {
                client.pump(Duration::from_millis(250));
                // Hold swings on the heal pull until the healer casts a real heal onto wounded
                // PartyOracle (or 30s passes, or HP drops to <= 40%), so Sword of Revolution
                // doesn't kill the hostile guard before it aggros (3..7s spawn grace) and
                // deals real combat damage below the healer's 70% HP threshold. Likewise, on the
                // combat pull, a shot can charge before a spell lands. Give the
                // companion time to hit the selected mob before the player can
                // one-shot it. Both packets are still required by the assertions.
                let hp_critical = last_hp
                    .zip(*max_hp_out)
                    .is_some_and(|(hp, max)| max > 0 && hp * 100 <= max * 40);
                let pause_swing_for_heal = wait_for_heal
                    && !*saw_heal
                    && !hp_critical
                    && pull_start.elapsed() < Duration::from_secs(30);
                let pause_swing_for_assist = !wait_for_heal
                    && (!*saw_shot || !*saw_act)
                    && pull_start.elapsed() < Duration::from_secs(16);
                if dead.contains(&active_target.0) {
                    if let Some((&next_oid, &(_, nx, ny, nz))) = mobs
                        .iter()
                        .find(|(oid, _)| !dead.contains(oid))
                    {
                        active_target = (next_oid, nx, ny, nz);
                    }
                }
                if (!*saw_die || (wait_for_heal && !dead.contains(&active_target.0)))
                    && !pause_swing_for_heal
                    && !pause_swing_for_assist
                    && !dead.contains(&active_target.0)
                {
                    client.attack_request(
                        active_target.0,
                        active_target.1,
                        active_target.2,
                        active_target.3,
                    );
                }
                while *scan_idx < client.logged.len() {
                    let pkt = &client.logged[*scan_idx];
                    *scan_idx += 1;
                    if let Some((oid, tmpl, x, y, z)) = decode_npc_info_id_and_pos(pkt) {
                        tmpls.insert(oid, tmpl);
                        if ((20_000..30_000).contains(&tmpl) || tmpl < 7_000)
                            && !dead.contains(&oid)
                        {
                            mobs.insert(oid, (tmpl, x, y, z));
                        }
                    }
                    if let Some((caster, tgt, sid, _)) = decode_magic_skill_use(pkt) {
                        if caster == bot.id {
                            diag_casts.push((caster, tgt, sid));
                            // Only Heal, Battle Heal or Group Heal may satisfy this check.
                            if (tgt == client.actor_id || tgt == bot.id)
                                && matches!(sid, 1011 | 1015 | 1027)
                            {
                                hp_gain_at = None;
                                *last_heal_cast = None;
                                started_heal_skills.insert(sid);
                            }
                        }
                        if caster == bot.id && tgt == bot.id && SHOT_SKILL_IDS.contains(&sid) {
                            *saw_shot = true;
                        }
                    }
                    if pkt.first().copied() == Some(0x0e) && pkt.len() >= 9 {
                        let oid = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                        if oid == client.actor_id {
                            let count = i32::from_le_bytes([pkt[5], pkt[6], pkt[7], pkt[8]]).max(0) as usize;
                            let mut off = 9;
                            for _ in 0..count {
                                if off + 8 > pkt.len() {
                                    break;
                                }
                                let attr = i32::from_le_bytes([pkt[off], pkt[off + 1], pkt[off + 2], pkt[off + 3]]);
                                let val = i32::from_le_bytes([pkt[off + 4], pkt[off + 5], pkt[off + 6], pkt[off + 7]]);
                                if attr == 10 && val > 0 {
                                    *max_hp_out = Some(val);
                                }
                                off += 8;
                            }
                        }
                    }
                    if let Some((oid, Some(hp))) = decode_status_update_hp(pkt) {
                        if oid == client.actor_id {
                            if let Some(prev) = *last_hp {
                                if prev > 0 && hp > prev + 10 && !started_heal_skills.is_empty() {
                                    hp_gain_at = Some(Instant::now());
                                }
                            }
                            *last_hp = Some(hp);
                            diag_min_hp = Some(diag_min_hp.map_or(hp, |m| m.min(hp)));
                            if max_hp_out.is_none_or(|m| hp > m) {
                                *max_hp_out = Some(hp);
                            }
                        }
                    }
                    match pkt.first().copied() {
                        Some(0x05) if pkt.len() >= 9 => {
                            let att = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                            let tgt = i32::from_le_bytes([pkt[5], pkt[6], pkt[7], pkt[8]]);
                            if att == bot.id || att == client.actor_id {
                                diag_atks += 1;
                            }
                            if att == bot.id && tgt == mob_oid {
                                *saw_act = true;
                            }
                        }
                        Some(0x76) if pkt.len() >= 21 => {
                            let att = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                            let sid = i32::from_le_bytes([pkt[5], pkt[6], pkt[7], pkt[8]]);
                            let count = i32::from_le_bytes([pkt[13], pkt[14], pkt[15], pkt[16]])
                                .max(0) as usize;
                            if att == bot.id {
                                for i in 0..count {
                                    let off = 17 + i * 4;
                                    if off + 4 > pkt.len() {
                                        break;
                                    }
                                    let tgt = i32::from_le_bytes([
                                        pkt[off],
                                        pkt[off + 1],
                                        pkt[off + 2],
                                        pkt[off + 3],
                                    ]);
                                    if tgt == client.actor_id && started_heal_skills.contains(&sid) {
                                        *last_heal_cast = Some(Instant::now());
                                    }
                                    if tgt == mob_oid {
                                        *saw_act = true;
                                    }
                                }
                            }
                        }
                        Some(0x06) if pkt.len() >= 5 => {
                            let oid = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                            dead.insert(oid);
                            if k_oids.insert(oid) {
                                let resolved = tmpls
                                    .get(&oid)
                                    .copied()
                                    .filter(|&t| t > 0)
                                    .or_else(|| (oid == mob_oid && mob_tmpl > 0).then_some(mob_tmpl));
                                if let Some(tmpl) = resolved {
                                    killed.push(tmpl);
                                }
                            }
                            mobs.remove(&oid);
                            if oid == mob_oid {
                                *saw_die = true;
                            }
                        }
                        Some(0x12) if pkt.len() >= 5 => {
                            let oid = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                            // DeleteObject (0x12) can fire during teleport AoI refresh; remove from
                            // live mobs without permanently marking `oid` dead so a subsequent 0x16
                            // NpcInfo re-adds it cleanly.
                            mobs.remove(&oid);
                        }
                        _ => {}
                    }
                }
                // The server commits HP before broadcasting the list of landed
                // targets. Require the matching launch AND an actual HP increase,
                // even when the two packets arrive in separate reads.
                if wait_for_heal && !resumed_assist
                    && hp_gain_at.is_some_and(|t| t.elapsed() <= Duration::from_secs(5))
                    && last_heal_cast.is_some_and(|t| t.elapsed() <= Duration::from_secs(5))
                {
                    *saw_heal = true;
                    client.companion_order("combat assist");
                    resumed_assist = true;
                }
                if *saw_die && (!wait_for_heal || *saw_heal) {
                    break;
                }
                if wait_for_heal && !*saw_heal && mobs.is_empty() {
                    let since = *empty_mobs_since.get_or_insert_with(Instant::now);
                    // Leave grace for any in-flight heal cast (e.g. Heal 1011 / Group Heal 1027)
                    // to finish landing before pulling another wave.
                    if since.elapsed() >= Duration::from_secs(9) {
                        break;
                    }
                } else {
                    empty_mobs_since = None;
                }
            }
            println!(
                "attempt {_attempt} bot={}({}) done: mob_die={} shot={} heal={} human_hp={:?}/{:?} min_hp={:?} casts={diag_casts:?} atks={diag_atks}",
                bot.name, bot.class_id, *saw_die, *saw_shot, *saw_heal, *last_hp, *max_hp_out, diag_min_hp
            );
            let completed = if wait_for_heal { *saw_heal } else { *saw_shot && *saw_act };
            if *saw_die && completed {
                break;
            }
        }
    };

    // A level 20 Lycanthrope can barely outdamage the player's regen.
    // Use one real level 26 Skeleton Royal Guard per pull to reach the
    // autonomous heal threshold (<70% HP) before the player fights back.
    const GUARD: i32 = 169;
    // Our companions also nuke the leader's attacker. Keep the healer on
    // support until the player has taken real damage, then restore assist.
    client.companion_order("combat passive");
    let heal_mob_pos = {
        let snap_h = http_get_json(srv_b.observer_port, "/observer/api/snapshot");
        find_bot_in_snapshot(&snap_h, |b| {
            b.get("id").and_then(Value::as_i64) == Some(i64::from(support.id))
        })
        .map(|b| (b.x + 280, b.y, b.z))
        .unwrap_or((support.x + 280, support.y, support.z))
    };
    // Finish processing the companion command before sending the GM bypass.
    client.open_admin();
    let _ = client.teleport(heal_mob_pos.0, heal_mob_pos.1, heal_mob_pos.2);
    seen_mobs_live.clear();
    let mut spawned_heal_oids: HashSet<i32> = HashSet::new();
    for heal_wave in 0..3 {
        if saw_human_heal {
            break;
        }
        let has_alive_heal_mob = spawned_heal_oids
            .iter()
            .any(|oid| !dead_or_deleted.contains(oid) && seen_mobs_live.contains_key(oid));
        if !has_alive_heal_mob {
            client.open_admin();
            let spawn_from = client.logged.len();
            client.send_bypass(&format!(
                "admin-spawn {GUARD} {} {} {}",
                heal_mob_pos.0 + 25,
                heal_mob_pos.1,
                heal_mob_pos.2
            ));
            let mut spawned_guard: Option<(i32, i32, i32, i32)> = None;
            let sp_deadline = Instant::now() + IO_TIMEOUT;
            let mut sp_scan = spawn_from;
            while Instant::now() < sp_deadline && spawned_guard.is_none() {
                client.pump(Duration::from_millis(120));
                while sp_scan < client.logged.len() {
                    let pkt = &client.logged[sp_scan];
                    sp_scan += 1;
                    if let Some((oid, tmpl, mx, my, mz)) = decode_npc_info_id_and_pos(pkt) {
                        npc_tmpls.insert(oid, tmpl);
                        if tmpl == GUARD
                            && !dead_or_deleted.contains(&oid)
                            && spawned_heal_oids.insert(oid)
                        {
                            spawned_guard = Some((oid, mx, my, mz));
                            seen_mobs_live.insert(oid, (tmpl, mx, my, mz));
                        }
                    }
                }
            }
            let (h_oid, hx, hy, hz) = spawned_guard.unwrap_or_else(|| {
                panic!("heal wave {heal_wave}: admin-spawn {GUARD} NpcInfo (0x16)")
            });
            client.action(h_oid, hx, hy, hz);
        }
        run_pull(
            &mut client,
            &combat_bot,
            &mut seen_mobs_live,
            &mut npc_tmpls,
            &mut dead_or_deleted,
            &mut killed_oids,
            &mut killed_mob_tmpls,
            &mut scan_m,
            &mut saw_companion_action,
            &mut saw_shot_flash,
            &mut saw_mob_die,
            &mut saw_human_heal,
            &mut last_human_hp,
            &mut human_max_hp,
            &mut last_heal_cast_at,
            true,
        );
    }
    assert!(
        saw_human_heal,
        "healer bot {} ({}) must heal injured human player (0x48 -> 0x0e HP gain)",
        support.name, support.class_id
    );

    // If the support bot was a healer at a sparse camp and couldn't finish a kill, switch
    // to a naturally spawned combat hunting bot (lv 3..=22) for the co-op combat/EXP oracle.
    if !(saw_mob_die && saw_companion_action && saw_shot_flash) {
        let dis_tmp = client.logged.len();
        client.withdraw_party();
        let _ = client.wait_opcode_from(dis_tmp, 0x50, IO_TIMEOUT);
        let snap_fb = http_get_json(srv_b.observer_port, "/observer/api/snapshot");
        let is_mystic_line = |cid: i64| matches!(cid, 10..=17 | 25..=30 | 38..=43 | 49..=52);
        let is_eligible_dd = |b: &Value, min_hp: f64, allow_mystic: bool| {
            let cid = b.get("classId").and_then(Value::as_i64).unwrap_or(0);
            let lvl = b.get("level").and_then(Value::as_i64).unwrap_or(99);
            b.get("mode").and_then(Value::as_str) == Some("hunting")
                && b.get("trade").is_none_or(Value::is_null)
                && b.get("party").is_none_or(Value::is_null)
                && b.get("vitals")
                    .and_then(|v| v.get("hpPct"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0)
                    >= min_hp
                && !is_healer_class(cid)
                && (allow_mystic || !is_mystic_line(cid))
                && (3..=22).contains(&lvl)
        };
        // Prefer a healthy fighter-line bot so pausing player swings for the companion's
        // post-invite shot-charge doesn't leave a bruised robe mystic solo-tanking a higher-level
        // mob through Shield casts; fall back to any non-healer hunting bot if none exist.
        let dd = find_bot_in_snapshot(&snap_fb, |b| is_eligible_dd(b, 85.0, false))
            .or_else(|| find_bot_in_snapshot(&snap_fb, |b| is_eligible_dd(b, 60.0, true)))
            .expect("fallback hunting combat bot (lv 3..=22)");
        client.set_level(dd.level as i32);
        let tp_fb = client.teleport(dd.x, dd.y, dd.z);
        seen_mobs_live.clear();
        dead_or_deleted.clear();
        killed_oids.clear();
        killed_mob_tmpls.clear();
        let fb_deadline = Instant::now() + Duration::from_secs(8);
        let mut fb_scan = tp_fb;
        let mut saw_dd = false;
        while Instant::now() < fb_deadline && (!saw_dd || seen_mobs_live.is_empty()) {
            client.pump(Duration::from_millis(250));
            while fb_scan < client.logged.len() {
                let pkt = &client.logged[fb_scan];
                fb_scan += 1;
                if decode_char_info_id(pkt) == Some(dd.id) {
                    saw_dd = true;
                }
                if let Some((oid, tmpl, x, y, z)) = decode_npc_info_id_and_pos(pkt) {
                    npc_tmpls.insert(oid, tmpl);
                    if (20_000..30_000).contains(&tmpl) || tmpl < 7_000 {
                        seen_mobs_live.insert(oid, (tmpl, x, y, z));
                    }
                }
            }
        }
        assert!(saw_dd, "must see CharInfo for fallback combat bot {}", dd.name);
        let inv_fb = client.logged.len();
        client.invite_party(&dd.name, 0);
        assert_eq!(
            client
                .wait_opcode_from(inv_fb, 0x3a, IO_TIMEOUT)
                .and_then(|p| decode_join_party(&p)),
            Some(1),
            "fallback combat bot {} must accept party invite",
            dd.name
        );
        human_exp_before = {
            let conn = open_db_ro(&srv_b.db_path);
            conn.query_row(
                "SELECT exp FROM characters WHERE name = ?1",
                ["PartyOracle"],
                |r| r.get(0),
            )
            .expect("read pre-fallback human exp")
        };
        let snap_pre_fb = http_get_json(srv_b.observer_port, "/observer/api/snapshot");
        combat_bot_exp_before = find_bot_in_snapshot(&snap_pre_fb, |b| {
            b.get("id").and_then(Value::as_i64) == Some(i64::from(dd.id))
        })
        .map(|b| b.exp)
        .unwrap_or(dd.exp);
        combat_bot = dd;
        scan_m = inv_fb;
        saw_companion_action = false;
        saw_shot_flash = false;
        saw_mob_die = false;
        run_pull(
            &mut client,
            &combat_bot,
            &mut seen_mobs_live,
            &mut npc_tmpls,
            &mut dead_or_deleted,
            &mut killed_oids,
            &mut killed_mob_tmpls,
            &mut scan_m,
            &mut saw_companion_action,
            &mut saw_shot_flash,
            &mut saw_mob_die,
            &mut saw_human_heal,
            &mut last_human_hp,
            &mut human_max_hp,
            &mut last_heal_cast_at,
            false,
        );
    }

    let human_exp_after: i64 = {
        let conn = open_db_ro(&srv_b.db_path);
        conn.query_row(
            "SELECT exp FROM characters WHERE name = ?1",
            ["PartyOracle"],
            |r| r.get(0),
        )
        .expect("read post-combat human exp")
    };
    // Observer snapshots serve cached live state for up to OBSERVER_STALE_AFTER (1.5s)
    // and republish every 500ms, so poll briefly for the post-kill bot EXP update.
    let bot_exp_deadline = Instant::now() + Duration::from_millis(2_500);
    let combat_bot_exp_after = loop {
        let snap_after = http_get_json(srv_b.observer_port, "/observer/api/snapshot");
        let exp = find_bot_in_snapshot(&snap_after, |b| {
            b.get("id").and_then(Value::as_i64) == Some(i64::from(combat_bot.id))
        })
        .map(|b| b.exp)
        .unwrap_or(combat_bot_exp_before);
        if exp > combat_bot_exp_before || Instant::now() >= bot_exp_deadline {
            break exp;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let human_gain = human_exp_after - human_exp_before;
    let bot_gain = combat_bot_exp_after - combat_bot_exp_before;
    let combined_gain = human_gain + bot_gain;
    let mut solo_exp_sum = 0.0_f64;
    let mut party_exp_upper = 0_i64;
    for &tmpl in &killed_mob_tmpls {
        if let Some(&(lv, exp_mod, strong_mul)) = npc_exp_table.get(&tmpl) {
            let base = (f64::from(lv) * f64::from(lv) * exp_mod * strong_mul).max(0.0);
            solo_exp_sum += (base * 10.0).floor();
            // 2-member party bonus = 1.30; overhit max = 1.25; x10 progressionPreset = 10.0.
            party_exp_upper += (base * 1.30 * 1.25 * 10.0).ceil() as i64 + 1;
        }
    }
    println!(
        "HOT_PARTY_E2E: support={}({}) buff_id={buff_id} spammed={spammed} combat={}({}) companion_action={saw_companion_action} shot_flash={saw_shot_flash} mob_die={saw_mob_die} heal_observed={saw_human_heal} killed={killed_mob_tmpls:?} human_gain={human_gain} bot_gain={bot_gain} combined={combined_gain} solo_sum={solo_exp_sum:.0} party_upper={party_exp_upper}",
        support.name, support.class_id, combat_bot.name, combat_bot.class_id
    );
    assert!(saw_mob_die, "mob must die during co-op combat");
    assert!(
        human_gain > 0,
        "human player must gain party EXP ({human_exp_before} -> {human_exp_after})"
    );
    assert!(
        bot_gain > 0,
        "companion bot must also receive real party EXP share ({combat_bot_exp_before} -> {combat_bot_exp_after})"
    );
    assert!(
        !killed_mob_tmpls.is_empty() && solo_exp_sum > 0.0,
        "must resolve killed mob templates for EXP upper-bound check: {killed_mob_tmpls:?}"
    );
    assert!(
        combined_gain <= party_exp_upper && (combined_gain as f64) < solo_exp_sum * 2.0,
        "party EXP must split rather than duplicate solo EXP: combined={combined_gain}, party_upper={party_exp_upper}, solo_sum={solo_exp_sum:.0}"
    );
    assert!(
        saw_companion_action,
        "companion bot {} must assist in combat against mob",
        combat_bot.name
    );
    assert!(
        saw_shot_flash,
        "armed companion attacking in hot combat must emit shot-charge SkillStarted (0x48)"
    );

    // Disband party -> companion returns to hunting cleanly.
    let dis_from = client.logged.len();
    client.withdraw_party();
    let _ = client.wait_opcode_from(dis_from, 0x50, IO_TIMEOUT);
    let rel_deadline = Instant::now() + Duration::from_secs(5);
    let mut released_mode = String::new();
    while Instant::now() < rel_deadline {
        let snap_rel = http_get_json(srv_b.observer_port, "/observer/api/snapshot");
        if let Some(m) = snap_rel
            .get("bots")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter()
                    .find(|b| b.get("id").and_then(Value::as_i64) == Some(i64::from(combat_bot.id)))
            })
            .and_then(|b| b.get("mode").and_then(Value::as_str))
        {
            released_mode = m.to_string();
            if released_mode == "hunting" {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(
        released_mode, "hunting",
        "companion bot {} must return to hunting after disband",
        combat_bot.name
    );

    drop(client);
    srv_b.stop();
    assert_stderr_clean(&srv_b.stderr_path, "hot_party_b");
}

// A fresh party world may have no town trips for several real minutes.
// Keep this independent of the healer selection and real-time combat.
#[test]
fn hot_bot_party_town_errand_e2e() {
    let dir = TempDirGuard::new("town_party");
    let ini = r#"
[General]
worldTimeScale = 30
progressionPreset = x50
expRate = 10.0
spRate = 10.0
adenaRate = 10.0

[BotPopulation]
enabled = true
backgroundResolverEnabled = true
backgroundPartyEnabled = false
starterBotsPerRace = 32
maxPlayingPopulation = 160
maxBots = 160
"#;
    let mut server = ServerGuard::spawn("town_party", &dir, "town.sqlite", ini);
    let mut client = LiveClient::login_direct(server.game_port, "supply_acct", "TownOracle");
    client.open_admin();
    let errand_deadline = Instant::now() + Duration::from_secs(150);
    let shopper = loop {
        let snap_errand = http_get_json(server.observer_port, "/observer/api/snapshot");
        if let Some(found) = find_bot_in_snapshot(&snap_errand, |b| {
            matches!(
                b.get("mode").and_then(Value::as_str),
                Some("shopping" | "town")
            ) && b.get("trade").is_none_or(Value::is_null)
                && b.get("party").is_none_or(Value::is_null)
        }) {
            break found;
        }
        assert!(
            Instant::now() < errand_deadline,
            "timed out waiting for a naturally spawned non-merchant shopping/town bot"
        );
        std::thread::sleep(Duration::from_millis(500));
    };
    client.set_level(shopper.level as i32);
    let tp_errand = client.teleport(shopper.x, shopper.y, shopper.z);
    let mut saw_shopper_ci = false;
    let mut e_scan = tp_errand;
    let ci_deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < ci_deadline && !saw_shopper_ci {
        while e_scan < client.logged.len() {
            if decode_char_info_id(&client.logged[e_scan]) == Some(shopper.id) {
                saw_shopper_ci = true;
                break;
            }
            e_scan += 1;
        }
        if !saw_shopper_ci {
            client.pump(Duration::from_millis(120));
        }
    }
    assert!(
        saw_shopper_ci,
        "client must observe CharInfo (0x03) for shopping/town bot {} ({})",
        shopper.name, shopper.id
    );
    let e_from = client.logged.len();
    client.invite_party(&shopper.name, 0);
    let join_resp = client
        .wait_opcode_from(e_from, 0x3a, IO_TIMEOUT)
        .and_then(|p| decode_join_party(&p));
    if join_resp != Some(1) {
        client.pump(Duration::from_millis(150));
        let diag: Vec<String> = client.logged[e_from..]
            .iter()
            .filter_map(|p| match p.first().copied() {
                Some(0x64) if p.len() >= 5 => Some(format!(
                    "sysmsg:{}",
                    i32::from_le_bytes([p[1], p[2], p[3], p[4]])
                )),
                Some(0x4a) => decode_say2(p)
                    .map(|(oid, kind, spk, body)| format!("say2:{oid}:{kind}:{spk}:{body}")),
                _ => None,
            })
            .collect();
        panic!(
            "shopping/town bot {} must accept human party invite: got {join_resp:?} (diag={diag:?})",
            shopper.name
        );
    }
    client.pump(Duration::from_millis(1200));
    let saw_live_errand_prompt = client.logged[e_from..].iter().any(|p| {
        decode_say2(p).is_some_and(|(oid, kind, _, body)| {
            oid == shopper.id && kind == 3 && body.contains("town supply/unload")
        })
    });
    assert!(
        saw_live_errand_prompt,
        "shopping/town bot {} joining human party must emit CHAT_PARTY town-errand prompt",
        shopper.name
    );
    client.withdraw_party();
    let _ = client.wait_opcode(0x50, IO_TIMEOUT);
    println!("HOT_PARTY_ERRAND_CHECK: shopper={} saw_live_errand_prompt={saw_live_errand_prompt}", shopper.name);

    drop(client);
    server.stop();
    assert_stderr_clean(&server.stderr_path, "town_party");
}
