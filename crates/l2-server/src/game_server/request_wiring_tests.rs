//! Live headless TCP regression coverage for Wave 1 request wiring:
//! skills list + cooldowns, macros, shortcuts, wired simple requests, guard
//! families, and clan management packets.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use l2_c4_protocol::wire::PacketReader;
use l2_hot_world_core::FLAG_MOVING;

use crate::auth_server::SessionAdmissionBook;
use crate::data_loader::LoadedWorldData;
use crate::persistence::{
    MacroRecord, NewCharacterSpec, NewItemSpec, NewSkillSpec, WorldStore,
};

use super::tests::{
    send_auth_login, send_char_selected, send_enter_world, send_logout, send_protocol_version,
    RawClient, TempDirGuard,
};
use super::*;

const PROTOCOL: i32 = 656;

// ---------------------------------------------------------------------------
// Minimal exact-length client packet builders (no framing/padding side effects)
// ---------------------------------------------------------------------------

fn packet(opcode: u8, tail: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(1 + tail.len());
    buf.push(opcode);
    buf.extend_from_slice(tail);
    buf
}

fn push_d(buf: &mut Vec<u8>, value: i32) {
    buf.extend_from_slice(&value.to_le_bytes());
}

fn push_h(buf: &mut Vec<u8>, value: i16) {
    buf.extend_from_slice(&value.to_le_bytes());
}

fn push_c(buf: &mut Vec<u8>, value: u8) {
    buf.push(value);
}

fn push_s(buf: &mut Vec<u8>, text: &str) {
    for unit in text.encode_utf16() {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    buf.extend_from_slice(&[0, 0]);
}

fn d_packet(opcode: u8, value: i32) -> Vec<u8> {
    let mut buf = vec![opcode];
    push_d(&mut buf, value);
    buf
}

fn dd_packet(opcode: u8, a: i32, b: i32) -> Vec<u8> {
    let mut buf = vec![opcode];
    push_d(&mut buf, a);
    push_d(&mut buf, b);
    buf
}

fn ddd_packet(opcode: u8, a: i32, b: i32, c: i32) -> Vec<u8> {
    let mut buf = vec![opcode];
    push_d(&mut buf, a);
    push_d(&mut buf, b);
    push_d(&mut buf, c);
    buf
}

// ---------------------------------------------------------------------------
// Server / character helpers
// ---------------------------------------------------------------------------

struct TestEnv {
    server: GameServer,
    port: u16,
    store: Arc<Mutex<WorldStore>>,
    #[allow(dead_code)]
    temp: TempDirGuard,
    world_data: Arc<LoadedWorldData>,
}

impl TestEnv {
    fn start(tag: &str) -> Self {
        Self::start_with_data(tag, Arc::new(LoadedWorldData::minimal_builtin()))
    }

    /// Starts the server against the real C4 data directory (needed for shot
    /// per-action costs and graded weapons that the minimal fixture omits).
    fn start_real(tag: &str) -> Self {
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(
            LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data"),
        );
        Self::start_with_data(tag, world_data)
    }

    fn start_with_data(tag: &str, world_data: Arc<LoadedWorldData>) -> Self {
        let temp = TempDirGuard::new(tag);
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();
        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: PROTOCOL,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let server = GameServer::start(opts, Arc::clone(&world_data), Arc::clone(&store), admissions)
            .unwrap();
        let port = server.local_port();
        Self {
            server,
            port,
            store,
            temp,
            world_data,
        }
    }

    fn make_item(&self, self_id: u32, amount: i64, equipped: bool, slot: i32) -> NewItemSpec {
        let wire = self.world_data.item_wire.get(&self_id);
        NewItemSpec {
            self_id,
            name: wire
                .map(|w| w.name.clone())
                .unwrap_or_else(|| format!("Item {self_id}")),
            amount,
            equipped,
            slot,
            class1: wire.map(|w| w.class1).unwrap_or(4),
            class2: wire.map(|w| w.class2).unwrap_or(5),
        }
    }

    /// Seeds account + character directly in SQLite (skills/items already in the
    /// requested state, no CreateNewChar round trip needed).
    fn seed_character(
        &self,
        account: &str,
        name: &str,
        class_id: u32,
        race: i32,
        extra_items: Vec<NewItemSpec>,
        extra_skills: Vec<NewSkillSpec>,
    ) -> i64 {
        let (max_hp, max_mp, max_cp) = self.world_data.vitals_for(class_id, 1);
        let spawn = self.world_data.default_spawn_for_class(class_id);
        let mut items: Vec<NewItemSpec> = self
            .world_data
            .starter_items_for_class(class_id)
            .iter()
            .map(|spec| {
                let mut item = self.make_item(spec.self_id, spec.amount, spec.equipped, 0);
                // Keep starter equipment paperdoll slots from the item wire table.
                if let Some(wire) = self.world_data.item_wire.get(&spec.self_id) {
                    item.slot = wire.slot as i32;
                }
                item
            })
            .collect();
        items.extend(extra_items);

        let mut skills: Vec<NewSkillSpec> = self
            .world_data
            .base_skills_for_class(class_id)
            .into_iter()
            .map(|sk| NewSkillSpec {
                self_id: sk.self_id,
                name: sk.name,
                passive: sk.passive,
                level: sk.level,
            })
            .collect();
        for skill in extra_skills {
            if let Some(existing) = skills
                .iter_mut()
                .find(|entry| entry.self_id == skill.self_id)
            {
                *existing = skill;
            } else {
                skills.push(skill);
            }
        }

        let mut store = self.store.lock().unwrap();
        store.ensure_account(account, "").unwrap();
        let created = store
            .create_character(NewCharacterSpec {
                username: account.to_string(),
                name: name.to_string(),
                class_id: class_id as i32,
                race,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: max_hp,
                max_hp,
                mp: max_mp,
                max_mp,
                cp: max_cp,
                max_cp,
                loc_x: spawn.loc_x,
                loc_y: spawn.loc_y,
                loc_z: spawn.loc_z,
                starter_items: items,
                starter_skills: skills,
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        created.id
    }

    fn item_id(&self, char_id: i64, self_id: u32) -> i64 {
        self.store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .find(|item| item.self_id == self_id)
            .unwrap()
            .id
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        self.server.close();
    }
}

fn connect_and_select(port: u16, account: &str, slot: i32) -> RawClient {
    let mut client = RawClient::connect(port, [0u8; 8]);
    send_protocol_version(&mut client, PROTOCOL);
    assert_eq!(client.recv_packet()[0], 0x00);
    send_auth_login(&mut client, account, 0, 0);
    assert_eq!(client.recv_packet()[0], 0x13);
    send_char_selected(&mut client, slot);
    assert_eq!(client.recv_packet()[0], 0x15);
    client
}

fn drain_enter_world(client: &mut RawClient) {
    // ConsoleText welcome (id 34, 0x64) is the final EnterWorld packet.
    let _ = client.recv_until_opcode(0x64);
}

fn login_and_enter(port: u16, account: &str, slot: i32) -> RawClient {
    let mut client = connect_and_select(port, account, slot);
    send_enter_world(&mut client);
    drain_enter_world(&mut client);
    client
}

fn is_ambient_other_move(pkt: &[u8], self_char_id: i32) -> bool {
    // Skip ambient NPC/other-actor MoveToLocation (0x01) broadcasts.
    pkt.len() >= 5
        && pkt[0] == 0x01
        && i32::from_le_bytes([pkt[1], pkt[2], pkt[3], pkt[4]]) != self_char_id
}

fn recv_ignoring_ambient_move(client: &mut RawClient, self_char_id: i32) -> Vec<u8> {
    loop {
        let pkt = client.recv_packet();
        if !is_ambient_other_move(&pkt, self_char_id) && !is_ambient_vitals_regen(&pkt) {
            return pkt;
        }
    }
}

fn expect_silence_ignoring_ambient_move(client: &mut RawClient, self_char_id: i32) {
    let deadline = Instant::now() + Duration::from_millis(150);
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        if remaining.is_zero() {
            break;
        }
        if let Some(pkt) = client.try_recv_packet(remaining) {
            if is_ambient_other_move(&pkt, self_char_id) || is_ambient_vitals_regen(&pkt) {
                continue;
            }
            let op = pkt.first().copied().unwrap_or(0);
            panic!(
                "expected no response packet, got opcode 0x{op:02x} (len {})",
                pkt.len()
            );
        }
    }
}

fn send_expect_action_failed_ignoring_ambient(
    client: &mut RawClient,
    self_char_id: i32,
    body: Vec<u8>,
) {
    client.send_packet(body);
    let reply = recv_ignoring_ambient_move(client, self_char_id);
    assert_eq!(
        reply[0], 0x25,
        "expected ActionFailed (0x25), got 0x{:02x}",
        reply[0]
    );
}

/// Returns true only for a pure passive vitals regen `StatusUpdate (0x0e)`
/// (`attr_count == 6` from `build_vitals_status_update`), never load updates (`attr_count == 8`).
fn is_ambient_vitals_regen(pkt: &[u8]) -> bool {
    if pkt.first() != Some(&0x0e) {
        return false;
    }
    let mut r = PacketReader::new(pkt);
    r.read_d().is_ok() && r.read_d().ok() == Some(6)
}

fn expect_silence(client: &mut RawClient) {
    let deadline = Instant::now() + Duration::from_millis(150);
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        if remaining.is_zero() {
            break;
        }
        if let Some(pkt) = client.try_recv_packet(remaining) {
            if is_ambient_vitals_regen(&pkt) {
                continue;
            }
            let op = pkt.first().copied().unwrap_or(0);
            panic!(
                "expected no response packet, got opcode 0x{op:02x} (len {})",
                pkt.len()
            );
        }
    }
}

/// Drains queued broadcast packets (for example the clan crest appearance
/// refresh) before an assertion that expects the next packet to be a reply.
fn drain_client(client: &mut RawClient) {
    while client.try_recv_packet(Duration::from_millis(80)).is_some() {}
}

fn send_expect_action_failed(client: &mut RawClient, body: Vec<u8>) {
    client.send_packet(body);
    let reply = client.recv_packet();
    assert_eq!(
        reply[0], 0x25,
        "expected ActionFailed (0x25), got 0x{:02x}",
        reply[0]
    );
}

fn parse_skills_list(pkt: &[u8]) -> Vec<(i32, i32, i32)> {
    let mut r = PacketReader::new(pkt);
    assert_eq!(r.opcode(), Some(0x58), "expected SkillsList");
    let count = r.read_d().unwrap() as usize;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        entries.push((
            r.read_d().unwrap(),
            r.read_d().unwrap(),
            r.read_d().unwrap(),
        ));
    }
    entries
}

/// Extracts `(base_run, base_walk, move_mult, atk_spd_mult)` from a C4 UserInfo.
fn read_user_info_movement(pkt: &[u8]) -> (i32, i32, f64, f64) {
    let mut r = PacketReader::new(pkt);
    assert_eq!(r.opcode(), Some(0x04), "expected UserInfo");
    for _ in 0..5 {
        r.read_d().unwrap();
    }
    let _ = r.read_s().unwrap();
    for _ in 0..11 {
        r.read_d().unwrap(); // race..MEN
    }
    for _ in 0..5 {
        r.read_d().unwrap(); // max_hp, hp, max_mp, mp, sp
    }
    let _ = (r.read_d().unwrap(), r.read_d().unwrap()); // total/max load (C4 dwords)
    let _ = r.read_d().unwrap(); // 0x28
    for _ in 0..32 {
        r.read_d().unwrap(); // paperdoll ids + self ids
    }
    for _ in 0..10 {
        r.read_d().unwrap(); // p_atk..m_def
    }
    let _ = (r.read_d().unwrap(), r.read_d().unwrap()); // pvp_flag, karma
    let run = r.read_d().unwrap();
    let walk = r.read_d().unwrap();
    for _ in 0..6 {
        r.read_d().unwrap(); // swim + floating/flying
    }
    let move_mult = r.read_f().unwrap();
    let atk_spd_mult = r.read_f().unwrap();
    (run, walk, move_mult, atk_spd_mult)
}

/// Extracts `(base_run, base_walk, move_mult, atk_spd_mult, running)` from a C4 CharInfo.
fn read_char_info_movement(pkt: &[u8]) -> (i32, i32, f64, f64, u8) {
    let mut r = PacketReader::new(pkt);
    assert_eq!(r.opcode(), Some(0x03), "expected CharInfo");
    for _ in 0..5 {
        r.read_d().unwrap();
    }
    let _ = r.read_s().unwrap();
    for _ in 0..14 {
        r.read_d().unwrap(); // race..hair slot
    }
    for _ in 0..6 {
        r.read_d().unwrap(); // pvp, karma, cast_spd, atk_spd, pvp, karma
    }
    let run = r.read_d().unwrap();
    let walk = r.read_d().unwrap();
    for _ in 0..6 {
        r.read_d().unwrap(); // swim + floating/flying
    }
    let move_mult = r.read_f().unwrap();
    let atk_spd_mult = r.read_f().unwrap();
    let _ = (r.read_f().unwrap(), r.read_f().unwrap()); // radius, size
    for _ in 0..3 {
        r.read_d().unwrap(); // hair, hair_color, face
    }
    let _ = r.read_s().unwrap(); // title
    for _ in 0..5 {
        r.read_d().unwrap(); // clan, crest, ally, ally_crest, 0
    }
    let _standing = r.read_c().unwrap();
    let running = r.read_c().unwrap();
    (run, walk, move_mult, atk_spd_mult, running)
}

fn send_skills_list_request(client: &mut RawClient) {
    client.send_packet(packet(0x3f, &[]));
}

fn send_cool_time_request(client: &mut RawClient) {
    client.send_packet(packet(0x9d, &[]));
}

fn send_skill_use(client: &mut RawClient, skill_id: i32) {
    let mut buf = vec![0x2f];
    push_d(&mut buf, skill_id);
    push_d(&mut buf, 0);
    push_c(&mut buf, 0);
    client.send_packet(buf);
}

fn send_action_use(client: &mut RawClient, action_id: i32, ctrl: i32, shift: u8) {
    let mut buf = vec![0x45];
    push_d(&mut buf, action_id);
    push_d(&mut buf, ctrl);
    push_c(&mut buf, shift);
    client.send_packet(buf);
}

fn send_add_shortcut(client: &mut RawClient, kind: i32, slot: i32, id: i32, unknown: i32) {
    let mut buf = vec![0x33];
    push_d(&mut buf, kind);
    push_d(&mut buf, slot);
    push_d(&mut buf, id);
    push_d(&mut buf, unknown);
    client.send_packet(buf);
}

fn send_remove_shortcut(client: &mut RawClient, slot: i32) {
    client.send_packet(d_packet(0x35, slot));
}

fn send_macro_make(
    client: &mut RawClient,
    id: i32,
    name: &str,
    descr: &str,
    acronym: &str,
    icon: u8,
    commands: &[(u8, u8, i32, u8, &str)],
) {
    let mut buf = vec![0xc1];
    push_d(&mut buf, id);
    push_s(&mut buf, name);
    push_s(&mut buf, descr);
    push_s(&mut buf, acronym);
    push_c(&mut buf, icon);
    push_c(&mut buf, commands.len() as u8);
    for &(entry, cmd_type, d1, d2, command) in commands {
        push_c(&mut buf, entry);
        push_c(&mut buf, cmd_type);
        push_d(&mut buf, d1);
        push_c(&mut buf, d2);
        push_s(&mut buf, command);
    }
    client.send_packet(buf);
}

fn send_macro_delete(client: &mut RawClient, macro_id: i32) {
    client.send_packet(d_packet(0xc2, macro_id));
}

fn pledge_power_packet(member_id: i32, action: i32, privileges: Option<i32>) -> Vec<u8> {
    let mut buf = vec![0xc0];
    push_d(&mut buf, member_id);
    push_d(&mut buf, action);
    if let Some(value) = privileges {
        push_d(&mut buf, value);
    }
    buf
}

#[derive(Debug, PartialEq, Eq)]
struct ParsedMacro {
    id: i32,
    name: String,
    descr: String,
    acronym: String,
    icon: u8,
    commands: Vec<(u8, u8, i32, u8, String)>,
}

fn parse_macro_list_packet(pkt: &[u8]) -> (i32, u8, Option<ParsedMacro>) {
    let mut r = PacketReader::new(pkt);
    assert_eq!(r.opcode(), Some(0xe7), "expected MacroList");
    assert_eq!(r.read_c().unwrap(), 0);
    let revision = r.read_d().unwrap();
    let count = r.read_c().unwrap();
    let present = r.read_c().unwrap();
    let entry = if present == 1 {
        let id = r.read_d().unwrap();
        let name = r.read_s().unwrap();
        let descr = r.read_s().unwrap();
        let acronym = r.read_s().unwrap();
        let icon = r.read_c().unwrap();
        let command_count = r.read_c().unwrap() as usize;
        let mut commands = Vec::with_capacity(command_count);
        for _ in 0..command_count {
            let entry_index = r.read_c().unwrap();
            let cmd_type = r.read_c().unwrap();
            let d1 = r.read_d().unwrap();
            let d2 = r.read_c().unwrap();
            let command = r.read_s().unwrap();
            commands.push((entry_index, cmd_type, d1, d2, command));
        }
        Some(ParsedMacro {
            id,
            name,
            descr,
            acronym,
            icon,
            commands,
        })
    } else {
        None
    };
    (revision, count, entry)
}

fn read_macro_list_packets(client: &mut RawClient, macro_count: usize) -> Vec<(i32, u8, Option<ParsedMacro>)> {
    let mut out = Vec::with_capacity(macro_count);
    for _ in 0..macro_count {
        let pkt = client.recv_packet();
        out.push(parse_macro_list_packet(&pkt));
    }
    out
}

// ---------------------------------------------------------------------------
// P0: skills list (incl. armor-set passives), cooldown, shortcuts
// ---------------------------------------------------------------------------

