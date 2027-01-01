#![forbid(unsafe_code)]
//! Unseeded live TCP end-to-end verification for the five NA/EN C4 A-grade recipe quests:
//! - `Q358` (*Illegitimate Child of A Goddess*): full accept -> real Falibati (`673`) kills ->
//!   108 Snake Scales (`5868`) -> `QuestList (0x80)` cond `1 -> 2` -> turn-in -> recipe reward.
//! - `Q372` (*Legacy of Insolence*): coexistence with `Q1008` on `7844`, accept -> real
//!   Hallate's Inspector (`825`) kills -> Ancient Red Papyrus (`5966`) -> `QuestList` cond `2` ->
//!   `UseItem (0x14)` extraction into a valid document item, plus incomplete turn-in refusal.
//! - `Q375` (*Whisper of Dreams, Part 2*): `7515` HTML + missing `5887` prerequisite refusal.
//! - `Q376` (*Exploration of Giants Cave, Part 1*): `8147` HTML, accept grants Basic Dict (`5891`),
//!   real Kranrot (`650`) kills -> Ancient Parchment (`5944`) -> `UseItem (0x14)` extraction,
//!   incomplete turn-in refusal, and `QuestAbort (0x64)` preserving `5891`.
//! - `Q377` (*Exploration of Giants Cave, Part 2*): missing `5892` prerequisite refusal.
//!
//! No SQLite writes or quest-item grants occur anywhere in this test. Admin commands are used
//! strictly for character level/class, teleportation, non-quest combat gear, and spawning live
//! monster templates so respawn timers do not stall the test. SQLite is opened strictly read-only.

use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use l2_c4_protocol::crypto::C4XorCipher;
use l2_c4_protocol::framing::frame_packet;
use l2_c4_protocol::wire::{PacketReader, PacketWriter};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

const GAME_PROTOCOL: i32 = 656;
const READY_TIMEOUT: Duration = Duration::from_secs(60);
const IO_TIMEOUT: Duration = Duration::from_secs(10);

const Q358_REWARDS: &[i32] = &[5364, 5366, 6329, 6331, 6333, 6335, 6337, 6339];
const Q372_RED_PAPYRUS_OUTPUTS: &[i32] = &[
    5972, 5973, 5974, 5975, 5976, 5977, 5978, 5979, 5980, 5981, 5982, 5983, 5984, 5985, 5986,
    5987, 5988, 5994, 5995,
];
const Q376_PARCHMENT_RANGE: std::ops::RangeInclusive<i32> = 5922..=5943;

const COMBAT_GEAR: &[i32] = &[
    6370, // Saint Spear (S-grade polearm)
    6373, // Imperial Crusader Breastplate
    6374, // Imperial Crusader Gaiters
    6375, // Imperial Crusader Gauntlets
    6376, // Imperial Crusader Boots
    6378, // Imperial Crusader Helmet
    858,  // Tateossian Earring
    889,  // Tateossian Ring
    920,  // Tateossian Necklace
];
const SOULSHOT_S: i32 = 1467;
const HEAL_POTION: i32 = 1540; // Quick Healing Potion (+435 instant HP)

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "l2_recipe_quests_a_e2e_{tag}_{}_{}",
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
}

impl ServerGuard {
    fn spawn(tag: &str, dir: &TempDirGuard, db_path: PathBuf, ini_body: &str) -> Self {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir
            .parent()
            .and_then(Path::parent)
            .expect("resolve repo root");
        let data_dir = repo_root.join("data");
        let default_ini = repo_root.join("config").join("default.ini");
        let override_ini = dir.path.join(format!("{tag}.ini"));
        let ready_file = dir.path.join(format!("{tag}.ready.json"));
        let stderr_path = dir.path.join(format!("{tag}.stderr.log"));
        let no_geodata_dir = dir.path.join("__no_geodata__");
        let _ = fs::remove_file(&ready_file);
        fs::write(&override_ini, ini_body).expect("write override ini");
        let stderr_file = fs::File::create(&stderr_path).expect("create stderr log");

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_l2-server"));
        cmd.env_remove("L2NODE_SHARED_CONFIG_FILE")
            .env("L2NODE_CONFIG_FILE", &override_ini)
            .env("L2NODE_GEODATA_DIR", &no_geodata_dir)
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
        let game_port = loop {
            if let Ok(raw) = fs::read_to_string(&ready_file)
                && let Ok(v) = serde_json::from_str::<Value>(&raw)
            {
                let gp = v.get("gamePort").and_then(Value::as_u64).unwrap_or(0) as u16;
                if gp > 0 {
                    break gp;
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
        }
    }

    fn stop_inner(&mut self) {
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
    }
}

impl Drop for ServerGuard {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

const TEST_INI: &str = r#"
[General]
maxLevel = 78
progressionPreset = x1
autoLearnSkills = true
autoClassMaster = false

[BotPopulation]
enabled = false
backgroundResolverEnabled = false
"#;

fn open_db_ro(db_path: &Path) -> Connection {
    Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .expect("open SQLite read-only")
}

fn db_item_amount(db_path: &Path, char_name: &str, self_id: i32) -> i64 {
    let conn = open_db_ro(db_path);
    conn.query_row(
        "SELECT COALESCE(SUM(i.amount), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = ?2",
        rusqlite::params![char_name, self_id],
        |r| r.get(0),
    )
    .expect("query db_item_amount")
}

fn db_item_sum_any(db_path: &Path, char_name: &str, ids: &[i32]) -> i64 {
    ids.iter().map(|&id| db_item_amount(db_path, char_name, id)).sum()
}

fn db_quest_cond(db_path: &Path, char_name: &str, quest_id: i32) -> Option<String> {
    let conn = open_db_ro(db_path);
    conn.query_row(
        "SELECT cq.variables FROM character_quests cq JOIN characters c ON c.id = cq.characterId WHERE c.name = ?1 AND cq.questId = ?2",
        rusqlite::params![char_name, quest_id],
        |r| r.get(0),
    )
    .ok()
}

fn decode_user_info_actor_id(pkt: &[u8]) -> Option<i32> {
    if pkt.first().copied() != Some(0x04) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let _x = r.read_d().ok()?;
    let _y = r.read_d().ok()?;
    let _z = r.read_d().ok()?;
    let _boat = r.read_d().ok()?;
    r.read_d().ok()
}

fn decode_npc_info(pkt: &[u8]) -> Option<(i32, i32, i32, i32, i32)> {
    if pkt.first().copied() != Some(0x16) || pkt.len() < 32 {
        return None;
    }
    let obj_id = i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]);
    let self_id = i32::from_le_bytes([pkt[5], pkt[6], pkt[7], pkt[8]]) - 1_000_000;
    let x = i32::from_le_bytes([pkt[13], pkt[14], pkt[15], pkt[16]]);
    let y = i32::from_le_bytes([pkt[17], pkt[18], pkt[19], pkt[20]]);
    let z = i32::from_le_bytes([pkt[21], pkt[22], pkt[23], pkt[24]]);
    Some((obj_id, self_id, x, y, z))
}

fn decode_die_id(pkt: &[u8]) -> Option<i32> {
    if pkt.first().copied() != Some(0x06) || pkt.len() < 5 {
        return None;
    }
    Some(i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]))
}

