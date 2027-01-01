#![forbid(unsafe_code)]
//! Wave 6 deep unseeded live TCP E2E matrix across ALL 7 C4 Castles and ALL 7 C4 Grand Epic Bosses.
//!
//! Zero SQLite outcome seeding: every castle dialog, door `DoorInfo (0x4c)`, active-siege
//! Holy Artifact `SiegeNpcInfo (0x8c)`, Grand Boss `NpcInfo (0x16)`, combat `Attack (0x05)`,
//! Raid Curse `4515` boundary, and restart check runs live over encrypted C4 TCP against
//! freshly bootstrapped isolated `l2-server` subprocesses (0 bots, Layer 1 Base C4 Game).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use l2_base_c4_verifier::server_harness::{HarnessOptions, ServerHarness};
use l2_base_c4_verifier::wire_client::{
    decode_abnormal_status_entries, decode_door_info, decode_door_status_update,
    decode_npc_html_message, decode_npc_info, decode_teleport_to_location, C4WireClient,
    DoorInfoPacket, DoorStatusUpdatePacket, NpcInfoPacket,
};
use l2_items_core::equipment_skills_data::ITEM_SKILLS;
use l2_server::data_loader::LoadedWorldData;
use l2_siege_core::catalog_data::{
    CatalogArtifactDef, CatalogDoorDef, ZoneAreaDef, CASTLE_DEFS, GLUDIO_DEF,
};
use l2_siege_core::profiles_data::Point3;
use l2_siege_core::rules::{contains_area_slice, contains_areas_slice, territory_castle_id};
use l2_siege_core::tax::{castle_tax_schedule, STARTING_TAX_PCT};
use l2_world_data::spawn::{
    compute_grand_boss_respawn_delay_ms, grand_boss_respawn_hours, ANTHARAS_SELF_ID,
    BAIUM_SELF_ID, CORE_SELF_ID, ORFEN_SELF_ID, QUEEN_ANT_SELF_ID, VALAKAS_SELF_ID,
    ZAKEN_SELF_ID,
};
use rusqlite::{Connection, OpenFlags};

const TEST_TIMEOUT: Duration = Duration::from_secs(15);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);
const RAID_CURSE_SKILL_ID: i32 = 4515;
const GRAND_MASTER_BITZ_ID: i32 = 7026;
const GRAND_MASTER_BITZ_SPOT: (i32, i32, i32) = (-84_115, 243_254, -3_729);
const RUNE_TOWN_SPOT: (i32, i32) = (43_835, -47_749);
const SAFE_PEACE_SPOT: (i32, i32, i32) = GRAND_MASTER_BITZ_SPOT;
const CHAMBERLAIN_OWNER_ERR: &str = "Only the castle owner clan may use chamberlain services.";
const SIEGE_UNIT_KIND_HOLY_ARTIFACT: i32 = 3;

struct CastleSpec {
    id: u32,
    name: &'static str,
    herald_id: i32,
    herald_pos: (i32, i32, i32),
    chamberlain_id: i32,
    chamberlain_pos: (i32, i32, i32),
    artifacts: Vec<CatalogArtifactDef>,
    doors: &'static [CatalogDoorDef],
    battlefield: &'static ZoneAreaDef,
    castle_grounds: &'static ZoneAreaDef,
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("resolve repo root from CARGO_MANIFEST_DIR")
        .to_path_buf()
}

fn data_dir() -> PathBuf {
    repo_root().join("data")
}

fn harness_env() -> HashMap<String, String> {
    let mut env = HashMap::new();
    if let Ok(geo_dir) = std::env::var("L2NODE_GEODATA_DIR")
        && !geo_dir.is_empty()
    {
        env.insert("L2NODE_GEODATA_DIR".to_string(), geo_dir);
    }
    env
}

fn server_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_l2-server"))
}

fn format_utc_iso(ms: i64) -> String {
    const DAY_MS: i64 = 86_400_000;
    const HOUR_MS: i64 = 3_600_000;
    const MIN_MS: i64 = 60_000;
    let z = ms.div_euclid(DAY_MS) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    if m <= 2 {
        y += 1;
    }
    let rem = ms.rem_euclid(DAY_MS);
    let h = (rem / HOUR_MS) as u32;
    let mi = ((rem % HOUR_MS) / MIN_MS) as u32;
    let s = ((rem % MIN_MS) / 1000) as u32;
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after epoch")
        .as_millis() as i64
}

fn base_ini(sieges_block: &str) -> String {
    format!(
        "[AuthServer]\nhostname = 127.0.0.1\nport = 0\nautoCreate = true\n\n\
         [GameServer]\nhostname = 127.0.0.1\nadvertisedIp = 127.0.0.1\nport = 0\n\
         allowDirectZeroAuth = true\n\n\
         [General]\nprogressionPreset = x1\nautoLearnSkills = false\nautoClassMaster = false\n\n\
         [BotPopulation]\nenabled = false\n\n\
         [SevenSigns]\nenabled = false\n\n\
         [ClanWars]\nenabled = false\n\n\
         [Olympiad]\nenabled = false\n\n\
         [Observer]\nenabled = false\n\n\
         {sieges_block}"
    )
}

fn zone_contains(zone: &ZoneAreaDef, x: f64, y: f64, z: f64) -> bool {
    let pt = Point3 {
        loc_x: x,
        loc_y: y,
        loc_z: z,
    };
    if !zone.areas.is_empty() {
        return contains_areas_slice(pt, zone.areas);
    }
    contains_area_slice(pt, zone.bounds, zone.points)
}

fn dist_2d(ax: i32, ay: i32, bx: i32, by: i32) -> f64 {
    let dx = f64::from(ax - bx);
    let dy = f64::from(ay - by);
    (dx * dx + dy * dy).sqrt()
}

fn open_ro(db_path: &Path) -> Connection {
    Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open SQLite read-only")
}

fn read_raid_boss_respawns_ro(db_path: &Path) -> Vec<(i64, i64)> {
    let conn = open_ro(db_path);
    let mut stmt = conn
        .prepare("SELECT boss_id, respawn_at_ms FROM raid_boss_state ORDER BY boss_id")
        .expect("prepare raid_boss_state query");
    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("query raid_boss_state")
        .map(|r| r.expect("raid_boss_state row"))
        .collect()
}

fn castle_has_reg_ro(db_path: &Path, castle_id: u32, clan_id: i64) -> bool {
    let conn = open_ro(db_path);
    let raw: Option<String> = conn
        .query_row(
            "SELECT state FROM castle_sieges WHERE castleId = ?1",
            rusqlite::params![i64::from(castle_id)],
            |row| row.get(0),
        )
        .ok();
    let Some(raw) = raw else {
        return false;
    };
    let val: serde_json::Value = serde_json::from_str(&raw).expect("parse castle_sieges.state JSON");
    val.get("registrations")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|arr| {
            arr.iter()
                .any(|e| e.get("clanId").and_then(serde_json::Value::as_i64) == Some(clan_id))
        })
}

fn castle_functions_count_ro(db_path: &Path, castle_id: u32) -> i64 {
    let conn = open_ro(db_path);
    conn.query_row(
        "SELECT COUNT(*) FROM castle_functions WHERE castleId = ?1",
        rusqlite::params![i64::from(castle_id)],
        |row| row.get(0),
    )
    .expect("query castle_functions count")
}

fn castle_state_ro(db_path: &Path, castle_id: u32) -> Option<serde_json::Value> {
    let conn = open_ro(db_path);
    let raw: String = conn
        .query_row(
            "SELECT state FROM castle_sieges WHERE castleId = ?1",
            rusqlite::params![i64::from(castle_id)],
            |row| row.get(0),
        )
        .ok()?;
    Some(serde_json::from_str(&raw).expect("parse castle_sieges.state JSON"))
}

fn castle_tax_ro(db_path: &Path, castle_id: u32) -> Option<i64> {
    castle_state_ro(db_path, castle_id)?
        .pointer("/residence/tax")
        .and_then(serde_json::Value::as_i64)
}

