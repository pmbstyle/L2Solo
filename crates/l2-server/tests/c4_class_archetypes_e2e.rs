#![forbid(unsafe_code)]
//! Wave 6 live TCP E2E matrix covering all 5 C4 races (9 starter classes) and
//! core 1st -> 2nd -> 3rd class C4 archetypes (Lv 1..=78) with zero SQL writes.
//!
//! Runs against freshly bootstrapped isolated zero-bot `l2-server` subprocesses
//! (`autoLearnSkills = false`, `autoClassMaster = false`, ephemeral ports,
//! isolated geodata-free environment) and verifies canonical C4 base stats,
//! derived vitals/combat stats, promotion level/parent gates, Temple Priest
//! class transfers, NPC skill-trainer SP/spellbook requirements, cast/reuse
//! timings, MP/HP/item consumption, and live skill execution with positive and
//! negative controls.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use l2_base_c4_verifier::server_harness::{base_game_ini_content, HarnessOptions, ServerHarness};
use l2_base_c4_verifier::wire_client::{
    decode_abnormal_status_entries, decode_acquire_skill_info, decode_acquire_skill_list,
    decode_items_list, decode_npc_html_message, decode_npc_info, decode_skills_list,
    decode_social_action, decode_status_update, decode_system_message, decode_user_info,
    C4WireClient, ItemListEntry, LoggedPacket, UserInfoPacket,
};
use l2_c4_protocol::wire::{PacketReader, PacketWriter};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const IO_TIMEOUT: Duration = Duration::from_secs(8);
const CAST_WAIT_TIMEOUT: Duration = Duration::from_secs(40);

const HIGH_PRIEST_SYLVAIN_ID: u32 = 7070;
const SPOIL_MOB_ID: u32 = 1; // Gremlin (Lv1, 41 HP, 100%-overall spoil group for Spoil lv1)
const TANKY_MOB_ID: u32 = 707; // Lord Ishka (Lv66, 14186 HP)
const ARENA_X: i32 = -90_600;
const ARENA_Y: i32 = 248_250;
const ARENA_Z: i32 = -3_568;

// Core C4 item IDs (public C4 catalog).
const ITEM_CLUB: u32 = 4;
const ITEM_SHORT_SPEAR: u32 = 15;
const ITEM_DAGGER: u32 = 10;
const ITEM_SHORT_BOW: u32 = 13;
const ITEM_WOODEN_ARROW: u32 = 17;
const ITEM_CRYSTAL_D: u32 = 1458;
const ITEM_CRYSTAL_C: u32 = 1459;
const ITEM_RECIPE_WOODEN_ARROW: u32 = 1666;
const ITEM_STEM: u32 = 1864;
const ITEM_IRON_ORE: u32 = 1869;
const ITEM_SPIRIT_ORE: u32 = 3031;

const BOOK_MIGHT: u32 = 1048;
const BOOK_BATTLE_HEAL: u32 = 1050;
const BOOK_SHIELD: u32 = 1058;
const BOOK_SUMMON_KAT: u32 = 1403;
const BOOK_SUMMON_MECH_GOLEM: u32 = 3038;
const BOOK_PROMINENCE: u32 = 3076;
const BOOK_GREATER_HEAL: u32 = 3429;
const BOOK_BALANCE_LIFE: u32 = 7645;
const BOOK_FIRE_VORTEX: u32 = 7649;
const BOOK_WARRIOR_SERVITOR: u32 = 7656;
const BOOK_WARRIOR_BANE: u32 = 7660;
const BOOK_PROPHECY_OF_FIRE: u32 = 7666;

// System message IDs emitted over C4 wire.
const SYSMSG_ITEM_MISSING_FOR_SKILL: i32 = 276;
const SYSMSG_NOT_ENOUGH_SP: i32 = 278;
const SYSMSG_SPOIL_ACTIVATED: i32 = 612;

#[derive(Clone, Copy)]
struct RaceStarterSpec {
    account: &'static str,
    name: &'static str,
    race: i32,
    sex: i32,
    class_id: i32,
    label: &'static str,
    base_stats: [i32; 6], // STR, DEX, CON, INT, WIT, MEN
    walk_spd: i32,
    run_spd: i32,
    is_mystic: bool,
    expected_lv1_max_hp_range: (i32, i32),
    expected_lv1_max_mp_range: (i32, i32),
    expected_lv1_max_cp_range: (i32, i32),
}

// All 9 Chronicle 4 starting classes across all 5 races (canonical C4 stats).
// Source: public Lineage 2 Chronicle 4 class tables (`https://l2hub.info/c4`).
const STARTER_SPECS: &[RaceStarterSpec] = &[
    RaceStarterSpec {
        account: "headless_1",
        name: "RaceHumFtr",
        race: 0,
        sex: 0,
        class_id: 0,
        label: "Human Fighter",
        base_stats: [40, 30, 43, 21, 11, 25],
        walk_spd: 80,
        run_spd: 115,
        is_mystic: false,
        expected_lv1_max_hp_range: (126, 126),
        expected_lv1_max_mp_range: (38, 38),
        expected_lv1_max_cp_range: (50, 50),
    },
    RaceStarterSpec {
        account: "headless_1",
        name: "RaceHumMys",
        race: 0,
        sex: 0,
        class_id: 10,
        label: "Human Mystic",
        base_stats: [22, 21, 27, 41, 20, 39],
        walk_spd: 78,
        run_spd: 120,
        is_mystic: true,
        expected_lv1_max_hp_range: (98, 98),
        expected_lv1_max_mp_range: (88, 88),
        expected_lv1_max_cp_range: (49, 49),
    },
    RaceStarterSpec {
        account: "headless_1",
        name: "RaceElfFtr",
        race: 1,
        sex: 1,
        class_id: 18,
        label: "Elven Fighter",
        base_stats: [36, 35, 36, 23, 14, 26],
        walk_spd: 90,
        run_spd: 125,
        is_mystic: false,
        expected_lv1_max_hp_range: (113, 113),
        expected_lv1_max_mp_range: (39, 39),
        expected_lv1_max_cp_range: (45, 45),
    },
    RaceStarterSpec {
        account: "headless_1",
        name: "RaceElfMys",
        race: 1,
        sex: 1,
        class_id: 25,
        label: "Elven Mystic",
        base_stats: [21, 24, 25, 37, 23, 40],
        walk_spd: 85,
        run_spd: 122,
        is_mystic: true,
        expected_lv1_max_hp_range: (96, 96),
        expected_lv1_max_mp_range: (88, 88),
        expected_lv1_max_cp_range: (48, 48),
    },
    RaceStarterSpec {
        account: "headless_1",
        name: "RaceDeFtr",
        race: 2,
        sex: 0,
        class_id: 31,
        label: "Dark Elven Fighter",
        base_stats: [41, 34, 32, 25, 12, 26],
        walk_spd: 85,
        run_spd: 122,
        is_mystic: false,
        expected_lv1_max_hp_range: (107, 107),
        expected_lv1_max_mp_range: (39, 39),
        expected_lv1_max_cp_range: (42, 42),
    },
    RaceStarterSpec {
        account: "headless_1",
        name: "RaceDeMys",
        race: 2,
        sex: 1,
        class_id: 38,
        label: "Dark Elven Mystic",
        base_stats: [23, 23, 24, 44, 19, 37],
        walk_spd: 85,
        run_spd: 122,
        is_mystic: true,
        expected_lv1_max_hp_range: (95, 95),
        expected_lv1_max_mp_range: (87, 87),
        expected_lv1_max_cp_range: (47, 47),
    },
    RaceStarterSpec {
        account: "headless_1",
        name: "RaceOrcFtr",
        race: 3,
        sex: 0,
        class_id: 44,
        label: "Orc Fighter",
        base_stats: [40, 26, 47, 18, 12, 27],
        walk_spd: 70,
        run_spd: 117,
        is_mystic: false,
        expected_lv1_max_hp_range: (141, 141),
        expected_lv1_max_mp_range: (39, 39),
        expected_lv1_max_cp_range: (70, 70),
    },
    RaceStarterSpec {
        account: "headless_2",
        name: "RaceOrcMys",
        race: 3,
        sex: 0,
        class_id: 49,
        label: "Orc Mystic",
        base_stats: [27, 24, 31, 31, 15, 42],
        walk_spd: 70,
        run_spd: 121,
        is_mystic: true,
        expected_lv1_max_hp_range: (104, 104),
        expected_lv1_max_mp_range: (89, 89),
        expected_lv1_max_cp_range: (52, 52),
    },
    RaceStarterSpec {
        account: "headless_2",
        name: "RaceDwarf",
        race: 4,
        sex: 0,
        class_id: 53,
        label: "Dwarven Fighter",
        base_stats: [39, 29, 45, 20, 10, 27],
        walk_spd: 80,
        run_spd: 115,
        is_mystic: false,
        expected_lv1_max_hp_range: (133, 133),
        expected_lv1_max_mp_range: (39, 39),
        expected_lv1_max_cp_range: (93, 93),
    },
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("resolve repo root")
        .to_path_buf()
}

fn spawn_c4_test_server(tag: &'static str) -> ServerHarness {
    let mut ini = base_game_ini_content().to_string();
    ini.push_str(
        "\n[General]\n\
autoCreate = true\n\
autoLearnSkills = false\n\
autoClassMaster = false\n",
    );
    let mut env = l2_base_c4_verifier::oracles::oracle_env();
    // Isolate from any optional local geodata so tests are deterministic across hosts.
    env.insert(
        "L2NODE_GEODATA_DIR".to_string(),
        "/nonexistent-c4-class-archetypes-geodata".to_string(),
    );
    let opts = HarnessOptions {
        ini_content: Some(ini),
        temp_prefix: tag,
        ..HarnessOptions::default()
    };
    ServerHarness::spawn_custom(
        &repo_root(),
        Path::new(env!("CARGO_BIN_EXE_l2-server")),
        opts,
        STARTUP_TIMEOUT,
        &env,
    )
    .expect("spawn isolated zero-bot l2-server")
}