fn decode_html(pkt: &[u8]) -> Option<(i32, String)> {
    if pkt.first().copied() != Some(0x0f) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let obj = r.read_d().ok()?;
    let html = r.read_s().ok()?;
    Some((obj, html))
}

fn decode_teleport(pkt: &[u8]) -> Option<(i32, i32, i32, i32)> {
    if pkt.first().copied() != Some(0x28) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    Some((r.read_d().ok()?, r.read_d().ok()?, r.read_d().ok()?, r.read_d().ok()?))
}

fn decode_quest_list(pkt: &[u8]) -> Option<Vec<(i32, i32)>> {
    if pkt.first().copied() != Some(0x80) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let count = usize::try_from(r.read_h().ok()?).ok()?;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        entries.push((r.read_d().ok()?, r.read_d().ok()?));
    }
    Some(entries)
}

fn decode_items_list(pkt: &[u8]) -> Option<Vec<(i32, i32, i32)>> {
    if pkt.first().copied() != Some(0x1b) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let _popup = r.read_h().ok()?;
    let count = usize::try_from(r.read_h().ok()?).ok()?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let _c1 = r.read_h().ok()?;
        let obj_id = r.read_d().ok()?;
        let self_id = r.read_d().ok()?;
        let amount = r.read_d().ok()?;
        let _c2 = r.read_h().ok()?;
        let _z0 = r.read_h().ok()?;
        let _eq = r.read_h().ok()?;
        let _bp = r.read_d().ok()?;
        let _ench = r.read_h().ok()?;
        let _z1 = r.read_h().ok()?;
        out.push((obj_id, self_id, amount));
    }
    Some(out)
}

fn dist_2d(x1: i32, y1: i32, x2: i32, y2: i32) -> f64 {
    let dx = f64::from(x1 - x2);
    let dy = f64::from(y1 - y2);
    (dx * dx + dy * dy).sqrt()
}

fn allowed_conds(quest_id: i32) -> Option<&'static [i32]> {
    match quest_id {
        358 => Some(&[1, 2]),
        372 => Some(&[1, 2]),
        375 => Some(&[1]),
        376 => Some(&[1, 2, 3]),
        377 => Some(&[1]),
        _ => None,
    }
}

struct LiveClient {
    stream: TcpStream,
    xor: C4XorCipher,
    actor_id: i32,
    char_name: String,
    logged: Vec<Vec<u8>>,
    npcs: HashMap<i32, (i32, i32, i32, i32)>,
    dead_npcs: HashMap<i32, bool>,
}

impl LiveClient {
    fn login_direct(game_port: u16, account: &str, char_name: &str, race: i32, class_id: i32) -> Self {
        let mut stream = TcpStream::connect(("127.0.0.1", game_port)).expect("connect game");
        stream.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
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
            char_name: char_name.to_string(),
            logged: Vec::new(),
            npcs: HashMap::new(),
            dead_npcs: HashMap::new(),
        };

