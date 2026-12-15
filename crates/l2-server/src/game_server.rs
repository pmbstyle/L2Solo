#![forbid(unsafe_code)]
//! Pure-safe Lineage 2 Chronicle 4 GameServer over `l2-net-tokio`, `l2-c4-protocol`,
//! `l2-hot-world-core`, `l2-spatial-core`, `l2-sim-clock`, and `WorldStore`.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use l2_c4_protocol::economy_responses::{encode_items_list, ITEM_LIST_F64_STRIDE};
use l2_c4_protocol::entity_responses::{
    encode_char_info, encode_char_select_info, encode_char_selected, encode_user_info,
    CHAR_INFO_F64S_LEN, CHAR_INFO_INTS_LEN, CHAR_SELECT_F64_STRIDE, CHAR_SELECT_INT_STRIDE,
    CHAR_SELECTED_INTS_LEN, USER_INFO_F64S_LEN, USER_INFO_INTS_LEN,
};
use l2_c4_protocol::game_requests::{decode_game_request, GameRequest, RequestDecodeError};
use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_char_create_fail, encode_char_create_success, encode_char_templates,
    encode_cipher_init, encode_delete_ob, encode_dest_deselected, encode_dest_selected,
    encode_logout_success, encode_move_to_location, encode_restart, encode_speak,
    encode_status_update, encode_stop_move, encode_validate_location,
};
use l2_c4_protocol::social_responses::{encode_relation_changed, encode_skills_list};
use l2_c4_protocol::{frame_packet, unframe_body, C4XorCipher};
use l2_hot_world_core::{
    EntitySpec, HotWorldEngine, MultiRateClock, BASE_DT_SEC, BASE_HZ, DEFAULT_SPATIAL_CELL_SIZE,
    FLAG_ALIVE, FLAG_REAL_PLAYER,
};
use l2_net_tokio::{NetEvent, TcpServerHandle};
use l2_sim_clock::{SimClock, WallClock};
use l2_spatial_core::SpatialGrid2D;

use crate::auth_server::SessionAdmissionBook;
use crate::data_loader::LoadedWorldData;
use crate::persistence::{CharacterRecord, CreateCharError, NewCharacterSpec, NewItemSpec, WorldStore};
use crate::rsa_raw::is_valid_account_name;

const DEFAULT_PROTOCOL: i32 = 656;
const DEFAULT_AOI_RADIUS: f64 = 3200.0;
const MAX_WORLD_BOUND: i32 = 1_000_000;
const VALIDATE_TOLERANCE_SQ: f64 = 512.0 * 512.0;
const DURABLE_MOVE_STEP_SQ: f64 = 16.0 * 16.0;
const MAX_SPEAK_CHARS: usize = 256;
const MAX_CHAR_NAME_LEN: usize = 16;
const PAPERDOLL_SLOTS: usize = 17;
const INVENTORY_LIMIT_DEFAULT: i32 = 80;
const MAX_GAME_CONNECTIONS: usize = 4096;

const CHAT_ALL: i32 = 0;
const CHAT_SHOUT: i32 = 1;
const CHAT_TELL: i32 = 2;
const CHAT_TRADE: i32 = 8;

const CHAR_CREATE_FAIL_GENERAL: i32 = 0;
const CHAR_CREATE_FAIL_TOO_MANY: i32 = 1;
const CHAR_CREATE_FAIL_NAME_EXISTS: i32 = 2;
const CHAR_CREATE_FAIL_LEN_16: i32 = 3;
const CHAR_CREATE_FAIL_BAD_NAME: i32 = 4;

/// Configuration options for [`GameServer`].
#[derive(Clone, Debug)]
pub struct GameServerOptions {
    pub hostname: String,
    pub port: u16,
    pub protocol: i32,
    pub xor_key: [u8; 8],
    pub auto_create: bool,
    pub allow_direct_zero_auth: bool,
    pub tick_hz: u32,
    pub aoi_radius: f64,
    pub checkpoint_interval_ms: u64,
}

impl Default for GameServerOptions {
    fn default() -> Self {
        Self {
            hostname: "127.0.0.1".to_string(),
            port: 7777,
            protocol: DEFAULT_PROTOCOL,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: false,
            tick_hz: BASE_HZ,
            aoi_radius: DEFAULT_AOI_RADIUS,
            checkpoint_interval_ms: 5000,
        }
    }
}

