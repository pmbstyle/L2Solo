//! C4 Four Sepulchers (Imperial Tomb / Shadow of Halisha) dynamic runtime.
//!
//! Public reference: https://l2hub.info/c4/quests/620-four-goblets
//!
//! Static entrance keepers (`13189..=13192`) and transit ghosts (`8454`, `13187`, `13188`)
//! spawn once at boot from `data/Npcs/Spawns/c4_four_sepulchers.json`. All combat room
//! waves, triggerboxes, keyboxes, locks, Shadow of Halisha bosses, and treasure boxes
//! spawn dynamically per active wing run and are cleaned up on exit, wipe, party disband,
//! or hourly cooldown reset.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use l2_c4_protocol::door_packets::encode_door_status_update;
use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_delete_ob, encode_speak,
};
use l2_hot_world_core::{EntitySpec, HotWorldEngine, FLAG_ALIVE, FLAG_HOSTILE, FLAG_NPC, FLAG_RAID_BOSS};
use l2_sim_clock::SimClock;
use l2_spatial_core::SpatialGrid2D;

use crate::data_loader::{LoadedWorldData, NpcSpawnArea, NpcSpawnDef, NpcTerritoryBound};
use crate::persistence::{AddItemSpec, WorldStore};

use super::aoi::{notify_npc_spawned_to_nearby, refresh_all_aoi};
use super::items::refresh_actor_equipment_and_stats;
use super::npc_dialog::send_npc_html;
use super::npc_world::{sample_territory_point, NpcInstance, NpcWorld};
use super::session::queue_send;
use super::{ConnPhase, GameRuntime, OutboundCmd, WorldState, DEFAULT_AOI_RADIUS};

pub(super) const ITEM_ENTRANCE_PASS: u32 = 7075; // Entrance Pass to the Sepulcher
pub(super) const ITEM_CHAPEL_KEY: u32 = 7260; // Chapel Key
pub(super) const ITEM_USED_PASS: u32 = 7261; // Used Grave Pass
pub(super) const ITEM_GOBLET_ALECTIA: u32 = 7256;
pub(super) const ITEM_GOBLET_TISHAS: u32 = 7257;
pub(super) const ITEM_GOBLET_MEKARA: u32 = 7258;
pub(super) const ITEM_GOBLET_MORIGUL: u32 = 7259;

pub(super) const NPC_WIGOTH_GHOST_B: u32 = 8454;
pub(super) const NPC_EL_LORD_CHAMBER_GHOST: u32 = 13187;
pub(super) const NPC_EL_CHAMBER_GHOST: u32 = 13188;
pub(super) const NPC_KEYBOX_BASIC: u32 = 8455;
pub(super) const NPC_HALISHA_TREASUREBOX: u32 = 13091;

pub(super) const SEPULCHER_MIN_PARTY_SIZE: usize = 4;
pub(super) const SEPULCHER_ENTRY_RANGE: f64 = 1000.0;
pub(super) const SEPULCHER_HUB_COORDS: (i32, i32, i32) = (178_292, -85_577, -7_200);
pub(super) const IMPERIAL_TOMB_OUTER_COORDS: (i32, i32, i32) = (169_589, -91_293, -2_896);
pub(super) const WALL_OF_ARGOS_COORDS: (i32, i32, i32) = (164_304, -47_600, -3_507);

const SEPULCHER_AGGRO_GRACE_MS: u64 = 3_000;
const SEPULCHER_TICK_INTERVAL_MS: i64 = 1_000;
const SEPULCHER_MAX_RUN_MS: i64 = 55 * 60 * 1_000;
const SEPULCHER_GOBLET_AWARD_RANGE: f64 = 2_000.0;
const NPC_INTERACT_RANGE_3D: f64 = 300.0;
const NUM_WINGS: usize = 4;
const COMBAT_ROOMS: usize = 5;
const BOSS_STAGE: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SepulcherPhase {
    /// Minutes `:00..:05` — eligible parties may enter vacant wings.
    Entry,
    /// Minutes `:05..:55` — active runs progress through rooms 1..6.
    Attack,
    /// Minutes `:55..:60` — reset & eject window before next hour.
    Cooldown,
}

#[derive(Clone, Copy, Debug)]
struct WingDef {
    key: &'static str,
    ordinal: &'static str,
    name: &'static str,
    keeper_id: u32,
    doors: [u32; 6],
    triggerboxes: [u32; 5],
    /// Keybox spawned on clearing rooms `0..=3` (room 4 Dukes spawns its lock directly).
    keyboxes: [u32; 4],
    locks: [u32; 5],
    entry_coords: (i32, i32, i32),
    room_centers: [(i32, i32, i32); 6],
    boss_coords: (i32, i32, i32),
}

const WINGS: [WingDef; NUM_WINGS] = [
    WingDef {
        key: "conquerors",
        ordinal: "1st",
        name: "Conquerors' Sepulcher",
        keeper_id: 13189,
        doors: [25150011, 25150012, 25150013, 25150014, 25150015, 25150016],
        triggerboxes: [8468, 8469, 8470, 8471, 8472],
        keyboxes: [NPC_KEYBOX_BASIC, 8456, 8457, 8458],
        locks: [13193, 13194, 13195, 13196, 13197],
        entry_coords: (181_650, -85_579, -7_216),
        room_centers: [
            (182_074, -85_579, -7_216),
            (183_868, -85_577, -7_216),
            (185_681, -85_573, -7_216),
            (187_498, -85_566, -7_216),
            (189_306, -85_571, -7_216),
            (191_225, -85_575, -7_184),
        ],
        boss_coords: (191_544, -85_575, -7_184),
    },
    WingDef {
        key: "lords",
        ordinal: "2nd",
        name: "Emperors' Sepulcher",
        keeper_id: 13190,
        doors: [25150001, 25150002, 25150003, 25150004, 25150005, 25150006],
        triggerboxes: [8473, 8474, 8475, 8476, 8477],
        keyboxes: [NPC_KEYBOX_BASIC, 8459, 8460, 8461],
        locks: [13198, 13199, 13200, 13201, 13202],
        entry_coords: (179_880, -88_968, -7_216),
        room_centers: [
            (180_375, -88_968, -7_216),
            (182_151, -88_962, -7_216),
            (183_960, -88_964, -7_216),
            (185_792, -88_966, -7_216),
            (187_625, -88_953, -7_216),
            (189_520, -88_962, -7_184),
        ],
        boss_coords: (189_801, -88_965, -7_184),
    },
    WingDef {
        key: "savants",
        ordinal: "3rd",
        name: "Great Sages' Sepulcher",
        keeper_id: 13191,
        doors: [25150031, 25150032, 25150033, 25150034, 25150035, 25150036],
        triggerboxes: [8478, 8479, 8480, 8481, 8482],
        keyboxes: [NPC_KEYBOX_BASIC, 8462, 8463, 8464],
        locks: [13203, 13204, 13205, 13206, 13207],
        entry_coords: (173_218, -86_200, -7_216),
        room_centers: [
            (173_218, -85_703, -7_216),
            (173_206, -83_929, -7_216),
            (173_208, -82_085, -7_216),
            (173_191, -80_290, -7_216),
            (173_198, -78_465, -7_216),
            (173_185, -76_555, -7_184),
        ],
        boss_coords: (173_193, -76_299, -7_184),
    },
    WingDef {
        key: "magistrates",
        ordinal: "4th",
        name: "Judges' Sepulcher",
        keeper_id: 13192,
        doors: [25150021, 25150022, 25150023, 25150024, 25150025, 25150026],
        triggerboxes: [8483, 8484, 8485, 8486, 8487],
        keyboxes: [NPC_KEYBOX_BASIC, 8465, 8466, 8467],
        locks: [13208, 13209, 13210, 13211, 13212],
        entry_coords: (175_601, -82_350, -7_216),
        room_centers: [
            (175_601, -81_905, -7_216),
            (175_619, -80_094, -7_216),
            (175_608, -78_268, -7_216),
            (175_588, -76_472, -7_216),
            (175_594, -74_655, -7_216),
            (175_586, -72_743, -7_184),
        ],
        boss_coords: (175_610, -72_453, -7_184),
    },
];

const HALISHA_BOSSES: [(u32, u32); 4] = [
    (10339, ITEM_GOBLET_ALECTIA),
    (10342, ITEM_GOBLET_TISHAS),
    (10346, ITEM_GOBLET_MEKARA),
    (10349, ITEM_GOBLET_MORIGUL),
];

/// Active runtime state for one occupied Four Sepulchers wing.
#[derive(Clone, Debug)]
pub(super) struct SepulcherRun {
    pub party_id: u64,
    pub members: Vec<i64>,
    pub deadline_ms: i64,
    /// `0..=4` for Barons..Dukes combat chambers, `5` for Halisha boss chamber.
    pub stage: usize,
    /// Selected wave variant (`1..=3` depending on room) once triggerbox is activated.
    pub wave_variant: Option<u8>,
    /// Current sub-stage within room (`0` for single-stage rooms; `0..=2` for `b1..b3`; `0..=1` for `e -> boss_e`).
    pub wave_substage: u8,
    pub trigger_npc_id: Option<u32>,
    pub keybox_npc_id: Option<u32>,
    pub lock_npc_id: Option<u32>,
    pub boss_npc_id: Option<u32>,
    pub boss_self_id: Option<u32>,
    pub boss_killed: bool,
    pub exit_ghost_npc_id: Option<u32>,
    pub wave_alive: HashSet<u32>,
    pub spawned_npcs: Vec<u32>,
}

#[derive(Default)]
pub(super) struct SepulcherState {
    pub wings: [Option<SepulcherRun>; NUM_WINGS],
    pub npc_to_wing: HashMap<u32, usize>,
    pub pending_wipe_exits: Vec<usize>,
    pub pending_key_confiscations: Vec<i64>,
    pub pending_keybox_checks: Vec<usize>,
    pub next_tick_ms: i64,
    pub aoi_radius: f64,
    pub show_monster_level: bool,
    /// Optional deterministic clock override for tests.
    pub clock_override_ms: Option<i64>,
}

impl SepulcherState {
    #[inline]
    fn eff_aoi_radius(&self) -> f64 {
        if self.aoi_radius > 0.0 {
            self.aoi_radius
        } else {
            DEFAULT_AOI_RADIUS
        }
    }
    pub(super) fn wing_for_party(&self, party_id: u64) -> Option<usize> {
        self.wings
            .iter()
            .position(|w| w.as_ref().is_some_and(|r| r.party_id == party_id))
    }

    pub(super) fn wing_for_char(&self, char_id: i64) -> Option<usize> {
        self.wings
            .iter()
            .position(|w| w.as_ref().is_some_and(|r| r.members.contains(&char_id)))
    }
}

/// Computes the C4 hourly Four Sepulchers phase from UTC epoch milliseconds:
/// `:00..:05` entry, `:05..:55` attack/run, `:55..:60` cooldown/reset.
pub(super) fn phase_at(epoch_ms: i64) -> SepulcherPhase {
    let sec_in_hour = epoch_ms.div_euclid(1_000).rem_euclid(3_600);
    if sec_in_hour < 5 * 60 {
        SepulcherPhase::Entry
    } else if sec_in_hour < 55 * 60 {
        SepulcherPhase::Attack
    } else {
        SepulcherPhase::Cooldown
    }
}

/// Computes the end-of-attack deadline (`:55:00`) for a run started at `entered_at_ms`.
fn hour_run_deadline_ms(entered_at_ms: i64) -> i64 {
    let hour_start = entered_at_ms - entered_at_ms.rem_euclid(3_600 * 1_000);
    let candidate = hour_start.saturating_add(55 * 60 * 1_000);
    if candidate > entered_at_ms {
        candidate
    } else {
        entered_at_ms.saturating_add(SEPULCHER_MAX_RUN_MS)
    }
}

fn now_epoch_ms(state: &WorldState) -> i64 {
    state
        .sim
        .sepulchers
        .clock_override_ms
        .unwrap_or_else(|| state.epoch_now_ms())
}

fn wing_by_keeper(npc_self_id: u32) -> Option<usize> {
    WINGS.iter().position(|w| w.keeper_id == npc_self_id)
}

fn is_triggerbox_id(npc_self_id: u32) -> bool {
    WINGS
        .iter()
        .any(|w| w.triggerboxes.contains(&npc_self_id))
}

fn is_keybox_id(npc_self_id: u32) -> bool {
    WINGS.iter().any(|w| w.keyboxes.contains(&npc_self_id))
}

fn is_lock_id(npc_self_id: u32) -> bool {
    WINGS.iter().any(|w| w.locks.contains(&npc_self_id))
}

pub(super) fn allows_sepulcher_kill_rewards(self_id: u32) -> bool {
    goblet_for_halisha(self_id).is_some()
        || (13047..=13054).contains(&self_id)
        || self_id == NPC_HALISHA_TREASUREBOX
}

fn goblet_for_halisha(self_id: u32) -> Option<u32> {
    HALISHA_BOSSES
        .iter()
        .find(|&&(bid, _)| bid == self_id)
        .map(|&(_, gid)| gid)
}

fn dist_3d_sq(ax: f32, ay: f32, az: f32, bx: f32, by: f32, bz: f32) -> f64 {
    let dx = f64::from(ax) - f64::from(bx);
    let dy = f64::from(ay) - f64::from(by);
    let dz = f64::from(az) - f64::from(bz);
    dx * dx + dy * dy + dz * dz
}

fn is_player_blocked(state: &WorldState, conn_id: u64, char_id: i64, now_wall_ms: u64) -> bool {
    let Some(s) = state.sessions.get(&conn_id) else {
        return true;
    };
    if s.phase != ConnPhase::InWorld {
        return true;
    }
    let Some(actor) = s.actor.as_ref() else {
        return true;
    };
    let Some(psnap) = state.hot_world.get_entity(char_id as u32) else {
        return true;
    };
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return true;
    }
    s.combat.active_cast.is_some()
        || s.combat.swing_end_ms > now_wall_ms
        || actor.seated
        || actor.private_store_type != 0
        || s.active_trade.is_some()
        || s.active_merchant_trade.is_some()
        || s.active_enchant_item.is_some()
        || s.fishing.is_some()
        || s.in_rift
        || super::olympiad::is_in_active_olympiad_match(state, char_id)
        || super::olympiad::is_assigned_to_olympiad_match(state, char_id)
        || super::olympiad::is_in_olympiad_prep(state, char_id)
        || super::siege::active_siege_participant(
            state,
            actor.clan_id,
            f64::from(psnap.x),
            f64::from(psnap.y),
            f64::from(psnap.z),
        )
        .is_some()
        || state.arena_duel.as_ref().is_some_and(|d| d.char_id == char_id)
}