#[test]
fn live_skills_list_armor_sets_cool_time_and_shortcuts_over_tcp() {
    let env = TestEnv::start("wave1_skills_shortcuts");
    let char_id = env.seed_character(
        "headless_1",
        "ArmorMage",
        10,
        0,
        vec![
            env.make_item(58, 1, true, 10),  // Mithril Breastplate (chest)
            env.make_item(59, 1, true, 11),  // Mithril Gaiters (legs)
            env.make_item(47, 1, true, 9),   // Mithril Helmet (head)
            env.make_item(628, 1, true, 8),  // Mithril Shield
            env.make_item(1060, 5, false, 0), // healing potions
        ],
        vec![NewSkillSpec {
            self_id: 1177,
            name: "Wind Strike".to_string(),
            passive: false,
            level: 3,
        }],
    );

    // Socket reads are raw-level except where noted; use 8s to avoid load flakes.
    let mut c = connect_and_select(env.port, "headless_1", 0);
    c.set_read_timeout(Duration::from_secs(8));
    send_enter_world(&mut c);

    assert_eq!(c.recv_packet()[0], 0x04, "UserInfo");
    assert_eq!(c.recv_packet()[0], 0x1b, "ItemsList");
    let henna = c.recv_packet();
    assert_eq!(henna[0], 0xe4, "empty HennaInfo");
    let mut hr = PacketReader::new(&henna);
    for _ in 0..6 {
        assert_eq!(hr.read_c().unwrap(), 0, "zeroed henna stat bytes");
    }
    assert_eq!(hr.read_d().unwrap(), 3);
    assert_eq!(hr.read_d().unwrap(), 0, "no drawn henna symbols");
    let (revision, count, entry) = parse_macro_list_packet(&c.recv_packet());
    assert_eq!((revision, count, entry), (1, 0, None), "empty MacroList on login");
    let etc = c.recv_packet();
    assert_eq!(etc[0], 0xf3, "EtcStatusUpdate");
    let mut etr = PacketReader::new(&etc);
    for _ in 0..5 {
        assert_eq!(etr.read_d().unwrap(), 0, "default EtcStatusUpdate state");
    }
    let enter_skills = parse_skills_list(&c.recv_packet());
    assert_eq!(
        enter_skills,
        vec![
            (1, 1, 118),
            (1, 1, 163),
            (1, 1, 194),
            (1, 1, 214),
            (0, 3, 1177),
            (0, 1, 1216),
            (0, 1, 1322),
            (1, 1, 3502),
            (1, 1, 3543),
        ],
        "EnterWorld SkillsList includes learned skills plus Mithril set and shield passives"
    );
    let ex_pkt = c.recv_packet();
    assert_eq!(ex_pkt[0], 0xfe, "ExStorageMaxCount");
    assert_eq!(PacketReader::new(&ex_pkt).read_h().unwrap(), 0x2e);
    assert_eq!(c.recv_packet()[0], 0x04, "computed UserInfo");
    assert_eq!(c.recv_packet()[0], 0x50, "PartySmallWindowDeleteAll");
    let day_night = c.recv_packet();
    assert!(
        matches!(day_night[0], 0x1c | 0x1d),
        "expected Sunrise (0x1c) or Sunset (0x1d), got 0x{:02x}",
        day_night[0]
    );
    assert_eq!(c.recv_packet()[0], 0x04, "final refresh UserInfo");
    assert_eq!(c.recv_packet()[0], 0xfe, "final refresh ExStorageMaxCount");
    let shortcut_init = c.recv_packet();
    assert_eq!(shortcut_init[0], 0x45, "ShortCutInit");
    let cool_pkt = c.recv_packet();
    assert_eq!(cool_pkt[0], 0xc1, "SkillCoolTime");
    assert_eq!(PacketReader::new(&cool_pkt).read_d().unwrap(), 0);
    assert_eq!(c.recv_packet()[0], 0x80, "QuestList");
    let welcome = c.recv_packet();
    assert_eq!(welcome[0], 0x64, "ConsoleText welcome");
    let mut wr = PacketReader::new(&welcome);
    assert_eq!(wr.read_d().unwrap(), 34, "welcome caption id");
    assert_eq!(wr.read_d().unwrap(), 0, "welcome has no params");

    // RequestSkillList (0x3f): ExStorageMaxCount first, then SkillsList.
    send_skills_list_request(&mut c);
    let ex2 = c.recv_packet();
    assert_eq!(ex2[0], 0xfe);
    let mut exr = PacketReader::new(&ex2);
    assert_eq!(exr.read_h().unwrap(), 0x2e);
    assert_eq!(exr.read_d().unwrap(), 80, "human inventory limit");
    assert_eq!(
        exr.read_d().unwrap(),
        100,
        "player warehouse limit (C4 non-dwarf base 100 + 6 * Expand Storage 1371 level)"
    );
    assert_eq!(exr.read_d().unwrap(), 20, "clan warehouse limit");
    assert_eq!(exr.read_d().unwrap(), 3, "private sell limit");
    assert_eq!(exr.read_d().unwrap(), 4, "private buy limit");
    assert_eq!(exr.read_d().unwrap(), 50, "dwarven recipe limit");
    assert_eq!(exr.read_d().unwrap(), 50, "common recipe limit");
    let requested_skills = parse_skills_list(&c.recv_packet());
    assert_eq!(requested_skills, enter_skills);

    // No cooldowns before casting.
    send_cool_time_request(&mut c);
    let cool0 = c.recv_packet();
    assert_eq!(cool0[0], 0xc1);
    assert_eq!(PacketReader::new(&cool0).read_d().unwrap(), 0);

    // Cast Self Heal (1216, self target, reuse 10s) and request cooldowns.
    send_skill_use(&mut c, 1216);
    let started = c.recv_until_opcode(0x48);
    assert_eq!(PacketReader::new(&started).read_d().unwrap(), char_id as i32);
    send_cool_time_request(&mut c);
    let cool1 = c.recv_until_opcode(0xc1);
    assert_eq!(cool1[0], 0xc1, "SkillCoolTime after cast");
    let mut cr = PacketReader::new(&cool1);
    assert_eq!(cr.read_d().unwrap(), 1, "one active cooldown");
    assert_eq!(cr.read_d().unwrap(), 1216, "Self Heal");
    assert_eq!(cr.read_d().unwrap(), 1, "skill level");
    let duration_sec = cr.read_d().unwrap();
    let remaining_sec = cr.read_d().unwrap();
    assert!(
        (1..=30).contains(&remaining_sec),
        "remaining seconds out of range: {remaining_sec}"
    );
    assert!(
        duration_sec >= remaining_sec && duration_sec <= 30,
        "duration {duration_sec} must cover remaining {remaining_sec}"
    );

    // AddShortcut (0x33) for a known skill: ShortCutRegister (0x44) + SkillCoolTime.
    send_add_shortcut(&mut c, 2, 1, 1177, 0);
    let reg = c.recv_packet();
    assert_eq!(reg[0], 0x44, "ShortCutRegister");
    let mut rr = PacketReader::new(&reg);
    assert_eq!(rr.read_d().unwrap(), 2);
    assert_eq!(rr.read_d().unwrap(), 1);
    assert_eq!(rr.read_d().unwrap(), 1177);
    assert_eq!(rr.read_d().unwrap(), 3, "skill level from skillbook");
    assert_eq!(rr.read_d().unwrap(), 0);
    let cool_after_add = c.recv_packet();
    assert_eq!(cool_after_add[0], 0xc1, "SkillCoolTime follows skill shortcut");
    let mut car = PacketReader::new(&cool_after_add);
    assert_eq!(car.read_d().unwrap(), 1);
    assert_eq!(car.read_d().unwrap(), 1216);

    // Negative controls: passive skill, unknown skill, out-of-range slot, bad kind.
    send_add_shortcut(&mut c, 2, 2, 194, 0);
    expect_silence(&mut c);
    send_add_shortcut(&mut c, 2, 3, 9999, 0);
    expect_silence(&mut c);
    send_add_shortcut(&mut c, 2, 120, 1177, 0);
    expect_silence(&mut c);
    send_add_shortcut(&mut c, 6, 4, 1177, 0);
    expect_silence(&mut c);
    send_add_shortcut(&mut c, 2, -1, 1177, 0);
    expect_silence(&mut c);
    {
        let store = env.store.lock().unwrap();
        let rows = store.shortcuts_for_character(char_id);
        assert_eq!(rows.len(), 1, "only the valid skill shortcut persisted");
        assert_eq!((rows[0].kind, rows[0].slot, rows[0].id), (2, 1, 1177));
    }

    // Item shortcut: ShortCutRegister with no level dword and no cooldown packet.
    send_add_shortcut(&mut c, 1, 4, 1060, 0);
    let reg_item = c.recv_packet();
    assert_eq!(reg_item[0], 0x44);
    let mut ri = PacketReader::new(&reg_item);
    assert_eq!(ri.read_d().unwrap(), 1);
    assert_eq!(ri.read_d().unwrap(), 4);
    assert_eq!(ri.read_d().unwrap(), 1060);
    assert_eq!(ri.read_d().unwrap(), 0);
    expect_silence(&mut c);
    {
        let store = env.store.lock().unwrap();
        assert_eq!(store.shortcuts_for_character(char_id).len(), 2);
    }

    // RemoveShortcut (0x35) sends no response and deletes the row.
    send_remove_shortcut(&mut c, 4);
    expect_silence(&mut c);
    {
        let store = env.store.lock().unwrap();
        let rows = store.shortcuts_for_character(char_id);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].slot, 1);
    }
    // Negative controls: removing an empty/invalid slot is silent too.
    send_remove_shortcut(&mut c, 4);
    expect_silence(&mut c);
    send_remove_shortcut(&mut c, 120);
    expect_silence(&mut c);

    // Remove the skill shortcut as well.
    send_remove_shortcut(&mut c, 1);
    expect_silence(&mut c);
    assert!(env
        .store
        .lock()
        .unwrap()
        .shortcuts_for_character(char_id)
        .is_empty());

    // Re-adding a skill shortcut after removal works and replies with its cooldown.
    send_add_shortcut(&mut c, 2, 1, 1177, 7);
    let reg2 = c.recv_packet();
    assert_eq!(reg2[0], 0x44);
    let mut r2 = PacketReader::new(&reg2);
    assert_eq!(r2.read_d().unwrap(), 2);
    assert_eq!(r2.read_d().unwrap(), 1);
    assert_eq!(r2.read_d().unwrap(), 1177);
    assert_eq!(r2.read_d().unwrap(), 3);
    assert_eq!(r2.read_d().unwrap(), 7, "unknown tail echoed");
    assert_eq!(c.recv_packet()[0], 0xc1);

    send_logout(&mut c);
    assert_eq!(c.recv_until_opcode(0x7e)[0], 0x7e);
}

#[test]
fn live_skill_cooldowns_persist_across_relogin_over_tcp() {
    let env = TestEnv::start("wave1_cooldown_relogin");
    let char_id = env.seed_character("headless_1", "CooldownMage", 10, 0, vec![], vec![]);

    let mut c = login_and_enter(env.port, "headless_1", 0);
    c.set_read_timeout(Duration::from_secs(8));

    // Cast Self Heal (1216, self target, 10 s reuse), then confirm the live cooldown.
    send_skill_use(&mut c, 1216);
    let _ = c.recv_until_opcode(0x48);
    send_cool_time_request(&mut c);
    let cool = c.recv_until_opcode(0xc1);
    let mut cr = PacketReader::new(&cool);
    assert_eq!(cr.read_d().unwrap(), 1, "one live cooldown");
    assert_eq!(cr.read_d().unwrap(), 1216);

    send_logout(&mut c);
    assert_eq!(c.recv_until_opcode(0x7e)[0], 0x7e);

    // Logout persists the JS-compatible cooldown rows in SQLite.
    let persisted = env
        .store
        .lock()
        .unwrap()
        .fetch_character_skill_cooldowns(char_id);
    let parsed: serde_json::Value =
        serde_json::from_str(&persisted).expect("persisted skillCooldowns must be JSON");
    let rows = parsed.as_array().expect("JSON array");
    assert_eq!(rows.len(), 1, "persisted rows: {persisted}");
    assert_eq!(rows[0]["id"].as_i64(), Some(1216));
    assert_eq!(rows[0]["level"].as_i64(), Some(1));
    let epoch_now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let until = rows[0]["until"].as_u64().unwrap();
    assert!(
        until > epoch_now && until <= epoch_now + 60_000,
        "persisted until must be Unix epoch ms in the near future, got {until} vs {epoch_now}"
    );
    assert!(rows[0]["duration"].as_u64().unwrap() >= 1);

    // Relogin within the 10 s window restores the cooldown into ItemWorld and the
    // login SkillCoolTime packet.
    let mut c2 = connect_and_select(env.port, "headless_1", 0);
    c2.set_read_timeout(Duration::from_secs(8));
    send_enter_world(&mut c2);
    let login_cool = c2.recv_until_opcode(0xc1);
    let mut lr = PacketReader::new(&login_cool);
    assert_eq!(
        lr.read_d().unwrap(),
        1,
        "login SkillCoolTime must carry the restored cooldown"
    );
    assert_eq!(lr.read_d().unwrap(), 1216);
    assert_eq!(lr.read_d().unwrap(), 1);
    let duration_sec = lr.read_d().unwrap();
    let remaining_sec = lr.read_d().unwrap();
    assert!(
        duration_sec >= remaining_sec && remaining_sec >= 1,
        "restored duration {duration_sec} / remaining {remaining_sec}"
    );

    send_cool_time_request(&mut c2);
    let cool2 = c2.recv_until_opcode(0xc1);
    let mut cr2 = PacketReader::new(&cool2);
    assert_eq!(cr2.read_d().unwrap(), 1);
    assert_eq!(cr2.read_d().unwrap(), 1216);
    assert_eq!(cr2.read_d().unwrap(), 1);

    // Recasting while the restored cooldown is live is rejected.
    send_skill_use(&mut c2, 1216);
    assert_eq!(c2.recv_until_opcode(0x25)[0], 0x25);

    send_logout(&mut c2);
    let _ = c2.recv_until_opcode(0x7e);

    // JS DB rows use Unix epoch until and may carry their own cooldown level.
    // A future epoch row restores relative to the current server uptime.
    let epoch_now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let js_future = format!(
        r#"[{{"id":1216,"until":{},"level":2,"duration":30000}}]"#,
        epoch_now + 30_000
    );
    env.store
        .lock()
        .unwrap()
        .save_character_skill_cooldowns(char_id, &js_future)
        .unwrap();
    let mut c3 = connect_and_select(env.port, "headless_1", 0);
    c3.set_read_timeout(Duration::from_secs(8));
    send_enter_world(&mut c3);
    let login_cool3 = c3.recv_until_opcode(0xc1);
    let mut lr3 = PacketReader::new(&login_cool3);
    assert_eq!(lr3.read_d().unwrap(), 1, "future JS epoch row restores");
    assert_eq!(lr3.read_d().unwrap(), 1216);
    assert_eq!(lr3.read_d().unwrap(), 2, "cooldown row level metadata restored");
    let duration_sec3 = lr3.read_d().unwrap();
    let remaining_sec3 = lr3.read_d().unwrap();
    assert!(
        duration_sec3 >= remaining_sec3 && remaining_sec3 >= 15,
        "JS epoch row duration {duration_sec3} / remaining {remaining_sec3}"
    );
    send_logout(&mut c3);
    let _ = c3.recv_until_opcode(0x7e);
    let persisted3 = env
        .store
        .lock()
        .unwrap()
        .fetch_character_skill_cooldowns(char_id);
    let parsed3: serde_json::Value =
        serde_json::from_str(&persisted3).expect("persisted JS row must stay JSON");
    let rows3 = parsed3.as_array().expect("JSON array");
    assert_eq!(rows3.len(), 1, "relogin/logout round-trip keeps the row");
    assert_eq!(rows3[0]["level"].as_i64(), Some(2));
    let epoch_after = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let until3 = rows3[0]["until"].as_u64().unwrap();
    assert!(
        until3 > epoch_after && until3 <= epoch_after + 60_000,
        "re-persisted until must still be Unix epoch ms, got {until3} vs {epoch_after}"
    );

    // An expired epoch row (e.g. character offline past the reuse deadline) must
    // not restore, and the logout flush clears the stale DB row to [].
    let expired_now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let expired = format!(
        r#"[{{"id":1216,"until":{},"level":1,"duration":9999}}]"#,
        expired_now - 1_000
    );
    env.store
        .lock()
        .unwrap()
        .save_character_skill_cooldowns(char_id, &expired)
        .unwrap();
    let mut c4 = connect_and_select(env.port, "headless_1", 0);
    c4.set_read_timeout(Duration::from_secs(8));
    send_enter_world(&mut c4);
    let login_cool4 = c4.recv_until_opcode(0xc1);
    let mut lr4 = PacketReader::new(&login_cool4);
    assert_eq!(
        lr4.read_d().unwrap(),
        0,
        "expired JS epoch cooldown must not restore"
    );
    send_logout(&mut c4);
    let _ = c4.recv_until_opcode(0x7e);
    let cleared = env
        .store
        .lock()
        .unwrap()
        .fetch_character_skill_cooldowns(char_id);
    assert_eq!(
        cleared, "[]",
        "expired cooldown row is cleared from the DB on logout"
    );
}

// ---------------------------------------------------------------------------
// P0: macros + persistence + MacroList + shortcut cleanup + 24-macro cap
// ---------------------------------------------------------------------------

