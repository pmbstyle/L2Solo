#![forbid(unsafe_code)]
#![cfg(feature = "bots")]
//! Layer 1 vertical-slice live TCP E2E test with autonomous bots enabled.
//!
//! Runs against freshly bootstrapped isolated temp SQLite databases and ephemeral
//! ports with **zero SQL writes** (read-only SQLite verification only).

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
const READY_TIMEOUT: Duration = Duration::from_secs(20);
const GIRAN_CENTER_X: i32 = 81_920;
const GIRAN_CENTER_Y: i32 = 148_000;
const GIRAN_CENTER_Z: i32 = -3_464;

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
            "l2_layer1_e2e_{tag}_{}_{}_{nanos}",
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
    fn spawn(tag: &str, dir: &TempDirGuard, ini_body: &str) -> Self {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir
            .parent()
            .and_then(Path::parent)
            .expect("resolve repo root");
        let data_dir = repo_root.join("data");
        let default_ini = repo_root.join("config").join("default.ini");
        let override_ini = dir.path.join(format!("{tag}.ini"));
        let db_path = dir.path.join(format!("{tag}.sqlite"));
        let ready_file = dir.path.join(format!("{tag}.ready.json"));
        fs::write(&override_ini, ini_body).expect("write override ini");

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_l2-server"));
        let stderr_path = dir.path.join(format!("{tag}.stderr.log"));
        let stderr_file = fs::File::create(&stderr_path).expect("create stderr log");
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
            assert!(Instant::now() < deadline, "timed out waiting for ready file ({tag})");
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
}

impl ServerGuard {
    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            drop(child.stdin.take());
            let deadline = Instant::now() + Duration::from_secs(5);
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
    let body = &buf[split + 4..];
    serde_json::from_slice(body).unwrap_or_else(|e| {
        panic!("invalid JSON from {path}: {e}; body={}", String::from_utf8_lossy(body))
    })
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
        stream.set_read_timeout(Some(Duration::from_millis(250))).unwrap();
        stream.set_nodelay(true).unwrap();

        let mut pv = PacketWriter::new(0x00);
        pv.write_d(GAME_PROTOCOL);
        Self::write_raw_frame(&mut stream, &pv.finish(true));

        let init = Self::read_raw_frame(&mut stream, IO_TIMEOUT).expect("KeyPacket (0x00)");
        assert!(init.first().copied() == Some(0x00) && init.len() >= 10, "expected KeyPacket");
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

        // Direct zero-auth RequestAuthLogin (0x08)
        let mut al = PacketWriter::new(0x08);
        al.write_s(account)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0);
        client.send(&al.finish(false));

        let csi = client.wait_opcode(0x13, IO_TIMEOUT).expect("CharSelectInfo (0x13)");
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
            let _ = client.wait_opcode(0x19, IO_TIMEOUT).expect("CharCreateOk (0x19)");
            let _ = client.wait_opcode(0x13, IO_TIMEOUT).expect("CharSelectInfo after create");
        }

        let mut sel = PacketWriter::new(0x0d);
        sel.write_d(0).write_h(0).write_d(0).write_d(0).write_d(0);
        client.send(&sel.finish(false));
        let _ = client.wait_opcode(0x15, IO_TIMEOUT).expect("CharSelected (0x15)");

        client.send(&PacketWriter::new(0x03).finish(false));
        let ui = client.wait_opcode(0x04, IO_TIMEOUT).expect("UserInfo (0x04)");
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

    fn change_party_leader(&mut self, target_name: &str) {
        let mut w = PacketWriter::new(0xd0);
        w.write_h(0x0004).write_s(target_name);
        self.send(&w.finish(false));
    }

    fn withdraw_party(&mut self) {
        self.send(&PacketWriter::new(0x2b).finish(false));
    }

    fn pump(&mut self, dur: Duration) {
        let deadline = Instant::now() + dur;
        while Instant::now() < deadline {
            if let Some(mut body) = Self::read_raw_frame(&mut self.stream, Duration::from_millis(80)) {
                self.xor.decrypt_in_place(&mut body);
                self.logged.push(body);
            }
        }
    }

    fn wait_opcode(&mut self, op: u8, timeout: Duration) -> Option<Vec<u8>> {
        let start_idx = self.logged.len();
        self.wait_opcode_from(start_idx, op, timeout)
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
            if let Some(mut body) = Self::read_raw_frame(&mut self.stream, Duration::from_millis(120)) {
                self.xor.decrypt_in_place(&mut body);
                self.logged.push(body);
            }
        }
        None
    }

    fn open_admin(&mut self) {
        let from = self.logged.len();
        self.say_all(".admin");
        let _ = self.wait_opcode_from(from, 0x0f, IO_TIMEOUT).expect(".admin HTML");
        let _ = self.wait_opcode_from(from, 0x25, Duration::from_millis(500));
    }

    fn teleport(&mut self, x: i32, y: i32, z: i32) -> usize {
        let from = self.logged.len();
        self.send_bypass(&format!("admin-teleport {x} {y} {z}"));
        let _ = self
            .wait_opcode_from(from, 0x28, IO_TIMEOUT)
            .expect("TeleportToLocation (0x28)");
        let app_from = self.logged.len();
        self.send(&PacketWriter::new(0x30).finish(false));
        let _ = self.wait_opcode_from(app_from, 0x04, IO_TIMEOUT).expect("UserInfo after Appearing (0x30)");
        self.pump(Duration::from_millis(350));
        from
    }
}

fn read_utf16_str(buf: &[u8], off: &mut usize) -> String {
    let mut chars = Vec::new();
    while *off + 1 < buf.len() {
        let u = u16::from_le_bytes([buf[*off], buf[*off + 1]]);
        *off += 2;
        if u == 0 {
            break;
        }
        chars.push(u);
    }
    String::from_utf16_lossy(&chars)
}

fn decode_char_info_summary(buf: &[u8]) -> Option<(i32, i32, i32, i32, u8, u8, String)> {
    if buf.first().copied() != Some(0x03) || buf.len() < 40 {
        return None;
    }
    let x = i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]);
    let y = i32::from_le_bytes([buf[5], buf[6], buf[7], buf[8]]);
    let z = i32::from_le_bytes([buf[9], buf[10], buf[11], buf[12]]);
    let id = i32::from_le_bytes([buf[17], buf[18], buf[19], buf[20]]);
    // Exact byte alignment with l2_c4_protocol::entity_responses::encode_char_info:
    // name(s), 28 x d, 4 x f, 3 x d (hair, hair_color, face), title(s),
    // 5 x d (clan_id, crest_id, ally_id, ally_crest_id, 0),
    // standing(c), running(c), combat(c), dead(c), invisible(c), mount_type(c), private_store_type(c).
    let mut r = PacketReader::new_from_offset(buf, 21);
    let name = r.read_s().ok()?;
    for _ in 0..28 {
        r.read_d().ok()?;
    }
    for _ in 0..4 {
        r.read_f().ok()?;
    }
    for _ in 0..3 {
        r.read_d().ok()?;
    }
    let _ = r.read_s().ok()?; // title
    for _ in 0..5 {
        r.read_d().ok()?;
    }
    let standing = r.read_c().ok()?;
    for _ in 0..5 {
        r.read_c().ok()?;
    }
    let private_store_type = r.read_c().ok()?;
    Some((id, x, y, z, standing, private_store_type, name))
}

fn decode_items_list_contains(buf: &[u8], expected_self_id: i32) -> Option<bool> {
    if buf.first().copied() != Some(0x1b) || buf.len() < 5 {
        return None;
    }
    let count = i16::from_le_bytes([buf[3], buf[4]]).max(0) as usize;
    let mut off = 5usize;
    for _ in 0..count {
        if off + 28 > buf.len() {
            return None;
        }
        let sid = i32::from_le_bytes([buf[off + 6], buf[off + 7], buf[off + 8], buf[off + 9]]);
        let amt = u32::from_le_bytes([buf[off + 10], buf[off + 11], buf[off + 12], buf[off + 13]]);
        if sid == expected_self_id && amt >= 1 {
            return Some(true);
        }
        off += 28;
    }
    Some(false)
}

fn decode_status_update_hp(buf: &[u8]) -> Option<(i32, Option<i32>, Option<i32>)> {
    if buf.first().copied() != Some(0x0e) || buf.len() < 9 {
        return None;
    }
    let obj_id = i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]);
    let count = i32::from_le_bytes([buf[5], buf[6], buf[7], buf[8]]).max(0) as usize;
    let mut cur_hp = None;
    let mut max_hp = None;
    let mut off = 9usize;
    for _ in 0..count {
        if off + 8 > buf.len() {
            break;
        }
        let attr_id = i32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]);
        let val = i32::from_le_bytes([buf[off + 4], buf[off + 5], buf[off + 6], buf[off + 7]]);
        if attr_id == 0x09 {
            cur_hp = Some(val);
        } else if attr_id == 0x0a {
            max_hp = Some(val);
        }
        off += 8;
    }
    Some((obj_id, cur_hp, max_hp))
}

fn decode_npc_info_id_and_pos(buf: &[u8]) -> Option<(i32, i32, i32, i32, i32)> {
    if buf.first().copied() != Some(0x16) || buf.len() < 32 {
        return None;
    }
    let obj_id = i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]);
    let tmpl_id = i32::from_le_bytes([buf[5], buf[6], buf[7], buf[8]]) - 1_000_000;
    let x = i32::from_le_bytes([buf[13], buf[14], buf[15], buf[16]]);
    let y = i32::from_le_bytes([buf[17], buf[18], buf[19], buf[20]]);
    let z = i32::from_le_bytes([buf[21], buf[22], buf[23], buf[24]]);
    Some((obj_id, tmpl_id, x, y, z))
}

fn decode_html_msg(buf: &[u8]) -> Option<(i32, String)> {
    if buf.first().copied() != Some(0x0f) || buf.len() < 7 {
        return None;
    }
    let obj = i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]);
    let mut off = 5;
    let html = read_utf16_str(buf, &mut off);
    Some((obj, html))
}

fn decode_skills_count(buf: &[u8]) -> Option<usize> {
    if buf.first().copied() != Some(0x58) || buf.len() < 5 {
        return None;
    }
    Some(i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]).max(0) as usize)
}