fn is_npc_alive_and_near_3d(
    state: &WorldState,
    player_id: u32,
    npc_object_id: u32,
    npc_self_id: u32,
    max_range_3d: f64,
) -> bool {
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return false;
    };
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return false;
    }
    let Some(npc) = state.npc_world.npcs.get(&npc_object_id) else {
        return false;
    };
    if npc.dead || npc.template.self_id != npc_self_id {
        return false;
    }
    let Some(nsnap) = state.hot_world.get_entity(npc_object_id) else {
        return false;
    };
    if (nsnap.flags & FLAG_ALIVE) == 0 {
        return false;
    }
    dist_3d_sq(psnap.x, psnap.y, psnap.z, nsnap.x, nsnap.y, nsnap.z)
        <= max_range_3d * max_range_3d
}

fn wing_has_online_living_member(state: &WorldState, members: &[i64]) -> bool {
    members.iter().any(|&mid| {
        state.char_to_conn.contains_key(&mid)
            && state
                .hot_world
                .get_entity(mid as u32)
                .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0)
    })
}

fn is_static_sepulcher_npc(self_id: u32) -> bool {
    matches!(
        self_id,
        NPC_WIGOTH_GHOST_B
            | NPC_EL_LORD_CHAMBER_GHOST
            | NPC_EL_CHAMBER_GHOST
            | 13189
            | 13190
            | 13191
            | 13192
    )
}

/// Spawns only the 7 static Four Sepulchers entrance keepers and transit ghosts at boot.
/// Normalizes keepers/ghosts to `kind = "Citizen"` locally so players can interact with
/// them without attacking even if an upstream template marks them as `Monster`.
pub(super) fn spawn_static_sepulcher_npcs(
    world_data: &LoadedWorldData,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
) -> usize {
    let mut spawned = 0usize;
    for area in &world_data.sepulcher_spawns {
        if !area.self_id.starts_with("sepulcher_static:") {
            continue;
        }
        for def in &area.spawns {
            if !is_static_sepulcher_npc(def.self_id) {
                continue;
            }
            let Some(pt) = def.coords.first() else {
                continue;
            };
            let base = world_data
                .npc_templates
                .get(&def.self_id)
                .cloned()
                .unwrap_or_else(|| {
                    Arc::new(super::rift::synthetic_npc_template(
                        def.self_id,
                        &def.name,
                        "",
                        "Citizen",
                    ))
                });
            let tmpl = if base.is_attackable() {
                let mut cloned = (*base).clone();
                cloned.kind = "Citizen".to_string();
                cloned.hostile = false;
                Arc::new(cloned)
            } else {
                base
            };
            let npc_id = npc_world.allocate_id();
            let max_hp = tmpl.effective_max_hp() as f32;
            let spec = EntitySpec {
                entity_id: npc_id,
                flags: FLAG_ALIVE | FLAG_NPC,
                hp: max_hp,
                max_hp,
                mp: tmpl.max_mp as f32,
                max_mp: tmpl.max_mp as f32,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: pt.loc_x as f32,
                y: pt.loc_y as f32,
                z: pt.loc_z as f32,
                move_speed: tmpl.walk_spd as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            };
            if hot_world.upsert_entity(spec).is_err() {
                continue;
            }
            aoi_grid.upsert(npc_id, f64::from(pt.loc_x), f64::from(pt.loc_y));
            npc_world.npcs.insert(
                npc_id,
                NpcInstance {
                    id: npc_id,
                    template: tmpl,
                    blueprint: None,
                    head: pt.head,
                    dead: false,
                    state_run: false,
                    show_summon_animation: false,
                    state_attack: false,
                    combat: None,
                    spoil: None,
                    sown: None,
                    home_x: pt.loc_x,
                    home_y: pt.loc_y,
                    home_z: pt.loc_z,
                },
            );
            spawned += 1;
        }
    }
    spawned
}

fn find_area<'a>(world_data: &'a LoadedWorldData, area_id: &str) -> Option<&'a NpcSpawnArea> {
    world_data
        .sepulcher_spawns
        .iter()
        .find(|a| a.self_id == area_id)
}

fn wave_area_id(wing_idx: usize, stage: usize, variant: u8, substage: u8) -> Option<String> {
    let w = WINGS.get(wing_idx)?;
    let suffix = match (stage, substage) {
        (0, 0) => format!("type{variant}_a"),
        (1, 0) => format!("type{variant}_b1"),
        (1, 1) => format!("type{variant}_b2"),
        (1, 2) => format!("type{variant}_b3"),
        (2, 0) => format!("type{variant}_c"),
        (3, 0) => format!("type{variant}_d"),
        (4, 0) => format!("type{variant}_e"),
        (4, 1) => format!("type{variant}_boss_e"),
        _ => return None,
    };
    Some(format!(
        "sepulcher:{}:r{:02}:{}_{}",
        w.key,
        stage + 1,
        w.ordinal,
        suffix
    ))
}

fn max_variants_for_room(stage: usize) -> u8 {
    match stage {
        0 | 3 => 3,
        1 | 2 | 4 => 2,
        _ => 1,
    }
}

fn set_wing_door_open(
    state: &mut WorldState,
    door_id: u32,
    open: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    state.geodata.set_sepulcher_door_open(door_id, open);
    let mut pkt_and_oid = None;
    for door in state.npc_world.clan_hall_doors.values_mut() {
        if door.door_id == door_id {
            door.open = open;
            let max_hp = door.max_hp.clamp(0, i64::from(i32::MAX)) as i32;
            let pkt = encode_door_status_update(
                door.object_id as i32,
                open,
                0,
                false,
                door.door_id as i32,
                max_hp,
                max_hp,
            );
            pkt_and_oid = Some((door.object_id, pkt));
            break;
        }
    }
    if let Some((oid, pkt)) = pkt_and_oid {
        for (&cid, session) in state.sessions.iter_mut() {
            if session.phase != ConnPhase::InWorld || !session.known_ch_doors.contains(&oid) {
                continue;
            }
            if let Some(framed) = session.frame_outbound(&pkt) {
                outbound.push(OutboundCmd::Send(cid, framed));
            }
        }
    }
}

fn close_all_wing_doors(state: &mut WorldState, wing_idx: usize, outbound: &mut Vec<OutboundCmd>) {
    for door_id in WINGS[wing_idx].doors {
        set_wing_door_open(state, door_id, false, outbound);
    }
}