fn connect_create_and_enter(
    server: &ServerHarness,
    account: &str,
    char_name: &str,
    race: i32,
    sex: i32,
    class_id: i32,
) -> (C4WireClient, UserInfoPacket, Vec<ItemListEntry>) {
    let mut client = C4WireClient::authenticate(
        "127.0.0.1",
        server.auth_port(),
        Some(server.game_port()),
        account,
        "secret123",
        IO_TIMEOUT,
    )
    .expect("authenticate and connect game server");
    let cs = client
        .create_char(char_name, race, sex, class_id, 0, 0, 0, IO_TIMEOUT)
        .unwrap_or_else(|e| panic!("create_char {char_name} (race={race}, class={class_id}): {e}"));
    let slot = cs
        .chars
        .iter()
        .position(|c| c.name == char_name)
        .unwrap_or_else(|| panic!("created char {char_name} missing from CharSelectInfo"))
        as i32;
    let ew_since = client.next_seq();
    let _pre_ui = client
        .enter_world_wait_items(slot, true, IO_TIMEOUT)
        .unwrap_or_else(|e| panic!("enter_world {char_name}: {e}"));
    // Drain through welcome ConsoleText (0x64) so we read the computed post-stats UserInfo.
    let _ = client.wait_packet(ew_since, IO_TIMEOUT, |p| p.opcode == Some(0x64));
    client.pump(Duration::from_millis(60));
    let ui = latest_user_info(&client, ew_since)
        .map(|(u, _)| u)
        .unwrap_or_else(|| request_user_info(&mut client));
    let items = latest_items(&client, ew_since).unwrap_or_default();
    (client, ui, items)
}

fn decode_user_info_is_crafter(buf: &[u8]) -> Result<u8, String> {
    if buf.first().copied() != Some(0x04) {
        return Err(format!("expected UserInfo 0x04, got {:?}", buf.first()));
    }
    let mut r = PacketReader::new(buf);
    for _ in 0..5 {
        r.read_d().map_err(|e| e.to_string())?; // x,y,z,boat_id,actor_id
    }
    let _ = r.read_s().map_err(|e| e.to_string())?; // name
    for _ in 0..19 {
        r.read_d().map_err(|e| e.to_string())?; // race..max_load + active_weapon_item
    }
    for _ in 0..32 {
        r.read_d().map_err(|e| e.to_string())?; // paperdoll
    }
    for _ in 0..20 {
        r.read_d().map_err(|e| e.to_string())?; // p_atk..walk_spd (14) + swim/fly/etc (6)
    }
    for _ in 0..4 {
        r.read_f().map_err(|e| e.to_string())?; // move_mul, atk_mul, radius, height
    }
    for _ in 0..4 {
        r.read_d().map_err(|e| e.to_string())?; // hair/face/access/etc
    }
    let _ = r.read_s().map_err(|e| e.to_string())?; // title
    for _ in 0..5 {
        r.read_d().map_err(|e| e.to_string())?; // clan_id, crest, ally_id, ally_crest, relation
    }
    let _mount_type = r.read_c().map_err(|e| e.to_string())?;
    let _store_type = r.read_c().map_err(|e| e.to_string())?;
    r.read_c().map_err(|e| e.to_string())
}

fn decode_skill_started(buf: &[u8]) -> Option<(i32, i32, i32, i32, i32, i32)> {
    if buf.first().copied() != Some(0x48) {
        return None;
    }
    let mut r = PacketReader::new(buf);
    let actor_id = r.read_d().ok()?;
    let target_id = r.read_d().ok()?;
    let skill_id = r.read_d().ok()?;
    let level = r.read_d().ok()?;
    let hit_time = r.read_d().ok()?;
    let reuse_time = r.read_d().ok()?;
    Some((actor_id, target_id, skill_id, level, hit_time, reuse_time))
}

fn decode_magic_skill_launched(buf: &[u8]) -> Option<(i32, i32, i32, Vec<i32>)> {
    if buf.first().copied() != Some(0x76) {
        return None;
    }
    let mut r = PacketReader::new(buf);
    let actor_id = r.read_d().ok()?;
    let skill_id = r.read_d().ok()?;
    let level = r.read_d().ok()?;
    let count = r.read_d().ok()?.max(0) as usize;
    let mut targets = Vec::with_capacity(count);
    for _ in 0..count {
        targets.push(r.read_d().ok()?);
    }
    Some((actor_id, skill_id, level, targets))
}

fn decode_recipe_book_item_list(buf: &[u8]) -> Option<(bool, i32, Vec<i32>)> {
    if buf.first().copied() != Some(0xd6) {
        return None;
    }
    let mut r = PacketReader::new(buf);
    let dwarven = r.read_d().ok()? == 0;
    let max_mp = r.read_d().ok()?;
    let count = r.read_d().ok()?.max(0) as usize;
    let mut ids = Vec::with_capacity(count);
    for _ in 0..count {
        ids.push(r.read_d().ok()?);
        let _ = r.read_d().ok()?;
    }
    Some((dwarven, max_mp, ids))
}

fn decode_recipe_item_make_info(buf: &[u8]) -> Option<(i32, bool, i32, i32, i32)> {
    if buf.first().copied() != Some(0xd7) {
        return None;
    }
    let mut r = PacketReader::new(buf);
    Some((
        r.read_d().ok()?,
        r.read_d().ok()? == 0,
        r.read_d().ok()?,
        r.read_d().ok()?,
        r.read_d().ok()?,
    ))
}

fn decode_pet_info_header(buf: &[u8]) -> Option<(i32, i32, i32)> {
    if buf.first().copied() != Some(0xb1) {
        return None;
    }
    let mut r = PacketReader::new(buf);
    let summon_type = r.read_d().ok()?;
    let obj_id = r.read_d().ok()?;
    let template_id = r.read_d().ok()?.wrapping_sub(1_000_000);
    Some((summon_type, obj_id, template_id))
}

fn send_recipe_book_open(client: &mut C4WireClient, book_type: i32) {
    let mut w = PacketWriter::new(0xac);
    w.write_d(book_type);
    client.send_packet(w).expect("send RecipeBookOpen");
}

fn send_recipe_item_make_self(client: &mut C4WireClient, recipe_id: i32) {
    let mut w = PacketWriter::new(0xaf);
    w.write_d(recipe_id);
    client.send_packet(w).expect("send RecipeItemMakeSelf");
}

fn latest_user_info(client: &C4WireClient, since_seq: u64) -> Option<(UserInfoPacket, Vec<u8>)> {
    client
        .packets_from(since_seq)
        .filter(|p| p.opcode == Some(0x04))
        .last()
        .and_then(|p| decode_user_info(&p.body).ok().map(|u| (u, p.body.clone())))
}

fn latest_items(client: &C4WireClient, since_seq: u64) -> Option<Vec<ItemListEntry>> {
    client
        .packets_from(since_seq)
        .filter(|p| p.opcode == Some(0x1b))
        .last()
        .and_then(|p| decode_items_list(&p.body).ok())
        .map(|pkt| pkt.items)
}

fn item_amount(items: &[ItemListEntry], item_id: u32) -> i64 {
    items
        .iter()
        .filter(|it| it.item_id == item_id as i32)
        .map(|it| i64::from(it.amount))
        .sum()
}

fn item_obj_id(items: &[ItemListEntry], item_id: u32) -> Option<i32> {
    items
        .iter()
        .find(|it| it.item_id == item_id as i32)
        .map(|it| it.object_id)
}

fn open_admin(client: &mut C4WireClient) {
    let since = client.next_seq();
    client.say(".admin", 0, None).expect("send .admin");
    client
        .wait_packet(since, IO_TIMEOUT, |p| p.opcode == Some(0x0f))
        .expect("wait admin HTML");
}

fn admin_teleport(client: &mut C4WireClient, x: i32, y: i32, z: i32) {
    open_admin(client);
    let since = client.next_seq();
    client
        .bypass(&format!("admin-teleport {x} {y} {z}"))
        .expect("send admin-teleport");
    let tp = client
        .wait_packet(since, IO_TIMEOUT, |p| p.opcode == Some(0x28))
        .expect("wait TeleportToLocation");
    let seq_app = client.next_seq().max(tp.seq.saturating_add(1));
    client
        .send_packet(PacketWriter::new(0x30))
        .expect("send Appearing");
    client
        .wait_packet(seq_app, IO_TIMEOUT, |p| p.opcode == Some(0x04))
        .expect("wait UserInfo after Appearing");
    client.pump(Duration::from_millis(120));
}

fn admin_spawn_npc(client: &mut C4WireClient, npc_self_id: u32, x: i32, y: i32, z: i32) -> i32 {
    open_admin(client);
    let since = client.next_seq();
    client
        .bypass(&format!("admin-spawn {npc_self_id} {x} {y} {z}"))
        .unwrap_or_else(|e| panic!("send admin-spawn {npc_self_id}: {e}"));
    let pkt = client
        .wait_packet(since, IO_TIMEOUT, |p| {
            p.opcode == Some(0x16)
                && decode_npc_info(&p.body).is_ok_and(|n| {
                    n.npc_id == npc_self_id as i32 || n.npc_id == npc_self_id as i32 + 1_000_000
                })
        })
        .unwrap_or_else(|e| panic!("wait NpcInfo for {npc_self_id}: {e}"));
    decode_npc_info(&pkt.body).expect("decode NpcInfo").object_id
}

fn admin_set_level_nolearn(client: &mut C4WireClient, level: i32) -> UserInfoPacket {
    open_admin(client);
    let since = client.next_seq();
    client
        .bypass(&format!("admin-set-level {level} nolearn"))
        .expect("send admin-set-level nolearn");
    let pkt = client
        .wait_packet(since, IO_TIMEOUT, |p| {
            p.opcode == Some(0x04) && decode_user_info(&p.body).is_ok_and(|u| u.level == level)
        })
        .unwrap_or_else(|e| panic!("wait UserInfo level {level}: {e}"));
    decode_user_info(&pkt.body).expect("decode UserInfo")
}

fn admin_give_sp(client: &mut C4WireClient, char_name: &str, amount: i64) -> UserInfoPacket {
    open_admin(client);
    let since = client.next_seq();
    client
        .bypass(&format!("admin-give-sp {char_name} {amount}"))
        .expect("send admin-give-sp");
    let pkt = client
        .wait_packet(since, IO_TIMEOUT, |p| p.opcode == Some(0x04))
        .expect("wait UserInfo after admin-give-sp");
    decode_user_info(&pkt.body).expect("decode UserInfo")
}

fn admin_give_item(
    client: &mut C4WireClient,
    char_name: &str,
    item_id: u32,
    count: i64,
) -> Vec<ItemListEntry> {
    open_admin(client);
    let since = client.next_seq();
    client
        .bypass(&format!("admin-give-item {char_name} {item_id} {count}"))
        .unwrap_or_else(|e| panic!("send admin-give-item {item_id}: {e}"));
    let pkt = client
        .wait_packet(since, IO_TIMEOUT, |p| p.opcode == Some(0x1b))
        .unwrap_or_else(|e| panic!("wait ItemsList after give item {item_id}: {e}"));
    decode_items_list(&pkt.body)
        .expect("decode ItemsList")
        .items
}