#[test]
fn live_macros_persist_macro_list_and_shortcut_cleanup_over_tcp() {
    let env = TestEnv::start("wave1_macros");
    let char_id = env.seed_character("headless_1", "MacroHero", 0, 0, vec![], vec![]);

    let mut c = connect_and_select(env.port, "headless_1", 0);
    c.set_read_timeout(Duration::from_secs(8));
    send_enter_world(&mut c);
    assert_eq!(c.recv_packet()[0], 0x04);
    assert_eq!(c.recv_packet()[0], 0x1b);
    assert_eq!(c.recv_packet()[0], 0xe4, "empty HennaInfo");
    let (rev, count, entry) = parse_macro_list_packet(&c.recv_packet());
    assert_eq!((rev, count, entry), (1, 0, None), "empty MacroList revision 1");
    drain_enter_world(&mut c);

    // Macro-referencing shortcuts plus one non-macro shortcut survive selectively.
    for (kind, slot, id) in [(4, 5, 1000), (4, 6, 9999), (3, 0, 2)] {
        send_add_shortcut(&mut c, kind, slot, id, 0);
        assert_eq!(c.recv_packet()[0], 0x44);
    }

    // Create: id 0 -> next id 1000, one MacroList packet with revision 2.
    let heal_commands: [(u8, u8, i32, u8, &str); 2] = [
        (1, 1, 0, 0, "/useskill Self Heal"),
        (2, 4, 57, 0, "/target Bob"),
    ];
    send_macro_make(&mut c, 0, "Heal", "Self heal", "HL", 3, &heal_commands);
    let created_list = read_macro_list_packets(&mut c, 1);
    assert_eq!(created_list[0].0, 2, "revision increments per send");
    assert_eq!(created_list[0].1, 1);
    let created = created_list[0].2.as_ref().expect("one macro entry");
    assert_eq!(created.id, 1000);
    assert_eq!(created.name, "Heal");
    assert_eq!(created.descr, "Self heal");
    assert_eq!(created.acronym, "HL");
    assert_eq!(created.icon, 3);
    assert_eq!(
        created.commands,
        vec![
            (1, 1, 0, 0, "/useskill Self Heal".to_string()),
            (2, 4, 57, 0, "/target Bob".to_string()),
        ]
    );
    expect_silence(&mut c);
    {
        let store = env.store.lock().unwrap();
        let macros = store.fetch_macros(char_id);
        assert_eq!(macros.len(), 1);
        assert_eq!(macros[0].id, 1000);
        assert_eq!(macros[0].name, "Heal");
        assert_eq!(macros[0].commands.len(), 2);
        assert_eq!(macros[0].commands[1].command, "/target Bob");
    }

    // Update in place: same id, revision 3, persisted updated fields.
    send_macro_make(
        &mut c,
        1000,
        "Heal2",
        "Updated",
        "H2",
        4,
        &[(1, 1, 0, 0, "/useskill Self Heal")],
    );
    let updated_list = read_macro_list_packets(&mut c, 1);
    assert_eq!(updated_list[0].0, 3);
    let updated = updated_list[0].2.as_ref().unwrap();
    assert_eq!(updated.id, 1000);
    assert_eq!(updated.name, "Heal2");
    assert_eq!(updated.icon, 4);
    assert_eq!(updated.commands.len(), 1);
    {
        let store = env.store.lock().unwrap();
        let macros = store.fetch_macros(char_id);
        assert_eq!(macros.len(), 1, "upsert must not duplicate");
        assert_eq!(macros[0].name, "Heal2");
    }

    // Create second macro: next id 1001, revision 4; two packets each count=2.
    send_macro_make(&mut c, 0, "Buff", "", "BF", 1, &[(1, 3, 0, 0, "/buff")]);
    let two = read_macro_list_packets(&mut c, 2);
    for (packet_revision, packet_count, _) in &two {
        assert_eq!(*packet_revision, 4);
        assert_eq!(*packet_count, 2);
    }
    assert_eq!(two[0].2.as_ref().unwrap().id, 1000);
    assert_eq!(two[0].2.as_ref().unwrap().name, "Heal2");
    assert_eq!(two[1].2.as_ref().unwrap().id, 1001);
    assert_eq!(two[1].2.as_ref().unwrap().name, "Buff");
    expect_silence(&mut c);

    // Invalid macro packets are ignored with no response and no DB change.
    let too_long_name = "1234567890123"; // 13 UTF-16 units
    let too_long_descr = "d".repeat(33);
    let too_long_acronym = "ABCDE";
    let too_long_command = "x".repeat(256);
    let two_big_commands = "y".repeat(128);
    send_macro_make(&mut c, 0, "BadType", "", "", 0, &[(1, 2, 0, 0, "/bad")]);
    expect_silence(&mut c);
    send_macro_make(&mut c, 0, too_long_name, "", "", 0, &[(1, 1, 0, 0, "/ok")]);
    expect_silence(&mut c);
    send_macro_make(&mut c, 0, "LongDescr", &too_long_descr, "", 0, &[(1, 1, 0, 0, "/ok")]);
    expect_silence(&mut c);
    send_macro_make(&mut c, 0, "LongAcr", "", too_long_acronym, 0, &[(1, 1, 0, 0, "/ok")]);
    expect_silence(&mut c);
    send_macro_make(&mut c, -1, "NegId", "", "", 0, &[(1, 1, 0, 0, "/ok")]);
    expect_silence(&mut c);
    send_macro_make(&mut c, 0, "BigCmd", "", "", 0, &[(1, 1, 0, 0, &too_long_command)]);
    expect_silence(&mut c);
    send_macro_make(
        &mut c,
        0,
        "TotalBig",
        "",
        "",
        0,
        &[(1, 1, 0, 0, &two_big_commands), (2, 1, 0, 0, &two_big_commands)],
    );
    expect_silence(&mut c);
    // 13 commands (> MAX_COMMANDS) is rejected by the decoder.
    let mut thirteen = vec![0xc1];
    push_d(&mut thirteen, 0);
    push_s(&mut thirteen, "Thirteen");
    push_s(&mut thirteen, "");
    push_s(&mut thirteen, "");
    push_c(&mut thirteen, 0);
    push_c(&mut thirteen, 13);
    for _ in 0..13 {
        push_c(&mut thirteen, 1);
        push_c(&mut thirteen, 1);
        push_d(&mut thirteen, 0);
        push_c(&mut thirteen, 0);
        push_s(&mut thirteen, "/a");
    }
    c.send_packet(thirteen);
    expect_silence(&mut c);
    assert_eq!(env.store.lock().unwrap().fetch_macros(char_id).len(), 2);

    // Reconnect: EnterWorld sends stored macros with a fresh revision 1.
    send_logout(&mut c);
    assert_eq!(c.recv_until_opcode(0x7e)[0], 0x7e);
    let mut c = connect_and_select(env.port, "headless_1", 0);
    c.set_read_timeout(Duration::from_secs(8));
    send_enter_world(&mut c);
    assert_eq!(c.recv_packet()[0], 0x04);
    assert_eq!(c.recv_packet()[0], 0x1b);
    assert_eq!(c.recv_packet()[0], 0xe4, "empty HennaInfo");
    let reentered = read_macro_list_packets(&mut c, 2);
    assert_eq!(reentered[0].0, 1, "new connection MacroList revision restarts at 1");
    assert_eq!(reentered[0].1, 2);
    assert_eq!(reentered[0].2.as_ref().unwrap().id, 1000);
    assert_eq!(reentered[1].2.as_ref().unwrap().id, 1001);
    drain_enter_world(&mut c);

    // Fill to 48 macros (C4 cap): a 49th macro is ignored, updating an existing one still works.
    {
        let mut store = env.store.lock().unwrap();
        for id in 2000..2046 {
            store
                .set_macro(
                    char_id,
                    &MacroRecord {
                        id,
                        icon: 1,
                        name: format!("M{id}"),
                        descr: String::new(),
                        acronym: String::new(),
                        commands: Vec::new(),
                    },
                )
                .unwrap();
        }
        assert_eq!(store.fetch_macros(char_id).len(), 48);
    }
    send_macro_make(&mut c, 0, "Over", "", "", 0, &[(1, 1, 0, 0, "/x")]);
    expect_silence(&mut c);
    assert_eq!(env.store.lock().unwrap().fetch_macros(char_id).len(), 48);
    // Overwriting an existing macro at 48/48 succeeds and preserves cap.
    send_macro_make(&mut c, 1000, "HealCap", "AtCap", "HC", 5, &[(1, 1, 0, 0, "/useskill Heal")]);
    let after_overwrite = read_macro_list_packets(&mut c, 48);
    assert!(after_overwrite.iter().all(|(rev, cnt, _)| *rev == 2 && *cnt == 48));
    assert_eq!(after_overwrite[0].2.as_ref().unwrap().name, "HealCap");

    // MacroDelete (0xc2): removes macro 1000, its kind=4 shortcuts, leaves others.
    send_macro_delete(&mut c, 1000);
    let after_delete = read_macro_list_packets(&mut c, 47);
    for (index, (revision, count, entry)) in after_delete.iter().enumerate() {
        assert_eq!(*revision, 3, "revision 1 EnterWorld, 2 overwrite at cap");
        assert_eq!(*count, 47);
        let entry = entry.as_ref().expect("macro entry");
        let expected_id = if index == 0 { 1001 } else { 1999 + index as i32 };
        assert_eq!(entry.id, expected_id);
    }
    {
        let store = env.store.lock().unwrap();
        let ids: Vec<i32> = store.fetch_macros(char_id).iter().map(|m| m.id).collect();
        assert!(!ids.contains(&1000));
        assert!(ids.contains(&1001));
        assert_eq!(ids.len(), 47);
        let slots: Vec<(i32, i32, i32)> = store
            .shortcuts_for_character(char_id)
            .into_iter()
            .map(|sc| (sc.kind, sc.slot, sc.id))
            .collect();
        assert!(
            !slots.contains(&(4, 5, 1000)),
            "deleted macro must lose its kind=4 shortcut"
        );
        assert!(
            slots.contains(&(4, 6, 9999)),
            "unrelated kind=4 shortcut must remain"
        );
        assert!(slots.contains(&(3, 0, 2)), "non-macro shortcut must remain");
    }
    expect_silence(&mut c);

    // Deleting a missing macro still broadcasts the current list (JS parity).
    send_macro_delete(&mut c, 4242);
    let after_missing = read_macro_list_packets(&mut c, 47);
    assert!(after_missing.iter().all(|(revision, count, _)| *revision == 4 && *count == 47));
    expect_silence(&mut c);

    // Negative: negative macro id is ignored silently.
    send_macro_delete(&mut c, -5);
    expect_silence(&mut c);

    // Persisted state survives reconnect: 47 macros stored.
    send_logout(&mut c);
    assert_eq!(c.recv_until_opcode(0x7e)[0], 0x7e);
    assert_eq!(env.store.lock().unwrap().fetch_macros(char_id).len(), 47);
}

fn drain_until_quiet(client: &mut RawClient) {
    let _ = collect_until_quiet(client);
}

fn collect_until_quiet(client: &mut RawClient) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    while let Some(packet) = client.try_recv_packet(Duration::from_millis(150)) {
        packets.push(packet);
    }
    packets
}

fn contains_utf16(haystack: &[u8], needle: &str) -> bool {
    let pat: Vec<u8> = needle
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    haystack.windows(pat.len()).any(|window| window == pat.as_slice())
}

// ---------------------------------------------------------------------------
// Wired simple requests: Appeared, ShowMap, social, sit/stand, auto shots, trash
// ---------------------------------------------------------------------------

#[test]
fn live_simple_wired_requests_over_tcp() {
    let env = TestEnv::start_real("wave1_simple");
    let char_id = env.seed_character(
        "headless_1",
        "SimpleHero",
        0,
        0,
        vec![
            env.make_item(1060, 10, false, 0),
            env.make_item(1835, 100, false, 0),
            env.make_item(58, 1, true, 10),
            env.make_item(59, 1, true, 11),
            env.make_item(47, 1, true, 9),
            env.make_item(628, 1, true, 8),
        ],
        vec![NewSkillSpec {
            self_id: 1216,
            name: "Self Heal".to_string(),
            passive: false,
            level: 1,
        }],
    );
    let mut c = login_and_enter(env.port, "headless_1", 0);


    // Armor-set passives are visible before trashing the chest piece.
    send_skills_list_request(&mut c);
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0xfe);
    let before = parse_skills_list(&recv_ignoring_ambient_move(&mut c, char_id as i32));
    assert_eq!(
        before,
        vec![
            (1, 1, 194),
            (0, 1, 1216),
            (0, 1, 1322),
            (1, 1, 3502),
            (1, 1, 3543),
        ]
    );

    // Initial Appeared (0x30) after EnterWorld emits computed UserInfo once.
    c.send_packet(packet(0x30, &[]));
    let ui = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(ui[0], 0x04, "Appeared -> UserInfo");
    expect_silence_ignoring_ambient_move(&mut c, char_id as i32);
    // Unsolicited Appeared (0x30) when nothing is pending must be ignored.
    c.send_packet(packet(0x30, &[]));
    expect_silence_ignoring_ambient_move(&mut c, char_id as i32);

    // ShowMap (0xcd) -> ShowMiniMap (0x9d, cdc) with map 1665 and exact live Seven Signs period byte.
    env.server.runtime.state.lock().unwrap().sim.seven_signs.period = 2;
    c.send_packet(packet(0xcd, &[]));
    let map_pkt = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(map_pkt[0], 0x9d);
    let mut mr = PacketReader::new(&map_pkt);
    assert_eq!(mr.read_d().unwrap(), 1665);
    assert_eq!(mr.read_c().unwrap(), 2, "ShowMiniMap must carry live Seven Signs period");

    // UserCommand 88 -> native C4 SystemMessage (0x64) 238 ("Not joined in any clan.");
    // UserCommand 0 (/loc) -> native C4 SystemMessage (0x64) with current coordinates.
    c.send_packet(d_packet(0xaa, 88));
    let war_msg = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(war_msg[0], 0x64, "UserCommand clan war list -> SystemMessage");
    let mut wr = PacketReader::new(&war_msg);
    assert_eq!(wr.read_d().unwrap(), 238);
    assert_eq!(wr.read_d().unwrap(), 0);
    c.send_packet(d_packet(0xaa, 0));
    let loc_msg = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(loc_msg[0], 0x64, "UserCommand /loc -> SystemMessage");
    let mut lr = PacketReader::new(&loc_msg);
    let loc_id = lr.read_d().unwrap();
    assert!(matches!(loc_id, 910..=926 | 1537 | 1538), "unexpected /loc msg id {loc_id}");
    assert_eq!(lr.read_d().unwrap(), 3);

    // RequestNetPing (0xa8) -> NetPing (0xd3) echoing ping_id with 16B checksum-padded frame.
    let mut ping_req = Vec::with_capacity(13);
    ping_req.push(0xa8);
    ping_req.extend_from_slice(&4242i32.to_le_bytes());
    ping_req.extend_from_slice(&0i32.to_le_bytes());
    ping_req.extend_from_slice(&0i32.to_le_bytes());
    c.send_packet(ping_req);
    let ping_reply = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(ping_reply[0], 0xd3, "RequestNetPing -> NetPing");
    assert_eq!(ping_reply.len(), 16, "NetPing must be 16B finish(true)");
    let mut npr = PacketReader::new(&ping_reply);
    assert_eq!(npr.read_d().unwrap(), 4242);
    assert!(ping_reply[5..].iter().all(|&b| b == 0));

    // /dice chat (0x38, CHAT_ALL=0) -> broadcast Dice (0xd4) with face 1..=6 and 32B checksum-padded frame.
    let mut dice_req = vec![0x38u8];
    for ch in "/dice\0".encode_utf16() {
        dice_req.extend_from_slice(&ch.to_le_bytes());
    }
    dice_req.extend_from_slice(&0i32.to_le_bytes());
    c.send_packet(dice_req);
    let dice_reply = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(dice_reply[0], 0xd4, "/dice -> Dice");
    assert_eq!(dice_reply.len(), 32, "Dice must be 32B finish(true)");
    let mut dr = PacketReader::new(&dice_reply);
    assert_eq!(dr.read_d().unwrap(), char_id as i32);
    assert_eq!(dr.read_d().unwrap(), 4625);
    assert!((1..=6).contains(&dr.read_d().unwrap()));

    // Immediate second /dice hits cooldown -> ActionFailed (0x25).
    let mut dice_req_spam = vec![0x38u8];
    for ch in "/dice\0".encode_utf16() {
        dice_req_spam.extend_from_slice(&ch.to_le_bytes());
    }
    dice_req_spam.extend_from_slice(&0i32.to_le_bytes());
    c.send_packet(dice_req_spam);
    assert_eq!(
        recv_ignoring_ambient_move(&mut c, char_id as i32)[0],
        0x25,
        "back-to-back /dice must hit cooldown"
    );

    // Speak(kind != 0, "/dice") passes through to on_speak (CHAT_SHOUT = 1 -> 0x4a).
    let mut dice_shout = vec![0x38u8];
    for ch in "/dice\0".encode_utf16() {
        dice_shout.extend_from_slice(&ch.to_le_bytes());
    }
    dice_shout.extend_from_slice(&1i32.to_le_bytes());
    c.send_packet(dice_shout);
    let shout_reply = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(shout_reply[0], 0x4a, "non-ALL Speak('/dice') must pass through to chat");

    // SocialAction (0x1b) -> broadcast SocialAction (0x2d).
    c.send_packet(d_packet(0x1b, 12));
    let social = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(social[0], 0x2d);
    let mut sor = PacketReader::new(&social);
    assert_eq!(sor.read_d().unwrap(), char_id as i32);
    assert_eq!(sor.read_d().unwrap(), 12);

    // ChangeWaitType (0x1d): 0=sit, 1=stand; duplicate posture and bad type guarded.
    c.send_packet(d_packet(0x1d, 0));
    let sit = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(sit[0], 0x2f, "ChangeWaitType broadcast");
    let mut sit_r = PacketReader::new(&sit);
    assert_eq!(sit_r.read_d().unwrap(), char_id as i32);
    assert_eq!(sit_r.read_d().unwrap(), 0);
    let _ = (sit_r.read_d().unwrap(), sit_r.read_d().unwrap(), sit_r.read_d().unwrap());
    // Sitting sets FLAG_SEATED and rebuilds stats/UserInfo (C4 stance passives/regen).
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x04, "sit -> recomputed UserInfo");
    c.send_packet(d_packet(0x1d, 0));
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x25, "already seated -> ActionFailed");
    c.send_packet(d_packet(0x1d, 1));
    let stand = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(stand[0], 0x2f);
    let mut stand_r = PacketReader::new(&stand);
    assert_eq!(stand_r.read_d().unwrap(), char_id as i32);
    assert_eq!(stand_r.read_d().unwrap(), 1);
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x04, "stand -> recomputed UserInfo");
    c.send_packet(d_packet(0x1d, 2));
    expect_silence_ignoring_ambient_move(&mut c, char_id as i32);

    // ActionUse 0x45 action 0x00: sit/stand toggle (same posture via ChangeWaitType
    // was tested above; here the toggle itself is exercised).
    send_action_use(&mut c, 0x00, 0, 0);
    let sit_toggle = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(sit_toggle[0], 0x2f, "ActionUse 0x00 sit -> ChangeWaitType");
    let mut str = PacketReader::new(&sit_toggle);
    assert_eq!(str.read_d().unwrap(), char_id as i32);
    assert_eq!(str.read_d().unwrap(), 0);
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x04, "ActionUse 0x00 sit -> UserInfo");
    send_action_use(&mut c, 0x00, 0, 0);
    let stand_toggle = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(stand_toggle[0], 0x2f, "ActionUse 0x00 stand -> ChangeWaitType");
    let mut sdr = PacketReader::new(&stand_toggle);
    assert_eq!(sdr.read_d().unwrap(), char_id as i32);
    assert_eq!(sdr.read_d().unwrap(), 1);
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x04, "ActionUse 0x00 stand -> UserInfo");

    // ActionUse 0x45 action 0x01: walk/run toggle -> WalkAndRun (0x2e) + UserInfo.
    send_action_use(&mut c, 0x01, 0, 0);
    let walk = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(walk[0], 0x2e, "ActionUse 0x01 walk -> WalkAndRun");
    let mut wr = PacketReader::new(&walk);
    assert_eq!(wr.read_d().unwrap(), char_id as i32);
    assert_eq!(wr.read_d().unwrap(), 0, "walking sends movement 0");
    assert_eq!(wr.read_d().unwrap(), 0, "legacy tail");
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x04, "WalkAndRun -> UserInfo self");
    send_action_use(&mut c, 0x01, 0, 0);
    let run = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(run[0], 0x2e, "ActionUse 0x01 run -> WalkAndRun");
    let mut rr = PacketReader::new(&run);
    assert_eq!(rr.read_d().unwrap(), char_id as i32);
    assert_eq!(rr.read_d().unwrap(), 1, "running sends movement 1");
    assert_eq!(rr.read_d().unwrap(), 0);
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x04, "Run toggle -> UserInfo self");

    // AutoSoulShot (0xd0/5): owned no-grade soulshot on a no-grade weapon toggles
    // and immediately charges one weapon-cost shot (Squire's Sword cost 1):
    // ExAutoSoulShot, ItemsList, load StatusUpdate, shot SkillStarted.
    let mut on = vec![0xd0];
    push_h(&mut on, 5);
    push_d(&mut on, 1835);
    push_d(&mut on, 1);
    c.send_packet(on);
    let auto_on = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(auto_on[0], 0xfe);
    let mut ar = PacketReader::new(&auto_on);
    assert_eq!(ar.read_h().unwrap(), 0x12);
    assert_eq!(ar.read_d().unwrap(), 1835);
    assert_eq!(ar.read_d().unwrap(), 1);
    let auto_items = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(auto_items[0], 0x1b, "first charge -> ItemsList");
    let auto_load = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(auto_load[0], 0x0e, "first charge -> load StatusUpdate");
    let auto_skill = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(auto_skill[0], 0x48, "first charge -> shot SkillStarted");
    let mut asr = PacketReader::new(&auto_skill);
    assert_eq!(asr.read_d().unwrap(), char_id as i32);
    assert_eq!(asr.read_d().unwrap(), char_id as i32);
    assert_eq!(asr.read_d().unwrap(), 2039, "soulshot 1835 charge animation");
    assert_eq!(
        env.store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 1835)
            .unwrap()
            .amount,
        99,
        "enabling auto soulshot consumes the weapon per-action cost (1)"
    );
    {
        let state = env.server.runtime.state.lock().unwrap();
        let session = state
            .sessions
            .values()
            .find(|s| s.actor.as_ref().is_some_and(|a| a.char_id == char_id))
            .expect("in-world session");
        assert!(session.soulshot_loaded, "first charge sets soulshotLoaded");
    }
    let mut off = vec![0xd0];
    push_h(&mut off, 5);
    push_d(&mut off, 1835);
    push_d(&mut off, 0);
    c.send_packet(off);
    let auto_off = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(auto_off[0], 0xfe);
    let mut ofr = PacketReader::new(&auto_off);
    assert_eq!(ofr.read_h().unwrap(), 0x12);
    assert_eq!(ofr.read_d().unwrap(), 1835);
    assert_eq!(ofr.read_d().unwrap(), 0);
    // Disabling does not force-unload the charged shot and sends only 0xfe.
    expect_silence_ignoring_ambient_move(&mut c, char_id as i32);

    // Negative auto-shot controls: unowned shot, non-shot item, bad enabled, other sub-opcode.
    for (item_id, enabled) in [(1836, 1), (1060, 1), (1835, 2)] {
        let mut bad = vec![0xd0];
        push_h(&mut bad, 5);
        push_d(&mut bad, item_id);
        push_d(&mut bad, enabled);
        c.send_packet(bad);
        expect_silence_ignoring_ambient_move(&mut c, char_id as i32);
    }
    let mut other_sub = vec![0xd0];
    push_h(&mut other_sub, 0x00ff);
    c.send_packet(other_sub);
    expect_silence_ignoring_ambient_move(&mut c, char_id as i32);

    // TrashItem (0x59): partial stack decrements and refreshes ItemsList.
    let potion_id = env.item_id(char_id, 1060);
    c.send_packet(dd_packet(0x59, potion_id as i32, 3));
    let after_partial = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(after_partial[0], 0x1b, "TrashItem partial -> ItemsList");
    let load_status = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(load_status[0], 0x0e, "TrashItem partial -> load StatusUpdate");
    let mut lsr = PacketReader::new(&load_status);
    assert_eq!(lsr.read_d().unwrap(), char_id as i32);
    assert_eq!(lsr.read_d().unwrap(), 8, "vitals + load attrs");
    {
        let store = env.store.lock().unwrap();
        let ch = store.character_by_id(char_id).unwrap();
        assert_eq!(ch.items.iter().find(|i| i.id == potion_id).unwrap().amount, 7);
    }
    // Negative trash controls.
    send_expect_action_failed_ignoring_ambient(&mut c, char_id as i32, dd_packet(0x59, potion_id as i32, 0));
    send_expect_action_failed_ignoring_ambient(&mut c, char_id as i32, dd_packet(0x59, 999_999, 1));
    send_expect_action_failed_ignoring_ambient(&mut c, char_id as i32, dd_packet(0x59, potion_id as i32, 100));

    // C4 RequestDestroyItem (0x59) refuses equipped items, preserving armor-set passives.
    let chest_id = env.item_id(char_id, 58);
    send_expect_action_failed_ignoring_ambient(&mut c, char_id as i32, dd_packet(0x59, chest_id as i32, 1));
    {
        let store = env.store.lock().unwrap();
        let ch = store.character_by_id(char_id).unwrap();
        assert!(ch.items.iter().any(|i| i.id == chest_id && i.equipped));
    }
    // Unequipping chest 58 via UseItem (0x14) drops the armor-set passives; destroying it then succeeds.
    c.send_packet(dd_packet(0x14, chest_id as i32, 0));
    let after_unequip_skills = c.recv_until_opcode(0x58);
    assert_eq!(
        parse_skills_list(&after_unequip_skills),
        vec![(1, 1, 194), (0, 1, 1216), (0, 1, 1322)],
        "armor-set passives disappear when the set breaks"
    );
    drain_until_quiet(&mut c);
    c.send_packet(dd_packet(0x59, chest_id as i32, 1));
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x1b, "unequipped trash -> ItemsList refresh");
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x0e, "unequipped trash -> load StatusUpdate");
    expect_silence_ignoring_ambient_move(&mut c, char_id as i32);
    {
        let store = env.store.lock().unwrap();
        let ch = store.character_by_id(char_id).unwrap();
        assert!(ch.items.iter().all(|i| i.id != chest_id));
        assert!(ch.items.iter().any(|i| i.self_id == 59 && i.equipped));
    }

    // Cast Self Heal then verify busy guards and cooldown snapshot.
    send_skill_use(&mut c, 1216);
    let started = c.recv_until_opcode(0x48);
    assert_eq!(PacketReader::new(&started).read_d().unwrap(), char_id as i32);
    drain_until_quiet(&mut c);
    c.send_packet(d_packet(0x1b, 9));
    expect_silence_ignoring_ambient_move(&mut c, char_id as i32);
    send_expect_action_failed_ignoring_ambient(&mut c, char_id as i32, d_packet(0x1d, 0));
    // ActionUse sit/stand while a cast is active rejects cleanly too.
    send_expect_action_failed_ignoring_ambient(&mut c, char_id as i32, packet(0x45, &{
        let mut b = Vec::new();
        push_d(&mut b, 0);
        push_d(&mut b, 0);
        push_c(&mut b, 0);
        b
    }));
    send_cool_time_request(&mut c);
    let cool = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(cool[0], 0xc1);
    let mut cr = PacketReader::new(&cool);
    assert_eq!(cr.read_d().unwrap(), 1);
    assert_eq!(cr.read_d().unwrap(), 1216);
    assert_eq!(cr.read_d().unwrap(), 1);
    let duration = cr.read_d().unwrap();
    let remaining = cr.read_d().unwrap();
    // Real C4 data + Lv1 D-grade armor penalty (0.22x cast_spd on remaining worn pieces) extends Self Heal cooldown past 30s.
    assert!(
        duration > 0 && (1..=duration).contains(&remaining),
        "duration={duration} remaining={remaining}"
    );

    send_logout(&mut c);
    assert_eq!(c.recv_until_opcode(0x7e)[0], 0x7e);
}

