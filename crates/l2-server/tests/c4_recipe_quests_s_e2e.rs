#![forbid(unsafe_code)]
//! Unseeded live TCP end-to-end test for NA/EN C4 656 S-grade / Tateossian recipe quests
//! (`Q619`, `Q620`, `Q621`, `Q622`) plus Newbie Guide (`P2-11`) verification.
//!
//! Spawns a fresh isolated `l2-server` binary (Layer 1 Base C4, bots disabled) on temp ports
//! and an empty SQLite database. SQLite is opened strictly `SQLITE_OPEN_READ_ONLY` for
//! post-condition assertions; zero SQLite writes or quest-state seeding occur.
//!
//! Covered over live C4 wire protocol (656):
//! 1. Newbie Guide `7009`: HTML wording (`level 25 or lower`), Lv25 positive buff with NPC
//!    `Say2 (0x4a)` speaker attribution, and Lv26 refusal attributed to the NPC + `0x25`.
//! 2. `Q621` (Egg Delivery) & `Q622` (Delivery of Special Liquor): Lv67 negative control,
//!    Lv75 coexistence with `Q623` on Chef Jeremy (`8521`), out-of-order customer rejection,
//!    full 5-NPC delivery chains (`8543..=8547` forward and reverse), fee handoff keeping
//!    `QuestList (0x80)` strictly at `cond = 6` (never `7`), payout at Brewer Valentine
//!    (`8584`) and Warehouse Keeper Lietta (`8267`), and repeat loop until a Tateossian
//!    70% recipe (`6847`/`6849`/`6851`) is earned live.
//! 3. `Q619` (Relics of the Old Empire): Lv73 negative control, `8538.html` header check,
//!    accept at `8538`, real live melee kill of spawned Imperial Tomb `1432` dropping
//!    Broken Relic Part (`7254`), `< 1000` turn-in refusal, and `1000 -> S-weapon 60%`
//!    turn-in wire check (remaining bulk stack topped up via `.admin` after proving real drop).
//! 4. `Q620` (Four Goblets): Lv73 negative control, `8453.html` header check, accept at
//!    `8453`, `8454` Ghost of Wigoth escort + `8454-quest` menu coexistence, real live melee
//!    kill of spawned Sepulcher mob `12976` dropping Sealed Box (`7255`), live `open_box`
//!    at `8454`, 4-goblet turn-in at `8453` -> Antique Brooch (`7262`) + `QuestList (0x80)`
//!    `cond = 2`, and chosen `recipe_7580` exchange at `8454`.
//! 5. Every `QuestList (0x80)` packet captured during the session is strictly validated
//!    against the NA/EN C4 656 progress IDs for `Q619..=Q622`.

use std::collections::{BTreeSet, HashMap};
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

const ADENA_ID: i32 = 57;
const HASTE_POTION_ID: i32 = 734;
const ITEM_BROKEN_RELIC_PART: i32 = 7254;
const ITEM_SEALED_BOX: i32 = 7255;
const ITEM_GOBLET_ALECTIA: i32 = 7256;
const ITEM_GOBLET_TISHAS: i32 = 7257;
const ITEM_GOBLET_MEKARA: i32 = 7258;
const ITEM_GOBLET_MORIGUL: i32 = 7259;
const ITEM_ANTIQUE_BROOCH: i32 = 7262;
const ITEM_BOILED_EGGS: i32 = 7195;
const ITEM_FEE_EGG: i32 = 7196;
const ITEM_SPECIAL_DRINK: i32 = 7197;
const ITEM_FEE_DRINK: i32 = 7198;

const S_WEAPON_RECIPES_60: &[i32] = &[6881, 6883, 6885, 6887, 6891, 6893, 6895, 6897, 6899, 7580];
const TATEOSSIAN_RECIPES_70: &[i32] = &[6847, 6849, 6851];

const NPC_NEWBIE_7009: (i32, i32, i32, i32) = (7009, -71647, 258283, -3100);
const NPC_JEREMY: (i32, i32, i32, i32) = (8521, 149540, -112690, -2064);
const NPC_PULIN: (i32, i32, i32, i32) = (8543, 157648, -115360, -1904);
const NPC_NAFF: (i32, i32, i32, i32) = (8544, 155616, -105696, -2755);
const NPC_CROCUS: (i32, i32, i32, i32) = (8545, 140656, -105488, -3632);
const NPC_KUBER: (i32, i32, i32, i32) = (8546, 141632, -109424, -3591);
const NPC_BEORIN: (i32, i32, i32, i32) = (8547, 147504, -113296, -2113);
const NPC_VALENTINE: (i32, i32, i32, i32) = (8584, 149352, -57452, -2968);
const NPC_LIETTA: (i32, i32, i32, i32) = (8267, 146440, -57500, -2968);
const NPC_ADVENTURER_GHOST: (i32, i32, i32, i32) = (8538, 181611, -75293, -2728);
const NPC_NAMELESS_SOUL: (i32, i32, i32, i32) = (8453, 178292, -85577, -7200);
const NPC_WIGOTH_GHOST: (i32, i32, i32, i32) = (8454, 169589, -91293, -2896);
const MOB_CHAKRAM_BEETLE_SPOT: (i32, i32, i32, i32) = (1432, 183282, -78507, -5950);

const BASE_GAME_INI: &str = r#"
[General]
maxLevel = 78
progressionPreset = x10
autoLearnSkills = false
autoClassMaster = false