fn talk_to_priest(client: &mut C4WireClient, priest_obj_id: i32) {
    let (x, y, z) = client.actor_loc();
    let s1 = client.next_seq();
    client
        .action(priest_obj_id, x, y, z, false)
        .expect("select Temple Priest");
    let first = client
        .wait_packet(s1, IO_TIMEOUT, |p| {
            matches!(p.opcode, Some(0x0f | 0xa6 | 0x25))
        })
        .expect("wait Temple Priest select/HTML");
    if first.opcode == Some(0x0f) {
        return;
    }
    let s2 = client.next_seq();
    client
        .action(priest_obj_id, x, y, z, false)
        .expect("talk to Temple Priest");
    client
        .wait_packet(s2, IO_TIMEOUT, |p| p.opcode == Some(0x0f))
        .expect("wait Temple Priest HTML");
}

fn try_change_class_via_priest(
    client: &mut C4WireClient,
    priest_obj_id: i32,
    target_class: i32,
) -> String {
    talk_to_priest(client, priest_obj_id);
    let since = client.next_seq();
    client
        .bypass(&format!("change-class {target_class}"))
        .expect("send change-class");
    let pkt = client
        .wait_packet(since, IO_TIMEOUT, |p| p.opcode == Some(0x0f))
        .expect("wait change-class HTML");
    decode_npc_html_message(&pkt.body).expect("decode html").html
}

fn change_class_via_priest_ok(
    client: &mut C4WireClient,
    priest_obj_id: i32,
    target_class: i32,
) -> (UserInfoPacket, Vec<u8>) {
    talk_to_priest(client, priest_obj_id);
    let since = client.next_seq();
    client
        .bypass(&format!("change-class {target_class}"))
        .expect("send change-class");
    let html_pkt = client
        .wait_packet(since, IO_TIMEOUT, |p| p.opcode == Some(0x0f))
        .expect("wait change-class HTML");
    let html = decode_npc_html_message(&html_pkt.body)
        .expect("decode html")
        .html;
    assert!(
        html.contains("Congratulations!"),
        "expected class transfer success for {target_class}, got HTML: {html}"
    );
    client.pump(Duration::from_millis(80));
    let saw_social_15 = client.packets_from(since).any(|p| {
        p.opcode == Some(0x2d) && decode_social_action(&p.body).is_ok_and(|s| s.action_id == 15)
    });
    assert!(
        saw_social_15,
        "expected SocialAction(15) on promotion to {target_class}"
    );
    let (ui, raw) = latest_user_info(client, since).expect("expected UserInfo on class change");
    assert_eq!(
        ui.class_id, target_class,
        "UserInfo.class_id mismatch after promotion"
    );
    (ui, raw)
}

fn open_skill_learn(
    client: &mut C4WireClient,
    priest_obj_id: i32,
) -> HashMap<i32, (i32, i32, i32, i32)> {
    talk_to_priest(client, priest_obj_id);
    let since = client.next_seq();
    client.bypass("skill-learn").expect("send skill-learn");
    let pkt = client
        .wait_packet(since, IO_TIMEOUT, |p| p.opcode == Some(0x8a))
        .expect("wait AcquireSkillList");
    let list = decode_acquire_skill_list(&pkt.body).expect("decode AcquireSkillList");
    list.entries
        .into_iter()
        .map(|s| (s.id, (s.next_level, s.max_level, s.sp_cost, s.requirements)))
        .collect()
}

fn acquire_skill_checked(
    client: &mut C4WireClient,
    char_name: &str,
    priest_obj_id: i32,
    skill_id: i32,
    target_level: i32,
    expected_book: Option<u32>,
    test_negative_controls: bool,
) {
    let mut learned = current_skill_level(client, skill_id);
    if learned >= target_level {
        return;
    }
    while learned < target_level {
        let avail = open_skill_learn(client, priest_obj_id);
        let &(next_lv, _max_lv, sp_cost, req_count) = avail.get(&skill_id).unwrap_or_else(|| {
            panic!(
                "{char_name}: skill {skill_id} not learnable (learned={learned}, target={target_level})"
            )
        });
        let book_here = if learned == 0 { expected_book } else { None };
        assert_eq!(
            req_count > 0,
            book_here.is_some(),
            "{char_name}: skill {skill_id} lv{next_lv} spellbook flag mismatch (req_count={req_count}, expected_book={book_here:?})"
        );

        let info_since = client.next_seq();
        client
            .acquire_skill_info(skill_id, next_lv, 0)
            .expect("send RequestAcquireSkillInfo");
        let info_pkt = client
            .wait_packet(info_since, IO_TIMEOUT, |p| p.opcode == Some(0x8b))
            .expect("wait AcquireSkillInfo");
        let info = decode_acquire_skill_info(&info_pkt.body).expect("decode AcquireSkillInfo");
        assert_eq!(
            info.sp_cost, sp_cost,
            "AcquireSkillInfo SP mismatch for {skill_id} lv{next_lv}"
        );
        if let Some(bid) = book_here {
            assert!(
                info.requirements
                    .iter()
                    .any(|r| r.1 == bid as i32 && r.2 == 1),
                "{char_name}: AcquireSkillInfo missing spellbook {bid} for {skill_id}: {:?}",
                info.requirements
            );
        }

        if test_negative_controls && learned == 0 {
            if request_user_info(client).sp < sp_cost {
                let _ = open_skill_learn(client, priest_obj_id);
                let neg_since = client.next_seq();
                client
                    .acquire_skill(skill_id, next_lv, 0)
                    .expect("send insufficient-SP RequestAcquireSkill");
                let _fail = client
                    .wait_packet(neg_since, IO_TIMEOUT, |p| p.opcode == Some(0x25))
                    .expect("expected ActionFailed on insufficient-SP learn");
                let sysmsgs: Vec<i32> = client
                    .packets_from(neg_since)
                    .filter(|p| p.opcode == Some(0x64))
                    .filter_map(|p| decode_system_message(&p.body).ok().map(|s| s.message_id))
                    .collect();
                assert!(
                    sysmsgs.contains(&SYSMSG_NOT_ENOUGH_SP),
                    "{char_name}: expected sysmsg {SYSMSG_NOT_ENOUGH_SP} on low-SP learn of {skill_id}, got {sysmsgs:?}"
                );
            }
        }

        let ui_now = request_user_info(client);
        if ui_now.sp < sp_cost {
            let need = i64::from(sp_cost - ui_now.sp);
            admin_give_sp(client, char_name, need);
        }
        if test_negative_controls && learned == 0 && book_here.is_some() {
            let _ = open_skill_learn(client, priest_obj_id);
            let neg_since = client.next_seq();
            client
                .acquire_skill(skill_id, next_lv, 0)
                .expect("send missing-book RequestAcquireSkill");
            let _fail = client
                .wait_packet(neg_since, IO_TIMEOUT, |p| p.opcode == Some(0x25))
                .expect("expected ActionFailed on missing-book learn");
            let sysmsgs: Vec<i32> = client
                .packets_from(neg_since)
                .filter(|p| p.opcode == Some(0x64))
                .filter_map(|p| decode_system_message(&p.body).ok().map(|s| s.message_id))
                .collect();
            assert!(
                sysmsgs.contains(&SYSMSG_ITEM_MISSING_FOR_SKILL),
                "{char_name}: expected sysmsg {SYSMSG_ITEM_MISSING_FOR_SKILL} on missing-book learn of {skill_id}, got {sysmsgs:?}"
            );
        }
        let sp_before = request_user_info(client).sp;
        let items_before = if let Some(bid) = book_here {
            let items = admin_give_item(client, char_name, bid, 1);
            item_amount(&items, bid)
        } else {
            0
        };

        let _ = open_skill_learn(client, priest_obj_id);
        let ok_since = client.next_seq();
        client
            .acquire_skill(skill_id, next_lv, 0)
            .expect("send RequestAcquireSkill");
        client
            .wait_packet(ok_since, IO_TIMEOUT, |p| p.opcode == Some(0x58))
            .unwrap_or_else(|e| {
                panic!("{char_name}: wait SkillsList after learning {skill_id} lv{next_lv}: {e}")
            });
        client.pump(Duration::from_millis(60));
        let sp_after = request_user_info(client).sp;
        assert_eq!(
            sp_before - sp_after,
            sp_cost,
            "{char_name}: SP delta mismatch learning {skill_id} lv{next_lv}"
        );
        if let Some(bid) = book_here {
            let items_pkt = client
                .wait_packet(ok_since, IO_TIMEOUT, |p| p.opcode == Some(0x1b))
                .unwrap_or_else(|e| {
                    panic!(
                        "{char_name}: expected ItemsList (0x1b) consuming spellbook {bid} learning {skill_id}: {e}"
                    )
                });
            let items_after = decode_items_list(&items_pkt.body)
                .expect("decode ItemsList after spellbook consume")
                .items;
            assert_eq!(
                item_amount(&items_after, bid),
                items_before - 1,
                "{char_name}: spellbook {bid} not consumed in ItemsList learning {skill_id}"
            );
            let persisted_items = request_items(client);
            assert_eq!(
                item_amount(&persisted_items, bid),
                items_before - 1,
                "{char_name}: spellbook {bid} not consumed in live inventory learning {skill_id}"
            );
        }
        learned = current_skill_level(client, skill_id);
        assert_eq!(
            learned, next_lv,
            "{char_name}: skill {skill_id} not persisted at lv{next_lv}"
        );
    }
}

fn current_skill_level(client: &mut C4WireClient, skill_id: i32) -> i32 {
    let since = client.next_seq();
    client.request_skill_list().expect("request skills list");
    let pkt = client
        .wait_packet(since, IO_TIMEOUT, |p| p.opcode == Some(0x58))
        .expect("wait SkillsList");
    let list = decode_skills_list(&pkt.body).expect("decode SkillsList");
    list.skills
        .into_iter()
        .find(|s| s.id == skill_id)
        .map_or(0, |s| s.level)
}

fn request_user_info(client: &mut C4WireClient) -> UserInfoPacket {
    request_user_info_raw(client).0
}