        let mut al = PacketWriter::new(0x08);
        al.write_s(account)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0);
        client.send(&al.finish(false));

        let _ = client.wait_opcode(0x13, IO_TIMEOUT).expect("CharSelectInfo (0x13)");

        let mut cc = PacketWriter::new(0x0b);
        cc.write_s(char_name)
            .write_d(race)
            .write_d(0)
            .write_d(class_id)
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

        let mut sel = PacketWriter::new(0x0d);
        sel.write_d(0).write_h(0).write_d(0).write_d(0).write_d(0);
        client.send(&sel.finish(false));
        let _ = client.wait_opcode(0x15, IO_TIMEOUT).expect("CharSelected (0x15)");

        client.send(&PacketWriter::new(0x03).finish(false));
        let ui = client.wait_opcode(0x04, IO_TIMEOUT).expect("UserInfo (0x04)");
        client.actor_id = decode_user_info_actor_id(&ui).expect("actor_id");
        client.pump(Duration::from_millis(200));
        client
    }

    fn write_raw_frame(stream: &mut TcpStream, body: &[u8]) {
        let framed = frame_packet(body).expect("frame");
        stream.write_all(&framed).expect("write");
    }

    fn read_raw_frame(stream: &mut TcpStream, timeout: Duration) -> Option<Vec<u8>> {
        let deadline = Instant::now() + timeout;
        let mut hdr = [0u8; 2];
        let mut got = 0;
        while got < 2 {
            if Instant::now() >= deadline {
                return None;
            }
            match stream.read(&mut hdr[got..]) {
                Ok(0) => return None,
                Ok(n) => got += n,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
                Err(e) => panic!("read header: {e}"),
            }
        }
        let len = u16::from_le_bytes(hdr) as usize;
        assert!(len >= 2, "invalid frame len {len}");
        let mut body = vec![0u8; len - 2];
        let mut off = 0;
        while off < body.len() {
            match stream.read(&mut body[off..]) {
                Ok(0) => return None,
                Ok(n) => off += n,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    assert!(Instant::now() < deadline, "timeout reading frame body");
                    continue;
                }
                Err(e) => panic!("read body: {e}"),
            }
        }
        Some(body)
    }

    fn send(&mut self, body: &[u8]) {
        let mut buf = body.to_vec();
        self.xor.encrypt_in_place(&mut buf);
        Self::write_raw_frame(&mut self.stream, &buf);
    }

    fn ingest(&mut self, mut pkt: Vec<u8>) {
        self.xor.decrypt_in_place(&mut pkt);
        if let Some((obj, sid, x, y, z)) = decode_npc_info(&pkt) {
            self.npcs.insert(obj, (sid, x, y, z));
        }
        if let Some(dead_id) = decode_die_id(&pkt) {
            self.dead_npcs.insert(dead_id, true);
        }
        if let Some(entries) = decode_quest_list(&pkt) {
            for (qid, cond) in entries {
                if let Some(allowed) = allowed_conds(qid) {
                    assert!(
                        allowed.contains(&cond),
                        "QuestList (0x80) emitted invalid cond={cond} for Q{qid} (NA C4 allowed={allowed:?})"
                    );
                }
            }
        }
        self.logged.push(pkt);
    }

    fn pump(&mut self, dur: Duration) {
        let deadline = Instant::now() + dur;
        while Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            if let Some(pkt) =
                Self::read_raw_frame(&mut self.stream, rem.min(Duration::from_millis(60)))
            {
                self.ingest(pkt);
            }
        }
    }

    fn wait_opcode(&mut self, op: u8, timeout: Duration) -> Option<Vec<u8>> {
        self.wait_opcode_from(self.logged.len(), op, timeout)
    }

    fn wait_opcode_from(&mut self, from: usize, op: u8, timeout: Duration) -> Option<Vec<u8>> {
        self.wait_pred_from(from, timeout, |p| p.first().copied() == Some(op))
    }

    fn wait_pred_from(
        &mut self,
        from: usize,
        timeout: Duration,
        pred: impl Fn(&[u8]) -> bool,
    ) -> Option<Vec<u8>> {
        for p in &self.logged[from..] {
            if pred(p) {
                return Some(p.clone());
            }
        }
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            if let Some(pkt) =
                Self::read_raw_frame(&mut self.stream, rem.min(Duration::from_millis(60)))
            {
                self.ingest(pkt);
                let last = self.logged.last().expect("ingested");
                if pred(last) {
                    return Some(last.clone());
                }
            }
        }
        None
    }

    fn say_all(&mut self, text: &str) {
        let mut w = PacketWriter::new(0x38);
        w.write_s(text).write_d(0);
        self.send(&w.finish(false));
    }

    fn send_bypass(&mut self, cmd: &str) {
        let mut w = PacketWriter::new(0x21);
        w.write_s(cmd);
        self.send(&w.finish(false));
    }

    fn send_action(&mut self, obj_id: i32, x: i32, y: i32, z: i32) {
        let mut w = PacketWriter::new(0x04);
        w.write_d(obj_id).write_d(x).write_d(y).write_d(z).write_c(0);
        self.send(&w.finish(false));
    }

    fn send_attack(&mut self, obj_id: i32, x: i32, y: i32, z: i32) {
        let mut w = PacketWriter::new(0x0a);
        w.write_d(obj_id).write_d(x).write_d(y).write_d(z).write_c(0);
        self.send(&w.finish(false));
    }

    fn send_use_item(&mut self, obj_id: i32) {
        let mut raw = Vec::with_capacity(9);
        raw.push(0x14);
        raw.extend_from_slice(&obj_id.to_le_bytes());
        raw.extend_from_slice(&0i32.to_le_bytes());
        self.send(&raw);
    }

    fn send_skill_use(&mut self, skill_id: i32, ctrl: i32, shift: u8) {
        let mut raw = Vec::with_capacity(10);
        raw.push(0x2f);
        raw.extend_from_slice(&skill_id.to_le_bytes());
        raw.extend_from_slice(&ctrl.to_le_bytes());
        raw.push(shift);
        self.send(&raw);
    }

    fn send_auto_soulshot(&mut self, item_id: i32, enabled: bool) {
        let mut raw = Vec::with_capacity(11);
        raw.push(0xd0);
        raw.extend_from_slice(&5u16.to_le_bytes());
        raw.extend_from_slice(&item_id.to_le_bytes());
        raw.extend_from_slice(&i32::from(enabled).to_le_bytes());
        self.send(&raw);
    }

    fn send_quest_abort(&mut self, quest_id: i32) {
        let mut w = PacketWriter::new(0x64);
        w.write_d(quest_id);
        self.send(&w.finish(false));
    }

    fn request_items(&mut self) -> Vec<(i32, i32, i32)> {
        let from = self.logged.len();
        self.send(&PacketWriter::new(0x0f).finish(false));
        let pkt = self
            .wait_opcode_from(from, 0x1b, IO_TIMEOUT)
            .expect("ItemsList (0x1b)");
        decode_items_list(&pkt).expect("decode ItemsList")
    }

    fn latest_quest_list(&self) -> Vec<(i32, i32)> {
        self.logged
            .iter()
            .rev()
            .find_map(|p| decode_quest_list(p))
            .unwrap_or_default()
    }

    fn quest_cond_in_list(&self, quest_id: i32) -> Option<i32> {
        self.latest_quest_list()
            .into_iter()
            .find(|&(qid, _)| qid == quest_id)
            .map(|(_, cond)| cond)
    }

    fn wait_quest_cond(&mut self, quest_id: i32, expected: Option<i32>, db_path: &Path) {
        if self.quest_cond_in_list(quest_id) == expected {
            return;
        }
        let deadline = Instant::now() + IO_TIMEOUT;
        while Instant::now() < deadline {
            self.pump(Duration::from_millis(80));
            if self.quest_cond_in_list(quest_id) == expected {
                return;
            }
        }
        let list = self.latest_quest_list();
        let db_vars = db_quest_cond(db_path, &self.char_name, quest_id);
        panic!(
            "timed out waiting for QuestList (0x80) Q{quest_id} cond={expected:?}; latest_list={list:?}, db_vars={db_vars:?}"
        );
    }

    fn open_admin(&mut self) {
        let from = self.logged.len();
        self.say_all(".admin");
        let _ = self
            .wait_opcode_from(from, 0x0f, IO_TIMEOUT)
            .expect(".admin HTML");
        let _ = self.wait_opcode_from(from, 0x25, Duration::from_millis(40));
    }

    fn admin_set_level(&mut self, level: i32) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("admin-set-level {level}"));
        let _ = self
            .wait_opcode_from(from, 0x04, IO_TIMEOUT)
            .expect("UserInfo after set-level");
        self.pump(Duration::from_millis(30));
    }

    fn admin_change_class(&mut self, class_id: i32) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("change-class {class_id}"));
        let _ = self
            .wait_opcode_from(from, 0x04, IO_TIMEOUT)
            .expect("UserInfo after change-class");
        self.pump(Duration::from_millis(30));
    }

    fn admin_full_buff(&mut self) {
        self.open_admin();
        self.send_bypass("admin-full-buff");
        self.pump(Duration::from_millis(80));
    }

    fn admin_restore_mp(&mut self) {
        self.open_admin();
        self.send_bypass("admin-restore-mp");
        self.pump(Duration::from_millis(30));
    }

    fn admin_give_gear(&mut self, self_id: i32, amount: i32) {
        assert!(
            COMBAT_GEAR.contains(&self_id) || self_id == SOULSHOT_S || self_id == HEAL_POTION,
            "refusing to grant quest item {self_id} in unseeded E2E"
        );
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("admin-give-item {} {self_id} {amount}", self.char_name));
        let _ = self
            .wait_opcode_from(from, 0x1b, IO_TIMEOUT)
            .expect("ItemsList after give-item");
    }

    fn admin_teleport(&mut self, x: i32, y: i32, z: i32) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("admin-teleport {x} {y} {z}"));
        let aid = self.actor_id;
        let _ = self
            .wait_pred_from(from, IO_TIMEOUT, |p| {
                decode_teleport(p).is_some_and(|(t, _, _, _)| t == aid)
            })
            .expect("TeleportToLocation (0x28)");
        let app_from = self.logged.len();
        self.send(&PacketWriter::new(0x30).finish(false));
        let _ = self
            .wait_opcode_from(app_from, 0x04, IO_TIMEOUT)
            .expect("UserInfo after Appear");
        self.pump(Duration::from_millis(60));
    }

    fn admin_spawn_mob(
        &mut self,
        npc_self_id: i32,
        x: i32,
        y: i32,
        z: i32,
        already_in_wave: &[i32],
    ) -> (i32, i32, i32, i32) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("admin-spawn {npc_self_id} {x} {y} {z}"));
        let dead_snapshot = self.dead_npcs.clone();
        let pkt = self
            .wait_pred_from(from, IO_TIMEOUT, |p| {
                decode_npc_info(p).is_some_and(|(obj, sid, _, _, _)| {
                    sid == npc_self_id
                        && !dead_snapshot.contains_key(&obj)
                        && !already_in_wave.contains(&obj)
                })
            })
            .unwrap_or_else(|| panic!("spawned mob {npc_self_id} did not emit NpcInfo (0x16)"));
        let (obj, _, mx, my, mz) = decode_npc_info(&pkt).expect("npc info");
        (obj, mx, my, mz)
    }

    fn find_npc_obj(&mut self, self_id: i32, x: i32, y: i32) -> i32 {
        let deadline = Instant::now() + IO_TIMEOUT;
        loop {
            let mut best: Option<(i32, f64)> = None;
            for (&obj, &(sid, nx, ny, _)) in &self.npcs {
                if sid == self_id {
                    let d = dist_2d(nx, ny, x, y);
                    if d <= 900.0 && best.is_none_or(|(_, bd)| d < bd) {
                        best = Some((obj, d));
                    }
                }
            }
            if let Some((obj, _)) = best {
                return obj;
            }
            assert!(
                Instant::now() < deadline,
                "NPC {self_id} near ({x},{y}) never appeared via NpcInfo (0x16)"
            );
            self.pump(Duration::from_millis(30));
        }
    }

    fn talk_npc_at(&mut self, self_id: i32, x: i32, y: i32, z: i32) -> (i32, String) {
        self.admin_teleport(x, y, z);
        let obj = self.find_npc_obj(self_id, x, y);
        let &(_, nx, ny, nz) = self.npcs.get(&obj).expect("cached npc");
        let from1 = self.logged.len();
        self.send_action(obj, nx, ny, nz);
        if let Some(p) = self.wait_pred_from(from1, Duration::from_millis(300), |p| {
            decode_html(p).is_some_and(|(o, _)| o == obj) || p.first().copied() == Some(0xa6)
        }) {
            if let Some(html) = decode_html(&p) {
                self.pump(Duration::from_millis(20));
                return html;
            }
        }
        let from2 = self.logged.len();
        self.send_action(obj, nx, ny, nz);
        let p = self
            .wait_pred_from(from2, IO_TIMEOUT, |p| {
                decode_html(p).is_some_and(|(o, _)| o == obj)
            })
            .unwrap_or_else(|| panic!("NPC {self_id} did not emit NpcHtml (0x0f)"));
        self.pump(Duration::from_millis(20));
        decode_html(&p).expect("html")
    }

    fn bypass_html(&mut self, cmd: &str) -> String {
        let from = self.logged.len();
        self.send_bypass(cmd);
        let p = self
            .wait_opcode_from(from, 0x0f, IO_TIMEOUT)
            .unwrap_or_else(|| panic!("bypass `{cmd}` did not emit NpcHtml (0x0f)"));
        self.pump(Duration::from_millis(30));
        decode_html(&p).expect("decode html").1
    }

    fn bypass_no_quest_change(&mut self, cmd: &str, quest_id: i32, expected_cond: Option<i32>) {
        self.send_bypass(cmd);
        self.pump(Duration::from_millis(120));
        assert_eq!(
            self.quest_cond_in_list(quest_id),
            expected_cond,
            "bypass `{cmd}` unexpectedly altered Q{quest_id} in QuestList"
        );
    }

    fn equip_combat_gear(&mut self) {
        self.admin_give_gear(SOULSHOT_S, 4000);
        self.admin_give_gear(HEAL_POTION, 120);
        for &gid in COMBAT_GEAR {
            self.admin_give_gear(gid, 1);
            let items = self.request_items();
            let obj_id = items
                .iter()
                .find(|&&(_, sid, _)| sid == gid)
                .expect("granted gear item")
                .0;
            self.send_use_item(obj_id);
            self.pump(Duration::from_millis(30));
        }
        self.send_auto_soulshot(SOULSHOT_S, true);
        self.pump(Duration::from_millis(30));
    }

    fn farm_mob_until(
        &mut self,
        db_path: &Path,
        mob_self_id: i32,
        spot: (i32, i32, i32),
        item_ids: &[i32],
        target_count: i64,
        wave_size: usize,
        max_kills: usize,
    ) -> usize {
        self.admin_teleport(spot.0, spot.1, spot.2);
        let mut total_killed = 0usize;
        let mut next_buff = Instant::now();
        let pot_obj = self
            .request_items()
            .into_iter()
            .find(|&(_, sid, _)| sid == HEAL_POTION)
            .map(|(obj, _, _)| obj);
        while db_item_sum_any(db_path, &self.char_name, item_ids) < target_count {
            assert!(
                total_killed < max_kills,
                "exceeded {max_kills} kills of mob {mob_self_id} without reaching {target_count} of {item_ids:?} (got {})",
                db_item_sum_any(db_path, &self.char_name, item_ids)
            );
            if Instant::now() >= next_buff {
                self.admin_full_buff();
                next_buff = Instant::now() + Duration::from_secs(60);
            }
            self.admin_restore_mp();
            let mut next_pot = Instant::now();
            if let Some(pobj) = pot_obj {
                self.send_use_item(pobj);
                next_pot = Instant::now() + Duration::from_secs(1);
            }
            let mut wave = Vec::with_capacity(wave_size);
            let mut wave_ids = Vec::with_capacity(wave_size);
            for _ in 0..wave_size {
                let spawned = self.admin_spawn_mob(mob_self_id, spot.0, spot.1, spot.2, &wave_ids);
                wave_ids.push(spawned.0);
                wave.push(spawned);
            }
            let wave_start_log = self.logged.len();
            let wave_deadline = Instant::now() + Duration::from_secs(120);
            let mut skill_toggle = 0usize;
            let mut loop_iter = 0usize;
            let mut selected_target: Option<i32> = None;
            let mut mp_scan = wave_start_log;
            let mut last_player_mp: Option<(i32, i32)> = None;
            let mut next_mp_restore = Instant::now();
            // Clear the entire spawned wave so leftover aggro mobs do not camp the spot
            // when a subsequent quest farms at the same anchor.
            while wave.iter().any(|&(obj, _, _, _)| !self.dead_npcs.contains_key(&obj)) {
                let diag = || {
                    let mut counts: HashMap<u8, usize> = HashMap::new();
                    let mut last_mob_hp: Option<(i32, i32)> = None;
                    let mut last_player_hp: Option<(i32, i32)> = None;
                    for p in &self.logged[wave_start_log..] {
                        if let Some(&op) = p.first() {
                            *counts.entry(op).or_insert(0) += 1;
                            if op == 0x0e && p.len() >= 9 {
                                let oid = i32::from_le_bytes([p[1], p[2], p[3], p[4]]);
                                let n = i32::from_le_bytes([p[5], p[6], p[7], p[8]]);
                                let mut cur = -1;
                                let mut max = -1;
                                for i in 0..n.max(0) as usize {
                                    let off = 9 + i * 8;
                                    if off + 8 <= p.len() {
                                        let attr = i32::from_le_bytes([p[off], p[off+1], p[off+2], p[off+3]]);
                                        let val = i32::from_le_bytes([p[off+4], p[off+5], p[off+6], p[off+7]]);
                                        if attr == 9 { cur = val; }
                                        if attr == 10 { max = val; }
                                    }
                                }
                                if cur >= 0 {
                                    if oid == self.actor_id {
                                        last_player_hp = Some((cur, max));
                                    } else if wave.iter().any(|&(w, _, _, _)| w == oid) {
                                        last_mob_hp = Some((cur, max));
                                    }
                                }
                            }
                        }
                    }
                    format!(
                        "player_hp={last_player_hp:?} player_mp={last_player_mp:?} mob_hp={last_mob_hp:?} op_25_fail={} op_05_atk={} op_48_skill={} op_62_sysmsg={} op_06_die={}",
                        counts.get(&0x25).copied().unwrap_or(0),
                        counts.get(&0x05).copied().unwrap_or(0),
                        counts.get(&0x48).copied().unwrap_or(0),
                        counts.get(&0x62).copied().unwrap_or(0),
                        counts.get(&0x06).copied().unwrap_or(0),
                    )
                };
                assert!(
                    !self.dead_npcs.contains_key(&self.actor_id),
                    "player died while farming mob {mob_self_id} after {total_killed} kills ({})",
                    diag()
                );
                assert!(
                    Instant::now() < wave_deadline,
                    "wave of mob {mob_self_id} failed to die within 120s (alive={}/{}, {})",
                    wave.iter().filter(|&&(o, _, _, _)| !self.dead_npcs.contains_key(&o)).count(),
                    wave.len(),
                    diag()
                );
                while mp_scan < self.logged.len() {
                    let p = &self.logged[mp_scan];
                    mp_scan += 1;
                    if p.first().copied() == Some(0x0e) && p.len() >= 9 {
                        let oid = i32::from_le_bytes([p[1], p[2], p[3], p[4]]);
                        if oid == self.actor_id {
                            let n = i32::from_le_bytes([p[5], p[6], p[7], p[8]]).max(0) as usize;
                            let mut cur = last_player_mp.map_or(-1, |m| m.0);
                            let mut max = last_player_mp.map_or(-1, |m| m.1);
                            let mut saw_mp = false;
                            for i in 0..n {
                                let off = 9 + i * 8;
                                if off + 8 <= p.len() {
                                    let attr = i32::from_le_bytes([p[off], p[off+1], p[off+2], p[off+3]]);
                                    let val = i32::from_le_bytes([p[off+4], p[off+5], p[off+6], p[off+7]]);
                                    if attr == 11 { cur = val; saw_mp = true; }
                                    if attr == 12 { max = val; saw_mp = true; }
                                }
                            }
                            if saw_mp && cur >= 0 {
                                last_player_mp = Some((cur, max));
                            }
                        }
                    }
                }
                if last_player_mp.is_some_and(|(cur, _)| cur < 200) && Instant::now() >= next_mp_restore {
                    self.admin_restore_mp();
                    next_mp_restore = Instant::now() + Duration::from_secs(5);
                }
                if Instant::now() >= next_pot {
                    if let Some(pobj) = pot_obj {
                        self.send_use_item(pobj);
                    }
                    next_pot = Instant::now() + Duration::from_secs(1);
                }
                let Some(&(obj, mx, my, mz)) =
                    wave.iter().find(|&&(o, _, _, _)| !self.dead_npcs.contains_key(&o))
                else {
                    break;
                };
                // Re-send Action (0x04) only on target change or every ~2.2s to avoid ActionFailed (0x25) spam.
                let target_changed = selected_target != Some(obj);
                if target_changed || loop_iter % 16 == 0 {
                    self.send_action(obj, mx, my, mz);
                    selected_target = Some(obj);
                }
                // Alternate polearm melee swings and Warlord AoE skills (Whirlwind / Earthquake / Thunder Storm)
                // on target switch or every ~420ms so slow CI runners aren't flooded with ActionFailed (0x25).
                if target_changed || loop_iter % 3 == 0 {
                    match skill_toggle % 4 {
                        0 => self.send_skill_use(36, 0, 0),
                        1 => self.send_skill_use(347, 0, 0),
                        2 => self.send_skill_use(48, 0, 0),
                        _ => self.send_attack(obj, mx, my, mz),
                    }
                    skill_toggle += 1;
                }
                loop_iter += 1;
                self.pump(Duration::from_millis(140));
            }
            if mob_self_id == 821 {
                let op_25_fail = self.logged[wave_start_log..]
                    .iter()
                    .filter(|p| p.first().copied() == Some(0x25))
                    .count();
                eprintln!("[e2e] mob 821 wave done: op_25_fail={op_25_fail} player_mp={last_player_mp:?}");
            }
            total_killed += wave
                .iter()
                .filter(|&&(o, _, _, _)| self.dead_npcs.contains_key(&o))
                .count();
        }
        total_killed
    }
}

