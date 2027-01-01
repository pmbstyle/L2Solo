#![forbid(unsafe_code)]
//! Unseeded live TCP end-to-end sweep across all 14 C4 towns + Rune.
//!
//! Covers:
//! 1. All 14 C4 towns (+ Rune): Gatekeeper, Warehouse/Freightman, Blacksmith,
//!    Symbol Maker (10 major towns), Pet Manager (9 towns), Fisherman (Goddard/Rune),
//!    Olympiad Manager & Monument of Heroes (Goddard/Rune), Newbie Guides (5 starter
//!    villages), and Grocery/Weapon/Armor/Magic/Luxury shops (zero negative price,
//!    zero sell > buy arbitrage).
//! 2. Gatekeepers (authentic C4: paid Adena at ALL levels including Lv<=20, free
//!    route 0a, synthetic late-town Tatiana 8275, Noblesse Gate Pass teleport and
//!    non-noble refusal, out-of-range/forged/insufficient-Adena guards, live PK
//!    karma refusal across GK/shop/WH/blacksmith/symbol maker).
//! 3. Newbie Guides (`newbie_buff` windwalk/shield/haste/heal positive + negative
//!    controls + SQLite effect persistence).
//! 4. Private & Clan Warehouse (30a/slot deposit fee, relog/restart SQLite
//!    persistence, negative guards, non-clan guard) + Freight (1000a/slot C4 fee,
//!    same-account alt live delivery + withdraw).
//! 5. Blacksmiths (dual-sword craft 7300, D-grade keep_enchanted exchange 1001,
//!    Crystallize 0x72 with positive + negative controls) & Symbol Makers (Henna
//!    equip/remove +/- STR/CON deltas, 5-dye refund, price/5 fee, restart SQLite
//!    persistence, incompatible-class & karma refusals).
//!
//! Rule 7: Zero SQLite outcome seeding. All characters, classes, items, clans,
//! karma (via live PvP kill), and state transitions happen over live TCP.
//! SQLite is opened strictly `SQLITE_OPEN_READ_ONLY` for post-condition checks.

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

const ADENA_ID: i32 = 57;
const SABER_ID: i32 = 123;
const DUAL_SABER_ID: i32 = 2516;
const HAND_AXE_ID: i32 = 156;
const CRYSTAL_D_ID: i32 = 1458;
const SCROLL_ENC_WD_ID: i32 = 955;
const NOBLESSE_GATE_PASS_ID: i32 = 6651;
const SYMBOL_STR4_CON4: i32 = 169;
const DYE_STR4_CON4: i32 = 4613;
const SYMBOL_SORC_INCOMPAT: i32 = 43;
const DYE_SORC_INCOMPAT: i32 = 4487;
const WH_FEE_PER_SLOT: i64 = 30;
const FREIGHT_FEE_PER_SLOT: i64 = 1000;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "l2_town_services_e2e_{tag}_{}_{}",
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
        let geodata_dir = std::env::var_os("L2NODE_GEODATA_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or(no_geodata_dir);
        let _ = fs::remove_file(&ready_file);
        fs::write(&override_ini, ini_body).expect("write override ini");
        let stderr_file = fs::File::create(&stderr_path).expect("create stderr log");

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_l2-server"));
        cmd.env_remove("L2NODE_SHARED_CONFIG_FILE")
            .env("L2NODE_CONFIG_FILE", &override_ini)
            .env("L2NODE_GEODATA_DIR", &geodata_dir)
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

fn db_item_rows(db_path: &Path, char_name: &str, self_id: i32) -> Vec<(i64, i64, i32, i32)> {
    let conn = open_db_ro(db_path);
    let mut stmt = conn
        .prepare(
            "SELECT i.id, i.amount, i.enchant, i.equipped FROM items i JOIN characters c ON c.id = i.characterId WHERE c.name = ?1 AND i.selfId = ?2 ORDER BY i.id",
        )
        .expect("prepare db_item_rows");
    stmt.query_map(rusqlite::params![char_name, self_id], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
    })
    .expect("query db_item_rows")
    .map(|r| r.expect("row"))
    .collect()
}

fn db_char_loc_karma(db_path: &Path, char_name: &str) -> (i32, i32, i32, i32) {
    let conn = open_db_ro(db_path);
    conn.query_row(
        "SELECT locX, locY, locZ, karma FROM characters WHERE name = ?1",
        [char_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .expect("query loc and karma")
}

fn db_wh_amount(db_path: &Path, table: &str, owner_col: &str, owner_val: &str, self_id: i32) -> i64 {
    let conn = open_db_ro(db_path);
    let sql = format!(
        "SELECT COALESCE(SUM(amount), 0) FROM {table} WHERE {owner_col} = ?1 AND selfId = ?2"
    );
    conn.query_row(&sql, rusqlite::params![owner_val, self_id], |r| r.get(0))
        .expect("query warehouse amount")
}

fn db_clan_wh_amount(db_path: &Path, clan_id: i64, self_id: i32) -> i64 {
    let conn = open_db_ro(db_path);
    conn.query_row(
        "SELECT COALESCE(SUM(amount), 0) FROM clan_warehouse_items WHERE clanId = ?1 AND selfId = ?2",
        rusqlite::params![clan_id, self_id],
        |r| r.get(0),
    )
    .expect("query clan warehouse amount")
}

fn db_char_clan_id(db_path: &Path, char_name: &str) -> i64 {
    let conn = open_db_ro(db_path);
    conn.query_row(
        "SELECT COALESCE(clanId, 0) FROM characters WHERE name = ?1",
        [char_name],
        |r| r.get(0),
    )
    .expect("query clanId")
}

fn db_char_id(db_path: &Path, char_name: &str) -> i64 {
    let conn = open_db_ro(db_path);
    conn.query_row(
        "SELECT id FROM characters WHERE name = ?1",
        [char_name],
        |r| r.get(0),
    )
    .expect("query char id")
}

fn db_freight_amount(db_path: &Path, target_char_id: i64, self_id: i32) -> i64 {
    let conn = open_db_ro(db_path);
    conn.query_row(
        "SELECT COALESCE(SUM(amount), 0) FROM freight_items WHERE ownerCharacterId = ?1 AND selfId = ?2",
        rusqlite::params![target_char_id, self_id],
        |r| r.get(0),
    )
    .expect("query freight amount")
}

fn db_char_hennas(db_path: &Path, char_name: &str) -> Vec<i32> {
    let conn = open_db_ro(db_path);
    let mut stmt = conn
        .prepare(
            "SELECT h.symbolId FROM character_hennas h JOIN characters c ON c.id = h.characterId WHERE c.name = ?1 ORDER BY h.slot",
        )
        .expect("prepare hennas");
    stmt.query_map([char_name], |r| r.get(0))
        .expect("query hennas")
        .map(|r| r.expect("row"))
        .collect()
}

fn db_char_vitals(db_path: &Path, char_name: &str) -> (f64, f64, f64, f64) {
    let conn = open_db_ro(db_path);
    conn.query_row(
        "SELECT hp, maxHp, mp, maxMp FROM characters WHERE name = ?1",
        [char_name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .expect("query character vitals")
}

fn db_first_active_skill_id(db_path: &Path, char_name: &str) -> Option<i32> {
    let conn = open_db_ro(db_path);
    conn.query_row(
        "SELECT s.selfId FROM skills s JOIN characters c ON c.id = s.characterId WHERE c.name = ?1 AND s.passive = 0 ORDER BY s.selfId LIMIT 1",
        [char_name],
        |r| r.get(0),
    )
    .ok()
}

fn decode_speak_text(pkt: &[u8]) -> Option<String> {
    if pkt.first().copied() != Some(0x4a) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let _actor = r.read_d().ok()?;
    let _kind = r.read_d().ok()?;
    let _name = r.read_s().ok()?;
    r.read_s().ok()
}

fn decode_validate_loc(pkt: &[u8]) -> Option<(i32, i32, i32)> {
    if pkt.first().copied() != Some(0x61) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let _id = r.read_d().ok()?;
    let x = r.read_d().ok()?;
    let y = r.read_d().ok()?;
    let z = r.read_d().ok()?;
    Some((x, y, z))
}

fn decode_status_update_hp(pkt: &[u8], expected_id: i32) -> Option<(u32, u32)> {
    if pkt.first().copied() != Some(0x0e) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let id = r.read_d().ok()?;
    if id != expected_id {
        return None;
    }
    let count = r.read_d().ok()?;
    if !(0..=64).contains(&count) {
        return None;
    }
    let mut hp = None;
    let mut max_hp = None;
    for _ in 0..count {
        let attr = r.read_d().ok()?;
        let val = r.read_d().ok()? as u32;
        match attr {
            0x09 => hp = Some(val),
            0x0a => max_hp = Some(val),
            _ => {}
        }
    }
    Some((hp?, max_hp?))
}

fn db_char_effects_json(db_path: &Path, char_name: &str) -> String {
    let conn = open_db_ro(db_path);
    conn.query_row(
        "SELECT COALESCE(effects, '[]') FROM characters WHERE name = ?1",
        [char_name],
        |r| r.get(0),
    )
    .expect("query effects")
}

#[derive(Clone, Debug)]
struct UserInfoView {
    actor_id: i32,
    str_: i32,
    con: i32,
    max_hp: i32,
    hp: i32,
    max_mp: i32,
    mp: i32,
    atk_spd: i32,
    p_def: i32,
    run_spd: i32,
    move_mult: f64,
}

fn decode_user_info(pkt: &[u8]) -> Option<UserInfoView> {
    if pkt.first().copied() != Some(0x04) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let _x = r.read_d().ok()?;
    let _y = r.read_d().ok()?;
    let _z = r.read_d().ok()?;
    let _boat = r.read_d().ok()?;
    let actor_id = r.read_d().ok()?;
    let _name = r.read_s().ok()?;
    let _race = r.read_d().ok()?;
    let _sex = r.read_d().ok()?;
    let _class_id = r.read_d().ok()?;
    let _level = r.read_d().ok()?;
    let _exp = r.read_d().ok()?;
    let str_ = r.read_d().ok()?;
    let _dex = r.read_d().ok()?;
    let con = r.read_d().ok()?;
    let _int = r.read_d().ok()?;
    let _wit = r.read_d().ok()?;
    let _men = r.read_d().ok()?;
    let max_hp = r.read_d().ok()?;
    let hp = r.read_d().ok()?;
    let max_mp = r.read_d().ok()?;
    let mp = r.read_d().ok()?;
    let _sp = r.read_d().ok()?;
    let _cur_load = r.read_d().ok()?;
    let _max_load = r.read_d().ok()?;
    let _u28 = r.read_d().ok()?;
    for _ in 0..32 {
        let _ = r.read_d().ok()?;
    }
    let _p_atk = r.read_d().ok()?;
    let atk_spd = r.read_d().ok()?;
    let p_def = r.read_d().ok()?;
    let _evasion = r.read_d().ok()?;
    let _acc = r.read_d().ok()?;
    let _crit = r.read_d().ok()?;
    let _m_atk = r.read_d().ok()?;
    let _cast_spd = r.read_d().ok()?;
    let _atk_spd2 = r.read_d().ok()?;
    let _m_def = r.read_d().ok()?;
    let _pvp = r.read_d().ok()?;
    let _karma = r.read_d().ok()?;
    let run_spd = r.read_d().ok()?;
    for _ in 0..7 {
        let _ = r.read_d().ok()?; // walk, swim_run, swim_walk, flt_run, flt_walk, fly_run, fly_walk
    }
    let move_mult = r.read_f().ok()?;
    Some(UserInfoView {
        actor_id,
        str_,
        con,
        max_hp,
        hp,
        max_mp,
        mp,
        atk_spd,
        p_def,
        run_spd,
        move_mult,
    })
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

fn decode_purchase_list_with_enchants(pkt: &[u8]) -> Option<(i32, Vec<(i32, i16, i32)>)> {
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
        let ench = r.read_h().ok()?;
        let _z1 = r.read_h().ok()?;
        let _z2 = r.read_h().ok()?;
        let price = r.read_d().ok()?;
        out.push((self_id, ench, price));
    }
    Some((list_id, out))
}

fn decode_purchase_list(pkt: &[u8]) -> Option<(i32, Vec<(i32, i32)>)> {
    let (list_id, rows) = decode_purchase_list_with_enchants(pkt)?;
    Some((
        list_id,
        rows.into_iter().map(|(id, _ench, price)| (id, price)).collect(),
    ))
}

fn decode_sell_list(pkt: &[u8]) -> Option<Vec<(i32, i32, i32, i32)>> {
    if pkt.first().copied() != Some(0x10) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let _adena = r.read_d().ok()?;
    let _z = r.read_d().ok()?;
    let count = r.read_h().ok()? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let _c1 = r.read_h().ok()?;
        let obj = r.read_d().ok()?;
        let self_id = r.read_d().ok()?;
        let amt = r.read_d().ok()?;
        let _c2 = r.read_h().ok()?;
        let _z0 = r.read_h().ok()?;
        let _bp = r.read_d().ok()?;
        let _ench = r.read_h().ok()?;
        let _z1 = r.read_h().ok()?;
        let _z2 = r.read_h().ok()?;
        let price = r.read_d().ok()?;
        out.push((obj, self_id, amt, price));
    }
    Some(out)
}

fn decode_wh_list(pkt: &[u8], expected_op: u8) -> Option<(i16, i32, Vec<(i32, i32, i32, i16)>)> {
    if pkt.first().copied() != Some(expected_op) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let wh_type = r.read_h().ok()?;
    let adena = r.read_d().ok()?;
    let count = r.read_h().ok()? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let _c1 = r.read_h().ok()?;
        let obj = r.read_d().ok()?;
        let self_id = r.read_d().ok()?;
        let amt = r.read_d().ok()?;
        let _c2 = r.read_h().ok()?;
        let _z0 = r.read_h().ok()?;
        let _bp = r.read_d().ok()?;
        let ench = r.read_h().ok()?;
        let _z1 = r.read_h().ok()?;
        let _z2 = r.read_h().ok()?;
        let _obj2 = r.read_d().ok()?;
        out.push((obj, self_id, amt, ench));
    }
    Some((wh_type, adena, out))
}

fn decode_package_to_list(pkt: &[u8]) -> Option<Vec<(i32, String)>> {
    if pkt.first().copied() != Some(0xc2) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let count = r.read_d().ok()? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let cid = r.read_d().ok()?;
        let name = r.read_s().ok()?;
        out.push((cid, name));
    }
    Some(out)
}

fn decode_package_sendable_list(pkt: &[u8]) -> Option<(i32, Vec<(i32, i32, i32)>)> {
    if pkt.first().copied() != Some(0xc3) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let target = r.read_d().ok()?;
    let _adena = r.read_d().ok()?;
    let count = r.read_d().ok()? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let _c1 = r.read_h().ok()?;
        let obj = r.read_d().ok()?;
        let self_id = r.read_d().ok()?;
        let amt = r.read_d().ok()?;
        let _c2 = r.read_h().ok()?;
        let _z0 = r.read_h().ok()?;
        let _bp = r.read_d().ok()?;
        let _ench = r.read_h().ok()?;
        let _z1 = r.read_h().ok()?;
        let _z2 = r.read_h().ok()?;
        let _obj2 = r.read_d().ok()?;
        out.push((obj, self_id, amt));
    }
    Some((target, out))
}