/// Snapshot of runtime counters reported by [`GameServer::stats`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GameServerStats {
    pub tick_count: u64,
    pub online_players: usize,
    pub connections: usize,
    pub hot_entities: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConnPhase {
    AwaitingProtocol,
    AwaitingAuth,
    Lobby,
    InWorld,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PaperdollSlot {
    id: i32,
    self_id: i32,
    enchant: i16,
}

#[derive(Clone, Debug)]
struct PlayerActorView {
    char_id: i64,
    name: String,
    title: String,
    class_id: i32,
    race: i32,
    sex: i32,
    level: i32,
    karma: i32,
    hair: i32,
    hair_color: i32,
    face: i32,
    head: i32,
    run_speed: i32,
    walk_speed: i32,
    swim_speed: i32,
    cast_spd: i32,
    atk_spd: i32,
    radius: f64,
    size: f64,
    paperdoll: [PaperdollSlot; PAPERDOLL_SLOTS],
}

struct ConnSession {
    phase: ConnPhase,
    username: Option<String>,
    selected_char_id: Option<i64>,
    target_id: Option<i32>,
    cipher: C4XorCipher,
    known_actors: HashSet<i64>,
    actor: Option<PlayerActorView>,
}

impl ConnSession {
    fn new(xor_key: [u8; 8]) -> Self {
        Self {
            phase: ConnPhase::AwaitingProtocol,
            username: None,
            selected_char_id: None,
            target_id: None,
            cipher: C4XorCipher::new(xor_key),
            known_actors: HashSet::new(),
            actor: None,
        }
    }

    fn frame_outbound(&mut self, payload: &[u8]) -> Option<Vec<u8>> {
        if self.cipher.is_enabled() {
            let mut encrypted = payload.to_vec();
            self.cipher.encrypt_in_place(&mut encrypted);
            frame_packet(&encrypted)
        } else {
            frame_packet(payload)
        }
    }
}

enum OutboundCmd {
    Send(u64, Vec<u8>),
    End(u64, Option<Vec<u8>>),
    Close(u64),
}

struct WorldState {
    sessions: HashMap<u64, ConnSession>,
    char_to_conn: HashMap<i64, u64>,
    hot_world: HotWorldEngine,
    aoi_grid: SpatialGrid2D,
    clock: MultiRateClock,
    wall_clock: WallClock,
    tick_count: u64,
    last_committed_pos: HashMap<i64, (i32, i32, i32)>,
    last_checkpoint_ms: u64,
    closing: bool,
}

struct GameRuntime {
    opts: GameServerOptions,
    world_data: Arc<LoadedWorldData>,
    store: Arc<Mutex<WorldStore>>,
    admissions: SessionAdmissionBook,
    state: Mutex<WorldState>,
    tcp: Mutex<Option<TcpServerHandle>>,
    tick_stop: (Mutex<bool>, Condvar),
}

fn f64_to_i32(val: f64) -> i32 {
    if !val.is_finite() {
        return 0;
    }
    val.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

fn bounded_i64_to_i32(val: i64) -> i32 {
    val.clamp(0, i64::from(i32::MAX)) as i32
}

fn coords_within_world_bounds(x: i32, y: i32, z: i32) -> bool {
    (-MAX_WORLD_BOUND..=MAX_WORLD_BOUND).contains(&x)
        && (-MAX_WORLD_BOUND..=MAX_WORLD_BOUND).contains(&y)
        && (-MAX_WORLD_BOUND..=MAX_WORLD_BOUND).contains(&z)
}

fn compute_l2_heading(dx: f64, dy: f64, fallback: i32) -> i32 {
    if dx == 0.0 && dy == 0.0 {
        return fallback;
    }
    let radians = dy.atan2(dx);
    let raw = (radians * 32768.0 / std::f64::consts::PI).round() as i32;
    raw & 0xFFFF
}

fn is_valid_char_create_appearance(race: i32, sex: i32, class_id: i32, hair: i32, hair_color: i32, face: i32) -> bool {
    if !LoadedWorldData::is_starting_class(class_id, race) {
        return false;
    }
    if sex != 0 && sex != 1 {
        return false;
    }
    let max_hair = if sex == 0 { 4 } else { 6 };
    (0..=max_hair).contains(&hair) && (0..=3).contains(&hair_color) && (0..=2).contains(&face)
}

fn build_paperdoll(items: &[crate::persistence::ItemRecord]) -> [PaperdollSlot; PAPERDOLL_SLOTS] {
    let mut paperdoll = [PaperdollSlot::default(); PAPERDOLL_SLOTS];
    let mut best_id = [i64::MIN; PAPERDOLL_SLOTS];

    for item in items {
        if !item.equipped {
            continue;
        }
        let Ok(slot) = usize::try_from(item.slot) else {
            continue;
        };
        if slot >= PAPERDOLL_SLOTS {
            continue;
        }
        if item.id > best_id[slot] {
            best_id[slot] = item.id;
            paperdoll[slot] = PaperdollSlot {
                id: item.id as i32,
                self_id: item.self_id as i32,
                enchant: item.enchant,
            };
        }
    }

    // Slot 14 is two-handed weapon; suppress left-hand shield slot 8 if both are marked equipped.
    if paperdoll[14].id != 0 && paperdoll[8].id != 0 {
        paperdoll[8] = PaperdollSlot::default();
    }
    // Slot 15 is full-body armor; mirror onto chest slot 10 for wire display.
    if paperdoll[15].id != 0 {
        paperdoll[10] = paperdoll[15];
    }

    paperdoll
}

fn weapon_enchant_effect(paperdoll: &[PaperdollSlot; PAPERDOLL_SLOTS]) -> i32 {
    let slot = if paperdoll[7].id != 0 {
        paperdoll[7]
    } else {
        paperdoll[14]
    };
    if slot.id != 0 && slot.enchant >= 4 {
        i32::from(slot.enchant.min(127))
    } else {
        0
    }
}

fn build_char_select_packet(username: &str, store: &WorldStore) -> Vec<u8> {
    let chars = store.characters_for_account(username);
    let mut names = Vec::with_capacity(chars.len());
    let mut usernames = Vec::with_capacity(chars.len());
    let mut ints = vec![0i32; chars.len() * CHAR_SELECT_INT_STRIDE];
    let mut f64s = vec![0.0f64; chars.len() * CHAR_SELECT_F64_STRIDE];

    for (idx, ch) in chars.iter().enumerate() {
        names.push(ch.name.as_str());
        usernames.push(ch.username.as_str());

        let bi = idx * CHAR_SELECT_INT_STRIDE;
        let bf = idx * CHAR_SELECT_F64_STRIDE;
        let paperdoll = build_paperdoll(&ch.items);
        let weapon_id = if paperdoll[7].id != 0 {
            paperdoll[7].id
        } else {
            paperdoll[14].id
        };
        let weapon_self_id = if paperdoll[7].self_id != 0 {
            paperdoll[7].self_id
        } else {
            paperdoll[14].self_id
        };

        ints[bi] = ch.id as i32;
        ints[bi + 1] = ch.sex;
        ints[bi + 2] = ch.race;
        ints[bi + 3] = ch.class_id;
        ints[bi + 4] = ch.loc_x;
        ints[bi + 5] = ch.loc_y;
        ints[bi + 6] = ch.loc_z;
        ints[bi + 7] = bounded_i64_to_i32(ch.sp);
        ints[bi + 8] = bounded_i64_to_i32(ch.exp);
        ints[bi + 9] = ch.level;
        ints[bi + 10] = ch.karma;

        for s in 0..14 {
            ints[bi + 11 + s] = paperdoll[s].id;
            ints[bi + 27 + s] = paperdoll[s].self_id;
        }
        ints[bi + 25] = weapon_id;
        ints[bi + 26] = paperdoll[16].id;
        ints[bi + 41] = weapon_self_id;
        ints[bi + 42] = paperdoll[16].self_id;
        ints[bi + 43] = ch.hair;
        ints[bi + 44] = ch.hair_color;
        ints[bi + 45] = ch.face;
        ints[bi + 46] = weapon_enchant_effect(&paperdoll);

        f64s[bf] = ch.hp;
        f64s[bf + 1] = ch.mp;
        f64s[bf + 2] = ch.max_hp;
        f64s[bf + 3] = ch.max_mp;
    }

    encode_char_select_info(&names, &usernames, &ints, &f64s)
}

fn build_char_selected_packet(
    ch: &CharacterRecord,
    world_data: &LoadedWorldData,
    wall_ms: u64,
) -> Vec<u8> {
    let tmpl = world_data
        .static_world
        .get_class_template(ch.class_id as u32)
        .or_else(|| world_data.static_world.get_class_template(0));

    let (base_int, base_str, base_con, base_men, base_dex, base_wit) = tmpl
        .map(|t| {
            (
                f64_to_i32(t.base_int),
                f64_to_i32(t.base_str),
                f64_to_i32(t.base_con),
                f64_to_i32(t.base_men),
                f64_to_i32(t.base_dex),
                f64_to_i32(t.base_wit),
            )
        })
        .unwrap_or((21, 40, 43, 25, 30, 11));

    let game_minute = ((wall_ms / 10_000) % 1440) as i32;
    let mut ints = [0i32; CHAR_SELECTED_INTS_LEN];
    ints[0] = ch.id as i32;
    ints[1] = 0; // clan_id
    ints[2] = ch.sex;
    ints[3] = ch.race;
    ints[4] = ch.class_id;
    ints[5] = 1; // is_active
    ints[6] = ch.loc_x;
    ints[7] = ch.loc_y;
    ints[8] = ch.loc_z;
    ints[9] = bounded_i64_to_i32(ch.sp);
    ints[10] = bounded_i64_to_i32(ch.exp);
    ints[11] = ch.level;
    ints[12] = ch.karma;
    ints[13] = ch.pk;
    ints[14] = base_int;
    ints[15] = base_str;
    ints[16] = base_con;
    ints[17] = base_men;
    ints[18] = base_dex;
    ints[19] = base_wit;
    ints[20] = game_minute;

    encode_char_selected(&ints, ch.hp, ch.mp, &ch.name, &ch.title)
}

fn build_user_info_and_view(
    ch: &CharacterRecord,
    world_data: &LoadedWorldData,
) -> (Vec<u8>, PlayerActorView) {
    let class_u32 = ch.class_id as u32;
    let tmpl = world_data
        .static_world
        .get_class_template(class_u32)
        .or_else(|| world_data.static_world.get_class_template(0));
    let motion = world_data
        .class_motion
        .get(&class_u32)
        .or_else(|| world_data.class_motion.get(&0));

    let paperdoll = build_paperdoll(&ch.items);
    let weapon_id = if paperdoll[7].id != 0 {
        paperdoll[7].id
    } else {
        paperdoll[14].id
    };
    let weapon_self_id = if paperdoll[7].self_id != 0 {
        paperdoll[7].self_id
    } else {
        paperdoll[14].self_id
    };

    let (base_str, base_dex, base_con, base_int, base_wit, base_men) = tmpl
        .map(|t| {
            (
                f64_to_i32(t.base_str),
                f64_to_i32(t.base_dex),
                f64_to_i32(t.base_con),
                f64_to_i32(t.base_int),
                f64_to_i32(t.base_wit),
                f64_to_i32(t.base_men),
            )
        })
        .unwrap_or((40, 30, 43, 21, 11, 25));

    let mut p_atk = tmpl.map(|t| t.p_atk).unwrap_or(4.0);
    let mut m_atk = tmpl.map(|t| t.m_atk).unwrap_or(6.0);
    let mut p_def = tmpl.map(|t| t.p_def).unwrap_or(80.0);
    let mut m_def = tmpl.map(|t| t.m_def).unwrap_or(41.0);
    let mut crit = tmpl.map(|t| t.crit).unwrap_or(40.0);
    let mut atk_spd = tmpl.map(|t| t.atk_spd).unwrap_or(300.0);
    let cast_spd = tmpl.map(|t| t.cast_spd).unwrap_or(333.0);

    let mut total_load = 0.0f64;
    for item in &ch.items {
        if let Some(wire) = world_data.item_wire.get(&item.self_id) {
            if item.amount > 0 && wire.mass.is_finite() && wire.mass > 0.0 {
                total_load += (item.amount as f64) * wire.mass;
            }
        }
        if item.equipped {
            if let Some(it) = world_data.static_world.get_item(item.self_id) {
                p_atk += it.p_atk;
                m_atk += it.m_atk;
                p_def += it.p_def;
                m_def += it.m_def;
                if item.slot == 7 || item.slot == 14 {
                    if it.crit > 0.0 {
                        crit = it.crit;
                    }
                    if it.atk_spd > 0.0 {
                        atk_spd = it.atk_spd;
                    }
                }
            }
        }
    }

    let run_speed = motion.map(|m| m.run_speed).unwrap_or(115).max(1);
    let walk_speed = motion.map(|m| m.walk_speed).unwrap_or(80).max(1);
    let swim_speed = motion.map(|m| m.swim_speed).unwrap_or(50).max(1);
    let max_load = motion.map(|m| m.max_load).unwrap_or(69000.0);
    let radius = motion.map(|m| m.radius).unwrap_or(9.0);
    let size = motion.map(|m| m.size).unwrap_or(23.0);
    let is_crafter = i32::from(motion.map(|m| m.is_crafter).unwrap_or(false));

    let cast_spd_i32 = f64_to_i32(cast_spd);
    let atk_spd_i32 = f64_to_i32(atk_spd);

    let mut ints = [0i32; USER_INFO_INTS_LEN];
    ints[0] = ch.loc_x;
    ints[1] = ch.loc_y;
    ints[2] = ch.loc_z;
    ints[3] = 0; // boat_id
    ints[4] = ch.id as i32;
    ints[5] = ch.race;
    ints[6] = ch.sex;
    ints[7] = ch.class_id;
    ints[8] = ch.level;
    ints[9] = bounded_i64_to_i32(ch.exp);
    ints[10] = base_str;
    ints[11] = base_dex;
    ints[12] = base_con;
    ints[13] = base_int;
    ints[14] = base_wit;
    ints[15] = base_men;
    ints[16] = f64_to_i32(ch.max_hp);
    ints[17] = f64_to_i32(ch.hp);
    ints[18] = f64_to_i32(ch.max_mp);
    ints[19] = f64_to_i32(ch.mp);
    ints[20] = bounded_i64_to_i32(ch.sp);

    for s in 0..14 {
        ints[21 + s] = if s == 7 { weapon_id } else { paperdoll[s].id };
        ints[37 + s] = if s == 7 {
            weapon_self_id
        } else {
            paperdoll[s].self_id
        };
    }
    ints[35] = weapon_id;
    ints[36] = paperdoll[16].id;
    ints[51] = weapon_self_id;
    ints[52] = paperdoll[16].self_id;

    ints[53] = f64_to_i32(p_atk);
    ints[54] = atk_spd_i32;
    ints[55] = f64_to_i32(p_def);
    ints[56] = base_dex + ch.level;
    ints[57] = base_dex + ch.level;
    ints[58] = f64_to_i32(crit);
    ints[59] = f64_to_i32(m_atk);
    ints[60] = cast_spd_i32;
    ints[61] = f64_to_i32(m_def);
    ints[62] = 0; // pvp_flag
    ints[63] = ch.karma;
    ints[64] = run_speed;
    ints[65] = walk_speed;
    ints[66] = swim_speed;
    ints[67] = swim_speed;
    ints[68] = ch.hair;
    ints[69] = ch.hair_color;
    ints[70] = ch.face;
    ints[71] = 0; // is_gm
    ints[72..77].fill(0); // clan/ally/relation
    ints[77] = 0; // mount_type
    ints[78] = 0; // private_store_type
    ints[79] = is_crafter;
    ints[80] = ch.pk;
    ints[81] = ch.pvp;
    ints[82..87].fill(0);
    ints[87] = INVENTORY_LIMIT_DEFAULT;
    ints[88] = f64_to_i32(ch.max_cp);
    ints[89] = f64_to_i32(ch.cp);
    ints[90] = weapon_enchant_effect(&paperdoll);
    ints[91] = 0;

    let f64s: [f64; USER_INFO_F64S_LEN] = [total_load, max_load, 1.0, 1.0, radius, size];
    let packet = encode_user_info(&ints, &f64s, &ch.name, &ch.title, &[]);

    let view = PlayerActorView {
        char_id: ch.id,
        name: ch.name.clone(),
        title: ch.title.clone(),
        class_id: ch.class_id,
        race: ch.race,
        sex: ch.sex,
        level: ch.level,
        karma: ch.karma,
        hair: ch.hair,
        hair_color: ch.hair_color,
        face: ch.face,
        head: ch.head,
        run_speed,
        walk_speed,
        swim_speed,
        cast_spd: cast_spd_i32,
        atk_spd: atk_spd_i32,
        radius,
        size,
        paperdoll,
    };

    (packet, view)
}

fn build_char_info_packet(
    view: &PlayerActorView,
    x: i32,
    y: i32,
    z: i32,
    is_dead: bool,
) -> Vec<u8> {
    let weapon_self_id = if view.paperdoll[7].self_id != 0 {
        view.paperdoll[7].self_id
    } else {
        view.paperdoll[14].self_id
    };

    let mut ints = [0i32; CHAR_INFO_INTS_LEN];
    ints[0] = x;
    ints[1] = y;
    ints[2] = z;
    ints[3] = 0; // boat_id
    ints[4] = view.char_id as i32;
    ints[5] = view.race;
    ints[6] = view.sex;
    ints[7] = view.class_id;
    ints[8] = view.paperdoll[6].self_id;
    ints[9] = weapon_self_id;
    ints[10] = view.paperdoll[8].self_id;
    ints[11] = view.paperdoll[9].self_id;
    ints[12] = view.paperdoll[10].self_id;
    ints[13] = view.paperdoll[11].self_id;
    ints[14] = view.paperdoll[12].self_id;
    ints[15] = view.paperdoll[16].self_id;
    ints[16] = 0; // pvp_flag
    ints[17] = view.karma;
    ints[18] = view.cast_spd;
    ints[19] = view.atk_spd;
    ints[20] = view.run_speed;
    ints[21] = view.walk_speed;
    ints[22] = view.swim_speed;
    ints[23] = view.swim_speed;
    ints[24] = view.hair;
    ints[25] = view.hair_color;
    ints[26] = view.face;
    ints[27..31].fill(0);
    ints[31] = 1; // standing
    ints[32] = 1; // running gait
    ints[33] = i32::from(is_dead);
    ints[34] = 0; // mount_type
    ints[35] = 0; // private_store_type
    ints[36..40].fill(0);
    ints[40] = weapon_enchant_effect(&view.paperdoll);
    ints[41] = 0;

    let f64s: [f64; CHAR_INFO_F64S_LEN] = [1.0, 1.0, view.radius, view.size];
    encode_char_info(&ints, &f64s, &view.name, &view.title, &[])
}

fn item_body_part(item: &crate::persistence::ItemRecord) -> f64 {
    let wearable = item.class1 == 0 || item.class1 == 1;
    if !wearable || item.slot < 0 || item.slot >= 31 {
        return 0.0;
    }
    f64::from(1u32 << (item.slot as u32))
}

fn build_items_list_packet(popup: bool, items: &[crate::persistence::ItemRecord]) -> Vec<u8> {
    let mut rows = Vec::with_capacity(items.len() * ITEM_LIST_F64_STRIDE);
    for it in items {
        rows.push(f64::from(it.class1));
        rows.push(it.id as f64);
        rows.push(f64::from(it.self_id));
        rows.push(it.amount as f64);
        rows.push(f64::from(it.class2));
        rows.push(if it.equipped { 1.0 } else { 0.0 });
        rows.push(item_body_part(it));
        rows.push(f64::from(it.enchant));
    }
    encode_items_list(popup, &rows)
}

fn queue_send(
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    payload: &[u8],
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(session) = sessions.get_mut(&conn_id) {
        if let Some(framed) = session.frame_outbound(payload) {
            outbound.push(OutboundCmd::Send(conn_id, framed));
        }
    }
}

fn queue_end(
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    payload: Option<&[u8]>,
    outbound: &mut Vec<OutboundCmd>,
) {
    let framed = match (payload, sessions.get_mut(&conn_id)) {
        (Some(raw), Some(session)) => session.frame_outbound(raw),
        _ => None,
    };
    outbound.push(OutboundCmd::End(conn_id, framed));
}

fn despawn_session_actor(
    state: &mut WorldState,
    store: &Arc<Mutex<WorldStore>>,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return;
    };
    if session.phase != ConnPhase::InWorld {
        session.actor = None;
        session.target_id = None;
        session.known_actors.clear();
        return;
    }

    let Some(actor) = session.actor.take() else {
        session.phase = ConnPhase::Lobby;
        return;
    };

    let char_id = actor.char_id;
    let entity_id = char_id as u32;
    let neighbors: Vec<i64> = session.known_actors.drain().collect();
    session.target_id = None;
    session.phase = ConnPhase::Lobby;

    let live_pos = state.hot_world.get_entity(entity_id).map(|snap| {
        (
            f64_to_i32(f64::from(snap.x)),
            f64_to_i32(f64::from(snap.y)),
            f64_to_i32(f64::from(snap.z)),
        )
    });

    state.hot_world.remove_entity(entity_id);
    state.aoi_grid.remove(entity_id);
    if state.char_to_conn.get(&char_id).copied() == Some(conn_id) {
        state.char_to_conn.remove(&char_id);
    }
    state.last_committed_pos.remove(&char_id);

    if let Some((lx, ly, lz)) = live_pos {
        if let Ok(mut st) = store.lock() {
            let _ = st.record_location(char_id, lx, ly, lz, actor.head, true);
        }
    }

    let del_pkt = encode_delete_ob(char_id as i32);
    for other_char_id in neighbors {
        let Some(&other_conn_id) = state.char_to_conn.get(&other_char_id) else {
            continue;
        };
        if let Some(other) = state.sessions.get_mut(&other_conn_id) {
            if other.known_actors.remove(&char_id) {
                if let Some(framed) = other.frame_outbound(&del_pkt) {
                    outbound.push(OutboundCmd::Send(other_conn_id, framed));
                }
            }
        }
    }
}

fn live_char_info_for_session(
    state: &WorldState,
    conn_id: u64,
) -> Option<(i64, Vec<u8>)> {
    let session = state.sessions.get(&conn_id)?;
    let actor = session.actor.as_ref()?;
    let entity_id = actor.char_id as u32;
    let snap = state.hot_world.get_entity(entity_id)?;
    let x = f64_to_i32(f64::from(snap.x));
    let y = f64_to_i32(f64::from(snap.y));
    let z = f64_to_i32(f64::from(snap.z));
    let is_dead = (snap.flags & FLAG_ALIVE) == 0;
    Some((
        actor.char_id,
        build_char_info_packet(actor, x, y, z, is_dead),
    ))
}

fn refresh_all_aoi(
    state: &mut WorldState,
    aoi_radius: f64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let online: Vec<(u64, i64, f64, f64)> = state
        .char_to_conn
        .iter()
        .filter_map(|(&char_id, &conn_id)| {
            let snap = state.hot_world.get_entity(char_id as u32)?;
            Some((conn_id, char_id, f64::from(snap.x), f64::from(snap.y)))
        })
        .collect();

    let mut scratch = Vec::new();
    for (conn_id, char_id, x, y) in online {
        state.aoi_grid.query_radius_into(x, y, aoi_radius, &mut scratch);
        let mut desired: HashSet<i64> = HashSet::with_capacity(scratch.len());
        for &eid in &scratch {
            let other_id = i64::from(eid);
            if other_id != char_id && state.char_to_conn.contains_key(&other_id) {
                desired.insert(other_id);
            }
        }

        let prev: HashSet<i64> = state
            .sessions
            .get(&conn_id)
            .map(|s| s.known_actors.clone())
            .unwrap_or_default();

        // Newly visible neighbors
        for &other_id in &desired {
            if prev.contains(&other_id) {
                continue;
            }
            let Some(&other_conn) = state.char_to_conn.get(&other_id) else {
                continue;
            };
            if let Some((_, other_ci)) = live_char_info_for_session(state, other_conn) {
                queue_send(&mut state.sessions, conn_id, &other_ci, outbound);
            }
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.known_actors.insert(other_id);
            }

            let other_needs_self = state
                .sessions
                .get(&other_conn)
                .is_some_and(|s| s.phase == ConnPhase::InWorld && !s.known_actors.contains(&char_id));
            if other_needs_self {
                if let Some((_, self_ci)) = live_char_info_for_session(state, conn_id) {
                    queue_send(&mut state.sessions, other_conn, &self_ci, outbound);
                }
                if let Some(other) = state.sessions.get_mut(&other_conn) {
                    other.known_actors.insert(char_id);
                }
            }
        }

        // Departed neighbors
        for &other_id in &prev {
            if desired.contains(&other_id) {
                continue;
            }
            let del_other = encode_delete_ob(other_id as i32);
            queue_send(&mut state.sessions, conn_id, &del_other, outbound);
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.known_actors.remove(&other_id);
            }

            if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
                let other_had_self = state
                    .sessions
                    .get_mut(&other_conn)
                    .is_some_and(|s| s.known_actors.remove(&char_id));
                if other_had_self {
                    let del_self = encode_delete_ob(char_id as i32);
                    queue_send(&mut state.sessions, other_conn, &del_self, outbound);
                }
            }
        }
    }
}