fn request_user_info_raw(client: &mut C4WireClient) -> (UserInfoPacket, Vec<u8>) {
    // Toggle walk/run twice via ActionUse (0x45, id=1) so gait is unchanged while
    // refreshing UserInfo without relying on unsolicited Appearing (0x30).
    let toggle = || {
        let mut w = PacketWriter::new(0x45);
        w.write_d(1).write_d(0).write_c(0);
        w
    };
    let since1 = client.next_seq();
    client.send_packet(toggle()).expect("send walk toggle 1");
    let _ = client
        .wait_packet(since1, IO_TIMEOUT, |p| p.opcode == Some(0x04))
        .expect("wait UserInfo 1");
    let since2 = client.next_seq();
    client.send_packet(toggle()).expect("send walk toggle 2");
    let pkt = client
        .wait_packet(since2, IO_TIMEOUT, |p| p.opcode == Some(0x04))
        .expect("wait UserInfo 2");
    (
        decode_user_info(&pkt.body).expect("decode UserInfo"),
        pkt.body,
    )
}

fn request_items(client: &mut C4WireClient) -> Vec<ItemListEntry> {
    let since = client.next_seq();
    client
        .send_packet(PacketWriter::new(0x0f))
        .expect("send RequestItemList");
    let pkt = client
        .wait_packet(since, IO_TIMEOUT, |p| p.opcode == Some(0x1b))
        .expect("wait ItemsList");
    decode_items_list(&pkt.body)
        .expect("decode ItemsList")
        .items
}

fn equip_item(client: &mut C4WireClient, item_id: u32) {
    let items = request_items(client);
    let obj_id = item_obj_id(&items, item_id)
        .unwrap_or_else(|| panic!("item {item_id} missing from inventory"));
    let since = client.next_seq();
    client.use_item(obj_id).expect("equip item via UseItem");
    client
        .wait_packet(since, IO_TIMEOUT, |p| p.opcode == Some(0x04))
        .unwrap_or_else(|e| panic!("wait UserInfo after equipping {item_id}: {e}"));
}

fn target_entity(client: &mut C4WireClient, obj_id: i32) {
    let since = client.next_seq();
    let (x, y, z) = client.actor_loc();
    client.action(obj_id, x, y, z, false).expect("target entity");
    client
        .wait_packet(since, IO_TIMEOUT, |p| {
            matches!(p.opcode, Some(0xa6 | 0x0e | 0x25))
        })
        .expect("wait target ack");
}

fn cast_and_wait_launch(
    client: &mut C4WireClient,
    skill_id: i32,
    ctrl: bool,
) -> ((i32, i32, i32, i32, i32, i32), u64) {
    let is_magic = matches!(
        skill_id,
        1230 | 1339 | 1111 | 1350 | 1068 | 1040 | 1356 | 1015 | 1217 | 1335
    );
    let since = client.next_seq();
    client
        .skill_use(skill_id, ctrl, false)
        .unwrap_or_else(|e| panic!("skill_use {skill_id}: {e}"));
    let start_pkt = client
        .wait_packet(since, IO_TIMEOUT, |p| {
            p.opcode == Some(0x48)
                && decode_skill_started(&p.body).is_some_and(|s| s.2 == skill_id)
        })
        .unwrap_or_else(|e| {
            let ops: Vec<String> = client
                .packets_from(since)
                .map(|p| format!("{:?}", p.opcode.map(|o| format!("0x{o:02x}"))))
                .collect();
            panic!("wait SkillStarted (0x48) for skill {skill_id}: {e}; ops={ops:?}");
        });
    let started = decode_skill_started(&start_pkt.body).expect("decode SkillStarted");
    let hit_ms = started.4.max(0) as u64;
    if is_magic {
        let deadline =
            Duration::from_millis(hit_ms.saturating_add(4000).clamp(2000, CAST_WAIT_TIMEOUT.as_millis() as u64));
        let end_pkt = client
            .wait_packet(since, deadline, |p| {
                p.opcode == Some(0x49)
                    || (p.opcode == Some(0x76)
                        && decode_magic_skill_launched(&p.body).is_some_and(|l| l.1 == skill_id))
            })
            .unwrap_or_else(|e| {
                let ops: Vec<String> = client
                    .packets_from(since)
                    .map(|p| format!("{:?}", p.opcode.map(|o| format!("0x{o:02x}"))))
                    .collect();
                panic!("wait MagicSkillLaunched (0x76) for skill {skill_id} (started={started:?}): {e}; ops={ops:?}");
            });
        assert_eq!(
            end_pkt.opcode,
            Some(0x76),
            "skill {skill_id} was canceled (0x49) before launch (started={started:?})"
        );
        client.pump(Duration::from_millis(850));
    } else {
        // Non-magic physical skills do not emit MagicSkillLaunched (0x76) in this server;
        // wait through hit_time + buffer and assert no MagicSkillCanceled (0x49) occurred.
        client.pump(Duration::from_millis(hit_ms.saturating_add(650)));
        assert!(
            !client.packets_from(since).any(|p| p.opcode == Some(0x49)),
            "physical skill {skill_id} was canceled (0x49) (started={started:?})"
        );
    }
    (started, since)
}

fn assert_recast_rejected(client: &mut C4WireClient, skill_id: i32, ctrl: bool) {
    let since = client.next_seq();
    client.skill_use(skill_id, ctrl, false).expect("recast skill");
    let pkt = client
        .wait_packet(since, IO_TIMEOUT, |p| {
            p.opcode == Some(0x25)
                || (p.opcode == Some(0x48)
                    && decode_skill_started(&p.body).is_some_and(|s| s.2 == skill_id))
        })
        .expect("wait recast response");
    assert_eq!(
        pkt.opcode,
        Some(0x25),
        "expected ActionFailed on immediate recast of skill {skill_id} (cooldown violation)"
    );
}

fn assert_skill_rejected(client: &mut C4WireClient, skill_id: i32, ctrl: bool, ctx: &str) {
    let since = client.next_seq();
    client
        .skill_use(skill_id, ctrl, false)
        .expect("send rejected skill");
    let pkt = client
        .wait_packet(since, IO_TIMEOUT, |p| {
            p.opcode == Some(0x25)
                || (p.opcode == Some(0x48)
                    && decode_skill_started(&p.body).is_some_and(|s| s.2 == skill_id))
        })
        .unwrap_or_else(|e| panic!("{ctx}: wait rejection for skill {skill_id}: {e}"));
    assert_eq!(
        pkt.opcode,
        Some(0x25),
        "{ctx}: expected ActionFailed for skill {skill_id}, but cast started!"
    );
}

fn extract_status_updates_for(packets: &[LoggedPacket], obj_id: i32) -> Vec<(i32, u32)> {
    let mut out = Vec::new();
    for p in packets {
        if p.opcode == Some(0x0e)
            && let Ok(su) = decode_status_update(&p.body)
            && su.object_id == obj_id
        {
            out.extend(su.attrs);
        }
    }
    out
}

fn active_abnormal_skill_ids(client: &C4WireClient, since_seq: u64) -> HashSet<i32> {
    client
        .packets_from(since_seq)
        .filter(|p| p.opcode == Some(0x7f))
        .last()
        .and_then(|p| decode_abnormal_status_entries(&p.body).ok())
        .map(|entries| entries.into_iter().map(|(sid, _, _)| sid).collect())
        .unwrap_or_default()
}

fn wait_for_mob_die_or_kill(client: &mut C4WireClient, mob_obj_id: i32, skill_id: Option<i32>) {
    target_entity(client, mob_obj_id);
    let (x, y, z) = client.actor_loc();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut since = client.next_seq();
    while Instant::now() < deadline {
        if let Some(sid) = skill_id {
            let _ = client.skill_use(sid, true, false);
        } else {
            let _ = client.attack(mob_obj_id, x, y, z, false);
        }
        client.pump(Duration::from_millis(300));
        if client.packets_from(since).any(|p| {
            p.opcode == Some(0x06) && PacketReader::new(&p.body).read_d().ok() == Some(mob_obj_id)
        }) {
            return;
        }
        since = since.min(client.next_seq());
    }
    panic!("mob {mob_obj_id} did not die within 20s");
}

fn promote_chain(
    client: &mut C4WireClient,
    priest_obj_id: i32,
    steps: &[(i32, i32)], // (level_required, target_class_id)
    check_neg_gates: bool,
) -> (UserInfoPacket, Vec<u8>) {
    let mut last = request_user_info_raw(client);
    for &(req_lv, target_class) in steps {
        if check_neg_gates && req_lv > 1 {
            admin_set_level_nolearn(client, req_lv - 1);
            let html = try_change_class_via_priest(client, priest_obj_id, target_class);
            assert!(
                html.contains(&format!("{req_lv}")),
                "expected level gate {req_lv} blocking class {target_class}, got: {html}"
            );
            assert_eq!(
                request_user_info(client).class_id,
                last.0.class_id,
                "class changed illegally below level {req_lv}"
            );
        }
        admin_set_level_nolearn(client, req_lv);
        last = change_class_via_priest_ok(client, priest_obj_id, target_class);
    }
    last
}