#[test]
fn trash_item_deletes_unsummoned_alive_pet_data_and_refuses_dead_pet_collar() {
    use crate::persistence::PetDataRecord;

    let env = TestEnv::start("trash_pet_data");
    let char_id = env.seed_character(
        "headless_1",
        "PetTrasher",
        0,
        0,
        vec![
            env.make_item(2375, 1, false, 0), // alive Wolf Collar
            env.make_item(3500, 1, false, 0), // dead Hatchling Flute
        ],
        vec![],
    );
    let (alive_collar_id, dead_flute_id) = {
        let mut store = env.store.lock().unwrap();
        let ch = store.character_by_id(char_id).unwrap();
        let alive = ch.items.iter().find(|i| i.self_id == 2375).unwrap().id;
        let dead = ch.items.iter().find(|i| i.self_id == 3500).unwrap().id;
        store
            .save_pet_data(&PetDataRecord {
                object_id: alive,
                npc_id: 12077,
                level: 15,
                exp: 0,
                sp: 0,
                hp: 100.0,
                mp: 50.0,
                fed: 100,
                dead: false,
                lost_exp: 0,
                name: "AliveWolf".to_string(),
                inventory: Vec::new(),
            })
            .unwrap();
        store
            .save_pet_data(&PetDataRecord {
                object_id: dead,
                npc_id: 12311,
                level: 35,
                exp: 0,
                sp: 0,
                hp: 0.0,
                mp: 50.0,
                fed: 100,
                dead: true,
                lost_exp: 0,
                name: "DeadHatch".to_string(),
                inventory: Vec::new(),
            })
            .unwrap();
        (alive, dead)
    };
    let mut c = login_and_enter(env.port, "headless_1", 0);
    drain_until_quiet(&mut c);

    // Negative control: dead pet collar is refused and both items + pet_data remain.
    send_expect_action_failed(&mut c, dd_packet(0x59, dead_flute_id as i32, 1));
    {
        let store = env.store.lock().unwrap();
        let ch = store.character_by_id(char_id).unwrap();
        assert!(ch.items.iter().any(|i| i.id == dead_flute_id));
        assert!(store.load_pet_data(dead_flute_id).unwrap().is_some());
    }

    // Positive control: unsummoned alive pet collar deletes both items and pet_data atomically.
    c.send_packet(dd_packet(0x59, alive_collar_id as i32, 1));
    assert_eq!(c.recv_packet()[0], 0x1b);
    assert_eq!(c.recv_packet()[0], 0x0e);
    expect_silence(&mut c);
    {
        let store = env.store.lock().unwrap();
        let ch = store.character_by_id(char_id).unwrap();
        assert!(ch.items.iter().all(|i| i.id != alive_collar_id));
        assert!(
            store.load_pet_data(alive_collar_id).unwrap().is_none(),
            "pet_data row must be deleted atomically with the destroyed collar"
        );
    }
    send_logout(&mut c);
    assert_eq!(c.recv_until_opcode(0x7e)[0], 0x7e);
}

// ---------------------------------------------------------------------------
// Walk/run gait visibility: own UserInfo and viewer CharInfo must agree
// ---------------------------------------------------------------------------

#[test]
fn live_walk_run_movement_matches_between_userinfo_and_charinfo_over_tcp() {
    let env = TestEnv::start("wave1_walkrun");
    let walker_id = env.seed_character("headless_1", "WalkerOne", 0, 0, vec![], vec![]);
    env.seed_character("headless_2", "WalkerTwo", 0, 0, vec![], vec![]);
    let mut walker = login_and_enter(env.port, "headless_1", 0);
    let mut viewer = login_and_enter(env.port, "headless_2", 0);
    drain_until_quiet(&mut walker);
    walker.set_read_timeout(Duration::from_secs(8));
    viewer.set_read_timeout(Duration::from_secs(8));

    // Walk toggle (ActionUse 0x01): movement=0, own UserInfo and viewer CharInfo
    // carry the same base speeds, walk move_mult, attack multiplier and running=0.
    send_action_use(&mut walker, 0x01, 0, 0);
    let own_walk_move = walker.recv_packet();
    let viewer_walk_move = viewer.recv_packet();
    for pkt in [&own_walk_move, &viewer_walk_move] {
        assert_eq!(pkt[0], 0x2e, "WalkAndRun");
        let mut r = PacketReader::new(pkt);
        assert_eq!(r.read_d().unwrap(), walker_id as i32);
        assert_eq!(r.read_d().unwrap(), 0, "walking sends movement 0");
        assert_eq!(r.read_d().unwrap(), 0);
    }
    let own_walk_ui = walker.recv_packet();
    let public_walk_ci = viewer.recv_packet();
    let (ui_run, ui_walk, ui_walk_mult, ui_atk_mult) = read_user_info_movement(&own_walk_ui);
    let (ci_run, ci_walk, ci_walk_mult, ci_atk_mult, walk_flag) =
        read_char_info_movement(&public_walk_ci);
    assert_eq!(walk_flag, 0, "walking CharInfo runningState must be 0");
    assert_eq!((ci_run, ci_walk), (ui_run, ui_walk), "base run/walk speeds match");
    assert!(
        (ci_walk_mult - ui_walk_mult).abs() < 1e-9,
        "own/public walking move_mult must be equal"
    );
    assert!(
        (ci_atk_mult - ui_atk_mult).abs() < 1e-9,
        "own/public attack-speed multiplier must be equal"
    );
    assert!(ui_run > 0 && ui_walk > 0);
    assert!(ui_walk_mult > 0.0);

    // Run toggle: movement=1, runningState=1, own/public multipliers remain equal
    // and the base speeds stay gait-independent.
    send_action_use(&mut walker, 0x01, 0, 0);
    let own_run_move = walker.recv_packet();
    let viewer_run_move = viewer.recv_packet();
    for pkt in [&own_run_move, &viewer_run_move] {
        assert_eq!(pkt[0], 0x2e, "WalkAndRun");
        let mut r = PacketReader::new(pkt);
        assert_eq!(r.read_d().unwrap(), walker_id as i32);
        assert_eq!(r.read_d().unwrap(), 1, "running sends movement 1");
        assert_eq!(r.read_d().unwrap(), 0);
    }
    let own_run_ui = walker.recv_packet();
    let public_run_ci = viewer.recv_packet();
    let (run_ui_run, run_ui_walk, run_mult, run_atk) = read_user_info_movement(&own_run_ui);
    let (ci_r_run, ci_r_walk, ci_run_mult, ci_run_atk, run_flag) =
        read_char_info_movement(&public_run_ci);
    assert_eq!(run_flag, 1, "running CharInfo runningState must be 1");
    assert_eq!((run_ui_run, run_ui_walk), (ui_run, ui_walk), "base speeds gait-independent");
    assert_eq!((ci_r_run, ci_r_walk), (ui_run, ui_walk));
    assert!((ci_run_mult - run_mult).abs() < 1e-9);
    assert!((ci_run_atk - run_atk).abs() < 1e-9);
    assert_ne!(walk_flag, run_flag, "WalkAndRun gait flag must flip");

    // Mid-move toggle: start a long leg at run speed, switch to walk, then back
    // to run, checking the live hot-world destination speed and stepped drift.
    let (dest_x, dest_y, dest_z, origin_x, origin_y, origin_z) = {
        let st = env.server.runtime.state.lock().unwrap();
        let snap = st
            .hot_world
            .get_entity(walker_id as u32)
            .expect("walker entity");
        let x = f64_to_i32(f64::from(snap.x));
        let y = f64_to_i32(f64::from(snap.y));
        let z = f64_to_i32(f64::from(snap.z));
        (x + 5000, y, z, x, y, z)
    };
    let mut move_pkt = vec![0x01];
    push_d(&mut move_pkt, dest_x);
    push_d(&mut move_pkt, dest_y);
    push_d(&mut move_pkt, dest_z);
    push_d(&mut move_pkt, origin_x);
    push_d(&mut move_pkt, origin_y);
    push_d(&mut move_pkt, origin_z);
    push_d(&mut move_pkt, 1);
    walker.send_packet(move_pkt);
    let own_move = walker.recv_until_opcode(0x01);
    assert_eq!(PacketReader::new(&own_move).read_d().unwrap(), walker_id as i32);
    let viewer_move = viewer.recv_until_opcode(0x01);
    assert_eq!(PacketReader::new(&viewer_move).read_d().unwrap(), walker_id as i32);
    let (run_speed, walk_speed, initial_speed, initial_moving) = {
        let st = env.server.runtime.state.lock().unwrap();
        let snap = st.hot_world.get_entity(walker_id as u32).unwrap();
        let actor = st
            .sessions
            .values()
            .find_map(|s| s.actor.as_ref().filter(|a| a.char_id == walker_id))
            .expect("walker session actor");
        (
            actor.run_speed,
            actor.walk_speed,
            snap.move_speed,
            (snap.flags & FLAG_MOVING) != 0,
        )
    };
    assert!(walk_speed > 0 && walk_speed < run_speed);
    assert!(initial_moving, "MoveToLocation must start movement");
    assert_eq!(initial_speed, run_speed as f32, "leg starts at run speed");

    // Toggle to walk mid-leg: destination preserved, speed becomes walk speed.
    send_action_use(&mut walker, 0x01, 0, 0);
    let own_walk_move = walker.recv_packet();
    assert_eq!(own_walk_move[0], 0x2e);
    let mut own_walk_r = PacketReader::new(&own_walk_move);
    assert_eq!(own_walk_r.read_d().unwrap(), walker_id as i32);
    assert_eq!(own_walk_r.read_d().unwrap(), 0);
    assert_eq!(own_walk_r.read_d().unwrap(), 0);
    assert_eq!(walker.recv_packet()[0], 0x04, "mid-move walk -> UserInfo");
    let viewer_walk_move = viewer.recv_packet();
    assert_eq!(viewer_walk_move[0], 0x2e);
    let mut viewer_walk_r = PacketReader::new(&viewer_walk_move);
    assert_eq!(viewer_walk_r.read_d().unwrap(), walker_id as i32);
    assert_eq!(viewer_walk_r.read_d().unwrap(), 0);
    assert_eq!(viewer.recv_packet()[0], 0x03, "mid-move walk -> CharInfo");
    let walk_step = {
        let mut st = env.server.runtime.state.lock().unwrap();
        let before = st.hot_world.get_entity(walker_id as u32).unwrap();
        assert!(
            (before.flags & FLAG_MOVING) != 0,
            "walker must still be moving after walk toggle"
        );
        assert_eq!(
            (before.dest_x, before.dest_y, before.dest_z),
            (dest_x as f32, dest_y as f32, dest_z as f32),
            "walk toggle must not reset the active destination"
        );
        assert_eq!(
            before.move_speed, walk_speed as f32,
            "active destination speed must switch to walk speed"
        );
        let (x0, y0) = (before.x, before.y);
        let arrived = st.hot_world.step_movement(0.1, false);
        assert!(!arrived.contains(&(walker_id as u32)), "long leg must not arrive");
        let after = st.hot_world.get_entity(walker_id as u32).unwrap();
        let dx = after.x - x0;
        let dy = after.y - y0;
        (dx * dx + dy * dy).sqrt()
    };
    let expected_walk_step = walk_speed as f32 * 0.1;
    assert!(
        (walk_step - expected_walk_step).abs() < 0.05,
        "walk drift {walk_step} expected {expected_walk_step}"
    );

    // Toggle back to run mid-leg: speed becomes run speed and drift is larger.
    send_action_use(&mut walker, 0x01, 0, 0);
    let own_run_move = walker.recv_packet();
    assert_eq!(own_run_move[0], 0x2e);
    let mut own_run_r = PacketReader::new(&own_run_move);
    assert_eq!(own_run_r.read_d().unwrap(), walker_id as i32);
    assert_eq!(own_run_r.read_d().unwrap(), 1);
    assert_eq!(own_run_r.read_d().unwrap(), 0);
    assert_eq!(walker.recv_packet()[0], 0x04, "mid-move run -> UserInfo");
    let viewer_run_move = viewer.recv_packet();
    assert_eq!(viewer_run_move[0], 0x2e);
    let mut viewer_run_r = PacketReader::new(&viewer_run_move);
    assert_eq!(viewer_run_r.read_d().unwrap(), walker_id as i32);
    assert_eq!(viewer_run_r.read_d().unwrap(), 1);
    assert_eq!(viewer.recv_packet()[0], 0x03, "mid-move run -> CharInfo");
    let run_step = {
        let mut st = env.server.runtime.state.lock().unwrap();
        let before = st.hot_world.get_entity(walker_id as u32).unwrap();
        assert!((before.flags & FLAG_MOVING) != 0);
        assert_eq!(
            (before.dest_x, before.dest_y, before.dest_z),
            (dest_x as f32, dest_y as f32, dest_z as f32),
            "run toggle must not reset the active destination"
        );
        assert_eq!(
            before.move_speed, run_speed as f32,
            "active destination speed must switch back to run speed"
        );
        let (x0, y0) = (before.x, before.y);
        let arrived = st.hot_world.step_movement(0.1, false);
        assert!(!arrived.contains(&(walker_id as u32)), "long leg must not arrive");
        let after = st.hot_world.get_entity(walker_id as u32).unwrap();
        let dx = after.x - x0;
        let dy = after.y - y0;
        (dx * dx + dy * dy).sqrt()
    };
    let expected_run_step = run_speed as f32 * 0.1;
    assert!(
        (run_step - expected_run_step).abs() < 0.05,
        "run drift {run_step} expected {expected_run_step}"
    );
    assert!(
        run_step > walk_step,
        "mid-leg run drift {run_step} must exceed walk drift {walk_step}"
    );

    send_logout(&mut walker);
    send_logout(&mut viewer);
    let _ = walker.recv_until_opcode(0x7e);
    let _ = viewer.recv_until_opcode(0x7e);
}