#[test]
fn layer1_living_bots_giran_and_pve_e2e() {
    let dir = TempDirGuard::new("living_bots");
    let ini = r#"
[General]
maxLevel = 78
progressionPreset = x10
autoLearnSkills = false
autoClassMaster = false

[BotPopulation]
enabled = true
backgroundResolverEnabled = true
; With ~50/50 starter-village vs Giran merchant routing, 8/race (40 starters)
; yields only 5 merchants total (2 in Giran); 20/race (100 starters) gives 6 in
; Giran alongside starter-village merchants, still below default.ini's 30/race.
starterBotsPerRace = 20
maxBots = 100
"#;
    let srv = ServerGuard::spawn("bots", &dir, ini);
    let mut client = LiveClient::login_direct(srv.game_port, "headless_1", "HeadlessChar1");
    client.open_admin();

    // 1. Canonical C4 default mode: autoLearnSkills=false & autoClassMaster=false.
    // On EnterWorld, autoLearnSkills=false leaves only the starter creation skills (no auto-grant),
    // contrasting with layer1_auto_shortcuts_on_e2e where autoLearnSkills=true awards class skills.
    let skills_on_enter: i64 = {
        let conn = open_db_ro(&srv.db_path);
        conn.query_row(
            "SELECT COUNT(*) FROM skills s JOIN characters c ON c.id = s.characterId WHERE c.name = 'HeadlessChar1'",
            [],
            |r| r.get(0),
        )
        .expect("read initial skills count")
    };
    let sl_off = client
        .logged
        .iter()
        .find_map(|p| decode_skills_count(p))
        .expect("SkillsList (0x58) on EnterWorld");
    assert_eq!(
        sl_off as i64, skills_on_enter,
        "EnterWorld SkillsList must match persisted starter skills without autoLearnSkills"
    );
    assert!(
        skills_on_enter <= 2,
        "autoLearnSkills=false must not auto-grant extra class skills on EnterWorld (got {skills_on_enter})"
    );
    // Raise to Lv 20 via GM command (which intentionally grants GM-level skills) to verify
    // autoClassMaster=false still blocks .class and auto-class-master 1 even at Lv 20.
    let lv_from = client.logged.len();
    client.send_bypass("admin-set-level 20");
    let _ = client
        .wait_opcode_from(lv_from, 0x04, IO_TIMEOUT)
        .expect("UserInfo after lv20");
    client.pump(Duration::from_millis(300));
    let pre_cls = client.logged.len();
    client.say_all(".class");
    client.pump(Duration::from_millis(350));
    assert!(
        !client.logged[pre_cls..]
            .iter()
            .filter_map(|p| decode_html_msg(p))
            .any(|(_, h)| h.contains("auto-class-master")),
        "autoClassMaster=false must not open Class Master dialog on .class at Lv20"
    );
    let pre_bp = client.logged.len();
    client.send_bypass("auto-class-master 1");
    assert!(
        client.wait_opcode_from(pre_bp, 0x25, IO_TIMEOUT).is_some(),
        "autoClassMaster=false must refuse auto-class-master bypass at Lv20"
    );
    {
        let conn = open_db_ro(&srv.db_path);
        let class_id: i32 = conn
            .query_row("SELECT classId FROM characters WHERE name = 'HeadlessChar1'", [], |r| r.get(0))
            .expect("read classId");
        assert_eq!(class_id, 0, "autoClassMaster=false must leave classId unchanged");
    }

    // 2. Giran NPC merchant 7082 (Buy + Sell + read-only DB) & Pushkin 7300 (multisell 0xd0).
    let ga_from = client.logged.len();
    client.send_bypass("admin-give-adena HeadlessChar1 500000");
    let _ = client.wait_opcode_from(ga_from, 0x1b, IO_TIMEOUT).expect("grant adena for 7082");
    let from_7082 = client.teleport(80_518, 147_873, -3_506);
    let npc_7082 = client.logged[from_7082..]
        .iter()
        .filter_map(|p| decode_npc_info_id_and_pos(p))
        .find(|n| n.1 == 7082)
        .expect("Giran merchant 7082 in AoI");
    client.action(npc_7082.0, npc_7082.2, npc_7082.3, npc_7082.4);
    let t_from = client.logged.len();
    client.action(npc_7082.0, npc_7082.2, npc_7082.3, npc_7082.4);
    let html_7082_pkt = client.wait_opcode_from(t_from, 0x0f, IO_TIMEOUT).expect("7082 HTML");
    let (html_7082_oid, html_7082) = decode_html_msg(&html_7082_pkt).expect("decode 7082 html");
    let bl_from = client.logged.len();
    client.send_bypass("buy-shop npc");
    let pl = client.wait_opcode_from(bl_from, 0x11, IO_TIMEOUT).expect("7082 PurchaseList (0x11)");
    assert!(pl.len() >= 11 + 32, "7082 PurchaseList must contain >= 1 item");
    let pl_list_id = i32::from_le_bytes([pl[5], pl[6], pl[7], pl[8]]);
    let pl_count = i16::from_le_bytes([pl[9], pl[10]]).max(0) as usize;
    let mut best_entry: Option<(i32, i64)> = None;
    for i in 0..pl_count {
        let off = 11 + i * 32;
        if off + 32 > pl.len() { break; }
        let sid = i32::from_le_bytes([pl[off + 6], pl[off + 7], pl[off + 8], pl[off + 9]]);
        let price = u32::from_le_bytes([pl[off + 28], pl[off + 29], pl[off + 30], pl[off + 31]]) as i64;
        if price > 0 && best_entry.is_none_or(|b| price < b.1) {
            best_entry = Some((sid, price));
        }
    }
    let (pl_item_id, pl_unit_price) = best_entry.expect("7082 PurchaseList positive-price item");
    let _ = client.wait_opcode_from(bl_from, 0x25, Duration::from_millis(400));
    let (adena_pre_7082, qty_pre_7082): (i64, i64) = {
        let conn = open_db_ro(&srv.db_path);
        let a = conn.query_row(
            "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = 'HeadlessChar1' AND i.selfId = 57",
            [], |r| r.get(0),
        ).unwrap();
        let q = conn.query_row(
            "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = 'HeadlessChar1' AND i.selfId = ?1",
            [pl_item_id], |r| r.get(0),
        ).unwrap();
        (a, q)
    };
    // Exact 17-byte RequestBuyItem (0x1f): decode_purchase rejects 4-byte padded packets.
    let mut buy_raw = Vec::with_capacity(17);
    buy_raw.push(0x1f);
    buy_raw.extend_from_slice(&pl_list_id.to_le_bytes());
    buy_raw.extend_from_slice(&1i32.to_le_bytes());
    buy_raw.extend_from_slice(&pl_item_id.to_le_bytes());
    buy_raw.extend_from_slice(&1i32.to_le_bytes());
    let b7082_from = client.logged.len();
    client.send(&buy_raw);
    let _ = client.wait_opcode_from(b7082_from, 0x1b, IO_TIMEOUT).unwrap_or_else(|| {
        let ops: Vec<Option<u8>> = client.logged[b7082_from..].iter().map(|p| p.first().copied()).collect();
        let stderr = fs::read_to_string(dir.path.join("bots.stderr.log")).unwrap_or_default();
        let conn = open_db_ro(&srv.db_path);
        let pos: (i32, i32, i32) = conn
            .query_row("SELECT locX, locY, locZ FROM characters WHERE name = 'HeadlessChar1'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap_or((0, 0, 0));
        let item_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = 'HeadlessChar1'", [], |r| r.get(0))
            .unwrap_or(-1);
        panic!(
            "7082 buy 0x1b missing (npc={npc_7082:?} html_oid={html_7082_oid} html_len={} player_pos={pos:?} item_count={item_count} pl_len={} pl_count={pl_count} list={pl_list_id} item={pl_item_id} price={pl_unit_price} buy_len={} adena_pre={adena_pre_7082} ops={ops:?} stderr_tail={})",
            html_7082.len(),
            pl.len(),
            buy_raw.len(),
            stderr.chars().rev().take(800).collect::<String>().chars().rev().collect::<String>()
        );
    });
    let (adena_mid_7082, qty_mid_7082): (i64, i64) = {
        let conn = open_db_ro(&srv.db_path);
        let a = conn.query_row(
            "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = 'HeadlessChar1' AND i.selfId = 57",
            [], |r| r.get(0),
        ).unwrap();
        let q = conn.query_row(
            "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = 'HeadlessChar1' AND i.selfId = ?1",
            [pl_item_id], |r| r.get(0),
        ).unwrap();
        (a, q)
    };
    assert_eq!(adena_pre_7082 - adena_mid_7082, pl_unit_price, "7082 buy Adena delta mismatch");
    assert_eq!(qty_mid_7082, qty_pre_7082 + 1, "7082 buy item DB qty mismatch");

    let sl_from = client.logged.len();
    client.send_bypass("sell-shop");
    let sl = client.wait_opcode_from(sl_from, 0x10, IO_TIMEOUT).expect("7082 SellList (0x10)");
    let sl_count = i16::from_le_bytes([sl[9], sl[10]]).max(0) as usize;
    let mut found_sell = None;
    for i in 0..sl_count {
        let off = 11 + i * 32;
        if off + 32 > sl.len() { break; }
        let oid = i32::from_le_bytes([sl[off + 2], sl[off + 3], sl[off + 4], sl[off + 5]]);
        let sid = i32::from_le_bytes([sl[off + 6], sl[off + 7], sl[off + 8], sl[off + 9]]);
        let price = u32::from_le_bytes([sl[off + 28], sl[off + 29], sl[off + 30], sl[off + 31]]) as i64;
        if sid == pl_item_id {
            found_sell = Some((oid, sid, price));
            break;
        }
    }
    let (sell_oid, sell_sid, sell_price) = found_sell.expect("7082 SellList must include bought item");
    // Exact 21-byte RequestSellItem (0x1e): decode_sell rejects 4-byte padded packets.
    let mut sell_raw = Vec::with_capacity(21);
    sell_raw.push(0x1e);
    sell_raw.extend_from_slice(&0i32.to_le_bytes());
    sell_raw.extend_from_slice(&1i32.to_le_bytes());
    sell_raw.extend_from_slice(&sell_oid.to_le_bytes());
    sell_raw.extend_from_slice(&sell_sid.to_le_bytes());
    sell_raw.extend_from_slice(&1i32.to_le_bytes());
    let s7082_from = client.logged.len();
    client.send(&sell_raw);
    let _ = client.wait_opcode_from(s7082_from, 0x1b, IO_TIMEOUT).expect("7082 sell 0x1b");
    let (adena_post_7082, qty_post_7082): (i64, i64) = {
        let conn = open_db_ro(&srv.db_path);
        let a = conn.query_row(
            "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = 'HeadlessChar1' AND i.selfId = 57",
            [], |r| r.get(0),
        ).unwrap();
        let q = conn.query_row(
            "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = 'HeadlessChar1' AND i.selfId = ?1",
            [pl_item_id], |r| r.get(0),
        ).unwrap();
        (a, q)
    };
    assert_eq!(adena_post_7082 - adena_mid_7082, sell_price, "7082 sell Adena delta mismatch");
    assert_eq!(qty_post_7082, qty_pre_7082, "7082 sell item DB qty mismatch");

    let from_7300 = client.teleport(77_458, 148_169, -3_595);
    let npc_7300 = client.logged[from_7300..]
        .iter()
        .filter_map(|p| decode_npc_info_id_and_pos(p))
        .find(|n| n.1 == 7300)
        .expect("Blacksmith Pushkin 7300 in AoI");
    client.action(npc_7300.0, npc_7300.2, npc_7300.3, npc_7300.4);
    let p_from = client.logged.len();
    client.action(npc_7300.0, npc_7300.2, npc_7300.3, npc_7300.4);
    let _ = client.wait_opcode_from(p_from, 0x0f, IO_TIMEOUT).expect("7300 HTML");
    let ms_from = client.logged.len();
    client.send_bypass("multisell 7300");
    let ms = client.wait_opcode_from(ms_from, 0xd0, IO_TIMEOUT).expect("7300 MultiSell (0xd0)");
    let ms_count = i32::from_le_bytes([ms[17], ms[18], ms[19], ms[20]]);
    assert!(ms_count > 0, "Pushkin 7300 multisell must return entries");

    // 3. Giran plaza seated traders across >= 3 quadrants + live player purchase from a bot trader.
    let giran_from = client.teleport(GIRAN_CENTER_X, GIRAN_CENTER_Y, GIRAN_CENTER_Z);
    let mut store_msgs: HashMap<i32, u8> = HashMap::new();
    let mut char_infos: HashMap<i32, (i32, i32, i32, u8, u8, String)> = HashMap::new();
    let mut giran_scan = giran_from;
    let giran_deadline = Instant::now() + Duration::from_secs(12);
    while Instant::now() < giran_deadline {
        client.pump(Duration::from_millis(500));
        while giran_scan < client.logged.len() {
            let pkt = &client.logged[giran_scan];
            giran_scan += 1;
            match pkt.first().copied() {
                Some(0x03) => {
                    if let Some((id, x, y, z, st, ps, name)) = decode_char_info_summary(pkt) {
                        if id != client.actor_id {
                            char_infos.insert(id, (x, y, z, st, ps, name));
                        }
                    }
                }
                Some(op @ (0x9c | 0xb9 | 0xdb)) if pkt.len() >= 5 => {
                    let id = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                    store_msgs.insert(id, op);
                }
                _ => {}
            }
        }
        let quads: HashSet<(bool, bool)> = store_msgs
            .keys()
            .filter_map(|id| char_infos.get(id))
            .filter(|(_, _, _, standing, ps, _)| *standing == 0 && *ps != 0)
            .map(|(x, y, _, _, _, _)| (*x >= GIRAN_CENTER_X, *y >= GIRAN_CENTER_Y))
            .collect();
        if quads.len() >= 3
            && store_msgs.iter().any(|(id, &op)| {
                op == 0x9c
                    && char_infos
                        .get(id)
                        .is_some_and(|(_, _, _, st, ps, _)| *st == 0 && *ps != 0)
            })
        {
            break;
        }
    }
    let seated_traders: Vec<(i32, i32, i32, i32, u8, u8, String)> = store_msgs
        .iter()
        .filter_map(|(&id, &_op)| {
            let (x, y, z, standing, ps, name) = char_infos.get(&id)?.clone();
            Some((id, x, y, z, standing, ps, name))
        })
        .collect();
    let quadrants: HashSet<(bool, bool)> = seated_traders
        .iter()
        .filter(|t| t.4 == 0 && t.5 != 0)
        .map(|t| (t.1 >= GIRAN_CENTER_X, t.2 >= GIRAN_CENTER_Y))
        .collect();
    assert!(
        quadrants.len() >= 3,
        "expected seated Giran traders (standing=0, private_store!=0) in >=3 quadrants, got {:?} (traders={:?})",
        quadrants,
        seated_traders
    );

    let Some(&(seller_id, sx, sy, sz, _, _, _)) = seated_traders
        .iter()
        .find(|t| store_msgs.get(&t.0) == Some(&0x9c) && t.4 == 0 && t.5 != 0)
    else {
        panic!("expected at least one seated Sell trader (0x9c, standing=0) in Giran plaza");
    };
    {
        let g_from = client.logged.len();
        client.send_bypass("admin-give-adena HeadlessChar1 5000000");
        let _ = client.wait_opcode_from(g_from, 0x1b, IO_TIMEOUT).expect("admin adena");
        let _ = client.teleport(sx + 20, sy, sz);
        client.action(seller_id, sx, sy, sz);
        let l_from = client.logged.len();
        client.action(seller_id, sx, sy, sz);
        let list_pkt = client
            .wait_opcode_from(l_from, 0x9b, IO_TIMEOUT)
            .expect("PrivateStoreListSell (0x9b)");
        let after_9b = client.logged.len();
        let _ = client.wait_opcode_from(after_9b, 0x25, Duration::from_millis(600));
        assert!(list_pkt.len() >= 17 + 34, "bot seller must expose >=1 item");
        let obj_id = i32::from_le_bytes([list_pkt[21], list_pkt[22], list_pkt[23], list_pkt[24]]);
        let item_self_id = i32::from_le_bytes([list_pkt[25], list_pkt[26], list_pkt[27], list_pkt[28]]);
        let price = i32::from_le_bytes([list_pkt[43], list_pkt[44], list_pkt[45], list_pkt[46]]);
        let (adena_before, qty_before): (i64, i64) = {
            let conn = open_db_ro(&srv.db_path);
            let a = conn.query_row(
                "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = 'HeadlessChar1' AND i.selfId = 57",
                [], |r| r.get(0),
            ).expect("pre adena");
            let q = conn.query_row(
                "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = 'HeadlessChar1' AND i.selfId = ?1",
                [item_self_id], |r| r.get(0),
            ).expect("pre item qty");
            (a, q)
        };
        // Negative control: bogus obj_id must be refused with Adena and DB qty unchanged.
        let mut bad_buy = Vec::with_capacity(21);
        bad_buy.push(0x79);
        bad_buy.extend_from_slice(&seller_id.to_le_bytes());
        bad_buy.extend_from_slice(&1i32.to_le_bytes());
        bad_buy.extend_from_slice(&999_999_999i32.to_le_bytes());
        bad_buy.extend_from_slice(&1i32.to_le_bytes());
        bad_buy.extend_from_slice(&price.to_le_bytes());
        let neg_from = client.logged.len();
        client.send(&bad_buy);
        assert!(
            client.wait_opcode_from(neg_from, 0x25, Duration::from_millis(600)).is_some(),
            "bogus 0x79 must be explicitly refused with ActionFailed (0x25)"
        );
        let (adena_after_neg, qty_after_neg): (i64, i64) = {
            let conn = open_db_ro(&srv.db_path);
            let a = conn.query_row(
                "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = 'HeadlessChar1' AND i.selfId = 57",
                [], |r| r.get(0),
            ).expect("post neg adena");
            let q = conn.query_row(
                "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = 'HeadlessChar1' AND i.selfId = ?1",
                [item_self_id], |r| r.get(0),
            ).expect("post neg item qty");
            (a, q)
        };
        assert_eq!(adena_after_neg, adena_before, "bogus 0x79 must not debit Adena");
        assert_eq!(qty_after_neg, qty_before, "bogus 0x79 must not grant items");

        // Reopen the seller's store list before positive purchase (failed 0x79 may clear active trade session).
        let l2_from = client.logged.len();
        client.action(seller_id, sx, sy, sz);
        let _ = client
            .wait_opcode_from(l2_from, 0x9b, IO_TIMEOUT)
            .expect("reopen PrivateStoreListSell (0x9b)");

        // Positive control: exact 21-byte RequestPrivateStoreBuy (0x79).
        let mut buy_raw = Vec::with_capacity(21);
        buy_raw.push(0x79);
        buy_raw.extend_from_slice(&seller_id.to_le_bytes());
        buy_raw.extend_from_slice(&1i32.to_le_bytes());
        buy_raw.extend_from_slice(&obj_id.to_le_bytes());
        buy_raw.extend_from_slice(&1i32.to_le_bytes());
        buy_raw.extend_from_slice(&price.to_le_bytes());
        let b_from = client.logged.len();
        client.send(&buy_raw);
        let inv_pkt = client
            .wait_opcode_from(b_from, 0x1b, IO_TIMEOUT)
            .expect("ItemsList (0x1b) after buying from bot trader");
        assert_eq!(
            decode_items_list_contains(&inv_pkt, item_self_id),
            Some(true),
            "ItemsList (0x1b) after bot purchase must contain selfId={item_self_id}"
        );
        let (adena_after, qty_after): (i64, i64) = {
            let conn = open_db_ro(&srv.db_path);
            let a = conn.query_row(
                "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = 'HeadlessChar1' AND i.selfId = 57",
                [], |r| r.get(0),
            ).expect("post adena");
            let q = conn.query_row(
                "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = 'HeadlessChar1' AND i.selfId = ?1",
                [item_self_id], |r| r.get(0),
            ).expect("post item qty");
            (a, q)
        };
        assert_eq!(
            adena_before - adena_after,
            i64::from(price),
            "buying from bot trader must debit exact price {price} ({adena_before} -> {adena_after})"
        );
        assert_eq!(
            qty_after,
            qty_before + 1,
            "buying from bot trader must persist +1 of selfId={item_self_id} ({qty_before} -> {qty_after})"
        );
    }

    // 4. Live bot-vs-mob PvE combat + wall-safe movement.
    let state_json = http_get_json(srv.observer_port, "/observer/api/snapshot");
    let hunters: Vec<(i64, i32, i32, i32)> = state_json
        .get("bots")
        .and_then(Value::as_array)
        .expect("observer bots array")
        .iter()
        .filter(|b| b.get("mode").and_then(Value::as_str) == Some("hunting"))
        .filter_map(|b| {
            let id = b.get("id").and_then(Value::as_i64)?;
            let loc = b.get("loc")?;
            let x = loc.get("locX").and_then(Value::as_i64)? as i32;
            let y = loc.get("locY").and_then(Value::as_i64)? as i32;
            let z = loc.get("locZ").and_then(Value::as_i64)? as i32;
            Some((id, x, y, z))
        })
        .collect();
    assert!(!hunters.is_empty(), "expected active hunting bots in fresh world");
    // Pick the least crowded hunting spot (fewest peer hunters within 1200u) so a
    // mob isn't burst down by 3+ bots before it can swing back in retaliation.
    let &(_, hx, hy, hz) = hunters
        .iter()
        .min_by_key(|&&(id, x, y, _)| {
            let peers = hunters
                .iter()
                .filter(|&&(oid, ox, oy, _)| {
                    oid != id
                        && i64::from(ox - x).pow(2) + i64::from(oy - y).pow(2) <= 1_200i64 * 1_200
                })
                .count();
            (peers, id)
        })
        .expect("hunter");
    let hunt_from = client.teleport(hx, hy, hz);
    let mut scan_idx = hunt_from;
    let mut saw_bot_ids: HashSet<i32> = HashSet::new();
    let mut saw_mob_ids: HashSet<i32> = HashSet::new();
    let mut mob_last_hp: HashMap<i32, i32> = HashMap::new();
    let mut saw_bot_attack = false;
    let mut saw_mob_retaliate = false;
    let mut saw_mob_hp_drop = false;
    let mut saw_mob_die = false;
    let mut saw_bot_move = false;
    let combat_deadline = Instant::now() + Duration::from_secs(25);
    while Instant::now() < combat_deadline {
        client.pump(Duration::from_millis(400));
        while scan_idx < client.logged.len() {
            let pkt = &client.logged[scan_idx];
            scan_idx += 1;
            match pkt.first().copied() {
                Some(0x03) if pkt.len() >= 21 => {
                    let id = i32::from_le_bytes([pkt[17], pkt[18], pkt[19], pkt[20]]);
                    if id != client.actor_id {
                        saw_bot_ids.insert(id);
                    }
                }
                Some(0x16) => {
                    if let Some((oid, _, _, _, _)) = decode_npc_info_id_and_pos(pkt) {
                        saw_mob_ids.insert(oid);
                    }
                }
                Some(0x01) if pkt.len() >= 5 => {
                    let oid = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                    if saw_bot_ids.contains(&oid) {
                        saw_bot_move = true;
                    }
                }
                Some(0x05) if pkt.len() >= 9 => {
                    let att = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                    let tgt = i32::from_le_bytes([pkt[5], pkt[6], pkt[7], pkt[8]]);
                    if saw_bot_ids.contains(&att) && saw_mob_ids.contains(&tgt) {
                        saw_bot_attack = true;
                    } else if saw_mob_ids.contains(&att) && saw_bot_ids.contains(&tgt) {
                        saw_mob_retaliate = true;
                    }
                }
                Some(0x76) if pkt.len() >= 21 => {
                    // MagicSkillLaunched: opcode(1) + actor_id(4) + skill_id(4) + level(4) + target_count(4) + target_ids[..](4*n)
                    let att = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                    let count = i32::from_le_bytes([pkt[13], pkt[14], pkt[15], pkt[16]]).max(0) as usize;
                    if saw_bot_ids.contains(&att) {
                        for i in 0..count {
                            let off = 17 + i * 4;
                            if off + 4 > pkt.len() {
                                break;
                            }
                            let tgt = i32::from_le_bytes([pkt[off], pkt[off + 1], pkt[off + 2], pkt[off + 3]]);
                            if saw_mob_ids.contains(&tgt) {
                                saw_bot_attack = true;
                                break;
                            }
                        }
                    }
                }
                Some(0x0e) => {
                    if let Some((oid, Some(cur_hp), max_hp_opt)) = decode_status_update_hp(pkt) {
                        if saw_mob_ids.contains(&oid) {
                            let prev = mob_last_hp.get(&oid).copied().or(max_hp_opt);
                            if prev.is_some_and(|p| cur_hp < p) {
                                saw_mob_hp_drop = true;
                            }
                            mob_last_hp.insert(oid, cur_hp);
                        }
                    }
                }
                Some(0x06) if pkt.len() >= 5 => {
                    let oid = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                    if saw_mob_ids.contains(&oid) {
                        saw_mob_die = true;
                    }
                }
                _ => {}
            }
        }
        if saw_bot_attack && saw_mob_retaliate && saw_mob_hp_drop && saw_mob_die && saw_bot_move {
            break;
        }
    }
    println!(
        "PVE bots={} mobs={} move={saw_bot_move} attack={saw_bot_attack} retaliate={saw_mob_retaliate} hp_drop={saw_mob_hp_drop} die={saw_mob_die}",
        saw_bot_ids.len(),
        saw_mob_ids.len()
    );
    assert!(saw_bot_move, "expected AoI bot movement packets (0x01)");
    assert!(saw_bot_attack, "expected AoI bot Attack (0x05) / MagicSkillLaunched (0x76) on real mob");
    assert!(saw_mob_retaliate, "expected real mob retaliation (0x05) onto bot");
    assert!(saw_mob_hp_drop, "expected real mob StatusUpdate (0x0e) CUR_HP decrease");
    assert!(saw_mob_die, "expected real mob Die (0x06) killed by bot");

    // 5. Runtime perf gate: livePerf p95 under bots-enabled load.
    let perf = http_get_json(srv.observer_port, "/observer/api/perf");
    let tick_total = perf
        .get("subsystems")
        .and_then(|s| s.get("tick_total"))
        .expect("perf tick_total");
    let count = tick_total.get("count").and_then(Value::as_u64).unwrap_or(0);
    let p95 = tick_total
        .get("p95_ms")
        .and_then(Value::as_f64)
        .expect("perf tick_total.p95_ms");
    assert!(count > 0, "livePerf tick_total.count must be > 0");
    assert!(p95.is_finite() && p95 >= 0.0, "livePerf p95 must be finite non-negative, got {p95}");
    let budget_ms = if std::env::var("CI").is_ok() && cfg!(debug_assertions) {
        60.0
    } else {
        25.0
    };
    println!("livePerf bots=on count={count} tick_total.p95_ms={p95:.3} budget_ms={budget_ms:.1}");
    assert!(p95 <= budget_ms, "livePerf p95 ({p95:.3} ms) exceeded {budget_ms:.1}ms budget");
}

#[test]
fn layer1_auto_shortcuts_on_e2e() {
    let dir = TempDirGuard::new("auto_shortcuts");
    let ini = r#"
[General]
maxLevel = 78
progressionPreset = x10
autoLearnSkills = true
autoClassMaster = true

[BotPopulation]
enabled = false
"#;
    let srv = ServerGuard::spawn("auto_on", &dir, ini);
    let mut client = LiveClient::login_direct(srv.game_port, "headless_2", "HeadlessChar2");

    // EnterWorld with autoLearnSkills=true leaves/ensures starter class skills are present
    // (Human Fighter Lv 1 canonically has 2 starter skills).
    let sl = client
        .logged
        .iter()
        .find_map(|p| decode_skills_count(p))
        .expect("SkillsList (0x58) on EnterWorld");
    assert!(
        sl > 0,
        "autoLearnSkills=true must ensure starter class skills on EnterWorld (got {sl})"
    );

    // Level up to 20 -> Class Master dialog opens with valid Lv 20 child branches.
    client.open_admin();
    let lv_from = client.logged.len();
    client.send_bypass("admin-set-level 20");
    let _ = client.wait_opcode_from(lv_from, 0x04, IO_TIMEOUT).expect("UserInfo after lv20");
    client.pump(Duration::from_millis(300));
    let cls_from = client.logged.len();
    client.say_all(".class");
    let cm_pkt = client
        .wait_opcode_from(cls_from, 0x0f, IO_TIMEOUT)
        .expect(".class opens Class Master HTML");
    let after_cm = client.logged.len();
    let _ = client.wait_opcode_from(after_cm, 0x25, Duration::from_millis(600));
    let (_, cm_html) = decode_html_msg(&cm_pkt).expect("decode Class Master HTML");
    assert!(
        cm_html.contains("auto-class-master 1")
            && cm_html.contains("auto-class-master 4")
            && cm_html.contains("auto-class-master 7"),
        "expected Human Fighter Lv20 branches in Class Master HTML: {cm_html}"
    );

    // Negative control: invalid branch (2 = Gladiator, Lv 40!) refused with classId unchanged.
    let bad_from = client.logged.len();
    client.send_bypass("auto-class-master 2");
    assert!(
        client.wait_opcode_from(bad_from, 0x25, IO_TIMEOUT).is_some(),
        "invalid branch must be refused with ActionFailed (0x25)"
    );
    {
        let conn = open_db_ro(&srv.db_path);
        let cid: i32 = conn
            .query_row("SELECT classId FROM characters WHERE name = 'HeadlessChar2'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cid, 0, "invalid branch must leave classId=0");
    }

    // Positive control: valid branch (1 = Warrior) promotes class and auto-learns Warrior skills.
    let skills_before_transfer: i64 = {
        let conn = open_db_ro(&srv.db_path);
        conn.query_row(
            "SELECT COUNT(*) FROM skills s JOIN characters c ON c.id = s.characterId WHERE c.name = 'HeadlessChar2'",
            [],
            |r| r.get(0),
        )
        .expect("read pre-transfer skill count")
    };
    let ok_from = client.logged.len();
    client.send_bypass("auto-class-master 1");
    let _ = client.wait_opcode_from(ok_from, 0x58, IO_TIMEOUT).expect("SkillsList after transfer");
    let _ = client.wait_opcode_from(ok_from, 0x04, IO_TIMEOUT).expect("UserInfo after transfer");
    let conn = open_db_ro(&srv.db_path);
    let (class_id, skill_count): (i32, i64) = conn
        .query_row(
            "SELECT c.classId, (SELECT COUNT(*) FROM skills s WHERE s.characterId = c.id) FROM characters c WHERE c.name = 'HeadlessChar2'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("read promoted classId and skill count");
    assert_eq!(class_id, 1, "valid Lv20 branch must persist classId=1 (Warrior)");
    assert!(
        skill_count > skills_before_transfer,
        "autoLearnSkills=true must persist additional Warrior skills ({skills_before_transfer} -> {skill_count})"
    );
}

#[test]
fn layer1_auto_class_master_without_auto_learn_e2e() {
    let dir = TempDirGuard::new("auto_cm_only");
    let ini = r#"
[General]
maxLevel = 78
progressionPreset = x10
autoLearnSkills = false
autoClassMaster = true

[BotPopulation]
enabled = false
"#;
    let srv = ServerGuard::spawn("auto_cm_only", &dir, ini);
    let mut client = LiveClient::login_direct(srv.game_port, "headless_3", "HeadlessChar3");
    client.open_admin();
    let lv_from = client.logged.len();
    client.send_bypass("admin-set-level 20");
    let _ = client.wait_opcode_from(lv_from, 0x04, IO_TIMEOUT).expect("UserInfo after lv20");
    client.pump(Duration::from_millis(250));

    let skills_before: i64 = {
        let conn = open_db_ro(&srv.db_path);
        conn.query_row(
            "SELECT COUNT(*) FROM skills s JOIN characters c ON c.id = s.characterId WHERE c.name = 'HeadlessChar3'",
            [],
            |r| r.get(0),
        )
        .expect("read pre-transfer skill count")
    };
    let ok_from = client.logged.len();
    client.send_bypass("auto-class-master 1");
    let _ = client.wait_opcode_from(ok_from, 0x58, IO_TIMEOUT).expect("SkillsList after transfer");
    let _ = client.wait_opcode_from(ok_from, 0x04, IO_TIMEOUT).expect("UserInfo after transfer");

    let conn = open_db_ro(&srv.db_path);
    let (class_id, skills_after): (i32, i64) = conn
        .query_row(
            "SELECT c.classId, (SELECT COUNT(*) FROM skills s WHERE s.characterId = c.id) FROM characters c WHERE c.name = 'HeadlessChar3'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("read promoted classId and skill count");
    assert_eq!(class_id, 1, "autoClassMaster=true must promote classId=1 (Warrior)");
    assert_eq!(
        skills_after, skills_before,
        "autoLearnSkills=false must not auto-grant Warrior skills during auto-class-master transfer ({skills_before} -> {skills_after})"
    );
}

#[test]
fn decode_char_info_summary_matches_encode_char_info() {
    use l2_c4_protocol::entity_responses::{encode_char_info, CHAR_INFO_INTS_LEN};
    let mut seated_ints = [0i32; CHAR_INFO_INTS_LEN];
    seated_ints[0] = 82_000;
    seated_ints[1] = 148_500;
    seated_ints[2] = -3_464;
    seated_ints[4] = 2_000_005;
    seated_ints[7] = 55; // Bounty Hunter (non-zero MSB check if misaligned)
    seated_ints[31] = 0; // standing = 0 (sitting)
    seated_ints[35] = 1; // private_store_type = Sell (1)
    let f64s = [1.0, 1.0, 8.0, 23.0];
    let seated_pkt = encode_char_info(&seated_ints, &f64s, "ShopBot", "Selling Items", &[]);
    assert_eq!(
        decode_char_info_summary(&seated_pkt),
        Some((2_000_005, 82_000, 148_500, -3_464, 0, 1, "ShopBot".to_string()))
    );

    let mut standing_ints = seated_ints;
    standing_ints[4] = 2_000_006;
    standing_ints[31] = 1; // standing = 1 (upright)
    standing_ints[35] = 0; // no private store
    let standing_pkt = encode_char_info(&standing_ints, &f64s, "Walker", "", &[]);
    assert_eq!(
        decode_char_info_summary(&standing_pkt),
        Some((2_000_006, 82_000, 148_500, -3_464, 1, 0, "Walker".to_string()))
    );
}

fn decode_join_party(buf: &[u8]) -> Option<i32> {
    if buf.first().copied() != Some(0x3a) || buf.len() < 5 {
        return None;
    }
    Some(i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]))
}

fn decode_party_small_window_add_id(buf: &[u8]) -> Option<(i32, i32, String)> {
    // opcode(1) + leader_id(4) + dist(4) + member_id(4) + name(utf16z)
    if buf.first().copied() != Some(0x4f) || buf.len() < 15 {
        return None;
    }
    let leader_id = i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]);
    let member_id = i32::from_le_bytes([buf[9], buf[10], buf[11], buf[12]]);
    let mut off = 13usize;
    let name = read_utf16_str(buf, &mut off);
    Some((leader_id, member_id, name))
}