#[test]
fn all_five_races_base_stats_and_derived_vitals_live_tcp() {
    let mut server = spawn_c4_test_server("l2-w6-races-");
    let mut by_class: HashMap<i32, UserInfoPacket> = HashMap::new();
    let mut clients: Vec<C4WireClient> = Vec::new();

    // Negative controls: invalid race/class combo and duplicate name must fail over TCP.
    let mut neg_client = C4WireClient::authenticate(
        "127.0.0.1",
        server.auth_port(),
        Some(server.game_port()),
        "headless_neg",
        "secret123",
        IO_TIMEOUT,
    )
    .expect("auth neg client");
    let bad_code = neg_client
        .create_char_expect_fail("BadComboChar", 4, 0, 10, 0, 0, 0, IO_TIMEOUT)
        .expect("dwarf human-mystic must fail");
    assert!(
        bad_code >= 0,
        "expected CharCreateFail error code, got {bad_code}"
    );

    for spec in STARTER_SPECS {
        let (client, ui, _items) = connect_create_and_enter(
            &server,
            spec.account,
            spec.name,
            spec.race,
            spec.sex,
            spec.class_id,
        );
        eprintln!(
            "RACE {:18} cid={:2} stats={:?} hp={}/{} mp={}/{} cp={}/{} patk={} matk={} pdef={} mdef={} aspd={} cspd={} walk={} run={} load={}",
            spec.label,
            ui.class_id,
            [ui.str_stat, ui.dex, ui.con, ui.int_stat, ui.wit, ui.men],
            ui.hp,
            ui.max_hp,
            ui.mp,
            ui.max_mp,
            ui.cp,
            ui.max_cp,
            ui.p_atk,
            ui.m_atk,
            ui.p_def,
            ui.m_def,
            ui.atk_spd,
            ui.cast_spd,
            ui.walk_spd,
            ui.run_spd,
            ui.max_load
        );
        assert_eq!(ui.race, spec.race, "{}: race mismatch", spec.label);
        assert_eq!(
            ui.class_id, spec.class_id,
            "{}: class_id mismatch",
            spec.label
        );
        assert_eq!(ui.level, 1, "{}: level mismatch", spec.label);
        assert_eq!(
            [ui.str_stat, ui.dex, ui.con, ui.int_stat, ui.wit, ui.men],
            spec.base_stats,
            "{}: canonical C4 base stats mismatch",
            spec.label
        );
        assert_eq!(
            ui.walk_spd, spec.walk_spd,
            "{}: walk_spd mismatch",
            spec.label
        );
        assert_eq!(
            ui.run_spd, spec.run_spd,
            "{}: run_spd mismatch",
            spec.label
        );
        assert!(
            (spec.expected_lv1_max_hp_range.0..=spec.expected_lv1_max_hp_range.1)
                .contains(&ui.max_hp),
            "{}: unexpected Lv1 max_hp={} (expected {:?})",
            spec.label,
            ui.max_hp,
            spec.expected_lv1_max_hp_range
        );
        assert!(
            (spec.expected_lv1_max_mp_range.0..=spec.expected_lv1_max_mp_range.1)
                .contains(&ui.max_mp),
            "{}: unexpected Lv1 max_mp={} (expected {:?})",
            spec.label,
            ui.max_mp,
            spec.expected_lv1_max_mp_range
        );
        assert!(
            (spec.expected_lv1_max_cp_range.0..=spec.expected_lv1_max_cp_range.1)
                .contains(&ui.max_cp),
            "{}: unexpected Lv1 max_cp={} (expected {:?})",
            spec.label,
            ui.max_cp,
            spec.expected_lv1_max_cp_range
        );
        assert!(ui.p_atk > 0 && ui.m_atk > 0 && ui.p_def > 0 && ui.m_def > 0);
        assert!(ui.atk_spd > 0 && ui.cast_spd > 0 && ui.max_load > 50_000);
        if spec.is_mystic {
            assert!(
                ui.int_stat >= 31 && ui.men >= 37,
                "{}: mystic INT/MEN check failed",
                spec.label
            );
        } else {
            assert!(
                ui.str_stat >= 36 && ui.con >= 32,
                "{}: fighter STR/CON check failed",
                spec.label
            );
        }
        // Note: pre-cutover golden fixture (`auth_and_enter_golden.json`) pins CreateNewChar
        // starter HP=50 / MP=25 while computed CP fills to max_cp on EnterWorld.
        assert!(
            ui.hp > 0 && ui.hp <= ui.max_hp && ui.mp > 0 && ui.mp <= ui.max_mp && ui.cp == ui.max_cp,
            "{}: invalid initial vitals hp={}/{} mp={}/{} cp={}/{}",
            spec.label,
            ui.hp,
            ui.max_hp,
            ui.mp,
            ui.max_mp,
            ui.cp,
            ui.max_cp
        );

        by_class.insert(spec.class_id, ui);
        clients.push(client);
    }

    // Duplicate name negative control.
    let dup_code = neg_client
        .create_char_expect_fail("RaceHumFtr", 0, 0, 0, 0, 0, 0, IO_TIMEOUT)
        .expect("duplicate char name must fail");
    assert!(dup_code >= 0, "expected duplicate name CharCreateFail code");

    // Cross-race ordering invariants across all 5 races.
    let hf = &by_class[&0];
    let hm = &by_class[&10];
    let ef = &by_class[&18];
    let em = &by_class[&25];
    let df = &by_class[&31];
    let dm = &by_class[&38];
    let of = &by_class[&44];
    let om = &by_class[&49];
    let dw = &by_class[&53];

    assert!(dm.int_stat > hm.int_stat && hm.int_stat > em.int_stat && em.int_stat > om.int_stat);
    assert!(dm.m_atk > hm.m_atk && hm.m_atk > em.m_atk && em.m_atk > om.m_atk);
    assert!(em.wit > hm.wit && hm.wit > dm.wit && dm.wit > om.wit);
    assert!(em.cast_spd > hm.cast_spd && hm.cast_spd > dm.cast_spd && dm.cast_spd > om.cast_spd);
    assert!(of.con > dw.con && dw.con > hf.con && hf.con > ef.con && ef.con > df.con);
    assert!(dw.max_cp > of.max_cp && of.max_cp > hf.max_cp);
    assert!(df.str_stat > hf.str_stat && hf.str_stat > ef.str_stat);
    assert!(ef.dex > df.dex && df.dex > hf.dex && hf.dex > dw.dex && dw.dex > of.dex);
    assert!(ef.run_spd > df.run_spd && df.run_spd > hf.run_spd);
    assert!(of.max_load > dw.max_load && dw.max_load > hf.max_load && hf.max_load > df.max_load);
    assert!(om.men > em.men && em.men > hm.men && hm.men > dm.men);

    drop(neg_client);
    drop(clients);
    let status = server.stop_strict("c4-class-archetypes").expect("stop server");
    assert!(status.clean, "server did not exit cleanly");
}