#[test]
fn live_dead_actor_action_use_returns_action_failed_over_tcp() {
    let env = TestEnv::start("wave1_dead_action_use");
    let char_id = env.seed_character("headless_1", "DeadHero", 0, 0, vec![], vec![]);
    let mut c = login_and_enter(env.port, "headless_1", 0);
    {
        let mut st = env.server.runtime.state.lock().unwrap();
        let snap = st
            .hot_world
            .get_entity(char_id as u32)
            .expect("hero entity");
        let dead_flags = snap.flags & !FLAG_ALIVE & !FLAG_MOVING;
        assert!(st.hot_world.set_flags(char_id as u32, dead_flags));
    }
    // JS actor.isDead() emits ActionFailed before BasicAction returns.
    for action_id in [0x00, 0x01, 0x25, 0x99] {
        let mut basic = vec![0x45];
        push_d(&mut basic, action_id);
        push_d(&mut basic, 0);
        push_c(&mut basic, 0);
        send_expect_action_failed(&mut c, basic);
    }
    expect_silence(&mut c);
    send_logout(&mut c);
    assert_eq!(c.recv_until_opcode(0x7e)[0], 0x7e);
}

// ---------------------------------------------------------------------------
// Explicit guard coverage for request families without native domain support
// ---------------------------------------------------------------------------

#[test]
fn live_unimplemented_request_families_return_correct_guards_over_tcp() {
    let env = TestEnv::start("wave1_guards");
    let guard_id = env.seed_character("headless_1", "GuardHero", 0, 0, vec![], vec![]);
    let mut c = login_and_enter(env.port, "headless_1", 0);

    // Families that answer ActionFailed (0x25).
    let mut failed: Vec<Vec<u8>> = vec![
        dd_packet(0x72, 1060, 1),  // CrystallizeItem
        ddd_packet(0xa7, 1, 2, 3), // MultiSellChoose
        ddd_packet(0x16, 1, 2, 3), // AddTradeItem
        packet(0x2b, &[]),         // DismissParty
    ];
    {
        let mut oust = vec![0x2c];
        push_s(&mut oust, "Nobody");
        failed.push(oust);
    }
    {
        let mut pet = vec![0x89u8];
        push_s(&mut pet, "Wolfy");
        failed.push(pet);
    }
    failed.push(d_packet(0x8a, 5)); // PetUseItem
    failed.push(dd_packet(0x8b, 5, 1)); // PetDepositItem
    let mut pw = vec![0x8cu8];
    push_d(&mut pw, 5);
    push_d(&mut pw, 1);
    push_d(&mut pw, 0);
    failed.push(pw); // PetWithdrawItem
    {
        let mut list_buy = vec![0x91];
        push_d(&mut list_buy, 1);
        push_d(&mut list_buy, 1060);
        push_h(&mut list_buy, 0);
        push_h(&mut list_buy, 0);
        push_d(&mut list_buy, 1);
        push_d(&mut list_buy, 10);
        failed.push(list_buy);
    }
    failed.push(packet(0x93, &[])); // PrivateStoreQuitBuy
    {
        let mut store_sell = vec![0x96];
        push_d(&mut store_sell, 123);
        push_d(&mut store_sell, 1);
        push_d(&mut store_sell, 10);
        push_d(&mut store_sell, 1060);
        push_h(&mut store_sell, 0);
        push_h(&mut store_sell, 0);
        push_d(&mut store_sell, 1);
        push_d(&mut store_sell, 10);
        failed.push(store_sell);
    }
    failed.push(packet(0xb0, &[])); // RecipeShopManageList
    {
        let mut msg = vec![0xb1];
        push_s(&mut msg, "Shop");
        failed.push(msg);
    }
    {
        let mut list_set = vec![0xb2];
        push_d(&mut list_set, 1);
        push_d(&mut list_set, 50);
        push_d(&mut list_set, 100);
        failed.push(list_set);
    }
    failed.push(dd_packet(0xb5, 1, 50)); // RecipeShopMakeInfo
    failed.push(ddd_packet(0xb6, 1, 50, 0)); // RecipeShopMakeItem
    failed.push(d_packet(0xb7, 999_999)); // RequestRecipeShopSellList (non-existent crafter)
    // Recommend (0xb9) with invalid target 123 emits ActionFailed (0x25) + SystemMessage(144).
    send_expect_action_failed(&mut c, d_packet(0xb9, 123));
    let rec_msg = c.recv_packet();
    assert_eq!(rec_msg[0], 0x64, "invalid Recommend emits SystemMessage(144)");
    assert_eq!(PacketReader::new(&rec_msg).read_d().unwrap(), 144);
    // HennaList (0xba) / HennaRemoveList (0xbd) are now live; invalid symbol IDs return ActionFailed.
    failed.push(d_packet(0xbb, 999_999)); // HennaItemInfo (unknown symbol)
    failed.push(d_packet(0xbe, 999_999)); // HennaItemRemoveInfo (unknown symbol)
    failed.push(d_packet(0xbf, 999_999)); // HennaRemove (unknown symbol)
    // ActionUse (0x45) actions whose native domains are unimplemented or fail precondition guards.
    for action_id in [0x10, 0x13, 0x16, 0x25, 0x26, 0x33] {
        let mut basic = vec![0x45];
        push_d(&mut basic, action_id);
        push_d(&mut basic, 0);
        push_c(&mut basic, 0);
        failed.push(basic);
    }

    for body in failed {
        send_expect_action_failed(&mut c, body);
    }
    // ActionUse 0x28 (Recommend) without selection emits ActionFailed (0x25) + SystemMessage(144).
    {
        let mut basic = vec![0x45];
        push_d(&mut basic, 0x28);
        push_d(&mut basic, 0);
        push_c(&mut basic, 0);
        send_expect_action_failed(&mut c, basic);
        let rec_msg = c.recv_packet();
        assert_eq!(rec_msg[0], 0x64, "ActionUse 0x28 without target emits SystemMessage(144)");
        assert_eq!(PacketReader::new(&rec_msg).read_d().unwrap(), 144);
    }

    // ShowBoard (0x57) is now live: emits ShowBoard (0x6e).
    c.send_packet(packet(0x57, &[]));
    assert_eq!(c.recv_until_opcode(0x6e)[0], 0x6e);

    // PrivateStoreManageBuy (0x90) is now live: opens ManageListBuy (0xb7), closes on 0x93 with UserInfo (0x04),
    // and a repeat 0x93 outside manage/buy mode returns ActionFailed (0x25).
    c.send_packet(packet(0x90, &[]));
    assert_eq!(c.recv_until_opcode(0xb7)[0], 0xb7);
    c.send_packet(packet(0x93, &[]));
    assert_eq!(c.recv_until_opcode(0x04)[0], 0x04);
    send_expect_action_failed(&mut c, packet(0x93, &[]));

    // Families that are documented no-ops / malformed silent guards.
    let mut silent: Vec<Vec<u8>> = vec![
        packet(0x91, &[]), // malformed/short PrivateStoreListBuy
        packet(0xb2, &[]), // malformed RecipeShopListSet
        packet(0xb3, &[]), // RecipeShopManageQuit (not managing)
        packet(0x4a, &[]), // StartRotating
        packet(0x4b, &[]), // FinishRotating
    ];
    {
        let mut other = vec![0xd0];
        push_h(&mut other, 0x00ff);
        silent.push(other);
    }
    // Unknown ActionUse id is an explicit no-op (matches JS default branch).
    {
        let mut unknown = vec![0x45];
        push_d(&mut unknown, 0x99);
        push_d(&mut unknown, 0);
        push_c(&mut unknown, 0);
        silent.push(unknown);
    }
    for body in silent {
        c.send_packet(body);
        expect_silence(&mut c);
    }

    // Clan war declare/withdraw: Speak(kind 10) then ActionFailed.
    for (opcode, expected_msg) in [
        (0x4du8, "Clan war: you do not have permission to declare war."),
        (0x4f, "Clan war: clan not found."),
    ] {
        let mut war = vec![opcode];
        push_s(&mut war, "XClan");
        c.send_packet(war);
        let speak = c.recv_packet();
        assert_eq!(speak[0], 0x4a, "clan war rejection Speak");
        let mut sr = PacketReader::new(&speak);
        assert_eq!(sr.read_d().unwrap(), guard_id as i32);
        assert_eq!(sr.read_d().unwrap(), 10);
        assert_eq!(sr.read_s().unwrap(), "GuardHero");
        assert_eq!(sr.read_s().unwrap(), expected_msg);
        assert_eq!(c.recv_packet()[0], 0x25, "clan war rejection ActionFailed");
    }
    // Trailing garbage after the clan name decodes to None -> invalid-name Speak.
    {
        let mut war = vec![0x4d];
        push_s(&mut war, "Alpha");
        push_c(&mut war, 0);
        c.send_packet(war);
        let speak = c.recv_packet();
        assert_eq!(speak[0], 0x4a);
        let mut sr = PacketReader::new(&speak);
        assert_eq!(sr.read_d().unwrap(), guard_id as i32);
        assert_eq!(sr.read_d().unwrap(), 10);
        assert_eq!(sr.read_s().unwrap(), "GuardHero");
        assert_eq!(sr.read_s().unwrap(), "Clan war: invalid clan name.");
        assert_eq!(c.recv_packet()[0], 0x25);
    }

    send_logout(&mut c);
    assert_eq!(c.recv_until_opcode(0x7e)[0], 0x7e);
}

// ---------------------------------------------------------------------------
// Clan management: info, crests, privileges, titles, oust
// ---------------------------------------------------------------------------