fn decode_say2(buf: &[u8]) -> Option<(i32, i32, String, String)> {
    if buf.first().copied() != Some(0x4a) || buf.len() < 11 {
        return None;
    }
    let oid = i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]);
    let kind = i32::from_le_bytes([buf[5], buf[6], buf[7], buf[8]]);
    let mut off = 9usize;
    let speaker = read_utf16_str(buf, &mut off);
    let text = read_utf16_str(buf, &mut off);
    Some((oid, kind, speaker, text))
}

fn assert_stderr_clean(stderr_path: &Path, tag: &str) {
    let stderr = fs::read_to_string(stderr_path).unwrap_or_default();
    let bad_markers = [
        "panicked at",
        "SQLITE_BUSY",
        "database is locked",
        "failed to persist",
        "settle_cold_bot_afk_sell_line failed",
        "WorldStore lock poisoned",
    ];
    for marker in bad_markers {
        assert!(
            !stderr.contains(marker),
            "{tag}: unexpected runtime error marker {marker:?} in stderr:\n{stderr}"
        );
    }
}

fn pick_hunting_bot_cluster(snap: &Value) -> Option<(i64, i32, i32, i32)> {
    let hunters: Vec<(i64, i32, i32, i32)> = snap
        .get("bots")
        .and_then(Value::as_array)?
        .iter()
        .filter(|b| b.get("mode").and_then(Value::as_str) == Some("hunting"))
        .filter_map(|b| {
            let id = b.get("id").and_then(Value::as_i64)?;
            let loc = b.get("loc")?;
            Some((
                id,
                loc.get("locX").and_then(Value::as_i64)? as i32,
                loc.get("locY").and_then(Value::as_i64)? as i32,
                loc.get("locZ").and_then(Value::as_i64)? as i32,
            ))
        })
        .collect();
    let cluster_sq = 1500.0_f64 * 1500.0_f64;
    hunters
        .iter()
        .copied()
        .max_by_key(|&(id, x, y, _)| {
            let nearby = hunters
                .iter()
                .filter(|&&(_, ox, oy, _)| {
                    let dx = f64::from(ox - x);
                    let dy = f64::from(oy - y);
                    dx * dx + dy * dy <= cluster_sq
                })
                .count();
            (nearby, std::cmp::Reverse(id))
        })
}