#[test]
fn core_archetypes_promotion_skill_trees_and_execution_live_tcp() {
    let mut server = spawn_c4_test_server("l2-w6-archetypes-");

    // -----------------------------------------------------------------------
    // 1. Human Nuker: HM(10) -> Wizard(11) -> Sorcerer(12) -> Archmage(94)
    // -----------------------------------------------------------------------
    let (mut nuker, _, _) = connect_create_and_enter(&server, "h_nuker", "ArchNuker", 0, 0, 10);
    admin_teleport(&mut nuker, ARENA_X, ARENA_Y, ARENA_Z);
    let priest_id =
        admin_spawn_npc(&mut nuker, HIGH_PRIEST_SYLVAIN_ID, ARENA_X - 40, ARENA_Y, ARENA_Z);
    let wrong_html = try_change_class_via_priest(&mut nuker, priest_id, 7);
    assert!(
        wrong_html.contains("not available"),
        "expected cross-class block, got: {wrong_html}"
    );
    let (nuker_ui_76, _) =
        promote_chain(&mut nuker, priest_id, &[(20, 11), (40, 12), (76, 94)], true);
    let nuker_ui_78 = admin_set_level_nolearn(&mut nuker, 78);
    assert_eq!(nuker_ui_76.class_id, 94);
    assert_eq!(
        [
            nuker_ui_78.str_stat,
            nuker_ui_78.dex,
            nuker_ui_78.con,
            nuker_ui_78.int_stat,
            nuker_ui_78.wit,
            nuker_ui_78.men
        ],
        [22, 21, 27, 41, 20, 39],
        "Archmage(94) must preserve Human Mystic base stats"
    );
    assert_eq!(nuker_ui_78.run_spd, 120, "Archmage(94) run speed mismatch");

    // Compare unarmored P.Def between Archmage(94) and Sorcerer(12).
    let (mut sorc_ref, _, _) = connect_create_and_enter(&server, "headless_3", "RefSorc", 0, 0, 10);
    admin_teleport(&mut sorc_ref, ARENA_X, ARENA_Y + 40, ARENA_Z);
    let _ = promote_chain(&mut sorc_ref, priest_id, &[(20, 11), (40, 12)], false);
    let sorc_78 = admin_set_level_nolearn(&mut sorc_ref, 78);
    for it in request_items(&mut nuker) {
        if it.equipped {
            let s0 = nuker.next_seq();
            nuker.use_item(it.object_id).expect("unequip nuker");
            let _ = nuker.wait_packet(s0, IO_TIMEOUT, |p| p.opcode == Some(0x04));
        }
    }
    for it in request_items(&mut sorc_ref) {
        if it.equipped {
            let s0 = sorc_ref.next_seq();
            sorc_ref.use_item(it.object_id).expect("unequip sorc_ref");
            let _ = sorc_ref.wait_packet(s0, IO_TIMEOUT, |p| p.opcode == Some(0x04));
        }
    }
    nuker.pump(Duration::from_millis(80));
    sorc_ref.pump(Duration::from_millis(80));
    let nuker_naked = request_user_info(&mut nuker);
    let sorc_naked = request_user_info(&mut sorc_ref);
    assert_eq!(
        nuker_naked.p_def, sorc_naked.p_def,
        "Archmage(94) unarmored P.Def ({}) diverged from Sorcerer(12) ({})",
        nuker_naked.p_def, sorc_naked.p_def
    );
    assert_eq!(sorc_78.int_stat, 41);
    drop(sorc_ref);
    equip_item(&mut nuker, 6);
    equip_item(&mut nuker, 425);
    equip_item(&mut nuker, 461);
    let nuker_dressed = request_user_info(&mut nuker);
    eprintln!("NUKER dressed cast_spd={} p_def={} m_atk={}", nuker_dressed.cast_spd, nuker_dressed.p_def, nuker_dressed.m_atk);

    // Learn Prominence(1230) (book 3076) & Fire Vortex(1339) (book 7649).
    acquire_skill_checked(
        &mut nuker,
        "ArchNuker",
        priest_id,
        1230,
        1,
        Some(BOOK_PROMINENCE),
        true,
    );
    acquire_skill_checked(
        &mut nuker,
        "ArchNuker",
        priest_id,
        1339,
        1,
        Some(BOOK_FIRE_VORTEX),
        true,
    );
    let mob_nuke = admin_spawn_npc(&mut nuker, TANKY_MOB_ID, ARENA_X + 650, ARENA_Y, ARENA_Z);
    let mp_pre_neg = request_user_info(&mut nuker).mp;
    assert_skill_rejected(&mut nuker, 1230, false, "nuker untargeted Prominence");
    assert_eq!(request_user_info(&mut nuker).mp, mp_pre_neg);

    target_entity(&mut nuker, mob_nuke);
    let mp_before_prom = request_user_info(&mut nuker).mp;
    let (prom_started, prom_seq) = cast_and_wait_launch(&mut nuker, 1230, false);
    eprintln!("NUKER Prominence started={prom_started:?}");
    assert!(
        prom_started.4 > 0 && prom_started.5 > 0,
        "Prominence must have positive hit/reuse time"
    );
    let mp_after_prom = request_user_info(&mut nuker).mp;
    assert!(
        mp_after_prom < mp_before_prom,
        "Prominence did not deduct MP: before={mp_before_prom} after={mp_after_prom}"
    );
    let nuke_dmg_msgs: Vec<i32> = nuker
        .packets_from(prom_seq)
        .filter(|p| p.opcode == Some(0x64))
        .filter_map(|p| decode_system_message(&p.body).ok().map(|s| s.message_id))
        .collect();
    assert!(
        nuke_dmg_msgs.contains(&35)
            || !extract_status_updates_for(
                &nuker.packets_from(prom_seq).cloned().collect::<Vec<_>>(),
                mob_nuke
            )
            .is_empty(),
        "Prominence did not produce damage/HP update on mob {mob_nuke}"
    );
    assert_recast_rejected(&mut nuker, 1230, false);

    // Spawn a fresh ranged target so cast-break from the first aggroed mob cannot interrupt Fire Vortex.
    admin_teleport(&mut nuker, ARENA_X, ARENA_Y + 3_000, ARENA_Z);
    let mob_fv = admin_spawn_npc(&mut nuker, 1, ARENA_X + 600, ARENA_Y + 3_000, ARENA_Z);
    target_entity(&mut nuker, mob_fv);
    let (fv_started, _) = cast_and_wait_launch(&mut nuker, 1339, false);
    eprintln!("NUKER FireVortex started={fv_started:?}");
    assert!(
        fv_started.4 > 0 && fv_started.5 > 0,
        "Fire Vortex must have positive hit/reuse time"
    );
    assert_recast_rejected(&mut nuker, 1339, false);

    // -----------------------------------------------------------------------
    eprintln!("PASS 1/10 Nuker (Archmage 94)");
    // 2. Human Archer: HF(0) -> Rogue(7) -> Hawkeye(9) -> Sagittarius(92)
    // -----------------------------------------------------------------------
    let (mut archer, _, _) = connect_create_and_enter(&server, "h_bow", "ArchBow", 0, 0, 0);
    admin_teleport(&mut archer, ARENA_X, ARENA_Y, ARENA_Z);
    promote_chain(&mut archer, priest_id, &[(20, 7), (40, 9), (76, 92)], false);
    admin_set_level_nolearn(&mut archer, 78);
    acquire_skill_checked(&mut archer, "ArchBow", priest_id, 19, 1, None, true);
    acquire_skill_checked(&mut archer, "ArchBow", priest_id, 343, 1, None, false);
    admin_teleport(&mut archer, ARENA_X, ARENA_Y + 6_000, ARENA_Z);
    let mob_bow = admin_spawn_npc(&mut archer, TANKY_MOB_ID, ARENA_X + 650, ARENA_Y + 6_000, ARENA_Z);
    target_entity(&mut archer, mob_bow);
    assert_skill_rejected(&mut archer, 19, false, "archer Double Shot without bow");
    admin_give_item(&mut archer, "ArchBow", ITEM_SHORT_BOW, 1);
    equip_item(&mut archer, ITEM_SHORT_BOW);
    // Negative control: bow equipped with zero arrows must reject Double Shot without MP spend.
    let mp_no_arrow = request_user_info(&mut archer).mp;
    assert_skill_rejected(&mut archer, 19, false, "archer Double Shot with 0 arrows");
    assert_eq!(request_user_info(&mut archer).mp, mp_no_arrow);
    admin_give_item(&mut archer, "ArchBow", ITEM_WOODEN_ARROW, 20);
    let arrows_before = item_amount(&request_items(&mut archer), ITEM_WOODEN_ARROW);
    let mp_before_bow = request_user_info(&mut archer).mp;
    let (ds_started, _) = cast_and_wait_launch(&mut archer, 19, false);
    assert!(ds_started.4 > 0 && ds_started.5 > 0, "Double Shot hit/reuse");
    assert!(
        request_user_info(&mut archer).mp < mp_before_bow,
        "Double Shot must consume MP"
    );
    let arrows_after_ds = item_amount(&request_items(&mut archer), ITEM_WOODEN_ARROW);
    assert_eq!(
        arrows_after_ds,
        arrows_before - 1,
        "Double Shot must consume 1 matching arrow (before={arrows_before}, after={arrows_after_ds})"
    );
    assert_recast_rejected(&mut archer, 19, false);
    admin_teleport(&mut archer, ARENA_X, ARENA_Y + 9_000, ARENA_Z);
    let mob_bow2 = admin_spawn_npc(&mut archer, 1, ARENA_X + 600, ARENA_Y + 9_000, ARENA_Z);
    target_entity(&mut archer, mob_bow2);
    let (ls_started, _) = cast_and_wait_launch(&mut archer, 343, false);
    assert!(ls_started.4 > 0 && ls_started.5 > 0, "Lethal Shot hit/reuse");
    let arrows_after_ls = item_amount(&request_items(&mut archer), ITEM_WOODEN_ARROW);
    assert_eq!(
        arrows_after_ls,
        arrows_after_ds - 1,
        "Lethal Shot must consume 1 matching arrow (before={arrows_after_ds}, after={arrows_after_ls})"
    );
    assert_recast_rejected(&mut archer, 343, false);

    // -----------------------------------------------------------------------
    eprintln!("PASS 2/10 Archer (Sagittarius 92)");
    // 3. Human Dagger: HF(0) -> Rogue(7) -> TH(8) -> Adventurer(93)
    // -----------------------------------------------------------------------
    let (mut dagger, _, _) = connect_create_and_enter(&server, "h_dag", "ArchDag", 0, 0, 0);
    admin_teleport(&mut dagger, ARENA_X, ARENA_Y, ARENA_Z);
    promote_chain(&mut dagger, priest_id, &[(20, 7), (40, 8), (76, 93)], false);
    admin_set_level_nolearn(&mut dagger, 78);
    acquire_skill_checked(&mut dagger, "ArchDag", priest_id, 263, 1, None, false);
    acquire_skill_checked(&mut dagger, "ArchDag", priest_id, 344, 1, None, false);
    acquire_skill_checked(&mut dagger, "ArchDag", priest_id, 358, 1, None, false);
    admin_teleport(&mut dagger, ARENA_X, ARENA_Y + 12_000, ARENA_Z);
    let mob_dag1 = admin_spawn_npc(&mut dagger, 1, ARENA_X + 20, ARENA_Y + 12_000, ARENA_Z);
    target_entity(&mut dagger, mob_dag1);
    assert_skill_rejected(&mut dagger, 263, false, "dagger Deadly Blow with sword");
    admin_give_item(&mut dagger, "ArchDag", ITEM_DAGGER, 1);
    equip_item(&mut dagger, ITEM_DAGGER);
    let mp_before_dag = request_user_info(&mut dagger).mp;
    let (db_started, _) = cast_and_wait_launch(&mut dagger, 263, false);
    assert!(db_started.4 > 0 && db_started.5 > 0, "Deadly Blow hit/reuse");
    assert!(
        request_user_info(&mut dagger).mp < mp_before_dag,
        "Deadly Blow must consume MP"
    );
    assert_recast_rejected(&mut dagger, 263, false);
    let mob_dag2 = admin_spawn_npc(&mut dagger, 1, ARENA_X + 20, ARENA_Y + 12_000, ARENA_Z);
    target_entity(&mut dagger, mob_dag2);
    let (lb_started, _) = cast_and_wait_launch(&mut dagger, 344, false);
    assert!(lb_started.4 > 0 && lb_started.5 > 0, "Lethal Blow hit/reuse");
    assert_recast_rejected(&mut dagger, 344, false);
    let mob_dag3 = admin_spawn_npc(&mut dagger, 1, ARENA_X + 20, ARENA_Y + 12_000, ARENA_Z);
    target_entity(&mut dagger, mob_dag3);
    let (bluff_started, _) = cast_and_wait_launch(&mut dagger, 358, false);
    assert!(bluff_started.4 > 0 && bluff_started.5 > 0, "Bluff hit/reuse");
    assert_recast_rejected(&mut dagger, 358, false);

    // -----------------------------------------------------------------------
    eprintln!("PASS 3/10 Dagger (Adventurer 93)");
    // 4. Human Tank: HF(0) -> Knight(4) -> Paladin(5) -> Phoenix Knight(90)
    // -----------------------------------------------------------------------
    let (mut tank, _, _) = connect_create_and_enter(&server, "h_tank", "ArchTank", 0, 0, 0);
    admin_teleport(&mut tank, ARENA_X, ARENA_Y, ARENA_Z);
    promote_chain(&mut tank, priest_id, &[(20, 4), (40, 5), (76, 90)], false);
    admin_set_level_nolearn(&mut tank, 78);
    acquire_skill_checked(&mut tank, "ArchTank", priest_id, 110, 1, None, false);
    acquire_skill_checked(&mut tank, "ArchTank", priest_id, 341, 1, None, false);
    let ui_tank_pre = request_user_info(&mut tank);
    let (_, ud_seq) = cast_and_wait_launch(&mut tank, 110, false);
    let ui_tank_ud = request_user_info(&mut tank);
    assert!(
        ui_tank_ud.p_def >= ui_tank_pre.p_def + 1500,
        "Ultimate Defense did not boost P.Def: before={} after={}",
        ui_tank_pre.p_def,
        ui_tank_ud.p_def
    );
    assert!(
        active_abnormal_skill_ids(&tank, ud_seq).contains(&110),
        "Ultimate Defense(110) missing from AbnormalStatusUpdate"
    );
    assert_recast_rejected(&mut tank, 110, false);
    let tank_hp_before = request_user_info(&mut tank).hp;
    target_entity(&mut tank, ui_tank_pre.actor_id);
    let (tol_started, _) = cast_and_wait_launch(&mut tank, 341, false);
    assert!(
        tol_started.5 >= 60_000,
        "Touch of Life must carry long reuse, got {}ms",
        tol_started.5
    );
    assert!(
        tank_hp_before > 1621,
        "Phoenix Knight Lv78 HP ({tank_hp_before}) should exceed Touch of Life cost"
    );
    assert_recast_rejected(&mut tank, 341, false);

    // -----------------------------------------------------------------------
    eprintln!("PASS 4/10 Tank (Phoenix Knight 90)");
    // 5. Human Summoner: HM(10) -> Wizard(11) -> Warlock(14) -> Arcana Lord(96)
    // -----------------------------------------------------------------------
    let (mut summoner, _, _) = connect_create_and_enter(&server, "h_sum", "ArchSum", 0, 0, 10);
    admin_teleport(&mut summoner, ARENA_X, ARENA_Y, ARENA_Z);
    promote_chain(&mut summoner, priest_id, &[(20, 11), (40, 14), (76, 96)], false);
    admin_set_level_nolearn(&mut summoner, 78);
    acquire_skill_checked(
        &mut summoner,
        "ArchSum",
        priest_id,
        1111,
        1,
        Some(BOOK_SUMMON_KAT),
        true,
    );
    acquire_skill_checked(
        &mut summoner,
        "ArchSum",
        priest_id,
        1346,
        1,
        Some(BOOK_WARRIOR_SERVITOR),
        false,
    );
    acquire_skill_checked(
        &mut summoner,
        "ArchSum",
        priest_id,
        1350,
        1,
        Some(BOOK_WARRIOR_BANE),
        false,
    );
    let sum_mp_neg = request_user_info(&mut summoner).mp;
    assert_skill_rejected(&mut summoner, 1111, false, "summoner missing D-crystals");
    assert_eq!(request_user_info(&mut summoner).mp, sum_mp_neg);
    let cry_before = item_amount(
        &admin_give_item(&mut summoner, "ArchSum", ITEM_CRYSTAL_D, 10),
        ITEM_CRYSTAL_D,
    );
    let (_, sum_seq) = cast_and_wait_launch(&mut summoner, 1111, false);
    let pet_info = summoner
        .packets_from(sum_seq)
        .find_map(|p| decode_pet_info_header(&p.body))
        .expect("expected PetInfo(0xb1) after Summon Kat the Cat");
    assert_eq!(
        pet_info.0, 1,
        "expected servitor summon_type=1, got {}",
        pet_info.0
    );
    assert!(
        item_amount(&request_items(&mut summoner), ITEM_CRYSTAL_D) < cry_before,
        "Summon Kat the Cat did not consume D-crystals"
    );
    assert_skill_rejected(&mut summoner, 1346, false, "Warrior Servitor without Spirit Ore");
    let ore_before = item_amount(
        &admin_give_item(&mut summoner, "ArchSum", ITEM_SPIRIT_ORE, 20),
        ITEM_SPIRIT_ORE,
    );
    let (_, _ws_seq) = cast_and_wait_launch(&mut summoner, 1346, false);
    assert_eq!(
        item_amount(&request_items(&mut summoner), ITEM_SPIRIT_ORE),
        ore_before - 10,
        "Warrior Servitor(1346) must consume 10 Spirit Ore"
    );
    assert_recast_rejected(&mut summoner, 1346, false);

    // -----------------------------------------------------------------------
    eprintln!("PASS 5/10 Summoner (Arcana Lord 96)");
    // 6. Human Buffer: HM(10) -> Cleric(15) -> Prophet(17) -> Hierophant(98)
    // -----------------------------------------------------------------------
    let (mut buffer, _, _) = connect_create_and_enter(&server, "h_buf", "ArchBuf", 0, 0, 10);
    admin_teleport(&mut buffer, ARENA_X, ARENA_Y, ARENA_Z);
    promote_chain(&mut buffer, priest_id, &[(20, 15), (40, 17), (76, 98)], false);
    admin_set_level_nolearn(&mut buffer, 78);
    admin_give_item(&mut buffer, "ArchBuf", ITEM_CLUB, 1);
    equip_item(&mut buffer, ITEM_CLUB);
    acquire_skill_checked(&mut buffer, "ArchBuf", priest_id, 1068, 3, Some(BOOK_MIGHT), true);
    acquire_skill_checked(&mut buffer, "ArchBuf", priest_id, 1040, 1, Some(BOOK_SHIELD), false);
    acquire_skill_checked(
        &mut buffer,
        "ArchBuf",
        priest_id,
        1356,
        1,
        Some(BOOK_PROPHECY_OF_FIRE),
        false,
    );
    let buf_pre = request_user_info(&mut buffer);
    target_entity(&mut buffer, buf_pre.actor_id);
    let (_, might_seq) = cast_and_wait_launch(&mut buffer, 1068, false);
    assert!(active_abnormal_skill_ids(&buffer, might_seq).contains(&1068));
    let buf_might = request_user_info(&mut buffer);
    assert!(buf_might.p_atk > buf_pre.p_atk, "Might lv3 did not increase P.Atk: {} -> {}", buf_pre.p_atk, buf_might.p_atk);
    let (_, shield_seq) = cast_and_wait_launch(&mut buffer, 1040, false);
    assert!(active_abnormal_skill_ids(&buffer, shield_seq).contains(&1040));
    let buf_shield = request_user_info(&mut buffer);
    assert!(buf_shield.p_def > buf_might.p_def, "Shield did not increase P.Def: {} -> {}", buf_might.p_def, buf_shield.p_def);
    assert_skill_rejected(&mut buffer, 1356, false, "Prophecy of Fire without Spirit Ore");
    let pof_ore_before = item_amount(
        &admin_give_item(&mut buffer, "ArchBuf", ITEM_SPIRIT_ORE, 10),
        ITEM_SPIRIT_ORE,
    );
    let (_, pof_seq) = cast_and_wait_launch(&mut buffer, 1356, false);
    assert!(active_abnormal_skill_ids(&buffer, pof_seq).contains(&1356));
    assert_eq!(
        item_amount(&request_items(&mut buffer), ITEM_SPIRIT_ORE),
        pof_ore_before - 5,
        "Prophecy of Fire must consume 5 Spirit Ore"
    );
    let buf_pof = request_user_info(&mut buffer);
    assert!(buf_pof.max_hp > buf_shield.max_hp && buf_pof.p_def > buf_shield.p_def, "Prophecy of Fire did not boost Max HP / P.Def: hp {}->{}, pdef {}->{}", buf_shield.max_hp, buf_pof.max_hp, buf_shield.p_def, buf_pof.p_def);
    assert_recast_rejected(&mut buffer, 1356, false);

    // -----------------------------------------------------------------------
    eprintln!("PASS 6/10 Buffer (Hierophant 98)");
    // 7. Human Healer: HM(10) -> Cleric(15) -> Bishop(16) -> Cardinal(97)
    // -----------------------------------------------------------------------
    let (mut healer, _, _) = connect_create_and_enter(&server, "h_heal", "ArchHeal", 0, 0, 10);
    admin_teleport(&mut healer, ARENA_X, ARENA_Y, ARENA_Z);
    promote_chain(&mut healer, priest_id, &[(20, 15), (40, 16), (76, 97)], false);
    admin_set_level_nolearn(&mut healer, 78);
    acquire_skill_checked(
        &mut healer,
        "ArchHeal",
        priest_id,
        1015,
        1,
        Some(BOOK_BATTLE_HEAL),
        true,
    );
    acquire_skill_checked(
        &mut healer,
        "ArchHeal",
        priest_id,
        1217,
        1,
        Some(BOOK_GREATER_HEAL),
        false,
    );
    acquire_skill_checked(
        &mut healer,
        "ArchHeal",
        priest_id,
        1335,
        1,
        Some(BOOK_BALANCE_LIFE),
        false,
    );
    let healer_ui = request_user_info(&mut healer);
    target_entity(&mut healer, healer_ui.actor_id);
    let heal_mp_pre = healer_ui.mp;
    let _ = cast_and_wait_launch(&mut healer, 1015, false);
    assert!(
        request_user_info(&mut healer).mp < heal_mp_pre,
        "Battle Heal must consume MP"
    );
    let _ = cast_and_wait_launch(&mut healer, 1217, false);
    assert_recast_rejected(&mut healer, 1217, false);
    tank.pump(Duration::from_millis(20));
    let inv_since = tank.next_seq();
    healer.ask_for_team_up("ArchTank", 0).expect("party invite tank");
    tank.wait_packet(inv_since, IO_TIMEOUT, |p| p.opcode == Some(0x39))
        .expect("tank sees party invite");
    tank.answer_for_team_up(1).expect("tank accepts party");
    healer.pump(Duration::from_millis(120));
    let _ = cast_and_wait_launch(&mut healer, 1335, false);
    assert_recast_rejected(&mut healer, 1335, false);

    // -----------------------------------------------------------------------
    eprintln!("PASS 7/10 Healer (Cardinal 97)");
    drop((nuker, archer, dagger, tank, summoner, buffer, healer));
    let status = server.stop_strict("c4-class-archetypes-human").expect("stop server");
    assert!(status.clean, "server did not exit cleanly");
}

