//! P1 stats regression coverage: #265 regeneration/posture, #266 active-effect
//! conditional stats, #268 weight penalty, #271 clan packet fields.
//!
//! Uses the real C4 data directory with NPC spawns cleared so vitals and regen
//! are deterministic; the server tick thread runs in the background but every
//! hot-world step assertion takes the state lock around the measurement.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use l2_hot_world_core::{FLAG_MOVING, FLAG_SEATED};

use crate::auth_server::SessionAdmissionBook;
use crate::data_loader::LoadedWorldData;
use crate::persistence::{NewCharacterSpec, NewItemSpec, NewSkillSpec, WorldStore};

use super::tests::{
    send_auth_login, send_char_selected, send_enter_world, send_protocol_version, RawClient,
    TempDirGuard,
};
use super::*;

const PROTOCOL: i32 = 656;

struct StatsEnv {
    server: GameServer,
    port: u16,
    store: Arc<Mutex<WorldStore>>,
    world_data: Arc<LoadedWorldData>,
    _temp: TempDirGuard,
}

impl StatsEnv {
    fn start(tag: &str) -> Self {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut world = LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir");
        world.npc_spawns.clear();
        world.seven_signs_npcs.clear();
        let world_data = Arc::new(world);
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
        let sim = SimulationConfig {
            data_dir,
            ..SimulationConfig::default()
        };
        let server =
            GameServer::start_with_sim(opts, Arc::clone(&world_data), Arc::clone(&store), admissions, sim)
                .unwrap();
        let port = server.local_port();
        Self {
            server,
            port,
            store,
            world_data,
            _temp: temp,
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

    #[allow(clippy::too_many_arguments)]
    fn seed_character(
        &self,
        account: &str,
        name: &str,
        class_id: i32,
        race: i32,
        level: i32,
        hp: f64,
        items: Vec<NewItemSpec>,
        skills: Vec<NewSkillSpec>,
    ) -> i64 {
        let spawn = self.world_data.default_spawn_for_class(class_id as u32);
        let mut store = self.store.lock().unwrap();
        store.ensure_account(account, "").unwrap();
        let created = store
            .create_character(NewCharacterSpec {
                username: account.to_string(),
                name: name.to_string(),
                class_id,
                race,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level,
                hp,
                max_hp: hp,
                mp: hp,
                max_mp: hp,
                cp: hp,
                max_cp: hp,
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

    fn move_character_to(&self, char_id: i64, x: i32, y: i32, z: i32) {
        let mut store = self.store.lock().unwrap();
        store
            .record_location(char_id, x, y, z, 0, true)
            .expect("record character location");
    }

    fn login(&self, account: &str) -> RawClient {
        let mut client = RawClient::connect(self.port, [0u8; 8]);
        send_protocol_version(&mut client, PROTOCOL);
        assert_eq!(client.recv_packet()[0], 0x00);
        send_auth_login(&mut client, account, 0, 0);
        assert_eq!(client.recv_packet()[0], 0x13);
        send_char_selected(&mut client, 0);
        assert_eq!(client.recv_packet()[0], 0x15);
        send_enter_world(&mut client);
        let _ = client.recv_until_opcode(0x64);
        client
    }

    fn login_capture(&self, account: &str) -> (RawClient, Vec<Vec<u8>>) {
        let mut client = RawClient::connect(self.port, [0u8; 8]);
        send_protocol_version(&mut client, PROTOCOL);
        assert_eq!(client.recv_packet()[0], 0x00);
        send_auth_login(&mut client, account, 0, 0);
        assert_eq!(client.recv_packet()[0], 0x13);
        send_char_selected(&mut client, 0);
        assert_eq!(client.recv_packet()[0], 0x15);
        send_enter_world(&mut client);
        let mut packets = Vec::new();
        for _ in 0..256 {
            let pkt = client.recv_packet();
            let done = pkt.first() == Some(&0x64);
            packets.push(pkt);
            if done {
                break;
            }
        }
        (client, packets)
    }

    fn conn_for(&self, char_id: i64) -> u64 {
        *self
            .server
            .runtime
            .state
            .lock()
            .unwrap()
            .char_to_conn
            .get(&char_id)
            .expect("character connection")
    }

    /// Steps the hot-world vitals clock for secs with the state lock held, so
    /// the background tick thread cannot interleave, and returns the HP/MP/CP gain.
    fn step_gain(&self, char_id: i64, secs: f32) -> (f64, f64, f64) {
        let mut state = self.server.runtime.state.lock().unwrap();
        let before = state
            .hot_world
            .get_entity(char_id as u32)
            .expect("hot entity");
        let _ = state.hot_world.step_vitals(secs, false);
        let after = state
            .hot_world
            .get_entity(char_id as u32)
            .expect("hot entity");
        (
            f64::from(after.hp - before.hp),
            f64::from(after.mp - before.mp),
            f64::from(after.cp - before.cp),
        )
    }

    fn wait_until<F>(&self, timeout: Duration, mut condition: F) -> bool
    where
        F: FnMut(&mut WorldState) -> bool,
    {
        let start = Instant::now();
        loop {
            {
                let mut state = self.server.runtime.state.lock().unwrap();
                if condition(&mut state) {
                    return true;
                }
            }
            if start.elapsed() >= timeout {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn close(actual: f64, expected: f64, tolerance: f64, label: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{label}: expected {expected} +/- {tolerance}, got {actual}"
    );
}

fn send_change_wait_type(client: &mut RawClient, wait_type: i32) {
    let mut buf = vec![0x1d];
    buf.extend_from_slice(&wait_type.to_le_bytes());
    client.send_packet(buf);
}

fn send_skill_use(client: &mut RawClient, skill_id: i32) {
    let mut buf = vec![0x2f];
    buf.extend_from_slice(&skill_id.to_le_bytes());
    buf.extend_from_slice(&0i32.to_le_bytes());
    buf.push(0);
    client.send_packet(buf);
}

fn parse_etc_status(pkt: &[u8]) -> [i32; 5] {
    let mut r = l2_c4_protocol::wire::PacketReader::new(pkt);
    assert_eq!(r.opcode(), Some(0xf3), "expected EtcStatusUpdate");
    [
        r.read_d().unwrap(),
        r.read_d().unwrap(),
        r.read_d().unwrap(),
        r.read_d().unwrap(),
        r.read_d().unwrap(),
    ]
}

/// Drains queued broadcasts (AoI/CharInfo, viewer skill/move packets) so the
/// next assertion observes only the reply to the request under test.
fn drain_packets(client: &mut RawClient, quiet: Duration) {
    while client.try_recv_packet(quiet).is_some() {}
}

/// Reads packets until one of `opcodes` arrives or `timeout` elapses, skipping
/// unrelated AoI/CharInfo traffic from other clients sharing the spawn point.
fn recv_until_any_packet(
    client: &mut RawClient,
    opcodes: &[u8],
    timeout: Duration,
) -> Option<Vec<u8>> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Some(pkt) = client.try_recv_packet(Duration::from_millis(50)) {
            if let Some(op) = pkt.first() {
                if opcodes.contains(op) {
                    return Some(pkt);
                }
            }
        }
    }
    None
}

fn recv_until_any_opcode(client: &mut RawClient, opcodes: &[u8], timeout: Duration) -> Option<u8> {
    recv_until_any_packet(client, opcodes, timeout).and_then(|pkt| pkt.first().copied())
}

/// Parses the clan fields of a C4 UserInfo (0x04):
/// (clan_id, crest_id, ally_id, ally_crest_id, relation, privileges, large_crest_id).
fn parse_user_info_clan(pkt: &[u8]) -> (i32, i32, i64, i32, i32, i32, i32) {
    let mut r = l2_c4_protocol::wire::PacketReader::new(pkt);
    assert_eq!(r.opcode(), Some(0x04), "expected UserInfo");
    for _ in 0..5 {
        r.read_d().unwrap(); // x, y, z, boat, id
    }
    let _ = r.read_s().unwrap(); // name
    for _ in 0..11 {
        r.read_d().unwrap(); // race, sex, class, level, exp, STR..MEN
    }
    for _ in 0..5 {
        r.read_d().unwrap(); // max_hp, hp, max_mp, mp, sp
    }
    let _ = (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()); // loads + 0x28
    for _ in 0..32 {
        r.read_d().unwrap(); // paperdoll ids + self ids
    }
    for _ in 0..10 {
        r.read_d().unwrap(); // p_atk .. m_def
    }
    let _ = (r.read_d().unwrap(), r.read_d().unwrap()); // pvp_flag, karma
    for _ in 0..8 {
        r.read_d().unwrap(); // run, walk, swim, floating/flying
    }
    for _ in 0..4 {
        r.read_f().unwrap(); // move_mult, atk_spd_mult, radius, size
    }
    for _ in 0..4 {
        r.read_d().unwrap(); // hair, hair_color, face, is_gm
    }
    let _ = r.read_s().unwrap(); // title
    let clan_id = r.read_d().unwrap();
    let crest_id = r.read_d().unwrap();
    let ally_id = i64::from(r.read_d().unwrap());
    let ally_crest_id = r.read_d().unwrap();
    let relation = r.read_d().unwrap();
    let _ = (
        r.read_c().unwrap(),
        r.read_c().unwrap(),
        r.read_c().unwrap(),
    ); // mount, private store, crafter
    let _ = (r.read_d().unwrap(), r.read_d().unwrap()); // pk, pvp
    let cubics = r.read_h().unwrap();
    for _ in 0..cubics {
        r.read_h().unwrap();
    }
    let _ = r.read_c().unwrap(); // party matching
    let _ = r.read_d().unwrap(); // abnormal mask
    let _ = r.read_c().unwrap();
    let privileges = r.read_d().unwrap();
    for _ in 0..7 {
        r.read_d().unwrap();
    }
    let _ = (
        r.read_h().unwrap(),
        r.read_h().unwrap(),
        r.read_d().unwrap(),
        r.read_h().unwrap(),
    ); // rec_remain, eval, mount_npc, inv_limit
    let _ = (r.read_d().unwrap(), r.read_d().unwrap()); // class_id, 0
    let _ = (r.read_d().unwrap(), r.read_d().unwrap()); // max_cp, cp
    let _ = (r.read_c().unwrap(), r.read_c().unwrap()); // enchant, team
    let large_crest_id = r.read_d().unwrap();
    (
        clan_id,
        crest_id,
        ally_id,
        ally_crest_id,
        relation,
        privileges,
        large_crest_id,
    )
}

/// Parses the clan fields of a C4 CharInfo (0x03):
/// (clan_id, crest_id, ally_id, ally_crest_id, large_crest_id).
fn parse_char_info_clan(pkt: &[u8]) -> (i32, i32, i64, i32, i32) {
    let mut r = l2_c4_protocol::wire::PacketReader::new(pkt);
    assert_eq!(r.opcode(), Some(0x03), "expected CharInfo");
    for _ in 0..5 {
        r.read_d().unwrap(); // x, y, z, boat, id
    }
    let _ = r.read_s().unwrap(); // name
    for _ in 0..14 {
        r.read_d().unwrap(); // race..hair slot
    }
    for _ in 0..6 {
        r.read_d().unwrap(); // pvp, karma, cast, atk, pvp, karma
    }
    for _ in 0..8 {
        r.read_d().unwrap(); // run, walk, swim, floating/flying
    }
    for _ in 0..4 {
        r.read_f().unwrap(); // move_mult, atk_spd_mult, radius, size
    }
    for _ in 0..3 {
        r.read_d().unwrap(); // hair, hair_color, face
    }
    let _ = r.read_s().unwrap(); // title
    let clan_id = r.read_d().unwrap();
    let crest_id = r.read_d().unwrap();
    let ally_id = i64::from(r.read_d().unwrap());
    let ally_crest_id = r.read_d().unwrap();
    let _ = r.read_d().unwrap(); // 0
    for _ in 0..7 {
        r.read_c().unwrap(); // standing..private store
    }
    let cubics = r.read_h().unwrap();
    for _ in 0..cubics {
        r.read_h().unwrap();
    }
    let _ = r.read_c().unwrap(); // party matching
    let _ = r.read_d().unwrap(); // abnormal mask
    let _ = r.read_c().unwrap(); // swimming
    let _ = (r.read_h().unwrap(), r.read_d().unwrap()); // eval, mount_npc
    let _ = (r.read_d().unwrap(), r.read_d().unwrap()); // class_id, 0
    let _ = (r.read_c().unwrap(), r.read_c().unwrap()); // enchant, team
    let large_crest_id = r.read_d().unwrap();
    (clan_id, crest_id, ally_id, ally_crest_id, large_crest_id)
}

/// Parses a C4 RelationChanged (0xce): (actor_id, relation, auto_attackable).
fn parse_relation_changed(pkt: &[u8]) -> (i32, i32, i32) {
    let mut r = l2_c4_protocol::wire::PacketReader::new(pkt);
    assert_eq!(r.opcode(), Some(0xce), "expected RelationChanged");
    (
        r.read_d().unwrap(),
        r.read_d().unwrap(),
        r.read_d().unwrap(),
    )
}

/// Sends Action (0x04) to select a target and returns the RelationChanged
/// (relation, auto_attackable) the server emits for that target.
fn select_target_relation(client: &mut RawClient, target_id: i64) -> (i32, i32) {
    drain_packets(client, Duration::from_millis(80));
    let mut pkt = vec![0x04];
    pkt.extend_from_slice(&(target_id as i32).to_le_bytes());
    pkt.extend_from_slice(&0i32.to_le_bytes());
    pkt.extend_from_slice(&0i32.to_le_bytes());
    pkt.extend_from_slice(&0i32.to_le_bytes());
    pkt.push(0);
    client.send_packet(pkt);
    let rel_pkt = recv_until_any_packet(client, &[0xce], Duration::from_millis(1500))
        .expect("target selection must emit RelationChanged");
    let (actor_id, relation, auto_attackable) = parse_relation_changed(&rel_pkt);
    assert_eq!(actor_id, target_id as i32, "RelationChanged actor id");
    (relation, auto_attackable)
}

fn recv_char_info_for(
    client: &mut RawClient,
    object_id: i64,
    timeout: Duration,
) -> Option<Vec<u8>> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Some(pkt) = client.try_recv_packet(Duration::from_millis(50)) {
            if pkt.first() == Some(&0x03) {
                let mut r = l2_c4_protocol::wire::PacketReader::new(&pkt);
                for _ in 0..4 {
                    r.read_d().unwrap();
                }
                if r.read_d().unwrap() == object_id as i32 {
                    return Some(pkt);
                }
            }
        }
    }
    None
}

fn recv_user_info_with_crest(
    client: &mut RawClient,
    expected_crest: i32,
    timeout: Duration,
) -> Option<(i32, i32, i64, i32, i32, i32, i32)> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Some(pkt) = client.try_recv_packet(Duration::from_millis(50)) {
            if pkt.first() == Some(&0x04) {
                let parsed = parse_user_info_clan(&pkt);
                if parsed.1 == expected_crest {
                    return Some(parsed);
                }
            }
        }
    }
    None
}

fn send_move(client: &mut RawClient, dst_x: i32, dst_y: i32, dst_z: i32, src_x: i32, src_y: i32, src_z: i32) {
    let mut buf = vec![0x01];
    for value in [dst_x, dst_y, dst_z, src_x, src_y, src_z, 1] {
        buf.extend_from_slice(&value.to_le_bytes());
    }
    client.send_packet(buf);
}

/// C4 parity vector (pre-cutover JS Automation.fetchRevHpAmount/fetchRevMpAmount/
/// fetchRevCpAmount + Formulas.calcLevelMod/calcBaseMod + regenStateMultiplier):
/// Human Fighter (class 0, CON 43 = 1.58x) level 60:
///   revitalize.hp[60] = 7.4, levelMod(60) = 1.49;
///   HP/CP tick = 7.4 * 1.49 * 1.58 = 17.42108; per second = 5.80702666...
///   MP tick = 2.4 * 1.49 * 1.28 = 4.57728; per second = 1.52576.
/// Idle (standing still) state multiplier = 1.1; seated = 1.5; moving = 0.7.
const FIGHTER_L60_HP_TICK: f64 = 7.4 * 1.49 * 1.58;
const FIGHTER_L60_MP_TICK: f64 = 2.4 * 1.49 * 1.28;
const FIGHTER_L60_HP_PER_S: f64 = FIGHTER_L60_HP_TICK / 3.0;
const FIGHTER_L60_MP_PER_S: f64 = FIGHTER_L60_MP_TICK / 3.0;

/// Human Mystic (class 10, CON 27 = 0.98x, MEN 39 = 1.48x) level 1:
///   revitalize.hp[1] = 2.0, levelMod(1) = 0.9 -> HP/CP tick = 2.0 * 0.9 * 0.98 = 1.764;
///   MP tick = 0.9 * 0.9 * 1.48 = 1.1988.
const MYSTIC_L1_HP_PER_S: f64 = 2.0 * 0.9 * 0.98 / 3.0;
const MYSTIC_L1_MP_PER_S: f64 = 0.9 * 0.9 * 1.48 / 3.0;

#[test]
fn hot_regen_follows_revitalize_curve_and_grade_penalty() {
    let env = StatsEnv::start("stats_regen_curve");
    // Level 1 Human Mystic: revitalize/level/CON/MEN curve.
    let low = env.seed_character(
        "headless_r1",
        "RegenLow",
        10,
        0,
        1,
        10.0,
        Vec::new(),
        Vec::new(),
    );
    // Level 60 Human Fighter: level-adjusted revitalize curve.
    let high = env.seed_character(
        "headless_r2",
        "RegenHigh",
        0,
        0,
        60,
        100.0,
        Vec::new(),
        Vec::new(),
    );
    // Level 1 Human Mystic with a C-grade weapon (rank C = 2) and no Expertise:
    // C4 grade penalty 4267 multiplies regHp/regMp/regCp by 0.22.
    let penalized = env.seed_character(
        "headless_r3",
        "RegenPenalty",
        10,
        0,
        1,
        10.0,
        vec![env.make_item(5793, 1, true, 7)],
        Vec::new(),
    );

    let _c1 = env.login("headless_r1");
    let _c2 = env.login("headless_r2");
    let _c3 = env.login("headless_r3");

    // Idle standing state multiplier 1.1; 10 s step.
    let (hp1, mp1, cp1) = env.step_gain(low, 10.0);
    close(hp1, 10.0 * MYSTIC_L1_HP_PER_S * 1.1, 0.05, "L1 mystic HP regen");
    close(mp1, 10.0 * MYSTIC_L1_MP_PER_S * 1.1, 0.05, "L1 mystic MP regen");
    close(cp1, 10.0 * MYSTIC_L1_HP_PER_S * 1.1, 0.05, "L1 mystic CP regen");

    let (hp2, mp2, cp2) = env.step_gain(high, 10.0);
    close(hp2, 10.0 * FIGHTER_L60_HP_PER_S * 1.1, 0.1, "L60 fighter HP regen");
    close(mp2, 10.0 * FIGHTER_L60_MP_PER_S * 1.1, 0.1, "L60 fighter MP regen");
    close(cp2, 10.0 * FIGHTER_L60_HP_PER_S * 1.1, 0.1, "L60 fighter CP regen");

    let (hp3, mp3, cp3) = env.step_gain(penalized, 10.0);
    close(hp3, 10.0 * MYSTIC_L1_HP_PER_S * 0.22 * 1.1, 0.05, "grade penalty HP regen");
    close(mp3, 10.0 * MYSTIC_L1_MP_PER_S * 0.22 * 1.1, 0.05, "grade penalty MP regen");
    close(cp3, 10.0 * MYSTIC_L1_HP_PER_S * 0.22 * 1.1, 0.05, "grade penalty CP regen");
}

#[test]
fn seated_posture_sets_hot_flag_and_applies_state_regen_and_seated_passives() {
    let env = StatsEnv::start("stats_regen_posture");
    // Passive 148 (lvl 8) adds regHpAdd 6.7 / regMpAdd 2.5 only while seated.
    let char_id = env.seed_character(
        "headless_p1",
        "PostureHero",
        0,
        0,
        60,
        100.0,
        Vec::new(),
        vec![NewSkillSpec {
            self_id: 148,
            name: "Regeneration".to_string(),
            passive: true,
            level: 8,
        }],
    );
    let mut client = env.login("headless_p1");

    // Standing idle: no seated passive; state multiplier 1.1.
    let (hp_idle, mp_idle, cp_idle) = env.step_gain(char_id, 5.0);
    close(hp_idle, 5.0 * FIGHTER_L60_HP_PER_S * 1.1, 0.1, "standing HP regen");
    close(mp_idle, 5.0 * FIGHTER_L60_MP_PER_S * 1.1, 0.1, "standing MP regen");
    close(cp_idle, 5.0 * FIGHTER_L60_HP_PER_S * 1.1, 0.1, "standing CP regen");

    // Sit: ChangeWaitType(0) must set FLAG_SEATED, rebuild stats/UserInfo and
    // apply the seated state multiplier (1.5) plus passive 148.
    send_change_wait_type(&mut client, 0);
    assert_eq!(client.recv_packet()[0], 0x2f, "sit ChangeWaitType");
    let seated_set = env.wait_until(Duration::from_millis(500), |state| {
        state
            .hot_world
            .get_entity(char_id as u32)
            .is_some_and(|snap| (snap.flags & FLAG_SEATED) != 0)
    });
    assert!(seated_set, "sitting must set FLAG_SEATED in the hot world");
    let ui_after_sit = client.try_recv_packet(Duration::from_millis(500));
    assert!(
        ui_after_sit.as_deref().is_some_and(|pkt| pkt[0] == 0x04),
        "sitting must send a recomputed UserInfo"
    );
    // Seated regen: (base tick + 6.7) / 3 * 1.5 for HP; (base tick + 2.5) / 3 * 1.5 for MP.
    let seated_hp_per_s = (FIGHTER_L60_HP_TICK + 6.7) / 3.0 * 1.5;
    let seated_mp_per_s = (FIGHTER_L60_MP_TICK + 2.5) / 3.0 * 1.5;
    let (hp_sit, mp_sit, cp_sit) = env.step_gain(char_id, 5.0);
    close(hp_sit, 5.0 * seated_hp_per_s, 0.1, "seated passive 148 HP regen");
    close(mp_sit, 5.0 * seated_mp_per_s, 0.1, "seated passive 148 MP regen");
    close(cp_sit, 5.0 * FIGHTER_L60_HP_PER_S * 1.5, 0.1, "seated CP regen");
    assert!(hp_sit > hp_idle, "seated regen must exceed standing regen");

    // Stand again: FLAG_SEATED cleared, idle 1.1x without the seated passive.
    send_change_wait_type(&mut client, 1);
    assert_eq!(client.recv_packet()[0], 0x2f, "stand ChangeWaitType");
    let seated_cleared = env.wait_until(Duration::from_millis(500), |state| {
        state
            .hot_world
            .get_entity(char_id as u32)
            .is_some_and(|snap| (snap.flags & FLAG_SEATED) == 0)
    });
    assert!(seated_cleared, "standing must clear FLAG_SEATED");
    let _ui_after_stand = client.try_recv_packet(Duration::from_millis(500));
    let (hp_stand, mp_stand, cp_stand) = env.step_gain(char_id, 5.0);
    close(hp_stand, 5.0 * FIGHTER_L60_HP_PER_S * 1.1, 0.1, "standing again HP regen");
    close(mp_stand, 5.0 * FIGHTER_L60_MP_PER_S * 1.1, 0.1, "standing again MP regen");
    close(cp_stand, 5.0 * FIGHTER_L60_HP_PER_S * 1.1, 0.1, "standing again CP regen");
}

#[test]
fn movement_conditions_apply_moving_regen_and_evasion_passives() {
    let env = StatsEnv::start("stats_regen_moving");
    // 225 Acrobatic Move lvl 3: pEvasionRateAdd 6 while moving & not walking.
    // 171 lvl 8: regHpAdd 6.0 / regMpAdd 1.5 while moving & not walking.
    let mover = env.seed_character(
        "headless_m1",
        "MoverHero",
        0,
        0,
        60,
        100.0,
        Vec::new(),
        vec![
            NewSkillSpec {
                self_id: 225,
                name: "Acrobatic Move".to_string(),
                passive: true,
                level: 3,
            },
            NewSkillSpec {
                self_id: 171,
                name: "Regeneration".to_string(),
                passive: true,
                level: 8,
            },
        ],
    );
    let plain = env.seed_character(
        "headless_p2",
        "PlainHero",
        0,
        0,
        60,
        100.0,
        Vec::new(),
        Vec::new(),
    );
    let spawn = env.world_data.default_spawn_for_class(0);
    let mut mover_client = env.login("headless_m1");
    let mut plain_client = env.login("headless_p2");
    let mover_conn = env.conn_for(mover);

    let (mover_base_evasion, mover_has_movement_conditions) = {
        let state = env.server.runtime.state.lock().unwrap();
        let actor = state.sessions[&mover_conn].actor.as_ref().unwrap();
        (actor.combat.evasion, actor.has_movement_conditioned_stats)
    };
    assert!(
        mover_has_movement_conditions,
        "passives 225/171 must mark the actor as movement-conditioned"
    );
    let plain_conn = env.conn_for(plain);
    let plain_base_evasion = {
        let state = env.server.runtime.state.lock().unwrap();
        state.sessions[&plain_conn].actor.as_ref().unwrap().combat.evasion
    };

    // Start running far away so the actor stays in motion during the measurement.
    send_move(&mut mover_client, spawn.loc_x + 8000, spawn.loc_y, spawn.loc_z, spawn.loc_x, spawn.loc_y, spawn.loc_z);
    send_move(&mut plain_client, spawn.loc_x + 8000, spawn.loc_y, spawn.loc_z, spawn.loc_x, spawn.loc_y, spawn.loc_z);

    let mover_moving = env.wait_until(Duration::from_millis(1500), |state| {
        state
            .hot_world
            .get_entity(mover as u32)
            .is_some_and(|snap| (snap.flags & FLAG_MOVING) != 0)
    });
    assert!(mover_moving, "move request must set FLAG_MOVING");
    // Moving-conditioned passive 225 must rebuild the actor view on the movement transition.
    let evasion_applied = env.wait_until(Duration::from_millis(1500), |state| {
        state.sessions.get(&mover_conn)
            .and_then(|s| s.actor.as_ref())
            .is_some_and(|actor| (actor.combat.evasion - mover_base_evasion - 6.0).abs() < 1e-6)
    });
    assert!(
        evasion_applied,
        "225 Acrobatic Move must add +6 evasion while moving (base {mover_base_evasion})"
    );

    // Moving state multiplier 0.7; 171 adds 6.0 HP / 1.5 MP per 3 s tick.
    let (hp_move, mp_move, cp_move) = env.step_gain(mover, 5.0);
    close(
        hp_move,
        5.0 * (FIGHTER_L60_HP_PER_S + 6.0 / 3.0) * 0.7,
        0.1,
        "moving 171 HP regen",
    );
    close(
        mp_move,
        5.0 * (FIGHTER_L60_MP_PER_S + 1.5 / 3.0) * 0.7,
        0.1,
        "moving 171 MP regen",
    );
    close(cp_move, 5.0 * FIGHTER_L60_HP_PER_S * 0.7, 0.1, "moving CP regen");

    // Negative control: same movement without 171/225 keeps idle stats minus the
    // moving regen multiplier, and no evasion bonus.
    let (hp_plain, _mp_plain, _cp_plain) = env.step_gain(plain, 5.0);
    close(hp_plain, 5.0 * FIGHTER_L60_HP_PER_S * 0.7, 0.1, "plain moving HP regen");
    let plain_evasion_moving = {
        let state = env.server.runtime.state.lock().unwrap();
        state.sessions[&plain_conn].actor.as_ref().unwrap().combat.evasion
    };
    // A plain level-60 fighter does not have 225, so moving must not add evasion.
    close(
        plain_evasion_moving,
        plain_base_evasion,
        1e-9,
        "plain evasion without 225 stays at the standing value",
    );
}

#[test]
fn active_effect_conditional_stats_bison_292_threshold_and_persistence() {
    let env = StatsEnv::start("stats_effect_conditional");
    // Human Mystic lvl 1: computed max HP = 101 * 0.98 = 98.98.
    // Char A starts at 29 HP (29.3% <= 60%): 292 must apply pAtkMul 1.125, pCritRateAdd 200.
    // Char B starts at 70 HP (70.7% > 60%): no bonus until HP crosses below 60%.
    let low = env.seed_character(
        "headless_b1",
        "BisonLow",
        10,
        0,
        1,
        29.0,
        Vec::new(),
        Vec::new(),
    );
    let high = env.seed_character(
        "headless_b2",
        "BisonHigh",
        10,
        0,
        1,
        70.0,
        Vec::new(),
        Vec::new(),
    );
    let _c1 = env.login("headless_b1");
    let _c2 = env.login("headless_b2");
    let low_conn = env.conn_for(low);
    let high_conn = env.conn_for(high);

    let (low_base_crit, low_base_p_atk, low_base_thresholds) = {
        let state = env.server.runtime.state.lock().unwrap();
        let actor = state.sessions[&low_conn].actor.as_ref().unwrap();
        (
            actor.combat.crit_rate,
            actor.combat.p_atk,
            actor.hp_condition_thresholds.clone(),
        )
    };
    assert!(
        !low_base_thresholds.contains(&60.0),
        "before casting 292 no 60% threshold is tracked, got {low_base_thresholds:?}"
    );

    // Cast 292 on self while below 60% HP.
    {
        let mut state = env.server.runtime.state.lock().unwrap();
        let now_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();
        let applied = effects::apply_skill_effect_to_target(
            env.world_data.as_ref(),
            &env.store,
            &mut state,
            low as u32,
            low as u32,
            292,
            1,
            now_ms,
            true,
            &mut out,
        );
        assert!(applied, "292 Totem Spirit: Bison must apply");
    }
    let (low_crit, low_p_atk, low_thresholds, effects_json) = {
        let state = env.server.runtime.state.lock().unwrap();
        let session = &state.sessions[&low_conn];
        let actor = session.actor.as_ref().unwrap();
        let now_ms = state.wall_clock.now_ms();
        (
            actor.combat.crit_rate,
            actor.combat.p_atk,
            actor.hp_condition_thresholds.clone(),
            effects::serialize_effects_json(&session.effects, now_ms),
        )
    };
    close(
        low_crit - low_base_crit,
        200.0,
        0.01,
        "292 pCritRateAdd while HP <= 60%",
    );
    close(
        low_p_atk,
        (low_base_p_atk * 1.125).round(),
        0.01,
        "292 pAtkMul while HP <= 60%",
    );
    assert!(
        low_thresholds.contains(&60.0),
        "active effect must register its 60% HP threshold, got {low_thresholds:?}"
    );
    assert!(
        effects_json.contains("conditionalStats"),
        "saved effects JSON must carry conditionalStats: {effects_json}"
    );
    assert!(
        effects_json.contains("actorHpPercentAtMost"),
        "saved conditional block must carry the 60% threshold: {effects_json}"
    );

    // Reload the saved effects (as on relogin) and rebuild: the conditional block
    // must survive serialization/restoration and still apply at <= 60% HP.
    let restored_json = {
        let mut store = env.store.lock().unwrap();
        store.save_character_effects(low, &effects_json).unwrap();
        store.fetch_character_effects(low)
    };
    assert_eq!(restored_json, effects_json);
    {
        let mut state = env.server.runtime.state.lock().unwrap();
        let now_ms = state.wall_clock.now_ms();
        let mut seq = 0u64;
        let restored = effects::restore_effects_from_json(&restored_json, now_ms, &mut seq);
        assert_eq!(restored.len(), 1, "restored 292 effect");
        state.sessions.get_mut(&low_conn).unwrap().effects = restored;
        let mut out = Vec::new();
        effects::refresh_player_after_effect_change(
            env.world_data.as_ref(),
            &env.store,
            &mut state,
            low_conn,
            now_ms,
            true,
            &mut out,
        );
    }
    {
        let state = env.server.runtime.state.lock().unwrap();
        let actor = state.sessions[&low_conn].actor.as_ref().unwrap();
        close(
            actor.combat.crit_rate - low_base_crit,
            200.0,
            0.01,
            "restored 292 conditional crit after relogin rebuild",
        );
    }

    // Up-cross: raising HP above 60% must rebuild and drop the conditional bonus.
    let up_crossed = {
        let mut state = env.server.runtime.state.lock().unwrap();
        let snap = state.hot_world.get_entity(low as u32).unwrap();
        let _ = state.hot_world.set_vitals(
            low as u32,
            70.0,
            snap.max_hp,
            snap.mp,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
        let mut out = Vec::new();
        items::refresh_player_conditional_stats_after_hp_change(
            env.world_data.as_ref(),
            &env.store,
            &mut state,
            low_conn,
            items::HpRefreshChange {
                old_hp: 29.0,
                new_hp: 70.0,
                send_status_update: true,
            },
            &mut out,
        )
    };
    assert!(up_crossed, "HP crossing 60% upward must rebuild stats");
    {
        let state = env.server.runtime.state.lock().unwrap();
        let actor = state.sessions[&low_conn].actor.as_ref().unwrap();
        close(
            actor.combat.crit_rate,
            low_base_crit,
            0.01,
            "292 conditional crit drops above 60%",
        );
    }

    // Drop back below 60%, then expire the effect: has_stats includes conditional
    // blocks, so expiry must rebuild and remove the bonus (relogin parity).
    let down_again = {
        let mut state = env.server.runtime.state.lock().unwrap();
        let snap = state.hot_world.get_entity(low as u32).unwrap();
        let _ = state.hot_world.set_vitals(
            low as u32,
            55.0,
            snap.max_hp,
            snap.mp,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
        let mut out = Vec::new();
        items::refresh_player_conditional_stats_after_hp_change(
            env.world_data.as_ref(),
            &env.store,
            &mut state,
            low_conn,
            items::HpRefreshChange {
                old_hp: 70.0,
                new_hp: 55.0,
                send_status_update: true,
            },
            &mut out,
        )
    };
    assert!(down_again, "HP crossing 60% downward rebuilds again");
    {
        let state = env.server.runtime.state.lock().unwrap();
        let actor = state.sessions[&low_conn].actor.as_ref().unwrap();
        close(
            actor.combat.crit_rate - low_base_crit,
            200.0,
            0.01,
            "292 conditional crit re-applied below 60%",
        );
    }
    {
        let mut state = env.server.runtime.state.lock().unwrap();
        let now_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();
        effects::tick_effects(
            env.world_data.as_ref(),
            &env.store,
            &mut state,
            now_ms + 2_000_000,
            true,
            &mut out,
        );
    }
    {
        let state = env.server.runtime.state.lock().unwrap();
        let session = &state.sessions[&low_conn];
        assert!(session.effects.is_empty(), "292 must expire");
        let actor = session.actor.as_ref().unwrap();
        close(
            actor.combat.crit_rate,
            low_base_crit,
            0.01,
            "292 conditional crit drops after expiry rebuild",
        );
    }

    // Char B above 60%: 292 is active but inert at 70.7% HP.
    {
        let mut state = env.server.runtime.state.lock().unwrap();
        let now_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();
        assert!(effects::apply_skill_effect_to_target(
            env.world_data.as_ref(),
            &env.store,
            &mut state,
            high as u32,
            high as u32,
            292,
            1,
            now_ms,
            true,
            &mut out,
        ));
    }
    let (high_base_crit, high_base_p_atk) = {
        let state = env.server.runtime.state.lock().unwrap();
        let actor = state.sessions[&high_conn].actor.as_ref().unwrap();
        (actor.combat.crit_rate, actor.combat.p_atk)
    };
    close(high_base_crit, low_base_crit, 1e-9, "above 60% crit matches base");
    close(high_base_p_atk, low_base_p_atk, 1e-9, "above 60% pAtk matches base");

    // Crossing below 60% (70 -> 55 HP) must trigger a stat rebuild and UserInfo.
    let crossed = {
        let mut state = env.server.runtime.state.lock().unwrap();
        let snap = state.hot_world.get_entity(high as u32).unwrap();
        let _ = state.hot_world.set_vitals(
            high as u32,
            55.0,
            snap.max_hp,
            snap.mp,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
        let mut out = Vec::new();
        items::refresh_player_conditional_stats_after_hp_change(
            env.world_data.as_ref(),
            &env.store,
            &mut state,
            high_conn,
            items::HpRefreshChange {
                old_hp: 70.0,
                new_hp: 55.0,
                send_status_update: true,
            },
            &mut out,
        )
    };
    assert!(crossed, "HP crossing 60% must rebuild the actor stats");
    let (high_crit, high_p_atk) = {
        let state = env.server.runtime.state.lock().unwrap();
        let actor = state.sessions[&high_conn].actor.as_ref().unwrap();
        (actor.combat.crit_rate, actor.combat.p_atk)
    };
    close(
        high_crit - high_base_crit,
        200.0,
        0.01,
        "292 conditional crit after crossing 60%",
    );
    close(
        high_p_atk,
        (high_base_p_atk * 1.125).round(),
        0.01,
        "292 conditional pAtk after crossing 60%",
    );
}

#[test]
fn weight_penalty_thresholds_etc_status_stats_and_action_restrictions() {
    let env = StatsEnv::start("stats_weight_penalty");
    // Human Mystic (CON 27 = 0.98x) max load = 0.98 * 69000 = 67620.
    // Heavy Sword (5285, mass 1520): 22/23/31 swords -> 49.5%, 51.7%, 69.7%
    // -> C4 weight grades 0..2. Grade 1 also carries a C-grade weapon (5793,
    // 1380 mass) for the mid-leg equip test (total 36340 = 53.7%, still grade 1).
    // Grade 3/4 use stackable 1000-mass Elemental Stone Lumps (4435): 55 = 55000
    // (81.3%, grade 3) and 68 = 68000 (100.6%, grade 4).
    let heavy_sword = 5285u32;
    let stackable_package = 4435u32;
    let c_grade_weapon = 5793u32;
    let amounts = [(0, 22i64), (1, 23), (2, 31), (3, 55), (4, 68)];
    let mut ids = Vec::new();
    for (grade, amount) in amounts {
        let items = match grade {
            1 => vec![
                env.make_item(heavy_sword, amount, false, 14),
                env.make_item(c_grade_weapon, 1, false, 7),
            ],
            3 | 4 => vec![env.make_item(stackable_package, amount, false, 0)],
            _ => vec![env.make_item(heavy_sword, amount, false, 14)],
        };
        let id = env.seed_character(
            &format!("headless_w{grade}"),
            &format!("WeightHero{grade}"),
            10,
            0,
            1,
            40.0,
            items,
            vec![NewSkillSpec {
                self_id: 1216,
                name: "Self Heal".to_string(),
                passive: false,
                level: 1,
            }],
        );
        ids.push((grade, id));
    }
    // Extra grade-2 character for the pickup -> grade-3 cast interruption test:
    // 35 Heavy Swords = 53200 (78.7%); picking up 2 lumps (2000) crosses 80%.
    let w5 = env.seed_character(
        "headless_w5",
        "WeightHero5",
        10,
        0,
        1,
        40.0,
        vec![env.make_item(heavy_sword, 35, false, 14)],
        vec![NewSkillSpec {
            self_id: 1216,
            name: "Self Heal".to_string(),
            passive: false,
            level: 1,
        }],
    );

    let mut clients = Vec::new();
    let mut etc = Vec::new();
    for (grade, _) in &ids {
        let (client, packets) = env.login_capture(&format!("headless_w{grade}"));
        let etc_pkt = packets
            .iter()
            .find(|pkt| pkt.first() == Some(&0xf3))
            .expect("login EtcStatusUpdate");
        etc.push(parse_etc_status(etc_pkt));
        clients.push(client);
    }
    for (i, (grade, _)) in ids.iter().enumerate() {
        assert_eq!(
            etc[i][1], *grade,
            "EtcStatusUpdate weightPenalty for load grade {grade}"
        );
        assert_eq!(etc[i][4], 0, "no Expertise penalty in this test");
    }

    // Run speed: grade 0/1 full speed; grade 2/3 get runSpdMul 0.5; grade 4 gets 0.
    let run_speeds: Vec<i32> = ids
        .iter()
        .map(|(_, id)| {
            let conn = env.conn_for(*id);
            let state = env.server.runtime.state.lock().unwrap();
            state.sessions[&conn]
                .actor
                .as_ref()
                .unwrap()
                .combat
                .run_speed
        })
        .collect();
    assert_eq!(run_speeds[0], run_speeds[1], "grade 1 keeps full run speed");
    assert_eq!(run_speeds[2], run_speeds[3], "grade 2/3 share the half run speed");
    assert_eq!(run_speeds[4], 0, "grade 4 drops run speed to 0");
    assert!(
        run_speeds[2] < run_speeds[0],
        "grade 2 halves run speed: {} vs {}",
        run_speeds[2],
        run_speeds[0]
    );
    assert!(
        (f64::from(run_speeds[2]) * 2.0 - f64::from(run_speeds[0])).abs() <= 2.0,
        "grade 2 run speed must be ~half of grade 0: {} vs {}",
        run_speeds[2],
        run_speeds[0]
    );

    // Regen multipliers by grade: 1.0, 0.5, 0.5, 0.5, 0.1 (idle 1.1x on top).
    let regen_mul = [1.0, 0.5, 0.5, 0.5, 0.1];
    for (i, (grade, id)) in ids.iter().enumerate() {
        let (hp, mp, cp) = env.step_gain(*id, 5.0);
        let mult = regen_mul[i];
        close(
            hp,
            5.0 * MYSTIC_L1_HP_PER_S * mult * 1.1,
            0.06,
            &format!("weight grade {grade} HP regen"),
        );
        close(
            mp,
            5.0 * MYSTIC_L1_MP_PER_S * mult * 1.1,
            0.06,
            &format!("weight grade {grade} MP regen"),
        );
        close(
            cp,
            5.0 * MYSTIC_L1_HP_PER_S * mult * 1.1,
            0.06,
            &format!("weight grade {grade} CP regen"),
        );
    }

    // Mid-leg run speed refresh on equipment change: equipping the C-grade
    // weapon at Expertise 0 applies the C4 grade penalty (runSpdMul 0.22) while
    // w1 is moving; the active movement leg must adopt the new speed.
    let spawn = env.world_data.default_spawn_for_class(10);
    let w1_id = ids[1].1;
    let c_weapon_id = env
        .store
        .lock()
        .unwrap()
        .character_by_id(w1_id)
        .unwrap()
        .items
        .iter()
        .find(|item| item.self_id == c_grade_weapon)
        .unwrap()
        .id;
    drain_packets(&mut clients[1], Duration::from_millis(80));
    send_move(
        &mut clients[1],
        spawn.loc_x + 8000,
        spawn.loc_y,
        spawn.loc_z,
        spawn.loc_x,
        spawn.loc_y,
        spawn.loc_z,
    );
    assert_eq!(
        recv_until_any_opcode(&mut clients[1], &[0x01, 0x25], Duration::from_millis(1000)),
        Some(0x01),
        "grade 1 may move"
    );
    assert!(
        env.wait_until(Duration::from_millis(800), |state| {
            state
                .hot_world
                .get_entity(w1_id as u32)
                .is_some_and(|snap| (snap.flags & FLAG_MOVING) != 0)
        }),
        "w1 movement must start"
    );
    let (w1_old_run, w1_old_move_speed) = {
        let state = env.server.runtime.state.lock().unwrap();
        let conn = *state.char_to_conn.get(&w1_id).unwrap();
        let actor = state.sessions[&conn].actor.as_ref().unwrap();
        let snap = state.hot_world.get_entity(w1_id as u32).unwrap();
        (actor.run_speed, snap.move_speed)
    };
    let mut equip_weapon = vec![0x14];
    equip_weapon.extend_from_slice(&(c_weapon_id as i32).to_le_bytes());
    equip_weapon.extend_from_slice(&0i32.to_le_bytes());
    clients[1].send_packet(equip_weapon);
    let w1_speed_updated = env.wait_until(Duration::from_millis(1000), |state| {
        let Some(conn) = state.char_to_conn.get(&w1_id).copied() else {
            return false;
        };
        let Some(actor) = state.sessions.get(&conn).and_then(|s| s.actor.as_ref()) else {
            return false;
        };
        let Some(snap) = state.hot_world.get_entity(w1_id as u32) else {
            return false;
        };
        actor.run_speed < w1_old_run && (snap.move_speed - actor.run_speed as f32).abs() <= 1.0
    });
    assert!(
        w1_speed_updated,
        "equipping a C-grade weapon mid-leg must update the movement leg speed (was {w1_old_move_speed})"
    );

    // Skill restriction: C4 v2.1 weight penalty does not block combat; grade 2
    // starts a cast (grade 4 checked right after its immobile move check).
    drain_packets(&mut clients[2], Duration::from_millis(80));
    send_skill_use(&mut clients[2], 1216);
    let control_reply = recv_until_any_opcode(&mut clients[2], &[0x48, 0x25], Duration::from_millis(1000));
    assert_eq!(
        control_reply,
        Some(0x48),
        "grade 2 Self Heal starts a cast (SkillStarted)"
    );

    // Movement restriction: grade 3 may still move (slowly); grade 4 is immobile.
    drain_packets(&mut clients[3], Duration::from_millis(80));
    send_move(
        &mut clients[3],
        spawn.loc_x + 500,
        spawn.loc_y,
        spawn.loc_z,
        spawn.loc_x,
        spawn.loc_y,
        spawn.loc_z,
    );
    let move_reply = recv_until_any_opcode(&mut clients[3], &[0x01, 0x25], Duration::from_millis(1000));
    assert_eq!(move_reply, Some(0x01), "grade 3 may still move");
    let w3_id = ids[3].1;
    assert!(
        env.wait_until(Duration::from_millis(500), |state| {
            state
                .hot_world
                .get_entity(w3_id as u32)
                .is_some_and(|snap| (snap.flags & FLAG_MOVING) != 0)
        }),
        "grade 3 movement must start"
    );
    // Mid-leg load change: trashing 15 of 55 lumps leaves 40 (40000 = 59.2%,
    // grade 1) while w3 is moving; the new full run speed must replace the
    // half-speed destination leg and EtcStatusUpdate reports grade 1.
    let (w3_slow_run, w3_slow_move_speed) = {
        let state = env.server.runtime.state.lock().unwrap();
        let conn = *state.char_to_conn.get(&w3_id).unwrap();
        let actor = state.sessions[&conn].actor.as_ref().unwrap();
        let snap = state.hot_world.get_entity(w3_id as u32).unwrap();
        (actor.run_speed, snap.move_speed)
    };
    assert!(
        (w3_slow_move_speed - w3_slow_run as f32).abs() <= 1.0,
        "grade 3 moving leg uses the half run speed"
    );
    let w3_package_id = env
        .store
        .lock()
        .unwrap()
        .character_by_id(w3_id)
        .unwrap()
        .items
        .iter()
        .find(|item| item.self_id == stackable_package)
        .unwrap()
        .id;
    let mut trash_w3 = vec![0x59];
    trash_w3.extend_from_slice(&(w3_package_id as i32).to_le_bytes());
    trash_w3.extend_from_slice(&15i32.to_le_bytes());
    drain_packets(&mut clients[3], Duration::from_millis(80));
    clients[3].send_packet(trash_w3);
    let w3_etc = recv_until_any_packet(&mut clients[3], &[0xf3], Duration::from_millis(1000))
        .expect("mid-leg load change must emit EtcStatusUpdate");
    assert_eq!(
        parse_etc_status(&w3_etc)[1],
        1,
        "dropping to 59.2% load reports weight grade 1"
    );
    let w3_speed_updated = env.wait_until(Duration::from_millis(1000), |state| {
        let Some(conn) = state.char_to_conn.get(&w3_id).copied() else {
            return false;
        };
        let Some(actor) = state.sessions.get(&conn).and_then(|s| s.actor.as_ref()) else {
            return false;
        };
        let Some(snap) = state.hot_world.get_entity(w3_id as u32) else {
            return false;
        };
        (snap.flags & FLAG_MOVING) != 0
            && actor.run_speed > w3_slow_run
            && (snap.move_speed - actor.run_speed as f32).abs() <= 1.0
    });
    assert!(
        w3_speed_updated,
        "grade 3 -> 1 mid-leg load change must restore full run speed"
    );

    drain_packets(&mut clients[4], Duration::from_millis(80));
    send_move(
        &mut clients[4],
        spawn.loc_x + 500,
        spawn.loc_y,
        spawn.loc_z,
        spawn.loc_x,
        spawn.loc_y,
        spawn.loc_z,
    );
    let blocked_reply = recv_until_any_opcode(&mut clients[4], &[0x01, 0x25], Duration::from_millis(1000));
    assert_eq!(
        blocked_reply,
        Some(0x25),
        "grade 4 immobile move must be rejected with ActionFailed"
    );
    let w4_id = ids[4].1;
    let moving4 = env
        .server
        .runtime
        .state
        .lock()
        .unwrap()
        .hot_world
        .get_entity(w4_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_MOVING) != 0);
    assert!(!moving4, "grade 4 must not enter FLAG_MOVING");
    // Grade 4 still accepts skill casts (C4 v2.1 weight penalty does not block combat).
    drain_packets(&mut clients[4], Duration::from_millis(80));
    send_skill_use(&mut clients[4], 1216);
    let g4_cast_reply =
        recv_until_any_opcode(&mut clients[4], &[0x48, 0x25], Duration::from_millis(1000));
    assert_eq!(
        g4_cast_reply,
        Some(0x48),
        "grade 4 skill starts a cast (C4 v2.1 weight penalty does not block combat)"
    );
    {
        let mut state = env.server.runtime.state.lock().unwrap();
        let w4_conn = *state.char_to_conn.get(&w4_id).unwrap();
        state.sessions.get_mut(&w4_conn).unwrap().combat.active_cast = None;
    }

    // Load change through TrashItem: dropping 33 of 68 stackable lumps lowers
    // load to 35*1000 = 35000 (51.8%) -> grade 1. The refresh must emit
    // EtcStatusUpdate(weightPenalty=1) and re-enable movement.
    let package_id = env
        .store
        .lock()
        .unwrap()
        .character_by_id(w4_id)
        .unwrap()
        .items
        .iter()
        .find(|item| item.self_id == stackable_package)
        .unwrap()
        .id;
    let mut trash = vec![0x59];
    trash.extend_from_slice(&(package_id as i32).to_le_bytes());
    trash.extend_from_slice(&33i32.to_le_bytes());
    drain_packets(&mut clients[4], Duration::from_millis(80));
    clients[4].send_packet(trash);
    let etc_after = recv_until_any_packet(&mut clients[4], &[0xf3], Duration::from_millis(1000))
        .expect("load change must emit EtcStatusUpdate");
    assert_eq!(
        parse_etc_status(&etc_after)[1],
        1,
        "dropping to 51.8% load reports weight grade 1"
    );
    drain_packets(&mut clients[4], Duration::from_millis(80));
    send_move(
        &mut clients[4],
        spawn.loc_x + 500,
        spawn.loc_y,
        spawn.loc_z,
        spawn.loc_x,
        spawn.loc_y,
        spawn.loc_z,
    );
    let after_trash_move =
        recv_until_any_opcode(&mut clients[4], &[0x01, 0x25], Duration::from_millis(1000));
    assert_eq!(
        after_trash_move,
        Some(0x01),
        "grade 1 may move after load drops"
    );

    // Pickup load change during a cast: w5 is grade 2 (78.7%) and starts Self
    // Heal; picking up 2 packages crosses 80% (grade 3), which must emit
    // EtcStatusUpdate(weightPenalty=3) without interrupting the in-flight cast.
    let (mut w5_client, w5_packets) = env.login_capture("headless_w5");
    let w5_etc = parse_etc_status(
        w5_packets
            .iter()
            .find(|pkt| pkt.first() == Some(&0xf3))
            .expect("w5 login EtcStatusUpdate"),
    );
    assert_eq!(w5_etc[1], 2, "w5 starts at 78.7% load (grade 2)");
    let w5_conn = env.conn_for(w5);
    drain_packets(&mut w5_client, Duration::from_millis(80));
    send_skill_use(&mut w5_client, 1216);
    assert_eq!(
        recv_until_any_opcode(&mut w5_client, &[0x48, 0x25], Duration::from_millis(1000)),
        Some(0x48),
        "grade 2 starts Self Heal"
    );
    {
        let state = env.server.runtime.state.lock().unwrap();
        assert!(
            state.sessions[&w5_conn].combat.active_cast.is_some(),
            "Self Heal cast must be in flight before pickup"
        );
    }
    {
        let mut state = env.server.runtime.state.lock().unwrap();
        let snap = state.hot_world.get_entity(w5 as u32).unwrap();
        let (ground_id, _evicted) = state.ground_items.spawn(
            stackable_package,
            "Elemental Stone Lump".to_string(),
            2,
            0,
            true,
            1000.0,
            snap.x as i32,
            snap.y as i32,
            snap.z as i32,
        );
        state.sessions.get_mut(&w5_conn).unwrap().pickup_approach = Some(ground_id);
    }
    let mut saw_cast_cancel = false;
    let mut w5_weight_grade = None;
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(2500) && !(saw_cast_cancel && w5_weight_grade.is_some()) {
        if let Some(pkt) = w5_client.try_recv_packet(Duration::from_millis(50)) {
            match pkt.first().copied() {
                Some(0x49) => saw_cast_cancel = true,
                Some(0xf3) => w5_weight_grade = Some(parse_etc_status(&pkt)[1]),
                _ => {}
            }
        }
    }
    assert!(
        !saw_cast_cancel,
        "C4 v2.1 weight penalty at 80% (grade 3) must not interrupt an in-flight cast"
    );
    assert_eq!(
        w5_weight_grade,
        Some(3),
        "pickup crossing 80% must report weight grade 3"
    );
    {
        let state = env.server.runtime.state.lock().unwrap();
        assert_eq!(
            state.sessions[&w5_conn].actor.as_ref().unwrap().weight_penalty,
            3
        );
    }
}

#[test]
fn clan_fields_populate_user_info_and_char_info_and_refresh_on_crest() {
    let env = StatsEnv::start("stats_clan_fields");
    let leader = env.seed_character(
        "headless_cl1",
        "ClanLeader",
        0,
        0,
        10,
        100.0,
        Vec::new(),
        Vec::new(),
    );
    let member = env.seed_character(
        "headless_cl2",
        "ClanMate",
        0,
        0,
        10,
        100.0,
        Vec::new(),
        Vec::new(),
    );
    let (clan_id, initial_crest) = {
        let mut store = env.store.lock().unwrap();
        let clan = store.create_clan("PacketClan", leader).unwrap();
        store.set_clan_level(clan.id, 3).unwrap();
        let crest = store
            .set_clan_crest(clan.id, b"DDS initial-crest")
            .unwrap()
            .expect("initial crest");
        store
            .set_clan_display_for_test(clan.id, 0x1000_0003, "AllyClan", 0x1000_0004, 0x1000_0005)
            .unwrap();
        assert!(store
            .assign_clan_members_batch(&[(member, clan.id)])
            .unwrap()
            .into_iter()
            .all(|ok| ok));
        assert!(store.set_character_clan_privileges(member, 8).unwrap());
        (clan.id, crest)
    };

    // Leader login: UserInfo carries clan/crest/ally/ally-crest/relation/privileges/large-crest.
    let (mut leader_client, leader_packets) = env.login_capture("headless_cl1");
    let leader_ui = leader_packets
        .iter()
        .rev()
        .find(|pkt| pkt.first() == Some(&0x04))
        .expect("leader UserInfo at login");
    let (l_clan, l_crest, l_ally, l_ally_crest, l_rel, l_priv, l_large) =
        parse_user_info_clan(leader_ui);
    assert_eq!(l_clan, clan_id as i32, "leader clan id");
    assert_eq!(l_crest, initial_crest, "leader crest id");
    assert_eq!(l_ally, 0x1000_0003, "leader ally id");
    assert_eq!(l_ally_crest, 0x1000_0004, "leader ally crest id");
    assert_eq!(l_rel, 0x40, "leader relation bit in UserInfo");
    assert_eq!(l_priv, 2047, "leader clan privileges");
    assert_eq!(l_large, 0x1000_0005, "leader large crest id");

    // Member login: same clan display fields, no leader relation bit, member privileges.
    let (mut member_client, member_packets) = env.login_capture("headless_cl2");
    let member_ui = member_packets
        .iter()
        .rev()
        .find(|pkt| pkt.first() == Some(&0x04))
        .expect("member UserInfo at login");
    let (m_clan, m_crest, m_ally, m_ally_crest, m_rel, m_priv, m_large) =
        parse_user_info_clan(member_ui);
    assert_eq!(m_clan, clan_id as i32, "member clan id");
    assert_eq!(m_crest, initial_crest, "member crest id");
    assert_eq!(m_ally, 0x1000_0003, "member ally id");
    assert_eq!(m_ally_crest, 0x1000_0004, "member ally crest id");
    assert_eq!(m_rel, 0, "plain member has no leader relation bit");
    assert_eq!(m_priv, 8, "member privileges");
    assert_eq!(m_large, 0x1000_0005, "member large crest id");

    // Viewer CharInfo (member's Appeared broadcast to the leader) carries crest/ally ids.
    drain_packets(&mut leader_client, Duration::from_millis(80));
    member_client.send_packet(vec![0x30]);
    let member_char_info =
        recv_char_info_for(&mut leader_client, member, Duration::from_millis(1500))
            .expect("leader receives member CharInfo");
    let (c_clan, c_crest, c_ally, c_ally_crest, c_large) = parse_char_info_clan(&member_char_info);
    assert_eq!(c_clan, clan_id as i32, "CharInfo clan id");
    assert_eq!(c_crest, initial_crest, "CharInfo crest id");
    assert_eq!(c_ally, 0x1000_0003, "CharInfo ally id");
    assert_eq!(c_ally_crest, 0x1000_0004, "CharInfo ally crest id");
    assert_eq!(c_large, 0x1000_0005, "CharInfo large crest id");

    // Upload a new crest: both online members must get refreshed UserInfo with the
    // new crest id (Pledge helpers + UserInfo refresh as in JS broadcastAppearance).
    let new_crest_data = b"DDS refreshed-crest".to_vec();
    let mut upload = vec![0x53];
    upload.extend_from_slice(&(new_crest_data.len() as i32).to_le_bytes());
    upload.extend_from_slice(&new_crest_data);
    drain_packets(&mut leader_client, Duration::from_millis(80));
    drain_packets(&mut member_client, Duration::from_millis(80));
    leader_client.send_packet(upload);
    let new_crest = {
        let start = Instant::now();
        loop {
            let id = env.store.lock().unwrap().clan_by_id(clan_id).unwrap().crest_id;
            if id != initial_crest {
                break id;
            }
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "crest upload not processed"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let leader_refreshed = recv_user_info_with_crest(&mut leader_client, new_crest, Duration::from_millis(1500))
        .expect("leader refreshed UserInfo carries new crest");
    assert_eq!(leader_refreshed.4, 0x40, "leader relation stays 0x40");
    assert_eq!(leader_refreshed.5, 2047, "leader privileges stay 2047");
    let member_refreshed = recv_user_info_with_crest(&mut member_client, new_crest, Duration::from_millis(1500))
        .expect("member refreshed UserInfo carries new crest");
    assert_eq!(member_refreshed.4, 0, "member relation stays 0");
    assert_eq!(member_refreshed.5, 8, "member privileges stay 8");

    // Refresh viewer CharInfo via walk/run toggle pair (unsolicited 0x30 is ignored).
    drain_packets(&mut leader_client, Duration::from_millis(80));
    let mut toggle = vec![0x45];
    toggle.extend_from_slice(&1i32.to_le_bytes());
    toggle.extend_from_slice(&0i32.to_le_bytes());
    toggle.push(0);
    member_client.send_packet(toggle.clone());
    let _ = recv_char_info_for(&mut leader_client, member, Duration::from_millis(1500));
    member_client.send_packet(toggle);
    let refreshed_char_info =
        recv_char_info_for(&mut leader_client, member, Duration::from_millis(1500))
            .expect("leader receives refreshed member CharInfo");
    let (_, c_crest2, _, _, _) = parse_char_info_clan(&refreshed_char_info);
    assert_eq!(c_crest2, new_crest, "refreshed CharInfo crest id");
}

#[test]
fn siege_relation_bits_in_user_info_and_relation_changed() {
    let env = StatsEnv::start("stats_siege_relation");
    // Gludio battlefield bounds: x [-22400, -13200], y [103800, 117800],
    // z [-4700, -900]. Inside cluster near the east edge; the outside member is
    // 1100 units east (x -12900) so they stay in AoI but outside the battlefield.
    let att_leader = env.seed_character(
        "headless_sa",
        "SiegeAtkLead",
        0,
        0,
        10,
        100.0,
        Vec::new(),
        Vec::new(),
    );
    let att_member = env.seed_character(
        "headless_sb",
        "SiegeAtkMate",
        0,
        0,
        10,
        100.0,
        Vec::new(),
        Vec::new(),
    );
    let def_leader = env.seed_character(
        "headless_sd",
        "SiegeDefLead",
        0,
        0,
        10,
        100.0,
        Vec::new(),
        Vec::new(),
    );
    let def_member = env.seed_character(
        "headless_se",
        "SiegeDefMate",
        0,
        0,
        10,
        100.0,
        Vec::new(),
        Vec::new(),
    );
    let spectator = env.seed_character(
        "headless_sf",
        "SiegeWatcher",
        0,
        0,
        10,
        100.0,
        Vec::new(),
        Vec::new(),
    );
    let outside_att = env.seed_character(
        "headless_sg",
        "SiegeOutMate",
        0,
        0,
        10,
        100.0,
        Vec::new(),
        Vec::new(),
    );
    env.move_character_to(att_leader, -14000, 110000, -3000);
    env.move_character_to(att_member, -14010, 110000, -3000);
    env.move_character_to(def_leader, -14020, 110000, -3000);
    env.move_character_to(def_member, -14030, 110000, -3000);
    env.move_character_to(spectator, -14040, 110000, -3000);
    env.move_character_to(outside_att, -12900, 110000, -3000);
    let (att_clan, def_clan) = {
        let mut store = env.store.lock().unwrap();
        let att = store.create_clan("SiegeAtk", att_leader).unwrap();
        let def = store.create_clan("SiegeDef", def_leader).unwrap();
        assert!(store
            .assign_clan_members_batch(&[(att_member, att.id), (outside_att, att.id)])
            .unwrap()
            .into_iter()
            .all(|ok| ok));
        assert!(store
            .assign_clan_members_batch(&[(def_member, def.id)])
            .unwrap()
            .into_iter()
            .all(|ok| ok));
        (att.id, def.id)
    };
    assert!(
        env.wait_until(Duration::from_millis(1500), |state| {
            !state.sim.sieges.is_empty()
        }),
        "base siege state must initialize the castle states on its first tick"
    );
    // Active Gludio siege: defender clan owns the castle, attacker clan is
    // registered; spectator is clanless.
    {
        let mut state = env.server.runtime.state.lock().unwrap();
        let castle = state
            .sim
            .sieges
            .iter_mut()
            .find(|castle| castle.id == 1)
            .expect("Gludio CastleState");
        castle.active = true;
        castle.owner_clan_id = Some(def_clan);
        castle.attacker_clan_id = Some(att_clan);
        castle.registrations = vec![
            (att_clan, "attacker".to_string()),
            (def_clan, "defender".to_string()),
        ];
    }

    let (mut att_leader_c, att_leader_pkts) = env.login_capture("headless_sa");
    let (mut att_member_c, att_member_pkts) = env.login_capture("headless_sb");
    let (mut def_leader_c, def_leader_pkts) = env.login_capture("headless_sd");
    let (mut def_member_c, def_member_pkts) = env.login_capture("headless_se");
    let (mut spectator_c, spectator_pkts) = env.login_capture("headless_sf");
    let (mut outside_c, outside_pkts) = env.login_capture("headless_sg");

    let login_relation = |packets: &[Vec<u8>]| -> i32 {
        let ui = packets
            .iter()
            .rev()
            .find(|pkt| pkt.first() == Some(&0x04))
            .expect("login UserInfo");
        parse_user_info_clan(ui).4
    };
    assert_eq!(
        login_relation(&att_leader_pkts),
        0x40 | 0x200 | 0x400,
        "attacker leader inside battlefield: 0x600 siege + 0x40 leader"
    );
    assert_eq!(
        login_relation(&att_member_pkts),
        0x200 | 0x400,
        "attacker member inside battlefield: 0x600"
    );
    assert_eq!(
        login_relation(&def_leader_pkts),
        0x40 | 0x200,
        "defender/owner leader inside battlefield: 0x200 + 0x40 leader"
    );
    assert_eq!(
        login_relation(&def_member_pkts),
        0x200,
        "defender member inside battlefield: 0x200"
    );
    assert_eq!(
        login_relation(&spectator_pkts),
        0,
        "clanless spectator inside battlefield has no siege relation"
    );
    assert_eq!(
        login_relation(&outside_pkts),
        0,
        "registered attacker outside the battlefield has no siege relation"
    );

    // Inactive siege: all siege bits drop, only the leader 0x40 remains.
    {
        let mut state = env.server.runtime.state.lock().unwrap();
        let castle = state
            .sim
            .sieges
            .iter_mut()
            .find(|castle| castle.id == 1)
            .unwrap();
        castle.active = false;
    }
    let appeared_relation = |client: &mut RawClient| -> i32 {
        drain_packets(client, Duration::from_millis(80));
        let mut toggle = vec![0x45];
        toggle.extend_from_slice(&1i32.to_le_bytes());
        toggle.extend_from_slice(&0i32.to_le_bytes());
        toggle.push(0);
        client.send_packet(toggle.clone());
        let _ = recv_until_any_packet(client, &[0x04], Duration::from_millis(1200))
            .expect("first walk/run toggle must emit UserInfo");
        client.send_packet(toggle);
        let ui = recv_until_any_packet(client, &[0x04], Duration::from_millis(1200))
            .expect("second walk/run toggle must emit UserInfo");
        parse_user_info_clan(&ui).4
    };
    assert_eq!(appeared_relation(&mut att_leader_c), 0x40, "inactive siege: attacker leader keeps only 0x40");
    assert_eq!(appeared_relation(&mut att_member_c), 0, "inactive siege: attacker member has no relation");
    assert_eq!(appeared_relation(&mut def_leader_c), 0x40, "inactive siege: defender leader keeps only 0x40");
    assert_eq!(appeared_relation(&mut def_member_c), 0, "inactive siege: defender member has no relation");
    assert_eq!(appeared_relation(&mut spectator_c), 0, "inactive siege: spectator has no relation");
    assert_eq!(appeared_relation(&mut outside_c), 0, "inactive siege: outside attacker has no relation");

    // Re-activate the siege and verify viewer-dependent RelationChanged bits.
    {
        let mut state = env.server.runtime.state.lock().unwrap();
        let castle = state
            .sim
            .sieges
            .iter_mut()
            .find(|castle| castle.id == 1)
            .unwrap();
        castle.active = true;
    }
    // Inactive first (single packet check): leader-only clan bits.
    {
        let mut state = env.server.runtime.state.lock().unwrap();
        state
            .sim
            .sieges
            .iter_mut()
            .find(|castle| castle.id == 1)
            .unwrap()
            .active = false;
    }
    assert_eq!(
        select_target_relation(&mut att_leader_c, def_leader),
        (0xC0, 0),
        "inactive siege: defender leader relation is clan 0xC0 only"
    );
    {
        let mut state = env.server.runtime.state.lock().unwrap();
        state
            .sim
            .sieges
            .iter_mut()
            .find(|castle| castle.id == 1)
            .unwrap()
            .active = true;
    }
    assert_eq!(
        select_target_relation(&mut att_leader_c, def_leader),
        (0xC0 | 0x200 | 0x1000, 1),
        "attacker viewer -> defender leader: clan 0xC0 + defender 0x200 + enemy 0x1000, auto-attackable"
    );
    assert_eq!(
        select_target_relation(&mut def_leader_c, att_member),
        (0x40 | 0x200 | 0x400 | 0x1000, 1),
        "defender viewer -> attacker member: clan 0x40 + attacker 0x600 + enemy 0x1000, auto-attackable"
    );
    assert_eq!(
        select_target_relation(&mut att_leader_c, att_member),
        (0x40 | 0x200 | 0x400 | 0x800, 0),
        "attacker viewer -> attacker clanmate: clan 0x40 + attacker 0x600 + ally 0x800"
    );
    assert_eq!(
        select_target_relation(&mut def_leader_c, def_member),
        (0x40 | 0x200 | 0x800, 0),
        "defender viewer -> defender clanmate: clan 0x40 + defender 0x200 + ally 0x800"
    );
    assert_eq!(
        select_target_relation(&mut att_leader_c, spectator),
        (0, 0),
        "attacker viewer -> clanless spectator: no relation bits"
    );
    assert_eq!(
        select_target_relation(&mut att_leader_c, outside_att),
        (0x40, 0),
        "attacker viewer -> attacker outside battlefield: clan 0x40 only"
    );
    assert_eq!(
        select_target_relation(&mut spectator_c, att_member),
        (0x40 | 0x200 | 0x400, 0),
        "spectator viewer -> attacker member: actor 0x600 without viewer ally/enemy bits"
    );
    assert_eq!(
        select_target_relation(&mut def_leader_c, outside_att),
        (0x40, 0),
        "defender viewer -> attacker outside battlefield: clan 0x40 only"
    );
}
