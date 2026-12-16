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
    for value in [dst_x, dst_y, dst_z, src_x, src_y, src_z] {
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
    // Heavy Sword (5285, mass 1520): 22/23/31/36 swords -> 49.5%, 51.7%,
    // 69.7%, 80.9% -> C4 weight grades 0..3. Grade 4 uses a stackable 750-mass
    // package (5140): 91 packages = 68250 (100.9%), and trashing 45 leaves 46 =
    // 34500 (51.0%, grade 1) for the load-change refresh check.
    let heavy_sword = 5285u32;
    let stackable_package = 5140u32;
    let amounts = [(0, 22i64), (1, 23), (2, 31), (3, 36), (4, 91)];
    let mut ids = Vec::new();
    for (grade, amount) in amounts {
        let (item_id, amount, slot) = if grade == 4 {
            (stackable_package, amount, 0)
        } else {
            (heavy_sword, amount, 14)
        };
        let id = env.seed_character(
            &format!("headless_w{grade}"),
            &format!("WeightHero{grade}"),
            10,
            0,
            1,
            40.0,
            vec![env.make_item(item_id, amount, false, slot)],
            vec![NewSkillSpec {
                self_id: 1216,
                name: "Self Heal".to_string(),
                passive: false,
                level: 1,
            }],
        );
        ids.push((grade, id));
    }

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

    // Run speed: grade 0/1 full speed; grade 2+ gets runSpdMul 0.5; grade 4
    // keeps the 0.5 UserInfo stat multiplier while immobile blocks movement.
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
    assert_eq!(run_speeds[2], run_speeds[4], "grade 4 keeps the half speed stat");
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

    // Regen multipliers by grade: 1.0, 0.5, 0.5, 0.1, 0.1 (idle 1.1x on top).
    let regen_mul = [1.0, 0.5, 0.5, 0.1, 0.1];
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

    // Skill restriction: grade 2 may cast (positive control); grade 3/4 are
    // physical/magic muted by Weight Penalty 4270.
    drain_packets(&mut clients[2], Duration::from_millis(80));
    send_skill_use(&mut clients[2], 1216);
    let control_reply = recv_until_any_opcode(&mut clients[2], &[0x48, 0x25], Duration::from_millis(1000));
    assert_eq!(
        control_reply,
        Some(0x48),
        "grade 2 Self Heal starts a cast (SkillStarted)"
    );
    for i in [3usize, 4] {
        drain_packets(&mut clients[i], Duration::from_millis(80));
        send_skill_use(&mut clients[i], 1216);
        let reply = recv_until_any_opcode(&mut clients[i], &[0x48, 0x25], Duration::from_millis(1000));
        assert_eq!(
            reply,
            Some(0x25),
            "grade {i} skill must be rejected with ActionFailed"
        );
    }

    // Movement restriction: grade 3 may still move (slowly); grade 4 is immobile.
    let spawn = env.world_data.default_spawn_for_class(10);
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

    // Load change through TrashItem: dropping 45 of 91 stackable packages lowers
    // load to 46*750 = 34500 (51.0%) -> grade 1. The refresh must emit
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
    trash.extend_from_slice(&45i32.to_le_bytes());
    drain_packets(&mut clients[4], Duration::from_millis(80));
    clients[4].send_packet(trash);
    let etc_after = recv_until_any_packet(&mut clients[4], &[0xf3], Duration::from_millis(1000))
        .expect("load change must emit EtcStatusUpdate");
    assert_eq!(
        parse_etc_status(&etc_after)[1],
        1,
        "dropping to 51.7% load reports weight grade 1"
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

    // Viewer CharInfo refreshes to the new crest as well.
    drain_packets(&mut leader_client, Duration::from_millis(80));
    member_client.send_packet(vec![0x30]);
    let refreshed_char_info =
        recv_char_info_for(&mut leader_client, member, Duration::from_millis(1500))
            .expect("leader receives refreshed member CharInfo");
    let (_, c_crest2, _, _, _) = parse_char_info_clan(&refreshed_char_info);
    assert_eq!(c_crest2, new_crest, "refreshed CharInfo crest id");
}