#[test]
fn dwarf_and_racial_third_classes_live_tcp() {
    let mut server = spawn_c4_test_server("l2-w6-dwarf-races-");
    let (mut spawner, _, _) = connect_create_and_enter(&server, "h_spawner", "RaceSpawner", 4, 0, 53);
    admin_teleport(&mut spawner, ARENA_X, ARENA_Y, ARENA_Z);
    let priest_id =
        admin_spawn_npc(&mut spawner, HIGH_PRIEST_SYLVAIN_ID, ARENA_X - 40, ARENA_Y, ARENA_Z);
    drop(spawner);

    // 8. Dwarf Crafter: DF(53) -> Artisan(56) -> Warsmith(57) -> Maestro(118)
    // -----------------------------------------------------------------------
    let (mut crafter, _, _) = connect_create_and_enter(&server, "h_craft", "ArchCraft", 4, 0, 53);
    admin_teleport(&mut crafter, ARENA_X, ARENA_Y, ARENA_Z);
    let (_, maestro_raw) =
        promote_chain(&mut crafter, priest_id, &[(20, 56), (40, 57), (76, 118)], false);
    let maestro_ui = admin_set_level_nolearn(&mut crafter, 78);
    assert_eq!(
        [
            maestro_ui.str_stat,
            maestro_ui.dex,
            maestro_ui.con,
            maestro_ui.int_stat,
            maestro_ui.wit,
            maestro_ui.men
        ],
        [39, 29, 45, 20, 10, 27],
        "Maestro(118) must preserve Dwarf base stats"
    );
    assert_eq!(
        decode_user_info_is_crafter(&maestro_raw).expect("decode is_crafter"),
        1,
        "Maestro(118) must retain is_crafter=1 flag"
    );
    acquire_skill_checked(&mut crafter, "ArchCraft", priest_id, 172, 1, None, false);
    acquire_skill_checked(
        &mut crafter,
        "ArchCraft",
        priest_id,
        25,
        1,
        Some(BOOK_SUMMON_MECH_GOLEM),
        true,
    );
    let inv_rec = admin_give_item(&mut crafter, "ArchCraft", ITEM_RECIPE_WOODEN_ARROW, 1);
    let rec_obj = item_obj_id(&inv_rec, ITEM_RECIPE_WOODEN_ARROW).expect("recipe obj id");
    crafter.use_item(rec_obj).expect("register recipe");
    crafter.pump(Duration::from_millis(120));
    let book_since = crafter.next_seq();
    send_recipe_book_open(&mut crafter, 0);
    let book_pkt = crafter
        .wait_packet(book_since, IO_TIMEOUT, |p| p.opcode == Some(0xd6))
        .expect("wait RecipeBookItemList");
    let (is_dw, _, rids) = decode_recipe_book_item_list(&book_pkt.body).expect("decode recipe book");
    assert!(
        is_dw && rids.contains(&1),
        "recipe 1 missing from Dwarven recipe book: {rids:?}"
    );
    let neg_craft_since = crafter.next_seq();
    send_recipe_item_make_self(&mut crafter, 1);
    let neg_info = crafter
        .wait_packet(neg_craft_since, IO_TIMEOUT, |p| p.opcode == Some(0xd7))
        .expect("wait RecipeItemMakeInfo fail");
    assert_eq!(
        decode_recipe_item_make_info(&neg_info.body)
            .expect("decode make info")
            .4,
        0,
        "crafting without materials must report status=0"
    );
    admin_give_item(&mut crafter, "ArchCraft", ITEM_STEM, 4);
    admin_give_item(&mut crafter, "ArchCraft", ITEM_IRON_ORE, 2);
    let mp_pre_craft = request_user_info(&mut crafter).mp;
    let arrows_pre_craft = item_amount(&request_items(&mut crafter), ITEM_WOODEN_ARROW);
    let ok_craft_since = crafter.next_seq();
    send_recipe_item_make_self(&mut crafter, 1);
    let ok_info = crafter
        .wait_packet(ok_craft_since, IO_TIMEOUT, |p| p.opcode == Some(0xd7))
        .expect("wait RecipeItemMakeInfo success");
    assert_eq!(
        decode_recipe_item_make_info(&ok_info.body)
            .expect("decode make info")
            .4,
        1,
        "100% Wooden Arrow craft with materials must succeed"
    );
    let post_craft_items = request_items(&mut crafter);
    assert_eq!(
        item_amount(&post_craft_items, ITEM_WOODEN_ARROW),
        arrows_pre_craft + 500
    );
    assert_eq!(item_amount(&post_craft_items, ITEM_STEM), 0);
    assert_eq!(item_amount(&post_craft_items, ITEM_IRON_ORE), 0);
    assert!(
        request_user_info(&mut crafter).mp < mp_pre_craft,
        "craft must deduct MP"
    );
    assert_skill_rejected(&mut crafter, 25, false, "Mechanic Golem without C-crystals");
    let ccry_before = item_amount(
        &admin_give_item(&mut crafter, "ArchCraft", ITEM_CRYSTAL_C, 5),
        ITEM_CRYSTAL_C,
    );
    let (_, mg_seq) = cast_and_wait_launch(&mut crafter, 25, false);
    assert!(
        crafter
            .packets_from(mg_seq)
            .any(|p| decode_pet_info_header(&p.body).is_some()),
        "expected PetInfo after Summon Mechanic Golem"
    );
    assert!(item_amount(&request_items(&mut crafter), ITEM_CRYSTAL_C) < ccry_before);

    // -----------------------------------------------------------------------
    eprintln!("PASS 8/10 Crafter (Maestro 118)");
    // 9. Dwarf Spoiler: DF(53) -> Scavenger(54) -> BH(55) -> Fortune Seeker(117)
    // -----------------------------------------------------------------------
    let (mut spoiler, _, _) = connect_create_and_enter(&server, "h_spoil", "ArchSpoil", 4, 0, 53);
    admin_teleport(&mut spoiler, ARENA_X, ARENA_Y, ARENA_Z);
    promote_chain(&mut spoiler, priest_id, &[(20, 54), (40, 55), (76, 117)], false);
    let fs_ui = admin_set_level_nolearn(&mut spoiler, 78);
    assert_eq!(
        [
            fs_ui.str_stat,
            fs_ui.dex,
            fs_ui.con,
            fs_ui.int_stat,
            fs_ui.wit,
            fs_ui.men
        ],
        [39, 29, 45, 20, 10, 27],
        "Fortune Seeker(117) must preserve Dwarf base stats"
    );
    acquire_skill_checked(&mut spoiler, "ArchSpoil", priest_id, 254, 1, None, false);
    acquire_skill_checked(&mut spoiler, "ArchSpoil", priest_id, 42, 1, None, false);
    acquire_skill_checked(&mut spoiler, "ArchSpoil", priest_id, 347, 1, None, false);
    admin_teleport(&mut spoiler, ARENA_X, ARENA_Y + 15_000, ARENA_Z);
    let spoil_mob = admin_spawn_npc(&mut spoiler, SPOIL_MOB_ID, ARENA_X + 20, ARENA_Y + 15_000, ARENA_Z);
    target_entity(&mut spoiler, spoil_mob);
    assert_skill_rejected(&mut spoiler, 42, false, "Sweeper on live unspoiled mob");
    let mut spoiled = false;
    for attempt in 0..5 {
        let (_, s_seq) = cast_and_wait_launch(&mut spoiler, 254, false);
        if spoiler.packets_from(s_seq).any(|p| {
            p.opcode == Some(0x64)
                && decode_system_message(&p.body).is_ok_and(|m| m.message_id == SYSMSG_SPOIL_ACTIVATED)
        }) {
            spoiled = true;
            break;
        }
        assert!(
            attempt < 4,
            "Spoil(254) did not land in 5 attempts on Lv1 Gremlin"
        );
        spoiler.pump(Duration::from_millis(11_000));
    }
    assert!(spoiled);
    wait_for_mob_die_or_kill(&mut spoiler, spoil_mob, None);
    target_entity(&mut spoiler, spoil_mob);
    let (_, sweep_seq) = cast_and_wait_launch(&mut spoiler, 42, false);
    assert!(
        spoiler.packets_from(sweep_seq).any(|p| p.opcode == Some(0x12)
            && PacketReader::new(&p.body).read_d().ok() == Some(spoil_mob)),
        "Sweeper did not delete swept corpse {spoil_mob}"
    );
    admin_give_item(&mut spoiler, "ArchSpoil", ITEM_CLUB, 1);
    equip_item(&mut spoiler, ITEM_CLUB);
    let eq_mob = admin_spawn_npc(&mut spoiler, 1, ARENA_X + 20, ARENA_Y + 15_000, ARENA_Z);
    target_entity(&mut spoiler, eq_mob);
    // Negative control: Earthquake(347) requires a Polearm, so Club must be rejected.
    assert_skill_rejected(&mut spoiler, 347, false, "Earthquake with Club instead of Polearm");
    admin_give_item(&mut spoiler, "ArchSpoil", ITEM_SHORT_SPEAR, 1);
    equip_item(&mut spoiler, ITEM_SHORT_SPEAR);
    let fs_pre_eq = request_user_info(&mut spoiler);
    let (eq_started, _) = cast_and_wait_launch(&mut spoiler, 347, false);
    assert!(eq_started.4 > 0 && eq_started.5 > 0, "Earthquake hit/reuse");
    let fs_post_eq = request_user_info(&mut spoiler);
    assert!(
        fs_post_eq.mp < fs_pre_eq.mp && fs_post_eq.hp < fs_pre_eq.hp,
        "Earthquake must consume MP and HP: mp {}->{}, hp {}->{}",
        fs_pre_eq.mp, fs_post_eq.mp, fs_pre_eq.hp, fs_post_eq.hp
    );
    assert_recast_rejected(&mut spoiler, 347, false);

    // -----------------------------------------------------------------------
    eprintln!("PASS 9/10 Spoiler (Fortune Seeker 117)");
    // 10. Elf / Dark Elf / Orc 3rd-class base stat & is_spellcaster matrix
    // -----------------------------------------------------------------------
    let race3_checks: &[(&str, &str, i32, i32, &[(i32, i32)], [i32; 6], i32, i32, bool)] = &[
        ("h_elfmm", "RaceElfMM", 1, 25, &[(20, 26), (40, 27), (76, 103)], [21, 24, 25, 37, 23, 40], 85, 122, true),
        ("h_desh", "RaceDeSH", 2, 38, &[(20, 39), (40, 40), (76, 110)], [23, 23, 24, 44, 19, 37], 85, 122, true),
        ("h_orcti", "RaceOrcTi", 3, 44, &[(20, 45), (40, 46), (76, 113)], [40, 26, 47, 18, 12, 27], 70, 117, false),
        ("h_orcdo", "RaceOrcDo", 3, 49, &[(20, 50), (40, 51), (76, 115)], [27, 24, 31, 31, 15, 42], 70, 121, true),
    ];
    for &(acct, cname, race, start_cid, steps, expected_stats, walk, run, is_mystic) in race3_checks {
        let (mut c, _, _) = connect_create_and_enter(&server, acct, cname, race, 0, start_cid);
        admin_teleport(&mut c, ARENA_X, ARENA_Y, ARENA_Z);
        let parent_cid = steps[steps.len() - 2].1;
        let third_cid = steps[steps.len() - 1].1;
        promote_chain(&mut c, priest_id, &steps[..steps.len() - 1], false);
        for it in request_items(&mut c) {
            if it.equipped {
                let _ = c.use_item(it.object_id);
            }
        }
        admin_set_level_nolearn(&mut c, 78);
        let parent_naked = request_user_info(&mut c);
        assert_eq!(parent_naked.class_id, parent_cid);
        change_class_via_priest_ok(&mut c, priest_id, third_cid);
        let third_naked = request_user_info(&mut c);
        assert_eq!(
            [
                third_naked.str_stat,
                third_naked.dex,
                third_naked.con,
                third_naked.int_stat,
                third_naked.wit,
                third_naked.men
            ],
            expected_stats,
            "{cname} (class {third_cid}) lost racial base stats"
        );
        assert_eq!(
            (third_naked.walk_spd, third_naked.run_spd),
            (walk, run),
            "{cname} speed mismatch"
        );
        if is_mystic {
            assert_eq!(
                third_naked.p_def, parent_naked.p_def,
                "{cname} (3rd-class mystic {third_cid}) unarmored P.Def ({}) diverged from parent {parent_cid} ({})",
                third_naked.p_def, parent_naked.p_def
            );
        }
    }

    eprintln!("PASS 10/10 Elf/DE/Orc 3rd-class base stats & is_spellcaster");
    drop((crafter, spoiler));
    let status = server.stop_strict("c4-class-archetypes").expect("stop server");
    assert!(status.clean, "server did not exit cleanly");
}