impl GameRuntime {
    fn dispatch_outbound(&self, cmds: Vec<OutboundCmd>) {
        if cmds.is_empty() {
            return;
        }
        let Ok(guard) = self.tcp.lock() else {
            return;
        };
        let Some(handle) = guard.as_ref() else {
            return;
        };
        for cmd in cmds {
            match cmd {
                OutboundCmd::Send(conn_id, frame) => {
                    let _ = handle.send(conn_id, frame);
                }
                OutboundCmd::End(conn_id, opt_frame) => {
                    let _ = handle.end_connection(conn_id, opt_frame);
                }
                OutboundCmd::Close(conn_id) => {
                    let _ = handle.close_connection(conn_id);
                }
            }
        }
    }

    fn handle_event(&self, event: NetEvent) {
        let mut outbound = Vec::new();
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.closing && !matches!(event, NetEvent::Close { .. }) {
            return;
        }
        match event {
            NetEvent::Open { conn_id, .. } => {
                if state.sessions.len() >= MAX_GAME_CONNECTIONS {
                    outbound.push(OutboundCmd::Close(conn_id));
                } else {
                    state
                        .sessions
                        .insert(conn_id, ConnSession::new(self.opts.xor_key));
                }
            }
            NetEvent::Packet { conn_id, frame } => {
                self.handle_packet(&mut state, conn_id, &frame, &mut outbound);
            }
            NetEvent::PeerEof { conn_id } => {
                despawn_session_actor(&mut state, &self.store, conn_id, &mut outbound);
                state.sessions.remove(&conn_id);
                outbound.push(OutboundCmd::End(conn_id, None));
            }
            NetEvent::InvalidFrame { conn_id, .. } | NetEvent::Error { conn_id, .. } => {
                despawn_session_actor(&mut state, &self.store, conn_id, &mut outbound);
                state.sessions.remove(&conn_id);
                outbound.push(OutboundCmd::Close(conn_id));
            }
            NetEvent::Close { conn_id } => {
                despawn_session_actor(&mut state, &self.store, conn_id, &mut outbound);
                state.sessions.remove(&conn_id);
            }
        }
        // Dispatch while holding `state` (global lock order `state -> tcp`) so concurrent
        // threads cannot reorder rolling XOR-encrypted frames onto the wire.
        self.dispatch_outbound(outbound);
    }

    fn handle_packet(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        frame: &[u8],
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Ok(raw_body) = unframe_body(frame) else {
            despawn_session_actor(state, &self.store, conn_id, outbound);
            state.sessions.remove(&conn_id);
            outbound.push(OutboundCmd::Close(conn_id));
            return;
        };
        let mut decrypted = raw_body.to_vec();
        let phase = {
            let Some(session) = state.sessions.get_mut(&conn_id) else {
                return;
            };
            if session.cipher.is_enabled() {
                session.cipher.decrypt_in_place(&mut decrypted);
            }
            session.phase
        };

        let req = match decode_game_request(&decrypted) {
            Ok(req) => req,
            Err(RequestDecodeError::UnknownOpcode(_)) => return,
            Err(_) => {
                if phase == ConnPhase::AwaitingProtocol || phase == ConnPhase::AwaitingAuth {
                    state.sessions.remove(&conn_id);
                    outbound.push(OutboundCmd::End(conn_id, None));
                }
                return;
            }
        };

        match req {
            GameRequest::ProtocolVersion { protocol } => {
                self.on_protocol_version(state, conn_id, protocol, outbound);
            }
            GameRequest::AuthLogin {
                username,
                key2,
                key1,
            } => {
                self.on_auth_login(state, conn_id, &username, key1, key2, outbound);
            }
            GameRequest::Logout => {
                self.on_logout(state, conn_id, outbound);
            }
            GameRequest::EnterCharCreation => {
                if phase == ConnPhase::Lobby {
                    let pkt = encode_char_templates();
                    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                }
            }
            GameRequest::CreateNewChar {
                name,
                race,
                sex,
                class_id,
                hair,
                hair_color,
                face,
            } => {
                self.on_create_new_char(
                    state,
                    conn_id,
                    name,
                    race,
                    sex,
                    class_id,
                    hair,
                    hair_color,
                    face,
                    outbound,
                );
            }
            GameRequest::CharDelete { slot } => {
                self.on_char_delete(state, conn_id, slot, outbound);
            }
            GameRequest::CharSelected { slot } => {
                self.on_char_selected(state, conn_id, slot, outbound);
            }
            GameRequest::EnterWorld => {
                self.on_enter_world(state, conn_id, outbound);
            }
            GameRequest::MoveToLocation {
                dst_x,
                dst_y,
                dst_z,
                ..
            } => {
                self.on_move_to_location(state, conn_id, dst_x, dst_y, dst_z, outbound);
            }
            GameRequest::StopMove {
                loc_x,
                loc_y,
                loc_z,
                head,
            } => {
                self.on_stop_move(state, conn_id, loc_x, loc_y, loc_z, head, outbound);
            }
            GameRequest::ValidatePosition {
                loc_x,
                loc_y,
                loc_z,
                head,
                ..
            } => {
                self.on_validate_position(state, conn_id, loc_x, loc_y, loc_z, head, outbound);
            }
            GameRequest::Speak(speak_req) => {
                self.on_speak(state, conn_id, speak_req.kind, speak_req.text, speak_req.target, outbound);
            }
            GameRequest::Action { id, .. } => {
                self.on_action(state, conn_id, id, outbound);
            }
            GameRequest::DestCancel { .. } => {
                self.on_dest_cancel(state, conn_id, outbound);
            }
            GameRequest::ItemsList => {
                self.on_items_list(state, conn_id, outbound);
            }
            GameRequest::Restart => {
                self.on_restart(state, conn_id, outbound);
            }
            _ => {}
        }
    }

    fn on_protocol_version(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        protocol: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return;
        };
        if session.phase != ConnPhase::AwaitingProtocol {
            return;
        }
        if protocol != self.opts.protocol {
            state.sessions.remove(&conn_id);
            outbound.push(OutboundCmd::End(conn_id, None));
            return;
        }