[BotPopulation]
enabled = false
backgroundResolverEnabled = false
"#;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "l2_recipe_s_e2e_{tag}_{}_{}",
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

    fn shutdown(mut self) {
        self.stop_inner();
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

fn decode_attack_pkt(pkt: &[u8]) -> Option<(i32, i32, i32, u8)> {
    if pkt.first().copied() != Some(0x05) || pkt.len() < 18 {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let attacker = r.read_d().ok()?;
    let target = r.read_d().ok()?;
    let dmg = r.read_d().ok()?;
    let flags = r.read_c().ok()?;
    Some((attacker, target, dmg, flags))
}

fn db_item_equipped(db_path: &Path, char_name: &str, self_id: i32) -> i32 {
    let conn = open_db_ro(db_path);
    conn.query_row(
        "SELECT COALESCE(MAX(i.equipped), 0) FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = ?2",
        rusqlite::params![char_name, self_id],
        |r| r.get(0),
    )
    .expect("query db_item_equipped")
}

fn db_first_item_obj_id(db_path: &Path, char_name: &str, self_id: i32) -> Option<i32> {
    let conn = open_db_ro(db_path);
    conn.query_row(
        "SELECT i.id FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = ?2 ORDER BY i.id LIMIT 1",
        rusqlite::params![char_name, self_id],
        |r| r.get::<_, i64>(0),
    )
    .ok()
    .map(|id| id as i32)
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

fn decode_html(pkt: &[u8]) -> Option<(i32, String)> {
    if pkt.first().copied() != Some(0x0f) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let obj = r.read_d().ok()?;
    let html = r.read_s().ok()?;
    Some((obj, html))
}

fn decode_say2(pkt: &[u8]) -> Option<(i32, i32, String, String)> {
    if pkt.first().copied() != Some(0x4a) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let speaker_id = r.read_d().ok()?;
    let channel = r.read_d().ok()?;
    let speaker_name = r.read_s().ok()?;
    let text = r.read_s().ok()?;
    Some((speaker_id, channel, speaker_name, text))
}

fn decode_teleport(pkt: &[u8]) -> Option<(i32, i32, i32, i32)> {
    if pkt.first().copied() != Some(0x28) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let target = r.read_d().ok()?;
    let x = r.read_d().ok()?;
    let y = r.read_d().ok()?;
    let z = r.read_d().ok()?;
    Some((target, x, y, z))
}

fn decode_quest_list(pkt: &[u8]) -> Option<Vec<(i32, i32)>> {
    if pkt.first().copied() != Some(0x80) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let count = r.read_h().ok()? as usize;
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        let qid = r.read_d().ok()?;
        let cond = r.read_d().ok()?;
        rows.push((qid, cond));
    }
    let item_count = r.read_h().ok()?;
    assert_eq!(item_count, 0, "QuestList (0x80) trailing item count must be 0");
    Some(rows)
}

fn decode_purchase_list(pkt: &[u8]) -> Option<(i32, Vec<(i32, i32)>)> {
    if pkt.first().copied() != Some(0x11) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let _adena = r.read_d().ok()?;
    let list_id = r.read_d().ok()?;
    let count = r.read_h().ok()? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let _c1 = r.read_h().ok()?;
        let _obj = r.read_d().ok()?;
        let self_id = r.read_d().ok()?;
        let _amt = r.read_d().ok()?;
        let _c2 = r.read_h().ok()?;
        let _z0 = r.read_h().ok()?;
        let _bp = r.read_d().ok()?;
        let _ench = r.read_h().ok()?;
        let _z1 = r.read_h().ok()?;
        let _z2 = r.read_h().ok()?;
        let price = r.read_d().ok()?;
        out.push((self_id, price));
    }
    Some((list_id, out))
}

fn validate_na_c4_quest_conds(rows: &[(i32, i32)], seen_conds: &mut HashMap<i32, BTreeSet<i32>>) {
    for &(qid, cond) in rows {
        let valid: &[i32] = match qid {
            619 => &[1],
            620 => &[1, 2],
            621 | 622 => &[1, 2, 3, 4, 5, 6],
            _ => continue,
        };
        assert!(
            valid.contains(&cond),
            "QuestList (0x80) emitted invalid NA C4 656 cond {cond} for Q{qid} (valid: {valid:?})"
        );
        seen_conds.entry(qid).or_default().insert(cond);
    }
}

fn dist_2d(x1: i32, y1: i32, x2: i32, y2: i32) -> f64 {
    let dx = f64::from(x1 - x2);
    let dy = f64::from(y1 - y2);
    (dx * dx + dy * dy).sqrt()
}

struct LiveClient {
    stream: TcpStream,
    xor: C4XorCipher,
    actor_id: i32,
    char_name: String,
    logged: Vec<Vec<u8>>,
    npcs: HashMap<i32, (i32, i32, i32, i32)>,
    dead_npcs: BTreeSet<i32>,
    seen_quest_conds: HashMap<i32, BTreeSet<i32>>,
    latest_quests: Vec<(i32, i32)>,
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
            dead_npcs: BTreeSet::new(),
            seen_quest_conds: HashMap::new(),
            latest_quests: Vec::new(),
        };

        let mut al = PacketWriter::new(0x08);
        al.write_s(account)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0);
        client.send(&al.finish(false));

        let csi = client.wait_opcode(0x13, IO_TIMEOUT).expect("CharSelectInfo (0x13)");
        let mut r = PacketReader::new(&csi);
        let count = r.read_d().expect("char count") as usize;
        let mut found_slot: Option<i32> = None;
        for idx in 0..count {
            let name = r.read_s().expect("char name");
            let _ = r.read_d().expect("cid");
            let _ = r.read_s().expect("acct");
            let _ = r.read_d().expect("sess");
            let _ = r.read_d().expect("clan");
            let _ = r.read_d().expect("u0");
            let _ = r.read_d().expect("sex");
            let _ = r.read_d().expect("race");
            let _ = r.read_d().expect("base_cls");
            let _ = r.read_d().expect("active");
            let _ = r.read_d().expect("x");
            let _ = r.read_d().expect("y");
            let _ = r.read_d().expect("z");
            let _ = r.read_f().expect("hp");
            let _ = r.read_f().expect("mp");
            let _ = r.read_d().expect("sp");
            let _ = r.read_d().expect("exp");
            let _ = r.read_d().expect("lvl");
            let _ = r.read_d().expect("karma");
            for _ in 0..9 {
                let _ = r.read_d().expect("pad");
            }
            for _ in 0..32 {
                let _ = r.read_d().expect("paperdoll");
            }
            let _ = r.read_d().expect("hair_style");
            let _ = r.read_d().expect("hair_color");
            let _ = r.read_d().expect("face");
            let _ = r.read_f().expect("max_hp");
            let _ = r.read_f().expect("max_mp");
            let _ = r.read_d().expect("del");
            let _ = r.read_d().expect("cls");
            let _ = r.read_d().expect("last");
            let _ = r.read_c().expect("ench");
            if name.eq_ignore_ascii_case(char_name) {
                found_slot = Some(idx as i32);
            }
        }

        let slot = if let Some(s) = found_slot {
            s
        } else {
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
            count as i32
        };

        let mut sel = PacketWriter::new(0x0d);
        sel.write_d(slot).write_h(0).write_d(0).write_d(0).write_d(0);
        client.send(&sel.finish(false));
        let _ = client.wait_opcode(0x15, IO_TIMEOUT).expect("CharSelected (0x15)");

        client.send(&PacketWriter::new(0x03).finish(false));
        let ui = client.wait_opcode(0x04, IO_TIMEOUT).expect("UserInfo (0x04)");
        client.actor_id = decode_user_info_actor_id(&ui).expect("decode actor_id");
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
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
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

    fn read_one(&mut self, timeout: Duration) -> Option<Vec<u8>> {
        let mut buf = Self::read_raw_frame(&mut self.stream, timeout)?;
        self.xor.decrypt_in_place(&mut buf);
        if let Some((obj, sid, x, y, z)) = decode_npc_info(&buf) {
            self.npcs.insert(obj, (sid, x, y, z));
        }
        if buf.first().copied() == Some(0x06) && buf.len() >= 5 {
            let dead_oid = i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]);
            self.dead_npcs.insert(dead_oid);
        }
        if buf.first().copied() == Some(0x12) && buf.len() >= 5 {
            let del_oid = i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]);
            self.npcs.remove(&del_oid);
        }
        if let Some(rows) = decode_quest_list(&buf) {
            validate_na_c4_quest_conds(&rows, &mut self.seen_quest_conds);
            self.latest_quests = rows;
        }
        self.logged.push(buf.clone());
        Some(buf)
    }

    fn pump(&mut self, dur: Duration) {
        let deadline = Instant::now() + dur;
        while Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            if self.read_one(rem.min(Duration::from_millis(50))).is_none() {
                break;
            }
        }
    }

    fn wait_opcode(&mut self, op: u8, timeout: Duration) -> Option<Vec<u8>> {
        let from = self.logged.len();
        self.wait_opcode_from(from, op, timeout)
    }

    fn wait_opcode_from(&mut self, from: usize, op: u8, timeout: Duration) -> Option<Vec<u8>> {
        self.wait_pred_from(from, timeout, |p| p.first().copied() == Some(op))
    }

    fn wait_pred_from<F>(&mut self, from: usize, timeout: Duration, mut pred: F) -> Option<Vec<u8>>
    where
        F: FnMut(&[u8]) -> bool,
    {
        for p in &self.logged[from..] {
            if pred(p) {
                return Some(p.clone());
            }
        }
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            if let Some(last) = self.read_one(rem.min(Duration::from_millis(120))) {
                if pred(&last) {
                    return Some(last);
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

    fn send_purchase(&mut self, list_id: i32, items: &[(i32, i32)]) {
        let mut raw = Vec::with_capacity(9 + items.len() * 8);
        raw.push(0x1f);
        raw.extend_from_slice(&list_id.to_le_bytes());
        raw.extend_from_slice(&(items.len() as i32).to_le_bytes());
        for &(self_id, qty) in items {
            raw.extend_from_slice(&self_id.to_le_bytes());
            raw.extend_from_slice(&qty.to_le_bytes());
        }
        self.send(&raw);
    }

    fn open_admin(&mut self) {
        let from = self.logged.len();
        self.say_all(".admin");
        let _ = self.wait_opcode_from(from, 0x0f, IO_TIMEOUT).expect(".admin HTML");
        let _ = self.wait_opcode_from(from, 0x25, Duration::from_millis(30));
    }

    fn admin_set_level(&mut self, level: i32) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("admin-set-level {level}"));
        let _ = self.wait_opcode_from(from, 0x04, IO_TIMEOUT).expect("UserInfo after set-level");
        self.pump(Duration::from_millis(20));
    }

    fn admin_change_class(&mut self, class_id: i32) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("change-class {class_id}"));
        let _ = self.wait_opcode_from(from, 0x04, IO_TIMEOUT).expect("UserInfo after change-class");
        self.pump(Duration::from_millis(20));
    }

    fn admin_full_buff(&mut self) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass("admin-full-buff");
        let _ = self.wait_opcode_from(from, 0x04, IO_TIMEOUT).expect("UserInfo after full-buff");
        self.pump(Duration::from_millis(20));
    }

    fn admin_give_adena(&mut self, amount: i64) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("admin-give-adena {} {amount}", self.char_name));
        let _ = self.wait_opcode_from(from, 0x1b, IO_TIMEOUT).expect("ItemsList after give-adena");
    }

    fn admin_give_item(&mut self, self_id: i32, amount: i64) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("admin-give-item {} {self_id} {amount}", self.char_name));
        let _ = self.wait_opcode_from(from, 0x1b, IO_TIMEOUT).expect("ItemsList after give-item");
    }

    fn admin_shop_buy_first(&mut self, key: &str, preferred_id: Option<i32>, qty: i32) -> i32 {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("admin-shop {key}"));
        let pkt = self.wait_opcode_from(from, 0x11, IO_TIMEOUT).expect("admin-shop 0x11");
        let (list_id, items) = decode_purchase_list(&pkt).expect("decode admin-shop 0x11");
        let chosen = preferred_id
            .filter(|id| items.iter().any(|&(sid, _)| sid == *id))
            .unwrap_or_else(|| items[0].0);
        let buy_from = self.logged.len();
        self.send_purchase(list_id, &[(chosen, qty)]);
        let _ = self.wait_opcode_from(buy_from, 0x1b, IO_TIMEOUT).expect("ItemsList after shop buy");
        chosen
    }

    fn admin_spawn(&mut self, npc_self_id: i32, x: i32, y: i32, z: i32) -> i32 {
        let before: BTreeSet<i32> = self.npcs.keys().copied().collect();
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("admin-spawn {npc_self_id} {x} {y} {z}"));
        let p = self
            .wait_pred_from(from, IO_TIMEOUT, |p| {
                decode_npc_info(p)
                    .is_some_and(|(oid, sid, _, _, _)| sid == npc_self_id && !before.contains(&oid))
            })
            .unwrap_or_else(|| panic!("admin-spawn {npc_self_id} did not emit NpcInfo (0x16)"));
        let (oid, _, _, _, _) = decode_npc_info(&p).expect("npcinfo");
        oid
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
        let _ = self.wait_opcode_from(app_from, 0x04, IO_TIMEOUT).expect("UserInfo after Appear");
        self.pump(Duration::from_millis(80));
    }

    fn find_npc_obj(&mut self, self_id: i32, x: i32, y: i32) -> i32 {
        let deadline = Instant::now() + IO_TIMEOUT;
        loop {
            let mut best: Option<(i32, f64)> = None;
            for (&obj, &(sid, nx, ny, _)) in &self.npcs {
                if sid == self_id && !self.dead_npcs.contains(&obj) {
                    let d = dist_2d(nx, ny, x, y);
                    if d <= 2000.0 && best.is_none_or(|(_, bd)| d < bd) {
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

    fn talk_npc_at(&mut self, npc: (i32, i32, i32, i32)) -> (i32, String) {
        let (self_id, x, y, z) = npc;
        self.admin_teleport(x, y, z);
        let obj = self.find_npc_obj(self_id, x, y);
        let &(_, nx, ny, nz) = self.npcs.get(&obj).expect("cached npc");
        let from1 = self.logged.len();
        self.send_action(obj, nx, ny, nz);
        if let Some(p) = self.wait_pred_from(from1, Duration::from_millis(250), |p| {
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
            .unwrap_or_else(|| panic!("NPC {self_id} (obj={obj}) did not emit NpcHtml (0x0f)"));
        self.pump(Duration::from_millis(20));
        decode_html(&p).expect("html")
    }

    fn bypass_expect_html(&mut self, cmd: &str) -> String {
        let from = self.logged.len();
        self.send_bypass(cmd);
        let p = self
            .wait_opcode_from(from, 0x0f, IO_TIMEOUT)
            .unwrap_or_else(|| panic!("bypass {cmd:?} did not emit NpcHtml (0x0f)"));
        self.pump(Duration::from_millis(25));
        let (_, html) = decode_html(&p).expect("decode html");
        html
    }

    fn quest_cond(&self, qid: i32) -> Option<i32> {
        self.latest_quests
            .iter()
            .find(|&&(id, _)| id == qid)
            .map(|&(_, c)| c)
    }

    fn kill_mob_melee(&mut self, obj: i32, shot_obj: Option<i32>, pot_obj: Option<i32>) {
        let &(sid, mx, my, mz) = self.npcs.get(&obj).expect("mob cached");
        let start_len = self.logged.len();
        self.send_action(obj, mx, my, mz);
        self.pump(Duration::from_millis(80));
        if let Some(s_obj) = shot_obj {
            self.send_use_item(s_obj);
        }
        self.send_attack(obj, mx, my, mz);
        let mut last_atk = Instant::now();
        let mut last_pot = Instant::now() - Duration::from_secs(5);
        let mut last_seen_len = self.logged.len();
        let deadline = Instant::now() + Duration::from_secs(120);
        while !self.dead_npcs.contains(&obj) {
            if Instant::now() >= deadline {
                let decoded_atks = self.logged[start_len..]
                    .iter()
                    .filter_map(|p| decode_attack_pkt(p))
                    .collect::<Vec<_>>();
                let player_dmg: i64 = decoded_atks
                    .iter()
                    .filter(|&&(att, tgt, _, _)| att == self.actor_id && tgt == obj)
                    .map(|&(_, _, dmg, _)| i64::from(dmg))
                    .sum();
                let player_dead = self.dead_npcs.contains(&self.actor_id);
                panic!(
                    "timed out killing mob obj={obj} sid={sid} actor={} player_dead={player_dead} total_0x05={} player_dmg={player_dmg} last5={:?}",
                    self.actor_id,
                    decoded_atks.len(),
                    decoded_atks.iter().rev().take(5).collect::<Vec<_>>()
                );
            }
            if self.dead_npcs.contains(&self.actor_id) {
                panic!("player died while fighting mob obj={obj} sid={sid}");
            }
            // Re-arm Soulshot (S) immediately after each player swing for consistent DPS.
            if self.logged[last_seen_len..]
                .iter()
                .any(|p| decode_attack_pkt(p).is_some_and(|(att, _, _, _)| att == self.actor_id))
            {
                if let Some(s_obj) = shot_obj {
                    self.send_use_item(s_obj);
                }
            }
            last_seen_len = self.logged.len();
            if last_pot.elapsed() >= Duration::from_secs(2) {
                if let Some(p_obj) = pot_obj {
                    self.send_use_item(p_obj);
                }
                last_pot = Instant::now();
            }
            if last_atk.elapsed() >= Duration::from_millis(800) {
                let &(_, cx, cy, cz) = self.npcs.get(&obj).unwrap_or(&(sid, mx, my, mz));
                self.send_attack(obj, cx, cy, cz);
                last_atk = Instant::now();
            }
            self.pump(Duration::from_millis(80));
        }
        self.pump(Duration::from_millis(80));
    }

    fn logout(mut self) {
        let from = self.logged.len();
        self.send(&PacketWriter::new(0x09).finish(false));
        let _ = self.wait_opcode_from(from, 0x7e, Duration::from_secs(5));
    }
}

fn do_delivery_round(c: &mut LiveClient, run_q622: bool, db_path: &Path) -> (i64, i64, i64) {
    let (_oid, _hdr) = c.talk_npc_at(NPC_JEREMY);
    let qmenu = c.bypass_expect_html("html 8521-quest");
    assert!(qmenu.contains("quest 621 "), "Q621 missing on Jeremy menu: {qmenu}");
    if run_q622 {
        assert!(qmenu.contains("quest 622 "), "Q622 missing on Jeremy menu: {qmenu}");
        assert!(qmenu.contains("quest 623 "), "Q623 must coexist on Jeremy menu: {qmenu}");
    }
    c.bypass_expect_html("quest 621 start");
    assert_eq!(c.quest_cond(621), Some(1));
    assert_eq!(db_item_amount(db_path, &c.char_name, ITEM_BOILED_EGGS), 5);

    if run_q622 {
        c.bypass_expect_html("quest 622 start");
        assert_eq!(c.quest_cond(622), Some(1));
        assert_eq!(db_item_amount(db_path, &c.char_name, ITEM_SPECIAL_DRINK), 5);

        // Out-of-order negative controls before step 1 delivery.
        let (_, _) = c.talk_npc_at(NPC_NAFF);
        let naff_q = c.bypass_expect_html("html 8544-quest");
        assert!(!naff_q.contains("quest 621 deliver"), "Naff must reject out-of-order Q621");
        let (_, _) = c.talk_npc_at(NPC_KUBER);
        let kuber_q = c.bypass_expect_html("html 8546-quest");
        assert!(!kuber_q.contains("quest 622 deliver"), "Kuber must reject out-of-order Q622");
    }

    // Q621 forward chain: Pulin -> Naff -> Crocus -> Kuber -> Beorin.
    let q621_stops = [
        (NPC_PULIN, "Pulin:", 2),
        (NPC_NAFF, "Naff:", 3),
        (NPC_CROCUS, "Crocus:", 4),
        (NPC_KUBER, "Kuber:", 5),
        (NPC_BEORIN, "Beorin:", 6),
    ];
    for (idx, (npc, expected_hdr, next_cond)) in q621_stops.into_iter().enumerate() {
        let (_, hdr) = c.talk_npc_at(npc);
        assert!(hdr.contains(expected_hdr), "NPC {} HTML missing {expected_hdr}: {hdr}", npc.0);
        let _ = c.bypass_expect_html(&format!("html {}-quest", npc.0));
        let _ = c.bypass_expect_html("quest 621 deliver");
        assert_eq!(c.quest_cond(621), Some(next_cond));
        if run_q622 && idx == 4 {
            // While already standing next to Beorin (8547), start Q622's reverse chain (step 1).
            let _ = c.bypass_expect_html("html 8547-quest");
            let _ = c.bypass_expect_html("quest 622 deliver");
            assert_eq!(c.quest_cond(622), Some(2));
        }
    }
    assert_eq!(db_item_amount(db_path, &c.char_name, ITEM_FEE_EGG), 5);

    if run_q622 {
        for (npc, expected_hdr, next_cond) in [
            (NPC_KUBER, "Kuber:", 3),
            (NPC_CROCUS, "Crocus:", 4),
            (NPC_NAFF, "Naff:", 5),
            (NPC_PULIN, "Pulin:", 6),
        ] {
            let (_, hdr) = c.talk_npc_at(npc);
            assert!(hdr.contains(expected_hdr), "NPC {} HTML missing {expected_hdr}: {hdr}", npc.0);
            let _ = c.bypass_expect_html(&format!("html {}-quest", npc.0));
            let _ = c.bypass_expect_html("quest 622 deliver");
            assert_eq!(c.quest_cond(622), Some(next_cond));
        }
        assert_eq!(db_item_amount(db_path, &c.char_name, ITEM_FEE_DRINK), 5);
    }

    // Jeremy takes 5 fees -> internal cond 7, client QuestList (0x80) MUST remain 6!
    let _ = c.talk_npc_at(NPC_JEREMY);
    let _ = c.bypass_expect_html("html 8521-quest");
    let _ = c.bypass_expect_html("quest 621 deliver_fees");
    assert_eq!(c.quest_cond(621), Some(6), "Q621 must emit NA C4 cond 6, never 7");
    if run_q622 {
        let _ = c.bypass_expect_html("html 8521-quest");
        let _ = c.bypass_expect_html("quest 622 deliver_fees");
        assert_eq!(c.quest_cond(622), Some(6), "Q622 must emit NA C4 cond 6, never 7");
    }

    let recipes_before: i64 = TATEOSSIAN_RECIPES_70
        .iter()
        .map(|&id| db_item_amount(db_path, &c.char_name, id))
        .sum();
    let haste_before = db_item_amount(db_path, &c.char_name, HASTE_POTION_ID);
    let adena_before = db_item_amount(db_path, &c.char_name, ADENA_ID);

    // Brewer Valentine (8584) pays out Q621.
    let _ = c.talk_npc_at(NPC_VALENTINE);
    let _ = c.bypass_expect_html("html 8584-quest");
    let _ = c.bypass_expect_html("quest 621 reward");
    assert_eq!(c.quest_cond(621), None, "Q621 must reset after payout");

    // Warehouse Keeper Lietta (8267) pays out Q622.
    if run_q622 {
        let _ = c.talk_npc_at(NPC_LIETTA);
        let _ = c.bypass_expect_html("html 8267-quest");
        let _ = c.bypass_expect_html("quest 622 reward");
        assert_eq!(c.quest_cond(622), None, "Q622 must reset after payout");
    }

    let recipes_after: i64 = TATEOSSIAN_RECIPES_70
        .iter()
        .map(|&id| db_item_amount(db_path, &c.char_name, id))
        .sum();
    let haste_after = db_item_amount(db_path, &c.char_name, HASTE_POTION_ID);
    let adena_after = db_item_amount(db_path, &c.char_name, ADENA_ID);
    (
        recipes_after - recipes_before,
        haste_after - haste_before,
        adena_after - adena_before,
    )
}

#[test]
fn c4_recipe_quests_s_and_newbie_guide_live_tcp_e2e() {
    let dir = TempDirGuard::new("main");
    let db_path = dir.path.join("world.sqlite");
    let srv = ServerGuard::spawn("main", &dir, db_path.clone(), BASE_GAME_INI);

    let mut c = LiveClient::login_direct(srv.game_port, "acc_s_recipe", "RelicHero", 0, 0);

    // 1. Newbie Guide (P2-11) on live spawned NPC 7009: Lv25 positive + Lv26 negative.
    c.admin_set_level(25);
    let (newbie_oid, newbie_html) = c.talk_npc_at(NPC_NEWBIE_7009);
    assert!(
        newbie_html.contains("level 25 or lower") && !newbie_html.contains("under level 25"),
        "Newbie Helper HTML wording mismatch: {newbie_html}"
    );
    let say_from = c.logged.len();
    c.send_bypass("newbie_buff windwalk");
    let say_pkt = c
        .wait_opcode_from(say_from, 0x4a, IO_TIMEOUT)
        .expect("newbie_buff windwalk Say2 (0x4a)");
    let (spk_id, ch, spk_name, txt) = decode_say2(&say_pkt).expect("decode Say2");
    assert_eq!(spk_id, newbie_oid, "Newbie Guide Say2 must be attributed to NPC object_id");
    assert_eq!(ch, 0);
    assert_eq!(spk_name, "Newbie Helper");
    assert!(txt.contains("Wind Walk"), "unexpected buff speech: {txt}");

    c.admin_set_level(26);
    let _ = c.talk_npc_at(NPC_NEWBIE_7009);
    let hi_from = c.logged.len();
    c.send_bypass("newbie_buff windwalk");
    let hi_say = c
        .wait_opcode_from(hi_from, 0x4a, IO_TIMEOUT)
        .expect("Lv26 refusal Say2 (0x4a)");
    let (hi_id, hi_ch, hi_name, hi_txt) = decode_say2(&hi_say).expect("decode refusal Say2");
    assert_eq!(hi_id, newbie_oid);
    assert_eq!(hi_ch, 0);
    assert_eq!(hi_name, "Newbie Helper");
    assert!(
        hi_txt.contains("level 25 or lower") && !hi_txt.contains("under level 25"),
        "Lv26 refusal text mismatch: {hi_txt}"
    );
    assert!(
        c.wait_opcode_from(hi_from, 0x25, IO_TIMEOUT).is_some(),
        "Lv26 refusal must emit ActionFailed (0x25)"
    );

    // 2. Level-gate negative controls: Lv67 at Jeremy (Q621/Q622), Lv73 at 8538 (Q619) & 8453 (Q620).
    c.admin_set_level(67);
    let _ = c.talk_npc_at(NPC_JEREMY);
    let j67 = c.bypass_expect_html("html 8521-quest");
    assert!(!j67.contains("quest 621 ") && !j67.contains("quest 622 "));

    c.admin_set_level(73);
    let (_, h8538) = c.talk_npc_at(NPC_ADVENTURER_GHOST);
    assert!(h8538.contains("Ghost of Adventurer:"), "8538.html header mismatch: {h8538}");
    let q8538_low = c.bypass_expect_html("html 8538-quest");
    assert!(!q8538_low.contains("quest 619 "));

    let (_, h8453) = c.talk_npc_at(NPC_NAMELESS_SOUL);
    assert!(h8453.contains("Nameless Soul:"), "8453.html header mismatch: {h8453}");
    let q8453_low = c.bypass_expect_html("html 8453-quest");
    assert!(!q8453_low.contains("quest 620 "));

    // 3. Q621 & Q622 full live delivery chains + repeat until a Tateossian 70% recipe drops.
    c.admin_set_level(75);
    let (r0, h0, a0) = do_delivery_round(&mut c, true, &db_path);
    assert!(
        (r0 == 2 && h0 == 0)
            || (r0 == 1 && h0 == 1 && a0 >= 18_800)
            || (r0 == 0 && h0 == 2 && a0 >= 37_600),
        "unexpected Q621+Q622 payout delta: recipes={r0}, haste={h0}, adena={a0}"
    );
    let mut got_tateossian = r0 > 0;
    for _ in 0..35 {
        if got_tateossian {
            break;
        }
        let (dr, dh, da) = do_delivery_round(&mut c, false, &db_path);
        assert!(dr == 1 || (dh == 1 && da >= 18_800));
        if dr > 0 {
            got_tateossian = true;
        }
    }
    assert!(
        got_tateossian,
        "expected at least one Tateossian 70% recipe reward across live delivery rounds"
    );

    // 4. Q619 (Relics of the Old Empire): accept -> real live melee kill drop -> <1000 reject -> recipe turn-in.
    c.admin_set_level(78);
    c.admin_change_class(1); // Warrior
    c.admin_change_class(2); // Gladiator
    c.admin_change_class(88); // Duelist (Lv78) for fast melee kill
    c.admin_give_adena(200_000_000);
    let weap_id = c.admin_shop_buy_first("weapon-s", Some(6364), 1);
    let weap_obj = db_first_item_obj_id(&db_path, &c.char_name, weap_id).expect("weapon row");
    c.send_use_item(weap_obj);
    c.pump(Duration::from_millis(120));
    assert_eq!(
        db_item_equipped(&db_path, &c.char_name, weap_id),
        1,
        "Forgotten Blade ({weap_id}) must be equipped"
    );
    for armor_id in [6373, 6374, 6375, 6376, 6378] {
        let aid = c.admin_shop_buy_first("armor-s", Some(armor_id), 1);
        if let Some(aobj) = db_first_item_obj_id(&db_path, &c.char_name, aid) {
            c.send_use_item(aobj);
            c.pump(Duration::from_millis(40));
        }
    }
    let shot_id = c.admin_shop_buy_first("supply-soulshots", Some(1467), 500);
    let shot_obj = db_first_item_obj_id(&db_path, &c.char_name, shot_id);
    let pot_id = c.admin_shop_buy_first("supply-potions", Some(1539), 100);
    let pot_obj = db_first_item_obj_id(&db_path, &c.char_name, pot_id);
    c.pump(Duration::from_millis(120));
    c.admin_full_buff();

    let _ = c.talk_npc_at(NPC_ADVENTURER_GHOST);
    let _ = c.bypass_expect_html("html 8538-quest");
    c.bypass_expect_html("quest 619 start");
    assert_eq!(c.quest_cond(619), Some(1));

    // Confirm real pre-spawned Imperial Tomb mob 1432 exists in the world, then fight 1v1 at
    // Ghost of Adventurer's hallway to avoid multi-room tomb_clan social aggro pile-ons.
    c.admin_teleport(
        MOB_CHAKRAM_BEETLE_SPOT.1,
        MOB_CHAKRAM_BEETLE_SPOT.2,
        MOB_CHAKRAM_BEETLE_SPOT.3,
    );
    let _prespawned_1432 = c.find_npc_obj(
        MOB_CHAKRAM_BEETLE_SPOT.0,
        MOB_CHAKRAM_BEETLE_SPOT.1,
        MOB_CHAKRAM_BEETLE_SPOT.2,
    );
    let _ = c.talk_npc_at(NPC_ADVENTURER_GHOST);
    let mob_1432 = c.admin_spawn(
        MOB_CHAKRAM_BEETLE_SPOT.0,
        NPC_ADVENTURER_GHOST.1 + 30,
        NPC_ADVENTURER_GHOST.2,
        NPC_ADVENTURER_GHOST.3,
    );
    c.kill_mob_melee(mob_1432, shot_obj, pot_obj);
    let real_relics = db_item_amount(&db_path, &c.char_name, ITEM_BROKEN_RELIC_PART);
    assert!(
        real_relics >= 1,
        "killing real spawned 1432 with Q619 active must drop Broken Relic Part (7254), got {real_relics}"
    );

    // Below 1000 relics, reward link is absent.
    let _ = c.talk_npc_at(NPC_ADVENTURER_GHOST);
    let q619_short = c.bypass_expect_html("html 8538-quest");
    assert!(!q619_short.contains("quest 619 reward"));

    // Top up remainder via .admin (no SQL writes) to verify the 1000 -> random S-grade recipe wire turn-in.
    c.admin_give_item(ITEM_BROKEN_RELIC_PART, 1_000 - real_relics);
    let _ = c.talk_npc_at(NPC_ADVENTURER_GHOST);
    let q619_ready = c.bypass_expect_html("html 8538-quest");
    assert!(q619_ready.contains("quest 619 reward"));
    c.bypass_expect_html("quest 619 reward");
    assert_eq!(db_item_amount(&db_path, &c.char_name, ITEM_BROKEN_RELIC_PART), 0);
    assert_eq!(c.quest_cond(619), Some(1), "Q619 stays repeatable at cond=1");
    let q619_recipes: i64 = S_WEAPON_RECIPES_60
        .iter()
        .map(|&id| db_item_amount(&db_path, &c.char_name, id))
        .sum();
    assert_eq!(q619_recipes, 1, "Q619 must award exactly 1 S-grade weapon 60% recipe");

    // 5. Q620 (Four Goblets): accept at 8453, Wigoth 8454 coexistence, real Sealed Box drop & open,
    //    4-goblet turn-in -> Antique Brooch (cond=2), and chosen recipe_7580 at 8454.
    let _ = c.talk_npc_at(NPC_NAMELESS_SOUL);
    let _ = c.bypass_expect_html("html 8453-quest");
    c.bypass_expect_html("quest 620 start");
    assert_eq!(c.quest_cond(620), Some(1));

    // Ghost of Wigoth (8454) serves both Sepulcher escort links and Quest link.
    let (_, wigoth_html) = c.talk_npc_at(NPC_WIGOTH_GHOST);
    assert!(wigoth_html.contains("sepulcher tp_hub"), "8454 missing escort link: {wigoth_html}");
    assert!(wigoth_html.contains("html 8454-quest"), "8454 missing Quest link: {wigoth_html}");

    // Kill real spawned Sepulcher mob 12976 (90% Sealed Box) via live melee until >=1 Sealed Box drops.
    let mut got_box = false;
    for _ in 0..8 {
        let oid = c.admin_spawn(
            12976,
            NPC_WIGOTH_GHOST.1 + 30,
            NPC_WIGOTH_GHOST.2,
            NPC_WIGOTH_GHOST.3,
        );
        c.kill_mob_melee(oid, shot_obj, pot_obj);
        if db_item_amount(&db_path, &c.char_name, ITEM_SEALED_BOX) >= 1 {
            got_box = true;
            break;
        }
    }
    assert!(got_box, "killing Sepulcher mob 12976 with Q620 active must drop Sealed Box (7255)");

    // Open the real dropped Sealed Box at Ghost of Wigoth (8454).
    let boxes_before = db_item_amount(&db_path, &c.char_name, ITEM_SEALED_BOX);
    let _ = c.talk_npc_at(NPC_WIGOTH_GHOST);
    let _ = c.bypass_expect_html("html 8454-quest");
    c.bypass_expect_html("quest 620 open_box");
    assert_eq!(db_item_amount(&db_path, &c.char_name, ITEM_SEALED_BOX), boxes_before - 1);

    // 4-goblet turn-in at Nameless Soul (8453) -> Antique Brooch (7262) + cond=2.
    for goblet in [
        ITEM_GOBLET_ALECTIA,
        ITEM_GOBLET_TISHAS,
        ITEM_GOBLET_MEKARA,
        ITEM_GOBLET_MORIGUL,
    ] {
        c.admin_give_item(goblet, 1);
    }
    let _ = c.talk_npc_at(NPC_NAMELESS_SOUL);
    let _ = c.bypass_expect_html("html 8453-quest");
    c.bypass_expect_html("quest 620 goblets");
    assert_eq!(db_item_amount(&db_path, &c.char_name, ITEM_ANTIQUE_BROOCH), 1);
    assert_eq!(c.quest_cond(620), Some(2), "Q620 must advance to NA C4 cond=2");

    // Chosen S-grade weapon recipe (Draconic Bow 60%, 7580) at Ghost of Wigoth (8454).
    let draconic_before = db_item_amount(&db_path, &c.char_name, 7580);
    c.admin_give_item(ITEM_BROKEN_RELIC_PART, 1_000);
    let _ = c.talk_npc_at(NPC_WIGOTH_GHOST);
    let wig_q = c.bypass_expect_html("html 8454-quest");
    assert!(wig_q.contains("quest 620 recipe_7580"));
    c.bypass_expect_html("quest 620 recipe_7580");
    assert_eq!(db_item_amount(&db_path, &c.char_name, 7580), draconic_before + 1);
    assert_eq!(c.quest_cond(620), Some(2));

    // Verify exact observed NA/EN C4 656 QuestList (0x80) condition sets across the whole run.
    assert_eq!(c.seen_quest_conds.get(&619), Some(&BTreeSet::from([1])));
    assert_eq!(c.seen_quest_conds.get(&620), Some(&BTreeSet::from([1, 2])));
    assert_eq!(
        c.seen_quest_conds.get(&621),
        Some(&BTreeSet::from([1, 2, 3, 4, 5, 6]))
    );
    assert_eq!(
        c.seen_quest_conds.get(&622),
        Some(&BTreeSet::from([1, 2, 3, 4, 5, 6]))
    );

    c.logout();
    srv.shutdown();
}