#[test]
fn c4_recipe_quests_a_unseeded_live_tcp_e2e() {
    let dir = TempDirGuard::new("main");
    let db_path = dir.path.join("recipe_quests_a.sqlite");
    let server = ServerGuard::spawn("main", &dir, db_path.clone(), TEST_INI);
    let mut c = LiveClient::login_direct(server.game_port, "recipe_a_acct", "RecipeATester", 0, 0);

    // Hunting field anchor at Seal of Shilen (Q358 field; no town guards or peace zone).
    let hunt_spot = (191_024, 21_520, -3_667);

    // --- 1. Negative level controls before leveling up ---
    c.admin_set_level(50);
    let (_oid8147, html8147_low) = c.talk_npc_at(8147, 174_528, 52_683, -4_371);
    assert!(
        html8147_low.contains("Head Researcher Sobling:") && html8147_low.contains("8147-quest"),
        "expected authentic 8147.html greeting, got: {html8147_low}"
    );
    c.bypass_no_quest_change("quest 376 start", 376, None);

    c.admin_set_level(58);
    let (_oid7844, _wh_html) = c.talk_npc_at(7844, 148_155, 26_254, -2_192);
    c.bypass_no_quest_change("quest 372 start", 372, None);

    c.admin_set_level(62);
    let (_oid7862, html7862) = c.talk_npc_at(7862, 143_776, 23_936, -2_118);
    assert!(
        html7862.contains("Grand Master Oltlin:") && html7862.contains("7862-quest"),
        "expected authentic 7862.html greeting, got: {html7862}"
    );
    c.bypass_no_quest_change("quest 358 start", 358, None);

    // --- 2. Equip Lv78 Warlord (Dreadnought) for unseeded mob farming ---
    c.admin_set_level(78);
    c.admin_change_class(1);  // Warrior
    c.admin_change_class(3);  // Warlord
    c.admin_change_class(89); // Dreadnought
    c.equip_combat_gear();

    // --- 3. Q375 prerequisite negative control (missing Mysterious Stone 5887) ---
    let (_oid7515, html7515) = c.talk_npc_at(7515, 80_418, 144_524, -3_528);
    assert!(
        html7515.contains("Seer Manakia:") && html7515.contains("7515-quest"),
        "expected 7515.html greeting, got: {html7515}"
    );
    let q7515_menu = c.bypass_html("html 7515-quest");
    assert!(
        !q7515_menu.contains("quest 375 show_quest"),
        "Q375 must not be offered without Mysterious Stone (5887): {q7515_menu}"
    );
    c.bypass_no_quest_change("quest 375 start", 375, None);

    // --- 4. Q358 coexistence with Q1007 + full unseeded cycle ---
    let (_oid7862b, _) = c.talk_npc_at(7862, 143_776, 23_936, -2_118);
    let q7862_menu = c.bypass_html("html 7862-quest");
    assert!(
        q7862_menu.contains("quest 358 show_quest") && q7862_menu.contains("quest 1007 show_quest"),
        "7862 must offer both Q358 and Q1007 cleanly: {q7862_menu}"
    );
    let q358_intro = c.bypass_html("quest 358 show_quest");
    assert!(q358_intro.contains("quest 358 start"), "expected start link: {q358_intro}");
    let ql_from = c.logged.len();
    let _ = c.bypass_html("quest 358 start");
    let _ = c.wait_opcode_from(ql_from, 0x80, IO_TIMEOUT).expect("QuestList after Q358 start");
    assert_eq!(c.quest_cond_in_list(358), Some(1));
    // Incomplete turn-in refusal.
    c.bypass_no_quest_change("quest 358 finish", 358, Some(1));

    let t358 = Instant::now();
    let killed_358 = c.farm_mob_until(&db_path, 673, hunt_spot, &[5868], 108, 12, 260);
    eprintln!("[e2e] Q358 farmed 108 Snake Scales in {killed_358} Falibati kills ({:.1}s)", t358.elapsed().as_secs_f64());
    assert_eq!(
        db_item_amount(&db_path, &c.char_name, 5868),
        108,
        "Q358 must collect 108 Snake Scales via real Falibati kills (killed {killed_358})"
    );
    c.wait_quest_cond(358, Some(2), &db_path);

    let (_oid7862c, _) = c.talk_npc_at(7862, 143_776, 23_936, -2_118);
    let ql_fin = c.logged.len();
    let fin358_html = c.bypass_html("quest 358 finish");
    assert!(fin358_html.contains("honor is restored"), "unexpected Q358 finish html: {fin358_html}");
    let _ = c.wait_opcode_from(ql_fin, 0x80, IO_TIMEOUT).expect("QuestList after Q358 finish");
    assert_eq!(c.quest_cond_in_list(358), None, "repeatable Q358 must reset to Created on turn-in");
    assert_eq!(db_item_amount(&db_path, &c.char_name, 5868), 0);
    assert_eq!(
        db_item_sum_any(&db_path, &c.char_name, Q358_REWARDS),
        1,
        "Q358 turn-in must grant exactly 1 A-grade shield/jewelry recipe"
    );

    // --- 5. Q372 coexistence with Q1008 + real papyrus drop + UseItem extraction ---
    let (_oid7844b, _) = c.talk_npc_at(7844, 148_155, 26_254, -2_192);
    let q7844_menu = c.bypass_html("html 7844-quest");
    assert!(
        q7844_menu.contains("quest 372 show_quest") && q7844_menu.contains("quest 1008 show_quest"),
        "7844 must offer both Q372 and Q1008 cleanly: {q7844_menu}"
    );
    let _ = c.bypass_html("quest 372 show_quest");
    let ql_372 = c.logged.len();
    let _ = c.bypass_html("quest 372 start");
    let _ = c.wait_opcode_from(ql_372, 0x80, IO_TIMEOUT).expect("QuestList after Q372 start");
    assert_eq!(c.quest_cond_in_list(372), Some(1));
    // Negative control: turn-in without blueprints refused.
    c.bypass_no_quest_change("quest 372 bp_dc", 372, Some(1));

    // Use Erin Ediunce (821, 40% Red Papyrus drop) instead of Hallate's Inspector (825),
    // whose authentic C4 Paralysis (4118) lasts 120s and equals wave_deadline.
    let t372 = Instant::now();
    let killed_372 = c.farm_mob_until(&db_path, 821, hunt_spot, &[5966], 1, 1, 80);
    eprintln!("[e2e] Q372 dropped Red Papyrus in {killed_372} kills ({:.1}s)", t372.elapsed().as_secs_f64());
    c.wait_quest_cond(372, Some(2), &db_path);
    let red_docs_before = db_item_sum_any(&db_path, &c.char_name, Q372_RED_PAPYRUS_OUTPUTS);
    let papyrus_before = db_item_amount(&db_path, &c.char_name, 5966);
    let papyrus_obj = c
        .request_items()
        .into_iter()
        .find(|&(_, sid, _)| sid == 5966)
        .expect("5966 in ItemsList")
        .0;
    c.send_use_item(papyrus_obj);
    c.pump(Duration::from_millis(200));
    assert_eq!(
        db_item_amount(&db_path, &c.char_name, 5966),
        papyrus_before - 1,
        "UseItem (0x14) must consume 1 Ancient Red Papyrus"
    );
    assert_eq!(
        db_item_sum_any(&db_path, &c.char_name, Q372_RED_PAPYRUS_OUTPUTS),
        red_docs_before + 1,
        "Ancient Red Papyrus extraction must produce exactly 1 valid Q372 document"
    );

    // --- 6. Q377 prerequisite refusal + Q376 real parchment drop + UseItem + abort ---
    let (_oid8147b, _) = c.talk_npc_at(8147, 174_528, 52_683, -4_371);
    let q8147_menu = c.bypass_html("html 8147-quest");
    assert!(
        !q8147_menu.contains("quest 377 show_quest"),
        "Q377 must not be offered without Intermediate Dictionary (5892): {q8147_menu}"
    );
    c.bypass_no_quest_change("quest 377 start", 377, None);
    let ql_376 = c.logged.len();
    let _ = c.bypass_html("quest 376 start");
    let _ = c.wait_opcode_from(ql_376, 0x80, IO_TIMEOUT).expect("QuestList after Q376 start");
    assert_eq!(c.quest_cond_in_list(376), Some(1));
    assert_eq!(
        db_item_amount(&db_path, &c.char_name, 5891),
        1,
        "Q376 start must grant Basic Language Dictionary (5891)"
    );
    c.bypass_no_quest_change("quest 376 book_med", 376, Some(1));

    let t376 = Instant::now();
    let killed_376 = c.farm_mob_until(&db_path, 650, hunt_spot, &[5944], 1, 4, 180);
    eprintln!("[e2e] Q376 dropped Ancient Parchment in {killed_376} kills ({:.1}s)", t376.elapsed().as_secs_f64());
    let parch_before = db_item_amount(&db_path, &c.char_name, 5944);
    let parch_obj = c
        .request_items()
        .into_iter()
        .find(|&(_, sid, _)| sid == 5944)
        .expect("5944 in ItemsList")
        .0;
    c.send_use_item(parch_obj);
    c.pump(Duration::from_millis(200));
    assert_eq!(
        db_item_amount(&db_path, &c.char_name, 5944),
        parch_before - 1,
        "UseItem (0x14) must consume 1 Ancient Parchment"
    );
    let q376_outs: Vec<i32> = Q376_PARCHMENT_RANGE.collect();
    assert!(
        db_item_sum_any(&db_path, &c.char_name, &q376_outs) >= 1,
        "Ancient Parchment extraction must produce a valid Q376 chapter or note"
    );

    // QuestAbort (0x64) removes Q376 from QuestList while preserving dictionary 5891.
    let ql_ab = c.logged.len();
    c.send_quest_abort(376);
    let _ = c.wait_opcode_from(ql_ab, 0x80, IO_TIMEOUT).expect("QuestList after Q376 abort");
    assert_eq!(c.quest_cond_in_list(376), None);
    assert_eq!(
        db_item_amount(&db_path, &c.char_name, 5891),
        1,
        "aborting Q376 must preserve Ancient Language Dictionary: Basic Level (5891)"
    );
}