fn decode_multisell_list(pkt: &[u8]) -> Option<(i32, Vec<(i32, i32, i16)>)> {
    if pkt.first().copied() != Some(0xd0) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let list_id = r.read_d().ok()?;
    let _page = r.read_d().ok()?;
    let _finished = r.read_d().ok()?;
    let _page_size = r.read_d().ok()?;
    let count = r.read_d().ok()? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let entry_id = r.read_d().ok()?;
        let _stackable = r.read_c().ok()?;
        let prod_cnt = r.read_h().ok()? as usize;
        let ing_cnt = r.read_h().ok()? as usize;
        let mut prod_id = 0;
        let mut prod_ench = 0i16;
        for i in 0..prod_cnt {
            let pid = i32::from(r.read_h().ok()?);
            let _bp = r.read_d().ok()?;
            let _c2 = r.read_h().ok()?;
            let _amt = r.read_d().ok()?;
            let ench = r.read_h().ok()?;
            if i == 0 {
                prod_id = pid;
                prod_ench = ench;
            }
        }
        for _ in 0..ing_cnt {
            let _iid = r.read_h().ok()?;
            let _c2 = r.read_h().ok()?;
            let _amt = r.read_d().ok()?;
            let _ench = r.read_h().ok()?;
        }
        out.push((entry_id, prod_id, prod_ench));
    }
    Some((list_id, out))
}

fn decode_henna_info(pkt: &[u8]) -> Option<([i8; 6], Vec<i32>)> {
    if pkt.first().copied() != Some(0xe4) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let mut stats = [0i8; 6];
    for s in &mut stats {
        *s = r.read_c().ok()? as i8;
    }
    let _slots = r.read_d().ok()?;
    let cnt = r.read_d().ok()? as usize;
    let mut syms = Vec::with_capacity(cnt);
    for _ in 0..cnt {
        let sid = r.read_d().ok()?;
        let _ = r.read_d().ok()?;
        syms.push(sid);
    }
    Some((stats, syms))
}