fn bots_within_radius(snap: &Value, x: i32, y: i32, radius: f64) -> Vec<String> {
    let r_sq = radius * radius;
    snap.get("bots")
        .and_then(Value::as_array)
        .map(|bots| {
            bots.iter()
                .filter_map(|b| {
                    let loc = b.get("loc")?;
                    let bx = loc.get("locX").and_then(Value::as_i64)? as i32;
                    let by = loc.get("locY").and_then(Value::as_i64)? as i32;
                    let dx = f64::from(bx - x);
                    let dy = f64::from(by - y);
                    let dist_sq = dx * dx + dy * dy;
                    if dist_sq <= r_sq {
                        let id = b.get("id").and_then(Value::as_i64).unwrap_or(-1);
                        let mode = b.get("mode").and_then(Value::as_str).unwrap_or("?");
                        let phase = b.get("phase").and_then(Value::as_str).unwrap_or("?");
                        Some(format!("id={id}(mode={mode},phase={phase},d={:.0})", dist_sq.sqrt()))
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn living_bots_accelerated_progression_market_clans_and_persistence_e2e() {
    let dir = TempDirGuard::new("bots_accel");
    let ini = r#"
[General]
maxLevel = 78
progressionPreset = x10
worldTimeScale = 100
autoLearnSkills = true
autoClassMaster = true

[BotPopulation]
enabled = true
backgroundResolverEnabled = true
backgroundPartyEnabled = true
starterBotsPerRace = 8
maxBots = 48
generatedColdSeedDelayMs = 2000

[ClanSimulation]
enabled = true
resolveIntervalMs = 5000
founderMinLevel = 20
founderQuorum = 5
maxBotClans = 10
"#;
    let mut srv = ServerGuard::spawn("bots_accel", &dir, ini);

    // Phase 1: Pure cold living world accelerated at 100x with ZERO players and ZERO SQL writes.
    let deadline = Instant::now() + Duration::from_secs(25);
    let mut last_snap = Value::Null;
    let mut obs_kills = 0u64;
    let mut obs_exp = 0i64;
    let mut obs_adena = 0i64;
    let mut obs_max_level = 1i64;
    let mut obs_leveled_bots = 0usize;
    let mut obs_promoted_bots = 0usize;
    let mut obs_clans = 0usize;
    let mut obs_market_trades = 0u64;
    let mut obs_parties = 0u64;
    let mut obs_merchants = 0usize;

    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(400));
        let snap = http_get_json(srv.observer_port, "/observer/api/snapshot");
        let bots = snap
            .get("bots")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        obs_kills = bots
            .iter()
            .filter_map(|b| b.get("kills").and_then(Value::as_u64))
            .sum();
        obs_exp = bots
            .iter()
            .filter_map(|b| b.get("exp").and_then(Value::as_i64))
            .sum();
        obs_adena = bots
            .iter()
            .filter_map(|b| b.get("adena").and_then(Value::as_i64))
            .sum();
        obs_max_level = bots
            .iter()
            .filter_map(|b| b.get("level").and_then(Value::as_i64))
            .max()
            .unwrap_or(1);
        obs_leveled_bots = bots
            .iter()
            .filter(|b| b.get("level").and_then(Value::as_i64).unwrap_or(1) > 1)
            .count();
        obs_promoted_bots = bots
            .iter()
            .filter(|b| {
                let cid = b.get("classId").and_then(Value::as_i64).unwrap_or(0);
                !matches!(cid, 0 | 10 | 18 | 25 | 31 | 38 | 44 | 49 | 53)
            })
            .count();
        obs_merchants = bots
            .iter()
            .filter(|b| b.get("mode").and_then(Value::as_str) == Some("merchant"))
            .count();
        let rt = snap.get("runtime").unwrap_or(&Value::Null);
        let clans_json = http_get_json(srv.observer_port, "/observer/api/clans");
        obs_clans = clans_json
            .get("clans")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        obs_market_trades = rt
            .get("marketTrades")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        obs_parties = rt.get("parties").and_then(Value::as_u64).unwrap_or(0);
        // Never allow negative bot adena (economy conservation invariant).
        for b in &bots {
            let ad = b.get("adena").and_then(Value::as_i64).unwrap_or(0);
            assert!(ad >= 0, "negative bot adena detected: {b}");
        }
        last_snap = snap;
        if obs_kills > 20
            && obs_exp > 0
            && obs_leveled_bots >= 5
            && obs_promoted_bots >= 1
            && obs_merchants > 0
            && obs_clans >= 1
            && obs_market_trades >= 1
            && obs_parties >= 1
        {
            break;
        }
    }

    println!(
        "ACCEL cold summary: kills={obs_kills} exp={obs_exp} adena={obs_adena} max_lv={obs_max_level} leveled={obs_leveled_bots} promoted={obs_promoted_bots} merchants={obs_merchants} parties={obs_parties} clans={obs_clans} market_trades={obs_market_trades}"
    );
    assert!(obs_kills > 0, "accelerated bots must kill real cold mobs (got {obs_kills})");
    assert!(obs_exp > 0, "accelerated bots must gain EXP (got {obs_exp})");
    assert!(obs_adena > 0, "accelerated bots must gain Adena (got {obs_adena})");
    assert!(obs_leveled_bots > 0, "accelerated bots must level up above Lv1");
    assert!(
        obs_promoted_bots > 0,
        "accelerated bots reaching Lv20+ must auto-promote classId (max_lv={obs_max_level})"
    );
    assert!(obs_merchants > 0, "expected active merchant bots in accelerated world");
    assert!(obs_parties > 0, "expected autonomous bot hunting parties");
    assert!(obs_clans > 0, "expected autonomous bot clans founded at Lv20+");
    assert!(obs_market_trades > 0, "expected autonomous bot market trades executed");

    // Verify at least one active hunting bot exists at the end of Phase 1 before human arrives.
    assert!(
        pick_hunting_bot_cluster(&last_snap).is_some(),
        "active hunting bot in accelerated world"
    );

    // Phase 2: Connect live TCP human player into the SAME accelerated world and watch hot bot PvE.
    // Query a fresh snapshot AFTER login_direct: at worldTimeScale=100, login_direct's 300ms+
    // handshake/pump spans 30-100+ game seconds (6-20+ RESOLVE_MS=5000 cold ticks), during which
    // cold hunters level up and relocate via rehunt.
    let mut client = LiveClient::login_direct(srv.game_port, "headless_4", "HeadlessChar4");
    let fresh_snap = http_get_json(srv.observer_port, "/observer/api/snapshot");
    let (_, mut hx, mut hy, mut hz) =
        pick_hunting_bot_cluster(&fresh_snap).expect("active hunting bot after human login");
    let mut scan_idx = client.teleport(hx, hy, hz);
    let mut saw_bot_ids: HashSet<i32> = HashSet::new();
    let mut saw_mob_ids: HashSet<i32> = HashSet::new();
    let mut saw_bot_move = false;
    let mut saw_bot_attack = false;
    let mut saw_mob_die = false;
    let mut retarget_attempts = 0usize;
    let mut last_check_at = Instant::now();
    let mut nearby_bots_note = String::new();
    let pve_deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < pve_deadline {
        client.pump(Duration::from_millis(350));
        while scan_idx < client.logged.len() {
            let pkt = &client.logged[scan_idx];
            scan_idx += 1;
            match pkt.first().copied() {
                Some(0x03) if pkt.len() >= 21 => {
                    let id = i32::from_le_bytes([pkt[17], pkt[18], pkt[19], pkt[20]]);
                    if id != client.actor_id {
                        saw_bot_ids.insert(id);
                    }
                }
                Some(0x16) => {
                    if let Some((oid, _, _, _, _)) = decode_npc_info_id_and_pos(pkt) {
                        saw_mob_ids.insert(oid);
                    }
                }
                Some(0x01) if pkt.len() >= 5 => {
                    let oid = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                    if saw_bot_ids.contains(&oid) {
                        saw_bot_move = true;
                    }
                }
                Some(0x05) if pkt.len() >= 9 => {
                    let att = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                    let tgt = i32::from_le_bytes([pkt[5], pkt[6], pkt[7], pkt[8]]);
                    if saw_bot_ids.contains(&att) && saw_mob_ids.contains(&tgt) {
                        saw_bot_attack = true;
                    }
                }
                Some(0x76) if pkt.len() >= 21 => {
                    let att = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                    let count = i32::from_le_bytes([pkt[13], pkt[14], pkt[15], pkt[16]]).max(0) as usize;
                    if saw_bot_ids.contains(&att) {
                        for i in 0..count {
                            let off = 17 + i * 4;
                            if off + 4 > pkt.len() {
                                break;
                            }
                            let tgt = i32::from_le_bytes([pkt[off], pkt[off + 1], pkt[off + 2], pkt[off + 3]]);
                            if saw_mob_ids.contains(&tgt) {
                                saw_bot_attack = true;
                                break;
                            }
                        }
                    }
                }
                Some(0x06) if pkt.len() >= 5 => {
                    let oid = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                    if saw_mob_ids.contains(&oid) {
                        saw_mob_die = true;
                    }
                }
                _ => {}
            }
        }
        if saw_bot_move && saw_bot_attack && saw_mob_die {
            break;
        }
        if saw_bot_ids.is_empty() && last_check_at.elapsed() >= Duration::from_secs(2) {
            last_check_at = Instant::now();
            let check_snap = http_get_json(srv.observer_port, "/observer/api/snapshot");
            let nearby = bots_within_radius(&check_snap, hx, hy, 2000.0);
            if nearby.is_empty() {
                if retarget_attempts < 3 {
                    if let Some((_, nx, ny, nz)) = pick_hunting_bot_cluster(&check_snap) {
                        retarget_attempts += 1;
                        println!(
                            "ACCEL retarget #{retarget_attempts}: 0 bots within 2000u of ({hx},{hy},{hz}); teleporting to ({nx},{ny},{nz})"
                        );
                        hx = nx;
                        hy = ny;
                        hz = nz;
                        saw_mob_ids.clear();
                        scan_idx = client.teleport(hx, hy, hz);
                        last_check_at = Instant::now();
                    }
                }
            } else {
                // Keep waiting without retargeting so a real server visibility drop fails loudly.
                nearby_bots_note = format!("; nearby bots in snapshot={nearby:?}");
            }
        }
    }
    println!(
        "ACCEL hot PvE: bots={} mobs={} move={saw_bot_move} attack={saw_bot_attack} die={saw_mob_die}",
        saw_bot_ids.len(),
        saw_mob_ids.len()
    );
    assert!(
        !saw_bot_ids.is_empty(),
        "human must see living bots (CharInfo 0x03) in accelerated world at ({hx},{hy},{hz}){nearby_bots_note}"
    );
    assert!(saw_bot_move, "human must see living bots moving (MoveToLocation 0x01) in accelerated world");
    assert!(saw_bot_attack, "human must see living bots attacking mobs (0x05/0x76) in accelerated world");
    assert!(saw_mob_die, "human must see mobs dying (Die 0x06) in accelerated world");

    // Allow at least one persistence flush at 100x (15s game time = 150ms real time).
    std::thread::sleep(Duration::from_millis(600));
    drop(client);
    srv.stop();
    assert_stderr_clean(&srv.stderr_path, "bots_accel");

    // Phase 3: Read-only SQLite persistence & integrity audit after clean shutdown.
    let conn = open_db_ro(&srv.db_path);
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .expect("integrity_check");
    assert_eq!(integrity, "ok", "SQLite integrity_check failed");

    let (db_bots, db_max_lv, db_total_exp, db_total_sp, db_neg_adena): (i64, i32, i64, i64, i64) =
        conn.query_row(
            "SELECT COUNT(*), COALESCE(MAX(level), 0), COALESCE(SUM(exp), 0), COALESCE(SUM(sp), 0),
                    COALESCE(SUM(CASE WHEN adena < 0 THEN 1 ELSE 0 END), 0)
             FROM bot_life_state",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .expect("bot_life_state aggregates");
    let db_kills: u64 = {
        let mut stmt = conn
            .prepare("SELECT statsJson FROM bot_life_state")
            .expect("prepare statsJson");
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .expect("query statsJson");
        rows.flatten()
            .filter_map(|s| serde_json::from_str::<Value>(&s).ok())
            .filter_map(|v| v.get("kills").and_then(Value::as_u64))
            .sum()
    };
    let db_clans: i64 = conn
        .query_row("SELECT COUNT(*) FROM clans", [], |r| r.get(0))
        .expect("count clans");
    let db_promoted_chars: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM characters c
             JOIN bot_life_state b ON b.characterId = c.id
             WHERE c.classId NOT IN (0, 10, 18, 25, 31, 38, 44, 49, 53)",
            [],
            |r| r.get(0),
        )
        .expect("count promoted bot characters");
    let db_afk_shops: i64 = conn
        .query_row("SELECT COUNT(*) FROM afk_trade_shops", [], |r| r.get(0))
        .expect("count afk_trade_shops");
    println!(
        "ACCEL persisted DB: bots={db_bots} max_lv={db_max_lv} kills={db_kills} exp={db_total_exp} sp={db_total_sp} neg_adena={db_neg_adena} promoted_chars={db_promoted_chars} clans={db_clans} afk_shops={db_afk_shops}"
    );
    assert!(db_bots > 0, "expected persisted bot_life_state rows");
    assert!(db_max_lv > 1, "expected persisted leveled bots");
    assert!(db_kills > 0, "expected persisted bot kills > 0");
    assert!(db_total_exp > 0, "expected persisted bot EXP > 0");
    assert!(db_total_sp > 0, "expected persisted bot SP > 0");
    assert_eq!(db_neg_adena, 0, "expected zero negative persisted bot adena");
    assert!(db_promoted_chars > 0, "expected promoted classId synced into characters table");
    assert!(db_clans > 0, "expected persisted bot clans in SQLite");
    assert!(db_afk_shops > 0, "expected persisted AFK trade shops in SQLite");
}

#[test]
fn living_bots_human_coop_party_and_combat_e2e() {
    let dir = TempDirGuard::new("bots_coop");
    let ini = r#"
[General]
maxLevel = 78
progressionPreset = x10
autoLearnSkills = true
autoClassMaster = true

[BotPopulation]
enabled = true
backgroundResolverEnabled = true
starterBotsPerRace = 8
maxBots = 48
"#;
    let mut srv = ServerGuard::spawn("bots_coop", &dir, ini);
    let mut client = LiveClient::login_direct(srv.game_port, "headless_5", "HeadlessChar5");

    // 1. Negative control: inviting a nonexistent character must fail cleanly with
    // JoinParty(0) (0x3a) and SystemMessage 152 (no ActionFailed).
    let neg_missing_from = client.logged.len();
    client.invite_party("NoSuchBot99", 0);
    let neg_missing = client
        .wait_opcode_from(neg_missing_from, 0x3a, IO_TIMEOUT)
        .and_then(|p| decode_join_party(&p));
    assert_eq!(
        neg_missing,
        Some(0),
        "inviting nonexistent player must return JoinParty(0) (0x3a)"
    );
    client.pump(Duration::from_millis(150));
    let saw_wrong_target_sysmsg = client.logged[neg_missing_from..].iter().any(|p| {
        p.len() >= 5 && p[0] == 0x64 && i32::from_le_bytes([p[1], p[2], p[3], p[4]]) == 152
    });
    assert!(
        saw_wrong_target_sysmsg,
        "inviting nonexistent player must emit SystemMessage 152"
    );
    assert!(
        !client.logged[neg_missing_from..].iter().any(|p| p.first() == Some(&0x25)),
        "inviting nonexistent player must not emit ActionFailed (0x25)"
    );

    // 2. Negative control: inviting a seated Giran merchant bot must be refused (shop rule).
    let giran_from = client.teleport(GIRAN_CENTER_X, GIRAN_CENTER_Y, GIRAN_CENTER_Z);
    let mut giran_merchant: Option<(i32, String)> = None;
    let g_deadline = Instant::now() + Duration::from_secs(10);
    let mut g_scan = giran_from;
    while Instant::now() < g_deadline && giran_merchant.is_none() {
        client.pump(Duration::from_millis(350));
        while g_scan < client.logged.len() {
            let pkt = &client.logged[g_scan];
            g_scan += 1;
            if let Some((id, _, _, _, standing, ps, name)) = decode_char_info_summary(pkt) {
                if id != client.actor_id && standing == 0 && ps != 0 {
                    giran_merchant = Some((id, name));
                    break;
                }
            }
        }
    }
    let (merchant_id, merchant_name) =
        giran_merchant.expect("expected seated Giran merchant bot");
    let neg_shop_from = client.logged.len();
    client.invite_party(&merchant_name, 0);
    let neg_shop = client
        .wait_opcode_from(neg_shop_from, 0x3a, IO_TIMEOUT)
        .and_then(|p| decode_join_party(&p));
    assert_eq!(
        neg_shop,
        Some(0),
        "inviting seated merchant bot {merchant_name} ({merchant_id}) must return JoinParty(0)"
    );
    let _ = client.wait_opcode_from(neg_shop_from, 0x4a, IO_TIMEOUT);
    client.pump(Duration::from_millis(150));
    let saw_shop_refusal_tell = client.logged[neg_shop_from..]
        .iter()
        .filter_map(|p| decode_say2(p))
        .any(|(oid, kind, _, text)| oid == merchant_id && kind == 2 && text.to_lowercase().contains("shop"));
    assert!(
        saw_shop_refusal_tell,
        "merchant bot must whisper why it refused party invite"
    );

    // 3. Positive control: find an alive, healthy low-tier active hunting bot (preferring levels
    // 3..=15 so mobs aren't 74-HP Lv 1 Gremlins that die solo before the companion swings and
    // aren't high-level aggro zones that 1-shot the fresh Lv 1 human), teleport near it, see
    // CharInfo, and invite it to party.
    let snap = http_get_json(srv.observer_port, "/observer/api/snapshot");
    let (bot_id, bot_name, hx, hy, hz) = snap
        .get("bots")
        .and_then(Value::as_array)
        .expect("bots array")
        .iter()
        .filter(|b| {
            b.get("mode").and_then(Value::as_str) == Some("hunting")
                && b.get("vitals")
                    .and_then(|v| v.get("hpPct"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0)
                    >= 50.0
                && b.get("vitals")
                    .and_then(|v| v.get("hp"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0)
                    > 0.0
        })
        .filter_map(|b| {
            let id = b.get("id").and_then(Value::as_i64)? as i32;
            let level = b.get("level").and_then(Value::as_i64).unwrap_or(99);
            let tier_penalty = u8::from(!(3..=15).contains(&level));
            let name = b.get("name").and_then(Value::as_str)?.to_string();
            let loc = b.get("loc")?;
            Some((
                (tier_penalty, (level - 6).abs(), id),
                (
                    id,
                    name,
                    loc.get("locX").and_then(Value::as_i64)? as i32,
                    loc.get("locY").and_then(Value::as_i64)? as i32,
                    loc.get("locZ").and_then(Value::as_i64)? as i32,
                ),
            ))
        })
        .min_by_key(|(sort_key, _)| *sort_key)
        .map(|(_, entry)| entry)
        .expect("active hunting bot");

    client.open_admin();
    let hunt_from = client.teleport(hx, hy, hz);
    let mut saw_target_bot = false;
    let mut seen_mobs: Vec<(i32, i32, i32, i32)> = Vec::new();
    let mut scan = hunt_from;
    let find_deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < find_deadline && (!saw_target_bot || seen_mobs.is_empty()) {
        client.pump(Duration::from_millis(300));
        while scan < client.logged.len() {
            let pkt = &client.logged[scan];
            scan += 1;
            if let Some((id, _, _, _, _, _, _)) = decode_char_info_summary(pkt) {
                if id == bot_id {
                    saw_target_bot = true;
                }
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
    assert!(saw_target_bot, "human must receive CharInfo (0x03) for hunting bot {bot_name} ({bot_id})");

    // Invite hunting bot -> accepts with JoinParty(1) + PartySmallWindowAdd (0x4f).
    let inv_from = client.logged.len();
    client.invite_party(&bot_name, 0);
    let inv_resp = client
        .wait_opcode_from(inv_from, 0x3a, IO_TIMEOUT)
        .and_then(|p| decode_join_party(&p));
    assert_eq!(inv_resp, Some(1), "hunting bot {bot_name} must accept party invite with JoinParty(1)");
    let win_add = client
        .wait_opcode_from(inv_from, 0x4f, IO_TIMEOUT)
        .and_then(|p| decode_party_small_window_add_id(&p));
    assert_eq!(
        win_add,
        Some((client.actor_id, bot_id, bot_name.clone())),
        "PartySmallWindowAdd (0x4f) must list human leader and bot companion"
    );

    // Negative control: human leader cannot transfer leadership to a bot companion.
    let chg_from = client.logged.len();
    client.change_party_leader(&bot_name);
    assert!(
        client.wait_opcode_from(chg_from, 0x25, IO_TIMEOUT).is_some(),
        "transferring party leadership to a bot companion must fail with ActionFailed (0x25)"
    );

    // 4. Co-op combat: refresh live mob state after invite/leader-check, filtering out
    // any mob that received Die (0x06) or DeleteObject (0x12), and preferring an unengaged mob.
    let exp_before: i64 = {
        let conn = open_db_ro(&srv.db_path);
        conn.query_row(
            "SELECT exp FROM characters WHERE name = ?1",
            ["HeadlessChar5"],
            |r| r.get(0),
        )
        .expect("read pre-combat human exp")
    };
    let scan_world_mobs = |pkts: &[Vec<u8>],
                           mobs: &mut Vec<(i32, i32, i32, i32)>,
                           dead_or_deleted: &mut HashSet<i32>,
                           engaged: &mut HashSet<i32>| {
        for pkt in pkts {
            match pkt.first().copied() {
                Some(0x16) => {
                    if let Some((oid, tmpl, mx, my, mz)) = decode_npc_info_id_and_pos(pkt) {
                        if ((20_000..30_000).contains(&tmpl) || tmpl < 7_000)
                            && !dead_or_deleted.contains(&oid)
                        {
                            if let Some(existing) = mobs.iter_mut().find(|m| m.0 == oid) {
                                *existing = (oid, mx, my, mz);
                            } else {
                                mobs.push((oid, mx, my, mz));
                            }
                        }
                    }
                }
                Some(0x01) if pkt.len() >= 17 => {
                    let oid = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                    if let Some(existing) = mobs.iter_mut().find(|m| m.0 == oid) {
                        existing.1 = i32::from_le_bytes([pkt[5], pkt[6], pkt[7], pkt[8]]);
                        existing.2 = i32::from_le_bytes([pkt[9], pkt[10], pkt[11], pkt[12]]);
                        existing.3 = i32::from_le_bytes([pkt[13], pkt[14], pkt[15], pkt[16]]);
                    }
                }
                Some(0x06) if pkt.len() >= 5 => {
                    let oid = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                    dead_or_deleted.insert(oid);
                    mobs.retain(|m| m.0 != oid);
                }
                Some(0x12) if pkt.len() >= 5 => {
                    let oid = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                    mobs.retain(|m| m.0 != oid);
                }
                Some(0x05) if pkt.len() >= 9 => {
                    let tgt = i32::from_le_bytes([pkt[5], pkt[6], pkt[7], pkt[8]]);
                    engaged.insert(tgt);
                }
                Some(0x76) if pkt.len() >= 21 => {
                    let count =
                        i32::from_le_bytes([pkt[13], pkt[14], pkt[15], pkt[16]]).max(0) as usize;
                    for i in 0..count {
                        let off = 17 + i * 4;
                        if off + 4 > pkt.len() {
                            break;
                        }
                        let tgt =
                            i32::from_le_bytes([pkt[off], pkt[off + 1], pkt[off + 2], pkt[off + 3]]);
                        engaged.insert(tgt);
                    }
                }
                _ => {}
            }
        }
    };
    let mut dead_or_deleted: HashSet<i32> = HashSet::new();
    let mut engaged_mobs: HashSet<i32> = HashSet::new();
    let mut world_scan = hunt_from;
    scan_world_mobs(
        &client.logged[world_scan..],
        &mut seen_mobs,
        &mut dead_or_deleted,
        &mut engaged_mobs,
    );
    world_scan = client.logged.len();

    let mut mob_oid = 0i32;
    let mut combat_from = client.logged.len();
    let mut saw_companion_attack = false;
    let mut saw_human_attack = false;
    let mut saw_mob_die = false;

    // Collect nearby distinct hunting spots within companion reach, excluding already-cleared (hx, hy).
    let mut alt_spots: Vec<(i32, i32, i32)> = snap
        .get("bots")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter(|b| b.get("mode").and_then(Value::as_str) == Some("hunting"))
                .filter_map(|b| {
                    let loc = b.get("loc")?;
                    let ax = loc.get("locX").and_then(Value::as_i64)? as i32;
                    let ay = loc.get("locY").and_then(Value::as_i64)? as i32;
                    let az = loc.get("locZ").and_then(Value::as_i64)? as i32;
                    let dx = i64::from(ax - hx);
                    let dy = i64::from(ay - hy);
                    let dist_sq = dx * dx + dy * dy;
                    let dz = (az - hz).abs();
                    if dist_sq > 200 * 200 && dist_sq <= 1_500 * 1_500 && dz <= 800 {
                        Some((ax, ay, az))
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    alt_spots.sort_by_key(|&(ax, ay, _)| {
        let dx = i64::from(ax - hx);
        let dy = i64::from(ay - hy);
        dx * dx + dy * dy
    });
    let (mut anchor_x, mut anchor_y) = (hx, hy);
    let mut alt_idx = 0usize;
    for attempt in 0..3 {
        let pick_deadline = Instant::now() + Duration::from_secs(6);
        while seen_mobs.is_empty() && Instant::now() < pick_deadline {
            client.pump(Duration::from_millis(250));
            scan_world_mobs(
                &client.logged[world_scan..],
                &mut seen_mobs,
                &mut dead_or_deleted,
                &mut engaged_mobs,
            );
            world_scan = client.logged.len();
        }
        if seen_mobs.is_empty() && alt_idx < alt_spots.len() {
            let (ax, ay, az) = alt_spots[alt_idx];
            alt_idx += 1;
            anchor_x = ax;
            anchor_y = ay;
            let _ = client.teleport(ax, ay, az);
            scan_world_mobs(
                &client.logged[world_scan..],
                &mut seen_mobs,
                &mut dead_or_deleted,
                &mut engaged_mobs,
            );
            world_scan = client.logged.len();
        }
        // Refresh the companion's live coordinates so we pick an alive mob right beside it
        // (well inside the 600u/900u companion assist/tether radius).
        if let Some((bx, by, _bz)) = http_get_json(srv.observer_port, "/observer/api/snapshot")
            .get("bots")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter().find(|b| {
                    b.get("id").and_then(Value::as_i64) == Some(i64::from(bot_id))
                })
            })
            .and_then(|b| {
                let loc = b.get("loc")?;
                Some((
                    loc.get("locX").and_then(Value::as_i64)? as i32,
                    loc.get("locY").and_then(Value::as_i64)? as i32,
                    loc.get("locZ").and_then(Value::as_i64)? as i32,
                ))
            })
        {
            anchor_x = bx;
            anchor_y = by;
        }
        // Prefer a mob the companion bot is already actively fighting (so the bot holds aggro
        // and the bare Lv 1 human doesn't get killed face-tanking a higher-level mob), falling
        // back to the closest unengaged mob within the companion's 600u assist radius.
        let mut bot_target_oid: Option<i32> = None;
        let wait_bot_deadline = Instant::now() + Duration::from_secs(6);
        while bot_target_oid.is_none() && Instant::now() < wait_bot_deadline {
            client.pump(Duration::from_millis(250));
            let slice = &client.logged[world_scan..];
            scan_world_mobs(
                slice,
                &mut seen_mobs,
                &mut dead_or_deleted,
                &mut engaged_mobs,
            );
            for pkt in slice {
                match pkt.first().copied() {
                    Some(0x05) if pkt.len() >= 9 => {
                        let att = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                        let tgt = i32::from_le_bytes([pkt[5], pkt[6], pkt[7], pkt[8]]);
                        if att == bot_id
                            && !dead_or_deleted.contains(&tgt)
                            && seen_mobs.iter().any(|m| m.0 == tgt)
                        {
                            bot_target_oid = Some(tgt);
                        }
                    }
                    Some(0x76) if pkt.len() >= 21 => {
                        let att = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                        let count = i32::from_le_bytes([pkt[13], pkt[14], pkt[15], pkt[16]])
                            .max(0) as usize;
                        if att == bot_id {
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
                                if !dead_or_deleted.contains(&tgt)
                                    && seen_mobs.iter().any(|m| m.0 == tgt)
                                {
                                    bot_target_oid = Some(tgt);
                                    break;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            world_scan = client.logged.len();
        }
        let Some(&(cand_oid, mx, my, mz)) = bot_target_oid
            .and_then(|tid| seen_mobs.iter().find(|m| m.0 == tid))
            .or_else(|| {
                seen_mobs.iter().min_by_key(|&&(oid, x, y, _)| {
                    let is_engaged = i64::from(engaged_mobs.contains(&oid));
                    let dx = i64::from(x - anchor_x);
                    let dy = i64::from(y - anchor_y);
                    let dist_sq = dx * dx + dy * dy;
                    let outside_tether = i64::from(dist_sq > 600 * 600);
                    (outside_tether, is_engaged, dist_sq)
                })
            })
        else {
            panic!(
                "real alive mob near hunting bot (attempt={attempt}, dead_or_deleted={}, engaged={})",
                dead_or_deleted.len(),
                engaged_mobs.len()
            );
        };
        mob_oid = cand_oid;

        // Walk/position the human directly beside the chosen alive mob so melee swings begin
        // immediately alongside ranged or closer companions (zero SQL seeding).
        let _ = client.teleport(mx + 30, my, mz);
        scan_world_mobs(
            &client.logged[world_scan..],
            &mut seen_mobs,
            &mut dead_or_deleted,
            &mut engaged_mobs,
        );
        world_scan = client.logged.len();
        if (dead_or_deleted.contains(&mob_oid) || !seen_mobs.iter().any(|m| m.0 == mob_oid))
            && attempt < 2
        {
            continue;
        }

        combat_from = client.logged.len();
        client.action(mob_oid, mx, my, mz);
        client.attack_request(mob_oid, mx, my, mz);

        saw_companion_attack = false;
        saw_human_attack = false;
        saw_mob_die = false;
        let mut saw_mob_deleted = false;
        let mut c_scan = combat_from;
        let c_deadline = Instant::now() + Duration::from_secs(25);
        while Instant::now() < c_deadline {
            client.pump(Duration::from_millis(300));
            if !saw_mob_die && !saw_mob_deleted && !saw_human_attack {
                client.attack_request(mob_oid, mx, my, mz);
            }
            while c_scan < client.logged.len() {
                let pkt = &client.logged[c_scan];
                c_scan += 1;
                match pkt.first().copied() {
                    Some(0x05) if pkt.len() >= 9 => {
                        let att = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                        let tgt = i32::from_le_bytes([pkt[5], pkt[6], pkt[7], pkt[8]]);
                        if att == bot_id && tgt == mob_oid {
                            saw_companion_attack = true;
                        } else if att == client.actor_id && tgt == mob_oid {
                            saw_human_attack = true;
                        }
                    }
                    Some(0x76) if pkt.len() >= 21 => {
                        let att = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                        let count =
                            i32::from_le_bytes([pkt[13], pkt[14], pkt[15], pkt[16]]).max(0) as usize;
                        if att == bot_id {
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
                                if tgt == mob_oid {
                                    saw_companion_attack = true;
                                    break;
                                }
                            }
                        }
                    }
                    Some(0x06) if pkt.len() >= 5 => {
                        let oid = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                        dead_or_deleted.insert(oid);
                        seen_mobs.retain(|m| m.0 != oid);
                        if oid == mob_oid {
                            saw_mob_die = true;
                        }
                    }
                    Some(0x12) if pkt.len() >= 5 => {
                        let oid = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
                        seen_mobs.retain(|m| m.0 != oid);
                        if oid == mob_oid {
                            saw_mob_deleted = true;
                        }
                    }
                    _ => {}
                }
            }
            if saw_mob_die || saw_mob_deleted {
                break;
            }
        }
        world_scan = client.logged.len();
        if (saw_human_attack && saw_companion_attack && saw_mob_die) || attempt == 2 {
            break;
        }
    }
    let exp_after: i64 = {
        let conn = open_db_ro(&srv.db_path);
        conn.query_row(
            "SELECT exp FROM characters WHERE name = ?1",
            ["HeadlessChar5"],
            |r| r.get(0),
        )
        .expect("read post-combat human exp")
    };
    let saw_human_die = client.logged[combat_from..].iter().any(|p| p.first().copied() == Some(0x06) && p.len() >= 5 && i32::from_le_bytes([p[1], p[2], p[3], p[4]]) == client.actor_id);
    let last_hitters: Vec<(i32, i32, i32)> = client.logged[combat_from..].iter().filter_map(|p| {
        if p.first().copied() == Some(0x05) && p.len() >= 13 {
            let att = i32::from_le_bytes([p[1], p[2], p[3], p[4]]);
            let tgt = i32::from_le_bytes([p[5], p[6], p[7], p[8]]);
            let dmg = i32::from_le_bytes([p[9], p[10], p[11], p[12]]);
            if tgt == mob_oid { return Some((att, tgt, dmg)); }
        }
        None
    }).collect();
    let action_failed = client.logged[combat_from..]
        .iter()
        .filter(|p| p.first().copied() == Some(0x25))
        .count();
    let mob_deleted = client.logged[combat_from..]
        .iter()
        .any(|p| p.first().copied() == Some(0x12) && p.len() >= 5 && i32::from_le_bytes([p[1], p[2], p[3], p[4]]) == mob_oid);
    let sysmsgs: Vec<i32> = client.logged[combat_from..]
        .iter()
        .filter_map(|p| {
            (p.first().copied() == Some(0x64) && p.len() >= 5)
                .then(|| i32::from_le_bytes([p[1], p[2], p[3], p[4]]))
        })
        .take(10)
        .collect();
    println!(
        "COOP combat: mob={mob_oid} human={} bot={bot_id} human_atk={saw_human_attack} companion_atk={saw_companion_attack} mob_die={saw_mob_die} mob_del={mob_deleted} human_die={saw_human_die} af={action_failed} sysmsgs={sysmsgs:?} exp={exp_before}->{exp_after} hitters={last_hitters:?}",
        client.actor_id
    );
    assert!(saw_human_attack, "human must attack real mob {mob_oid}");
    assert!(
        saw_companion_attack,
        "party companion bot {bot_name} ({bot_id}) must actively assist and attack mob {mob_oid}"
    );
    assert!(saw_mob_die, "mob {mob_oid} must die in co-op fight");
    assert!(
        exp_after > exp_before,
        "human player must gain real EXP from co-op kill ({exp_before} -> {exp_after})"
    );

    // 5. Leave/dismiss party -> bot returns cleanly to autonomous hunting mode.
    let dis_from = client.logged.len();
    client.withdraw_party();
    let _ = client.wait_opcode_from(dis_from, 0x50, IO_TIMEOUT); // PartySmallWindowDeleteAll (0x50)
    let release_deadline = Instant::now() + Duration::from_secs(5);
    let mut released_mode = String::new();
    while Instant::now() < release_deadline {
        let snap2 = http_get_json(srv.observer_port, "/observer/api/snapshot");
        if let Some(m) = snap2
            .get("bots")
            .and_then(Value::as_array)
            .and_then(|arr| arr.iter().find(|b| b.get("id").and_then(Value::as_i64) == Some(i64::from(bot_id))))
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
        "bot companion must return to hunting after party disbands"
    );

    drop(client);
    srv.stop();
    assert_stderr_clean(&srv.stderr_path, "bots_coop");
}