fn broadcast_wing_msg(state: &mut WorldState, members: &[i64], text: &str, outbound: &mut Vec<OutboundCmd>) {
    let pkt = encode_speak(0, 0, "Four Sepulchers", text);
    for &char_id in members {
        if let Some(&conn_id) = state.char_to_conn.get(&char_id) {
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
    }
}

fn move_char_to(
    state: &mut WorldState,
    char_id: i64,
    dest: (i32, i32, i32),
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(&conn_id) = state.char_to_conn.get(&char_id) else {
        return false;
    };
    let entity_id = char_id as u32;
    if state.hot_world.get_entity(entity_id).is_none() {
        return false;
    }
    let _ = state.hot_world.stop_movement(entity_id);
    if !state
        .hot_world
        .set_position(entity_id, dest.0 as f32, dest.1 as f32, dest.2 as f32)
    {
        return false;
    }
    state
        .aoi_grid
        .upsert(entity_id, f64::from(dest.0), f64::from(dest.1));
    super::fishing::cancel_fishing(state, conn_id, "", outbound);
    super::trade::cancel_active_trade_for_char(state, char_id, outbound);
    let head = state
        .sessions
        .get_mut(&conn_id)
        .map(|session| {
            session.player_approach = None;
            session.skill_approach = None;
            session.pickup_approach = None;
            session.target_id = None;
            session.combat.reset();
            session.active_npc_talk = None;
            session.active_npc_shop = None;
            session.active_npc_sell_shop = None;
            session.active_warehouse = None;
            session.active_multisell = None;
            session.active_merchant_trade = None;
            session.active_enchant_item = None;
            session.actor.as_ref().map_or(0, |a| a.head)
        })
        .unwrap_or(0);
    super::teleport::begin_outbound_teleport(
        state,
        conn_id,
        char_id,
        dest.0,
        dest.1,
        dest.2,
        head,
        false,
        outbound,
    );
    true
}

fn despawn_npc_ids(state: &mut WorldState, npc_ids: &[u32], outbound: &mut Vec<OutboundCmd>) {
    for &npc_id in npc_ids {
        state.sim.sepulchers.npc_to_wing.remove(&npc_id);
        state.npc_world.remove_npc_runtime_state(npc_id);
        state.hot_world.remove_entity(npc_id);
        state.aoi_grid.remove(npc_id);
        let del_pkt = encode_delete_ob(npc_id as i32);
        let npc_i32 = npc_id as i32;
        for (&cid, session) in state.sessions.iter_mut() {
            if session.target_id == Some(npc_i32) {
                session.target_id = None;
            }
            if session.combat.repeat_target_id == Some(npc_id) {
                session.combat.repeat_target_id = None;
            }
            if session.known_npcs.remove(&npc_id) {
                if let Some(framed) = session.frame_outbound(&del_pkt) {
                    outbound.push(OutboundCmd::Send(cid, framed));
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_sepulcher_npc(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    wing_idx: usize,
    self_id: u32,
    fallback_name: &str,
    force_non_attackable: bool,
    x: i32,
    y: i32,
    z: i32,
    head: i32,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<u32> {
    let base = world_data
        .npc_templates
        .get(&self_id)
        .cloned()
        .unwrap_or_else(|| {
            Arc::new(super::rift::synthetic_npc_template(
                self_id,
                fallback_name,
                "",
                if force_non_attackable {
                    "Citizen"
                } else {
                    "Monster"
                },
            ))
        });
    let tmpl = if force_non_attackable && base.is_attackable() {
        let mut cloned = (*base).clone();
        cloned.kind = "Citizen".to_string();
        cloned.hostile = false;
        Arc::new(cloned)
    } else {
        base
    };
    let npc_id = state.npc_world.allocate_id();
    let max_hp = tmpl.effective_max_hp() as f32;
    let now_u64 = state.wall_clock.now_ms();
    let mut flags = FLAG_ALIVE | FLAG_NPC;
    if !force_non_attackable && tmpl.hostile {
        flags |= FLAG_HOSTILE;
    }
    if tmpl.raid_boss {
        flags |= FLAG_RAID_BOSS;
    }
    let aggro_radius = if !force_non_attackable && tmpl.hostile {
        world_data
            .npc_aggro_ranges
            .get(&self_id)
            .copied()
            .unwrap_or(300.0)
    } else {
        0.0
    };
    let spec = EntitySpec {
        entity_id: npc_id,
        flags,
        hp: max_hp,
        max_hp,
        mp: tmpl.max_mp as f32,
        max_mp: tmpl.max_mp as f32,
        cp: 0.0,
        max_cp: 0.0,
        hp_regen: 0.0,
        mp_regen: 0.0,
        cp_regen: 0.0,
        x: x as f32,
        y: y as f32,
        z: z as f32,
        move_speed: tmpl.walk_spd as f32,
        aggro_radius,
        aggro_eligible_at_ms: now_u64.saturating_add(SEPULCHER_AGGRO_GRACE_MS),
        lod_tier: 0,
    };
    if state.hot_world.upsert_entity(spec).is_err() {
        return None;
    }
    state.aoi_grid.upsert(npc_id, f64::from(x), f64::from(y));
    state.npc_world.npcs.insert(
        npc_id,
        NpcInstance {
            id: npc_id,
            template: tmpl,
            blueprint: None,
            head,
            dead: false,
            state_run: false,
            show_summon_animation: false,
            state_attack: false,
            combat: None,
            spoil: None,
            sown: None,
            home_x: x,
            home_y: y,
            home_z: z,
        },
    );
    state.sim.sepulchers.npc_to_wing.insert(npc_id, wing_idx);
    if let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() {
        run.spawned_npcs.push(npc_id);
    }
    notify_npc_spawned_to_nearby(
        state,
        npc_id,
        f64::from(x),
        f64::from(y),
        aoi_radius,
        show_monster_level,
        outbound,
    );
    Some(npc_id)
}

#[allow(clippy::too_many_arguments)]
fn spawn_area_def_instances(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    wing_idx: usize,
    def: &NpcSpawnDef,
    bounds: &[NpcTerritoryBound],
    force_non_attackable: bool,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Vec<u32> {
    let count = def.total.max(1) as usize;
    let mut spawned = Vec::with_capacity(count);
    for idx in 0..count {
        let (x, y, z, head) = if let Some(pt) = def.coords.get(idx).or_else(|| def.coords.first()) {
            (pt.loc_x, pt.loc_y, pt.loc_z, pt.head)
        } else if !bounds.is_empty() {
            let (px, py, pz) =
                sample_territory_point(bounds, Some(&mut state.geodata), &mut state.npc_world.rng);
            (px, py, pz, (state.npc_world.rng.next_u64() % 65_536) as i32)
        } else {
            continue;
        };
        if let Some(nid) = spawn_sepulcher_npc(
            world_data,
            state,
            wing_idx,
            def.self_id,
            &def.name,
            force_non_attackable,
            x,
            y,
            z,
            head,
            aoi_radius,
            show_monster_level,
            outbound,
        ) {
            spawned.push(nid);
        }
    }
    spawned
}

fn spawn_room_triggerbox(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    wing_idx: usize,
    stage: usize,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if stage >= COMBAT_ROOMS {
        return;
    }
    let w = &WINGS[wing_idx];
    let trig_id = w.triggerboxes[stage];
    let (x, y, z) = w.room_centers[stage];
    if let Some(oid) = spawn_sepulcher_npc(
        world_data,
        state,
        wing_idx,
        trig_id,
        "Mysterious Box",
        true,
        x,
        y,
        z,
        0,
        aoi_radius,
        show_monster_level,
        outbound,
    ) {
        if let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() {
            run.trigger_npc_id = Some(oid);
        }
    }
}

fn spawn_room_wave(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    wing_idx: usize,
    stage: usize,
    variant: u8,
    substage: u8,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(area_id) = wave_area_id(wing_idx, stage, variant, substage) else {
        return false;
    };
    let Some(area) = find_area(world_data, &area_id).cloned() else {
        return false;
    };
    let mut wave_ids = Vec::new();
    for def in &area.spawns {
        let mut ids = spawn_area_def_instances(
            world_data,
            state,
            wing_idx,
            def,
            &area.bounds,
            false,
            aoi_radius,
            show_monster_level,
            outbound,
        );
        wave_ids.append(&mut ids);
    }
    if let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() {
        run.wave_variant = Some(variant);
        run.wave_substage = substage;
        run.wave_alive.extend(wave_ids.iter().copied());
    }
    !wave_ids.is_empty()
}

fn spawn_room_keybox_or_dukes_lock(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    wing_idx: usize,
    stage: usize,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let w = &WINGS[wing_idx];
    let (x, y, z) = w.room_centers[stage];
    if stage < 4 {
        let keybox_id = w.keyboxes[stage];
        if let Some(oid) = spawn_sepulcher_npc(
            world_data,
            state,
            wing_idx,
            keybox_id,
            "Key Box",
            true,
            x,
            y,
            z,
            0,
            aoi_radius,
            show_monster_level,
            outbound,
        ) {
            if let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() {
                run.keybox_npc_id = Some(oid);
            }
        }
        let members = state.sim.sepulchers.wings[wing_idx]
            .as_ref()
            .map(|r| r.members.clone())
            .unwrap_or_default();
        broadcast_wing_msg(
            state,
            &members,
            "A Key Box has appeared! Retrieve the Chapel Key to unlock the next chamber.",
            outbound,
        );
    } else {
        spawn_room_lock(
            world_data,
            state,
            wing_idx,
            stage,
            aoi_radius,
            show_monster_level,
            outbound,
        );
        let members = state.sim.sepulchers.wings[wing_idx]
            .as_ref()
            .map(|r| r.members.clone())
            .unwrap_or_default();
        broadcast_wing_msg(
            state,
            &members,
            "The Dukes' chamber is cleared! Speak to the Gatekeeper Lock to face Shadow of Halisha.",
            outbound,
        );
    }
}

fn spawn_room_lock(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    wing_idx: usize,
    stage: usize,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if stage >= COMBAT_ROOMS {
        return;
    }
    let w = &WINGS[wing_idx];
    let lock_id = w.locks[stage];
    let (x, y, z) = w.room_centers[stage];
    if let Some(oid) = spawn_sepulcher_npc(
        world_data,
        state,
        wing_idx,
        lock_id,
        "Gatekeeper Lock",
        true,
        x,
        y,
        z,
        0,
        aoi_radius,
        show_monster_level,
        outbound,
    ) {
        if let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() {
            run.lock_npc_id = Some(oid);
        }
    }
}

fn spawn_halisha_boss(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    wing_idx: usize,
    forced_boss_idx: Option<usize>,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let idx = forced_boss_idx
        .unwrap_or_else(|| (state.npc_world.rng.next_u64() as usize) % HALISHA_BOSSES.len())
        % HALISHA_BOSSES.len();
    let (boss_self_id, _) = HALISHA_BOSSES[idx];
    let w = &WINGS[wing_idx];
    let (x, y, z) = w.boss_coords;
    if let Some(oid) = spawn_sepulcher_npc(
        world_data,
        state,
        wing_idx,
        boss_self_id,
        "Shadow of Halisha",
        false,
        x,
        y,
        z,
        0,
        aoi_radius,
        show_monster_level,
        outbound,
    ) {
        if let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() {
            run.boss_npc_id = Some(oid);
            run.boss_self_id = Some(boss_self_id);
        }
    }
    let members = state.sim.sepulchers.wings[wing_idx]
        .as_ref()
        .map(|r| r.members.clone())
        .unwrap_or_default();
    broadcast_wing_msg(
        state,
        &members,
        "Shadow of Halisha awakens inside the final chamber!",
        outbound,
    );
}

fn spawn_halisha_treasureboxes(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    wing_idx: usize,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let w = &WINGS[wing_idx];
    let area_id = format!("sepulcher:{}:r06:{}_boss_treasure", w.key, w.ordinal);
    let Some(area) = find_area(world_data, &area_id).cloned() else {
        return;
    };
    for def in &area.spawns {
        let _ = spawn_area_def_instances(
            world_data,
            state,
            wing_idx,
            def,
            &area.bounds,
            false,
            aoi_radius,
            show_monster_level,
            outbound,
        );
    }
}

fn item_spec(world_data: &LoadedWorldData, self_id: u32, amount: i64) -> AddItemSpec {
    if let Some(w) = world_data.item_wire.get(&self_id) {
        return AddItemSpec {
            self_id,
            name: w.name.clone(),
            amount,
            enchant: 0,
            slot: 0,
            stackable: w.stackable,
        };
    }
    let name = match self_id {
        ITEM_ENTRANCE_PASS => "Entrance Pass to the Sepulcher",
        ITEM_CHAPEL_KEY => "Chapel Key",
        ITEM_USED_PASS => "Used Grave Pass",
        ITEM_GOBLET_ALECTIA => "Goblet of Alectia",
        ITEM_GOBLET_TISHAS => "Goblet of Tishas",
        ITEM_GOBLET_MEKARA => "Goblet of Mekara",
        ITEM_GOBLET_MORIGUL => "Goblet of Morigul",
        _ => "",
    };
    AddItemSpec {
        self_id,
        name: name.to_string(),
        amount,
        enchant: 0,
        slot: 0,
        stackable: true,
    }
}

/// Closes all doors, despawns all dynamic NPCs, teleports remaining online members to the
/// Four Sepulchers hub, and frees the wing for the next hour.
pub(super) fn exit_wing(
    state: &mut WorldState,
    wing_idx: usize,
    aoi_radius: f64,
    show_monster_level: bool,
    reason: &str,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if wing_idx >= NUM_WINGS {
        return false;
    }
    let Some(run) = state.sim.sepulchers.wings[wing_idx].take() else {
        return false;
    };
    state
        .sim
        .sepulchers
        .pending_keybox_checks
        .retain(|&w| w != wing_idx);
    if !run.spawned_npcs.is_empty() {
        despawn_npc_ids(state, &run.spawned_npcs, outbound);
    }
    close_all_wing_doors(state, wing_idx, outbound);
    let mut moved_any = false;
    for &char_id in &run.members {
        if move_char_to(state, char_id, SEPULCHER_HUB_COORDS, outbound) {
            moved_any = true;
        }
    }
    if moved_any {
        refresh_all_aoi(state, aoi_radius, show_monster_level, outbound);
    }
    if !reason.is_empty() {
        broadcast_wing_msg(state, &run.members, reason, outbound);
    }
    true
}

fn render_keeper_html(state: &WorldState, wing_idx: usize, notice: &str) -> String {
    let w = &WINGS[wing_idx];
    let phase = phase_at(now_epoch_ms(state));
    let phase_label = match phase {
        SepulcherPhase::Entry => "Open for entry (:00–:05)",
        SepulcherPhase::Attack => "In progress (:05–:55)",
        SepulcherPhase::Cooldown => "Resetting (:55–:60)",
    };
    let status = if state.sim.sepulchers.wings[wing_idx].is_some() {
        "Occupied by another party."
    } else if phase == SepulcherPhase::Entry {
        "Vacant — ready for a party of 4 or more."
    } else {
        "Entry is currently closed."
    };
    let note = if notice.is_empty() {
        String::new()
    } else {
        format!("<font color=\"LEVEL\">{notice}</font><br>")
    };
    format!(
        "<html><body><font color=\"LEVEL\">{}</font><br>{note}\
         Schedule: {phase_label}<br>Status: {status}<br>\
         Requirements: party leader, {SEPULCHER_MIN_PARTY_SIZE}+ online living members within range, \
         1 Entrance Pass to the Sepulcher each.<br><br>\
         <a action=\"bypass -h sepulcher enter {wing_idx}\">Enter the {}</a><br>\
         <a action=\"bypass -h sepulcher exit\">Return to the Sepulchers Hub</a>\
         </body></html>",
        w.name, w.name
    )
}

fn render_ghost_html(npc_self_id: u32) -> String {
    match npc_self_id {
        NPC_WIGOTH_GHOST_B => {
            "<html><body><font color=\"LEVEL\">Ghost of Wigoth</font><br>\
             I can escort you between the Four Sepulchers hall and the Imperial Tomb entrance.<br><br>\
             <a action=\"bypass -h sepulcher tp_hub\">Enter the Four Sepulchers Hub</a><br>\
             <a action=\"bypass -h sepulcher tp_outer\">Return to the Imperial Tomb Entrance</a><br>\
             <a action=\"bypass -h sepulcher exit\">Leave the Sepulcher chamber</a><br>\
             <a action=\"bypass -h html 8454-quest\">Quest</a>\
             </body></html>"
                .to_string()
        }
        NPC_EL_LORD_CHAMBER_GHOST => {
            "<html><body><font color=\"LEVEL\">Nameless Spirit</font><br>\
             The Four Sepulchers lie deeper within the Imperial Tomb.<br><br>\
             <a action=\"bypass -h sepulcher tp_hub\">Go to the Four Sepulchers Hub</a><br>\
             <a action=\"bypass -h sepulcher tp_argos\">Go to the Wall of Argos entrance</a>\
             </body></html>"
                .to_string()
        }
        _ => "<html><body><font color=\"LEVEL\">Ghost of the Chamber</font><br>\
             I guide travelers between the Wall of Argos and the Imperial Tomb.<br><br>\
             <a action=\"bypass -h sepulcher tp_outer\">Go to the Imperial Tomb Entrance</a><br>\
             <a action=\"bypass -h sepulcher tp_hub\">Go to the Four Sepulchers Hub</a>\
             </body></html>"
            .to_string(),
    }
}

/// Handles `on_npc_talk` for Four Sepulchers keepers, transit ghosts, triggerboxes,
/// keyboxes, and gatekeeper locks. Returns `true` when handled.
pub(super) fn on_npc_talk_sepulcher(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        return false;
    };
    let is_sep_npc = wing_by_keeper(npc_self_id).is_some()
        || matches!(
            npc_self_id,
            NPC_WIGOTH_GHOST_B | NPC_EL_LORD_CHAMBER_GHOST | NPC_EL_CHAMBER_GHOST
        )
        || is_triggerbox_id(npc_self_id)
        || is_keybox_id(npc_self_id)
        || is_lock_id(npc_self_id);
    if !is_sep_npc {
        return false;
    }
    let now_wall_ms = state.wall_clock.now_ms();
    if is_player_blocked(state, conn_id, char_id, now_wall_ms)
        || !is_npc_alive_and_near_3d(
            state,
            char_id as u32,
            npc_object_id,
            npc_self_id,
            NPC_INTERACT_RANGE_3D,
        )
    {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return true;
    }

    if let Some(wing_idx) = wing_by_keeper(npc_self_id) {
        let html = render_keeper_html(state, wing_idx, "");
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }

    if matches!(
        npc_self_id,
        NPC_WIGOTH_GHOST_B | NPC_EL_LORD_CHAMBER_GHOST | NPC_EL_CHAMBER_GHOST
    ) {
        let html = render_ghost_html(npc_self_id);
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }

    // Resolve active wing strictly from `npc_to_wing[npc_object_id]` because NPC_KEYBOX_BASIC
    // (`8455`) is shared across all 4 Sepulchers wings.
    let Some(&wing_idx) = state.sim.sepulchers.npc_to_wing.get(&npc_object_id) else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return true;
    };

    // Triggerbox interaction starts the current room wave.
    if is_triggerbox_id(npc_self_id) {
        let stage_opt = state.sim.sepulchers.wings[wing_idx].as_ref().and_then(|r| {
            (r.stage < COMBAT_ROOMS
                && WINGS[wing_idx].triggerboxes[r.stage] == npc_self_id
                && r.trigger_npc_id == Some(npc_object_id)
                && r.members.contains(&char_id))
            .then_some(r.stage)
        });
        let Some(stage) = stage_opt else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return true;
        };
        let max_v = max_variants_for_room(stage);
        let variant = ((state.npc_world.rng.next_u64() as u8) % max_v) + 1;
        despawn_npc_ids(state, &[npc_object_id], outbound);
        if let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() {
            run.trigger_npc_id = None;
        }
        let aoi = state.sim.sepulchers.eff_aoi_radius();
        let show_lvl = state.sim.sepulchers.show_monster_level;
        if !spawn_room_wave(world_data, state, wing_idx, stage, variant, 0, aoi, show_lvl, outbound)
        {
            spawn_room_keybox_or_dukes_lock(world_data, state, wing_idx, stage, aoi, show_lvl, outbound);
        } else {
            let members = state.sim.sepulchers.wings[wing_idx]
                .as_ref()
                .map(|r| r.members.clone())
                .unwrap_or_default();
            broadcast_wing_msg(
                state,
                &members,
                &format!("Room {} guardians have emerged!", stage + 1),
                outbound,
            );
        }
        return true;
    }

    // Keybox interaction awards 1 Chapel Key (7260) once and spawns the room lock.
    if is_keybox_id(npc_self_id) {
        let stage_opt = state.sim.sepulchers.wings[wing_idx].as_ref().and_then(|r| {
            (r.stage < 4
                && WINGS[wing_idx].keyboxes[r.stage] == npc_self_id
                && r.keybox_npc_id == Some(npc_object_id)
                && r.members.contains(&char_id))
            .then_some(r.stage)
        });
        let Some(stage) = stage_opt else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return true;
        };
        let key_spec = item_spec(world_data, ITEM_CHAPEL_KEY, 1);
        let grant_res = store
            .lock()
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned"))
            .and_then(|mut st| st.exchange_items(char_id, &[], &[key_spec]));
        if let Err(err) = grant_res {
            eprintln!(
                "[sepulchers] failed to grant Chapel Key to char={char_id} in wing={wing_idx}: {err}"
            );
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return true;
        }
        refresh_actor_equipment_and_stats(
            world_data,
            store,
            state,
            conn_id,
            false,
            false,
            true,
            outbound,
        );
        despawn_npc_ids(state, &[npc_object_id], outbound);
        if let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() {
            run.keybox_npc_id = None;
        }
        let aoi = state.sim.sepulchers.eff_aoi_radius();
        let show_lvl = state.sim.sepulchers.show_monster_level;
        if state.sim.sepulchers.wings[wing_idx]
            .as_ref()
            .is_some_and(|r| r.lock_npc_id.is_none())
        {
            spawn_room_lock(world_data, state, wing_idx, stage, aoi, show_lvl, outbound);
        }
        let members = state.sim.sepulchers.wings[wing_idx]
            .as_ref()
            .map(|r| r.members.clone())
            .unwrap_or_default();
        broadcast_wing_msg(
            state,
            &members,
            "You retrieved a Chapel Key! Unlock the chamber gate.",
            outbound,
        );
        return true;
    }

    // Lock interaction consumes 1 Chapel Key (for rooms 0..=3) and opens the next door.
    if is_lock_id(npc_self_id) {
        let stage_opt = state.sim.sepulchers.wings[wing_idx].as_ref().and_then(|r| {
            (r.stage < COMBAT_ROOMS
                && WINGS[wing_idx].locks[r.stage] == npc_self_id
                && r.lock_npc_id == Some(npc_object_id)
                && r.members.contains(&char_id))
            .then_some(r.stage)
        });
        let Some(stage) = stage_opt else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return true;
        };
        if stage < 4 {
            let debit_res = store
                .lock()
                .map_err(|_| "Storage is temporarily unavailable.")
                .and_then(|mut st| {
                    st.debit_items_multi(&[(char_id, ITEM_CHAPEL_KEY, 1)])
                        .map_err(|err| {
                            if err.kind() == std::io::ErrorKind::InvalidInput {
                                "You need a Chapel Key to open this gate."
                            } else {
                                eprintln!(
                                    "[sepulchers] failed to debit Chapel Key for char={char_id}: {err}"
                                );
                                "Storage is temporarily unavailable."
                            }
                        })
                });
            if let Err(msg) = debit_res {
                let mut notice = msg.to_string();
                if msg == "You need a Chapel Key to open this gate." {
                    drain_pending_chapel_key_recovery(world_data, store, state, outbound);
                    if ensure_chapel_key_box_after_key_loss(
                        world_data,
                        store,
                        state,
                        wing_idx,
                        outbound,
                    ) {
                        notice.push_str("<br>A Key Box has reappeared in the chamber.");
                    }
                }
                let html = format!(
                    "<html><body><font color=\"LEVEL\">Gatekeeper Lock</font><br>{notice}</body></html>"
                );
                send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
                return true;
            }
            refresh_actor_equipment_and_stats(
                world_data,
                store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
        }
        despawn_npc_ids(state, &[npc_object_id], outbound);
        let next_door_id = WINGS[wing_idx].doors[stage + 1];
        set_wing_door_open(state, next_door_id, true, outbound);
        let next_stage = stage + 1;
        if let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() {
            run.lock_npc_id = None;
            run.stage = next_stage;
        }
        let aoi = state.sim.sepulchers.eff_aoi_radius();
        let show_lvl = state.sim.sepulchers.show_monster_level;
        if next_stage < COMBAT_ROOMS {
            spawn_room_triggerbox(world_data, state, wing_idx, next_stage, aoi, show_lvl, outbound);
        } else {
            spawn_halisha_boss(world_data, state, wing_idx, None, aoi, show_lvl, outbound);
        }
        return true;
    }

    false
}

fn character_item_count(
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    item_self_id: u32,
) -> Result<i64, String> {
    let st = store
        .lock()
        .map_err(|err| format!("store lock poisoned: {err}"))?;
    let total = st
        .character_by_id(char_id)
        .map(|ch| {
            ch.items
                .iter()
                .filter(|it| it.self_id == item_self_id && it.amount > 0)
                .map(|it| it.amount)
                .sum()
        })
        .unwrap_or(0);
    Ok(total)
}

/// Removes all `ITEM_CHAPEL_KEY` (`7260`) stacks held by `char_id` and refreshes
/// inventory packets when online. Returns the confiscated key count.
pub(super) fn confiscate_chapel_keys_from_char(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> i64 {
    let qty = match character_item_count(store, char_id, ITEM_CHAPEL_KEY) {
        Ok(n) if n > 0 => n,
        Ok(_) => return 0,
        Err(err) => {
            eprintln!("[sepulchers] failed to count Chapel Key for char={char_id}: {err}");
            return 0;
        }
    };
    let debit_res = store
        .lock()
        .map_err(|err| format!("store lock poisoned: {err}"))
        .and_then(|mut st| {
            st.debit_items_multi(&[(char_id, ITEM_CHAPEL_KEY, qty)])
                .map_err(|err| err.to_string())
        });
    if let Err(err) = debit_res {
        eprintln!("[sepulchers] failed to confiscate Chapel Key(s) from char={char_id}: {err}");
        return 0;
    }
    if let Some(&conn_id) = state.char_to_conn.get(&char_id) {
        refresh_actor_equipment_and_stats(
            world_data,
            store,
            state,
            conn_id,
            false,
            false,
            true,
            outbound,
        );
    }
    qty
}

/// Respawns the current room's Key Box during stages `0..=3` if the Gatekeeper Lock is
/// already spawned, no Key Box is active, and no remaining wing member holds a Chapel Key.
pub(super) fn ensure_chapel_key_box_after_key_loss(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    wing_idx: usize,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if wing_idx >= NUM_WINGS {
        return false;
    }
    let Some((stage, members)) = state.sim.sepulchers.wings[wing_idx].as_ref().and_then(|r| {
        (r.stage < 4
            && r.lock_npc_id.is_some()
            && r.keybox_npc_id.is_none()
            && !r.members.is_empty())
        .then(|| (r.stage, r.members.clone()))
    }) else {
        return false;
    };
    for mid in &members {
        match character_item_count(store, *mid, ITEM_CHAPEL_KEY) {
            Ok(n) if n > 0 => return false,
            Ok(_) => {}
            Err(err) => {
                eprintln!(
                    "[sepulchers] skipping Key Box respawn in wing={wing_idx}; char={mid}: {err}"
                );
                return false;
            }
        }
    }
    let aoi = state.sim.sepulchers.eff_aoi_radius();
    let show_lvl = state.sim.sepulchers.show_monster_level;
    spawn_room_keybox_or_dukes_lock(world_data, state, wing_idx, stage, aoi, show_lvl, outbound);
    true
}

fn queue_chapel_key_recovery(
    state: &mut WorldState,
    wing_idx: usize,
    departing_char_id: i64,
    check_keybox: bool,
) {
    let should_confiscate = state
        .sim
        .sepulchers
        .wings[wing_idx]
        .as_ref()
        .is_some_and(|r| r.stage < 4);
    let should_check_box = check_keybox
        && state.sim.sepulchers.wings[wing_idx]
            .as_ref()
            .is_some_and(|r| r.stage < 4 && r.lock_npc_id.is_some() && r.keybox_npc_id.is_none());
    if should_confiscate
        && !state
            .sim
            .sepulchers
            .pending_key_confiscations
            .contains(&departing_char_id)
    {
        state
            .sim
            .sepulchers
            .pending_key_confiscations
            .push(departing_char_id);
    }
    if should_check_box
        && !state
            .sim
            .sepulchers
            .pending_keybox_checks
            .contains(&wing_idx)
    {
        state.sim.sepulchers.pending_keybox_checks.push(wing_idx);
    }
}

/// Drains deferred Chapel Key confiscations and Key Box checks queued by kick/disconnect paths.
pub(super) fn drain_pending_chapel_key_recovery(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !state.sim.sepulchers.pending_key_confiscations.is_empty() {
        let chars = std::mem::take(&mut state.sim.sepulchers.pending_key_confiscations);
        for cid in chars {
            let _ = confiscate_chapel_keys_from_char(world_data, store, state, cid, outbound);
        }
    }
    if !state.sim.sepulchers.pending_keybox_checks.is_empty() {
        let wings = std::mem::take(&mut state.sim.sepulchers.pending_keybox_checks);
        for wing_idx in wings {
            let _ = ensure_chapel_key_box_after_key_loss(world_data, store, state, wing_idx, outbound);
        }
    }
}

fn depart_char_from_wing(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    char_id: i64,
    dest: (i32, i32, i32),
    aoi: f64,
    show_lvl: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(wing_idx) = state.sim.sepulchers.wing_for_char(char_id) {
        let (stage, remaining) = {
            let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() else {
                return;
            };
            let stage = run.stage;
            run.members.retain(|&m| m != char_id);
            (stage, run.members.clone())
        };
        if stage < 4 {
            let _ = confiscate_chapel_keys_from_char(world_data, store, state, char_id, outbound);
        }
        let should_close =
            remaining.is_empty() || !wing_has_online_living_member(state, &remaining);
        if move_char_to(state, char_id, dest, outbound) {
            refresh_all_aoi(state, aoi, show_lvl, outbound);
        }
        if should_close {
            exit_wing(
                state,
                wing_idx,
                aoi,
                show_lvl,
                "The Sepulcher party has departed and the chamber is resetting.",
                outbound,
            );
        } else if stage < 4 {
            let _ = ensure_chapel_key_box_after_key_loss(
                world_data,
                store,
                state,
                wing_idx,
                outbound,
            );
        }
    } else if move_char_to(state, char_id, dest, outbound) {
        refresh_all_aoi(state, aoi, show_lvl, outbound);
    }
}

/// Validates and executes Four Sepulchers bypass commands (`sepulcher enter <wing>`, `exit`,
/// `tp_hub`, `tp_outer`, `tp_argos`).
pub(super) fn handle_bypass_sepulcher(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let sub = parts.get(1).copied().unwrap_or("");
    let Some((char_id, active_obj)) = state.sessions.get(&conn_id).and_then(|s| {
        let cid = s.actor.as_ref()?.char_id;
        Some((cid, s.active_npc_talk.as_ref().map(|t| (t.object_id, t.self_id))))
    }) else {
        return;
    };
    let now_wall_ms = state.wall_clock.now_ms();
    if is_player_blocked(state, conn_id, char_id, now_wall_ms) {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let Some((npc_obj, npc_self)) = active_obj else {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    };
    if !is_npc_alive_and_near_3d(
        state,
        char_id as u32,
        npc_obj,
        npc_self,
        NPC_INTERACT_RANGE_3D,
    ) {
        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        return;
    }
    let aoi = runtime.opts.aoi_radius;
    let show_lvl = runtime.opts.show_monster_level;

    match sub {
        "enter" => {
            let Some(wing_idx) = parts.get(2).and_then(|s| s.parse::<usize>().ok()) else {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            };
            if wing_idx >= NUM_WINGS || wing_by_keeper(npc_self) != Some(wing_idx) {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            if let Err(err_msg) = try_enter_wing(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                char_id,
                npc_obj,
                wing_idx,
                aoi,
                show_lvl,
                outbound,
            ) {
                let html = render_keeper_html(state, wing_idx, err_msg);
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
            }
        }
        "exit" => {
            if wing_by_keeper(npc_self).is_none() && npc_self != NPC_WIGOTH_GHOST_B {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            depart_char_from_wing(&runtime.world_data, &runtime.store, state, char_id, SEPULCHER_HUB_COORDS, aoi, show_lvl, outbound);
        }
        "tp_hub" => {
            if !matches!(
                npc_self,
                NPC_WIGOTH_GHOST_B | NPC_EL_LORD_CHAMBER_GHOST | NPC_EL_CHAMBER_GHOST
            ) {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            depart_char_from_wing(&runtime.world_data, &runtime.store, state, char_id, SEPULCHER_HUB_COORDS, aoi, show_lvl, outbound);
        }
        "tp_outer" => {
            if !matches!(npc_self, NPC_WIGOTH_GHOST_B | NPC_EL_CHAMBER_GHOST) {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            depart_char_from_wing(
                &runtime.world_data,
                &runtime.store,
                state,
                char_id,
                IMPERIAL_TOMB_OUTER_COORDS,
                aoi,
                show_lvl,
                outbound,
            );
        }
        "tp_argos" => {
            if npc_self != NPC_EL_LORD_CHAMBER_GHOST {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            depart_char_from_wing(&runtime.world_data, &runtime.store, state, char_id, WALL_OF_ARGOS_COORDS, aoi, show_lvl, outbound);
        }
        _ => {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn try_enter_wing(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    leader_char_id: i64,
    keeper_obj_id: u32,
    wing_idx: usize,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<(), &'static str> {
    let now = now_epoch_ms(state);
    if phase_at(now) != SepulcherPhase::Entry {
        return Err("The Sepulcher gate only opens during the first 5 minutes of each hour.");
    }
    if state.sim.sepulchers.wings[wing_idx].is_some() {
        return Err("Another party is already inside this Sepulcher.");
    }
    let Some((party_id, party_leader, members)) = state
        .sim
        .parties
        .group_for_char(leader_char_id)
        .map(|(pid, g)| (pid, g.roster.leader(), g.roster.members().to_vec()))
    else {
        return Err("You must be in a party to enter the Four Sepulchers.");
    };
    if party_leader != leader_char_id {
        return Err("Only the party leader may request entry.");
    }
    if members.len() < SEPULCHER_MIN_PARTY_SIZE {
        return Err("Your party must have at least 4 members to enter.");
    }
    if state.sim.sepulchers.wing_for_party(party_id).is_some() {
        return Err("Your party is already inside a Sepulcher.");
    }
    let keeper_pos = state
        .hot_world
        .get_entity(keeper_obj_id)
        .map(|s| (s.x, s.y, s.z))
        .ok_or("Keeper is unavailable.")?;
    let now_wall_ms = state.wall_clock.now_ms();

    for &mid in &members {
        let Some(&mcid) = state.char_to_conn.get(&mid) else {
            return Err("All party members must be online.");
        };
        if state.sim.sepulchers.wing_for_char(mid).is_some() {
            return Err("A party member is already inside another Sepulcher.");
        }
        let Some(snap) = state.hot_world.get_entity(mid as u32) else {
            return Err("All party members must be in world.");
        };
        if (snap.flags & FLAG_ALIVE) == 0 {
            return Err("All party members must be alive.");
        }
        if is_player_blocked(state, mcid, mid, now_wall_ms) {
            return Err("A party member is busy or inside another event.");
        }
        if dist_3d_sq(snap.x, snap.y, snap.z, keeper_pos.0, keeper_pos.1, keeper_pos.2)
            > SEPULCHER_ENTRY_RANGE * SEPULCHER_ENTRY_RANGE
        {
            return Err("All party members must gather near the Sepulcher keeper.");
        }
    }

    // Verify Entrance Pass to the Sepulcher (7075) across all members before atomic debit.
    {
        let st = store.lock().map_err(|_| "Storage unavailable.")?;
        for &mid in &members {
            let sum = st
                .character_level_and_unequipped_item_sum(mid, ITEM_ENTRANCE_PASS)
                .map_err(|_| "Failed to verify entrance passes.")?
                .map_or(0, |(_, count)| count);
            if sum < 1 {
                return Err("Every party member needs an Entrance Pass to the Sepulcher.");
            }
        }
    }
    let debits: Vec<(i64, u32, i64)> = members
        .iter()
        .map(|&mid| (mid, ITEM_ENTRANCE_PASS, 1))
        .collect();
    store
        .lock()
        .map_err(|_| "Storage unavailable.")?
        .debit_items_multi(&debits)
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::InvalidInput {
                "Every party member needs an Entrance Pass to the Sepulcher."
            } else {
                eprintln!("[sepulchers] pass debit storage error: {err}");
                "Storage is temporarily unavailable."
            }
        })?;

    let used_spec = item_spec(world_data, ITEM_USED_PASS, 1);
    for &mid in &members {
        let grant_res = store
            .lock()
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned"))
            .and_then(|mut st| st.exchange_items(mid, &[], &[used_spec.clone()]));
        if let Err(err) = grant_res {
            eprintln!("[sepulchers] failed to grant Used Grave Pass to char={mid}: {err}");
            if let Some(&mcid) = state.char_to_conn.get(&mid) {
                let warn = encode_speak(
                    0,
                    0,
                    "Four Sepulchers",
                    "Warning: could not deliver Used Grave Pass due to a storage error.",
                );
                queue_send(&mut state.sessions, mcid, &warn, outbound);
            }
        }
        if let Some(&mcid) = state.char_to_conn.get(&mid) {
            refresh_actor_equipment_and_stats(
                world_data,
                store,
                state,
                mcid,
                false,
                false,
                true,
                outbound,
            );
        }
    }
    let _ = conn_id;

    state.sim.sepulchers.wings[wing_idx] = Some(SepulcherRun {
        party_id,
        members: members.clone(),
        deadline_ms: hour_run_deadline_ms(now),
        stage: 0,
        wave_variant: None,
        wave_substage: 0,
        trigger_npc_id: None,
        keybox_npc_id: None,
        lock_npc_id: None,
        boss_npc_id: None,
        boss_self_id: None,
        boss_killed: false,
        exit_ghost_npc_id: None,
        wave_alive: HashSet::new(),
        spawned_npcs: Vec::new(),
    });
    close_all_wing_doors(state, wing_idx, outbound);
    let entry_dest = WINGS[wing_idx].entry_coords;
    for &mid in &members {
        move_char_to(state, mid, entry_dest, outbound);
    }
    refresh_all_aoi(state, aoi_radius, show_monster_level, outbound);
    spawn_room_triggerbox(
        world_data,
        state,
        wing_idx,
        0,
        aoi_radius,
        show_monster_level,
        outbound,
    );
    broadcast_wing_msg(
        state,
        &members,
        &format!(
            "Entered {}. Touch the Mysterious Box to begin the trial.",
            WINGS[wing_idx].name
        ),
        outbound,
    );
    Ok(())
}

/// Handles kills of dynamic Four Sepulchers monsters and Shadow of Halisha bosses.
/// Advances multi-stage waves (`b1->b2->b3`, `e->boss_e`), spawns keyboxes/locks,
/// awards Goblets (`7256..=7259`), spawns `halisha_treasurebox` (`13091`), and spawns
/// the exit Ghost of Wigoth (`8454`). Returns `true` when `npc_id` belonged to a wing.
pub(super) fn on_npc_killed(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    npc_id: u32,
    npc_self_id: u32,
    npc_x: i32,
    npc_y: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(&wing_idx) = state.sim.sepulchers.npc_to_wing.get(&npc_id) else {
        return false;
    };
    let aoi = state.sim.sepulchers.eff_aoi_radius();
    let show_lvl = state.sim.sepulchers.show_monster_level;

    // Halisha boss defeated -> Goblets + treasure boxes + exit ghost!
    let is_boss = state.sim.sepulchers.wings[wing_idx]
        .as_ref()
        .is_some_and(|r| r.boss_npc_id == Some(npc_id) && !r.boss_killed);
    if is_boss {
        let members = if let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() {
            run.boss_killed = true;
            run.boss_npc_id = None;
            run.members.clone()
        } else {
            return true;
        };
        if let Some(goblet_id) = goblet_for_halisha(npc_self_id) {
            let g_spec = item_spec(world_data, goblet_id, 1);
            for &mid in &members {
                let in_range = state.hot_world.get_entity(mid as u32).is_some_and(|snap| {
                    (snap.flags & FLAG_ALIVE) != 0 && {
                        let dx = f64::from(snap.x) - f64::from(npc_x);
                        let dy = f64::from(snap.y) - f64::from(npc_y);
                        dx * dx + dy * dy <= SEPULCHER_GOBLET_AWARD_RANGE * SEPULCHER_GOBLET_AWARD_RANGE
                    }
                });
                if !in_range {
                    continue;
                }
                let grant_res = store
                    .lock()
                    .map_err(|_| {
                        std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned")
                    })
                    .and_then(|mut st| st.exchange_items(mid, &[], &[g_spec.clone()]));
                if let Err(err) = grant_res {
                    eprintln!(
                        "[sepulchers] failed to grant Goblet {goblet_id} to char={mid}: {err}"
                    );
                    if let Some(&mcid) = state.char_to_conn.get(&mid) {
                        let warn = encode_speak(
                            0,
                            0,
                            "Four Sepulchers",
                            "Warning: could not deliver your Goblet due to a storage error.",
                        );
                        queue_send(&mut state.sessions, mcid, &warn, outbound);
                    }
                    continue;
                }
                if let Some(&mcid) = state.char_to_conn.get(&mid) {
                    refresh_actor_equipment_and_stats(
                        world_data,
                        store,
                        state,
                        mcid,
                        false,
                        false,
                        true,
                        outbound,
                    );
                }
            }
        }
        spawn_halisha_treasureboxes(world_data, state, wing_idx, aoi, show_lvl, outbound);
        let (gx, gy, gz) = WINGS[wing_idx].room_centers[BOSS_STAGE];
        if let Some(ghost_oid) = spawn_sepulcher_npc(
            world_data,
            state,
            wing_idx,
            NPC_WIGOTH_GHOST_B,
            "Ghost of Wigoth",
            true,
            gx,
            gy,
            gz,
            0,
            aoi,
            show_lvl,
            outbound,
        ) {
            if let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() {
                run.exit_ghost_npc_id = Some(ghost_oid);
            }
        }
        broadcast_wing_msg(
            state,
            &members,
            "Shadow of Halisha has fallen! Claim your Goblet and treasure chests, or speak to Ghost of Wigoth to depart.",
            outbound,
        );
        return true;
    }

    // Track combat room wave clears and advance multi-stage waves (`b1->b2->b3`, `e->boss_e`).
    let advance_info = {
        let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() else {
            return true;
        };
        if !run.wave_alive.remove(&npc_id) || !run.wave_alive.is_empty() {
            None
        } else {
            Some((run.stage, run.wave_variant.unwrap_or(1), run.wave_substage))
        }
    };
    if let Some((stage, variant, substage)) = advance_info {
        let next_sub = substage.saturating_add(1);
        if spawn_room_wave(
            world_data,
            state,
            wing_idx,
            stage,
            variant,
            next_sub,
            aoi,
            show_lvl,
            outbound,
        ) {
            let members = state.sim.sepulchers.wings[wing_idx]
                .as_ref()
                .map(|r| r.members.clone())
                .unwrap_or_default();
            broadcast_wing_msg(
                state,
                &members,
                &format!("Reinforcements appear in room {}!", stage + 1),
                outbound,
            );
        } else {
            spawn_room_keybox_or_dukes_lock(world_data, state, wing_idx, stage, aoi, show_lvl, outbound);
        }
    }
    true
}

/// Defers wing cleanup if the last living member dies so `Die` completes cleanly.
pub(super) fn on_player_died(state: &mut WorldState, char_id: i64) {
    let Some(wing_idx) = state.sim.sepulchers.wing_for_char(char_id) else {
        return;
    };
    let any_alive = state.sim.sepulchers.wings[wing_idx]
        .as_ref()
        .is_some_and(|r| wing_has_online_living_member(state, &r.members));
    if !any_alive && !state.sim.sepulchers.pending_wipe_exits.contains(&wing_idx) {
        state.sim.sepulchers.pending_wipe_exits.push(wing_idx);
    }
}

/// Removes a departing/kicked member from an active wing and cleans up when disbanded or no
/// online living members remain. Never teleports party members who were not inside the wing.
pub(super) fn on_party_member_removed(
    state: &mut WorldState,
    party_id: u64,
    removed_char_id: i64,
    disbanded: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(wing_idx) = state.sim.sepulchers.wing_for_party(party_id) else {
        return;
    };
    let aoi = state.sim.sepulchers.eff_aoi_radius();
    let show_lvl = state.sim.sepulchers.show_monster_level;
    if disbanded {
        exit_wing(
            state,
            wing_idx,
            aoi,
            show_lvl,
            "Your party was disbanded inside the Four Sepulchers.",
            outbound,
        );
        return;
    }
    let (was_in_wing, remaining) = {
        let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() else {
            return;
        };
        let removed_idx = run.members.iter().position(|&m| m == removed_char_id);
        let was_in = removed_idx.is_some();
        if let Some(i) = removed_idx {
            run.members.remove(i);
        }
        (was_in, run.members.clone())
    };
    if !was_in_wing {
        return;
    }
    let empty_or_wiped =
        remaining.is_empty() || !wing_has_online_living_member(state, &remaining);
    queue_chapel_key_recovery(state, wing_idx, removed_char_id, !empty_or_wiped);
    if empty_or_wiped {
        if move_char_to(state, removed_char_id, SEPULCHER_HUB_COORDS, outbound) {
            refresh_all_aoi(state, aoi, show_lvl, outbound);
        }
        exit_wing(state, wing_idx, aoi, show_lvl, "", outbound);
    } else if move_char_to(state, removed_char_id, SEPULCHER_HUB_COORDS, outbound) {
        refresh_all_aoi(state, aoi, show_lvl, outbound);
    }
}

/// Moves disconnecting players inside a wing back to the Four Sepulchers hub before SQLite
/// persists their final coordinates so relogging never traps them in a locked chamber.
pub(super) fn on_session_removed(state: &mut WorldState, conn_id: u64) {
    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| (s.phase == ConnPhase::InWorld).then_some(s.actor.as_ref()?.char_id))
    else {
        return;
    };
    let Some(wing_idx) = state.sim.sepulchers.wing_for_char(char_id) else {
        return;
    };
    let entity_id = char_id as u32;
    let _ = state.hot_world.stop_movement(entity_id);
    let _ = state.hot_world.set_position(
        entity_id,
        SEPULCHER_HUB_COORDS.0 as f32,
        SEPULCHER_HUB_COORDS.1 as f32,
        SEPULCHER_HUB_COORDS.2 as f32,
    );
    state.aoi_grid.upsert(
        entity_id,
        f64::from(SEPULCHER_HUB_COORDS.0),
        f64::from(SEPULCHER_HUB_COORDS.1),
    );
    let should_wipe = {
        let Some(run) = state.sim.sepulchers.wings[wing_idx].as_mut() else {
            return;
        };
        run.members.retain(|&m| m != char_id);
        run.members.is_empty()
            || !run.members.iter().any(|&mid| {
                mid != char_id
                    && state.char_to_conn.contains_key(&mid)
                    && state
                        .hot_world
                        .get_entity(mid as u32)
                        .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0)
            })
    };
    queue_chapel_key_recovery(state, wing_idx, char_id, !should_wipe);
    if should_wipe && !state.sim.sepulchers.pending_wipe_exits.contains(&wing_idx) {
        state.sim.sepulchers.pending_wipe_exits.push(wing_idx);
    }
}

/// Advances deferred wipe exits and hourly cooldown/deadline resets for Four Sepulchers.
pub(super) fn tick_sepulchers(
    state: &mut WorldState,
    now_ms: i64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    state.sim.sepulchers.aoi_radius = aoi_radius;
    state.sim.sepulchers.show_monster_level = show_monster_level;
    if !state.sim.sepulchers.pending_wipe_exits.is_empty() {
        let wipes = std::mem::take(&mut state.sim.sepulchers.pending_wipe_exits);
        for wing_idx in wipes {
            if wing_idx >= NUM_WINGS || state.sim.sepulchers.wings[wing_idx].is_none() {
                continue;
            }
            let any_alive = state.sim.sepulchers.wings[wing_idx]
                .as_ref()
                .is_some_and(|r| {
                    r.members.iter().any(|&mid| {
                        state.char_to_conn.contains_key(&mid)
                            && state
                                .hot_world
                                .get_entity(mid as u32)
                                .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0)
                    })
                });
            if !any_alive {
                exit_wing(
                    state,
                    wing_idx,
                    aoi_radius,
                    show_monster_level,
                    "Your party was defeated in the Four Sepulchers and returned to the hub.",
                    outbound,
                );
            }
        }
    }
    if state.sim.sepulchers.wings.iter().all(Option::is_none) {
        return;
    }
    if now_ms < state.sim.sepulchers.next_tick_ms {
        return;
    }
    state.sim.sepulchers.next_tick_ms = now_ms.saturating_add(SEPULCHER_TICK_INTERVAL_MS);
    let in_cooldown = phase_at(now_ms) == SepulcherPhase::Cooldown;
    for wing_idx in 0..NUM_WINGS {
        let expired = state.sim.sepulchers.wings[wing_idx]
            .as_ref()
            .is_some_and(|r| in_cooldown || now_ms >= r.deadline_ms);
        if expired {
            exit_wing(
                state,
                wing_idx,
                aoi_radius,
                show_monster_level,
                "The Sepulcher time has expired. The chamber resets for the next hour.",
                outbound,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::clan_hall::hydrate_clan_hall_doors;
    use super::super::geodata::NativeGeodata;
    use super::super::ground_items::GroundItemWorld;
    use super::super::npc_dialog::ActiveNpcTalk;
    use super::super::{
        build_user_info_and_view, ConnSession, GameServerOptions, SessionAdmissionBook,
        SimulationConfig, WorldSim, DEFAULT_SPATIAL_CELL_SIZE,
    };
    use super::*;
    use crate::persistence::NewCharacterSpec;
    use l2_hot_world_core::{MultiRateClock, FLAG_REAL_PLAYER};
    use l2_sim_clock::WallClock;
    use std::path::PathBuf;
    use std::sync::Condvar;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir {
        path: PathBuf,
    }
    impl TempDir {
        fn new(label: &str) -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "l2solo-sepulchers-{label}-{}-{stamp}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn setup_runtime(label: &str) -> (TempDir, GameRuntime, [i64; 4], u64) {
        let tmp = TempDir::new(label);
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let db_path = tmp.path.join("world.sqlite");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).unwrap());
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let (kx, ky, kz) = (181_061, -85_595, -7_200);
        let mut chars = Vec::with_capacity(4);
        for i in 1..=4usize {
            let acc = format!("headless-account-sep{i}");
            let name = format!("HeadlessSep{i}");
            store.ensure_account(&acc, "test").unwrap();
            let ch = store
                .create_character(NewCharacterSpec {
                    username: acc,
                    name,
                    sex: 0,
                    race: 0,
                    class_id: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 76,
                    hp: 5000.0,
                    max_hp: 5000.0,
                    mp: 1000.0,
                    max_mp: 1000.0,
                    cp: 1000.0,
                    max_cp: 1000.0,
                    loc_x: kx,
                    loc_y: ky,
                    loc_z: kz,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
            if i <= 3 {
                store
                    .exchange_items(
                        ch.id,
                        &[],
                        &[AddItemSpec {
                            self_id: ITEM_ENTRANCE_PASS,
                            name: "Entrance Pass to the Sepulcher".to_string(),
                            amount: 1,
                            enchant: 0,
                            slot: 0,
                            stackable: true,
                        }],
                    )
                    .unwrap();
            }
            chars.push(ch);
        }
        let store_arc = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut npc_world = NpcWorld::new(1);
        let mut geodata = NativeGeodata::new(PathBuf::new());
        hydrate_clan_hall_doors(&world_data, &store_arc, &mut npc_world, &mut geodata);
        let static_spawned =
            spawn_static_sepulcher_npcs(&world_data, &mut npc_world, &mut hot_world, &mut aoi_grid);
        assert_eq!(static_spawned, 7);
        let mut sim = WorldSim::new(SimulationConfig::default(), start_ms);
        sim.sepulchers.aoi_radius = 2000.0;
        let members_ref: Vec<(i64, &str)> =
            chars.iter().map(|c| (c.id, c.name.as_str())).collect();
        let party_id = sim.parties.insert_test_party(chars[0].id, 0, &members_ref);
        let mut sessions = HashMap::new();
        let mut char_to_conn = HashMap::new();
        for (idx, ch) in chars.iter().enumerate() {
            let conn_id = (idx + 1) as u64;
            let (_, view) = build_user_info_and_view(ch, &world_data, 0);
            let mut s = ConnSession::new([0; 8]);
            s.phase = ConnPhase::InWorld;
            s.username = Some(ch.username.clone());
            s.actor = Some(view);
            s.party_id = Some(party_id);
            hot_world
                .upsert_entity(EntitySpec {
                    entity_id: ch.id as u32,
                    flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                    hp: 5000.0,
                    max_hp: 5000.0,
                    mp: 1000.0,
                    max_mp: 1000.0,
                    cp: 1000.0,
                    max_cp: 1000.0,
                    hp_regen: 0.0,
                    mp_regen: 0.0,
                    cp_regen: 0.0,
                    x: kx as f32,
                    y: ky as f32,
                    z: kz as f32,
                    move_speed: 120.0,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                })
                .unwrap();
            aoi_grid.upsert(ch.id as u32, f64::from(kx), f64::from(ky));
            char_to_conn.insert(ch.id, conn_id);
            sessions.insert(conn_id, s);
        }
        let state = WorldState {
            sim,
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid,
            npc_world,
            geodata,
            ground_items: GroundItemWorld::new(),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let mut opts = GameServerOptions::default();
        opts.aoi_radius = 2000.0;
        let rt = GameRuntime {
            opts,
            world_data,
            store: store_arc,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        (tmp, rt, [chars[0].id, chars[1].id, chars[2].id, chars[3].id], party_id)
    }

    fn item_count(store: &Arc<Mutex<WorldStore>>, char_id: i64, self_id: u32) -> i64 {
        store
            .lock()
            .unwrap()
            .character_level_and_unequipped_item_sum(char_id, self_id)
            .unwrap()
            .map_or(0, |(_, n)| n)
    }

    fn door_is_open(state: &WorldState, door_id: u32) -> bool {
        state
            .npc_world
            .clan_hall_doors
            .values()
            .find(|d| d.door_id == door_id)
            .expect("sepulcher door must be registered in clan_hall_doors")
            .open
    }

    #[test]
    fn hourly_phase_boundaries_match_c4() {
        let h = 3_600_000_i64;
        assert_eq!(phase_at(0), SepulcherPhase::Entry);
        assert_eq!(phase_at(4 * 60_000 + 59_000), SepulcherPhase::Entry);
        assert_eq!(phase_at(5 * 60_000), SepulcherPhase::Attack);
        assert_eq!(phase_at(54 * 60_000 + 59_000), SepulcherPhase::Attack);
        assert_eq!(phase_at(55 * 60_000), SepulcherPhase::Cooldown);
        assert_eq!(phase_at(59 * 60_000 + 59_000), SepulcherPhase::Cooldown);
        assert_eq!(phase_at(h + 1_000), SepulcherPhase::Entry);
    }

    #[test]
    fn sepulcher_catalog_and_static_boot_invariants() {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let wd = LoadedWorldData::load_from_dir(&data_dir).unwrap();
        assert_eq!(wd.sepulcher_spawns.len(), 119);
        let distinct: HashSet<u32> = wd
            .sepulcher_spawns
            .iter()
            .flat_map(|a| a.spawns.iter().map(|s| s.self_id))
            .collect();
        assert_eq!(distinct.len(), 135);
        let total: u64 = wd
            .sepulcher_spawns
            .iter()
            .flat_map(|a| a.spawns.iter().map(|s| u64::from(s.total)))
            .sum();
        assert_eq!(total, 2611);
        for a in &wd.sepulcher_spawns {
            for s in &a.spawns {
                for c in &s.coords {
                    assert!(
                        (0..65_536).contains(&c.head),
                        "out-of-range heading {} in {}",
                        c.head,
                        a.self_id
                    );
                }
            }
        }
        for w in &WINGS {
            for r in 0..COMBAT_ROOMS {
                assert!(
                    wave_area_id(wing_by_keeper(w.keeper_id).unwrap(), r, 1, 0)
                        .is_some_and(|id| find_area(&wd, &id).is_some()),
                    "missing wave 1 area for {} room {}",
                    w.key,
                    r + 1
                );
            }
            let treasure_id = format!("sepulcher:{}:r06:{}_boss_treasure", w.key, w.ordinal);
            assert!(find_area(&wd, &treasure_id).is_some());
            for did in w.doors {
                assert!(wd.world_doors.iter().any(|d| d.id == did));
            }
        }
    }

    #[test]
    fn full_sepulcher_run_entry_to_halisha_goblet_and_cleanup() {
        let (_tmp, rt, members, _pid) = setup_runtime("full-run");
        let c1 = members[0];
        let c4 = members[3];
        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        let wing_idx = 0usize; // Conquerors' Sepulcher
        let keeper_obj = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == WINGS[wing_idx].keeper_id)
            .expect("keeper 13189 must spawn at boot")
            .id;
        assert!(
            state.npc_world.npcs.get(&keeper_obj).unwrap().template.kind == "Citizen",
            "boot keeper must be non-attackable Citizen"
        );
        // No room monsters/treasureboxes idle at boot.
        assert!(!state
            .npc_world
            .npcs
            .values()
            .any(|n| n.template.self_id == NPC_HALISHA_TREASUREBOX));

        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: WINGS[wing_idx].keeper_id,
            object_id: keeper_obj,
            name: "Conquerors Keeper".to_string(),
            title: String::new(),
        });

        // Negative control 1: Attack phase blocks entry.
        state.sim.sepulchers.clock_override_ms = Some(10 * 60_000);
        handle_bypass_sepulcher(&rt, &mut state, 1, &["sepulcher", "enter", "0"], &mut out);
        assert!(state.sim.sepulchers.wings[wing_idx].is_none());

        // Negative control 2: Entry phase, missing pass on member 4 blocks entry with 0 debits.
        state.sim.sepulchers.clock_override_ms = Some(60_000);
        handle_bypass_sepulcher(&rt, &mut state, 1, &["sepulcher", "enter", "0"], &mut out);
        assert!(state.sim.sepulchers.wings[wing_idx].is_none());
        assert_eq!(item_count(&rt.store, c1, ITEM_ENTRANCE_PASS), 1);

        // Give member 4 pass -> enter succeeds and debits all 4 passes atomically -> Used Grave Pass.
        let pass_spec = item_spec(&rt.world_data, ITEM_ENTRANCE_PASS, 1);
        rt.store.lock().unwrap().exchange_items(c4, &[], &[pass_spec]).unwrap();
        let before_enter_ms = state.wall_clock.now_ms();
        handle_bypass_sepulcher(&rt, &mut state, 1, &["sepulcher", "enter", "0"], &mut out);
        assert!(state.sim.sepulchers.wings[wing_idx].is_some());
        assert!(
            state.sessions[&1].teleport_pending_until_ms
                >= before_enter_ms + super::super::teleport::TELEPORT_PENDING_TIMEOUT_MS,
            "Sepulcher entry teleport must arm teleport_pending_until_ms"
        );
        for &m in &members {
            assert_eq!(item_count(&rt.store, m, ITEM_ENTRANCE_PASS), 0);
            assert_eq!(item_count(&rt.store, m, ITEM_USED_PASS), 1);
        }

        // Progress through all 5 combat rooms (including multi-stage r2 b1->b2->b3 and r5 e->boss_e).
        for stage in 0..COMBAT_ROOMS {
            let (rx, ry, rz) = WINGS[wing_idx].room_centers[stage];
            assert!(state.hot_world.set_position(c1 as u32, rx as f32, ry as f32, rz as f32));
            let trig_oid = state.sim.sepulchers.wings[wing_idx]
                .as_ref()
                .unwrap()
                .trigger_npc_id
                .expect("triggerbox must exist at start of room");
            let trig_sid = WINGS[wing_idx].triggerboxes[stage];
            assert!(on_npc_talk_sepulcher(
                &rt.world_data,
                &rt.store,
                &mut state,
                1,
                trig_oid,
                trig_sid,
                &mut out,
            ));
            // Kill all waves/substages until keybox (0..=3) or lock (4) spawns.
            let mut guard = 0;
            loop {
                guard += 1;
                assert!(guard < 16, "wave substage loop runaway at stage {stage}");
                let wave_ids: Vec<u32> = state.sim.sepulchers.wings[wing_idx]
                    .as_ref()
                    .unwrap()
                    .wave_alive
                    .iter()
                    .copied()
                    .collect();
                if wave_ids.is_empty() {
                    break;
                }
                for mid in wave_ids {
                    let msid = state.npc_world.npcs.get(&mid).unwrap().template.self_id;
                    assert!(on_npc_killed(
                        &rt.world_data,
                        &rt.store,
                        &mut state,
                        mid,
                        msid,
                        0,
                        0,
                        &mut out,
                    ));
                }
            }
            if stage < 4 {
                let kb_oid = state.sim.sepulchers.wings[wing_idx]
                    .as_ref()
                    .unwrap()
                    .keybox_npc_id
                    .expect("keybox must spawn on room clear");
                let kb_sid = WINGS[wing_idx].keyboxes[stage];
                assert!(on_npc_talk_sepulcher(
                    &rt.world_data,
                    &rt.store,
                    &mut state,
                    1,
                    kb_oid,
                    kb_sid,
                    &mut out,
                ));
                assert_eq!(item_count(&rt.store, c1, ITEM_CHAPEL_KEY), 1);
            }
            let lock_oid = state.sim.sepulchers.wings[wing_idx]
                .as_ref()
                .unwrap()
                .lock_npc_id
                .expect("lock must spawn");
            let lock_sid = WINGS[wing_idx].locks[stage];
            assert!(on_npc_talk_sepulcher(
                &rt.world_data,
                &rt.store,
                &mut state,
                1,
                lock_oid,
                lock_sid,
                &mut out,
            ));
            assert!(
                door_is_open(&state, WINGS[wing_idx].doors[stage + 1]),
                "door {} must open after unlocking room {}",
                stage + 1,
                stage + 1
            );
            if stage < 4 {
                assert_eq!(item_count(&rt.store, c1, ITEM_CHAPEL_KEY), 0);
            }
        }

        // Boss chamber: Shadow of Halisha is spawned with FLAG_RAID_BOSS.
        let (boss_oid, boss_sid) = {
            let run = state.sim.sepulchers.wings[wing_idx].as_ref().unwrap();
            assert_eq!(run.stage, BOSS_STAGE);
            (run.boss_npc_id.unwrap(), run.boss_self_id.unwrap())
        };
        let boss_snap = state.hot_world.get_entity(boss_oid).unwrap();
        assert_ne!(boss_snap.flags & FLAG_RAID_BOSS, 0);

        // Move party into boss chamber, defeat Halisha -> Goblets + treasureboxes + exit ghost.
        let (bx, by, bz) = WINGS[wing_idx].boss_coords;
        for &m in &members {
            let _ = state.hot_world.set_position(m as u32, bx as f32, by as f32, bz as f32);
        }
        assert!(on_npc_killed(
            &rt.world_data,
            &rt.store,
            &mut state,
            boss_oid,
            boss_sid,
            bx,
            by,
            &mut out,
        ));
        let expected_goblet = goblet_for_halisha(boss_sid).unwrap();
        for &m in &members {
            assert_eq!(item_count(&rt.store, m, expected_goblet), 1);
        }
        let treasure_count = state
            .npc_world
            .npcs
            .values()
            .filter(|n| n.template.self_id == NPC_HALISHA_TREASUREBOX)
            .count();
        assert_eq!(treasure_count, 200);
        assert!(state.sim.sepulchers.wings[wing_idx]
            .as_ref()
            .unwrap()
            .exit_ghost_npc_id
            .is_some());

        // Cooldown tick ejects party, despawns all dynamic NPCs, and closes all 6 doors.
        state.sim.sepulchers.next_tick_ms = 0;
        tick_sepulchers(&mut state, 56 * 60_000, 2000.0, false, &mut out);
        assert!(state.sim.sepulchers.wings[wing_idx].is_none());
        assert_eq!(
            state
                .npc_world
                .npcs
                .values()
                .filter(|n| n.template.self_id == NPC_HALISHA_TREASUREBOX)
                .count(),
            0
        );
        for did in WINGS[wing_idx].doors {
            assert!(!door_is_open(&state, did));
        }
        let p1 = state.hot_world.get_entity(c1 as u32).unwrap();
        assert_eq!(p1.x as i32, SEPULCHER_HUB_COORDS.0);
    }

    #[test]
    fn wipe_disconnect_and_disband_clean_up_wing() {
        let (_tmp, rt, members, pid) = setup_runtime("cleanup");
        for &m in &members[3..] {
            let pass_spec = item_spec(&rt.world_data, ITEM_ENTRANCE_PASS, 1);
            rt.store.lock().unwrap().exchange_items(m, &[], &[pass_spec]).unwrap();
        }
        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        let keeper_obj = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == WINGS[0].keeper_id)
            .unwrap()
            .id;
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: WINGS[0].keeper_id,
            object_id: keeper_obj,
            name: "Conquerors Keeper".to_string(),
            title: String::new(),
        });
        state.sim.sepulchers.clock_override_ms = Some(60_000);
        // 1. Full wipe defers cleanup until tick_sepulchers.
        handle_bypass_sepulcher(&rt, &mut state, 1, &["sepulcher", "enter", "0"], &mut out);
        assert!(state.sim.sepulchers.wings[0].is_some());
        for &m in &members {
            assert!(state.hot_world.set_flags(m as u32, FLAG_REAL_PLAYER));
            on_player_died(&mut state, m);
        }
        assert!(state.sim.sepulchers.wings[0].is_some(), "wipe must defer to tick");
        tick_sepulchers(&mut state, 61_000, 2000.0, false, &mut out);
        assert!(state.sim.sepulchers.wings[0].is_none());

        // 2. Disconnect moves actor back to hub; disband cleans up the remaining party.
        let (kx, ky, kz) = (181_061, -85_595, -7_200);
        for &m in &members {
            let pass_spec = item_spec(&rt.world_data, ITEM_ENTRANCE_PASS, 1);
            rt.store.lock().unwrap().exchange_items(m, &[], &[pass_spec]).unwrap();
            assert!(state.hot_world.set_flags(m as u32, FLAG_ALIVE | FLAG_REAL_PLAYER));
            assert!(state.hot_world.set_position(m as u32, kx as f32, ky as f32, kz as f32));
        }
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: WINGS[0].keeper_id,
            object_id: keeper_obj,
            name: "Conquerors Keeper".to_string(),
            title: String::new(),
        });
        handle_bypass_sepulcher(&rt, &mut state, 1, &["sepulcher", "enter", "0"], &mut out);
        assert!(state.sim.sepulchers.wings[0].is_some());
        on_session_removed(&mut state, 1);
        let p1 = state.hot_world.get_entity(members[0] as u32).unwrap();
        assert_eq!(p1.x as i32, SEPULCHER_HUB_COORDS.0);
        // 3. Party disband immediately frees the occupied wing and closes doors.
        on_party_member_removed(&mut state, pid, members[1], true, &mut out);
        assert!(state.sim.sepulchers.wings[0].is_none());
        for did in WINGS[0].doors {
            assert!(!door_is_open(&state, did));
        }
    }

    #[test]
    fn all_four_wings_complete_room1_shared_keybox_8455() {
        for wing_idx in 0..NUM_WINGS {
            let (_tmp, rt, members, _pid) = setup_runtime(&format!("wing-{wing_idx}"));
            let c1 = members[0];
            {
                let pass_spec = item_spec(&rt.world_data, ITEM_ENTRANCE_PASS, 1);
                rt.store
                    .lock()
                    .unwrap()
                    .exchange_items(members[3], &[], &[pass_spec])
                    .unwrap();
            }
            let mut state = rt.state.lock().unwrap();
            let mut out = Vec::new();
            let keeper_oid = state
                .npc_world
                .npcs
                .values()
                .find(|n| n.template.self_id == WINGS[wing_idx].keeper_id)
                .unwrap()
                .id;
            let (kx, ky, kz) = {
                let s = state.hot_world.get_entity(keeper_oid).unwrap();
                (s.x, s.y, s.z)
            };
            for &m in &members {
                assert!(state.hot_world.set_position(m as u32, kx, ky, kz));
            }
            state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: WINGS[wing_idx].keeper_id,
                object_id: keeper_oid,
                name: WINGS[wing_idx].name.to_string(),
                title: String::new(),
            });
            state.sim.sepulchers.clock_override_ms = Some(60_000);
            let arg = wing_idx.to_string();
            handle_bypass_sepulcher(&rt, &mut state, 1, &["sepulcher", "enter", &arg], &mut out);
            assert!(
                state.sim.sepulchers.wings[wing_idx].is_some(),
                "wing {wing_idx} must enter cleanly"
            );

            let (rx, ry, rz) = WINGS[wing_idx].room_centers[0];
            assert!(state.hot_world.set_position(c1 as u32, rx as f32, ry as f32, rz as f32));
            let trig_oid = state.sim.sepulchers.wings[wing_idx]
                .as_ref()
                .unwrap()
                .trigger_npc_id
                .unwrap();
            assert!(on_npc_talk_sepulcher(
                &rt.world_data,
                &rt.store,
                &mut state,
                1,
                trig_oid,
                WINGS[wing_idx].triggerboxes[0],
                &mut out,
            ));
            let wave_ids: Vec<u32> = state.sim.sepulchers.wings[wing_idx]
                .as_ref()
                .unwrap()
                .wave_alive
                .iter()
                .copied()
                .collect();
            for mid in wave_ids {
                let msid = state.npc_world.npcs.get(&mid).unwrap().template.self_id;
                assert!(on_npc_killed(
                    &rt.world_data,
                    &rt.store,
                    &mut state,
                    mid,
                    msid,
                    rx,
                    ry,
                    &mut out,
                ));
            }
            let kb_oid = state.sim.sepulchers.wings[wing_idx]
                .as_ref()
                .unwrap()
                .keybox_npc_id
                .expect("shared keybox 8455 must spawn in room 1");
            assert!(on_npc_talk_sepulcher(
                &rt.world_data,
                &rt.store,
                &mut state,
                1,
                kb_oid,
                NPC_KEYBOX_BASIC,
                &mut out,
            ));
            assert_eq!(
                item_count(&rt.store, c1, ITEM_CHAPEL_KEY),
                1,
                "wing {wing_idx} shared keybox 8455 must award Chapel Key"
            );
            let lock_oid = state.sim.sepulchers.wings[wing_idx]
                .as_ref()
                .unwrap()
                .lock_npc_id
                .expect("room 1 lock must spawn after keybox 8455");
            assert!(on_npc_talk_sepulcher(
                &rt.world_data,
                &rt.store,
                &mut state,
                1,
                lock_oid,
                WINGS[wing_idx].locks[0],
                &mut out,
            ));
            assert!(door_is_open(&state, WINGS[wing_idx].doors[1]));
            assert_eq!(item_count(&rt.store, c1, ITEM_CHAPEL_KEY), 0);
        }
    }

    #[test]
    fn unauthenticated_bypass_teleports_rejected_and_seat_cleaned() {
        let (_tmp, rt, members, _pid) = setup_runtime("bypass-auth");
        let c1 = members[0];
        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        let orig = state.hot_world.get_entity(c1 as u32).unwrap();

        // No active_npc_talk -> every bypass rejected, zero teleport.
        for cmd in ["exit", "tp_hub", "tp_outer", "tp_argos"] {
            state.sessions.get_mut(&1).unwrap().active_npc_talk = None;
            handle_bypass_sepulcher(&rt, &mut state, 1, &["sepulcher", cmd], &mut out);
            let after = state.hot_world.get_entity(c1 as u32).unwrap();
            assert_eq!((after.x, after.y, after.z), (orig.x, orig.y, orig.z));
        }

        // Valid ghost talk but out of range -> rejected.
        let wigoth_oid = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == NPC_WIGOTH_GHOST_B)
            .unwrap()
            .id;
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: NPC_WIGOTH_GHOST_B,
            object_id: wigoth_oid,
            name: "Ghost of Wigoth".to_string(),
            title: String::new(),
        });
        handle_bypass_sepulcher(&rt, &mut state, 1, &["sepulcher", "tp_outer"], &mut out);
        let after_far = state.hot_world.get_entity(c1 as u32).unwrap();
        assert_eq!((after_far.x, after_far.y, after_far.z), (orig.x, orig.y, orig.z));

        // Near ghost but in_rift -> rejected.
        let wsnap = state.hot_world.get_entity(wigoth_oid).unwrap();
        assert!(state.hot_world.set_position(c1 as u32, wsnap.x, wsnap.y, wsnap.z));
        state.sessions.get_mut(&1).unwrap().in_rift = true;
        handle_bypass_sepulcher(&rt, &mut state, 1, &["sepulcher", "tp_hub"], &mut out);
        let after_rift = state.hot_world.get_entity(c1 as u32).unwrap();
        assert_eq!((after_rift.x, after_rift.y, after_rift.z), (wsnap.x, wsnap.y, wsnap.z));
        state.sessions.get_mut(&1).unwrap().in_rift = false;

        // Wrong NPC (keeper cannot execute tp_argos).
        let keeper_oid = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == WINGS[0].keeper_id)
            .unwrap()
            .id;
        let ksnap = state.hot_world.get_entity(keeper_oid).unwrap();
        assert!(state.hot_world.set_position(c1 as u32, ksnap.x, ksnap.y, ksnap.z));
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: WINGS[0].keeper_id,
            object_id: keeper_oid,
            name: "Conquerors Keeper".to_string(),
            title: String::new(),
        });
        handle_bypass_sepulcher(&rt, &mut state, 1, &["sepulcher", "tp_argos"], &mut out);
        let after_wrong = state.hot_world.get_entity(c1 as u32).unwrap();
        assert_eq!((after_wrong.x, after_wrong.y, after_wrong.z), (ksnap.x, ksnap.y, ksnap.z));

        // Authenticated tp_outer as sole remaining member in a wing releases the wing cleanly.
        state.sim.sepulchers.wings[0] = Some(SepulcherRun {
            party_id: 99,
            members: vec![c1],
            deadline_ms: i64::MAX,
            stage: BOSS_STAGE,
            wave_variant: None,
            wave_substage: 0,
            trigger_npc_id: None,
            keybox_npc_id: None,
            lock_npc_id: None,
            boss_npc_id: None,
            boss_self_id: None,
            boss_killed: true,
            exit_ghost_npc_id: None,
            wave_alive: HashSet::new(),
            spawned_npcs: Vec::new(),
        });
        assert!(state.hot_world.set_position(c1 as u32, wsnap.x, wsnap.y, wsnap.z));
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: NPC_WIGOTH_GHOST_B,
            object_id: wigoth_oid,
            name: "Ghost of Wigoth".to_string(),
            title: String::new(),
        });
        handle_bypass_sepulcher(&rt, &mut state, 1, &["sepulcher", "tp_outer"], &mut out);
        assert!(state.sim.sepulchers.wings[0].is_none());
        let after_ok = state.hot_world.get_entity(c1 as u32).unwrap();
        assert_eq!(after_ok.x as i32, IMPERIAL_TOMB_OUTER_COORDS.0);
    }

    #[test]
    fn halisha_kill_via_kill_rewards_fires_saga_quest_credit() {
        use std::collections::BTreeMap;
        let (_tmp, rt, members, _pid) = setup_runtime("halisha-quest");
        let c1 = members[0];
        let vars: BTreeMap<String, String> = [("cond".to_string(), "6".to_string())]
            .into_iter()
            .collect();
        {
            let mut st = rt.store.lock().unwrap();
            st.apply_quest_step(
                c1,
                70,
                "created",
                &BTreeMap::new(),
                "started",
                &vars,
                &[],
                &[],
                0,
                0,
                None,
                78,
            )
            .unwrap();
        }
        let loaded_quests = rt.store.lock().unwrap().quests_for_character(c1).unwrap();
        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.actor.as_mut().unwrap().class_id = 5; // Paladin -> Q70 Saga of the Phoenix Knight
            s.quest_states = loaded_quests;
            s.quest_states_loaded = true;
        }
        let (bx, by, bz) = WINGS[0].boss_coords;
        assert!(state.hot_world.set_position(c1 as u32, bx as f32, by as f32, bz as f32));
        state.sim.sepulchers.wings[0] = Some(SepulcherRun {
            party_id: 77,
            members: vec![c1],
            deadline_ms: i64::MAX,
            stage: BOSS_STAGE,
            wave_variant: None,
            wave_substage: 0,
            trigger_npc_id: None,
            keybox_npc_id: None,
            lock_npc_id: None,
            boss_npc_id: None,
            boss_self_id: None,
            boss_killed: false,
            exit_ghost_npc_id: None,
            wave_alive: HashSet::new(),
            spawned_npcs: Vec::new(),
        });
        let boss_oid = spawn_halisha_test_boss(&rt.world_data, &mut state, 0, 10339, bx, by, bz);
        super::super::kill_rewards::on_npc_killed(
            &rt.world_data,
            &rt.store,
            &mut state,
            c1 as u32,
            boss_oid,
            0,
            &mut out,
        );
        assert_eq!(item_count(&rt.store, c1, ITEM_GOBLET_ALECTIA), 1);
        let q70_cond = state
            .sessions
            .get(&1)
            .unwrap()
            .quest_states
            .iter()
            .find(|q| q.quest_id == 70)
            .and_then(|q| q.variables.get("cond"))
            .map(String::as_str);
        assert_eq!(q70_cond, Some("7"), "Halisha kill must reach quests::on_npc_kill for Q70");
    }

    #[test]
    fn saga_sepulcher_boss_13047_kill_via_kill_rewards_fires_q70_cond9() {
        use std::collections::BTreeMap;
        let (_tmp, rt, members, _pid) = setup_runtime("saga-boss-13047");
        let c1 = members[0];
        let vars: BTreeMap<String, String> = [("cond".to_string(), "8".to_string())]
            .into_iter()
            .collect();
        rt.store
            .lock()
            .unwrap()
            .apply_quest_step(
                c1,
                70,
                "created",
                &BTreeMap::new(),
                "started",
                &vars,
                &[],
                &[],
                0,
                0,
                None,
                78,
            )
            .unwrap();
        let loaded_quests = rt.store.lock().unwrap().quests_for_character(c1).unwrap();
        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.actor.as_mut().unwrap().class_id = 5;
            s.quest_states = loaded_quests;
            s.quest_states_loaded = true;
        }
        let (rx, ry, rz) = WINGS[0].room_centers[4];
        assert!(state.hot_world.set_position(c1 as u32, rx as f32, ry as f32, rz as f32));
        state.sim.sepulchers.wings[0] = Some(SepulcherRun {
            party_id: 78,
            members: vec![c1],
            deadline_ms: i64::MAX,
            stage: 4,
            wave_variant: Some(1),
            wave_substage: 1,
            trigger_npc_id: None,
            keybox_npc_id: None,
            lock_npc_id: None,
            boss_npc_id: None,
            boss_self_id: None,
            boss_killed: false,
            exit_ghost_npc_id: None,
            wave_alive: HashSet::new(),
            spawned_npcs: Vec::new(),
        });
        let boss_oid = spawn_sepulcher_npc(
            &rt.world_data,
            &mut state,
            0,
            13047,
            "R51 Roomboss Clanbuff1",
            false,
            rx,
            ry,
            rz,
            0,
            2000.0,
            false,
            &mut out,
        )
        .unwrap();
        state.sim.sepulchers.wings[0]
            .as_mut()
            .unwrap()
            .wave_alive
            .insert(boss_oid);
        super::super::kill_rewards::on_npc_killed(
            &rt.world_data,
            &rt.store,
            &mut state,
            c1 as u32,
            boss_oid,
            0,
            &mut out,
        );
        let q70_cond = state
            .sessions
            .get(&1)
            .unwrap()
            .quest_states
            .iter()
            .find(|q| q.quest_id == 70)
            .and_then(|q| q.variables.get("cond"))
            .map(String::as_str);
        assert_eq!(q70_cond, Some("9"), "Saga sepulcher boss 13047 kill must advance Q70 8 -> 9");
    }

    #[test]
    fn member_exiting_after_halisha_leaves_party_and_treasure_boxes_intact() {
        let (_tmp, rt, members, _pid) = setup_runtime("post-boss-exit");
        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        let (bx, by, bz) = WINGS[0].room_centers[BOSS_STAGE];
        state.sim.sepulchers.wings[0] = Some(SepulcherRun {
            party_id: 91,
            members: members.to_vec(),
            deadline_ms: i64::MAX,
            stage: BOSS_STAGE,
            wave_variant: None,
            wave_substage: 0,
            trigger_npc_id: None,
            keybox_npc_id: None,
            lock_npc_id: None,
            boss_npc_id: None,
            boss_self_id: Some(10339),
            boss_killed: true,
            exit_ghost_npc_id: None,
            wave_alive: HashSet::new(),
            spawned_npcs: Vec::new(),
        });
        let ghost_oid = spawn_sepulcher_npc(
            &rt.world_data,
            &mut state,
            0,
            NPC_WIGOTH_GHOST_B,
            "Ghost of Wigoth",
            true,
            bx,
            by,
            bz,
            0,
            2000.0,
            false,
            &mut out,
        )
        .unwrap();
        state.sim.sepulchers.wings[0]
            .as_mut()
            .unwrap()
            .exit_ghost_npc_id = Some(ghost_oid);
        spawn_halisha_treasureboxes(&rt.world_data, &mut state, 0, 2000.0, false, &mut out);
        assert_eq!(
            state
                .npc_world
                .npcs
                .values()
                .filter(|n| n.template.self_id == NPC_HALISHA_TREASUREBOX)
                .count(),
            200
        );

        // Member 1 exits via Ghost of Wigoth -> members 2..4 & all 200 boxes remain!
        for conn in 1..=4u64 {
            assert!(state.hot_world.set_position(
                members[(conn - 1) as usize] as u32,
                bx as f32,
                by as f32,
                bz as f32
            ));
            state.sessions.get_mut(&conn).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: NPC_WIGOTH_GHOST_B,
                object_id: ghost_oid,
                name: "Ghost of Wigoth".to_string(),
                title: String::new(),
            });
        }
        handle_bypass_sepulcher(&rt, &mut state, 1, &["sepulcher", "tp_outer"], &mut out);
        assert!(state.sim.sepulchers.wings[0].is_some());
        assert_eq!(
            state.sim.sepulchers.wings[0].as_ref().unwrap().members,
            members[1..].to_vec()
        );
        assert_eq!(
            state
                .npc_world
                .npcs
                .values()
                .filter(|n| n.template.self_id == NPC_HALISHA_TREASUREBOX)
                .count(),
            200
        );

        // Remaining members 2, 3 leave -> wing stays open until member 4 (last living) exits.
        handle_bypass_sepulcher(&rt, &mut state, 2, &["sepulcher", "exit"], &mut out);
        handle_bypass_sepulcher(&rt, &mut state, 3, &["sepulcher", "exit"], &mut out);
        assert!(state.sim.sepulchers.wings[0].is_some());
        handle_bypass_sepulcher(&rt, &mut state, 4, &["sepulcher", "exit"], &mut out);
        assert!(state.sim.sepulchers.wings[0].is_none());
        assert_eq!(
            state
                .npc_world
                .npcs
                .values()
                .filter(|n| n.template.self_id == NPC_HALISHA_TREASUREBOX)
                .count(),
            0
        );
    }

    fn spawn_halisha_test_boss(
        world_data: &LoadedWorldData,
        state: &mut WorldState,
        wing_idx: usize,
        boss_self_id: u32,
        x: i32,
        y: i32,
        z: i32,
    ) -> u32 {
        let mut out = Vec::new();
        let oid = spawn_sepulcher_npc(
            world_data,
            state,
            wing_idx,
            boss_self_id,
            "Halisha Alectia",
            false,
            x,
            y,
            z,
            0,
            2000.0,
            false,
            &mut out,
        )
        .unwrap();
        let run = state.sim.sepulchers.wings[wing_idx].as_mut().unwrap();
        run.boss_npc_id = Some(oid);
        run.boss_self_id = Some(boss_self_id);
        oid
    }

    #[test]
    fn party_member_outside_sepulchers_not_teleported_on_leave() {
        let (_tmp, rt, members, pid) = setup_runtime("outside-member");
        let outsider = members[3];
        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        let (ox, oy, oz) = (83_400_i32, 147_900_i32, -3_400_i32); // Giran town
        assert!(state.hot_world.set_position(outsider as u32, ox as f32, oy as f32, oz as f32));
        state.sim.sepulchers.wings[0] = Some(SepulcherRun {
            party_id: pid,
            members: vec![members[0], members[1], members[2]], // outsider intentionally excluded
            deadline_ms: i64::MAX,
            stage: 0,
            wave_variant: None,
            wave_substage: 0,
            trigger_npc_id: None,
            keybox_npc_id: None,
            lock_npc_id: None,
            boss_npc_id: None,
            boss_self_id: None,
            boss_killed: false,
            exit_ghost_npc_id: None,
            wave_alive: HashSet::new(),
            spawned_npcs: Vec::new(),
        });
        on_party_member_removed(&mut state, pid, outsider, false, &mut out);
        let after = state.hot_world.get_entity(outsider as u32).unwrap();
        assert_eq!((after.x as i32, after.y as i32, after.z as i32), (ox, oy, oz));
        assert!(state.sim.sepulchers.wings[0].is_some());
    }

    #[test]
    fn sepulcher_door_geodata_barrier_blocks_and_opens() {
        let (_tmp, rt, _members, _pid) = setup_runtime("door-geo");
        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        let door_id = WINGS[0].doors[0]; // 25150011 conq_mos at x=181195, y=-85594, z=-7064
        let west = (181_100, -85_594, -7_150);
        let east = (181_300, -85_594, -7_150);
        let rx = l2_geodata_core::region_x_of(181_195);
        let ry = l2_geodata_core::region_y_of(-85_594);
        let zb = (-7_150_i16).to_le_bytes();
        state
            .geodata
            .register_test_region(rx, ry, vec![0i32; l2_geodata_core::L2J_REGION_BLOCKS], vec![0u8, zb[0], zb[1]])
            .unwrap();
        assert!(
            !state.geodata.has_line_of_sight(west, east),
            "closed sepulcher door must block LoS"
        );
        assert!(
            !state.geodata.can_walk_straight(west, east),
            "closed sepulcher door must block movement"
        );
        set_wing_door_open(&mut state, door_id, true, &mut out);
        assert!(
            state.geodata.has_line_of_sight(west, east),
            "opened sepulcher door must clear LoS barrier"
        );
        assert!(
            state.geodata.can_walk_straight(west, east),
            "opened sepulcher door must clear movement barrier"
        );
        set_wing_door_open(&mut state, door_id, false, &mut out);
        assert!(
            !state.geodata.has_line_of_sight(west, east),
            "re-closed sepulcher door must restore LoS barrier"
        );
        assert!(
            !state.geodata.can_walk_straight(west, east),
            "re-closed sepulcher door must restore movement barrier"
        );
    }

    #[test]
    fn chapel_key_loss_on_exit_kick_disconnect_and_lock_talk_respawns_keybox() {
        let (_tmp, rt, members, pid) = setup_runtime("chapel-key-recovery");
        let [c1, c2, c3, c4] = members;
        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        let (rx, ry, rz) = WINGS[0].room_centers[0];
        for cid in members {
            let _ = state
                .hot_world
                .set_position(cid as u32, rx as f32, ry as f32, rz as f32);
        }
        let keeper_obj = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == WINGS[0].keeper_id)
            .unwrap()
            .id;
        state.sim.sepulchers.wings[0] = Some(SepulcherRun {
            party_id: pid,
            members: vec![c1, c2, c3, c4],
            deadline_ms: i64::MAX,
            stage: 0,
            wave_variant: None,
            wave_substage: 0,
            trigger_npc_id: None,
            keybox_npc_id: None,
            lock_npc_id: None,
            boss_npc_id: None,
            boss_self_id: None,
            boss_killed: false,
            exit_ghost_npc_id: None,
            wave_alive: HashSet::new(),
            spawned_npcs: Vec::new(),
        });
        spawn_room_keybox_or_dukes_lock(&rt.world_data, &mut state, 0, 0, 2000.0, false, &mut out);
        let kb1 = state.sim.sepulchers.wings[0].as_ref().unwrap().keybox_npc_id.unwrap();
        let kb_sid = WINGS[0].keyboxes[0];
        let lock_sid = WINGS[0].locks[0];
        assert!(on_npc_talk_sepulcher(&rt.world_data, &rt.store, &mut state, 1, kb1, kb_sid, &mut out));
        assert_eq!(item_count(&rt.store, c1, ITEM_CHAPEL_KEY), 1);
        assert!(state.sim.sepulchers.wings[0].as_ref().unwrap().keybox_npc_id.is_none());
        let lock_oid = state.sim.sepulchers.wings[0].as_ref().unwrap().lock_npc_id.unwrap();

        // Negative control: departing member without key leaves key holder and lock intact (no Key Box respawn).
        depart_char_from_wing(
            &rt.world_data, &rt.store, &mut state, c2, SEPULCHER_HUB_COORDS, 2000.0, false, &mut out,
        );
        assert_eq!(item_count(&rt.store, c1, ITEM_CHAPEL_KEY), 1);
        assert!(state.sim.sepulchers.wings[0].as_ref().unwrap().keybox_npc_id.is_none());

        // Add c2 back to wing for kick/disconnect/destroy checks.
        state.sim.sepulchers.wings[0].as_mut().unwrap().members.push(c2);
        let _ = state.hot_world.set_position(c2 as u32, rx as f32, ry as f32, rz as f32);

        // Exit by key holder (c1) confiscates key and respawns Key Box while keeping Lock.
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: WINGS[0].keeper_id,
            object_id: keeper_obj,
            name: "Conquerors Keeper".to_string(),
            title: String::new(),
        });
        depart_char_from_wing(
            &rt.world_data, &rt.store, &mut state, c1, SEPULCHER_HUB_COORDS, 2000.0, false, &mut out,
        );
        assert_eq!(item_count(&rt.store, c1, ITEM_CHAPEL_KEY), 0);
        let kb2 = state.sim.sepulchers.wings[0].as_ref().unwrap().keybox_npc_id.expect("Key Box must respawn after key holder exit");
        assert_eq!(state.sim.sepulchers.wings[0].as_ref().unwrap().lock_npc_id, Some(lock_oid));

        // Kick of key holder (c2) queues & drains confiscation + Key Box respawn.
        assert!(on_npc_talk_sepulcher(&rt.world_data, &rt.store, &mut state, 2, kb2, kb_sid, &mut out));
        assert_eq!(item_count(&rt.store, c2, ITEM_CHAPEL_KEY), 1);
        on_party_member_removed(&mut state, pid, c2, false, &mut out);
        drain_pending_chapel_key_recovery(&rt.world_data, &rt.store, &mut state, &mut out);
        assert_eq!(item_count(&rt.store, c2, ITEM_CHAPEL_KEY), 0);
        let kb3 = state.sim.sepulchers.wings[0].as_ref().unwrap().keybox_npc_id.expect("Key Box must respawn after key holder kick");

        // Disconnect of key holder (c3) queues & drains confiscation + Key Box respawn.
        assert!(on_npc_talk_sepulcher(&rt.world_data, &rt.store, &mut state, 3, kb3, kb_sid, &mut out));
        assert_eq!(item_count(&rt.store, c3, ITEM_CHAPEL_KEY), 1);
        on_session_removed(&mut state, 3);
        drain_pending_chapel_key_recovery(&rt.world_data, &rt.store, &mut state, &mut out);
        assert_eq!(item_count(&rt.store, c3, ITEM_CHAPEL_KEY), 0);
        let kb4 = state.sim.sepulchers.wings[0].as_ref().unwrap().keybox_npc_id.expect("Key Box must respawn after key holder disconnect");

        // Destroy/external loss by remaining member (c4) recovers on Gatekeeper Lock talk.
        assert!(on_npc_talk_sepulcher(&rt.world_data, &rt.store, &mut state, 4, kb4, kb_sid, &mut out));
        assert_eq!(item_count(&rt.store, c4, ITEM_CHAPEL_KEY), 1);
        rt.store.lock().unwrap().debit_items_multi(&[(c4, ITEM_CHAPEL_KEY, 1)]).unwrap();
        assert_eq!(item_count(&rt.store, c4, ITEM_CHAPEL_KEY), 0);
        assert!(on_npc_talk_sepulcher(&rt.world_data, &rt.store, &mut state, 4, lock_oid, lock_sid, &mut out));
        assert!(
            state.sim.sepulchers.wings[0].as_ref().unwrap().keybox_npc_id.is_some(),
            "Lock talk without any party key must respawn Key Box"
        );
    }
}