fn decode_abnormal_skill_ids(pkt: &[u8]) -> Option<Vec<i32>> {
    if pkt.first().copied() != Some(0x7f) {
        return None;
    }
    let mut r = PacketReader::new(pkt);
    let cnt = r.read_h().ok()? as usize;
    let mut ids = Vec::with_capacity(cnt);
    for _ in 0..cnt {
        let skill_id = r.read_d().ok()?;
        let _lvl = r.read_h().ok()?;
        let _dur = r.read_d().ok()?;
        ids.push(skill_id);
    }
    Some(ids)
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
            let _cid = r.read_d().expect("cid");
            let _acct = r.read_s().expect("acct");
            let _sess = r.read_d().expect("sess");
            let _clan = r.read_d().expect("clan");
            let _u0 = r.read_d().expect("u0");
            let _sex = r.read_d().expect("sex");
            let _race = r.read_d().expect("race");
            let _base_cls = r.read_d().expect("base_cls");
            let _active = r.read_d().expect("active");
            let _x = r.read_d().expect("x");
            let _y = r.read_d().expect("y");
            let _z = r.read_d().expect("z");
            let _hp = r.read_f().expect("hp");
            let _mp = r.read_f().expect("mp");
            let _sp = r.read_d().expect("sp");
            let _exp = r.read_d().expect("exp");
            let _lvl = r.read_d().expect("lvl");
            let _karma = r.read_d().expect("karma");
            for _ in 0..9 {
                let _ = r.read_d().expect("pad");
            }
            for _ in 0..32 {
                let _ = r.read_d().expect("paperdoll");
            }
            let _hair_style = r.read_d().expect("hair_style");
            let _hair_color = r.read_d().expect("hair_color");
            let _face = r.read_d().expect("face");
            let _max_hp = r.read_f().expect("max_hp");
            let _max_mp = r.read_f().expect("max_mp");
            let _del = r.read_d().expect("del");
            let _cls = r.read_d().expect("cls");
            let _last = r.read_d().expect("last");
            let _ench = r.read_c().expect("ench");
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
            let _ = client
                .wait_opcode(0x13, IO_TIMEOUT)
                .expect("CharSelectInfo after create");
            count as i32
        };

        let mut sel = PacketWriter::new(0x0d);
        sel.write_d(slot).write_h(0).write_d(0).write_d(0).write_d(0);
        client.send(&sel.finish(false));
        let _ = client.wait_opcode(0x15, IO_TIMEOUT).expect("CharSelected (0x15)");

        client.send(&PacketWriter::new(0x03).finish(false));
        let ui = client.wait_opcode(0x04, IO_TIMEOUT).expect("UserInfo (0x04)");
        let u = decode_user_info(&ui).expect("decode UserInfo");
        client.actor_id = u.actor_id;
        client.pump(Duration::from_millis(250));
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
        self.logged.push(pkt);
    }

    fn pump(&mut self, dur: Duration) {
        let deadline = Instant::now() + dur;
        while Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            if let Some(pkt) = Self::read_raw_frame(&mut self.stream, rem.min(Duration::from_millis(80))) {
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
            if let Some(pkt) = Self::read_raw_frame(&mut self.stream, rem.min(Duration::from_millis(120))) {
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
        w.write_d(obj_id).write_d(x).write_d(y).write_d(z).write_c(1);
        self.send(&w.finish(false));
    }

    fn send_move_to(&mut self, tx: i32, ty: i32, tz: i32, ox: i32, oy: i32, oz: i32) {
        let mut w = PacketWriter::new(0x01);
        w.write_d(tx).write_d(ty).write_d(tz).write_d(ox).write_d(oy).write_d(oz).write_d(1);
        self.send(&w.finish(false));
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

    fn send_wh_deposit(&mut self, pairs: &[(i32, i32)]) {
        let mut raw = Vec::with_capacity(5 + pairs.len() * 8);
        raw.push(0x31);
        raw.extend_from_slice(&(pairs.len() as i32).to_le_bytes());
        for &(obj_id, qty) in pairs {
            raw.extend_from_slice(&obj_id.to_le_bytes());
            raw.extend_from_slice(&qty.to_le_bytes());
        }
        self.send(&raw);
    }

    fn send_wh_withdraw(&mut self, pairs: &[(i32, i32)]) {
        let mut raw = Vec::with_capacity(5 + pairs.len() * 8);
        raw.push(0x32);
        raw.extend_from_slice(&(pairs.len() as i32).to_le_bytes());
        for &(obj_id, qty) in pairs {
            raw.extend_from_slice(&obj_id.to_le_bytes());
            raw.extend_from_slice(&qty.to_le_bytes());
        }
        self.send(&raw);
    }

    fn send_package_sendable(&mut self, target_char_id: i32) {
        let mut raw = Vec::with_capacity(5);
        raw.push(0x9e);
        raw.extend_from_slice(&target_char_id.to_le_bytes());
        self.send(&raw);
    }

    fn send_package_send(&mut self, target_char_id: i32, pairs: &[(i32, i32)]) {
        let mut raw = Vec::with_capacity(9 + pairs.len() * 8);
        raw.push(0x9f);
        raw.extend_from_slice(&target_char_id.to_le_bytes());
        raw.extend_from_slice(&(pairs.len() as i32).to_le_bytes());
        for &(obj_id, qty) in pairs {
            raw.extend_from_slice(&obj_id.to_le_bytes());
            raw.extend_from_slice(&qty.to_le_bytes());
        }
        self.send(&raw);
    }

    fn send_multisell_choose(&mut self, list_id: i32, entry_id: i32, amount: i32) {
        let mut raw = Vec::with_capacity(13);
        raw.push(0xa7);
        raw.extend_from_slice(&list_id.to_le_bytes());
        raw.extend_from_slice(&entry_id.to_le_bytes());
        raw.extend_from_slice(&amount.to_le_bytes());
        self.send(&raw);
    }

    fn send_crystallize(&mut self, obj_id: i32, count: i32) {
        let mut raw = Vec::with_capacity(9);
        raw.push(0x72);
        raw.extend_from_slice(&obj_id.to_le_bytes());
        raw.extend_from_slice(&count.to_le_bytes());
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

    fn send_validate_position(&mut self, x: i32, y: i32, z: i32, head: i32) {
        let mut raw = Vec::with_capacity(21);
        raw.push(0x48);
        raw.extend_from_slice(&x.to_le_bytes());
        raw.extend_from_slice(&y.to_le_bytes());
        raw.extend_from_slice(&z.to_le_bytes());
        raw.extend_from_slice(&head.to_le_bytes());
        raw.extend_from_slice(&0i32.to_le_bytes());
        self.send(&raw);
    }

    fn send_use_item(&mut self, obj_id: i32) {
        let mut raw = Vec::with_capacity(9);
        raw.push(0x14);
        raw.extend_from_slice(&obj_id.to_le_bytes());
        raw.extend_from_slice(&0i32.to_le_bytes());
        self.send(&raw);
    }

    fn open_admin(&mut self) {
        let from = self.logged.len();
        self.say_all(".admin");
        let _ = self.wait_opcode_from(from, 0x0f, IO_TIMEOUT).expect(".admin HTML");
        let _ = self.wait_opcode_from(from, 0x25, Duration::from_millis(40));
    }

    fn admin_set_level(&mut self, level: i32) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("admin-set-level {level}"));
        let _ = self.wait_opcode_from(from, 0x04, IO_TIMEOUT).expect("UserInfo after set-level");
        self.pump(Duration::from_millis(20));
    }

    fn admin_give_adena(&mut self, amount: i64) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("admin-give-adena {} {amount}", self.char_name));
        let _ = self.wait_opcode_from(from, 0x1b, IO_TIMEOUT).expect("ItemsList after give-adena");
    }

    fn admin_give_item(&mut self, self_id: i32, amount: i32) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("admin-give-item {} {self_id} {amount}", self.char_name));
        let _ = self.wait_opcode_from(from, 0x1b, IO_TIMEOUT).expect("ItemsList after give-item");
    }

    fn admin_change_class(&mut self, class_id: i32) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("change-class {class_id}"));
        let _ = self.wait_opcode_from(from, 0x04, IO_TIMEOUT).expect("UserInfo after change-class");
        self.pump(Duration::from_millis(20));
    }

    fn admin_grant_noblesse(&mut self) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("admin-grant-noblesse {}", self.char_name));
        let _ = self.wait_opcode_from(from, 0x04, IO_TIMEOUT).expect("UserInfo after noblesse");
        self.pump(Duration::from_millis(20));
    }

    fn admin_shop_buy(&mut self, key: &str, self_id: i32, qty: i32) {
        self.open_admin();
        let from = self.logged.len();
        self.send_bypass(&format!("admin-shop {key}"));
        let pkt = self.wait_opcode_from(from, 0x11, IO_TIMEOUT).expect("admin-shop 0x11");
        let (list_id, _) = decode_purchase_list(&pkt).expect("decode admin-shop 0x11");
        let buy_from = self.logged.len();
        self.send_purchase(list_id, &[(self_id, qty)]);
        let _ = self.wait_opcode_from(buy_from, 0x1b, IO_TIMEOUT).expect("ItemsList after admin-shop buy");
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
        self.complete_teleport_appear();
    }

    fn complete_teleport_appear(&mut self) {
        let app_from = self.logged.len();
        self.send(&PacketWriter::new(0x30).finish(false));
        let _ = self
            .wait_opcode_from(app_from, 0x04, IO_TIMEOUT)
            .expect("UserInfo after Appear");
        self.pump(Duration::from_millis(40));
    }

    fn latest_user_info(&mut self) -> UserInfoView {
        self.logged
            .iter()
            .rev()
            .find_map(|p| decode_user_info(p))
            .expect("at least one UserInfo")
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
            self.pump(Duration::from_millis(20));
        }
    }

    fn talk_npc_at(&mut self, self_id: i32, x: i32, y: i32, z: i32) -> (i32, String) {
        self.admin_teleport(x, y, z);
        let obj = self.find_npc_obj(self_id, x, y);
        let &(_, nx, ny, nz) = self.npcs.get(&obj).expect("cached npc");
        let from1 = self.logged.len();
        self.send_action(obj, nx, ny, nz);
        if let Some(p) = self.wait_pred_from(from1, Duration::from_millis(250), |p| {
            decode_html(p).is_some_and(|(o, _)| o == obj)
                || p.first().copied() == Some(0xa6)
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

    fn logout(mut self) {
        let from = self.logged.len();
        self.send(&PacketWriter::new(0x09).finish(false));
        let _ = self.wait_opcode_from(from, 0x7e, Duration::from_secs(5));
    }
}

struct TownSpec {
    name: &'static str,
    gatekeeper: (i32, i32, i32, i32),
    warehouse: (i32, i32, i32, i32),
    freightman: Option<(i32, i32, i32, i32)>,
    blacksmith: (i32, i32, i32, i32),
    symbol_maker: Option<(i32, i32, i32, i32)>,
    pet_manager: Option<(i32, i32, i32, i32)>,
    fisherman: Option<(i32, i32, i32, i32)>,
    newbie_guide: Option<(i32, i32, i32, i32)>,
    olympiad: Option<((i32, i32, i32, i32), (i32, i32, i32, i32))>,
    shops: &'static [(i32, i32, i32, i32)],
}

const TOWNS: &[TownSpec] = &[
    TownSpec {
        name: "TalkingIsland",
        gatekeeper: (7006, -84108, 244604, -3729),
        warehouse: (7005, -81512, 243424, -3720),
        freightman: None,
        blacksmith: (7283, -85026, 242689, -3729),
        symbol_maker: None,
        pet_manager: None,
        fisherman: None,
        newbie_guide: Some((7598, -84081, 243227, -3723)),
        olympiad: None,
        shops: &[
            (7001, -86385, 243267, -3717),
            (7002, -86733, 242918, -3717),
            (7003, -83789, 240799, -3717),
            (7004, -84204, 240403, -3717),
        ],
    },
    TownSpec {
        name: "ElvenVillage",
        gatekeeper: (7146, 46926, 51511, -2977),
        warehouse: (7153, 47780, 49568, -2983),
        freightman: Some((7151, 47868, 50167, -2983)),
        blacksmith: (7363, 44476, 47153, -2984),
        symbol_maker: None,
        pet_manager: None,
        fisherman: None,
        newbie_guide: Some((7599, 45475, 48359, -3060)),
        olympiad: None,
        shops: &[
            (7147, 44667, 46896, -2982),
            (7148, 44683, 46952, -2981),
            (7149, 42700, 50057, -2984),
            (7150, 42766, 50037, -2984),
        ],
    },
    TownSpec {
        name: "DarkElvenVillage",
        gatekeeper: (7134, 9670, 15537, -4574),
        warehouse: (7140, 13464, 17751, -4541),
        freightman: Some((7350, 13763, 17501, -4542)),
        blacksmith: (7307, 10580, 17574, -4554),
        symbol_maker: None,
        pet_manager: None,
        fisherman: None,
        newbie_guide: Some((7600, 12111, 16686, -4582)),
        olympiad: None,
        shops: &[
            (7135, 10761, 17970, -4554),
            (7136, 10823, 18013, -4554),
            (7137, 11951, 15661, -4554),
            (7138, 12009, 15704, -4554),
        ],
    },
    TownSpec {
        name: "OrcVillage",
        gatekeeper: (7576, -45264, -112512, -235),
        warehouse: (7562, -43109, -113770, -221),
        freightman: Some((7563, -43114, -113404, -221)),
        blacksmith: (7564, -43264, -112532, -220),
        symbol_maker: None,
        pet_manager: None,
        fisherman: None,
        newbie_guide: Some((7602, -45032, -113598, -192)),
        olympiad: None,
        shops: &[
            (7558, -44416, -111486, -222),
            (7559, -43926, -111794, -222),
            (7560, -43910, -115518, -194),
            (7561, -43950, -115457, -194),
        ],
    },
    TownSpec {
        name: "DwarvenVillage",
        gatekeeper: (7540, 115072, -178176, -906),
        warehouse: (7522, 114832, -179520, -871),
        freightman: Some((7521, 114716, -180018, -871)),
        blacksmith: (7526, 115315, -182155, -1444),
        symbol_maker: None,
        pet_manager: None,
        fisherman: None,
        newbie_guide: Some((7601, 115632, -177996, -905)),
        olympiad: None,
        shops: &[
            (7516, 115741, -181645, -1344),
            (7517, 116192, -181072, -1344),
            (7518, 115900, -177316, -915),
            (7519, 116268, -177524, -914),
        ],
    },
    TownSpec {
        name: "Gludin",
        gatekeeper: (7320, -80752, 149776, -3044),
        warehouse: (7210, -81857, 153545, -3171),
        freightman: Some((7316, -81966, 153547, -3170)),
        blacksmith: (7317, -83172, 155483, -3174),
        symbol_maker: Some((8046, -81520, 152256, -3120)),
        pet_manager: Some((7731, -84624, 150832, -3129)),
        fisherman: None,
        newbie_guide: None,
        olympiad: None,
        shops: &[
            (7207, -80343, 154897, -3162),
            (7208, -80935, 155526, -3162),
            (7315, -79405, 153963, -3160),
        ],
    },
    TownSpec {
        name: "Gludio",
        gatekeeper: (7256, -12736, 122816, -3114),
        warehouse: (7255, -13132, 124988, -3118),
        freightman: Some((7322, -13049, 124737, -3118)),
        blacksmith: (7298, -15349, 124763, -3113),
        symbol_maker: Some((8047, -14708, 124160, -3112)),
        pet_manager: Some((7827, -13908, 123322, -3116)),
        fisherman: None,
        newbie_guide: None,
        olympiad: None,
        shops: &[
            (7253, -15132, 123282, -3107),
            (7254, -14934, 124468, -3114),
            (7294, -14933, 124540, -3115),
        ],
    },
    TownSpec {
        name: "Dion",
        gatekeeper: (7059, 15631, 142885, -2704),
        warehouse: (7058, 20750, 144432, -3068),
        freightman: Some((7057, 20777, 144971, -3068)),
        blacksmith: (7458, 19737, 143122, -3028),
        symbol_maker: Some((8048, 19505, 146220, -3072)),
        pet_manager: Some((7828, 19296, 142864, -3032)),
        fisherman: None,
        newbie_guide: None,
        olympiad: None,
        shops: &[
            (7060, 17999, 144484, -3046),
            (7062, 19313, 146229, -3069),
            (7063, 19223, 146228, -3069),
        ],
    },
    TownSpec {
        name: "Giran",
        gatekeeper: (7080, 83396, 147904, -3404),
        warehouse: (7086, 80752, 146400, -3533),
        freightman: Some((7079, 17836, 169853, -3494)),
        blacksmith: (7300, 77458, 148169, -3595),
        symbol_maker: Some((8049, 83264, 150176, -3512)),
        pet_manager: Some((7829, 81150, 145840, -3531)),
        fisherman: None,
        newbie_guide: None,
        olympiad: None,
        shops: &[
            (7081, 80518, 147922, -3506),
            (7082, 80518, 147873, -3506),
            (7084, 79747, 146492, -3518),
            (7085, 79801, 146493, -3518),
        ],
    },
    TownSpec {
        name: "Oren",
        gatekeeper: (7177, 82992, 53171, -1492),
        warehouse: (7183, 81777, 55123, -1506),
        freightman: Some((7182, 81318, 54995, -1508)),
        blacksmith: (7678, 83684, 55631, -1509),
        symbol_maker: Some((8052, 80071, 55068, -1544)),
        pet_manager: Some((7830, 81992, 54048, -1494)),
        fisherman: None,
        newbie_guide: None,
        olympiad: None,
        shops: &[
            (7178, 79111, 53657, -1544),
            (7179, 79088, 53597, -1542),
            (7180, 79451, 54973, -1541),
        ],
    },
    TownSpec {
        name: "Hunters",
        gatekeeper: (7233, 117129, 76917, -2689),
        warehouse: (7232, 115271, 76705, -2650),
        freightman: Some((7686, 115435, 76541, -2649)),
        blacksmith: (7688, 117613, 75310, -2648),
        symbol_maker: Some((8051, 116320, 74688, -2584)),
        pet_manager: Some((7831, 117432, 76044, -2716)),
        fisherman: None,
        newbie_guide: None,
        olympiad: None,
        shops: &[
            (7230, 115116, 75923, -2580),
            (7231, 116109, 75022, -2583),
            (7684, 115310, 75447, -2581),
        ],
    },
    TownSpec {
        name: "Aden",
        gatekeeper: (7848, 146737, 25807, -2013),
        warehouse: (7844, 148155, 26254, -2192),
        freightman: Some((7843, 148859, 27258, -2192)),
        blacksmith: (7846, 150608, 28510, -2247),
        symbol_maker: Some((8053, 149044, 29160, -2256)),
        pet_manager: Some((7869, 145168, 30432, -2461)),
        fisherman: None,
        newbie_guide: None,
        olympiad: None,
        shops: &[
            (7837, 146787, 26255, -2189),
            (7838, 146046, 27293, -2189),
            (7841, 148860, 27959, -2253),
            (7842, 148142, 28986, -2253),
        ],
    },
    TownSpec {
        name: "Heine",
        gatekeeper: (7899, 111386, 219413, -3544),
        warehouse: (7896, 109625, 220238, -3512),
        freightman: Some((7895, 109623, 220091, -3512)),
        blacksmith: (7898, 107763, 218725, -3656),
        symbol_maker: Some((8050, 107253, 217252, -3592)),
        pet_manager: None,
        fisherman: None,
        newbie_guide: None,
        olympiad: None,
        shops: &[
            (7890, 115799, 217684, -3576),
            (7891, 115957, 217807, -3584),
            (7892, 107082, 216673, -3592),
            (7893, 107141, 216674, -3592),
        ],
    },
    TownSpec {
        name: "Goddard",
        gatekeeper: (8275, 147966, -55228, -2728),
        warehouse: (8267, 146440, -57500, -2968),
        freightman: Some((8270, 146172, -57380, -2968)),
        blacksmith: (8271, 146396, -58696, -2968),
        symbol_maker: Some((8264, 149008, -57696, -2968)),
        pet_manager: Some((8265, 148928, -58400, -2976)),
        fisherman: Some((8579, 149278, -57653, -2968)),
        newbie_guide: None,
        olympiad: Some(((8688, 147472, -55232, -2728), (8690, 147408, -55232, -2728))),
        shops: &[
            (8256, 148832, -58960, -2968),
            (8273, 146648, -58712, -2976),
            (8274, 146688, -59008, -2976),
            (8284, 147840, -53872, -2728),
        ],
    },
    TownSpec {
        name: "Rune",
        gatekeeper: (8320, 43824, -47664, -792),
        warehouse: (8311, 43556, -48592, -792),
        freightman: Some((8315, 43556, -48640, -792)),
        blacksmith: (8316, 45072, -48784, -792),
        symbol_maker: Some((8308, 44976, -47440, -792)),
        pet_manager: Some((8309, 43456, -49520, -792)),
        fisherman: Some((8578, 44216, -48880, -792)),
        newbie_guide: None,
        olympiad: Some(((8688, 36048, -48208, -1096), (8690, 36048, -48268, -1096))),
        shops: &[],
    },
];

#[test]
fn town_services_all_14_towns_dialogs_and_shops_e2e() {
    let dir = TempDirGuard::new("all_towns");
    let db_path = dir.path.join("world.sqlite");
    let srv = ServerGuard::spawn("all_towns", &dir, db_path, BASE_GAME_INI);
    let mut c = LiveClient::login_direct(srv.game_port, "headless_1", "TownHero1", 0, 0);
    c.admin_set_level(45);
    c.admin_give_adena(200_000);
    c.admin_give_item(SABER_ID, 1);

    let mut checked_buy_items = 0usize;
    let mut checked_shops = 0usize;

    for town in TOWNS {
        let tname = town.name;

        let (gk_id, gx, gy, gz) = town.gatekeeper;
        let (_, gk_html) = c.talk_npc_at(gk_id, gx, gy, gz);
        assert!(
            gk_html.contains("gatekeeper-teleport"),
            "{tname} GK {gk_id} missing gatekeeper-teleport link: {gk_html}"
        );
        let from_sub = c.logged.len();
        c.send_bypass("gatekeeper-teleport");
        let sub_pkt = c
            .wait_opcode_from(from_sub, 0x0f, IO_TIMEOUT)
            .unwrap_or_else(|| panic!("{tname} GK {gk_id} submenu missing 0x0f"));
        let (_, sub_html) = decode_html(&sub_pkt).expect("decode gk submenu");
        assert!(
            sub_html.contains("gatekeeper-teleport "),
            "{tname} GK {gk_id} submenu has no destinations: {sub_html}"
        );

        let (wh_id, wx, wy, wz) = town.warehouse;
        let (_, wh_html) = c.talk_npc_at(wh_id, wx, wy, wz);
        assert!(
            wh_html.contains("warehouse deposit") && wh_html.contains("warehouse withdraw"),
            "{tname} WH {wh_id} missing deposit/withdraw links: {wh_html}"
        );
        let from_wh = c.logged.len();
        c.send_bypass("warehouse deposit");
        let wh_pkt = c
            .wait_opcode_from(from_wh, 0x41, IO_TIMEOUT)
            .unwrap_or_else(|| panic!("{tname} WH {wh_id} deposit list missing 0x41"));
        let (wh_type, _, _) = decode_wh_list(&wh_pkt, 0x41).expect("decode 0x41");
        assert_eq!(wh_type, 1, "{tname} WH {wh_id} expected personal wh_type=1");

        if let Some((fr_id, fx, fy, fz)) = town.freightman {
            let (_, fr_html) = c.talk_npc_at(fr_id, fx, fy, fz);
            assert!(
                fr_html.contains("freight-deposit") && fr_html.contains("freight-withdraw"),
                "{tname} Freightman {fr_id} missing freight links: {fr_html}"
            );
        }

        let (bs_id, bx, by, bz) = town.blacksmith;
        let (_, bs_html) = c.talk_npc_at(bs_id, bx, by, bz);
        let dual_link = format!("multisell {bs_id}");
        assert!(
            bs_html.contains(&dual_link) && bs_html.contains("multisell 1001"),
            "{tname} BS {bs_id} missing dual/1001 links: {bs_html}"
        );
        let from_ms1 = c.logged.len();
        c.send_bypass(&dual_link);
        let ms1_pkt = c
            .wait_pred_from(from_ms1, IO_TIMEOUT, |p| {
                decode_multisell_list(p).is_some_and(|(lid, _)| lid == bs_id)
            })
            .unwrap_or_else(|| panic!("{tname} BS {bs_id} dual multisell missing 0xd0"));
        let (lid1, entries1) = decode_multisell_list(&ms1_pkt).expect("decode 0xd0");
        assert_eq!(lid1, bs_id, "{tname} BS dual list_id mismatch");
        assert!(!entries1.is_empty(), "{tname} BS dual list empty");

        let from_ms2 = c.logged.len();
        c.send_bypass("multisell 1001");
        let ms2_pkt = c
            .wait_pred_from(from_ms2, IO_TIMEOUT, |p| {
                decode_multisell_list(p).is_some_and(|(lid, _)| lid == 1001)
            })
            .unwrap_or_else(|| panic!("{tname} BS {bs_id} list 1001 missing 0xd0"));
        let (lid2, entries2) = decode_multisell_list(&ms2_pkt).expect("decode 1001");
        assert_eq!(lid2, 1001, "{tname} BS exchange list_id mismatch");
        assert!(!entries2.is_empty(), "{tname} BS exchange list empty");

        if let Some((sym_id, sx, sy, sz)) = town.symbol_maker {
            let (_, sym_html) = c.talk_npc_at(sym_id, sx, sy, sz);
            assert!(
                sym_html.contains("bypass -h henna") && sym_html.contains("henna-remove"),
                "{tname} Symbol Maker {sym_id} missing henna links: {sym_html}"
            );
            let from_he = c.logged.len();
            c.send_bypass("henna");
            let he_pkt = c
                .wait_opcode_from(from_he, 0xe2, IO_TIMEOUT)
                .unwrap_or_else(|| panic!("{tname} Symbol Maker {sym_id} missing 0xe2"));
            assert_eq!(he_pkt.first().copied(), Some(0xe2));
        }

        if let Some((pm_id, px, py, pz)) = town.pet_manager {
            let (_, pm_html) = c.talk_npc_at(pm_id, px, py, pz);
            assert!(
                pm_html.contains("buy-shop npc"),
                "{tname} Pet Manager {pm_id} missing buy-shop: {pm_html}"
            );
            let from_pm = c.logged.len();
            c.send_bypass("buy-shop npc");
            let pm_pkt = c
                .wait_opcode_from(from_pm, 0x11, IO_TIMEOUT)
                .unwrap_or_else(|| panic!("{tname} Pet Manager {pm_id} missing 0x11"));
            let (_, pm_items) = decode_purchase_list(&pm_pkt).expect("decode pet shop 0x11");
            assert!(!pm_items.is_empty(), "{tname} Pet Manager {pm_id} shop empty");
            for (item_id, price) in pm_items {
                assert!(
                    price > 0,
                    "{tname} Pet Manager {pm_id} item {item_id} non-positive price {price}"
                );
                checked_buy_items += 1;
            }
            checked_shops += 1;
        }

        if let Some((fm_id, fx, fy, fz)) = town.fisherman {
            let (_, fm_html) = c.talk_npc_at(fm_id, fx, fy, fz);
            assert!(
                fm_html.contains("fisherman") && fm_html.contains("buy-shop"),
                "{tname} Fisherman {fm_id} missing links: {fm_html}"
            );
            let from_fm = c.logged.len();
            c.send_bypass("buy-shop npc");
            let fm_pkt = c
                .wait_opcode_from(from_fm, 0x11, IO_TIMEOUT)
                .unwrap_or_else(|| panic!("{tname} Fisherman {fm_id} missing 0x11"));
            let (_, fm_items) = decode_purchase_list(&fm_pkt).expect("decode fish shop 0x11");
            assert!(!fm_items.is_empty(), "{tname} Fisherman {fm_id} shop empty");
            for (item_id, price) in fm_items {
                assert!(
                    price > 0,
                    "{tname} Fisherman {fm_id} item {item_id} non-positive price {price}"
                );
                checked_buy_items += 1;
            }
            checked_shops += 1;
        }

        if let Some((ng_id, nx, ny, nz)) = town.newbie_guide {
            let (_, ng_html) = c.talk_npc_at(ng_id, nx, ny, nz);
            assert!(
                ng_html.contains("newbie_buff windwalk")
                    && ng_html.contains("newbie_buff shield")
                    && ng_html.contains("newbie_buff haste")
                    && ng_html.contains("newbie_buff heal"),
                "{tname} Newbie Guide {ng_id} missing newbie_buff links: {ng_html}"
            );
        }

        if let Some(((om_id, ox, oy, oz), (mh_id, mx, my, mz))) = town.olympiad {
            let (_, om_html) = c.talk_npc_at(om_id, ox, oy, oz);
            assert!(
                om_html.to_ascii_lowercase().contains("olympiad"),
                "{tname} Olympiad Manager {om_id} unexpected html: {om_html}"
            );
            let (_, mh_html) = c.talk_npc_at(mh_id, mx, my, mz);
            assert!(
                mh_html.to_ascii_lowercase().contains("hero"),
                "{tname} Monument of Heroes {mh_id} unexpected html: {mh_html}"
            );
        }

        for &(sh_id, sx, sy, sz) in town.shops {
            let (_, sh_html) = c.talk_npc_at(sh_id, sx, sy, sz);
            assert!(
                sh_html.contains("buy-shop"),
                "{tname} Shop {sh_id} missing buy-shop link: {sh_html}"
            );
            let from_buy = c.logged.len();
            c.send_bypass("buy-shop npc");
            let buy_pkt = c
                .wait_opcode_from(from_buy, 0x11, IO_TIMEOUT)
                .unwrap_or_else(|| panic!("{tname} Shop {sh_id} missing PurchaseList 0x11"));
            let (_, buy_items) = decode_purchase_list(&buy_pkt).expect("decode 0x11");
            assert!(!buy_items.is_empty(), "{tname} Shop {sh_id} empty buy list");
            let mut buy_map: HashMap<i32, i32> = HashMap::new();
            for (item_id, price) in buy_items {
                assert!(
                    price >= 0,
                    "{tname} Shop {sh_id} item {item_id} negative buy price {price}"
                );
                buy_map.insert(item_id, price);
                checked_buy_items += 1;
            }
            let from_sell = c.logged.len();
            c.send_bypass("sell-shop");
            let sell_pkt = c
                .wait_opcode_from(from_sell, 0x10, IO_TIMEOUT)
                .unwrap_or_else(|| panic!("{tname} Shop {sh_id} missing SellList 0x10"));
            let sell_items = decode_sell_list(&sell_pkt).expect("decode 0x10");
            assert!(!sell_items.is_empty(), "{tname} Shop {sh_id} sell list empty with Saber");
            for (_, self_id, _, sell_price) in sell_items {
                assert!(
                    sell_price >= 0,
                    "{tname} Shop {sh_id} item {self_id} negative sell price {sell_price}"
                );
                if let Some(&buy_price) = buy_map.get(&self_id) {
                    assert!(
                        sell_price <= buy_price,
                        "{tname} Shop {sh_id} ARBITRAGE on item {self_id}: sell={sell_price} > buy={buy_price}"
                    );
                }
            }
            checked_shops += 1;
        }
    }

    for &(lux_id, lx, ly, lz) in &[(7097, 79599, 145522, -3494), (7098, 79599, 145457, -3494)] {
        let (_, html) = c.talk_npc_at(lux_id, lx, ly, lz);
        let ms_link = format!("multisell {lux_id}");
        assert!(html.contains(&ms_link), "Luxury {lux_id} missing {ms_link}");
        let from_lux = c.logged.len();
        c.send_bypass(&ms_link);
        let pkt = c
            .wait_opcode_from(from_lux, 0xd0, IO_TIMEOUT)
            .expect("luxury multisell 0xd0");
        let (lid, entries) = decode_multisell_list(&pkt).expect("decode luxury 0xd0");
        assert_eq!(lid, lux_id);
        assert!(!entries.is_empty());
    }

    assert!(checked_shops >= 50, "expected >= 50 shops swept, got {checked_shops}");
    assert!(
        checked_buy_items >= 500,
        "expected >= 500 buy-list entries audited, got {checked_buy_items}"
    );
    c.logout();
}

#[test]
fn town_services_gatekeeper_newbie_buff_and_karma_e2e() {
    let dir = TempDirGuard::new("gk_newbie_karma");
    let db_path = dir.path.join("world.sqlite");
    let srv = ServerGuard::spawn("gk_nb_1", &dir, db_path.clone(), BASE_GAME_INI);
    let mut c = LiveClient::login_direct(srv.game_port, "headless_1", "TownHero1", 0, 0);

    // 1. Newbie Guide (Talking Island 7598) live newbie_buff positive + negative controls.
    c.admin_set_level(10);
    let _ = c.talk_npc_at(7598, -84081, 243227, -3723);
    let base_ui = c.latest_user_info();

    let from_ww = c.logged.len();
    c.send_bypass("newbie_buff windwalk");
    let ww_abn = c
        .wait_opcode_from(from_ww, 0x7f, IO_TIMEOUT)
        .expect("AbnormalStatusUpdate (0x7f) for Wind Walk");
    let ww_ids = decode_abnormal_skill_ids(&ww_abn).expect("decode 0x7f");
    assert!(ww_ids.contains(&1204), "expected Wind Walk 1204 in 0x7f, got {ww_ids:?}");
    let ww_ui = c
        .wait_opcode_from(from_ww, 0x04, IO_TIMEOUT)
        .and_then(|p| decode_user_info(&p))
        .expect("UserInfo after Wind Walk");
    let base_eff_spd = f64::from(base_ui.run_spd) * base_ui.move_mult;
    let ww_eff_spd = f64::from(ww_ui.run_spd) * ww_ui.move_mult;
    assert!(
        ww_eff_spd > base_eff_spd + 20.0,
        "Wind Walk must boost effective run_spd ({base_eff_spd:.1} -> {ww_eff_spd:.1}, mult {} -> {})",
        base_ui.move_mult,
        ww_ui.move_mult
    );

    let from_sh = c.logged.len();
    c.send_bypass("newbie_buff shield");
    let sh_abn = c.wait_opcode_from(from_sh, 0x7f, IO_TIMEOUT).expect("0x7f Shield");
    assert!(decode_abnormal_skill_ids(&sh_abn).expect("0x7f").contains(&1040));
    let sh_ui = c
        .wait_opcode_from(from_sh, 0x04, IO_TIMEOUT)
        .and_then(|p| decode_user_info(&p))
        .expect("UserInfo after Shield");
    assert!(
        sh_ui.p_def > ww_ui.p_def,
        "Shield must boost p_def ({} -> {})",
        ww_ui.p_def,
        sh_ui.p_def
    );

    // Negative: invalid subcommand while standing next to Newbie Guide 7598.
    let from_bad_nb = c.logged.len();
    c.send_bypass("newbie_buff invalidbuff");
    assert!(
        c.wait_opcode_from(from_bad_nb, 0x25, IO_TIMEOUT).is_some(),
        "invalid newbie_buff subcommand must return ActionFailed (0x25)"
    );

    // Negative: walk >250u away via send_move_to (keeping active_npc_talk on 7598!)
    // so has_nearby_talk_npc is genuinely exercised (NOT active_npc_talk == None).
    let from_mv_nb = c.logged.len();
    c.send_move_to(-84550, 243227, -3723, -84081, 243227, -3723);
    let _ = c.wait_opcode_from(from_mv_nb, 0x01, IO_TIMEOUT).expect("MoveToLocation 0x01 from 7598");
    c.pump(Duration::from_millis(4200));
    let from_val_nb = c.logged.len();
    c.send_validate_position(0, 0, 0, 0);
    let val_pkt = c
        .wait_opcode_from(from_val_nb, 0x61, IO_TIMEOUT)
        .and_then(|p| decode_validate_loc(&p))
        .expect("ValidateLocation 0x61");
    assert!(
        dist_2d(val_pkt.0, val_pkt.1, -84081, 243227) > 280.0,
        "expected player >280u from 7598, got ({},{})",
        val_pkt.0,
        val_pkt.1
    );
    let from_far_nb = c.logged.len();
    c.send_bypass("newbie_buff haste");
    c.pump(Duration::from_millis(200));
    assert!(
        c.logged[from_far_nb..].iter().any(|p| p.first().copied() == Some(0x25)),
        "out-of-range newbie_buff must return ActionFailed (0x25)"
    );
    assert!(
        !c.logged[from_far_nb..].iter().any(|p| p.first().copied() == Some(0x7f)),
        "out-of-range newbie_buff must not emit AbnormalStatusUpdate (0x7f)"
    );
    assert!(
        !db_char_effects_json(&db_path, "TownHero1").contains("1086"),
        "out-of-range newbie_buff must not apply Haste 1086"
    );

    // Positive: re-talk to 7598 and apply Haste.
    let _ = c.talk_npc_at(7598, -84081, 243227, -3723);
    let from_ha = c.logged.len();
    c.send_bypass("newbie_buff haste");
    let ha_abn = c.wait_opcode_from(from_ha, 0x7f, IO_TIMEOUT).expect("0x7f Haste");
    assert!(decode_abnormal_skill_ids(&ha_abn).expect("0x7f").contains(&1086));
    let ha_ui = c
        .wait_opcode_from(from_ha, 0x04, IO_TIMEOUT)
        .and_then(|p| decode_user_info(&p))
        .expect("UserInfo after Haste");
    assert!(
        ha_ui.atk_spd > sh_ui.atk_spd,
        "Haste must boost atk_spd ({} -> {})",
        sh_ui.atk_spd,
        ha_ui.atk_spd
    );

    let eff_json = db_char_effects_json(&db_path, "TownHero1");
    assert!(
        eff_json.contains("1204") && eff_json.contains("1040") && eff_json.contains("1086"),
        "newbie buffs must persist in SQLite effects: {eff_json}"
    );

    // Non-vacuous heal test: lower BOTH HP (live Ctrl+Attack hit from TownVictim2 outside peace zone)
    // and MP (live active skill cast via 0x2f) before invoking newbie_buff heal!
    let mut attacker = LiveClient::login_direct(srv.game_port, "headless_2", "TownVictim2", 0, 0);
    attacker.admin_set_level(20);
    let duel_spot = (90_000, 147_900, -3_450);
    c.admin_teleport(duel_spot.0, duel_spot.1, duel_spot.2);
    attacker.admin_teleport(duel_spot.0 + 30, duel_spot.1, duel_spot.2);
    let hero_id = c.actor_id;
    let att_id = attacker.actor_id;

    // 1) Burn TownHero1 MP using its real active starter skill (if present).
    let from_tsel = c.logged.len();
    c.send_action(att_id, duel_spot.0 + 30, duel_spot.1, duel_spot.2);
    let _ = c.wait_opcode_from(from_tsel, 0xa6, IO_TIMEOUT);
    let active_skill = db_first_active_skill_id(&db_path, "TownHero1");
    if let Some(sk_id) = active_skill {
        c.send_skill_use(sk_id, 1, 0);
        c.pump(Duration::from_millis(900));
    }

    // 2) Have TownVictim2 hit TownHero1 with live Ctrl+Attack until wire StatusUpdate (0x0e)
    // confirms HP dropped materially below max_hp (combat updates hot_world + 0x0e, not SQLite per hit).
    let from_dmg = c.logged.len();
    let from_asel = attacker.logged.len();
    attacker.send_action(hero_id, duel_spot.0, duel_spot.1, duel_spot.2);
    let _ = attacker.wait_opcode_from(from_asel, 0xa6, IO_TIMEOUT);
    let hp_deadline = Instant::now() + Duration::from_secs(35);
    let mut last_hit = Instant::now() - Duration::from_secs(2);
    let mut damaged = false;
    let mut last_wire_vitals = None;
    while Instant::now() < hp_deadline {
        if last_hit.elapsed() >= Duration::from_millis(1200) {
            attacker.send_attack(hero_id, duel_spot.0, duel_spot.1, duel_spot.2);
            last_hit = Instant::now();
        }
        c.pump(Duration::from_millis(150));
        attacker.pump(Duration::from_millis(80));
        if let Some((cur_hp, max_hp)) = c.logged[from_dmg..]
            .iter()
            .rev()
            .find_map(|p| decode_status_update_hp(p, hero_id))
        {
            last_wire_vitals = Some((cur_hp, max_hp));
            if cur_hp > 0 && max_hp > 30 && cur_hp < max_hp - 30 {
                damaged = true;
                break;
            }
        }
    }
    assert!(
        damaged,
        "live Ctrl+Attack must reduce TownHero1 HP below max_hp before heal test (active_skill={active_skill:?}, last_wire={last_wire_vitals:?})"
    );
    attacker.logout();
    // Relog TownHero1 so session disconnect persists the live reduced hot_world vitals to SQLite,
    // ensuring deleting either set_vitals OR record_vitals in newbie_buff heal fails the test.
    c.logout();
    c = LiveClient::login_direct(srv.game_port, "headless_1", "TownHero1", 0, 0);

    // Teleport back to Newbie Guide 7598 and assert strictly reduced HP (and MP if active skill existed).
    let _ = c.talk_npc_at(7598, -84081, 243227, -3723);
    let (pre_hp, pre_max_hp, pre_mp, pre_max_mp) = db_char_vitals(&db_path, "TownHero1");
    assert!(
        pre_hp < pre_max_hp - 1.0,
        "pre-heal SQLite HP must be below max_hp ({pre_hp} / {pre_max_hp})"
    );
    if active_skill.is_some() {
        assert!(
            pre_mp < pre_max_mp - 0.5,
            "pre-heal SQLite MP must be below max_mp after skill cast ({pre_mp} / {pre_max_mp})"
        );
    }

    let from_heal = c.logged.len();
    c.send_bypass("newbie_buff heal");
    let heal_ui = c
        .wait_opcode_from(from_heal, 0x04, IO_TIMEOUT)
        .and_then(|p| decode_user_info(&p))
        .expect("UserInfo after newbie_buff heal");
    assert_eq!(heal_ui.hp, heal_ui.max_hp, "heal must restore full HP on wire");
    assert_eq!(heal_ui.mp, heal_ui.max_mp, "heal must restore full MP on wire");
    assert!(
        f64::from(heal_ui.hp) > pre_hp,
        "heal must strictly increase HP ({pre_hp} -> {})",
        heal_ui.hp
    );
    let (post_hp, _, post_mp, _) = db_char_vitals(&db_path, "TownHero1");
    assert!(
        post_hp > pre_hp && (post_hp - f64::from(heal_ui.max_hp)).abs() <= 2.0,
        "heal must persist full HP in SQLite ({pre_hp} -> {post_hp}, max={})",
        heal_ui.max_hp
    );
    if active_skill.is_some() {
        assert!(
            post_mp > pre_mp && (post_mp - f64::from(heal_ui.max_mp)).abs() <= 2.0,
            "heal must persist full MP in SQLite ({pre_mp} -> {post_mp}, max={})",
            heal_ui.max_mp
        );
    }

    // 2. Gatekeeper authentic C4 paid teleport at Lv 10 (C4 charges at ALL levels).
    let mut poor = LiveClient::login_direct(srv.game_port, "headless_4", "TownPoor4", 0, 0);
    let _ = poor.talk_npc_at(7080, 83396, 147904, -3404);
    poor.pump(Duration::from_millis(120));
    let from_poor = poor.logged.len();
    poor.send_bypass("gatekeeper-teleport 25");
    poor.pump(Duration::from_millis(250));
    assert!(
        !poor.logged[from_poor..].iter().any(|p| p.first().copied() == Some(0x28)),
        "0-adena player must not teleport"
    );
    assert!(
        poor.logged[from_poor..].iter().any(|p| p.first().copied() == Some(0x25)),
        "0-adena teleport must emit ActionFailed (0x25)"
    );
    assert_eq!(db_item_amount(&db_path, "TownPoor4", ADENA_ID), 0);
    poor.logout();

    c.admin_give_adena(100_000);
    let ad0 = db_item_amount(&db_path, "TownHero1", ADENA_ID);
    let _ = c.talk_npc_at(7080, 83396, 147904, -3404);
    let aid = c.actor_id;
    let from_tp10 = c.logged.len();
    c.send_bypass("gatekeeper-teleport 25");
    let tp10 = c
        .wait_pred_from(from_tp10, IO_TIMEOUT, |p| {
            decode_teleport(p).is_some_and(|(t, _, _, _)| t == aid)
        })
        .and_then(|p| decode_teleport(&p))
        .expect("Lv10 Clarissa teleport 0x28");
    c.complete_teleport_appear();
    assert!(
        dist_2d(tp10.1, tp10.2, 15670, 142983) <= 200.0,
        "Clarissa dest 25 should land in Dion, got ({},{})",
        tp10.1,
        tp10.2
    );
    let ad1 = db_item_amount(&db_path, "TownHero1", ADENA_ID);
    assert_eq!(
        ad1,
        ad0 - 8_100,
        "C4 Lv10 teleport must charge 8100 Adena ({ad0} -> {ad1})"
    );

    // 3. Newbie Guide negative: Lv 26 refused.
    c.admin_set_level(26);
    let _ = c.talk_npc_at(7598, -84081, 243227, -3723);
    let from_hi = c.logged.len();
    c.send_bypass("newbie_buff windwalk");
    assert!(
        c.wait_opcode_from(from_hi, 0x25, IO_TIMEOUT).is_some(),
        "Lv26 must be refused newbie_buff"
    );

    // 4. Free route (0 Adena) at Tiramisa 7429 + synthetic Tatiana 8275 + forged/range guards.
    let _ = c.talk_npc_at(7429, 49328, 248416, -5952);
    let ad_free0 = db_item_amount(&db_path, "TownHero1", ADENA_ID);
    let from_free = c.logged.len();
    c.send_bypass("gatekeeper-teleport 1003");
    let tp_free = c
        .wait_pred_from(from_free, IO_TIMEOUT, |p| {
            decode_teleport(p).is_some_and(|(t, _, _, _)| t == aid)
        })
        .expect("free Elven Ruins exit 0x28");
    c.complete_teleport_appear();
    let (_, fx, fy, _) = decode_teleport(&tp_free).expect("decode free tp");
    assert!(dist_2d(fx, fy, -113329, 235327) <= 300.0);
    assert_eq!(db_item_amount(&db_path, "TownHero1", ADENA_ID), ad_free0);

    let (_, tat_html) = c.talk_npc_at(8275, 147966, -55228, -2728);
    assert!(
        !tat_html.contains("noblesse-list"),
        "non-noble must not see noblesse-list option"
    );
    let from_nn = c.logged.len();
    c.send_bypass("gatekeeper-teleport noblesse-list");
    assert!(c.wait_opcode_from(from_nn, 0x25, IO_TIMEOUT).is_some());
    let from_forged = c.logged.len();
    c.send_bypass("gatekeeper-teleport 999999");
    assert!(c.wait_opcode_from(from_forged, 0x25, IO_TIMEOUT).is_some());

    let ad_tat0 = db_item_amount(&db_path, "TownHero1", ADENA_ID);
    let from_tat = c.logged.len();
    c.send_bypass("gatekeeper-teleport 132");
    let tp_tat = c
        .wait_pred_from(from_tat, IO_TIMEOUT, |p| {
            decode_teleport(p).is_some_and(|(t, _, _, _)| t == aid)
        })
        .and_then(|p| decode_teleport(&p))
        .expect("Tatiana -> Aden 0x28");
    c.complete_teleport_appear();
    assert!(dist_2d(tp_tat.1, tp_tat.2, 146783, 25808) <= 300.0);
    assert!(db_item_amount(&db_path, "TownHero1", ADENA_ID) < ad_tat0);

    let _ = c.talk_npc_at(7080, 83396, 147904, -3404);
    let from_mv = c.logged.len();
    c.send_move_to(83850, 147904, -3404, 83396, 147904, -3404);
    let _ = c.wait_opcode_from(from_mv, 0x01, IO_TIMEOUT).expect("MoveToLocation 0x01");
    c.pump(Duration::from_millis(4200));
    let ad_far0 = db_item_amount(&db_path, "TownHero1", ADENA_ID);
    let from_far = c.logged.len();
    c.send_bypass("gatekeeper-teleport 25");
    c.pump(Duration::from_millis(250));
    assert!(!c.logged[from_far..].iter().any(|p| p.first().copied() == Some(0x28)));
    assert!(c.logged[from_far..].iter().any(|p| p.first().copied() == Some(0x25)));
    assert_eq!(db_item_amount(&db_path, "TownHero1", ADENA_ID), ad_far0);

    // 5. Noblesse Gate Pass teleport (positive + missing-pass negative).
    c.admin_set_level(76);
    c.admin_change_class(1);
    c.admin_change_class(2);
    c.admin_change_class(88);
    c.admin_grant_noblesse();
    let (_, nb_menu) = c.talk_npc_at(7059, 15631, 142885, -2704);
    assert!(
        nb_menu.contains("noblesse-list"),
        "Noblesse must see noblesse-list option: {nb_menu}"
    );
    let from_nbl = c.logged.len();
    c.send_bypass("gatekeeper-teleport noblesse-list");
    let nbl_pkt = c.wait_opcode_from(from_nbl, 0x0f, IO_TIMEOUT).expect("noblesse-list HTML");
    let (_, nbl_html) = decode_html(&nbl_pkt).expect("decode noblesse list");
    assert!(nbl_html.contains("noble-1"), "expected noble-1 option: {nbl_html}");

    let from_nopass = c.logged.len();
    c.send_bypass("gatekeeper-teleport noble-1");
    c.pump(Duration::from_millis(250));
    assert!(!c.logged[from_nopass..].iter().any(|p| p.first().copied() == Some(0x28)));
    assert!(c.logged[from_nopass..].iter().any(|p| p.first().copied() == Some(0x25)));

    c.admin_give_item(NOBLESSE_GATE_PASS_ID, 2);
    let _ = c.talk_npc_at(7059, 15631, 142885, -2704);
    let from_pass = c.logged.len();
    c.send_bypass("gatekeeper-teleport noble-1");
    let tp_nb = c
        .wait_pred_from(from_pass, IO_TIMEOUT, |p| {
            decode_teleport(p).is_some_and(|(t, _, _, _)| t == aid)
        })
        .and_then(|p| decode_teleport(&p))
        .expect("noble-1 teleport 0x28");
    c.complete_teleport_appear();
    assert!(dist_2d(tp_nb.1, tp_nb.2, 83400, 147943) <= 300.0);
    assert_eq!(db_item_amount(&db_path, "TownHero1", NOBLESSE_GATE_PASS_ID), 1);

    // Equip TownHero1 (Duelist 88, 3 henna slots) with full funds + 10 DYE_STR4_CON4
    // BEFORE going chaotic so the karma refusal test for 0xbc cannot pass vacuously
    // via InsufficientAdena or MissingDye in validate_henna_equip.
    c.admin_give_adena(1_000_000);
    c.admin_shop_buy("tattoo-dyes", DYE_STR4_CON4, 10);
    assert_eq!(db_item_amount(&db_path, "TownHero1", DYE_STR4_CON4), 10);

    // 6. Live PK karma > 0 (zero SQLite seeding) refuses GK, Shop, WH, BS, Symbol Maker (+ Floran bypass regression).
    let mut victim = LiveClient::login_direct(srv.game_port, "headless_2", "TownVictim2", 0, 0);
    let spot = (90_000, 147_900, -3_450);
    c.admin_teleport(spot.0, spot.1, spot.2);
    victim.admin_teleport(spot.0 + 30, spot.1, spot.2);
    let vid = victim.actor_id;
    let from_sel = c.logged.len();
    c.send_action(vid, spot.0 + 30, spot.1, spot.2);
    let _ = c.wait_opcode_from(from_sel, 0xa6, IO_TIMEOUT);
    let v_from = victim.logged.len();
    let mut last_atk = Instant::now() - Duration::from_secs(2);
    let pk_deadline = Instant::now() + Duration::from_secs(25);
    let mut killed = false;
    while Instant::now() < pk_deadline {
        if last_atk.elapsed() >= Duration::from_millis(1500) {
            c.send_attack(vid, spot.0 + 30, spot.1, spot.2);
            last_atk = Instant::now();
        }
        c.pump(Duration::from_millis(150));
        victim.pump(Duration::from_millis(80));
        if victim.logged[v_from..]
            .iter()
            .any(|p| p.first().copied() == Some(0x06))
        {
            killed = true;
            break;
        }
    }
    assert!(killed, "live PK kill failed to kill TownVictim2");
    victim.logout();
    let (_, _, _, karma) = db_char_loc_karma(&db_path, "TownHero1");
    assert!(karma > 0, "expected karma > 0 after live PK kill, got {karma}");

    let ad_k0 = db_item_amount(&db_path, "TownHero1", ADENA_ID);
    let _ = c.talk_npc_at(7080, 83396, 147904, -3404);
    let from_kgk = c.logged.len();
    c.send_bypass("gatekeeper-teleport 25");
    c.pump(Duration::from_millis(250));
    assert!(!c.logged[from_kgk..].iter().any(|p| p.first().copied() == Some(0x28)));
    assert!(c.logged[from_kgk..].iter().any(|p| p.first().copied() == Some(0x25)));
    assert_eq!(db_item_amount(&db_path, "TownHero1", ADENA_ID), ad_k0);

    let _ = c.talk_npc_at(7081, 80518, 147922, -3506);
    let from_ksh = c.logged.len();
    c.send_bypass("buy-shop npc");
    assert!(c.wait_opcode_from(from_ksh, 0x25, IO_TIMEOUT).is_some());
    assert!(!c.logged[from_ksh..].iter().any(|p| p.first().copied() == Some(0x11)));

    let _ = c.talk_npc_at(7086, 80752, 146400, -3533);
    let from_kwh = c.logged.len();
    c.send_bypass("warehouse deposit");
    assert!(c.wait_opcode_from(from_kwh, 0x25, IO_TIMEOUT).is_some());
    assert!(!c.logged[from_kwh..].iter().any(|p| p.first().copied() == Some(0x41)));

    let _ = c.talk_npc_at(7300, 77458, 148169, -3595);
    let from_kbs = c.logged.len();
    c.send_bypass("multisell 7300");
    assert!(c.wait_opcode_from(from_kbs, 0x25, IO_TIMEOUT).is_some());
    assert!(!c.logged[from_kbs..].iter().any(|p| p.first().copied() == Some(0xd0)));

    let _ = c.talk_npc_at(8049, 83264, 150176, -3512);
    let from_ksym = c.logged.len();
    c.send_bypass("henna");
    assert!(c.wait_opcode_from(from_ksym, 0x25, IO_TIMEOUT).is_some());
    assert!(!c.logged[from_ksym..].iter().any(|p| p.first().copied() == Some(0xe2)));
    assert!(
        c.logged[from_ksym..].iter().filter_map(|p| decode_speak_text(p)).any(|m| m.contains("not welcome")),
        "Symbol Maker henna bypass must emit karma refusal speak"
    );

    let from_kbc = c.logged.len();
    let mut he_pkt = Vec::with_capacity(5);
    he_pkt.push(0xbc);
    he_pkt.extend_from_slice(&SYMBOL_STR4_CON4.to_le_bytes());
    c.send(&he_pkt);
    assert!(c.wait_opcode_from(from_kbc, 0x25, IO_TIMEOUT).is_some());
    assert!(!c.logged[from_kbc..].iter().any(|p| p.first().copied() == Some(0xe4)));
    assert!(
        c.logged[from_kbc..].iter().filter_map(|p| decode_speak_text(p)).any(|m| m.contains("not welcome")),
        "Symbol Maker 0xbc must emit karma refusal speak (not validation error)"
    );
    assert_eq!(db_item_amount(&db_path, "TownHero1", DYE_STR4_CON4), 10);
    assert_eq!(db_item_amount(&db_path, "TownHero1", ADENA_ID), ad_k0);
    assert!(db_char_hennas(&db_path, "TownHero1").is_empty());

    // Regression: chaotic player talking to Floran sanctuary NPC (Pano 7078) must NOT bypass
    // Symbol Maker karma refusal via Floran exemption!
    let _ = c.talk_npc_at(7078, 16970, 170391, -3496);
    let from_fl_h = c.logged.len();
    c.send_bypass("henna");
    assert!(c.wait_opcode_from(from_fl_h, 0x25, IO_TIMEOUT).is_some());
    assert!(!c.logged[from_fl_h..].iter().any(|p| p.first().copied() == Some(0xe2)));
    assert!(
        c.logged[from_fl_h..].iter().filter_map(|p| decode_speak_text(p)).any(|m| m.contains("not welcome")),
        "Floran NPC must not bypass Symbol Maker henna karma refusal"
    );
    let from_fl_bc = c.logged.len();
    c.send(&he_pkt);
    assert!(c.wait_opcode_from(from_fl_bc, 0x25, IO_TIMEOUT).is_some());
    assert!(!c.logged[from_fl_bc..].iter().any(|p| p.first().copied() == Some(0xe4)));
    assert!(
        c.logged[from_fl_bc..].iter().filter_map(|p| decode_speak_text(p)).any(|m| m.contains("not welcome")),
        "Floran NPC must not bypass Symbol Maker 0xbc karma refusal"
    );
    assert_eq!(db_item_amount(&db_path, "TownHero1", DYE_STR4_CON4), 10);
    assert_eq!(db_item_amount(&db_path, "TownHero1", ADENA_ID), ad_k0);
    assert!(db_char_hennas(&db_path, "TownHero1").is_empty());

    c.logout();
}

#[test]
fn town_services_wh_freight_blacksmith_henna_relog_e2e() {
    let dir = TempDirGuard::new("wh_bs_henna");
    let db_path = dir.path.join("world.sqlite");
    let srv = ServerGuard::spawn("wh_1", &dir, db_path.clone(), BASE_GAME_INI);

    let c0 = LiveClient::login_direct(srv.game_port, "headless_1", "TownHero1", 0, 0);
    c0.logout();
    let alt = LiveClient::login_direct(srv.game_port, "headless_1", "TownAlt2", 0, 0);
    let alt_char_id = db_char_id(&db_path, "TownAlt2");
    alt.logout();

    let mut c = LiveClient::login_direct(srv.game_port, "headless_1", "TownHero1", 0, 0);
    c.admin_set_level(45);
    c.admin_change_class(1);
    c.admin_change_class(2);
    c.admin_give_adena(5_000_000);
    c.admin_give_item(SABER_ID, 1);
    c.admin_give_item(SABER_ID, 1);
    let saber_rows = db_item_rows(&db_path, "TownHero1", SABER_ID);
    assert_eq!(saber_rows.len(), 2, "expected 2 unequipped Sabers");
    let saber1_obj = saber_rows[0].0 as i32;
    let saber2_obj = saber_rows[1].0 as i32;

    // 1. Private Warehouse: negative guards + 30a/slot fee + persist.
    let _ = c.talk_npc_at(7086, 80752, 146400, -3533);
    let from_nocl = c.logged.len();
    c.send_bypass("warehouse clan-deposit");
    assert!(c.wait_opcode_from(from_nocl, 0x25, IO_TIMEOUT).is_some());

    let from_dep = c.logged.len();
    c.send_bypass("warehouse deposit");
    let _ = c.wait_opcode_from(from_dep, 0x41, IO_TIMEOUT).expect("WH deposit list 0x41");
    let _ = c.wait_opcode_from(from_dep, 0x25, Duration::from_millis(300));

    for bad in [(saber1_obj, 0), (saber1_obj, -1), (saber1_obj, 5), (999_999, 1)] {
        let from_bad = c.logged.len();
        c.send_wh_deposit(&[bad]);
        assert!(
            c.wait_opcode_from(from_bad, 0x25, IO_TIMEOUT).is_some(),
            "bad WH deposit {bad:?} must return ActionFailed"
        );
    }

    let ad_wh0 = db_item_amount(&db_path, "TownHero1", ADENA_ID);
    let from_ok_dep = c.logged.len();
    c.send_wh_deposit(&[(saber1_obj, 1), (saber2_obj, 1)]);
    if c.wait_opcode_from(from_ok_dep, 0x1b, IO_TIMEOUT).is_none() {
        let ops: Vec<_> = c.logged[from_ok_dep..].iter().map(|p| (p.first().copied(), p.len())).collect();
        let ad = db_item_amount(&db_path, "TownHero1", ADENA_ID);
        let wh = db_wh_amount(&db_path, "account_warehouse_items", "accountName", "headless_1", SABER_ID);
        panic!("ItemsList (0x1b) missing after WH deposit! ops={ops:?} ad={ad} wh={wh} sabers={saber_rows:?}");
    }
    let ad_wh1 = db_item_amount(&db_path, "TownHero1", ADENA_ID);
    assert_eq!(
        ad_wh1,
        ad_wh0 - 2 * WH_FEE_PER_SLOT,
        "Personal WH deposit of 2 slots must charge 60 Adena"
    );
    assert_eq!(
        db_wh_amount(&db_path, "account_warehouse_items", "accountName", "headless_1", SABER_ID),
        2
    );

    // 2. Clan creation + Clan Warehouse deposit (30a/slot).
    let _ = c.talk_npc_at(7109, 85655, 146471, -3399);
    let from_clan = c.logged.len();
    c.send_bypass("clan create TownGuard");
    c.pump(Duration::from_millis(250));
    let clan_id = db_char_clan_id(&db_path, "TownHero1");
    assert!(clan_id > 0, "expected clan created via live bypass (from={from_clan})");

    // Negative control: Lv0 clan cannot access Clan Warehouse (requires Lv>=1 in C4).
    let _ = c.talk_npc_at(7086, 80752, 146400, -3533);
    let from_cw0 = c.logged.len();
    c.send_bypass("warehouse clan-deposit");
    assert!(
        c.wait_opcode_from(from_cw0, 0x25, IO_TIMEOUT).is_some(),
        "Lv0 clan must be refused clan-deposit"
    );

    // Upgrade clan to Lv1 (30,000 SP + 650,000 Adena in C4) at Hannavalt (7109).
    c.open_admin();
    let from_sp = c.logged.len();
    c.send_bypass(&format!("admin-give-sp {} 100000", c.char_name));
    let _ = c.wait_opcode_from(from_sp, 0x04, IO_TIMEOUT).expect("UserInfo after give-sp");
    let _ = c.talk_npc_at(7109, 85655, 146471, -3399);
    c.send_bypass("clan level-up");
    c.pump(Duration::from_millis(250));
    let clan_lv: i32 = open_db_ro(&db_path)
        .query_row("SELECT level FROM clans WHERE id = ?1", [clan_id], |r| r.get(0))
        .expect("query clan level");
    assert_eq!(clan_lv, 1, "expected clan upgraded to Lv1");

    c.admin_give_item(HAND_AXE_ID, 1);
    let axe_obj = db_item_rows(&db_path, "TownHero1", HAND_AXE_ID)[0].0 as i32;
    let _ = c.talk_npc_at(7086, 80752, 146400, -3533);
    let from_cw = c.logged.len();
    c.send_bypass("warehouse clan-deposit");
    let cw_pkt = c.wait_opcode_from(from_cw, 0x41, IO_TIMEOUT).expect("Clan WH 0x41");
    let _ = c.wait_opcode_from(from_cw, 0x25, Duration::from_millis(120));
    let (cw_type, _, _) = decode_wh_list(&cw_pkt, 0x41).expect("decode clan WH 0x41");
    assert_eq!(cw_type, 2, "expected clan wh_type=2");
    let ad_cw0 = db_item_amount(&db_path, "TownHero1", ADENA_ID);
    let from_cw_ok = c.logged.len();
    c.send_wh_deposit(&[(axe_obj, 1)]);
    let _ = c.wait_opcode_from(from_cw_ok, 0x1b, IO_TIMEOUT).expect("ItemsList after clan WH deposit");
    assert_eq!(db_item_amount(&db_path, "TownHero1", ADENA_ID), ad_cw0 - WH_FEE_PER_SLOT);
    assert_eq!(db_clan_wh_amount(&db_path, clan_id, HAND_AXE_ID), 1);

    // 3. Freight deposit at Barder (7079) -> 1000a/slot C4 fee.
    c.admin_give_item(SABER_ID, 1);
    let fr_saber_obj = db_item_rows(&db_path, "TownHero1", SABER_ID)[0].0 as i32;
    let _ = c.talk_npc_at(7079, 17836, 169853, -3494);
    let from_fr = c.logged.len();
    c.send_bypass("warehouse freight-deposit");
    let p_c2 = c.wait_opcode_from(from_fr, 0xc2, IO_TIMEOUT).expect("PackageToList 0xc2");
    let recips = decode_package_to_list(&p_c2).expect("decode 0xc2");
    assert!(
        recips.iter().any(|(cid, nm)| *cid == alt_char_id as i32 && nm == "TownAlt2"),
        "expected TownAlt2 in freight recipients: {recips:?}"
    );
    let from_c3 = c.logged.len();
    c.send_package_sendable(alt_char_id as i32);
    let p_c3 = c.wait_opcode_from(from_c3, 0xc3, IO_TIMEOUT).expect("PackageSendableList 0xc3");
    let (target_echo, sendable) = decode_package_sendable_list(&p_c3).expect("decode 0xc3");
    assert_eq!(target_echo, alt_char_id as i32);
    assert!(sendable.iter().any(|&(oid, sid, _)| oid == fr_saber_obj && sid == SABER_ID));

    let from_fr_bad = c.logged.len();
    c.send_package_send(alt_char_id as i32, &[(fr_saber_obj, -1)]);
    assert!(c.wait_opcode_from(from_fr_bad, 0x25, IO_TIMEOUT).is_some());

    let ad_fr0 = db_item_amount(&db_path, "TownHero1", ADENA_ID);
    let from_fr_ok = c.logged.len();
    c.send_package_send(alt_char_id as i32, &[(fr_saber_obj, 1)]);
    let _ = c.wait_opcode_from(from_fr_ok, 0x1b, IO_TIMEOUT).expect("ItemsList after freight");
    assert_eq!(
        db_item_amount(&db_path, "TownHero1", ADENA_ID),
        ad_fr0 - FREIGHT_FEE_PER_SLOT,
        "C4 freight deposit must charge 1000 Adena per slot"
    );
    assert_eq!(db_freight_amount(&db_path, alt_char_id, SABER_ID), 1);

    // 4. Symbol Maker Henna Equip (Giran Pepper 8049): +4 STR / -4 CON.
    c.admin_shop_buy("tattoo-dyes", DYE_STR4_CON4, 10);
    c.admin_shop_buy("tattoo-dyes", DYE_SORC_INCOMPAT, 10);
    // Negative control (karma == 0): raw 0xbc while talking to non-SymbolMaker Floran NPC (Pano 7078) refused.
    let _ = c.talk_npc_at(7078, 16970, 170391, -3496);
    let from_non_sm = c.logged.len();
    let mut non_sm_he = Vec::with_capacity(5);
    non_sm_he.push(0xbc);
    non_sm_he.extend_from_slice(&SYMBOL_STR4_CON4.to_le_bytes());
    c.send(&non_sm_he);
    assert!(c.wait_opcode_from(from_non_sm, 0x25, IO_TIMEOUT).is_some());
    assert!(!c.logged[from_non_sm..].iter().any(|p| p.first().copied() == Some(0xe4)));
    assert_eq!(db_item_amount(&db_path, "TownHero1", DYE_STR4_CON4), 10);
    let _ = c.talk_npc_at(8049, 83264, 150176, -3512);
    let ui_pre_henna = c.latest_user_info();
    let ad_hneg = db_item_amount(&db_path, "TownHero1", ADENA_ID);
    let from_hneg = c.logged.len();
    let mut bad_he = Vec::with_capacity(5);
    bad_he.push(0xbc);
    bad_he.extend_from_slice(&SYMBOL_SORC_INCOMPAT.to_le_bytes());
    c.send(&bad_he);
    assert!(c.wait_opcode_from(from_hneg, 0x25, IO_TIMEOUT).is_some());
    assert_eq!(db_item_amount(&db_path, "TownHero1", DYE_SORC_INCOMPAT), 10);
    assert_eq!(db_item_amount(&db_path, "TownHero1", ADENA_ID), ad_hneg);

    let from_he = c.logged.len();
    let mut ok_he = Vec::with_capacity(5);
    ok_he.push(0xbc);
    ok_he.extend_from_slice(&SYMBOL_STR4_CON4.to_le_bytes());
    c.send(&ok_he);
    let e4 = c.wait_opcode_from(from_he, 0xe4, IO_TIMEOUT).expect("HennaInfo 0xe4");
    let (_, syms) = decode_henna_info(&e4).expect("decode 0xe4");
    assert_eq!(syms, vec![SYMBOL_STR4_CON4]);
    let ui_post_henna = c
        .wait_opcode_from(from_he, 0x04, IO_TIMEOUT)
        .and_then(|p| decode_user_info(&p))
        .expect("UserInfo after henna equip");
    assert_eq!(ui_post_henna.str_, ui_pre_henna.str_ + 4, "STR must increase by +4");
    assert_eq!(ui_post_henna.con, ui_pre_henna.con - 4, "CON must decrease by -4");
    assert_eq!(db_item_amount(&db_path, "TownHero1", DYE_STR4_CON4), 0);
    assert_eq!(db_item_amount(&db_path, "TownHero1", ADENA_ID), ad_hneg - 628_000);
    assert_eq!(db_char_hennas(&db_path, "TownHero1"), vec![SYMBOL_STR4_CON4]);

    // 5. Full server shutdown & restart persistence verification.
    c.logout();
    srv.shutdown();
    let srv2 = ServerGuard::spawn("wh_2", &dir, db_path.clone(), BASE_GAME_INI);
    let mut c2 = LiveClient::login_direct(srv2.game_port, "headless_1", "TownHero1", 0, 0);

    assert_eq!(db_char_hennas(&db_path, "TownHero1"), vec![SYMBOL_STR4_CON4]);
    let ui_relog = c2.latest_user_info();
    assert_eq!(ui_relog.str_, ui_post_henna.str_, "STR +4 must persist across restart");
    assert_eq!(ui_relog.con, ui_post_henna.con, "CON -4 must persist across restart");

    let _ = c2.talk_npc_at(8049, 83264, 150176, -3512);
    let ad_hr0 = db_item_amount(&db_path, "TownHero1", ADENA_ID);
    let from_hr = c2.logged.len();
    let mut rm_he = Vec::with_capacity(5);
    rm_he.push(0xbf);
    rm_he.extend_from_slice(&SYMBOL_STR4_CON4.to_le_bytes());
    c2.send(&rm_he);
    let e4_rm = c2.wait_opcode_from(from_hr, 0xe4, IO_TIMEOUT).expect("HennaInfo after remove");
    assert!(decode_henna_info(&e4_rm).expect("0xe4").1.is_empty());
    let ui_after_rm = c2
        .wait_opcode_from(from_hr, 0x04, IO_TIMEOUT)
        .and_then(|p| decode_user_info(&p))
        .expect("UserInfo after henna remove");
    assert_eq!(ui_after_rm.str_, ui_pre_henna.str_, "STR must revert after remove");
    assert_eq!(ui_after_rm.con, ui_pre_henna.con, "CON must revert after remove");
    assert_eq!(db_item_amount(&db_path, "TownHero1", DYE_STR4_CON4), 5);
    assert_eq!(db_item_amount(&db_path, "TownHero1", ADENA_ID), ad_hr0 - 125_600);
    assert!(db_char_hennas(&db_path, "TownHero1").is_empty());

    let _ = c2.talk_npc_at(7086, 80752, 146400, -3533);
    let from_wd = c2.logged.len();
    c2.send_bypass("warehouse withdraw");
    let wd_pkt = c2.wait_opcode_from(from_wd, 0x42, IO_TIMEOUT).expect("WH withdraw list 0x42");
    let (_, _, wd_rows) = decode_wh_list(&wd_pkt, 0x42).expect("decode 0x42");
    let wh_saber_ids: Vec<(i32, i32)> = wd_rows
        .iter()
        .filter(|r| r.1 == SABER_ID)
        .map(|r| (r.0, 1))
        .collect();
    assert_eq!(wh_saber_ids.len(), 2, "2 Sabers must survive restart in personal WH");
    let from_wd_ok = c2.logged.len();
    c2.send_wh_withdraw(&wh_saber_ids);
    let _ = c2.wait_opcode_from(from_wd_ok, 0x1b, IO_TIMEOUT).expect("ItemsList after WH withdraw");

    let from_cwd = c2.logged.len();
    c2.send_bypass("warehouse clan-withdraw");
    let cwd_pkt = c2
        .wait_pred_from(from_cwd, IO_TIMEOUT, |p| {
            decode_wh_list(p, 0x42).is_some_and(|(wt, _, _)| wt == 2)
        })
        .expect("Clan WH withdraw 0x42");
    let (_, _, cwd_rows) = decode_wh_list(&cwd_pkt, 0x42).expect("decode clan 0x42");
    let cwd_axe = cwd_rows
        .iter()
        .find(|r| r.1 == HAND_AXE_ID)
        .expect("Hand Axe must survive restart in clan WH")
        .0;
    let from_cwd_ok = c2.logged.len();
    c2.send_wh_withdraw(&[(cwd_axe, 1)]);
    let _ = c2.wait_opcode_from(from_cwd_ok, 0x1b, IO_TIMEOUT).expect("ItemsList after clan withdraw");
    assert_eq!(db_clan_wh_amount(&db_path, clan_id, HAND_AXE_ID), 0);

    // 6. Blacksmith Pushkin (7300): dual-sword craft + D-grade keep_enchanted + cross-NPC guard.
    c2.admin_give_item(1458, 145);
    let _ = c2.talk_npc_at(7300, 77458, 148169, -3595);
    let from_bad_ms = c2.logged.len();
    c2.send_bypass("multisell 7097");
    assert!(c2.wait_opcode_from(from_bad_ms, 0x25, IO_TIMEOUT).is_some());

    let from_ds = c2.logged.len();
    c2.send_bypass("multisell 7300");
    let ds_pkt = c2.wait_pred_from(from_ds, IO_TIMEOUT, |p| {
        decode_multisell_list(p).is_some_and(|(lid, _)| lid == 7300)
    }).expect("7300 dual list 0xd0");
    let (_, ds_entries) = decode_multisell_list(&ds_pkt).expect("decode 7300");
    let (dual_eid, _, _) = *ds_entries
        .iter()
        .find(|e| e.1 == DUAL_SABER_ID)
        .expect("Dual Saber 2516 entry on Pushkin 7300");
    let from_craft = c2.logged.len();
    c2.send_multisell_choose(7300, dual_eid, 1);
    let _ = c2.wait_opcode_from(from_craft, 0x1b, IO_TIMEOUT).expect("ItemsList after dual craft");
    assert_eq!(db_item_amount(&db_path, "TownHero1", DUAL_SABER_ID), 1);

    c2.admin_give_item(SABER_ID, 1);
    c2.admin_give_item(SCROLL_ENC_WD_ID, 1);
    let s_obj = db_item_rows(&db_path, "TownHero1", SABER_ID)[0].0 as i32;
    let sc_obj = db_item_rows(&db_path, "TownHero1", SCROLL_ENC_WD_ID)[0].0 as i32;
    let from_u = c2.logged.len();
    c2.send_use_item(sc_obj);
    let _ = c2.wait_opcode_from(from_u, 0x6f, IO_TIMEOUT).expect("ChooseInventoryItem 0x6f");
    let from_enc = c2.logged.len();
    let mut enc = Vec::with_capacity(5);
    enc.push(0x58);
    enc.extend_from_slice(&s_obj.to_le_bytes());
    c2.send(&enc);
    let _ = c2.wait_opcode_from(from_enc, 0x81, IO_TIMEOUT).expect("EnchantResult 0x81");
    let ench_after = db_item_rows(&db_path, "TownHero1", SABER_ID)[0].2;
    assert_eq!(ench_after, 1, "expected Saber +1 after scroll");

    let _ = c2.talk_npc_at(7300, 77458, 148169, -3595);
    let from_1001 = c2.logged.len();
    c2.send_bypass("multisell 1001");
    let ex_pkt = c2.wait_pred_from(from_1001, IO_TIMEOUT, |p| {
        decode_multisell_list(p).is_some_and(|(lid, _)| lid == 1001)
    }).expect("multisell 1001 0xd0");
    let (_, ex_entries) = decode_multisell_list(&ex_pkt).expect("decode 1001");
    let (ex_eid, _, _) = *ex_entries
        .iter()
        .find(|e| e.1 == HAND_AXE_ID && e.2 == 1)
        .expect("Hand Axe +1 exchange entry on list 1001");
    let from_ex = c2.logged.len();
    c2.send_multisell_choose(1001, ex_eid, 1);
    let _ = c2.wait_opcode_from(from_ex, 0x1b, IO_TIMEOUT).expect("ItemsList after 1001 exchange");
    let axes = db_item_rows(&db_path, "TownHero1", HAND_AXE_ID);
    assert!(
        axes.iter().any(|r| r.2 == 1),
        "expected keep_enchanted Hand Axe +1, got {axes:?}"
    );

    let ds_obj = db_item_rows(&db_path, "TownHero1", DUAL_SABER_ID)[0].0 as i32;
    let from_ncr = c2.logged.len();
    c2.send_crystallize(ds_obj, 1);
    assert!(c2.wait_opcode_from(from_ncr, 0x25, IO_TIMEOUT).is_some());
    assert_eq!(db_item_amount(&db_path, "TownHero1", DUAL_SABER_ID), 1);
    c2.logout();

    // 7. Alt withdraws Freight item after restart.
    let mut alt2 = LiveClient::login_direct(srv2.game_port, "headless_1", "TownAlt2", 0, 0);
    let _ = alt2.talk_npc_at(7079, 17836, 169853, -3494);
    let from_fw = alt2.logged.len();
    alt2.send_bypass("warehouse freight-withdraw");
    let fw_pkt = alt2
        .wait_pred_from(from_fw, IO_TIMEOUT, |p| {
            decode_wh_list(p, 0x42).is_some_and(|(wt, _, _)| wt == 4)
        })
        .expect("freight withdraw 0x42");
    let (fw_type, _, fw_rows) = decode_wh_list(&fw_pkt, 0x42).expect("decode freight 0x42");
    assert_eq!(fw_type, 4, "expected freight wh_type=4");
    let fw_saber = fw_rows
        .iter()
        .find(|r| r.1 == SABER_ID)
        .expect("Saber must survive restart in freight")
        .0;
    let from_fw_ok = alt2.logged.len();
    alt2.send_wh_withdraw(&[(fw_saber, 1)]);
    let _ = alt2.wait_opcode_from(from_fw_ok, 0x1b, IO_TIMEOUT).expect("ItemsList after freight withdraw");
    assert_eq!(db_item_amount(&db_path, "TownAlt2", SABER_ID), 1);
    assert_eq!(db_freight_amount(&db_path, alt_char_id, SABER_ID), 0);
    alt2.logout();

    // 8. Crystallize (0x72) positive + negative controls on Dwarf Artisan.
    let mut dw = LiveClient::login_direct(srv2.game_port, "headless_3", "TownDwarf3", 4, 53);
    dw.admin_set_level(40);
    dw.admin_change_class(56);
    dw.admin_give_item(SABER_ID, 1);
    let dw_saber = db_item_rows(&db_path, "TownDwarf3", SABER_ID)[0].0 as i32;
    let from_cr_bad = dw.logged.len();
    dw.send_crystallize(dw_saber, 2);
    assert!(dw.wait_opcode_from(from_cr_bad, 0x25, IO_TIMEOUT).is_some());
    assert_eq!(db_item_amount(&db_path, "TownDwarf3", SABER_ID), 1);
    let from_cr = dw.logged.len();
    dw.send_crystallize(dw_saber, 1);
    let _ = dw.wait_opcode_from(from_cr, 0x1b, IO_TIMEOUT).expect("ItemsList after crystallize");
    assert_eq!(db_item_amount(&db_path, "TownDwarf3", SABER_ID), 0);
    assert!(
        db_item_amount(&db_path, "TownDwarf3", CRYSTAL_D_ID) > 0,
        "Crystallize Saber must grant D-grade crystals"
    );
    dw.logout();
}

#[test]
fn admin_shop_categorized_purchase_list_e2e() {
    let dir = TempDirGuard::new("admin_shop_cats");
    let db_path = dir.path.join("world.sqlite");
    let srv = ServerGuard::spawn("admin_shop_cats", &dir, db_path, BASE_GAME_INI);
    let mut c = LiveClient::login_direct(srv.game_port, "headless_shop", "ShopLive1", 0, 0);

    c.open_admin();
    for (page, expected_fragment) in [
        ("Admin/shop", "Admin/shop-weapons"),
        ("Admin/shop", "admin-shop-search"),
        ("Admin/shop-weapons", "Admin/shop-weapons-none"),
        ("Admin/shop-weapons-none", "admin-shop weapon-none-magic-1h"),
        ("Admin/shop-weapons-c", "admin-shop weapon-c-sa-dual"),
        ("Admin/shop-weapons-b", "admin-shop weapon-b-sa-dual"),
        ("Admin/shop-weapons-a", "admin-shop weapon-a-sa-dual"),
        ("Admin/shop-weapons-s", "admin-shop weapon-s-sa-dual"),
        ("Admin/shop-armor", "admin-shop armor-none-heavy"),
        ("Admin/shop-sets", "admin-shop sets-a-heavy"),
        ("Admin/shop-jewelry", "admin-shop armor-none-jewel"),
    ] {
        let from = c.logged.len();
        c.send_bypass(&format!("html {page}"));
        let pkt = c
            .wait_opcode_from(from, 0x0f, IO_TIMEOUT)
            .unwrap_or_else(|| panic!("missing html 0x0f for {page}"));
        let (_, html) = decode_html(&pkt).unwrap_or_else(|| panic!("decode html for {page}"));
        assert!(
            html.contains(expected_fragment),
            "{page} missing expected fragment {expected_fragment:?}"
        );
    }

    let cases: &[(&str, &[i32])] = &[
        ("weapon-none-magic-1h", &[100, 311, 309]),
        ("weapon-none-magic-2h", &[177, 176, 7816]),
        ("weapon-none-dagger", &[219, 4220, 217, 218, 7818]),
        ("weapon-s-magic-1h", &[6579, 346]),
        ("weapon-s-magic-2h", &[6366, 214]),
        ("weapon-s-dagger", &[6367, 237]),
        ("weapon-hero", &[6611, 6612, 6613, 6614, 6615]),
        ("armor-none-heavy", &[26, 34, 4036, 4036, 4036, 4036]),
        ("armor-none-light", &[23, 2386, 43, 4036, 4036, 4036]),
        ("armor-none-robe", &[1101, 1104, 44, 4036, 4036, 4036]),
        ("armor-none-jewel", &[909, 846, 878, 4036, 4036, 4036]),
        ("epic-jewels", &[6657, 6656, 6658, 4036, 4036, 4036]),
        ("weapon-fishing", &[6529, 6530, 6531, 6532, 6533, 6534]),
    ];
    for &(key, expected_prefix) in cases {
        let from = c.logged.len();
        c.send_bypass(&format!("admin-shop {key}"));
        let pkt = c
            .wait_opcode_from(from, 0x11, IO_TIMEOUT)
            .unwrap_or_else(|| panic!("missing PurchaseList 0x11 for {key}"));
        let (_list_id, rows) =
            decode_purchase_list(&pkt).unwrap_or_else(|| panic!("decode PurchaseList for {key}"));
        assert!(
            rows.len() >= expected_prefix.len(),
            "{key} returned {} rows, expected at least {}",
            rows.len(),
            expected_prefix.len()
        );
        let actual_prefix: Vec<i32> = rows
            .iter()
            .take(expected_prefix.len())
            .map(|&(id, _)| id)
            .collect();
        assert_eq!(
            actual_prefix.as_slice(),
            expected_prefix,
            "PurchaseList wire order mismatch for {key}"
        );
        assert!(
            rows.iter().all(|&(_, price)| price == 0),
            "PurchaseList must charge 0 Adena for every item in {key}"
        );
    }

    let expected_a_sa_dual: &[i32] = &[
        4036, 4036, 4036, 5706, 4036, 4036,
        4036, 4036, 4036, 4036, 5705, 4036,
        5233,
    ];
    for &(key, expected_ench, expected_prefix) in &[
        ("weapon-a-sa-dual", 4i16, expected_a_sa_dual),
        ("weapon-s-sa-dual", 4i16, &[6580i32][..]),
        ("weapon-a-dual", 0i16, &[5706i32, 5705, 5233][..]),
        ("weapon-s-dual", 0i16, &[6580i32][..]),
    ] {
        let from = c.logged.len();
        c.send_bypass(&format!("admin-shop {key}"));
        let pkt = c
            .wait_opcode_from(from, 0x11, IO_TIMEOUT)
            .unwrap_or_else(|| panic!("missing PurchaseList 0x11 for {key}"));
        let (_list_id, rows) = decode_purchase_list_with_enchants(&pkt)
            .unwrap_or_else(|| panic!("decode PurchaseList with enchants for {key}"));
        let actual_ids: Vec<i32> = rows.iter().map(|&(id, _, _)| id).collect();
        assert_eq!(actual_ids.as_slice(), expected_prefix, "dual list mismatch for {key}");
        assert!(
            rows.iter().all(|&(id, ench, price)| {
                let want_ench = if id == 4036 { 0 } else { expected_ench };
                ench == want_ench && price == 0
            }),
            "unexpected enchant or price for items in {key}"
        );
    }

    let from = c.logged.len();
    c.send_bypass("admin-shop-search 6580");
    let pkt = c
        .wait_opcode_from(from, 0x11, IO_TIMEOUT)
        .expect("missing PurchaseList 0x11 for admin-shop-search 6580");
    let (_list_id, rows) =
        decode_purchase_list_with_enchants(&pkt).expect("decode search 6580 PurchaseList");
    assert_eq!(rows, vec![(6580, 0, 0)]);

    let from = c.logged.len();
    c.send_bypass("admin-shop-search Tallum Blade*Dark");
    let pkt = c
        .wait_opcode_from(from, 0x11, IO_TIMEOUT)
        .expect("missing PurchaseList 0x11 for multi-word admin-shop-search");
    let (_list_id, rows) =
        decode_purchase_list_with_enchants(&pkt).expect("decode multi-word search PurchaseList");
    assert_eq!(rows, vec![(6580, 0, 0)]);

    c.logout();
}