#[test]
fn live_clan_info_crest_power_title_and_oust_over_tcp() {
    let env = TestEnv::start("wave1_clan");
    let leader_id = env.seed_character("headless_1", "ClanLead", 0, 0, vec![], vec![]);
    let member_id = env.seed_character("headless_2", "ClanMate", 0, 0, vec![], vec![]);
    let clan_id = {
        let mut store = env.store.lock().unwrap();
        let clan = store.create_clan("WaveOneClan", leader_id).unwrap();
        assert!(store.add_clan_member(member_id, clan.id, 0).unwrap());
        store.set_clan_level(clan.id, 3).unwrap();
        clan.id
    };

    // Entering as a clan member sends the clan window (PledgeShowInfoUpdate then
    // PledgeShowMemberListAll) before the shortcut/quest tail.
    let mut leader = connect_and_select(env.port, "headless_1", 0);
    leader.set_read_timeout(Duration::from_secs(8));
    send_enter_world(&mut leader);
    let clan_info = leader.recv_until_opcode(0x88);
    let mut cir = PacketReader::new(&clan_info);
    assert_eq!(cir.read_d().unwrap(), clan_id as i32);
    assert_eq!(cir.read_d().unwrap(), 0, "no crest at login");
    assert_eq!(cir.read_d().unwrap(), 3, "clan level at login");
    let clan_members = leader.recv_packet();
    assert_eq!(
        clan_members[0], 0x53,
        "PledgeShowMemberListAll follows PledgeShowInfoUpdate on login"
    );
    drain_enter_world(&mut leader);

    let mut member = login_and_enter(env.port, "headless_2", 0);
    // The member's EnterWorld sends the leader its CharInfo (AOI + final block) and a
    // final RelationChanged carrying the clan-member bit.
    let arrival = collect_until_quiet(&mut leader);
    assert!(
        arrival.iter().any(|packet| packet[0] == 0x03),
        "leader must see the arriving member's CharInfo"
    );
    let member_relation = arrival
        .iter()
        .find(|packet| packet[0] == 0xce)
        .expect("leader must receive member RelationChanged on login");
    let mut mrr = PacketReader::new(member_relation);
    assert_eq!(mrr.read_d().unwrap(), member_id as i32);
    assert_eq!(mrr.read_d().unwrap(), 0x40, "clan-member relation bit");
    member.set_read_timeout(Duration::from_secs(8));

    // Selecting a player carries the C4 relation mask: leader = member|leader bits,
    // plain clan member = member bit only.
    let mut select_leader = vec![0x04];
    push_d(&mut select_leader, leader_id as i32);
    push_d(&mut select_leader, 0);
    push_d(&mut select_leader, 0);
    push_d(&mut select_leader, 0);
    push_c(&mut select_leader, 0);
    member.send_packet(select_leader);
    assert_eq!(member.recv_packet()[0], 0xa6, "DestSelected");
    assert_eq!(member.recv_packet()[0], 0x0e, "StatusUpdate");
    let leader_rel = member.recv_packet();
    assert_eq!(leader_rel[0], 0xce, "leader selection RelationChanged");
    let mut lrr = PacketReader::new(&leader_rel);
    assert_eq!(lrr.read_d().unwrap(), leader_id as i32);
    assert_eq!(
        lrr.read_d().unwrap(),
        0xc0,
        "clan member (0x40) plus leader (0x80)"
    );
    let mut select_member = vec![0x04];
    push_d(&mut select_member, member_id as i32);
    push_d(&mut select_member, 0);
    push_d(&mut select_member, 0);
    push_d(&mut select_member, 0);
    push_c(&mut select_member, 0);
    leader.send_packet(select_member);
    assert_eq!(leader.recv_packet()[0], 0x29, "TargetSelected from member selecting leader");
    assert_eq!(leader.recv_packet()[0], 0xa6);
    assert_eq!(leader.recv_packet()[0], 0x0e);
    let member_rel = leader.recv_packet();
    assert_eq!(member_rel[0], 0xce);
    let mut mrr2 = PacketReader::new(&member_rel);
    assert_eq!(mrr2.read_d().unwrap(), member_id as i32);
    assert_eq!(mrr2.read_d().unwrap(), 0x40, "plain clan member relation");
    // Drain TargetSelected (0x29) delivered to member when leader targeted member.
    assert_eq!(member.recv_packet()[0], 0x29, "TargetSelected from leader selecting member");

    // RequestPledgeInfo (0x66) -> PledgeInfo (0x83); unknown id -> ActionFailed.
    leader.send_packet(d_packet(0x66, clan_id as i32));
    let info = leader.recv_packet();
    assert_eq!(info[0], 0x83);
    let mut ir = PacketReader::new(&info);
    assert_eq!(ir.read_d().unwrap(), clan_id as i32);
    assert_eq!(ir.read_s().unwrap(), "WaveOneClan");
    assert_eq!(ir.read_s().unwrap(), "");
    send_expect_action_failed(&mut leader, d_packet(0x66, 999_999));

    // RequestPledgePower (0xc0) action 1 -> own privileges (leader starts at 2047).
    leader.send_packet(pledge_power_packet(0, 1, None));
    let own = leader.recv_packet();
    assert_eq!(own[0], 0x30);
    let mut or = PacketReader::new(&own);
    assert_eq!(or.read_d().unwrap(), 0);
    assert_eq!(or.read_d().unwrap(), 0);
    assert_eq!(or.read_d().unwrap(), 2047, "leader privileges");

    // Action 2 queries a member's privileges (leader only).
    leader.send_packet(pledge_power_packet(member_id as i32, 2, None));
    let queried = leader.recv_packet();
    assert_eq!(queried[0], 0x30);
    let mut qr = PacketReader::new(&queried);
    assert_eq!(qr.read_d().unwrap(), 0);
    assert_eq!(qr.read_d().unwrap(), 0);
    assert_eq!(qr.read_d().unwrap(), 0, "member starts with no privileges");
    // Member is not leader: action 2 fails.
    member.send_packet(pledge_power_packet(leader_id as i32, 2, None));
    assert_eq!(member.recv_packet()[0], 0x25);

    // Action 3: leader sets member privileges to 8 -> leader receives 0x54 member update;
    // target gets UserInfo + info update + 0x54 member update.
    leader.send_packet(pledge_power_packet(member_id as i32, 3, Some(8)));
    assert_eq!(leader.recv_packet()[0], 0x54, "leader PledgeShowMemberListUpdate");
    assert_eq!(member.recv_packet()[0], 0x04, "privilege update UserInfo");
    let info_update = member.recv_packet();
    assert_eq!(info_update[0], 0x88, "PledgeShowInfoUpdate");
    assert_eq!(member.recv_packet()[0], 0x54, "member PledgeShowMemberListUpdate");
    let mut ur = PacketReader::new(&info_update);
    assert_eq!(ur.read_d().unwrap(), clan_id as i32);
    assert_eq!(ur.read_d().unwrap(), 0, "no crest yet");
    assert_eq!(ur.read_d().unwrap(), 3, "clan level");
    // Member action 1 sees the new privileges.
    member.send_packet(pledge_power_packet(0, 1, None));
    let member_own = member.recv_packet();
    assert_eq!(member_own[0], 0x30);
    let mut mor = PacketReader::new(&member_own);
    let _ = (mor.read_d().unwrap(), mor.read_d().unwrap());
    assert_eq!(mor.read_d().unwrap(), 8);
    // Member cannot change privileges (not leader).
    member.send_packet(pledge_power_packet(leader_id as i32, 3, Some(2047)));
    assert_eq!(member.recv_packet()[0], 0x25);

    // RequestGiveNickName (0x55): privilege 8 lacks CP_CL_GIVE_TITLE (2).
    let mut member_title = vec![0x55];
    push_s(&mut member_title, "ClanLead");
    push_s(&mut member_title, "Boss");
    member.send_packet(member_title);
    assert_eq!(member.recv_packet()[0], 0x25, "no GIVE_TITLE privilege");

    let mut set_title = vec![0x55];
    push_s(&mut set_title, "ClanMate");
    push_s(&mut set_title, "Recruit");
    leader.send_packet(set_title);
    let member_ui = member.recv_until_opcode(0x04);
    assert!(
        contains_utf16(&member_ui, "Recruit"),
        "target UserInfo must carry the new title"
    );
    let char_info = leader.recv_until_opcode(0x03);
    assert!(
        contains_utf16(&char_info, "Recruit"),
        "viewer CharInfo must carry the new title"
    );
    let rel = leader.recv_until_opcode(0xce);
    let mut rel_r = PacketReader::new(&rel);
    assert_eq!(rel_r.read_d().unwrap(), member_id as i32);
    assert_eq!(
        rel_r.read_d().unwrap(),
        0x40,
        "clan member relation bit for non-leader target"
    );
    assert_eq!(
        env.store.lock().unwrap().character_by_id(member_id).unwrap().title,
        "Recruit"
    );
    // Title longer than 32 UTF-16 units is rejected.
    let mut too_long = vec![0x55];
    push_s(&mut too_long, "ClanMate");
    push_s(&mut too_long, &"t".repeat(33));
    leader.send_packet(too_long);
    assert_eq!(leader.recv_until_opcode(0x25)[0], 0x25);

    // RequestSetPledgeCrest (0x53): reset member privileges to 0, then both paths.
    leader.send_packet(pledge_power_packet(member_id as i32, 3, Some(0)));
    assert_eq!(leader.recv_until_opcode(0x54)[0], 0x54);
    assert_eq!(member.recv_until_opcode(0x04)[0], 0x04);
    assert_eq!(member.recv_until_opcode(0x88)[0], 0x88);
    assert_eq!(member.recv_until_opcode(0x54)[0], 0x54);

    let crest_data = b"DDS wave1-crest".to_vec();
    let mut member_upload = vec![0x53];
    push_d(&mut member_upload, crest_data.len() as i32);
    member_upload.extend_from_slice(&crest_data);
    member.send_packet(member_upload);
    assert_eq!(member.recv_packet()[0], 0x25, "no MANAGE_CREST privilege");

    let mut leader_upload = vec![0x53];
    push_d(&mut leader_upload, crest_data.len() as i32);
    leader_upload.extend_from_slice(&crest_data);
    leader.send_packet(leader_upload);
    let leader_info = leader.recv_until_opcode(0x88);
    let mut lir = PacketReader::new(&leader_info);
    let _ = lir.read_d().unwrap();
    let crest_id = lir.read_d().unwrap();
    assert!(
        crest_id >= 0x1000_0000,
        "uploaded crest id must use the C4 high random range, got {crest_id:#x}"
    );
    assert_eq!(lir.read_d().unwrap(), 3);
    let member_info = member.recv_until_opcode(0x88);
    let mut mir = PacketReader::new(&member_info);
    let _ = mir.read_d().unwrap();
    assert_eq!(mir.read_d().unwrap(), crest_id);
    // Crest upload broadcasts appearance (UserInfo/CharInfo/RelationChanged) to
    // online clan members; drain those before the next request assertion.
    drain_client(&mut leader);
    drain_client(&mut member);

    // RequestPledgeCrest (0x68) serves the stored blob; unknown id fails.
    member.send_packet(d_packet(0x68, crest_id));
    let crest = member.recv_packet();
    assert_eq!(crest[0], 0x6c, "PledgeCrest");
    let mut cr = PacketReader::new(&crest);
    assert_eq!(cr.read_d().unwrap(), crest_id);
    let len = cr.read_d().unwrap() as usize;
    assert_eq!(len, crest_data.len());
    let mut bytes = vec![0u8; len];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = crest[1 + 4 + 4 + index];
    }
    assert_eq!(bytes, crest_data);
    send_expect_action_failed(&mut member, d_packet(0x68, 424_242));

    // Legacy BMP crest rows are transcoded to compact DXT1 DDS on read; short
    // non-BMP rows stay byte-exact.
    let legacy_bmp = super::clan::legacy_bmp_crest_fixture();
    let (legacy_id, short_id) = {
        let mut store = env.store.lock().unwrap();
        let legacy_id = store
            .set_clan_crest(clan_id, &legacy_bmp)
            .unwrap()
            .expect("legacy crest id");
        let short_id = store
            .set_clan_crest(clan_id, b"short")
            .unwrap()
            .expect("short crest id");
        assert!(legacy_id >= 0x1000_0000 && short_id >= 0x1000_0000);
        assert_ne!(legacy_id, short_id);
        (legacy_id, short_id)
    };
    member.send_packet(d_packet(0x68, legacy_id));
    let legacy_pkt = member.recv_packet();
    assert_eq!(legacy_pkt[0], 0x6c, "legacy BMP PledgeCrest");
    let mut lr = PacketReader::new(&legacy_pkt);
    assert_eq!(lr.read_d().unwrap(), legacy_id);
    let legacy_len = lr.read_d().unwrap() as usize;
    let expected_dds = l2_clan_core::bmp_to_dxt1_dds(&legacy_bmp)
        .expect("legacy BMP fixture converts");
    assert!(expected_dds.starts_with(b"DDS "));
    assert_eq!(legacy_len, expected_dds.len());
    assert_eq!(&legacy_pkt[9..9 + legacy_len], expected_dds.as_slice());
    member.send_packet(d_packet(0x68, short_id));
    let short_pkt = member.recv_packet();
    assert_eq!(short_pkt[0], 0x6c);
    let mut sr = PacketReader::new(&short_pkt);
    assert_eq!(sr.read_d().unwrap(), short_id);
    assert_eq!(sr.read_d().unwrap(), 5);
    assert_eq!(&short_pkt[9..14], b"short");

    // Max valid C4 crest upload (3072 bytes) succeeds and broadcasts info update.
    let max_bytes = l2_clan_core::lifecycle::MAX_CLAN_CREST_BYTES;
    let mut max_upload = vec![0x53];
    push_d(&mut max_upload, max_bytes as i32);
    max_upload.resize(5 + max_bytes, 0x42);
    leader.send_packet(max_upload);
    let max_leader = leader.recv_until_opcode(0x88);
    let mut mlr = PacketReader::new(&max_leader);
    let _ = mlr.read_d().unwrap();
    assert!(
        mlr.read_d().unwrap() >= 0x1000_0000,
        "3072-byte crest upload must be accepted in C4"
    );
    let _ = member.recv_until_opcode(0x88);
    drain_client(&mut leader);
    drain_client(&mut member);

    // Invalid size upload (> 3072 bytes) is rejected.
    let too_large = max_bytes + 1;
    let mut oversized = vec![0x53];
    push_d(&mut oversized, too_large as i32);
    oversized.resize(5 + too_large, 0);
    send_expect_action_failed(&mut leader, oversized);

    // Empty crest upload clears crestId and broadcasts info update.
    let mut clear_crest = vec![0x53];
    push_d(&mut clear_crest, 0);
    leader.send_packet(clear_crest);
    let cleared_leader = leader.recv_until_opcode(0x88);
    let mut clr = PacketReader::new(&cleared_leader);
    let _ = clr.read_d().unwrap();
    assert_eq!(clr.read_d().unwrap(), 0, "crest cleared");
    let cleared_member = member.recv_until_opcode(0x88);
    let mut cmr = PacketReader::new(&cleared_member);
    let _ = cmr.read_d().unwrap();
    assert_eq!(cmr.read_d().unwrap(), 0);
    assert_eq!(env.store.lock().unwrap().clan_by_id(clan_id).unwrap().crest_id, 0);
    drain_client(&mut leader);
    drain_client(&mut member);

    // RequestOustPledgeMember (0x27): non-leader and self are rejected.
    let mut member_oust = vec![0x27];
    push_s(&mut member_oust, "ClanLead");
    member.send_packet(member_oust);
    assert_eq!(member.recv_packet()[0], 0x25, "non-leader cannot oust");
    let mut self_oust = vec![0x27];
    push_s(&mut self_oust, "ClanLead");
    leader.send_packet(self_oust);
    assert_eq!(leader.recv_packet()[0], 0x25, "leader cannot oust self");
    let mut oust = vec![0x27];
    push_s(&mut oust, "ClanMate");
    leader.send_packet(oust);

    // Target: UserInfo then PledgeShowMemberListDelete; viewers get CharInfo + relation;
    // remaining online clan members get delete + info update.
    let member_ui = member.recv_until_opcode(0x04);
    assert_eq!(member_ui[0], 0x04);
    let member_del = member.recv_until_opcode(0x56);
    let mut mdr = PacketReader::new(&member_del);
    assert_eq!(mdr.read_s().unwrap(), "ClanMate");
    assert_eq!(leader.recv_until_opcode(0x03)[0], 0x03);
    let oust_rel = leader.recv_until_opcode(0xce);
    let mut orr = PacketReader::new(&oust_rel);
    assert_eq!(orr.read_d().unwrap(), member_id as i32);
    assert_eq!(
        orr.read_d().unwrap(),
        0,
        "ousted member is clanless, so relation clears"
    );
    let leader_del = leader.recv_until_opcode(0x56);
    let mut ldr = PacketReader::new(&leader_del);
    assert_eq!(ldr.read_s().unwrap(), "ClanMate");
    let leader_info = leader.recv_until_opcode(0x88);
    assert_eq!(leader_info[0], 0x88);

    {
        let store = env.store.lock().unwrap();
        let member_row = store.character_by_id(member_id).unwrap();
        assert_eq!(member_row.clan_id, 0);
        assert_eq!(member_row.clan_privileges, 0);
        assert_eq!(member_row.title, "", "oust clears clan title");
        assert_eq!(store.character_by_id(leader_id).unwrap().clan_id, clan_id);
    }

    // Ousted member receives PledgeStatusChanged (0xcd); pledge power query then fails.
    assert_eq!(member.recv_until_opcode(0xcd)[0], 0xcd);
    member.send_packet(pledge_power_packet(0, 1, None));
    assert_eq!(member.recv_until_opcode(0x25)[0], 0x25);

    send_logout(&mut leader);
    send_logout(&mut member);
    let _ = leader.recv_until_opcode(0x7e);
    let _ = member.recv_until_opcode(0x7e);
}

// ---------------------------------------------------------------------------
// Player party state (TON14/L2Solo#285) and player-to-player escrow trade
// (TON14/L2Solo#189)
// ---------------------------------------------------------------------------

fn ask_team_up_packet(name: &str, distribution: i32) -> Vec<u8> {
    let mut buf = vec![0x29];
    push_s(&mut buf, name);
    push_d(&mut buf, distribution);
    buf
}

fn answer_team_up_packet(answer: i32) -> Vec<u8> {
    d_packet(0x2a, answer)
}

fn dismiss_party_packet() -> Vec<u8> {
    packet(0x2b, &[])
}

fn oust_party_packet(name: &str) -> Vec<u8> {
    let mut buf = vec![0x2c];
    push_s(&mut buf, name);
    buf
}

fn speak_packet(text: &str, kind: i32) -> Vec<u8> {
    let mut buf = vec![0x38];
    push_s(&mut buf, text);
    push_d(&mut buf, kind);
    buf
}

fn trade_request_packet(target_id: i32) -> Vec<u8> {
    d_packet(0x15, target_id)
}

fn answer_trade_request_packet(response: i32) -> Vec<u8> {
    d_packet(0x44, response)
}

fn add_trade_item_packet(object_id: i32, count: i32) -> Vec<u8> {
    ddd_packet(0x16, 0, object_id, count)
}

fn trade_done_packet(response: i32) -> Vec<u8> {
    d_packet(0x17, response)
}

/// Reads packets until `target_opcode` arrives, returning everything consumed.
fn recv_until(client: &mut RawClient, target_opcode: u8) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for _ in 0..128 {
        let pkt = client.recv_packet();
        let opcode = pkt.first().copied();
        out.push(pkt);
        if opcode == Some(target_opcode) {
            return out;
        }
    }
    panic!("did not receive opcode 0x{target_opcode:02x}");
}

fn find_opcode(packets: &[Vec<u8>], opcode: u8) -> &[u8] {
    packets
        .iter()
        .find(|p| p.first().copied() == Some(opcode))
        .map(Vec::as_slice)
        .unwrap_or_else(|| panic!("missing opcode 0x{opcode:02x} in {packets:?}"))
}

/// Reads `PartySmallWindowUpdate` packets until the one for `member_id` arrives
/// (other members' regen updates may be interleaved).
fn recv_window_update_for(client: &mut RawClient, member_id: i32) -> (i32, String, i32, i32, i32, i32, i32, i32, i32, i32) {
    for _ in 0..128 {
        let pkt = client.recv_packet();
        if pkt.first().copied() != Some(0x52) {
            continue;
        }
        let parsed = parse_window_update(&pkt);
        if parsed.0 == member_id {
            return parsed;
        }
    }
    panic!("did not receive PartySmallWindowUpdate for {member_id}");
}

#[derive(Debug, PartialEq, Eq)]
struct PartyMemberWire {
    id: i32,
    name: String,
    cp: i32,
    max_cp: i32,
    hp: i32,
    max_hp: i32,
    mp: i32,
    max_mp: i32,
    level: i32,
    class_id: i32,
}

fn read_party_member(r: &mut PacketReader<'_>) -> PartyMemberWire {
    let id = r.read_d().unwrap();
    let name = r.read_s().unwrap();
    let cp = r.read_d().unwrap();
    let max_cp = r.read_d().unwrap();
    let hp = r.read_d().unwrap();
    let max_hp = r.read_d().unwrap();
    let mp = r.read_d().unwrap();
    let max_mp = r.read_d().unwrap();
    let level = r.read_d().unwrap();
    let class_id = r.read_d().unwrap();
    assert_eq!(r.read_d().unwrap(), 0, "party member pet flag");
    assert_eq!(r.read_d().unwrap(), 0, "party member pet object id");
    PartyMemberWire { id, name, cp, max_cp, hp, max_hp, mp, max_mp, level, class_id }
}

fn parse_window_all(pkt: &[u8]) -> (i32, i32, Vec<PartyMemberWire>) {
    assert_eq!(pkt.first().copied(), Some(0x4e));
    let mut r = PacketReader::new(pkt);
    let leader_id = r.read_d().unwrap();
    let distribution = r.read_d().unwrap();
    let count = r.read_d().unwrap();
    let mut members = Vec::new();
    for _ in 0..count {
        members.push(read_party_member(&mut r));
    }
    (leader_id, distribution, members)
}

fn parse_window_add(pkt: &[u8]) -> (i32, i32, PartyMemberWire) {
    assert_eq!(pkt.first().copied(), Some(0x4f));
    let mut r = PacketReader::new(pkt);
    let leader_id = r.read_d().unwrap();
    let distribution = r.read_d().unwrap();
    (leader_id, distribution, read_party_member(&mut r))
}

fn parse_window_delete(pkt: &[u8]) -> (i32, String) {
    assert_eq!(pkt.first().copied(), Some(0x51));
    let mut r = PacketReader::new(pkt);
    (r.read_d().unwrap(), r.read_s().unwrap())
}

fn parse_window_update(pkt: &[u8]) -> (i32, String, i32, i32, i32, i32, i32, i32, i32, i32) {
    assert_eq!(pkt.first().copied(), Some(0x52));
    let mut r = PacketReader::new(pkt);
    (
        r.read_d().unwrap(),
        r.read_s().unwrap(),
        r.read_d().unwrap(),
        r.read_d().unwrap(),
        r.read_d().unwrap(),
        r.read_d().unwrap(),
        r.read_d().unwrap(),
        r.read_d().unwrap(),
        r.read_d().unwrap(),
        r.read_d().unwrap(),
    )
}

fn parse_party_position(pkt: &[u8]) -> Vec<(i32, i32, i32, i32)> {
    assert_eq!(pkt.first().copied(), Some(0xa7));
    let mut r = PacketReader::new(pkt);
    let count = r.read_d().unwrap();
    let mut out = Vec::new();
    for _ in 0..count {
        out.push((r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()));
    }
    out
}

fn parse_speak_packet(pkt: &[u8]) -> (i32, i32, String, String) {
    assert_eq!(pkt.first().copied(), Some(0x4a));
    let mut r = PacketReader::new(pkt);
    (r.read_d().unwrap(), r.read_d().unwrap(), r.read_s().unwrap(), r.read_s().unwrap())
}

fn parse_join_party_packet(pkt: &[u8]) -> i32 {
    assert_eq!(pkt.first().copied(), Some(0x3a));
    PacketReader::new(pkt).read_d().unwrap()
}

/// TradeItemLine fields: `(object_id, item_id, amount, enchant)`. Returns the
/// trailing padding/checksum-aligned bytes length consumed by the item line.
fn read_trade_item(r: &mut PacketReader<'_>) -> (i32, i32, i32, i32) {
    let _type1 = r.read_h().unwrap();
    let object_id = r.read_d().unwrap();
    let item_id = r.read_d().unwrap();
    let amount = r.read_d().unwrap();
    let _type2 = r.read_h().unwrap();
    let _pad = r.read_h().unwrap();
    let _body_part = r.read_d().unwrap();
    let enchant = i32::from(r.read_h().unwrap());
    let _ = r.read_h().unwrap();
    let _ = r.read_h().unwrap();
    (object_id, item_id, amount, enchant)
}

fn parse_trade_start(pkt: &[u8]) -> (i32, Vec<(i32, i32, i32, i32)>) {
    assert_eq!(pkt.first().copied(), Some(0x1e));
    let mut r = PacketReader::new(pkt);
    let partner = r.read_d().unwrap();
    let count = r.read_h().unwrap() as usize;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        items.push(read_trade_item(&mut r));
    }
    (partner, items)
}

fn parse_trade_add(pkt: &[u8]) -> (i32, i32, i32) {
    assert!(matches!(pkt.first().copied(), Some(0x20 | 0x21)));
    let mut r = PacketReader::new(pkt);
    assert_eq!(r.read_h().unwrap(), 1);
    let (object_id, item_id, amount, _enchant) = read_trade_item(&mut r);
    (object_id, item_id, amount)
}

fn parse_trade_update(pkt: &[u8]) -> Vec<(i32, i32, i32, i32)> {
    assert_eq!(pkt.first().copied(), Some(0x74));
    let mut r = PacketReader::new(pkt);
    let count = r.read_h().unwrap() as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let kind = i32::from(r.read_h().unwrap());
        let (object_id, item_id, amount, _enchant) = read_trade_item(&mut r);
        out.push((kind, object_id, item_id, amount));
    }
    out
}

fn parse_trade_done_packet(pkt: &[u8]) -> i32 {
    assert_eq!(pkt.first().copied(), Some(0x22));
    PacketReader::new(pkt).read_d().unwrap()
}

fn item_total(store: &Arc<Mutex<WorldStore>>, char_id: i64, self_id: u32) -> i64 {
    store
        .lock()
        .unwrap()
        .character_by_id(char_id)
        .unwrap()
        .items
        .iter()
        .filter(|item| item.self_id == self_id)
        .map(|item| item.amount)
        .sum()
}

fn item_rows(store: &Arc<Mutex<WorldStore>>, char_id: i64, self_id: u32) -> Vec<i64> {
    store
        .lock()
        .unwrap()
        .character_by_id(char_id)
        .unwrap()
        .items
        .iter()
        .filter(|item| item.self_id == self_id)
        .map(|item| item.amount)
        .collect()
}