fn castle_owner_ro(db_path: &Path, castle_id: u32) -> Option<i64> {
    castle_state_ro(db_path, castle_id)?
        .get("ownerClanId")
        .and_then(serde_json::Value::as_i64)
}

fn clan_id_ro(db_path: &Path, clan_name: &str) -> Option<i64> {
    let conn = open_ro(db_path);
    conn.query_row(
        "SELECT id FROM clans WHERE name = ?1",
        rusqlite::params![clan_name],
        |row| row.get(0),
    )
    .ok()
}

fn login_or_create(game_port: u16, account: &str, char_name: &str) -> (C4WireClient, i32) {
    let (mut c, info) =
        C4WireClient::connect_direct_zero_auth("127.0.0.1", game_port, account, TEST_TIMEOUT)
            .expect("direct zero-auth connect");
    let slot = match info.chars.iter().position(|ch| ch.name == char_name) {
        Some(idx) => idx as i32,
        None => {
            let refreshed = c
                .create_char(char_name, 0, 0, 0, 0, 0, 0, TEST_TIMEOUT)
                .expect("create synthetic char");
            refreshed
                .chars
                .iter()
                .position(|ch| ch.name == char_name)
                .expect("created char present") as i32
        }
    };
    let ui = c.enter_world(slot, TEST_TIMEOUT).expect("enter world");
    c.pump(Duration::from_millis(200));
    (c, ui.actor_id)
}

fn open_admin(c: &mut C4WireClient) {
    let since = c.next_seq();
    c.say(".admin", 0, None).expect("send .admin");
    let _ = c
        .wait_packet(since, TEST_TIMEOUT, |p| p.opcode == Some(0x0f))
        .expect("expected .admin NpcHtmlMessage");
}

fn admin_teleport(c: &mut C4WireClient, x: i32, y: i32, z: i32) {
    open_admin(c);
    let since = c.next_seq();
    c.bypass(&format!("admin-teleport {x} {y} {z}"))
        .expect("send admin-teleport");
    let tp = c
        .wait_packet(since, TEST_TIMEOUT, |p| {
            p.opcode == Some(0x28) && decode_teleport_to_location(&p.body).is_ok()
        })
        .expect("expected TeleportToLocation (0x28)");
    let _ = decode_teleport_to_location(&tp.body).expect("decode TeleportToLocation");
    let seq_app = c.next_seq().max(tp.seq.saturating_add(1));
    c.send_packet(l2_c4_protocol::wire::PacketWriter::new(0x30)).expect("send Appearing");
    let _ = c
        .wait_packet(seq_app, TEST_TIMEOUT, |p| p.opcode == Some(0x04))
        .expect("expected UserInfo (0x04) after Appearing (0x30)");
    c.pump(Duration::from_millis(350));
}

fn admin_set_level(c: &mut C4WireClient, level: u32) {
    open_admin(c);
    let since = c.next_seq();
    c.bypass(&format!("admin-set-level {level}"))
        .expect("send admin-set-level");
    let _ = c
        .wait_packet(since, TEST_TIMEOUT, |p| {
            p.opcode == Some(0x04) || p.opcode == Some(0x0f)
        })
        .expect("expected ack after admin-set-level");
    c.pump(Duration::from_millis(120));
}

fn admin_give_adena(c: &mut C4WireClient, char_name: &str, amount: i64) {
    open_admin(c);
    let since = c.next_seq();
    c.bypass(&format!("admin-give-adena {char_name} {amount}"))
        .expect("send admin-give-adena");
    let _ = c
        .wait_packet(since, TEST_TIMEOUT, |p| {
            p.opcode == Some(0x0f) || p.opcode == Some(0x1b) || p.opcode == Some(0x27)
        })
        .expect("expected ack after admin-give-adena");
    c.pump(Duration::from_millis(120));
}

fn admin_give_item(c: &mut C4WireClient, char_name: &str, item_id: i32, amount: i64) {
    open_admin(c);
    let since = c.next_seq();
    c.bypass(&format!("admin-give-item {char_name} {item_id} {amount}"))
        .expect("send admin-give-item");
    let _ = c
        .wait_packet(since, TEST_TIMEOUT, |p| {
            p.opcode == Some(0x0f) || p.opcode == Some(0x1b) || p.opcode == Some(0x27)
        })
        .expect("expected ack after admin-give-item");
    c.pump(Duration::from_millis(120));
}

fn admin_give_sp(c: &mut C4WireClient, char_name: &str, amount: i64) {
    open_admin(c);
    let since = c.next_seq();
    c.bypass(&format!("admin-give-sp {char_name} {amount}"))
        .expect("send admin-give-sp");
    let _ = c
        .wait_packet(since, TEST_TIMEOUT, |p| {
            p.opcode == Some(0x0f) || p.opcode == Some(0x04) || p.opcode == Some(0x64)
        })
        .expect("expected ack after admin-give-sp");
    c.pump(Duration::from_millis(120));
}

fn admin_castle_owner_expect_fail(c: &mut C4WireClient, castle_id: u32) {
    open_admin(c);
    let since = c.next_seq();
    c.bypass(&format!("admin-castle-owner {castle_id}"))
        .expect("send admin-castle-owner negative control");
    let pkt = c
        .wait_packet(since, TEST_TIMEOUT, |p| p.opcode == Some(0x25))
        .unwrap_or_else(|e| {
            panic!("C5 castle {castle_id} was not rejected with ActionFailed(0x25): {e}")
        });
    assert_eq!(pkt.opcode, Some(0x25));
}

#[derive(Debug, Clone, PartialEq)]
struct SiegeNpcInfoPacket {
    object_id: i32,
    npc_id: i32,
    name: String,
    is_attackable: bool,
    x: i32,
    y: i32,
    z: i32,
    heading: i32,
    move_speed_mult: f64,
    attack_speed_mult: f64,
    collision_radius: f64,
    collision_height: f64,
    max_hp: i32,
    cur_hp: i32,
    unit_kind: i32,
    show_name: i32,
}

fn decode_siege_npc_info(buf: &[u8]) -> Result<SiegeNpcInfoPacket, String> {
    let mut r = l2_c4_protocol::wire::PacketReader::new(buf);
    match r.opcode() {
        Some(0x8c) => {}
        other => return Err(format!("expected opcode 0x8c, got {other:?}")),
    }
    let read_d = |r: &mut l2_c4_protocol::wire::PacketReader<'_>, field: &str| {
        r.read_d().map_err(|e| format!("0x8c {field}: {e:?}"))
    };
    let read_f = |r: &mut l2_c4_protocol::wire::PacketReader<'_>, field: &str| {
        r.read_f().map_err(|e| format!("0x8c {field}: {e:?}"))
    };
    let info = SiegeNpcInfoPacket {
        object_id: read_d(&mut r, "object_id")?,
        npc_id: read_d(&mut r, "npc_id")?,
        name: r.read_s().map_err(|e| format!("0x8c name: {e:?}"))?,
        is_attackable: read_d(&mut r, "is_attackable")? != 0,
        x: read_d(&mut r, "x")?,
        y: read_d(&mut r, "y")?,
        z: read_d(&mut r, "z")?,
        heading: read_d(&mut r, "heading")?,
        move_speed_mult: read_f(&mut r, "move_speed_mult")?,
        attack_speed_mult: read_f(&mut r, "attack_speed_mult")?,
        collision_radius: read_f(&mut r, "collision_radius")?,
        collision_height: read_f(&mut r, "collision_height")?,
        max_hp: read_d(&mut r, "max_hp")?,
        cur_hp: read_d(&mut r, "cur_hp")?,
        unit_kind: read_d(&mut r, "unit_kind")?,
        show_name: read_d(&mut r, "show_name")?,
    };
    let off = r.offset();
    let aligned4 = (off + 3) & !3;
    let expected_total = aligned4 + 4 + ((aligned4 + 4) % 8);
    if off + r.remaining() != expected_total {
        return Err(format!(
            "0x8c checksum-padded length mismatch: got {}, expected {expected_total}",
            off + r.remaining()
        ));
    }
    let rem = r.remaining();
    if !r
        .read_b(rem)
        .map_err(|e| format!("0x8c padding: {e:?}"))?
        .iter()
        .all(|&b| b == 0)
    {
        return Err("0x8c trailing padding bytes must be zero".to_string());
    }
    Ok(info)
}