        // CipherInit is always sent before enabling the XOR rolling stream.
        let cipher_pkt = encode_cipher_init(self.opts.xor_key);
        if let Some(framed) = frame_packet(&cipher_pkt) {
            outbound.push(OutboundCmd::Send(conn_id, framed));
        }
        if self.opts.xor_key != [0u8; 8] {
            session.cipher.enable();
        }
        session.phase = ConnPhase::AwaitingAuth;
    }

    fn on_auth_login(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        username: &str,
        key1: i32,
        key2: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let is_awaiting = state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.phase == ConnPhase::AwaitingAuth);
        if !is_awaiting {
            return;
        }

        let Ok(canonical) = self.admissions.verify_and_consume(
            username,
            key1,
            key2,
            self.opts.allow_direct_zero_auth,
        ) else {
            state.sessions.remove(&conn_id);
            outbound.push(OutboundCmd::End(conn_id, None));
            return;
        };

        if !is_valid_account_name(&canonical) {
            state.sessions.remove(&conn_id);
            outbound.push(OutboundCmd::End(conn_id, None));
            return;
        }

        let stale_conns: Vec<u64> = state
            .sessions
            .iter()
            .filter_map(|(&other_id, sess)| {
                if other_id != conn_id
                    && sess
                        .username
                        .as_deref()
                        .is_some_and(|u| u.eq_ignore_ascii_case(&canonical))
                {
                    Some(other_id)
                } else {
                    None
                }
            })
            .collect();

        for old_conn_id in stale_conns {
            despawn_session_actor(state, &self.store, old_conn_id, outbound);
            state.sessions.remove(&old_conn_id);
            outbound.push(OutboundCmd::Close(old_conn_id));
        }

        let select_pkt = {
            let Ok(mut st) = self.store.lock() else {
                state.sessions.remove(&conn_id);
                outbound.push(OutboundCmd::End(conn_id, None));
                return;
            };
            if self.opts.auto_create {
                if st.ensure_account(&canonical, "").is_err() {
                    state.sessions.remove(&conn_id);
                    outbound.push(OutboundCmd::End(conn_id, None));
                    return;
                }
            } else if !st.account_exists(&canonical) {
                state.sessions.remove(&conn_id);
                outbound.push(OutboundCmd::End(conn_id, None));
                return;
            }
            build_char_select_packet(&canonical, &st)
        };

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.username = Some(canonical);
            session.selected_char_id = None;
            session.target_id = None;
            session.known_actors.clear();
            session.actor = None;
            session.phase = ConnPhase::Lobby;
        }
        queue_send(&mut state.sessions, conn_id, &select_pkt, outbound);
    }

    #[allow(clippy::too_many_arguments)]
    fn on_create_new_char(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        name: String,
        race: i32,
        sex: i32,
        class_id: i32,
        hair: i32,
        hair_color: i32,
        face: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let username = match state.sessions.get(&conn_id) {
            Some(s) if s.phase == ConnPhase::Lobby => match s.username.clone() {
                Some(u) => u,
                None => return,
            },
            _ => return,
        };

        if name.chars().count() > MAX_CHAR_NAME_LEN {
            let pkt = encode_char_create_fail(CHAR_CREATE_FAIL_LEN_16);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            return;
        }

        if !is_valid_char_create_appearance(race, sex, class_id, hair, hair_color, face) {
            let pkt = encode_char_create_fail(CHAR_CREATE_FAIL_GENERAL);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            return;
        }

        let class_u32 = class_id as u32;
        let spawn = self.world_data.default_spawn_for_class(class_u32);
        let (max_hp, max_mp, max_cp) = self.world_data.vitals_for(class_u32, 1);
        let starter_items: Vec<NewItemSpec> = self
            .world_data
            .starter_items_for_class(class_u32)
            .iter()
            .map(|spec| {
                let wire = self.world_data.item_wire.get(&spec.self_id);
                NewItemSpec {
                    self_id: spec.self_id,
                    name: wire
                        .map(|w| w.name.clone())
                        .unwrap_or_else(|| spec.name.clone()),
                    amount: spec.amount,
                    equipped: spec.equipped,
                    slot: wire.map(|w| w.slot as i32).unwrap_or(0),
                    class1: wire.map(|w| w.class1).unwrap_or(0),
                    class2: wire.map(|w| w.class2).unwrap_or(0),
                }
            })
            .collect();

        let char_spec = NewCharacterSpec {
            username: username.clone(),
            name: name.clone(),
            class_id,
            race,
            sex,
            face,
            hair,
            hair_color,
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
            starter_items,
        };

        let result_packets = {
            let Ok(mut st) = self.store.lock() else {
                let pkt = encode_char_create_fail(CHAR_CREATE_FAIL_GENERAL);
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                return;
            };
            match st.create_character(char_spec) {
                Ok(_created) => {
                    let ok_pkt = encode_char_create_success();
                    let list_pkt = build_char_select_packet(&username, &st);
                    vec![ok_pkt, list_pkt]
                }
                Err(CreateCharError::TooManyCharacters) => {
                    vec![encode_char_create_fail(CHAR_CREATE_FAIL_TOO_MANY)]
                }
                Err(CreateCharError::NameAlreadyExists) => {
                    vec![encode_char_create_fail(CHAR_CREATE_FAIL_NAME_EXISTS)]
                }
                Err(CreateCharError::InvalidName) => {
                    let code = if name.chars().count() > MAX_CHAR_NAME_LEN {
                        CHAR_CREATE_FAIL_LEN_16
                    } else {
                        CHAR_CREATE_FAIL_BAD_NAME
                    };
                    vec![encode_char_create_fail(code)]
                }
                Err(CreateCharError::Io(_)) => {
                    vec![encode_char_create_fail(CHAR_CREATE_FAIL_GENERAL)]
                }
            }
        };

        for pkt in result_packets {
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
    }

    fn on_char_delete(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        slot: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if slot < 0 {
            return;
        }
        let username = match state.sessions.get(&conn_id) {
            Some(s) if s.phase == ConnPhase::Lobby => match s.username.clone() {
                Some(u) => u,
                None => return,
            },
            _ => return,
        };

        let select_pkt = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            if st.delete_character(&username, slot as usize).is_err() {
                return;
            }
            build_char_select_packet(&username, &st)
        };

        queue_send(&mut state.sessions, conn_id, &select_pkt, outbound);
    }

    fn on_char_selected(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        slot: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if slot < 0 {
            return;
        }
        let username = match state.sessions.get(&conn_id) {
            Some(s) if s.phase == ConnPhase::Lobby => match s.username.clone() {
                Some(u) => u,
                None => return,
            },
            _ => return,
        };

        let wall_ms = state.wall_clock.now_ms();
        let selected = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            let chars = st.characters_for_account(&username);
            let Some(ch) = chars.get(slot as usize) else {
                return;
            };
            (
                ch.id,
                build_char_selected_packet(ch, &self.world_data, wall_ms),
            )
        };

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.selected_char_id = Some(selected.0);
        }
        queue_send(&mut state.sessions, conn_id, &selected.1, outbound);
    }

    fn on_enter_world(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let (username, char_id) = match state.sessions.get(&conn_id) {
            Some(s) if s.phase == ConnPhase::Lobby => match (s.username.clone(), s.selected_char_id) {
                (Some(u), Some(cid)) => (u, cid),
                _ => return,
            },
            _ => return,
        };

        let ch_opt = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            st.character_by_id(char_id)
                .filter(|c| c.username.eq_ignore_ascii_case(&username))
        };
        let Some(ch) = ch_opt else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        if let Some(&prev_conn) = state.char_to_conn.get(&ch.id) {
            if prev_conn != conn_id {
                despawn_session_actor(state, &self.store, prev_conn, outbound);
            }
        }

        let (user_info_pkt, view) = build_user_info_and_view(&ch, &self.world_data);
        let items_pkt = build_items_list_packet(false, &ch.items);
        let skills_pkt = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            let mut flat = Vec::new();
            for (self_id, level, passive) in st.skills_for_character(ch.id) {
                flat.extend_from_slice(&[i32::from(passive), level, self_id]);
            }
            encode_skills_list(&flat)
        };

        let entity_id = ch.id as u32;
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: ch.hp as f32,
            max_hp: ch.max_hp as f32,
            mp: ch.mp as f32,
            max_mp: ch.max_mp as f32,
            cp: ch.cp as f32,
            max_cp: ch.max_cp as f32,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: ch.loc_x as f32,
            y: ch.loc_y as f32,
            z: ch.loc_z as f32,
            move_speed: view.run_speed as f32,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state
            .aoi_grid
            .upsert(entity_id, f64::from(ch.loc_x), f64::from(ch.loc_y));
        state
            .last_committed_pos
            .insert(ch.id, (ch.loc_x, ch.loc_y, ch.loc_z));
        state.char_to_conn.insert(ch.id, conn_id);

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.phase = ConnPhase::InWorld;
            session.target_id = None;
            session.known_actors.clear();
            session.actor = Some(view);
        }

        queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &items_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &skills_pkt, outbound);

        refresh_all_aoi(state, self.opts.aoi_radius, outbound);
    }

    fn on_move_to_location(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        dst_x: i32,
        dst_y: i32,
        dst_z: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, run_speed, prev_head, neighbors)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.actor.as_ref().map(|a| {
                    (
                        a.char_id,
                        a.run_speed,
                        a.head,
                        s.known_actors.iter().copied().collect::<Vec<_>>(),
                    )
                })
            })
        else {
            return;
        };

        if !coords_within_world_bounds(dst_x, dst_y, dst_z) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            return;
        };
        let cur_x = f64_to_i32(f64::from(snap.x));
        let cur_y = f64_to_i32(f64::from(snap.y));
        let cur_z = f64_to_i32(f64::from(snap.z));

        let new_head = compute_l2_heading(
            f64::from(dst_x) - f64::from(cur_x),
            f64::from(dst_y) - f64::from(cur_y),
            prev_head,
        );
        if let Some(actor) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
            actor.head = new_head;
        }

        let _ = state.hot_world.set_destination(
            entity_id,
            dst_x as f32,
            dst_y as f32,
            dst_z as f32,
            run_speed as f32,
        );

        let move_pkt = encode_move_to_location(
            char_id as i32,
            dst_x,
            dst_y,
            dst_z,
            cur_x,
            cur_y,
            cur_z,
        );
        queue_send(&mut state.sessions, conn_id, &move_pkt, outbound);
        for other_id in neighbors {
            if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
                queue_send(&mut state.sessions, other_conn, &move_pkt, outbound);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn on_stop_move(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
        head: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, neighbors)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.actor
                    .as_ref()
                    .map(|a| (a.char_id, s.known_actors.iter().copied().collect::<Vec<_>>()))
            })
        else {
            return;
        };

        if !coords_within_world_bounds(loc_x, loc_y, loc_z) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            return;
        };
        let cur_x = f64_to_i32(f64::from(snap.x));
        let cur_y = f64_to_i32(f64::from(snap.y));
        let cur_z = f64_to_i32(f64::from(snap.z));

        let _ = state.hot_world.stop_movement(entity_id);

        let dx = f64::from(loc_x) - f64::from(cur_x);
        let dy = f64::from(loc_y) - f64::from(cur_y);
        let dz = f64::from(loc_z) - f64::from(cur_z);
        let dist_sq = dx * dx + dy * dy + dz * dz;

        let (stop_x, stop_y, stop_z, stop_head) = if dist_sq <= VALIDATE_TOLERANCE_SQ {
            let _ = state
                .hot_world
                .set_position(entity_id, loc_x as f32, loc_y as f32, loc_z as f32);
            state
                .aoi_grid
                .upsert(entity_id, f64::from(loc_x), f64::from(loc_y));
            if let Some(actor) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
                actor.head = head;
            }
            (loc_x, loc_y, loc_z, head)
        } else {
            let cur_head = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref().map(|a| a.head))
                .unwrap_or(head);
            (cur_x, cur_y, cur_z, cur_head)
        };

        if state.last_committed_pos.get(&char_id).copied() != Some((stop_x, stop_y, stop_z)) {
            if let Ok(mut st) = self.store.lock() {
                let _ = st.record_location(char_id, stop_x, stop_y, stop_z, stop_head, true);
            }
            state
                .last_committed_pos
                .insert(char_id, (stop_x, stop_y, stop_z));
        }

        let stop_pkt = encode_stop_move(char_id as i32, stop_x, stop_y, stop_z, stop_head);
        queue_send(&mut state.sessions, conn_id, &stop_pkt, outbound);
        for other_id in neighbors {
            if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
                queue_send(&mut state.sessions, other_conn, &stop_pkt, outbound);
            }
        }
        refresh_all_aoi(state, self.opts.aoi_radius, outbound);
    }

    #[allow(clippy::too_many_arguments)]
    fn on_validate_position(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
        head: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(char_id) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        else {
            return;
        };

        if !coords_within_world_bounds(loc_x, loc_y, loc_z) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let entity_id = char_id as u32;
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            return;
        };
        let cur_x = f64_to_i32(f64::from(snap.x));
        let cur_y = f64_to_i32(f64::from(snap.y));
        let cur_z = f64_to_i32(f64::from(snap.z));

        let dx = f64::from(loc_x) - f64::from(cur_x);
        let dy = f64::from(loc_y) - f64::from(cur_y);
        let dz = f64::from(loc_z) - f64::from(cur_z);
        let dist_sq = dx * dx + dy * dy + dz * dz;

        let (reply_x, reply_y, reply_z) = if dist_sq <= VALIDATE_TOLERANCE_SQ {
            let _ = state
                .hot_world
                .set_position(entity_id, loc_x as f32, loc_y as f32, loc_z as f32);
            state
                .aoi_grid
                .upsert(entity_id, f64::from(loc_x), f64::from(loc_y));
            if let Some(actor) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
                actor.head = head;
            }
            let moved_far = match state.last_committed_pos.get(&char_id).copied() {
                Some((px, py, pz)) => {
                    let cdx = f64::from(loc_x) - f64::from(px);
                    let cdy = f64::from(loc_y) - f64::from(py);
                    let cdz = f64::from(loc_z) - f64::from(pz);
                    cdx * cdx + cdy * cdy + cdz * cdz >= DURABLE_MOVE_STEP_SQ
                }
                None => true,
            };
            if moved_far {
                if let Ok(mut st) = self.store.lock() {
                    let _ = st.record_location(char_id, loc_x, loc_y, loc_z, head, false);
                }
            }
            (loc_x, loc_y, loc_z)
        } else {
            (cur_x, cur_y, cur_z)
        };

        let pkt = encode_validate_location(char_id as i32, reply_x, reply_y, reply_z, head);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    fn on_speak(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        kind: i32,
        raw_text: String,
        target: Option<String>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, speaker_name, neighbors)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.actor.as_ref().map(|a| {
                    (
                        a.char_id,
                        a.name.clone(),
                        s.known_actors.iter().copied().collect::<Vec<_>>(),
                    )
                })
            })
        else {
            return;
        };

        if !matches!(kind, CHAT_ALL | CHAT_SHOUT | CHAT_TELL | CHAT_TRADE) {
            return;
        }

        let text: String = raw_text.chars().take(MAX_SPEAK_CHARS).collect();
        let actor_id = char_id as i32;

        if kind == CHAT_TELL {
            let target_name = target.as_deref().map(str::trim).unwrap_or("");
            if target_name.is_empty() || text.trim().is_empty() {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let target_conn = state.sessions.iter().find_map(|(&cid, s)| {
                if s.phase == ConnPhase::InWorld
                    && s.actor
                        .as_ref()
                        .is_some_and(|a| a.name.eq_ignore_ascii_case(target_name))
                {
                    Some(cid)
                } else {
                    None
                }
            });
            let Some(dst_conn) = target_conn else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let pkt = encode_speak(actor_id, CHAT_TELL, &speaker_name, &text);
            queue_send(&mut state.sessions, dst_conn, &pkt, outbound);
            if dst_conn != conn_id {
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            }
            return;
        }

        let pkt = encode_speak(actor_id, kind, &speaker_name, &text);
        if kind == CHAT_SHOUT || kind == CHAT_TRADE {
            let all_conns: Vec<u64> = state.char_to_conn.values().copied().collect();
            for dst_conn in all_conns {
                queue_send(&mut state.sessions, dst_conn, &pkt, outbound);
            }
        } else {
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            for other_id in neighbors {
                if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
                    queue_send(&mut state.sessions, other_conn, &pkt, outbound);
                }
            }
        }
    }

    fn on_action(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        target_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((self_char_id, self_level, knows_target)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.actor.as_ref().map(|a| {
                    let target_i64 = i64::from(target_id);
                    let knows = target_i64 == a.char_id || s.known_actors.contains(&target_i64);
                    (a.char_id, a.level, knows)
                })
            })
        else {
            return;
        };

        let target_i64 = i64::from(target_id);
        let target_conn = state.char_to_conn.get(&target_i64).copied();
        let target_info = if knows_target {
            target_conn.and_then(|tc| {
                let target_actor = state.sessions.get(&tc)?.actor.as_ref()?;
                let snap = state.hot_world.get_entity(target_i64 as u32)?;
                Some((
                    target_actor.level,
                    target_actor.karma,
                    f64::from(snap.hp),
                    f64::from(snap.max_hp),
                ))
            })
        } else {
            None
        };

        let Some((target_level, target_karma, target_hp, target_max_hp)) = target_info else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.target_id = Some(target_id);
        }

        let lvl_diff = (i64::from(self_level) - i64::from(target_level))
            .clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
        let sel_pkt = encode_dest_selected(target_id, lvl_diff);
        let status_pkt = encode_status_update(target_id, &[9, 10], &[target_hp, target_max_hp]);

        queue_send(&mut state.sessions, conn_id, &sel_pkt, outbound);
        queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
        if target_i64 != self_char_id {
            let rel_pkt = encode_relation_changed(target_id, 0, 0, target_karma, 0);
            queue_send(&mut state.sessions, conn_id, &rel_pkt, outbound);
        }
    }

    fn on_dest_cancel(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(char_id) = state
            .sessions
            .get_mut(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.target_id = None;
                s.actor.as_ref().map(|a| a.char_id)
            })
        else {
            return;
        };

        let (x, y, z) = state
            .hot_world
            .get_entity(char_id as u32)
            .map(|snap| {
                (
                    f64_to_i32(f64::from(snap.x)),
                    f64_to_i32(f64::from(snap.y)),
                    f64_to_i32(f64::from(snap.z)),
                )
            })
            .unwrap_or((0, 0, 0));

        let pkt = encode_dest_deselected(char_id as i32, x, y, z);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    fn on_items_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(char_id) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        else {
            return;
        };

        let pkt = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };
            build_items_list_packet(true, &ch.items)
        };
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    fn on_restart(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let username = match state.sessions.get(&conn_id) {
            Some(s) if s.phase == ConnPhase::InWorld => match s.username.clone() {
                Some(u) => u,
                None => return,
            },
            _ => return,
        };

        despawn_session_actor(state, &self.store, conn_id, outbound);
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.selected_char_id = None;
            session.target_id = None;
            session.phase = ConnPhase::Lobby;
        }

        let restart_pkt = encode_restart();
        queue_send(&mut state.sessions, conn_id, &restart_pkt, outbound);

        let select_pkt = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            build_char_select_packet(&username, &st)
        };
        queue_send(&mut state.sessions, conn_id, &select_pkt, outbound);
    }

    fn on_logout(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !state.sessions.contains_key(&conn_id) {
            return;
        }
        despawn_session_actor(state, &self.store, conn_id, outbound);
        let pkt = encode_logout_success();
        queue_end(&mut state.sessions, conn_id, Some(&pkt), outbound);
        state.sessions.remove(&conn_id);
    }

    fn tick_step(&self, dt_sec: f32) {
        let mut outbound = Vec::new();
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.closing {
            return;
        }

        state.clock.advance_steps(1);
        state.tick_count = state.tick_count.saturating_add(1);
        let _ = state.hot_world.advance_tick();

        let arrived = state.hot_world.step_movement(dt_sec, false);
        let arrived_set: HashSet<u32> = arrived.into_iter().collect();
        let _ = state.hot_world.step_vitals(dt_sec, false);
        let _ = state
            .hot_world
            .evaluate_lod(1500.0, 2000.0, 3500.0, 6000.0, 9000.0);

        let online_chars: Vec<(i64, i32)> = state
            .char_to_conn
            .iter()
            .filter_map(|(&char_id, &conn_id)| {
                let head = state.sessions.get(&conn_id)?.actor.as_ref()?.head;
                Some((char_id, head))
            })
            .collect();

        let mut any_moved = false;
        let mut to_commit: Vec<(i64, i32, i32, i32, i32)> = Vec::new();
        for (char_id, head) in online_chars {
            let entity_id = char_id as u32;
            let Some(snap) = state.hot_world.get_entity(entity_id) else {
                continue;
            };
            let ix = f64_to_i32(f64::from(snap.x));
            let iy = f64_to_i32(f64::from(snap.y));
            let iz = f64_to_i32(f64::from(snap.z));
            state
                .aoi_grid
                .upsert(entity_id, f64::from(snap.x), f64::from(snap.y));

            let just_arrived = arrived_set.contains(&entity_id);
            let prev = state.last_committed_pos.get(&char_id).copied();
            let dist_sq = match prev {
                Some((px, py, pz)) => {
                    let dx = f64::from(ix) - f64::from(px);
                    let dy = f64::from(iy) - f64::from(py);
                    let dz = f64::from(iz) - f64::from(pz);
                    dx * dx + dy * dy + dz * dz
                }
                None => DURABLE_MOVE_STEP_SQ,
            };
            if dist_sq > 0.0 {
                any_moved = true;
            }
            if (just_arrived && prev != Some((ix, iy, iz))) || dist_sq >= DURABLE_MOVE_STEP_SQ {
                to_commit.push((char_id, ix, iy, iz, head));
            }
        }

        if !to_commit.is_empty() {
            if let Ok(mut st) = self.store.lock() {
                let mut recorded = Vec::with_capacity(to_commit.len());
                for (char_id, ix, iy, iz, head) in to_commit {
                    if st.record_location(char_id, ix, iy, iz, head, false).is_ok() {
                        recorded.push((char_id, ix, iy, iz));
                    }
                }
                if !recorded.is_empty() && st.flush_hot_wal().is_ok() {
                    for (char_id, ix, iy, iz) in recorded {
                        state.last_committed_pos.insert(char_id, (ix, iy, iz));
                    }
                }
            }
        }

        if any_moved {
            refresh_all_aoi(&mut state, self.opts.aoi_radius, &mut outbound);
        }

        if self.opts.checkpoint_interval_ms > 0 {
            let now_ms = state.wall_clock.now_ms();
            if now_ms.saturating_sub(state.last_checkpoint_ms) >= self.opts.checkpoint_interval_ms {
                if let Ok(mut st) = self.store.lock() {
                    let _ = st.checkpoint();
                }
                state.last_checkpoint_ms = now_ms;
            }
        }

        self.dispatch_outbound(outbound);
    }
}