#[test]
fn live_party_invite_hud_chat_oust_and_leader_flow_over_tcp() {
    let env = TestEnv::start("party_flow");
    let a_id = env.seed_character("headless_1", "PartyA", 0, 0, vec![], vec![]);
    let b_id = env.seed_character("headless_2", "PartyB", 0, 0, vec![], vec![]);
    let c_id = env.seed_character("headless_3", "PartyC", 0, 0, vec![], vec![]);
    let mut a = login_and_enter(env.port, "headless_1", 0);
    let mut b = login_and_enter(env.port, "headless_2", 0);
    let mut c = login_and_enter(env.port, "headless_3", 0);
    std::thread::sleep(Duration::from_millis(350));

    // A invites B with distribution 2: B receives AskForTeamUp(0x39).
    a.send_packet(ask_team_up_packet("PartyB", 2));
    let ask = b.recv_until_opcode(0x39);
    let mut r = PacketReader::new(&ask);
    assert_eq!(r.read_s().unwrap(), "PartyA");
    assert_eq!(r.read_d().unwrap(), 2);

    // B accepts: B gets PartySmallWindowAll excluding itself (only A listed);
    // A gets PartySmallWindowAdd(B), PartyMemberPosition and JoinParty(1).
    b.send_packet(answer_team_up_packet(1));
    let b_pkts = recv_until(&mut b, 0x4e);
    let (leader, distribution, members) = parse_window_all(find_opcode(&b_pkts, 0x4e));
    assert_eq!((leader, distribution), (a_id as i32, 2));
    assert_eq!(members.len(), 1, "PartySmallWindowAll excludes the receiver");
    assert_eq!(members[0].id, a_id as i32);
    assert_eq!(members[0].name, "PartyA");
    assert_eq!(members[0].level, 1);
    assert!(members[0].max_hp > 0 && members[0].hp > 0);

    let a_pkts = recv_until(&mut a, 0x3a);
    let (add_leader, add_dist, add_member) = parse_window_add(find_opcode(&a_pkts, 0x4f));
    assert_eq!((add_leader, add_dist), (a_id as i32, 2));
    assert_eq!(add_member.id, b_id as i32);
    assert_eq!(add_member.name, "PartyB");
    assert_eq!(add_member.level, 1);
    assert_eq!(add_member.class_id, 0);
    assert_eq!(parse_join_party_packet(find_opcode(&a_pkts, 0x3a)), 1);
    let positions = parse_party_position(find_opcode(&a_pkts, 0xa7));
    assert_eq!(positions.len(), 2, "PartyMemberPosition includes both members");
    assert!(positions.iter().any(|p| p.0 == a_id as i32));
    assert!(positions.iter().any(|p| p.0 == b_id as i32));

    // Decline: C declines -> A gets JoinParty(0); C has no party state.
    a.send_packet(ask_team_up_packet("PartyC", 2));
    let _ = c.recv_until_opcode(0x39);
    c.send_packet(answer_team_up_packet(0));
    let decline_pkts = recv_until(&mut a, 0x3a);
    assert_eq!(parse_join_party_packet(find_opcode(&decline_pkts, 0x3a)), 0);
    assert!(!decline_pkts.iter().any(|p| p.first() == Some(&0x4f)), "declined invite adds no member");
    c.send_packet(dismiss_party_packet());
    assert_eq!(c.recv_until_opcode(0x25)[0], 0x25, "declined target is not in a party");

    // Non-leader invite and already-in-party target are rejected with C4 JoinParty(0) + SystemMessage.
    b.send_packet(ask_team_up_packet("PartyC", 0));
    let b_err_pkts = recv_until(&mut b, 0x64);
    assert_eq!(parse_join_party_packet(find_opcode(&b_err_pkts, 0x3a)), 0, "non-leader invite JoinParty(0)");
    let mut r_b = PacketReader::new(find_opcode(&b_err_pkts, 0x64));
    assert_eq!(r_b.read_d().unwrap(), 154, "SYSMSG_ONLY_LEADER_CAN_INVITE");
    a.send_packet(ask_team_up_packet("PartyB", 0));
    let a_err_pkts = recv_until(&mut a, 0x64);
    assert_eq!(parse_join_party_packet(find_opcode(&a_err_pkts, 0x3a)), 0, "already-in-party JoinParty(0)");
    let mut r_a = PacketReader::new(find_opcode(&a_err_pkts, 0x64));
    assert_eq!(r_a.read_d().unwrap(), 160, "SYSMSG_ALREADY_IN_PARTY");

    // Re-invite C and accept: 3-member party.
    a.send_packet(ask_team_up_packet("PartyC", 2));
    let _ = c.recv_until_opcode(0x39);
    c.send_packet(answer_team_up_packet(1));
    let c_pkts = recv_until(&mut c, 0x4e);
    let (leader, _, c_members) = parse_window_all(find_opcode(&c_pkts, 0x4e));
    assert_eq!(leader, a_id as i32);
    let mut names: Vec<&str> = c_members.iter().map(|m| m.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, vec!["PartyA", "PartyB"]);
    let a_add_c = recv_until(&mut a, 0x4f);
    assert_eq!(parse_window_add(find_opcode(&a_add_c, 0x4f)).2.id, c_id as i32);
    let b_add_c = recv_until(&mut b, 0x4f);
    assert_eq!(parse_window_add(find_opcode(&b_add_c, 0x4f)).2.name, "PartyC");
    // Drain A's trailing JoinParty(1) and position packets.
    let _ = recv_until(&mut a, 0x3a);

    // Party chat: all members (including the speaker) receive Speak type 3.
    b.send_packet(speak_packet("party hello", 3));
    for (label, client) in [("A", &mut a), ("B", &mut b), ("C", &mut c)] {
        let pkt = client.recv_until_opcode(0x4a);
        let (speaker_id, kind, speaker, text) = parse_speak_packet(&pkt);
        assert_eq!((speaker_id, kind, speaker.as_str(), text.as_str()), (b_id as i32, 3, "PartyB", "party hello"), "{label} party chat");
    }

    // HUD: changing B's level directly in the world view makes the party tick
    // broadcast PartySmallWindowUpdate for B to A and C.
    {
        let mut state = env.server.runtime.state.lock().unwrap();
        let conn_id = *state.char_to_conn.get(&b_id).unwrap();
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().level = 2;
        let _ = state.hot_world.set_vitals(b_id as u32, 200.0, 200.0, 80.0, 80.0, 50.0, 50.0);
    }
    let (id, name, _cp, _max_cp, _hp, max_hp, _mp, _max_mp, level, class_id) =
        recv_window_update_for(&mut a, b_id as i32);
    assert_eq!((id, name.as_str(), level, class_id, max_hp), (b_id as i32, "PartyB", 2, 0, 200));
    assert_eq!(recv_window_update_for(&mut c, b_id as i32).0, b_id as i32);

    // Oust: leader A removes C -> C gets DeleteAll, A/B get Delete(C).
    a.send_packet(oust_party_packet("PartyC"));
    assert_eq!(c.recv_until_opcode(0x50)[0], 0x50);
    assert_eq!(parse_window_delete(&a.recv_until_opcode(0x51)), (c_id as i32, "PartyC".to_string()));
    assert_eq!(parse_window_delete(&b.recv_until_opcode(0x51)), (c_id as i32, "PartyC".to_string()));
    // Ousted member has no party: leaving fails; non-leader oust fails.
    c.send_packet(dismiss_party_packet());
    assert_eq!(c.recv_until_opcode(0x25)[0], 0x25);
    b.send_packet(oust_party_packet("PartyA"));
    assert_eq!(b.recv_until_opcode(0x25)[0], 0x25);

    // Re-invite C, then leader A leaves with 3 members: B becomes leader and
    // both remaining members receive Delete(A) + DeleteAll + WindowAll.
    a.send_packet(ask_team_up_packet("PartyC", 2));
    let _ = c.recv_until_opcode(0x39);
    c.send_packet(answer_team_up_packet(1));
    let _ = recv_until(&mut c, 0x4e);
    let _ = recv_until(&mut a, 0x3a);
    let _ = recv_until(&mut b, 0x4f);
    a.send_packet(dismiss_party_packet());
    assert_eq!(a.recv_until_opcode(0x50)[0], 0x50, "leaving leader closes own window");
    let b_leave = recv_until(&mut b, 0x4e);
    assert!(b_leave.iter().any(|p| p.first() == Some(&0x51)), "remaining member sees old leader removed");
    assert!(b_leave.iter().any(|p| p.first() == Some(&0x50)), "remaining member window reset");
    let (b_leader, _, b_members) = parse_window_all(find_opcode(&b_leave, 0x4e));
    assert_eq!(b_leader, b_id as i32, "next member becomes leader");
    assert_eq!(b_members.len(), 1);
    assert_eq!(b_members[0].name, "PartyC");
    let c_leave = recv_until(&mut c, 0x4e);
    assert!(c_leave.iter().any(|p| p.first() == Some(&0x51)));
    let (c_leader, _, c_members) = parse_window_all(find_opcode(&c_leave, 0x4e));
    assert_eq!(c_leader, b_id as i32);
    assert_eq!(c_members.len(), 1);
    assert_eq!(c_members[0].name, "PartyB");

    // Leader dismiss (0x2d) ends the party: both remaining members get DeleteAll.
    b.send_packet(packet(0x2d, &[]));
    assert_eq!(b.recv_until_opcode(0x50)[0], 0x50);
    assert_eq!(c.recv_until_opcode(0x50)[0], 0x50);

    // Party chat after disband fails with ActionFailed rather than broadcasting.
    b.send_packet(speak_packet("after disband", 3));
    assert_eq!(b.recv_until_opcode(0x25)[0], 0x25);

    for client in [&mut a, &mut b, &mut c] {
        send_logout(client);
        let _ = client.recv_until_opcode(0x7e);
    }
}

#[test]
fn live_trade_request_escrow_settlement_and_cancel_over_tcp() {
    let env = TestEnv::start("player_trade");
    let a_id = env.seed_character(
        "headless_1",
        "TradeA",
        0,
        0,
        vec![env.make_item(57, 100, false, 0), env.make_item(1060, 5, false, 0)],
        vec![],
    );
    let b_id = env.seed_character(
        "headless_2",
        "TradeB",
        0,
        0,
        vec![env.make_item(57, 50, false, 0), env.make_item(1060, 3, false, 0)],
        vec![],
    );
    let mut a = login_and_enter(env.port, "headless_1", 0);
    let mut b = login_and_enter(env.port, "headless_2", 0);
    std::thread::sleep(Duration::from_millis(400));

    let a_adena = env.item_id(a_id, 57) as i32;
    let a_dagger = env.item_id(a_id, 10) as i32;
    let b_potion = env.item_id(b_id, 1060) as i32;

    // Guards: self-trade and unknown target fail with ActionFailed.
    a.send_packet(trade_request_packet(a_id as i32));
    assert_eq!(a.recv_until_opcode(0x25)[0], 0x25, "self trade rejected");
    a.send_packet(trade_request_packet(99999999));
    assert_eq!(a.recv_until_opcode(0x25)[0], 0x25, "unknown target rejected");

    // Request -> target gets SendTradeRequest(0x5e); decline -> TradeDone(0).
    a.send_packet(trade_request_packet(b_id as i32));
    let send_req = b.recv_until_opcode(0x5e);
    assert_eq!(PacketReader::new(&send_req).read_d().unwrap(), a_id as i32);
    b.send_packet(answer_trade_request_packet(0));
    let decline_pkts = recv_until(&mut a, 0x22);
    assert_eq!(parse_trade_done_packet(find_opcode(&decline_pkts, 0x22)), 0);
    assert!(!decline_pkts.iter().any(|p| p.first() == Some(&0x1e)), "declined trade opens no TradeStart");

    // Cancel while escrow is open: both sides get TradeDone(0), nothing moves.
    a.send_packet(trade_request_packet(b_id as i32));
    let _ = b.recv_until_opcode(0x5e);
    b.send_packet(answer_trade_request_packet(1));
    let a_start = recv_until(&mut a, 0x1e);
    let b_start = recv_until(&mut b, 0x1e);
    let (a_partner, a_items) = parse_trade_start(find_opcode(&a_start, 0x1e));
    let (b_partner, b_items) = parse_trade_start(find_opcode(&b_start, 0x1e));
    assert_eq!(a_partner, b_id as i32);
    assert_eq!(b_partner, a_id as i32);
    assert!(a_items.iter().any(|&(_, item_id, amount, _)| item_id == 57 && amount == 100));
    assert!(a_items.iter().any(|&(_, item_id, amount, _)| item_id == 1060 && amount == 5));
    assert!(a_items.iter().any(|&(_, item_id, amount, _)| item_id == 10 && amount == 1));
    assert!(b_items.iter().any(|&(_, item_id, amount, _)| item_id == 57 && amount == 50));
    assert!(!b_items.iter().any(|&(object_id, _, _, _)| object_id == a_adena), "TradeStart lists only own items");
    a.send_packet(add_trade_item_packet(a_adena, 30));
    let own_add = recv_until(&mut a, 0x20);
    assert_eq!(parse_trade_add(find_opcode(&own_add, 0x20)), (a_adena, 57, 30));
    let update = recv_until(&mut a, 0x74);
    let update_rows = parse_trade_update(find_opcode(&update, 0x74));
    assert_eq!(update_rows, vec![(3, a_adena, 57, 70)], "stackable remainder is kind 3, amount 70");
    let other_add = recv_until(&mut b, 0x21);
    assert_eq!(parse_trade_add(find_opcode(&other_add, 0x21)), (a_adena, 57, 30));
    // Duplicate object id is rejected until the offer is removed.
    a.send_packet(add_trade_item_packet(a_adena, 5));
    assert_eq!(a.recv_until_opcode(0x25)[0], 0x25, "duplicate object id rejected");
    // Cancel: both sides get TradeDone(0); inventories unchanged.
    a.send_packet(trade_done_packet(0));
    let a_cancel = recv_until(&mut a, 0x22);
    let b_cancel = recv_until(&mut b, 0x22);
    assert_eq!(parse_trade_done_packet(find_opcode(&a_cancel, 0x22)), 0);
    assert_eq!(parse_trade_done_packet(find_opcode(&b_cancel, 0x22)), 0);
    assert_eq!(item_total(&env.store, a_id, 57), 100);
    assert_eq!(item_total(&env.store, b_id, 57), 50);
    assert_eq!(item_total(&env.store, a_id, 1060), 5);
    assert_eq!(item_total(&env.store, b_id, 1060), 3);

    // Full two-sided trade: A gives 30 Adena + the non-stackable starter dagger;
    // B gives 2 healing potions. Both confirm -> atomic settlement.
    a.send_packet(trade_request_packet(b_id as i32));
    let _ = b.recv_until_opcode(0x5e);
    b.send_packet(answer_trade_request_packet(1));
    let _ = recv_until(&mut a, 0x1e);
    let _ = recv_until(&mut b, 0x1e);

    a.send_packet(add_trade_item_packet(a_adena, 30));
    let _ = recv_until(&mut a, 0x74);
    let _ = recv_until(&mut b, 0x21);
    a.send_packet(add_trade_item_packet(a_dagger, 1));
    let a_own_dagger = recv_until(&mut a, 0x20);
    assert_eq!(parse_trade_add(find_opcode(&a_own_dagger, 0x20)), (a_dagger, 10, 1));
    let a_upd_dagger = recv_until(&mut a, 0x74);
    let upd_rows = parse_trade_update(find_opcode(&a_upd_dagger, 0x74));
    assert_eq!(upd_rows.len(), 2);
    assert_eq!(upd_rows[0], (3, a_adena, 57, 70));
    assert_eq!(upd_rows[1], (2, a_dagger, 10, 1), "non-stackable row is kind 2");
    let _ = recv_until(&mut b, 0x21);
    b.send_packet(add_trade_item_packet(b_potion, 2));
    let _ = recv_until(&mut b, 0x74);
    let _ = recv_until(&mut a, 0x21);

    // A confirms first: B is notified; further adds are locked.
    a.send_packet(trade_done_packet(1));
    let confirm_msg = b.recv_until_opcode(0x64);
    let mut cr = PacketReader::new(&confirm_msg);
    assert_eq!(cr.read_d().unwrap(), 614);
    assert_eq!(cr.read_d().unwrap(), 2);
    assert_eq!(cr.read_d().unwrap(), 0);
    assert!(cr.read_s().unwrap().contains("confirmed the trade"));
    assert_eq!(cr.read_d().unwrap(), 0);
    assert_eq!(cr.read_s().unwrap(), "");
    b.send_packet(add_trade_item_packet(b_potion, 1));
    assert_eq!(b.recv_until_opcode(0x25)[0], 0x25, "offers lock after either side confirms");

    // B confirms: settlement, refreshed inventory/load packets and TradeDone(1).
    b.send_packet(trade_done_packet(1));
    let a_settle = recv_until(&mut a, 0x22);
    let b_settle = recv_until(&mut b, 0x22);
    for (label, packets) in [("A", &a_settle), ("B", &b_settle)] {
        assert!(packets.iter().any(|p| p.first() == Some(&0x04)), "{label} refreshed UserInfo");
        assert!(packets.iter().any(|p| p.first() == Some(&0x1b)), "{label} refreshed ItemsList");
        assert!(packets.iter().any(|p| p.first() == Some(&0x0e)), "{label} load StatusUpdate");
        assert_eq!(parse_trade_done_packet(find_opcode(packets, 0x22)), 1, "{label} TradeDone(1)");
    }
    assert_eq!(item_total(&env.store, a_id, 57), 70, "A Adena 100-30");
    assert_eq!(item_total(&env.store, a_id, 1060), 7, "A potions 5+2");
    assert_eq!(item_total(&env.store, a_id, 10), 0, "A dagger moved");
    assert_eq!(item_total(&env.store, b_id, 57), 80, "B Adena 50+30");
    assert_eq!(item_total(&env.store, b_id, 1060), 1, "B potions 3-2");
    assert_eq!(item_total(&env.store, b_id, 10), 2, "B kept its own dagger and received A's");
    assert_eq!(item_rows(&env.store, b_id, 10).len(), 2, "non-stackable items stay separate rows");
    assert_eq!(item_rows(&env.store, a_id, 1060).len(), 1, "stackable merge stays one row");
    assert_eq!(item_rows(&env.store, b_id, 1060).len(), 1, "stackable merge stays one row");

    for client in [&mut a, &mut b] {
        send_logout(client);
        let _ = client.recv_until_opcode(0x7e);
    }
}

// ---------------------------------------------------------------------------
// Hot soulshot/spiritshot loading: manual UseItem, auto first charge, insufficient
// stack and relogin state reset (issue 331 / issue 293).
// ---------------------------------------------------------------------------