fn npc_infos_from(c: &C4WireClient, since: u64) -> Vec<NpcInfoPacket> {
    c.packets_from(since)
        .filter(|p| p.opcode == Some(0x16))
        .filter_map(|p| decode_npc_info(&p.body).ok())
        .collect()
}

fn siege_npc_infos_from(c: &C4WireClient, since: u64) -> Vec<SiegeNpcInfoPacket> {
    c.packets_from(since)
        .filter(|p| p.opcode == Some(0x8c))
        .filter_map(|p| decode_siege_npc_info(&p.body).ok())
        .collect()
}

fn find_siege_npc_at(
    c: &mut C4WireClient,
    npc_id: i32,
    pos: (i32, i32, i32),
) -> SiegeNpcInfoPacket {
    let want_npc_id = 1_000_000 + npc_id;
    let since = c.next_seq();
    admin_teleport(c, pos.0, pos.1, pos.2);
    c.pump(Duration::from_millis(250));
    let err_8c: Vec<String> = c
        .packets_from(since)
        .filter(|p| p.opcode == Some(0x8c))
        .filter_map(|p| decode_siege_npc_info(&p.body).err())
        .collect();
    assert!(
        err_8c.is_empty(),
        "malformed SiegeNpcInfo(0x8c) near {pos:?}: {err_8c:?}"
    );
    assert!(
        !npc_infos_from(c, since)
            .iter()
            .any(|n| n.npc_id == want_npc_id),
        "siege structure npc_id={npc_id} must emit SiegeNpcInfo(0x8c), never legacy NpcInfo(0x16)"
    );
    siege_npc_infos_from(c, since)
        .into_iter()
        .filter(|n| n.npc_id == want_npc_id)
        .min_by(|a, b| {
            dist_2d(a.x, a.y, pos.0, pos.1)
                .partial_cmp(&dist_2d(b.x, b.y, pos.0, pos.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or_else(|| {
            let ops: Vec<Option<u8>> = c.packets_from(since).map(|p| p.opcode).collect();
            let raw_8c = c.packets_from(since).filter(|p| p.opcode == Some(0x8c)).count();
            let dec_8c: Vec<i32> = siege_npc_infos_from(c, since)
                .into_iter()
                .map(|n| n.npc_id)
                .collect();
            let raw_16 = c.packets_from(since).filter(|p| p.opcode == Some(0x16)).count();
            panic!(
                "expected live SiegeNpcInfo(0x8c) for npc_id={npc_id} near {pos:?}; ops={ops:?}, raw_8c={raw_8c}, dec_8c={dec_8c:?}, raw_16={raw_16}"
            )
        })
}

fn door_infos_from(c: &C4WireClient, since: u64) -> Vec<DoorInfoPacket> {
    c.packets_from(since)
        .filter(|p| p.opcode == Some(0x4c))
        .filter_map(|p| decode_door_info(&p.body).ok())
        .collect()
}

fn door_statuses_from(c: &C4WireClient, since: u64) -> Vec<DoorStatusUpdatePacket> {
    c.packets_from(since)
        .filter(|p| p.opcode == Some(0x4d))
        .filter_map(|p| decode_door_status_update(&p.body).ok())
        .collect()
}

fn find_npc_at(c: &mut C4WireClient, npc_id: i32, pos: (i32, i32, i32)) -> NpcInfoPacket {
    let since = c.next_seq();
    admin_teleport(c, pos.0, pos.1, pos.2);
    c.pump(Duration::from_millis(250));
    npc_infos_from(c, since)
        .into_iter()
        .filter(|n| n.npc_id == 1_000_000 + npc_id)
        .min_by(|a, b| {
            dist_2d(a.x, a.y, pos.0, pos.1)
                .partial_cmp(&dist_2d(b.x, b.y, pos.0, pos.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or_else(|| {
            let ops: Vec<Option<u8>> = c.packets_from(since).map(|p| p.opcode).collect();
            let raw_16 = c.packets_from(since).filter(|p| p.opcode == Some(0x16)).count();
            let dec_16: Vec<i32> = npc_infos_from(c, since).into_iter().map(|n| n.npc_id).collect();
            let err_16: Vec<String> = c.packets_from(since)
                .filter(|p| p.opcode == Some(0x16))
                .filter_map(|p| decode_npc_info(&p.body).err().map(|e| format!("{e}")))
                .collect();
            panic!("expected live NpcInfo(0x16) for npc_id={npc_id} near {pos:?}; ops={ops:?}, raw_16={raw_16}, dec_16={dec_16:?}, err_16={err_16:?}")
        })
}

fn talk_npc(c: &mut C4WireClient, npc: &NpcInfoPacket) -> String {
    admin_teleport(c, npc.x, npc.y, npc.z);
    let since = c.next_seq();
    c.action(npc.object_id, npc.x, npc.y, npc.z, false)
        .expect("send Action select");
    c.pump(Duration::from_millis(80));
    c.action(npc.object_id, npc.x, npc.y, npc.z, false)
        .expect("send Action talk");
    let pkt = c
        .wait_packet(since, TEST_TIMEOUT, |p| p.opcode == Some(0x0f))
        .unwrap_or_else(|e| {
            panic!("expected NpcHtmlMessage(0x0f) talking to npc_id={}: {e}", npc.npc_id)
        });
    decode_npc_html_message(&pkt.body)
        .expect("decode NpcHtmlMessage")
        .html
}

fn send_bypass_html(c: &mut C4WireClient, cmd: &str) -> String {
    let since = c.next_seq();
    c.bypass(cmd).expect("send bypass");
    let pkt = c
        .wait_packet(since, TEST_TIMEOUT, |p| p.opcode == Some(0x0f))
        .unwrap_or_else(|e| panic!("expected NpcHtmlMessage(0x0f) for bypass '{cmd}': {e}"));
    decode_npc_html_message(&pkt.body)
        .expect("decode NpcHtmlMessage")
        .html
}

fn load_castle_specs(world: &LoadedWorldData) -> Vec<CastleSpec> {
    let mut specs = Vec::with_capacity(7);
    let push_spec = |id: u32,
                     name: &'static str,
                     herald_id: u32,
                     herald_pos: l2_siege_core::catalog_data::PosHead,
                     artifacts: Vec<CatalogArtifactDef>,
                     doors: &'static [CatalogDoorDef],
                     battlefield: &'static ZoneAreaDef,
                     castle_grounds: &'static ZoneAreaDef,
                     out: &mut Vec<CastleSpec>| {
        let svc = world
            .castle_services
            .castle(id)
            .unwrap_or_else(|| panic!("missing castle_services entry for castle {id} ({name})"));
        let ch = svc
            .npcs
            .iter()
            .find(|n| n.role == "chamberlain")
            .unwrap_or_else(|| panic!("missing chamberlain entry for castle {id} ({name})"));
        out.push(CastleSpec {
            id,
            name,
            herald_id: herald_id as i32,
            herald_pos: (
                herald_pos.loc_x.round() as i32,
                herald_pos.loc_y.round() as i32,
                herald_pos.loc_z.round() as i32,
            ),
            chamberlain_id: ch.npc_id as i32,
            chamberlain_pos: (ch.loc_x, ch.loc_y, ch.loc_z),
            artifacts,
            doors,
            battlefield,
            castle_grounds,
        });
    };

    push_spec(
        GLUDIO_DEF.id,
        GLUDIO_DEF.name,
        GLUDIO_DEF.herald.npc_id,
        GLUDIO_DEF.herald.position,
        vec![GLUDIO_DEF.artifact],
        GLUDIO_DEF.doors,
        &GLUDIO_DEF.battlefield,
        &GLUDIO_DEF.castle_grounds,
        &mut specs,
    );
    for def in CASTLE_DEFS {
        push_spec(
            def.id,
            def.name,
            def.herald.npc_id,
            def.herald.position,
            def.artifacts.to_vec(),
            def.doors,
            &def.battlefield,
            &def.castle_grounds,
            &mut specs,
        );
    }
    specs
}

#[test]
fn all_seven_c4_castles_live_tcp_matrix_and_c5_exclusion() {
    let world = LoadedWorldData::load_from_dir(&data_dir()).expect("load real C4 world data");
    let specs = load_castle_specs(&world);

    // 1. Exact 7 C4 castles only — Rune(8) and Schuttgart(9) MUST NOT exist.
    let ids: Vec<u32> = specs.iter().map(|s| s.id).collect();
    let names: Vec<&str> = specs.iter().map(|s| s.name).collect();
    assert_eq!(ids, vec![1, 2, 3, 4, 5, 6, 7], "exact C4 castle IDs 1..=7");
    assert_eq!(
        names,
        vec!["Gludio", "Dion", "Giran", "Oren", "Aden", "Innadril", "Goddard"],
        "exact 7 C4 castle names"
    );
    assert_eq!(
        world.castle_services.castles.len(),
        7,
        "castle_services must have exactly 7 castles"
    );
    assert!(castle_tax_schedule(8).is_none(), "Rune(8) must not have a C4 tax schedule");
    assert!(castle_tax_schedule(9).is_none(), "Schuttgart(9) must not have a C4 tax schedule");
    assert_eq!(
        territory_castle_id(RUNE_TOWN_SPOT.0, RUNE_TOWN_SPOT.1),
        None,
        "Rune Town must not map to a C4 castle territory"
    );
    assert!(
        !specs.iter().any(|s| {
            zone_contains(
                s.battlefield,
                f64::from(RUNE_TOWN_SPOT.0),
                f64::from(RUNE_TOWN_SPOT.1),
                -2_000.0,
            ) || zone_contains(
                s.castle_grounds,
                f64::from(RUNE_TOWN_SPOT.0),
                f64::from(RUNE_TOWN_SPOT.1),
                -2_000.0,
            )
        }),
        "Rune Town must be outside all 7 C4 castle siege/grounds zones"
    );

    // 2. Door uniqueness, bounds integrity, and siege zone boundary checks across all 7 castles.
    let mut all_door_ids = BTreeSet::new();
    let mut expected_doors_per_castle: BTreeMap<u32, usize> = BTreeMap::new();
    for spec in &specs {
        assert!(!spec.doors.is_empty(), "{} has no catalog doors", spec.name);
        assert!(!spec.artifacts.is_empty(), "{} has no Holy Artifact", spec.name);
        let door_set: BTreeSet<u32> = spec.doors.iter().map(|d| d.id).collect();
        expected_doors_per_castle.insert(spec.id, spec.doors.len());
        for d in spec.doors {
            assert!(
                all_door_ids.insert(d.id),
                "duplicate castle door id {} in {}",
                d.id,
                spec.name
            );
            assert!(d.hp > 0, "{} door {} must have positive HP", spec.name, d.id);
            assert!(
                d.bounds[0] <= d.bounds[3]
                    && d.bounds[1] <= d.bounds[4]
                    && d.bounds[2] <= d.bounds[5],
                "{} door {} has inverted bounds {:?}",
                spec.name,
                d.id,
                d.bounds
            );
            assert!(
                zone_contains(
                    spec.battlefield,
                    d.position.loc_x,
                    d.position.loc_y,
                    d.position.loc_z
                ),
                "{} door {} outside battlefield zone",
                spec.name,
                d.id
            );
        }
        for art in &spec.artifacts {
            assert!(
                zone_contains(
                    spec.battlefield,
                    art.position.loc_x,
                    art.position.loc_y,
                    art.position.loc_z
                ),
                "{} artifact {} outside battlefield zone",
                spec.name,
                art.npc_id
            );
            assert!(
                zone_contains(
                    spec.castle_grounds,
                    art.position.loc_x,
                    art.position.loc_y,
                    art.position.loc_z
                ),
                "{} artifact {} outside castle_grounds zone",
                spec.name,
                art.npc_id
            );
            for req in art.required_doors {
                assert!(
                    door_set.contains(req),
                    "{} artifact {} requires missing door {}",
                    spec.name,
                    art.npc_id,
                    req
                );
            }
            assert!(
                !zone_contains(
                    spec.battlefield,
                    art.position.loc_x + 50_000.0,
                    art.position.loc_y + 50_000.0,
                    art.position.loc_z
                ),
                "{} battlefield falsely contains point +50k away",
                spec.name
            );
            for other in &specs {
                if other.id != spec.id {
                    assert!(
                        !zone_contains(
                            other.battlefield,
                            art.position.loc_x,
                            art.position.loc_y,
                            art.position.loc_z
                        ),
                        "{} artifact {} overlaps {} battlefield",
                        spec.name,
                        art.npc_id,
                        other.name
                    );
                }
            }
        }
        assert!(
            zone_contains(
                spec.castle_grounds,
                f64::from(spec.chamberlain_pos.0),
                f64::from(spec.chamberlain_pos.1),
                f64::from(spec.chamberlain_pos.2)
            ),
            "{} chamberlain {} outside castle_grounds",
            spec.name,
            spec.chamberlain_id
        );
    }
    assert_eq!(
        all_door_ids.len(),
        80,
        "expected 80 total C4 castle doors across 7 castles"
    );
    assert_eq!(
        expected_doors_per_castle,
        BTreeMap::from([(1, 9), (2, 9), (3, 9), (4, 9), (5, 20), (6, 9), (7, 15)])
    );
    assert_eq!(
        specs[6].artifacts.len(),
        2,
        "Goddard(7) must have dual Holy Artifacts (12831, 12832)"
    );

    // 3. Peacetime live TCP matrix across ALL 7 castles.
    let future_start = format_utc_iso(now_epoch_ms() + 3_600_000 * 48);
    let peace_ini = base_ini(&format!(
        "[Sieges]\nenabled = true\nbotSieges = false\n\
         intervalDays = 14\nregistrationLeadMinutes = 60\ndurationMinutes = 120\n\
         doorHpScale = 0.002\nsealCastMs = 1500\n\
         gludioFirstStartAt = {future_start}\n\
         dionFirstStartAt = {future_start}\n\
         giranFirstStartAt = {future_start}\n\
         orenFirstStartAt = {future_start}\n\
         adenFirstStartAt = {future_start}\n\
         innadrilFirstStartAt = {future_start}\n\
         goddardFirstStartAt = {future_start}\n"
    ));
    let mut harness = ServerHarness::spawn_custom(
        &repo_root(),
        &server_bin(),
        HarnessOptions {
            data_dir: Some(data_dir()),
            ini_content: Some(peace_ini),
            require_observer: false,
            temp_prefix: "l2-w6-castles-peace-",
            ..HarnessOptions::default()
        },
        STARTUP_TIMEOUT,
        &harness_env(),
    )
    .expect("spawn peacetime castle matrix server");
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();

    let (mut c, _actor_id) = login_or_create(game_port, "headless_1", "CastleProbe");

    let mut observed_doors = BTreeSet::new();
    for spec in &specs {
        // Herald live spawn + dialog + clanless registration negative control.
        let herald = find_npc_at(&mut c, spec.herald_id, spec.herald_pos);
        let h_html = talk_npc(&mut c, &herald);
        let expected_h_title = format!("{} Castle Siege", spec.name);
        assert!(
            h_html.contains(&expected_h_title)
                && h_html.contains("Next siege:")
                && h_html.contains("Registration closes:"),
            "{} Herald({}) HTML missing expected siege status: {h_html}",
            spec.name,
            spec.herald_id
        );
        let h_neg = send_bypass_html(&mut c, "castle-siege attack");
        assert!(
            h_neg.to_ascii_lowercase().contains("clan leader")
                || h_neg.to_ascii_lowercase().contains("level 4"),
            "{} Herald allowed clanless attack bypass: {h_neg}",
            spec.name
        );

        // Chamberlain live spawn + dialog + tax/fees + non-owner negative controls.
        let ch = find_npc_at(&mut c, spec.chamberlain_id, spec.chamberlain_pos);
        let ch_html = talk_npc(&mut c, &ch);
        let sched = castle_tax_schedule(spec.id).expect("C4 tax schedule");
        let expected_ch_title = format!("{} Castle Chamberlain", spec.name);
        assert!(
            ch_html.contains(&expected_ch_title)
                && ch_html.contains(&format!("Tax rate: {STARTING_TAX_PCT}% (limit: 15%)"))
                && ch_html.contains(&format!("C4 schedule: sysget {}%, tribute", sched.sysget_rate))
                && ch_html.contains("Upgrade Teleport Lv.1 (7000 Adena/week)")
                && ch_html.contains("Upgrade Support Lv.1 (7000 Adena/day)")
                && ch_html.contains("Upgrade HP Recovery Lv.1 (1000 Adena/day)")
                && ch_html.contains("Upgrade MP Recovery Lv.1 (2000 Adena/day)")
                && ch_html.contains("Upgrade EXP Recovery Lv.1 (9000 Adena/day)")
                && ch_html.contains("Open Castle Gates")
                && ch_html.contains("Close Castle Gates"),
            "{} Chamberlain({}) HTML missing expected tax/fees/controls: {ch_html}",
            spec.name,
            spec.chamberlain_id
        );
        let fee_neg = send_bypass_html(&mut c, "castle-chamberlain func_buy 1 1");
        assert!(
            fee_neg.contains(CHAMBERLAIN_OWNER_ERR),
            "{} Chamberlain did not reject non-owner func_buy with exact guard message: {fee_neg}",
            spec.name
        );
        let tax_neg = send_bypass_html(&mut c, "castle-chamberlain tax 0");
        assert!(
            tax_neg.contains(CHAMBERLAIN_OWNER_ERR),
            "{} Chamberlain did not reject non-owner tax change with exact guard message: {tax_neg}",
            spec.name
        );
        assert_eq!(
            castle_functions_count_ro(&db_path, spec.id),
            0,
            "{} non-owner func_buy unexpectedly mutated castle_functions",
            spec.name
        );
        assert_ne!(
            castle_tax_ro(&db_path, spec.id),
            Some(0),
            "{} non-owner tax 0 unexpectedly mutated castle tax",
            spec.name
        );
        let ch_after = talk_npc(&mut c, &ch);
        assert!(
            ch_after.contains(&format!("Tax rate: {STARTING_TAX_PCT}% (limit: 15%)"))
                && ch_after.contains("Teleport stage: 0"),
            "{} Chamberlain state changed after rejected non-owner bypasses: {ch_after}",
            spec.name
        );

        // Live DoorInfo (0x4c) check covering EVERY catalog door across this castle.
        let mut visited_spots: Vec<(i32, i32, i32)> = Vec::new();
        let mut castle_seen = BTreeSet::new();
        for d in spec.doors {
            if castle_seen.contains(&d.id) {
                continue;
            }
            let pos = (
                d.position.loc_x.round() as i32,
                d.position.loc_y.round() as i32,
                d.position.loc_z.round() as i32,
            );
            if visited_spots
                .iter()
                .any(|&(vx, vy, _)| dist_2d(vx, vy, pos.0, pos.1) < 300.0)
            {
                continue;
            }
            visited_spots.push(pos);
            let seq = c.next_seq();
            admin_teleport(&mut c, pos.0, pos.1, pos.2);
            let statuses = door_statuses_from(&c, seq);
            for pkt in door_infos_from(&c, seq) {
                let status = statuses
                    .iter()
                    .find(|s| s.object_id == pkt.object_id && s.door_id == pkt.door_id)
                    .unwrap_or_else(|| {
                        panic!(
                            "{} door {} (oid {}) missing matching DoorStatusUpdate(0x4d)",
                            spec.name, pkt.door_id, pkt.object_id
                        )
                    });
                assert!(
                    status.max_hp > 0,
                    "{} door {} reported non-positive max_hp {}",
                    spec.name,
                    pkt.door_id,
                    status.max_hp
                );
                let did = pkt.door_id as u32;
                assert_ne!(did, 99_999_999, "impossible bogus door id observed");
                castle_seen.insert(did);
                observed_doors.insert(did);
            }
        }
        let missing: Vec<u32> = spec
            .doors
            .iter()
            .map(|d| d.id)
            .filter(|id| !castle_seen.contains(id))
            .collect();
        assert!(
            missing.is_empty(),
            "{} missing live DoorInfo(0x4c) for doors {missing:?}",
            spec.name
        );
    }
    assert_eq!(
        observed_doors, all_door_ids,
        "live DoorInfo(0x4c) set must match all 80 catalog doors across 7 C4 castles"
    );

    // 4. Real Lv4 clan Herald registration positive control on Gludio (1).
    admin_set_level(&mut c, 10);
    admin_give_adena(&mut c, "CastleProbe", 5_000_000);
    admin_give_sp(&mut c, "CastleProbe", 5_000_000);
    admin_give_item(&mut c, "CastleProbe", 1419, 1); // Blood Mark for clan Lv3
    admin_give_item(&mut c, "CastleProbe", 3874, 1); // Alliance Manifesto for clan Lv4
    let bitz = find_npc_at(&mut c, GRAND_MASTER_BITZ_ID, GRAND_MASTER_BITZ_SPOT);
    let _ = talk_npc(&mut c, &bitz);
    let _ = send_bypass_html(&mut c, "clan create MatrixClan");
    for _ in 1..=4 {
        let _ = send_bypass_html(&mut c, "clan level-up");
    }
    let clan_id = clan_id_ro(&db_path, "MatrixClan").expect("MatrixClan persisted in SQLite");
    let gludio_herald = find_npc_at(&mut c, specs[0].herald_id, specs[0].herald_pos);
    let _ = talk_npc(&mut c, &gludio_herald);
    let reg_html = send_bypass_html(&mut c, "castle-siege attack");
    assert!(
        reg_html.contains("MatrixClan") && reg_html.contains("Your registration:"),
        "Lv4 clan failed to register at Gludio Herald: {reg_html}"
    );
    assert!(
        castle_has_reg_ro(&db_path, 1, clan_id),
        "Gludio registration missing in SQLite"
    );

    // Live C5 exclusion negative controls WITH clan_id > 0 (avoids clanless ActionFailed masking),
    // paired with a positive control on valid C4 castle Gludio (1).
    admin_castle_owner_expect_fail(&mut c, 8);
    admin_castle_owner_expect_fail(&mut c, 9);
    open_admin(&mut c);
    let pos_owner_html = send_bypass_html(&mut c, "admin-castle-owner 1 10");
    let expected_owner_msg = format!("Castle 1 assigned to clan {clan_id} (tax 10%).");
    assert!(
        pos_owner_html.contains(&expected_owner_msg),
        "positive control admin-castle-owner 1 10 failed: expected {expected_owner_msg:?}, got {pos_owner_html}"
    );
    assert_eq!(
        castle_owner_ro(&db_path, 1),
        Some(clan_id),
        "Gludio ownerClanId not persisted by admin-castle-owner 1 10"
    );
    assert_eq!(
        castle_tax_ro(&db_path, 1),
        Some(10),
        "Gludio residence.tax not persisted by admin-castle-owner 1 10"
    );
    let gludio_ch = find_npc_at(&mut c, specs[0].chamberlain_id, specs[0].chamberlain_pos);
    let gludio_ch_html = talk_npc(&mut c, &gludio_ch);
    assert!(
        gludio_ch_html.contains("Tax rate: 10% (limit: 15%)"),
        "Gludio Chamberlain did not reflect positive control owner/tax=10%: {gludio_ch_html}"
    );

    c.logout_graceful(Duration::from_secs(2));
    let _ = harness.stop_strict("peacetime castle matrix");

    // 5. Active-siege phase: start ALL 7 castles simultaneously & verify ALL 8 Holy Artifacts live.
    let active_start = format_utc_iso(now_epoch_ms() + 3_000);
    let active_ini = base_ini(&format!(
        "[Sieges]\nenabled = true\nbotSieges = false\n\
         intervalDays = 14\nregistrationLeadMinutes = 0\ndurationMinutes = 30\n\
         doorHpScale = 0.002\nsealCastMs = 1500\n\
         gludioFirstStartAt = {active_start}\n\
         dionFirstStartAt = {active_start}\n\
         giranFirstStartAt = {active_start}\n\
         orenFirstStartAt = {active_start}\n\
         adenFirstStartAt = {active_start}\n\
         innadrilFirstStartAt = {active_start}\n\
         goddardFirstStartAt = {active_start}\n"
    ));
    let mut active_harness = ServerHarness::spawn_custom(
        &repo_root(),
        &server_bin(),
        HarnessOptions {
            data_dir: Some(data_dir()),
            ini_content: Some(active_ini),
            require_observer: false,
            temp_prefix: "l2-w6-castles-active-",
            ..HarnessOptions::default()
        },
        STARTUP_TIMEOUT,
        &harness_env(),
    )
    .expect("spawn active-siege castle matrix server");
    let (mut ca, _aid) = login_or_create(active_harness.game_port(), "headless_2", "SiegeArtProbe");

    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        let gh = find_npc_at(&mut ca, specs[0].herald_id, specs[0].herald_pos);
        let html = talk_npc(&mut ca, &gh);
        if html.contains("Siege active until") {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Gludio siege did not activate in time: {html}"
        );
        std::thread::sleep(Duration::from_millis(500));
    }

    let mut seen_artifacts = 0usize;
    for spec in &specs {
        let h = find_npc_at(&mut ca, spec.herald_id, spec.herald_pos);
        let html = talk_npc(&mut ca, &h);
        assert!(
            html.contains("Siege active until"),
            "{} siege did not activate: {html}",
            spec.name
        );
        for art in &spec.artifacts {
            let pos = (
                art.position.loc_x.round() as i32,
                art.position.loc_y.round() as i32,
                art.position.loc_z.round() as i32,
            );
            let live_art = find_siege_npc_at(&mut ca, art.npc_id as i32, pos);
            let want_npc_id = 1_000_000 + art.npc_id as i32;
            // Matches `siege::build_structure_template` fallback when an artifact template is absent from `npc_templates`.
            let (want_radius, want_height) = world
                .npc_templates
                .get(&art.npc_id)
                .map_or((15.0, 35.0), |t| (t.radius, t.size));
            let dist = dist_2d(live_art.x, live_art.y, pos.0, pos.1);
            assert!(
                live_art.object_id > 0
                    && live_art.npc_id == want_npc_id
                    && live_art.name.is_empty()
                    && !live_art.is_attackable
                    && dist <= 5.0
                    && (live_art.z - pos.2).abs() <= 20
                    && live_art.heading == (art.position.head & 0xffff)
                    && (live_art.move_speed_mult - 1.0).abs() < 1e-9
                    && (live_art.attack_speed_mult - 1.0).abs() < 1e-9
                    && (live_art.collision_radius - want_radius).abs() < 1e-9
                    && (live_art.collision_height - want_height).abs() < 1e-9
                    && live_art.max_hp == 0
                    && live_art.cur_hp == 0
                    && live_art.unit_kind == SIEGE_UNIT_KIND_HOLY_ARTIFACT
                    && live_art.show_name == 0,
                "{} Holy Artifact {} SiegeNpcInfo(0x8c) mismatch: live={live_art:?} want_npc_id={want_npc_id} want_pos={pos:?} want_head={} want_radius={want_radius} want_height={want_height} dist={dist:.1}",
                spec.name,
                art.npc_id,
                art.position.head & 0xffff
            );
            seen_artifacts += 1;
        }
    }
    assert_eq!(seen_artifacts, 8, "expected 8 Holy Artifacts across 7 C4 castles");
    ca.logout_graceful(Duration::from_secs(2));
    let _ = active_harness.stop_strict("active siege castle matrix");
}

struct EpicSpec {
    boss_id: u32,
    name: &'static str,
    level: i32,
    max_hp: f64,
    max_mp: f64,
    p_atk: f64,
    p_def: f64,
    m_atk: f64,
    m_def: f64,
    walk_spd: i32,
    run_spd: i32,
    respawn_hours: (u32, u32),
    jewel_id: u32,
    jewel_name: &'static str,
    jewel_slot: u32,
    jewel_m_def: f64,
    jewel_max_mp: f64,
    jewel_price: i64,
    jewel_skill_id: i32,
    drop_chance: f64,
    spots: &'static [(i32, i32, i32)],
}

const ALL_SEVEN_EPICS: &[EpicSpec] = &[
    EpicSpec {
        boss_id: QUEEN_ANT_SELF_ID,
        name: "Queen Ant",
        level: 40,
        max_hp: 229_898.0,
        max_mp: 667.0,
        p_atk: 329.0,
        p_def: 1_615.0,
        m_atk: 77.0,
        m_def: 655.0,
        walk_spd: 129,
        run_spd: 372,
        respawn_hours: (36, 17),
        jewel_id: 6660,
        jewel_name: "Ring of Queen Ant",
        jewel_slot: 4,
        jewel_m_def: 48.0,
        jewel_max_mp: 21.0,
        jewel_price: 616_000,
        jewel_skill_id: 3562,
        drop_chance: 30.0,
        spots: &[(-21_610, 181_594, -5_734)],
    },
    EpicSpec {
        boss_id: CORE_SELF_ID,
        name: "Core",
        level: 50,
        max_hp: 162_561.0,
        max_mp: 575.0,
        p_atk: 535.0,
        p_def: 2_226.0,
        m_atk: 500.0,
        m_def: 904.0,
        walk_spd: 1,
        run_spd: 1,
        respawn_hours: (60, 23),
        jewel_id: 6662,
        jewel_name: "Ring of Core",
        jewel_slot: 4,
        jewel_m_def: 48.0,
        jewel_max_mp: 21.0,
        jewel_price: 870_000,
        jewel_skill_id: 3563,
        drop_chance: 30.0,
        spots: &[(17_726, 108_915, -6_480)],
    },
    EpicSpec {
        boss_id: ORFEN_SELF_ID,
        name: "Orfen",
        level: 50,
        max_hp: 325_124.0,
        max_mp: 1_660.0,
        p_atk: 553.0,
        p_def: 2_226.0,
        m_atk: 124.0,
        m_def: 904.0,
        walk_spd: 97,
        run_spd: 372,
        respawn_hours: (48, 20),
        jewel_id: 6661,
        jewel_name: "Earring of Orfen",
        jewel_slot: 1,
        jewel_m_def: 71.0,
        jewel_max_mp: 31.0,
        jewel_price: 1_300_000,
        jewel_skill_id: 3560,
        drop_chance: 30.0,
        spots: &[
            (55_024, 17_368, -5_412),
            (53_504, 21_248, -5_496),
            (53_248, 24_576, -5_272),
        ],
    },
    EpicSpec {
        boss_id: ZAKEN_SELF_ID,
        name: "Zaken",
        level: 60,
        max_hp: 858_518.0,
        max_mp: 1_975.0,
        p_atk: 7_273.0,
        p_def: 2_951.0,
        m_atk: 19_762.0,
        m_def: 1_197.0,
        walk_spd: 68,
        run_spd: 275,
        respawn_hours: (60, 20),
        jewel_id: 6659,
        jewel_name: "Zaken's Earring",
        jewel_slot: 1,
        jewel_m_def: 71.0,
        jewel_max_mp: 31.0,
        jewel_price: 2_590_000,
        jewel_skill_id: 3559,
        drop_chance: 100.0,
        spots: &[(55_275, 218_880, -3_217)],
    },
    EpicSpec {
        boss_id: BAIUM_SELF_ID,
        name: "Baium",
        level: 75,
        max_hp: 790_857.0,
        max_mp: 3_347.0,
        p_atk: 6_559.0,
        p_def: 6_282.0,
        m_atk: 4_378.0,
        m_def: 4_601.0,
        walk_spd: 129,
        run_spd: 194,
        respawn_hours: (168, 48),
        jewel_id: 6658,
        jewel_name: "Ring of Baium",
        jewel_slot: 4,
        jewel_m_def: 48.0,
        jewel_max_mp: 21.0,
        jewel_price: 1_730_000,
        jewel_skill_id: 3561,
        drop_chance: 100.0,
        spots: &[(115_213, 16_623, 10_080)],
    },
    EpicSpec {
        boss_id: ANTHARAS_SELF_ID,
        name: "Antharas",
        level: 79,
        max_hp: 13_090_000.0,
        max_mp: 22_197.78,
        p_atk: 13_308.62,
        p_def: 8_064.0,
        m_atk: 28_099.48,
        m_def: 1_641.02,
        walk_spd: 81,
        run_spd: 301,
        respawn_hours: (264, 72),
        jewel_id: 6656,
        jewel_name: "Earring of Antharas",
        jewel_slot: 1,
        jewel_m_def: 71.0,
        jewel_max_mp: 31.0,
        jewel_price: 3_700_000,
        jewel_skill_id: 3558,
        drop_chance: 100.0,
        spots: &[(185_708, 114_298, -8_221)],
    },
    EpicSpec {
        boss_id: VALAKAS_SELF_ID,
        name: "Valakas",
        level: 85,
        max_hp: 16_660_000.0,
        max_mp: 22_197.0,
        p_atk: 14_375.0,
        p_def: 7_999.0,
        m_atk: 36_620.0,
        m_def: 1_999.0,
        walk_spd: 194,
        run_spd: 486,
        respawn_hours: (264, 72),
        jewel_id: 6657,
        jewel_name: "Necklace of Valakas",
        jewel_slot: 3,
        jewel_m_def: 95.0,
        jewel_max_mp: 42.0,
        jewel_price: 4_940_000,
        jewel_skill_id: 3557,
        drop_chance: 100.0,
        spots: &[(212_852, -114_842, -1_632)],
    },
];

fn find_boss_live(c: &mut C4WireClient, boss: &EpicSpec) -> NpcInfoPacket {
    for &(bx, by, bz) in boss.spots {
        let since = c.next_seq();
        admin_teleport(c, bx, by, bz);
        c.pump(Duration::from_millis(250));
        if let Some(info) = npc_infos_from(c, since)
            .into_iter()
            .find(|n| n.npc_id == 1_000_000 + boss.boss_id as i32)
        {
            return info;
        }
    }
    panic!(
        "Grand Boss {} ({}) did not spawn alive at {:?}",
        boss.name, boss.boss_id, boss.spots
    );
}

#[test]
fn all_seven_grand_epic_bosses_live_tcp_matrix_and_respawn_persistence() {
    let world = LoadedWorldData::load_from_dir(&data_dir()).expect("load real C4 world data");

    // 1. Canonical template, stats, drop table, epic jewel, and respawn schedule checks for all 7 bosses.
    assert_eq!(ALL_SEVEN_EPICS.len(), 7);
    assert_eq!(grand_boss_respawn_hours(12_002), None, "minion 12002 is not a Grand Boss");
    assert_eq!(grand_boss_respawn_hours(20_001), None, "ordinary mob 20001 is not a Grand Boss");

    for spec in ALL_SEVEN_EPICS {
        let tmpl = world
            .npc_templates
            .get(&spec.boss_id)
            .unwrap_or_else(|| {
                panic!("missing loaded template for {} ({})", spec.name, spec.boss_id)
            });
        assert_eq!(tmpl.name, spec.name);
        assert_eq!(tmpl.kind, "Boss");
        assert!(tmpl.raid_boss, "{} ({}) must have raid_boss=true", spec.name, spec.boss_id);
        assert_eq!(tmpl.level, spec.level, "{} level", spec.name);
        assert!((tmpl.max_hp - spec.max_hp).abs() <= 1.0, "{} max_hp: {}", spec.name, tmpl.max_hp);
        assert!((tmpl.max_mp - spec.max_mp).abs() <= 1.0, "{} max_mp: {}", spec.name, tmpl.max_mp);
        assert!((tmpl.p_atk - spec.p_atk).abs() <= 1.0, "{} p_atk: {}", spec.name, tmpl.p_atk);
        assert!((tmpl.p_def - spec.p_def).abs() <= 1.0, "{} p_def: {}", spec.name, tmpl.p_def);
        assert!((tmpl.m_atk - spec.m_atk).abs() <= 1.0, "{} m_atk: {}", spec.name, tmpl.m_atk);
        assert!((tmpl.m_def - spec.m_def).abs() <= 1.0, "{} m_def: {}", spec.name, tmpl.m_def);
        assert_eq!(tmpl.walk_spd, spec.walk_spd, "{} walk_spd", spec.name);
        assert_eq!(tmpl.run_spd, spec.run_spd, "{} run_spd", spec.name);
        assert_eq!(tmpl.strong_type_max_hp_mul, 1.0, "{} must not double-scale HP", spec.name);

        assert_eq!(
            grand_boss_respawn_hours(spec.boss_id),
            Some(spec.respawn_hours),
            "{} respawn_hours",
            spec.name
        );
        let (base_h, bias_h) = spec.respawn_hours;
        assert_eq!(
            compute_grand_boss_respawn_delay_ms(spec.boss_id, 0.0),
            Some(u64::from(base_h - bias_h) * 3_600_000)
        );
        assert_eq!(
            compute_grand_boss_respawn_delay_ms(spec.boss_id, 0.999_999),
            Some(u64::from(base_h + bias_h) * 3_600_000)
        );

        let has_spawn = world
            .npc_spawns
            .iter()
            .any(|area| area.spawns.iter().any(|s| s.self_id == spec.boss_id));
        assert!(has_spawn, "{} ({}) missing from loaded npc_spawns", spec.name, spec.boss_id);

        let rw = world
            .static_world
            .get_reward(spec.boss_id)
            .unwrap_or_else(|| panic!("missing reward table for {} ({})", spec.name, spec.boss_id));
        let matching_groups: Vec<_> = rw
            .rewards
            .iter()
            .filter(|g| g.items.iter().any(|i| i.item_id == spec.jewel_id))
            .collect();
        assert_eq!(
            matching_groups.len(),
            1,
            "{} must have exactly 1 reward group for epic jewel {}",
            spec.name,
            spec.jewel_id
        );
        let grp = matching_groups[0];
        assert!(grp.epic, "{} jewel {} group must set epic=true", spec.name, spec.jewel_id);
        assert!((grp.overall - spec.drop_chance).abs() < 1e-9, "{} drop overall", spec.name);
        assert!(
            grp.items.iter().any(|i| {
                i.item_id == spec.jewel_id
                    && i.min == 1
                    && i.max == 1
                    && (i.chance - 100.0).abs() < 1e-9
            }),
            "{} jewel {} entry mismatch",
            spec.name,
            spec.jewel_id
        );

        let item = world.static_world.get_item(spec.jewel_id).unwrap_or_else(|| {
            panic!("missing item template for {} ({})", spec.jewel_name, spec.jewel_id)
        });
        assert_eq!(item.slot, spec.jewel_slot, "{} slot", spec.jewel_name);
        assert!((item.m_def - spec.jewel_m_def).abs() < 1e-6, "{} m_def", spec.jewel_name);
        assert!((item.max_mp - spec.jewel_max_mp).abs() < 1e-6, "{} max_mp", spec.jewel_name);
        let wire = world
            .item_wire
            .get(&spec.jewel_id)
            .unwrap_or_else(|| panic!("missing item_wire for {}", spec.jewel_name));
        assert_eq!(wire.name, spec.jewel_name);
        assert_eq!(wire.slot, spec.jewel_slot);
        assert!(!wire.stackable, "{} must be non-stackable", spec.jewel_name);
        assert!((wire.mass - 150.0).abs() < 1e-6);
        assert_eq!(wire.price as i64, spec.jewel_price, "{} price", spec.jewel_name);
        assert!(
            ITEM_SKILLS
                .iter()
                .any(|s| s.self_id == spec.jewel_id as i32 && s.skill_id == spec.jewel_skill_id),
            "{} ({}) missing equipment skill {}",
            spec.jewel_name,
            spec.jewel_id,
            spec.jewel_skill_id
        );
    }

    // 2. Live TCP subprocess matrix: alive spawns, Attack (0x05), Raid Curse (4515) neg/pos boundary, restart sanity.
    let mut harness = ServerHarness::spawn_custom(
        &repo_root(),
        &server_bin(),
        HarnessOptions {
            data_dir: Some(data_dir()),
            ini_content: Some(base_ini("[Sieges]\nenabled = false\n")),
            require_observer: false,
            temp_prefix: "l2-w6-epics-",
            ..HarnessOptions::default()
        },
        STARTUP_TIMEOUT,
        &harness_env(),
    )
    .expect("spawn grand epic matrix server");
    let game_port = harness.game_port();
    let db_path = harness.db_path().to_path_buf();

    let (mut lv_ok, lv_ok_id) = login_or_create(game_port, "headless_3", "EpicHitProbe");
    let (mut lv78, mut lv78_id) = login_or_create(game_port, "headless_4", "EpicLv78Probe");
    admin_set_level(&mut lv78, 78);

    for spec in ALL_SEVEN_EPICS {
        let safe_level = (spec.level + 8).min(78) as u32;
        admin_set_level(&mut lv_ok, safe_level);
        let boss_live = find_boss_live(&mut lv_ok, spec);
        assert!(
            boss_live.attackable && !boss_live.dead,
            "{} must be alive and attackable",
            spec.name
        );

        lv_ok
            .action(boss_live.object_id, boss_live.x, boss_live.y, boss_live.z, false)
            .expect("select boss");
        lv_ok.pump(Duration::from_millis(80));
        let seq_pos = lv_ok.next_seq();
        lv_ok
            .attack(boss_live.object_id, boss_live.x, boss_live.y, boss_live.z, false)
            .expect("attack boss");
        let saw_attack = lv_ok
            .wait_packet(seq_pos, Duration::from_secs(10), |p| {
                p.opcode == Some(0x05)
                    && p.body.len() >= 9
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == lv_ok_id
                    && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]])
                        == boss_live.object_id
            })
            .is_ok();
        let cursed_pos = lv_ok.packets_from(seq_pos).any(|p| {
            p.opcode == Some(0x7f)
                && decode_abnormal_status_entries(&p.body)
                    .is_ok_and(|e| e.iter().any(|x| x.0 == RAID_CURSE_SKILL_ID))
        });
        assert!(
            saw_attack && !cursed_pos,
            "{} Lv{safe_level} positive attack failed: saw_attack={saw_attack}, cursed={cursed_pos}",
            spec.name
        );
        // Move immediately out of boss melee range so retaliation cannot kill the probe
        // while the other client runs subsequent checks/relogins.
        admin_teleport(&mut lv_ok, SAFE_PEACE_SPOT.0, SAFE_PEACE_SPOT.1, SAFE_PEACE_SPOT.2);

        let boss_for_78 = find_boss_live(&mut lv78, spec);
        lv78.action(
            boss_for_78.object_id,
            boss_for_78.x,
            boss_for_78.y,
            boss_for_78.z,
            false,
        )
        .expect("lv78 select boss");
        lv78.pump(Duration::from_millis(80));
        let seq_78 = lv78.next_seq();
        lv78.attack(
            boss_for_78.object_id,
            boss_for_78.x,
            boss_for_78.y,
            boss_for_78.z,
            false,
        )
        .expect("lv78 attack boss");
        if 78 > spec.level + 8 {
            let saw_curse = lv78
                .wait_packet(seq_78, Duration::from_secs(8), |p| {
                    p.opcode == Some(0x7f)
                        && decode_abnormal_status_entries(&p.body)
                            .is_ok_and(|e| e.iter().any(|x| x.0 == RAID_CURSE_SKILL_ID))
                })
                .is_ok();
            lv78.pump(Duration::from_millis(150));
            let swung = lv78.packets_from(seq_78).any(|p| {
                p.opcode == Some(0x05)
                    && p.body.len() >= 9
                    && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]]) == lv78_id
                    && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]])
                        == boss_for_78.object_id
            });
            assert!(
                saw_curse && !swung,
                "{} (Lv{}) Lv78 Raid Curse(4515) negative control failed: saw_curse={saw_curse}, swung={swung}",
                spec.name,
                spec.level
            );
            lv78.logout_graceful(Duration::from_secs(2));
            let idx = spec.boss_id % 1000;
            let acc = format!("headless_c{idx}");
            let cname = format!("CurseProbe{idx}");
            let (fresh, fresh_id) = login_or_create(game_port, &acc, &cname);
            lv78 = fresh;
            lv78_id = fresh_id;
            admin_set_level(&mut lv78, 78);
        } else {
            let saw_attack_78 = lv78
                .wait_packet(seq_78, Duration::from_secs(10), |p| {
                    p.opcode == Some(0x05)
                        && p.body.len() >= 9
                        && i32::from_le_bytes([p.body[1], p.body[2], p.body[3], p.body[4]])
                            == lv78_id
                        && i32::from_le_bytes([p.body[5], p.body[6], p.body[7], p.body[8]])
                            == boss_for_78.object_id
                })
                .is_ok();
            let cursed_78 = lv78.packets_from(seq_78).any(|p| {
                p.opcode == Some(0x7f)
                    && decode_abnormal_status_entries(&p.body)
                        .is_ok_and(|e| e.iter().any(|x| x.0 == RAID_CURSE_SKILL_ID))
            });
            assert!(
                saw_attack_78 && !cursed_78,
                "{} (Lv{}) Lv78 high-level boundary failed: saw_attack={saw_attack_78}, cursed={cursed_78}",
                spec.name,
                spec.level
            );
            admin_teleport(&mut lv78, SAFE_PEACE_SPOT.0, SAFE_PEACE_SPOT.1, SAFE_PEACE_SPOT.2);
        }
    }

    assert!(
        read_raid_boss_respawns_ro(&db_path).is_empty(),
        "alive Grand Bosses must not have rows in raid_boss_state"
    );

    lv_ok.logout_graceful(Duration::from_secs(2));
    lv78.logout_graceful(Duration::from_secs(2));

    harness
        .restart(STARTUP_TIMEOUT)
        .expect("restart grand epic server");
    let (mut c_re, _) = login_or_create(harness.game_port(), "headless_3", "EpicHitProbe");
    for spec in ALL_SEVEN_EPICS {
        let boss_re = find_boss_live(&mut c_re, spec);
        assert!(
            boss_re.attackable && !boss_re.dead,
            "{} missing or dead after restart",
            spec.name
        );
        admin_teleport(&mut c_re, SAFE_PEACE_SPOT.0, SAFE_PEACE_SPOT.1, SAFE_PEACE_SPOT.2);
    }
    c_re.logout_graceful(Duration::from_secs(2));
    let _ = harness.stop_strict("grand epic matrix");
}