/// Async TCP + 32 Hz simulation Lineage 2 Chronicle 4 GameServer.
pub struct GameServer {
    runtime: Arc<GameRuntime>,
    local_port: u16,
    tick_thread: Option<JoinHandle<()>>,
}

impl GameServer {
    /// Starts listening for L2 C4 GameServer connections on `opts.hostname:opts.port`
    /// and spawns the simulation tick thread.
    pub fn start(
        opts: GameServerOptions,
        world_data: Arc<LoadedWorldData>,
        store: Arc<Mutex<WorldStore>>,
        admissions: SessionAdmissionBook,
    ) -> io::Result<Self> {
        let cell_size = DEFAULT_SPATIAL_CELL_SIZE;
        let hot_world = HotWorldEngine::new(cell_size)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
        let aoi_grid = SpatialGrid2D::new(cell_size)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;

        let tick_hz = opts.tick_hz.max(1);
        let aoi_radius = if opts.aoi_radius.is_finite() && opts.aoi_radius >= 0.0 {
            opts.aoi_radius
        } else {
            DEFAULT_AOI_RADIUS
        };

        let mut normalized_opts = opts;
        normalized_opts.tick_hz = tick_hz;
        normalized_opts.aoi_radius = aoi_radius;

        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let runtime = Arc::new(GameRuntime {
            opts: normalized_opts.clone(),
            world_data,
            store,
            admissions,
            state: Mutex::new(WorldState {
                sessions: HashMap::new(),
                char_to_conn: HashMap::new(),
                hot_world,
                aoi_grid,
                clock: MultiRateClock::new(start_ms),
                wall_clock,
                tick_count: 0,
                last_committed_pos: HashMap::new(),
                last_checkpoint_ms: start_ms,
                closing: false,
            }),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
        });

        let sink_rt = Arc::clone(&runtime);
        let sink = Arc::new(move |ev: NetEvent| {
            sink_rt.handle_event(ev);
        });

        // Hold `tcp` mutex across `bind` so early events see the initialized handle.
        let mut tcp_guard = runtime
            .tcp
            .lock()
            .map_err(|_| io::Error::other("game server tcp slot lock poisoned"))?;
        let handle = TcpServerHandle::bind(&normalized_opts.hostname, normalized_opts.port, sink)?;
        let local_port = handle.local_port();
        *tcp_guard = Some(handle);
        drop(tcp_guard);

        let tick_rt = Arc::clone(&runtime);
        let dt_sec = if tick_hz == BASE_HZ {
            BASE_DT_SEC
        } else {
            1.0f32 / (tick_hz as f32)
        };
        let tick_interval = Duration::from_nanos(1_000_000_000u64 / u64::from(tick_hz));

        let tick_thread = match thread::Builder::new()
            .name("l2-game-tick".to_string())
            .spawn(move || {
                let mut next_tick = Instant::now() + tick_interval;
                let (lock, cvar) = &tick_rt.tick_stop;
                loop {
                    let wait = next_tick.saturating_duration_since(Instant::now());
                    if !wait.is_zero() {
                        if let Ok(guard) = lock.lock() {
                            if *guard {
                                break;
                            }
                            let (guard, _) = match cvar.wait_timeout(guard, wait) {
                                Ok(pair) => pair,
                                Err(_) => break,
                            };
                            if *guard {
                                break;
                            }
                        } else {
                            break;
                        }
                    } else if let Ok(guard) = lock.lock() {
                        if *guard {
                            break;
                        }
                    } else {
                        break;
                    }

                    tick_rt.tick_step(dt_sec);

                    let now = Instant::now();
                    next_tick += tick_interval;
                    if now.saturating_duration_since(next_tick) > tick_interval * 4 {
                        next_tick = now + tick_interval;
                    }
                }
            }) {
            Ok(jh) => jh,
            Err(err) => {
                // Close and drop TcpServerHandle outside `state`/`tcp` locks to break the Arc cycle.
                let handle = runtime.tcp.lock().ok().and_then(|mut g| g.take());
                if let Some(mut h) = handle {
                    h.close();
                }
                return Err(err);
            }
        };

        Ok(Self {
            runtime,
            local_port,
            tick_thread: Some(tick_thread),
        })
    }