#[test]
fn live_shot_loading_manual_use_insufficient_and_relogin_over_tcp() {
    fn shot_state(env: &TestEnv, char_id: i64) -> (bool, bool, bool, Vec<i32>) {
        let state = env.server.runtime.state.lock().unwrap();
        let session = state
            .sessions
            .values()
            .find(|s| s.actor.as_ref().is_some_and(|a| a.char_id == char_id))
            .expect("in-world session");
        let mut auto: Vec<i32> = session.auto_soulshots.iter().copied().collect();
        auto.sort_unstable();
        (
            session.soulshot_loaded,
            session.spiritshot_loaded,
            session.blessed_spiritshot_loaded,
            auto,
        )
    }

    let env = TestEnv::start_real("wave1_shots");
    let char_id = env.seed_character(
        "headless_1",
        "ShotsHero",
        0,
        0,
        vec![
            env.make_item(2, 1, false, 7),    // Long Sword: etc.soulshot=2
            env.make_item(1835, 10, false, 0), // No-grade Soulshot
            env.make_item(5789, 1, false, 0),  // Beginner Soulshot, below cost
        ],
        vec![],
    );
    let mut c = login_and_enter(env.port, "headless_1", 0);
    let lsword_id = env.item_id(char_id, 2);
    let soulshot_id = env.item_id(char_id, 1835);
    assert_eq!(shot_state(&env, char_id), (false, false, false, vec![]));

    // Equip Long Sword via UseItem (0x14) in place of the starter Squire's Sword.
    c.send_packet(dd_packet(0x14, lsword_id as i32, 0));
    drain_until_quiet(&mut c);
    {
        let store = env.store.lock().unwrap();
        let ch = store.character_by_id(char_id).unwrap();
        assert!(ch.items.iter().find(|i| i.id == lsword_id).unwrap().equipped);
        assert!(!ch.items.iter().any(|i| i.self_id == 2369 && i.equipped));
    }

    // Manual UseItem on 1835: consumes weapon cost 2 (10 -> 8), sets loaded,
    // sends deleteItem ItemsList/load StatusUpdate, shot SkillStarted 2039 and
    // the UseItem wrapper's UserInfo/CharInfo/ItemsList refresh.
    c.send_packet(dd_packet(0x14, soulshot_id as i32, 0));
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x1b, "manual shot use -> ItemsList");
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x0e, "manual shot use -> load StatusUpdate");
    let charge = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(charge[0], 0x48, "manual shot use -> SkillStarted");
    let mut cr = PacketReader::new(&charge);
    assert_eq!(cr.read_d().unwrap(), char_id as i32);
    assert_eq!(cr.read_d().unwrap(), char_id as i32);
    assert_eq!(cr.read_d().unwrap(), 2039, "soulshot 1835 item skill");
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x04, "manual shot use -> UserInfo");
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x1b, "manual shot use -> wrapper ItemsList");
    expect_silence_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(item_total(&env.store, char_id, 1835), 8);
    assert_eq!(shot_state(&env, char_id), (true, false, false, vec![]));

    // Manual use while the matching shot is already loaded: no consumption and
    // no charge animation, only the wrapper refresh.
    c.send_packet(dd_packet(0x14, soulshot_id as i32, 0));
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x04);
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x1b);
    expect_silence_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(item_total(&env.store, char_id, 1835), 8);
    assert_eq!(shot_state(&env, char_id), (true, false, false, vec![]));

    // Relogin clears the loaded-shot flags and auto-shot toggles; the consumed
    // inventory count persists (8 remaining).
    send_logout(&mut c);
    assert_eq!(c.recv_until_opcode(0x7e)[0], 0x7e);
    let mut c = login_and_enter(env.port, "headless_1", 0);
    assert_eq!(shot_state(&env, char_id), (false, false, false, vec![]));
    assert_eq!(item_total(&env.store, char_id, 1835), 8);

    // Insufficient stack: beginner Soulshot 5789 (1 owned) cannot cover the
    // Long Sword cost 2; enabling still acknowledges and toggles the auto flag,
    // but consumes nothing, sends no animation and leaves the shot unloaded.
    let mut on_beginner = vec![0xd0];
    push_h(&mut on_beginner, 5);
    push_d(&mut on_beginner, 5789);
    push_d(&mut on_beginner, 1);
    c.send_packet(on_beginner);
    let ack = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(ack[0], 0xfe);
    let mut ar = PacketReader::new(&ack);
    assert_eq!(ar.read_h().unwrap(), 0x12);
    assert_eq!(ar.read_d().unwrap(), 5789);
    assert_eq!(ar.read_d().unwrap(), 1);
    expect_silence_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(item_total(&env.store, char_id, 5789), 1);
    assert_eq!(shot_state(&env, char_id), (false, false, false, vec![5789]));
    let mut off_beginner = vec![0xd0];
    push_h(&mut off_beginner, 5);
    push_d(&mut off_beginner, 5789);
    push_d(&mut off_beginner, 0);
    c.send_packet(off_beginner);
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0xfe);
    expect_silence_ignoring_ambient_move(&mut c, char_id as i32);

    // Auto enable 1835 with 8 owned: first charge consumes 2 (8 -> 6), sets the
    // loaded flag and sends ExAutoSoulShot, ItemsList, load StatusUpdate, 0x48.
    let mut on = vec![0xd0];
    push_h(&mut on, 5);
    push_d(&mut on, 1835);
    push_d(&mut on, 1);
    c.send_packet(on);
    let auto_on = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(auto_on[0], 0xfe);
    let mut ar = PacketReader::new(&auto_on);
    assert_eq!(ar.read_h().unwrap(), 0x12);
    assert_eq!(ar.read_d().unwrap(), 1835);
    assert_eq!(ar.read_d().unwrap(), 1);
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x1b, "auto first charge -> ItemsList");
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0x0e, "auto first charge -> load StatusUpdate");
    let skill = recv_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(skill[0], 0x48, "auto first charge -> SkillStarted");
    let mut sr = PacketReader::new(&skill);
    assert_eq!(sr.read_d().unwrap(), char_id as i32);
    assert_eq!(sr.read_d().unwrap(), char_id as i32);
    assert_eq!(sr.read_d().unwrap(), 2039);
    expect_silence_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(item_total(&env.store, char_id, 1835), 6);
    assert_eq!(shot_state(&env, char_id), (true, false, false, vec![1835]));

    // Re-enabling while already loaded consumes nothing (only 0xfe).
    let mut on2 = vec![0xd0];
    push_h(&mut on2, 5);
    push_d(&mut on2, 1835);
    push_d(&mut on2, 1);
    c.send_packet(on2);
    assert_eq!(recv_ignoring_ambient_move(&mut c, char_id as i32)[0], 0xfe);
    expect_silence_ignoring_ambient_move(&mut c, char_id as i32);
    assert_eq!(item_total(&env.store, char_id, 1835), 6);
    assert_eq!(shot_state(&env, char_id), (true, false, false, vec![1835]));

    // Disabling removes only the auto flag; the loaded shot is not unloaded.
    let mut off = vec![0xd0];
    push_h(&mut off, 5);
    push_d(&mut off, 1835);
    push_d(&mut off, 0);
    c.send_packet(off);
    assert_eq!(c.recv_packet()[0], 0xfe);
    expect_silence(&mut c);
    assert_eq!(shot_state(&env, char_id), (true, false, false, vec![]));

    // Relogin again: loaded clears, no lingering toggle, count 6 persists.
    send_logout(&mut c);
    assert_eq!(c.recv_until_opcode(0x7e)[0], 0x7e);
    let mut c = login_and_enter(env.port, "headless_1", 0);
    assert_eq!(shot_state(&env, char_id), (false, false, false, vec![]));
    assert_eq!(item_total(&env.store, char_id, 1835), 6);
    assert_eq!(item_total(&env.store, char_id, 5789), 1);
    send_logout(&mut c);
    let _ = c.recv_until_opcode(0x7e);
}

#[cfg(feature = "bots")]
#[test]
fn live_bot_peace_zone_refusal_and_pvp_flag_karma_over_tcp() {
    use crate::config::BotPopulationConfig;
    use crate::persistence::BotLifeRow;
    use l2_world_data::zones::{TownZone, ZoneIndex, ZonePoint};

    let run_case = |tag: &str, peace: bool, retaliates: bool| -> (TestEnv, i64, i64, RawClient, bool, bool, Vec<(i32, i32, i32, i32, i32)>) {
        let mut wd = LoadedWorldData::minimal_builtin();
        if peace {
            let (x, y, half) = (-71338, 258271, 500);
            wd.zones = ZoneIndex {
                towns: vec![TownZone::new(
                    "Test Peace Town".to_string(),
                    1,
                    true,
                    None,
                    None,
                    false,
                    vec![
                        ZonePoint { x: x - half, y: y - half },
                        ZonePoint { x: x + half, y: y - half },
                        ZonePoint { x: x + half, y: y + half },
                        ZonePoint { x: x - half, y: y + half },
                    ],
                )],
                peace_zones: Vec::new(),
            };
        }
        let world_data = Arc::new(wd);
        let temp = TempDirGuard::new(tag);
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "pw").unwrap();
        store.ensure_account("headless_2", "pw").unwrap();
        store.ensure_account("bot_headless_1", "pw").unwrap();
        let player_id = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "HeadlessPvp1".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 78,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 200.0,
                max_cp: 200.0,
                loc_x: -71338,
                loc_y: 258271,
                loc_z: -3104,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap()
            .id;
        let _observer_id = store
            .create_character(NewCharacterSpec {
                username: "headless_2".to_string(),
                name: "HeadlessObs1".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 200.0,
                max_cp: 200.0,
                loc_x: -71358,
                loc_y: 258271,
                loc_z: -3104,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap()
            .id;
        let bot_id = store
            .create_character(NewCharacterSpec {
                username: "bot_headless_1".to_string(),
                name: "HeadlessBot1".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 1.0,
                max_hp: 100.0,
                mp: 30.0,
                max_mp: 30.0,
                cp: 0.0,
                max_cp: 0.0,
                loc_x: -71318,
                loc_y: 258271,
                loc_z: -3104,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap()
            .id;
        store
            .upsert_bot_life_states(&[BotLifeRow {
                character_id: bot_id,
                account_name: "bot_headless_1".to_string(),
                character_name: "HeadlessBot1".to_string(),
                level: 1,
                class_id: 0,
                pvp: 0,
                exp: 0,
                sp: 0,
                adena: 0,
                home_region: Some("human".to_string()),
                current_region: Some("Talking Island".to_string()),
                spot_id: None,
                // A hunter will flag itself when it returns fire. A passive
                // merchant stays neutral even if the first swing misses.
                activity: if retaliates { "hunting" } else { "merchant" }.into(),
                phase: "hot".to_string(),
                loc_x: -71318,
                loc_y: 258271,
                loc_z: -3104,
                hp: 1.0,
                max_hp: 100.0,
                mp: 30.0,
                max_mp: 30.0,
                party_id: None,
                stats_json: serde_json::json!({
                    "native": true,
                    "nativeCp": if retaliates { 24 } else { 0 },
                }).to_string(),
                activity_started_at: None,
                next_resolve_at: None,
                last_resolved_at: None,
                updated_at: 1,
            }])
            .unwrap();
        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();
        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: PROTOCOL,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let sim = SimulationConfig {
            bot_population: BotPopulationConfig {
                enabled: true,
                background_resolver_enabled: false,
                background_party_enabled: false,
                opportunistic_raids_enabled: false,
                max_bots: 1,
                starter_bots_per_race: 1,
                max_playing_population: 1,
                activation_radius: 3200.0,
                generated_cold_batch_size: 0,
                ..BotPopulationConfig::default()
            },
            ..SimulationConfig::default()
        };
        let server =
            GameServer::start_with_sim(opts, Arc::clone(&world_data), Arc::clone(&store), admissions, sim)
                .unwrap();
        let port = server.local_port();
        let env = TestEnv {
            server,
            port,
            store,
            temp,
            world_data,
        };
        // Enter observer first so attacker's CharInfo (0x03) arrives live (not drained by EnterWorld).
        let mut obs = login_and_enter(env.port, "headless_2", 0);
        // Already-hot actors arrive in the EnterWorld environment block. Keep
        // that stream intact until we have seen both the bot and the welcome.
        let mut c = connect_and_select(env.port, "headless_1", 0);
        send_enter_world(&mut c);
        // Drain observer's initial packets until it knows the attacker.
        let mut obs_saw_player = false;
        let obs_deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < obs_deadline {
            if let Some(pkt) = obs.try_recv_packet(Duration::from_millis(150)) {
                if pkt.first().copied() == Some(0x03) {
                    let mut r = PacketReader::new(&pkt);
                    let _ = (r.read_d(), r.read_d(), r.read_d(), r.read_d());
                    if r.read_d().ok() == Some(player_id as i32) {
                        obs_saw_player = true;
                        break;
                    }
                }
            }
        }
        assert!(obs_saw_player, "observer must receive attacker CharInfo (0x03) over TCP");
        // A cold actor activated later may also arrive after the welcome.
        let mut saw_welcome = false;
        let mut saw_bot = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            if let Some(pkt) = c.try_recv_packet(Duration::from_millis(250)) {
                if pkt.first().copied() == Some(0x03) {
                    let mut r = PacketReader::new(&pkt);
                    let _ = (r.read_d(), r.read_d(), r.read_d(), r.read_d());
                    saw_bot |= r.read_d().ok() == Some(bot_id as i32);
                }
                saw_welcome |= pkt.first().copied() == Some(0x64);
                if saw_bot && saw_welcome {
                    break;
                }
            }
        }
        assert!(saw_welcome, "missing EnterWorld welcome");
        assert!(saw_bot, "expected live hot bot CharInfo (0x03) over TCP");

        if retaliates {
            // The TCP case needs a counterattack. Ordinary low-HP hunters
            // can also flee, which is exercised by the encounter tests.
            env.server.runtime.state.lock().unwrap().sim.living.bot_visibility.stand_ground = Some(bot_id);
        }
        // Send AttackRequest (0x0a) with ctrl/force=1 against the bot.
        let mut atk = vec![0x0a];
        push_d(&mut atk, bot_id as i32);
        push_d(&mut atk, -71318);
        push_d(&mut atk, 258271);
        push_d(&mut atk, -3104);
        push_c(&mut atk, 1);
        c.send_packet(atk);

        let mut saw_peace_speak = false;
        let mut peace_settle_until: Option<std::time::Instant> = None;
        let mut relations = Vec::new();
        let mut saw_counter = false;
        let mut saw_die = false;
        let collect_until = std::time::Instant::now() + Duration::from_secs(15);
        while std::time::Instant::now() < collect_until {
            if let Some(pkt) = c.try_recv_packet(Duration::from_millis(200)) {
                match pkt.first().copied() {
                    Some(0x05) => {
                        let mut r = PacketReader::new(&pkt);
                        if r.read_d().ok() == Some(bot_id as i32) {
                            assert_eq!(r.read_d().ok(), Some(player_id as i32));
                            saw_counter = true;
                        }
                    }
                    Some(0x06) => {
                        let mut r = PacketReader::new(&pkt);
                        if r.read_d().ok() == Some(bot_id as i32) {
                            saw_die = true;
                        }
                    }
                    Some(0x4a) => {
                        let mut r = PacketReader::new(&pkt);
                        let _ = (r.read_d(), r.read_d(), r.read_s());
                        if r.read_s().ok().as_deref()
                            == Some("You cannot attack players in a peace zone.")
                        {
                            saw_peace_speak = true;
                            peace_settle_until.get_or_insert_with(|| {
                                std::time::Instant::now() + Duration::from_millis(600)
                            });
                        }
                    }
                    Some(0xce) => {}
                    _ => {}
                }
            }
            while let Some(opkt) = obs.try_recv_packet(Duration::from_millis(50)) {
                if opkt.first().copied() == Some(0xce) {
                    let mut r = PacketReader::new(&opkt);
                    if let (Ok(a), Ok(b), Ok(c), Ok(d), Ok(e)) =
                        (r.read_d(), r.read_d(), r.read_d(), r.read_d(), r.read_d())
                    {
                        relations.push((a, b, c, d, e));
                    }
                }
            }
            if peace && peace_settle_until.is_some_and(|t| std::time::Instant::now() >= t) {
                break;
            }
            if !peace && saw_die {
                let ch = env.store.lock().unwrap().character_by_id(player_id).unwrap();
                let saw_hostile_rel = relations.iter().any(|&(obj, _rel, _auto, karma, pvp)| {
                    obj == player_id as i32 && (pvp != 0 || karma > 0)
                });
                let settled = if retaliates {
                    ch.pvp == 1 && saw_counter
                } else {
                    ch.pk == 1 && ch.karma > 0
                };
                if settled && saw_hostile_rel {
                    break;
                }
            }
        }
        if !peace {
            assert!(saw_die, "expected bot Die (0x06) packet over TCP (rels={relations:?})");
        }
        assert_eq!(saw_counter, retaliates, "unexpected retaliation in {tag}");
        send_logout(&mut obs);
        let _ = obs.recv_until_opcode(0x7e);
        (env, player_id, bot_id, c, saw_peace_speak, saw_die, relations)
    };

    // 1. Negative control: peace zone refuses attack with C4 Speak, no die, no hostile RelationChanged, 0 karma, 0 PK.
    let (env_p, pid_p, _bid_p, mut c_p, saw_speak, saw_die_p, rels_p) =
        run_case("live-bot-peace", true, false);
    assert!(saw_speak, "peace zone must send C4 Speak refusal over TCP");
    assert!(!saw_die_p, "peace zone must not kill the bot");
    assert!(
        !rels_p.iter().any(|&(obj, _rel, _auto, karma, pvp)| obj == pid_p as i32 && (pvp != 0 || karma > 0)),
        "peace zone must not flag player or add karma: {rels_p:?}"
    );
    let ch_p = env_p.store.lock().unwrap().character_by_id(pid_p).unwrap();
    assert_eq!(ch_p.pk, 0);
    assert_eq!(ch_p.karma, 0);
    send_logout(&mut c_p);
    let _ = c_p.recv_until_opcode(0x7e);

    // 2. Positive control: outside peace zone, force-attack flags player (RelationChanged)
    //    and killing the neutral hot bot persists karma > 0 and pk >= 1 in SQLite.
    let (env_o, pid_o, _bid_o, mut c_o, saw_speak_o, _saw_die_o, rels_o) =
        run_case("live-bot-pk", false, false);
    assert!(!saw_speak_o, "non-peace zone must not send peace refusal");
    assert!(
        rels_o.iter().any(|&(obj, _rel, _auto, karma, pvp)| obj == pid_o as i32 && (pvp != 0 || karma > 0)),
        "force-attacking bot must emit RelationChanged (0xce) for attacker with pvp/karma: {rels_o:?}"
    );
    let ch_o = env_o.store.lock().unwrap().character_by_id(pid_o).unwrap();
    assert!(ch_o.pk >= 1, "killing neutral hot bot must persist pk >= 1, got {}", ch_o.pk);
    assert!(ch_o.karma > 0, "killing neutral hot bot must persist karma > 0, got {}", ch_o.karma);
    send_logout(&mut c_o);
    assert_eq!((ch_o.pk, ch_o.pvp), (1, 0));
    let _ = c_o.recv_until_opcode(0x7e);

    // 3. Same attack, but a surviving hunter fights back before being killed.
    // Its own flag makes this a PvP kill, with no PK or karma for the attacker.
    let (env_r, pid_r, _, mut c_r, refused, _, rels_r) =
        run_case("live-bot-pvp", false, true);
    assert!(!refused);
    assert!(rels_r.iter().any(|&(id, _, _, karma, pvp)|
        id == pid_r as i32 && karma == 0 && pvp != 0));
    let ch_r = env_r.store.lock().unwrap().character_by_id(pid_r).unwrap();
    assert_eq!((ch_r.pvp, ch_r.pk, ch_r.karma), (1, 0, 0));
    send_logout(&mut c_r);
    let _ = c_r.recv_until_opcode(0x7e);
}