    /// Returns the bound TCP port (resolving OS-assigned ephemeral port when `port == 0`).
    pub fn local_port(&self) -> u16 {
        self.local_port
    }

    /// Returns a snapshot of current tick, player, connection, and hot-entity counters.
    pub fn stats(&self) -> GameServerStats {
        if let Ok(guard) = self.runtime.state.lock() {
            GameServerStats {
                tick_count: guard.tick_count,
                online_players: guard.char_to_conn.len(),
                connections: guard.sessions.len(),
                hot_entities: guard.hot_world.len(),
            }
        } else {
            GameServerStats::default()
        }
    }

    /// Stops the simulation tick loop, closes all TCP connections, and flushes live positions.
    pub fn close(&mut self) {
        if let Ok(mut stop) = self.runtime.tick_stop.0.lock() {
            *stop = true;
            self.runtime.tick_stop.1.notify_all();
        }
        if let Some(jh) = self.tick_thread.take() {
            let _ = jh.join();
        }

        // Take and drop `tcp` lock BEFORE calling `TcpServerHandle::close()` so Tokio
        // shutdown callbacks never deadlock against `self.runtime.tcp`.
        let handle = self.runtime.tcp.lock().ok().and_then(|mut g| g.take());
        if let Some(mut h) = handle {
            h.close();
        }

        if let Ok(mut state) = self.runtime.state.lock() {
            state.closing = true;
            let conn_ids: Vec<u64> = state.sessions.keys().copied().collect();
            let mut discarded = Vec::new();
            for conn_id in conn_ids {
                despawn_session_actor(&mut state, &self.runtime.store, conn_id, &mut discarded);
            }
            state.sessions.clear();
            state.char_to_conn.clear();
            state.hot_world.clear();
            state.aoi_grid.clear();
            state.last_committed_pos.clear();
        }
    }
}

impl Drop for GameServer {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use l2_c4_protocol::wire::{PacketReader, PacketWriter};

    use crate::persistence::ItemRecord;

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "l2_server_game_{tag}_{}_{nanos}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    struct RawClient {
        stream: TcpStream,
        cipher: C4XorCipher,
    }

    impl RawClient {
        fn connect(port: u16, xor_key: [u8; 8]) -> Self {
            let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.set_nodelay(true).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            Self {
                stream,
                cipher: C4XorCipher::new(xor_key),
            }
        }

        fn send_packet(&mut self, mut body: Vec<u8>) {
            if self.cipher.is_enabled() {
                self.cipher.encrypt_in_place(&mut body);
            }
            let framed = frame_packet(&body).unwrap();
            self.stream.write_all(&framed).unwrap();
        }

        fn recv_packet(&mut self) -> Vec<u8> {
            let mut len_buf = [0u8; 2];
            self.stream.read_exact(&mut len_buf).unwrap();
            let total = u16::from_le_bytes(len_buf) as usize;
            assert!(total >= 2);
            let mut body = vec![0u8; total - 2];
            self.stream.read_exact(&mut body).unwrap();
            if self.cipher.is_enabled() {
                self.cipher.decrypt_in_place(&mut body);
            }
            body
        }

        fn enable_cipher(&mut self) {
            self.cipher.enable();
        }

        fn recv_until_opcode(&mut self, target_opcode: u8) -> Vec<u8> {
            for _ in 0..32 {
                let pkt = self.recv_packet();
                if pkt.first().copied() == Some(target_opcode) {
                    return pkt;
                }
            }
            panic!("did not receive opcode 0x{target_opcode:02x}");
        }
    }

    fn send_protocol_version(client: &mut RawClient, protocol: i32) {
        let mut w = PacketWriter::new(0x00);
        w.write_d(protocol);
        client.send_packet(w.finish(false));
    }

    fn send_auth_login(client: &mut RawClient, account: &str, key1: i32, key2: i32) {
        let mut w = PacketWriter::new(0x08);
        w.write_s(account).write_d(key2).write_d(key1);
        client.send_packet(w.finish(false));
    }

    fn send_create_char(client: &mut RawClient, name: &str, race: i32, sex: i32, class_id: i32) {
        let mut w = PacketWriter::new(0x0b);
        w.write_s(name)
            .write_d(race)
            .write_d(sex)
            .write_d(class_id)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0);
        client.send_packet(w.finish(false));
    }

    fn send_char_selected(client: &mut RawClient, slot: i32) {
        let mut w = PacketWriter::new(0x0d);
        w.write_d(slot);
        client.send_packet(w.finish(false));
    }

    fn send_enter_world(client: &mut RawClient) {
        let w = PacketWriter::new(0x03);
        client.send_packet(w.finish(false));
    }

    fn send_move_to_location(
        client: &mut RawClient,
        dst_x: i32,
        dst_y: i32,
        dst_z: i32,
        src_x: i32,
        src_y: i32,
        src_z: i32,
    ) {
        let mut w = PacketWriter::new(0x01);
        w.write_d(dst_x)
            .write_d(dst_y)
            .write_d(dst_z)
            .write_d(src_x)
            .write_d(src_y)
            .write_d(src_z);
        client.send_packet(w.finish(false));
    }

    fn send_speak(client: &mut RawClient, text: &str, kind: i32, target: Option<&str>) {
        let mut w = PacketWriter::new(0x38);
        w.write_s(text).write_d(kind);
        if kind == CHAT_TELL {
            w.write_s(target.unwrap_or(""));
        }
        client.send_packet(w.finish(false));
    }

    fn send_action(client: &mut RawClient, target_id: i32, x: i32, y: i32, z: i32) {
        let mut w = PacketWriter::new(0x04);
        w.write_d(target_id)
            .write_d(x)
            .write_d(y)
            .write_d(z)
            .write_c(0);
        client.send_packet(w.finish(false));
    }

    fn send_logout(client: &mut RawClient) {
        let w = PacketWriter::new(0x09);
        client.send_packet(w.finish(false));
    }

    #[test]
    fn paperdoll_and_entity_packet_builders_match_c4_wire_layouts() {
        let items = vec![
            ItemRecord {
                id: 4_000_001,
                self_id: 2369,
                name: "Squire's Sword".to_string(),
                amount: 1,
                enchant: 5,
                equipped: true,
                slot: 7,
                class1: 0,
                class2: 0,
            },
            ItemRecord {
                id: 4_000_002,
                self_id: 1146,
                name: "Squire's Shirt".to_string(),
                amount: 1,
                enchant: 0,
                equipped: true,
                slot: 10,
                class1: 1,
                class2: 1,
            },
            ItemRecord {
                id: 4_000_003,
                self_id: 57,
                name: "Adena".to_string(),
                amount: 500,
                enchant: 0,
                equipped: false,
                slot: 0,
                class1: 4,
                class2: 4,
            },
        ];

        let paperdoll = build_paperdoll(&items);
        assert_eq!(paperdoll[7].id, 4_000_001);
        assert_eq!(paperdoll[7].self_id, 2369);
        assert_eq!(paperdoll[10].self_id, 1146);
        assert_eq!(weapon_enchant_effect(&paperdoll), 5);

        let two_hand_and_shield = vec![
            ItemRecord {
                id: 4_000_010,
                self_id: 2368,
                name: "Training Gloves".to_string(),
                amount: 1,
                enchant: 0,
                equipped: true,
                slot: 14,
                class1: 0,
                class2: 0,
            },
            ItemRecord {
                id: 4_000_011,
                self_id: 20,
                name: "Buckler".to_string(),
                amount: 1,
                enchant: 0,
                equipped: true,
                slot: 8,
                class1: 1,
                class2: 1,
            },
        ];
        let pd2 = build_paperdoll(&two_hand_and_shield);
        assert_eq!(pd2[14].self_id, 2368);
        assert_eq!(pd2[8].id, 0, "two-hand weapon suppresses shield slot");

        let world_data = LoadedWorldData::minimal_builtin();
        let ch = CharacterRecord {
            id: 2_000_001,
            username: "headless_1".to_string(),
            name: "TestHero".to_string(),
            title: "".to_string(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 1,
            hair: 2,
            hair_color: 1,
            level: 1,
            exp: 0,
            sp: 0,
            hp: 126.4,
            max_hp: 126.4,
            mp: 38.4,
            max_mp: 38.4,
            cp: 50.56,
            max_cp: 50.56,
            loc_x: -72662,
            loc_y: 258431,
            loc_z: -3104,
            head: 0,
            pvp: 0,
            pk: 0,
            karma: 0,
            items,
        };

        let (ui_pkt, view) = build_user_info_and_view(&ch, &world_data);
        let mut ur = PacketReader::new(&ui_pkt);
        assert_eq!(ur.opcode(), Some(0x04));
        assert_eq!(ur.read_d().unwrap(), -72662);
        assert_eq!(ur.read_d().unwrap(), 258431);
        assert_eq!(ur.read_d().unwrap(), -3104);
        assert_eq!(ur.read_d().unwrap(), 0);
        assert_eq!(ur.read_d().unwrap(), 2_000_001);
        assert_eq!(ur.read_s().unwrap(), "TestHero");

        let ci_pkt = build_char_info_packet(&view, ch.loc_x, ch.loc_y, ch.loc_z, false);
        let mut cr = PacketReader::new(&ci_pkt);
        assert_eq!(cr.opcode(), Some(0x03));
        assert_eq!(cr.read_d().unwrap(), -72662);
        assert_eq!(cr.read_d().unwrap(), 258431);
        assert_eq!(cr.read_d().unwrap(), -3104);
        assert_eq!(cr.read_d().unwrap(), 0);
        assert_eq!(cr.read_d().unwrap(), 2_000_001);
        assert_eq!(cr.read_s().unwrap(), "TestHero");

        let il_pkt = build_items_list_packet(false, &ch.items);
        let mut ir = PacketReader::new(&il_pkt);
        assert_eq!(ir.opcode(), Some(0x1b));
        assert_eq!(ir.read_h().unwrap(), 0);
        assert_eq!(ir.read_h().unwrap(), 3);
        assert_eq!(ir.read_h().unwrap(), 0); // class1 weapon
        assert_eq!(ir.read_d().unwrap(), 4_000_001);
        assert_eq!(ir.read_d().unwrap(), 2369);
        assert_eq!(ir.read_d().unwrap(), 1);
        assert_eq!(ir.read_h().unwrap(), 0); // class2
        assert_eq!(ir.read_h().unwrap(), 0);
        assert_eq!(ir.read_h().unwrap(), 1); // equipped
        assert_eq!(ir.read_d().unwrap(), 1 << 7); // body_part
        assert_eq!(ir.read_h().unwrap(), 5); // enchant

        let cs_pkt = build_char_selected_packet(&ch, &world_data, 120_000);
        let mut csr = PacketReader::new(&cs_pkt);
        assert_eq!(csr.opcode(), Some(0x15));
        assert_eq!(csr.read_s().unwrap(), "TestHero");
        assert_eq!(csr.read_d().unwrap(), 2_000_001);
    }

    #[test]
    fn full_player_lifecycle_walk_speak_action_aoi_and_logout_over_tcp() {
        let temp = TempDirGuard::new("lifecycle");
        let (store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let admissions = SessionAdmissionBook::new();
        admissions.register("headless_1".to_string(), 111, 222, 1);

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
        };

        let mut server = GameServer::start(
            opts,
            Arc::clone(&world_data),
            Arc::clone(&store),
            admissions,
        )
        .unwrap();
        let port = server.local_port();
        assert!(port > 0);

        // Client 1: ticket-authenticated handshake -> create char -> enter world -> move -> speak -> action -> logout.
        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        let cipher_init = c1.recv_packet();
        assert_eq!(cipher_init[0], 0x00);

        send_auth_login(&mut c1, "headless_1", 111, 222);
        let select0 = c1.recv_packet();
        assert_eq!(select0[0], 0x13); // CharSelectInfo
        let mut sr0 = PacketReader::new(&select0);
        assert_eq!(sr0.read_d().unwrap(), 0);

        send_create_char(&mut c1, "AlphaHero", 0, 0, 0);
        let create_ok = c1.recv_packet();
        assert_eq!(create_ok[0], 0x19); // CharCreateSuccess
        let select1 = c1.recv_packet();
        assert_eq!(select1[0], 0x13);
        let mut sr1 = PacketReader::new(&select1);
        assert_eq!(sr1.read_d().unwrap(), 1);
        assert_eq!(sr1.read_s().unwrap(), "AlphaHero");
        let c1_id = sr1.read_d().unwrap();

        send_char_selected(&mut c1, 0);
        let selected = c1.recv_packet();
        assert_eq!(selected[0], 0x15);

        send_enter_world(&mut c1);
        let ui = c1.recv_packet();
        assert_eq!(ui[0], 0x04); // UserInfo
        let mut uir = PacketReader::new(&ui);
        let start_x = uir.read_d().unwrap();
        let start_y = uir.read_d().unwrap();
        let start_z = uir.read_d().unwrap();
        let _boat = uir.read_d().unwrap();
        let actor_id = uir.read_d().unwrap();
        assert_eq!(actor_id, c1_id);
        assert_eq!(uir.read_s().unwrap(), "AlphaHero");

        let items = c1.recv_packet();
        assert_eq!(items[0], 0x1b); // ItemsList

        // Client 2: direct zero-key handoff on same starting spawn -> verifies AOI CharInfo both ways.
        let mut c2 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "headless_2", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_create_char(&mut c2, "BetaHero", 0, 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x19);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_char_selected(&mut c2, 0);
        assert_eq!(c2.recv_packet()[0], 0x15);
        send_enter_world(&mut c2);
        let c2_ui = c2.recv_packet();
        assert_eq!(c2_ui[0], 0x04);
        let mut c2_ur = PacketReader::new(&c2_ui);
        let _ = (c2_ur.read_d().unwrap(), c2_ur.read_d().unwrap(), c2_ur.read_d().unwrap(), c2_ur.read_d().unwrap());
        let c2_id = c2_ur.read_d().unwrap();
        assert_eq!(c2.recv_packet()[0], 0x1b);

        // Both clients should see each other's CharInfo (0x03).
        let c2_sees_c1 = c2.recv_until_opcode(0x03);
        let mut r21 = PacketReader::new(&c2_sees_c1);
        let _ = (r21.read_d().unwrap(), r21.read_d().unwrap(), r21.read_d().unwrap(), r21.read_d().unwrap());
        assert_eq!(r21.read_d().unwrap(), c1_id);

        let c1_sees_c2 = c1.recv_until_opcode(0x03);
        let mut r12 = PacketReader::new(&c1_sees_c2);
        let _ = (r12.read_d().unwrap(), r12.read_d().unwrap(), r12.read_d().unwrap(), r12.read_d().unwrap());
        assert_eq!(r12.read_d().unwrap(), c2_id);

        // MoveToLocation -> both clients receive MoveToLocation (0x01), and tick updates store location.
        let dst_x = start_x + 80;
        let dst_y = start_y + 40;
        send_move_to_location(&mut c1, dst_x, dst_y, start_z, start_x, start_y, start_z);
        let m1 = c1.recv_until_opcode(0x01);
        let mut mr1 = PacketReader::new(&m1);
        assert_eq!(mr1.read_d().unwrap(), c1_id);
        assert_eq!(mr1.read_d().unwrap(), dst_x);
        assert_eq!(mr1.read_d().unwrap(), dst_y);

        let m2 = c2.recv_until_opcode(0x01);
        let mut mr2 = PacketReader::new(&m2);
        assert_eq!(mr2.read_d().unwrap(), c1_id);

        // Speak ALL -> both clients receive Speak (0x4a).
        send_speak(&mut c1, "Hello C4", 0, None);
        let sp1 = c1.recv_until_opcode(0x4a);
        let mut spr1 = PacketReader::new(&sp1);
        assert_eq!(spr1.read_d().unwrap(), c1_id);
        assert_eq!(spr1.read_d().unwrap(), 0);
        assert_eq!(spr1.read_s().unwrap(), "AlphaHero");
        assert_eq!(spr1.read_s().unwrap(), "Hello C4");

        let sp2 = c2.recv_until_opcode(0x4a);
        let mut spr2 = PacketReader::new(&sp2);
        assert_eq!(spr2.read_d().unwrap(), c1_id);
        assert_eq!(spr2.read_d().unwrap(), 0);
        assert_eq!(spr2.read_s().unwrap(), "AlphaHero");
        assert_eq!(spr2.read_s().unwrap(), "Hello C4");

        // Action -> DestSelected (0xa6) + StatusUpdate (0x0e) + RelationChanged (0xce).
        send_action(&mut c1, c2_id, start_x, start_y, start_z);
        let dest_sel = c1.recv_until_opcode(0xa6);
        let mut dsr = PacketReader::new(&dest_sel);
        assert_eq!(dsr.read_d().unwrap(), c2_id);
        assert_eq!(dsr.read_h().unwrap(), 0);
        let su = c1.recv_until_opcode(0x0e);
        let mut sur = PacketReader::new(&su);
        assert_eq!(sur.read_d().unwrap(), c2_id);
        assert_eq!(sur.read_d().unwrap(), 2);

        // Poll store until the simulation tick thread reaches target coordinates and flushes hot_wal.
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            let arrived = store
                .lock()
                .ok()
                .and_then(|st| st.character_by_id(i64::from(c1_id)))
                .is_some_and(|rec| rec.loc_x == dst_x && rec.loc_y == dst_y && rec.loc_z == start_z);
            if arrived {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for character {c1_id} to reach ({dst_x}, {dst_y}, {start_z})"
            );
            std::thread::sleep(Duration::from_millis(20));
        }

        // Logout Client 1 -> receives LogoutSuccess (0x7e) and Client 2 receives DeleteOb (0x12).
        send_logout(&mut c1);
        assert_eq!(c1.recv_until_opcode(0x7e)[0], 0x7e);
        let del2 = c2.recv_until_opcode(0x12);
        let mut dr2 = PacketReader::new(&del2);
        assert_eq!(dr2.read_d().unwrap(), c1_id);

        // Verify persisted moved position in WorldStore.
        {
            let st = store.lock().unwrap();
            let rec = st.character_by_id(i64::from(c1_id)).unwrap();
            assert_eq!(rec.loc_x, dst_x);
            assert_eq!(rec.loc_y, dst_y);
            assert_eq!(rec.loc_z, start_z);
        }

        let stats = server.stats();
        assert!(stats.tick_count > 0);
        assert_eq!(stats.online_players, 1);

        server.close();
        assert_eq!(server.stats().online_players, 0);
        assert_eq!(server.stats().connections, 0);
    }

    #[test]
    fn non_zero_xor_cipher_and_restart_to_lobby_work_end_to_end() {
        let temp = TempDirGuard::new("xor_restart");
        let (store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let admissions = SessionAdmissionBook::new();
        let xor_key = [0x94, 0x35, 0x00, 0x00, 0xA1, 0x6C, 0x54, 0x87];

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key,
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
        };

        let mut server = GameServer::start(opts, world_data, store, admissions).unwrap();
        let mut client = RawClient::connect(server.local_port(), xor_key);

        send_protocol_version(&mut client, 656);
        let init = client.recv_packet();
        assert_eq!(init[0], 0x00);
        assert_eq!(init[1], 0x01);
        assert_eq!(&init[2..10], &xor_key);
        client.enable_cipher();

        send_auth_login(&mut client, "xor_user_1", 0, 0);
        assert_eq!(client.recv_packet()[0], 0x13);
        send_create_char(&mut client, "XorHero", 4, 0, 53);
        assert_eq!(client.recv_packet()[0], 0x19);
        assert_eq!(client.recv_packet()[0], 0x13);
        send_char_selected(&mut client, 0);
        assert_eq!(client.recv_packet()[0], 0x15);
        send_enter_world(&mut client);
        assert_eq!(client.recv_packet()[0], 0x04);
        assert_eq!(client.recv_packet()[0], 0x1b);

        // Restart -> Restart (0x5f) + CharSelectInfo (0x13).
        client.send_packet(PacketWriter::new(0x46).finish(false));
        assert_eq!(client.recv_until_opcode(0x5f)[0], 0x5f);
        let lobby = client.recv_packet();
        assert_eq!(lobby[0], 0x13);

        server.close();
    }

    #[test]
    fn covers_char_create_errors_delete_stop_validate_whisper_stale_kick_and_bad_protocol() {
        let temp = TempDirGuard::new("edge_cases");
        let (store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
        };

        let mut server = GameServer::start(opts, world_data, Arc::clone(&store), admissions).unwrap();
        let port = server.local_port();

        // 1. Invalid protocol (-2) must disconnect cleanly.
        let mut bad_proto = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut bad_proto, -2);
        let mut eof_buf = [0u8; 4];
        assert_eq!(bad_proto.stream.read(&mut eof_buf).unwrap(), 0);

        // 2. EnterCharCreation, validation failures, create + delete.
        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "edge_user_1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);

        c1.send_packet(PacketWriter::new(0x0e).finish(false));
        assert_eq!(c1.recv_packet()[0], 0x17); // CharTemplates

        // Invalid starting class (race=0, class=53) -> fail(0).
        send_create_char(&mut c1, "BadClass", 0, 0, 53);
        let f0 = c1.recv_packet();
        assert_eq!(f0[0], 0x1a);
        assert_eq!(PacketReader::new(&f0).read_d().unwrap(), 0);

        // > 16 chars -> fail(3).
        send_create_char(&mut c1, "TooLongCharName17", 0, 0, 0);
        let f3 = c1.recv_packet();
        assert_eq!(f3[0], 0x1a);
        assert_eq!(PacketReader::new(&f3).read_d().unwrap(), 3);

        // Invalid chars -> fail(4).
        send_create_char(&mut c1, "Bad_Name!", 0, 0, 0);
        let f4 = c1.recv_packet();
        assert_eq!(f4[0], 0x1a);
        assert_eq!(PacketReader::new(&f4).read_d().unwrap(), 4);

        // Valid create, then duplicate name -> fail(2), then delete slot 0 -> 0 chars.
        send_create_char(&mut c1, "TempHero", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);

        send_create_char(&mut c1, "TempHero", 0, 0, 0);
        let f2 = c1.recv_packet();
        assert_eq!(f2[0], 0x1a);
        assert_eq!(PacketReader::new(&f2).read_d().unwrap(), 2);

        let mut del = PacketWriter::new(0x0c);
        del.write_d(0);
        c1.send_packet(del.finish(false));
        let after_del = c1.recv_packet();
        assert_eq!(after_del[0], 0x13);
        assert_eq!(PacketReader::new(&after_del).read_d().unwrap(), 0);

        // Create permanent hero & enter world.
        send_create_char(&mut c1, "EdgeHero1", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_char_selected(&mut c1, 0);
        assert_eq!(c1.recv_packet()[0], 0x15);
        send_enter_world(&mut c1);
        let ui1 = c1.recv_packet();
        assert_eq!(ui1[0], 0x04);
        let mut ur1 = PacketReader::new(&ui1);
        let (sx, sy, sz) = (ur1.read_d().unwrap(), ur1.read_d().unwrap(), ur1.read_d().unwrap());
        let _ = ur1.read_d().unwrap();
        let c1_id = ur1.read_d().unwrap();
        assert_eq!(c1.recv_packet()[0], 0x1b);

        // ItemsList popup request (0x0f).
        c1.send_packet(PacketWriter::new(0x0f).finish(false));
        let il_popup = c1.recv_until_opcode(0x1b);
        assert_eq!(PacketReader::new(&il_popup).read_h().unwrap(), 1);

        // ValidatePosition within tolerance -> accepted & echoed.
        let mut vp_ok = PacketWriter::new(0x48);
        vp_ok
            .write_d(sx + 50)
            .write_d(sy + 20)
            .write_d(sz)
            .write_d(1234)
            .write_d(0);
        c1.send_packet(vp_ok.finish(false));
        let vl1 = c1.recv_until_opcode(0x61);
        let mut vlr1 = PacketReader::new(&vl1);
        assert_eq!(vlr1.read_d().unwrap(), c1_id);
        assert_eq!(vlr1.read_d().unwrap(), sx + 50);

        // ValidatePosition way out of bounds (> 512) -> clamped back to server coords.
        let mut vp_far = PacketWriter::new(0x48);
        vp_far
            .write_d(sx + 5000)
            .write_d(sy)
            .write_d(sz)
            .write_d(1234)
            .write_d(0);
        c1.send_packet(vp_far.finish(false));
        let vl2 = c1.recv_until_opcode(0x61);
        let mut vlr2 = PacketReader::new(&vl2);
        assert_eq!(vlr2.read_d().unwrap(), c1_id);
        assert_eq!(vlr2.read_d().unwrap(), sx + 50);

        // StopMove -> echoes StopMove (0x47) and persists location.
        let mut sm = PacketWriter::new(0x36);
        sm.write_d(sx + 60)
            .write_d(sy + 30)
            .write_d(sz)
            .write_d(9000);
        c1.send_packet(sm.finish(false));
        let sm_reply = c1.recv_until_opcode(0x47);
        let mut smr = PacketReader::new(&sm_reply);
        assert_eq!(smr.read_d().unwrap(), c1_id);
        assert_eq!(smr.read_d().unwrap(), sx + 60);

        // Action self + DestCancel.
        send_action(&mut c1, c1_id, sx + 60, sy + 30, sz);
        assert_eq!(c1.recv_until_opcode(0xa6)[0], 0xa6);
        let mut dc = PacketWriter::new(0x37);
        dc.write_h(0);
        c1.send_packet(dc.finish(false));
        assert_eq!(c1.recv_until_opcode(0x2a)[0], 0x2a);

        // Client 2 logs in to receive whisper + observe stale-account kick.
        let mut c2 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "edge_user_2", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_create_char(&mut c2, "EdgeHero2", 0, 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x19);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_char_selected(&mut c2, 0);
        assert_eq!(c2.recv_packet()[0], 0x15);
        send_enter_world(&mut c2);
        assert_eq!(c2.recv_packet()[0], 0x04);
        assert_eq!(c2.recv_packet()[0], 0x1b);
        assert_eq!(c2.recv_until_opcode(0x03)[0], 0x03);

        // Private tell (kind = 2) from c1 -> EdgeHero2.
        send_speak(&mut c1, "Secret msg", CHAT_TELL, Some("EdgeHero2"));
        let tell2 = c2.recv_until_opcode(0x4a);
        let mut tr2 = PacketReader::new(&tell2);
        assert_eq!(tr2.read_d().unwrap(), c1_id);
        assert_eq!(tr2.read_d().unwrap(), CHAT_TELL);
        assert_eq!(tr2.read_s().unwrap(), "EdgeHero1");
        assert_eq!(tr2.read_s().unwrap(), "Secret msg");

        // Stale login for same account ("EDGE_USER_1") kicks c1 and broadcasts DeleteOb to c2.
        let mut c1_dup = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1_dup, 656);
        assert_eq!(c1_dup.recv_packet()[0], 0x00);
        send_auth_login(&mut c1_dup, "EDGE_USER_1", 0, 0);
        assert_eq!(c1_dup.recv_packet()[0], 0x13);
        assert_eq!(c2.recv_until_opcode(0x12)[0], 0x12);

        server.close();
    }

    #[test]
    fn rejects_extreme_i32_bounds_and_clamps_stop_move_teleports_without_panic() {
        let temp = TempDirGuard::new("bounds_and_stop_clamp");
        let (store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
        };

        let mut server = GameServer::start(opts, world_data, Arc::clone(&store), admissions).unwrap();
        let port = server.local_port();

        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "bounds_user_1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_create_char(&mut c1, "BoundsHero", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_char_selected(&mut c1, 0);
        assert_eq!(c1.recv_packet()[0], 0x15);
        send_enter_world(&mut c1);
        let ui = c1.recv_packet();
        assert_eq!(ui[0], 0x04);
        let mut ur = PacketReader::new(&ui);
        let (sx, sy, sz) = (ur.read_d().unwrap(), ur.read_d().unwrap(), ur.read_d().unwrap());
        let _ = ur.read_d().unwrap();
        let c1_id = ur.read_d().unwrap();
        assert_eq!(c1.recv_packet()[0], 0x1b);

        // Out-of-bounds MoveToLocation, StopMove, and ValidatePosition with i32::MIN / i32::MAX
        // must return ActionFailed (0x25) without overflow or mutex poisoning.
        for &(bx, by, bz) in &[
            (i32::MIN, 0, 0),
            (0, i32::MIN, 0),
            (0, 0, i32::MIN),
            (i32::MAX, i32::MAX, i32::MAX),
        ] {
            send_move_to_location(&mut c1, bx, by, bz, sx, sy, sz);
            assert_eq!(c1.recv_until_opcode(0x25)[0], 0x25);

            let mut sm_bad = PacketWriter::new(0x36);
            sm_bad.write_d(bx).write_d(by).write_d(bz).write_d(0);
            c1.send_packet(sm_bad.finish(false));
            assert_eq!(c1.recv_until_opcode(0x25)[0], 0x25);

            let mut vp_bad = PacketWriter::new(0x48);
            vp_bad.write_d(bx).write_d(by).write_d(bz).write_d(0).write_d(0);
            c1.send_packet(vp_bad.finish(false));
            assert_eq!(c1.recv_until_opcode(0x25)[0], 0x25);
        }

        // StopMove teleport attempt (+5000 units) within world bounds must be clamped to server pos.
        let mut sm_far = PacketWriter::new(0x36);
        sm_far
            .write_d(sx + 5000)
            .write_d(sy)
            .write_d(sz)
            .write_d(1000);
        c1.send_packet(sm_far.finish(false));
        let sm_reply = c1.recv_until_opcode(0x47);
        let mut smr = PacketReader::new(&sm_reply);
        assert_eq!(smr.read_d().unwrap(), c1_id);
        assert_eq!(smr.read_d().unwrap(), sx);
        assert_eq!(smr.read_d().unwrap(), sy);
        assert_eq!(smr.read_d().unwrap(), sz);

        // Subsequent valid MoveToLocation still succeeds cleanly.
        send_move_to_location(&mut c1, sx + 30, sy + 20, sz, sx, sy, sz);
        let mv = c1.recv_until_opcode(0x01);
        let mut mvr = PacketReader::new(&mv);
        assert_eq!(mvr.read_d().unwrap(), c1_id);
        assert_eq!(mvr.read_d().unwrap(), sx + 30);
        assert_eq!(mvr.read_d().unwrap(), sy + 20);

        server.close();
    }

    #[test]
    fn non_auto_create_rejects_unknown_account_and_allows_existing_account() {
        let temp = TempDirGuard::new("no_auto_create");
        let (mut store_init, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store_init.ensure_account("known_user", "pw").unwrap();
        let store = Arc::new(Mutex::new(store_init));
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let admissions = SessionAdmissionBook::new();
        admissions.register("missing_user".to_string(), 101, 202, 1);
        admissions.register("known_user".to_string(), 303, 404, 1);

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: false,
            allow_direct_zero_auth: false,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
        };

        let mut server = GameServer::start(opts, world_data, store, admissions).unwrap();
        let port = server.local_port();

        let mut c_missing = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c_missing, 656);
        assert_eq!(c_missing.recv_packet()[0], 0x00);
        send_auth_login(&mut c_missing, "missing_user", 101, 202);
        let mut eof_buf = [0u8; 4];
        assert_eq!(c_missing.stream.read(&mut eof_buf).unwrap(), 0);

        let mut c_known = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c_known, 656);
        assert_eq!(c_known.recv_packet()[0], 0x00);
        send_auth_login(&mut c_known, "known_user", 303, 404);
        assert_eq!(c_known.recv_packet()[0], 0x13);

        server.close();
    }

    #[test]
    fn speak_ignores_disallowed_channels_and_char_select_populates_hair_slot() {
        let temp = TempDirGuard::new("speak_and_slot16");
        let (store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
        };

        let mut server = GameServer::start(opts, world_data, Arc::clone(&store), admissions).unwrap();
        let port = server.local_port();

        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "chan_user_1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_create_char(&mut c1, "ChanHero", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_char_selected(&mut c1, 0);
        assert_eq!(c1.recv_packet()[0], 0x15);
        send_enter_world(&mut c1);
        assert_eq!(c1.recv_packet()[0], 0x04);
        assert_eq!(c1.recv_packet()[0], 0x1b);

        // Disallowed channels (announcement=10, hero=17) must be dropped without echoing Speak,
        // while subsequent ALL (0) arrives cleanly.
        send_speak(&mut c1, "fake announcement", 10, None);
        send_speak(&mut c1, "fake hero", 17, None);
        send_speak(&mut c1, "real all", 0, None);
        let sp = c1.recv_until_opcode(0x4a);
        let mut spr = PacketReader::new(&sp);
        let _ = spr.read_d().unwrap();
        assert_eq!(spr.read_d().unwrap(), 0);
        let _ = spr.read_s().unwrap();
        assert_eq!(spr.read_s().unwrap(), "real all");

        // Verify build_char_select_packet populates paperdoll_ids[15] and paperdoll_self_ids[15]
        // from paperdoll slot 16.
        {
            let mut st = store.lock().unwrap();
            st.ensure_account("slot16_user", "").unwrap();
            let created = st
                .create_character(NewCharacterSpec {
                    username: "slot16_user".to_string(),
                    name: "HairSlotHero".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 1,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 40.0,
                    max_cp: 40.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![NewItemSpec {
                        self_id: 6845,
                        name: "Cat Ear".to_string(),
                        amount: 1,
                        equipped: true,
                        slot: 16,
                        class1: 1,
                        class2: 1,
                    }],
                })
                .unwrap();
            let pkt = build_char_select_packet("slot16_user", &st);
            let mut r = PacketReader::new(&pkt);
            assert_eq!(r.opcode(), Some(0x13));
            assert_eq!(r.read_d().unwrap(), 1);
            assert_eq!(r.read_s().unwrap(), "HairSlotHero");
            assert_eq!(r.read_d().unwrap(), created.id as i32);
            assert_eq!(r.read_s().unwrap(), "slot16_user");
            for _ in 0..10 {
                let _ = r.read_d().unwrap();
            }
            let _hp = r.read_f().unwrap();
            let _mp = r.read_f().unwrap();
            for _ in 0..13 {
                let _ = r.read_d().unwrap();
            }
            let mut pids = [0i32; 16];
            for pid in &mut pids {
                *pid = r.read_d().unwrap();
            }
            let mut psids = [0i32; 16];
            for psid in &mut psids {
                *psid = r.read_d().unwrap();
            }
            assert_eq!(pids[15], created.items[0].id as i32);
            assert_eq!(psids[15], 6845);
        }

        server.close();
    }

    #[test]
    fn open_rejects_excess_connections_and_enforces_configured_protocol() {
        let temp = TempDirGuard::new("max_conn_and_proto");
        let (store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        let store = Arc::new(Mutex::new(store));
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 746,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: false,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
        };

        let mut server = GameServer::start(opts, world_data, store, admissions).unwrap();
        let port = server.local_port();

        // Configured protocol (746) succeeds while default 656 is rejected.
        let mut c_default = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c_default, DEFAULT_PROTOCOL);
        let mut eof_buf = [0u8; 4];
        assert_eq!(c_default.stream.read(&mut eof_buf).unwrap(), 0);

        let mut c_configured = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c_configured, 746);
        assert_eq!(c_configured.recv_packet()[0], 0x00);
        drop(c_configured);

        // Wait for async TCP teardown of `c_configured` before filling to MAX_GAME_CONNECTIONS.
        let drain_deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < drain_deadline {
            if server.runtime.state.lock().unwrap().sessions.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }

        // At MAX_GAME_CONNECTIONS, a new NetEvent::Open is rejected without growing sessions.
        {
            let mut st = server.runtime.state.lock().unwrap();
            assert!(st.sessions.is_empty());
            for i in 0..MAX_GAME_CONNECTIONS {
                st.sessions
                    .insert(100_000 + i as u64, ConnSession::new([0u8; 8]));
            }
            assert_eq!(st.sessions.len(), MAX_GAME_CONNECTIONS);
        }
        server.runtime.handle_event(NetEvent::Open {
            conn_id: 999_999,
            remote_addr: "127.0.0.1".to_string(),
            remote_port: 12345,
        });
        {
            let st = server.runtime.state.lock().unwrap();
            assert_eq!(st.sessions.len(), MAX_GAME_CONNECTIONS);
            assert!(!st.sessions.contains_key(&999_999));
        }

        server.close();
    }
}
