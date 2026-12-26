//! Lineage 2 Chronicle 4 Boats & Vehicles runtime (Layer 1, 0 bots).
//!
//! Manages scheduled sea ferries anchored to the canonical C4 Wharf Manager
//! spawns in `data/Npcs/Spawns/spawns.json`:
//! - Boat `600_001`: Talking Island Harbor <-> Gludin Harbor (tickets `1074` / `1075`, 2000 Adena)
//! - Boat `600_002`: Talking Island Harbor <-> Giran Harbor (tickets `3945` / `3946`, 8000 Adena)
//!
//! Protocol opcodes:
//! - C->S `0x5c`: `GetOnVehicle` (17B) / `MoveToLocationInVehicle` (29B)
//! - C->S `0x5d`: `GetOffVehicle` (17B) / `CannotMoveAnymoreInVehicle` (21B)
//! - S->C `0x59` `VehicleInfo`, `0x5a` `VehicleDeparture`, `0x5b` `VehicleCheckLocation`,
//!   `0x5c` `GetOnVehicle`, `0x5d` `GetOffVehicle`, `0x71` `MoveToLocationInVehicle`,
//!   `0x72` `StopMoveInVehicle`, `0x73` `ValidateLocationInVehicle`.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};

use l2_c4_protocol::vehicle_packets::{
    encode_get_off_vehicle, encode_get_on_vehicle, encode_move_to_location_in_vehicle,
    encode_stop_move_in_vehicle, encode_validate_location_in_vehicle,
    encode_vehicle_check_location, encode_vehicle_departure, encode_vehicle_info,
};

use l2_sim_clock::SimClock;

use super::aoi::{broadcast_to_player_and_viewers, refresh_all_aoi};
use super::items::refresh_actor_equipment_and_stats;
use super::npc_dialog;
use super::session::queue_send;
use super::{
    coords_within_world_bounds, f64_to_i32, ConnPhase, GameRuntime, OutboundCmd, WorldState,
    FLAG_ALIVE,
};
use crate::persistence::{AddItemSpec, WorldStore};

pub(super) const BOAT_TI_GLUDIN_ID: i32 = 600_001;
pub(super) const BOAT_TI_GIRAN_ID: i32 = 600_002;

const ADENA_ITEM_ID: u32 = 57;

const WHARF_FIRON_TI_NPC_ID: u32 = 7047;
const WHARF_CLANCY_GLUDIN_NPC_ID: u32 = 7387;
const WHARF_FELTON_GIRAN_NPC_ID: u32 = 7879;

const TICKET_TI_TO_GLUDIN: u32 = 1074;
const TICKET_GLUDIN_TO_TI: u32 = 1075;
const TICKET_TI_TO_GIRAN: u32 = 3945;
const TICKET_GIRAN_TO_TI: u32 = 3946;

pub(super) const BOAT_MOVE_SPEED: i32 = 350;
pub(super) const BOAT_ROTATION_SPEED: i32 = 800;
const DOCK_WAIT_MS: u64 = 60_000;
const CHECK_LOCATION_INTERVAL_MS: u64 = 2_000;
const BOARDING_RADIUS: f64 = 1_000.0;
const BOARDING_MAX_Z_DELTA: f64 = 300.0;
const WHARF_TALK_RADIUS: f64 = 500.0;
const VEHICLE_AOI_RADIUS: f64 = 6_000.0;
const BOAT_DECK_MAX_XY: i32 = 400;
const BOAT_DECK_MAX_Z: i32 = 200;

#[derive(Clone, Copy, Debug)]
struct Waypoint {
    x: i32,
    y: i32,
    z: i32,
}

#[derive(Clone, Copy, Debug)]
struct TicketOffer {
    ticket_id: u32,
    name: &'static str,
    price: i64,
    boat_id: i32,
    route_label: &'static str,
}

const FIRON_OFFERS: &[TicketOffer] = &[
    TicketOffer {
        ticket_id: TICKET_TI_TO_GLUDIN,
        name: "Boat Ticket: Talking Island to Gludin",
        price: 2_000,
        boat_id: BOAT_TI_GLUDIN_ID,
        route_label: "Talking Island to Gludin Harbor",
    },
    TicketOffer {
        ticket_id: TICKET_TI_TO_GIRAN,
        name: "Boat Ticket: Talking Island to Giran",
        price: 8_000,
        boat_id: BOAT_TI_GIRAN_ID,
        route_label: "Talking Island to Giran Harbor",
    },
];

const CLANCY_OFFERS: &[TicketOffer] = &[TicketOffer {
    ticket_id: TICKET_GLUDIN_TO_TI,
    name: "Boat Ticket: Gludin to Talking Island",
    price: 2_000,
    boat_id: BOAT_TI_GLUDIN_ID,
    route_label: "Gludin Harbor to Talking Island",
}];

const FELTON_OFFERS: &[TicketOffer] = &[TicketOffer {
    ticket_id: TICKET_GIRAN_TO_TI,
    name: "Boat Ticket: Giran to Talking Island",
    price: 8_000,
    boat_id: BOAT_TI_GIRAN_ID,
    route_label: "Giran Harbor to Talking Island",
}];

const TI_GLUDIN_WAYPOINTS_AB: &[Waypoint] = &[
    Waypoint { x: -96_622, y: 261_660, z: -3_610 },
    Waypoint { x: -113_580, y: 260_000, z: -3_610 },
    Waypoint { x: -113_580, y: 210_000, z: -3_610 },
    Waypoint { x: -113_580, y: 150_576, z: -3_610 },
    Waypoint { x: -95_686, y: 150_576, z: -3_610 },
];

const TI_GLUDIN_WAYPOINTS_BA: &[Waypoint] = &[
    Waypoint { x: -95_686, y: 150_576, z: -3_610 },
    Waypoint { x: -113_580, y: 150_576, z: -3_610 },
    Waypoint { x: -113_580, y: 210_000, z: -3_610 },
    Waypoint { x: -113_580, y: 260_000, z: -3_610 },
    Waypoint { x: -96_622, y: 261_660, z: -3_610 },
];

const TI_GIRAN_WAYPOINTS_AB: &[Waypoint] = &[
    Waypoint { x: -95_600, y: 261_660, z: -3_610 },
    Waypoint { x: -55_000, y: 261_660, z: -3_610 },
    Waypoint { x: -10_000, y: 261_660, z: -3_610 },
    Waypoint { x: 25_000, y: 230_000, z: -3_610 },
    Waypoint { x: 48_950, y: 210_000, z: -3_610 },
    Waypoint { x: 48_950, y: 190_613, z: -3_610 },
];

const TI_GIRAN_WAYPOINTS_BA: &[Waypoint] = &[
    Waypoint { x: 48_950, y: 190_613, z: -3_610 },
    Waypoint { x: 48_950, y: 210_000, z: -3_610 },
    Waypoint { x: 25_000, y: 230_000, z: -3_610 },
    Waypoint { x: -10_000, y: 261_660, z: -3_610 },
    Waypoint { x: -55_000, y: 261_660, z: -3_610 },
    Waypoint { x: -95_600, y: 261_660, z: -3_610 },
];

#[derive(Clone, Copy, Debug)]
struct BoatLegDef {
    name: &'static str,
    ticket_id: u32,
    kick_pos: Waypoint,
    dock_heading: i32,
    waypoints: &'static [Waypoint],
}

#[derive(Clone, Copy, Debug)]
struct BoatDef {
    object_id: i32,
    leg_ab: BoatLegDef,
    leg_ba: BoatLegDef,
}

const BOAT_DEFS: &[BoatDef] = &[
    BoatDef {
        object_id: BOAT_TI_GLUDIN_ID,
        leg_ab: BoatLegDef {
            name: "Talking Island -> Gludin Harbor",
            ticket_id: TICKET_TI_TO_GLUDIN,
            kick_pos: Waypoint { x: -96_041, y: 261_133, z: -3_484 },
            dock_heading: 16_384,
            waypoints: TI_GLUDIN_WAYPOINTS_AB,
        },
        leg_ba: BoatLegDef {
            name: "Gludin Harbor -> Talking Island",
            ticket_id: TICKET_GLUDIN_TO_TI,
            kick_pos: Waypoint { x: -95_000, y: 150_576, z: -3_610 },
            dock_heading: 0,
            waypoints: TI_GLUDIN_WAYPOINTS_BA,
        },
    },
    BoatDef {
        object_id: BOAT_TI_GIRAN_ID,
        leg_ab: BoatLegDef {
            name: "Talking Island -> Giran Harbor",
            ticket_id: TICKET_TI_TO_GIRAN,
            kick_pos: Waypoint { x: -96_041, y: 261_133, z: -3_484 },
            dock_heading: 0,
            waypoints: TI_GIRAN_WAYPOINTS_AB,
        },
        leg_ba: BoatLegDef {
            name: "Giran Harbor -> Talking Island",
            ticket_id: TICKET_GIRAN_TO_TI,
            kick_pos: Waypoint { x: 48_200, y: 190_200, z: -3_520 },
            dock_heading: 49_152,
            waypoints: TI_GIRAN_WAYPOINTS_BA,
        },
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoatDirection {
    Ab,
    Ba,
}

impl BoatDirection {
    const fn flip(self) -> Self {
        match self {
            Self::Ab => Self::Ba,
            Self::Ba => Self::Ab,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoatPhase {
    Docked,
    Moving,
}

#[derive(Clone, Copy, Debug)]
struct PassengerState {
    conn_id: u64,
    char_id: i64,
    rel_x: i32,
    rel_y: i32,
    rel_z: i32,
}

#[derive(Clone, Debug)]
struct BoatState {
    def: BoatDef,
    direction: BoatDirection,
    phase: BoatPhase,
    x: f64,
    y: f64,
    z: f64,
    heading: i32,
    next_wp_idx: usize,
    dock_until_ms: u64,
    last_check_ms: u64,
    passengers: BTreeMap<i64, PassengerState>,
    viewers: HashSet<u64>,
}

impl BoatState {
    fn new(def: BoatDef) -> Self {
        let start = def.leg_ab.waypoints[0];
        Self {
            def,
            direction: BoatDirection::Ab,
            phase: BoatPhase::Docked,
            x: f64::from(start.x),
            y: f64::from(start.y),
            z: f64::from(start.z),
            heading: def.leg_ab.dock_heading,
            next_wp_idx: 1,
            dock_until_ms: DOCK_WAIT_MS,
            last_check_ms: 0,
            passengers: BTreeMap::new(),
            viewers: HashSet::new(),
        }
    }

    const fn active_leg(&self) -> &BoatLegDef {
        match self.direction {
            BoatDirection::Ab => &self.def.leg_ab,
            BoatDirection::Ba => &self.def.leg_ba,
        }
    }

    fn int_pos(&self) -> (i32, i32, i32) {
        (f64_to_i32(self.x), f64_to_i32(self.y), f64_to_i32(self.z))
    }

    fn status_label(&self) -> String {
        let (x, y, z) = self.int_pos();
        let phase = match self.phase {
            BoatPhase::Docked => "docked",
            BoatPhase::Moving => "sailing",
        };
        format!(
            "{}: {} [{}] ({}, {}, {}) passengers={}",
            self.def.object_id,
            self.active_leg().name,
            phase,
            x,
            y,
            z,
            self.passengers.len()
        )
    }
}

#[derive(Clone, Debug)]
pub(super) struct VehicleManager {
    boats: BTreeMap<i32, BoatState>,
    char_to_boat: BTreeMap<i64, i32>,
}

impl Default for VehicleManager {
    fn default() -> Self {
        let mut boats = BTreeMap::new();
        for &def in BOAT_DEFS {
            boats.insert(def.object_id, BoatState::new(def));
        }
        Self {
            boats,
            char_to_boat: BTreeMap::new(),
        }
    }
}

impl VehicleManager {
    #[inline]
    pub(super) fn boat_id_for_char(&self, char_id: i64) -> i32 {
        self.char_to_boat.get(&char_id).copied().unwrap_or(0)
    }

    fn passenger_rel_pos(&self, char_id: i64) -> Option<(i32, i32, i32, i32)> {
        let boat_id = self.char_to_boat.get(&char_id).copied()?;
        let boat = self.boats.get(&boat_id)?;
        let p = boat.passengers.get(&char_id)?;
        Some((boat_id, p.rel_x, p.rel_y, p.rel_z))
    }
}

/// Patches the C4 `boat_id` dword (offset `13..17`: opcode 1B + x/y/z 12B)
/// in an encoded `UserInfo (0x04)` or `CharInfo (0x03)` payload.
pub(super) fn patch_entity_boat_id(packet: &mut [u8], boat_id: i32) {
    if packet.len() >= 17 && (packet[0] == 0x03 || packet[0] == 0x04) {
        packet[13..17].copy_from_slice(&boat_id.to_le_bytes());
    }
}

fn offers_for_wharf_npc(npc_self_id: u32) -> Option<&'static [TicketOffer]> {
    match npc_self_id {
        WHARF_FIRON_TI_NPC_ID => Some(FIRON_OFFERS),
        WHARF_CLANCY_GLUDIN_NPC_ID => Some(CLANCY_OFFERS),
        WHARF_FELTON_GIRAN_NPC_ID => Some(FELTON_OFFERS),
        _ => None,
    }
}

#[inline]
fn char_wire_id(char_id: i64) -> i32 {
    i32::try_from(char_id).unwrap_or(0)
}

#[inline]
fn char_entity_id(char_id: i64) -> u32 {
    u32::try_from(char_id).unwrap_or(0)
}

fn clamp_deck_offset(x: i32, y: i32, z: i32) -> (i32, i32, i32) {
    (
        x.clamp(-BOAT_DECK_MAX_XY, BOAT_DECK_MAX_XY),
        y.clamp(-BOAT_DECK_MAX_XY, BOAT_DECK_MAX_XY),
        z.clamp(-BOAT_DECK_MAX_Z, BOAT_DECK_MAX_Z),
    )
}

fn dist_2d(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    (ax - bx).hypot(ay - by)
}

fn heading_towards(from_x: f64, from_y: f64, to_x: f64, to_y: f64) -> i32 {
    let dx = to_x - from_x;
    let dy = to_y - from_y;
    if dx.abs() < 1e-6 && dy.abs() < 1e-6 {
        return 0;
    }
    let rad = dy.atan2(dx);
    let raw = (rad * 32_768.0 / std::f64::consts::PI).round();
    if !raw.is_finite() {
        return 0;
    }
    f64_to_i32(raw).rem_euclid(65_536)
}

fn send_action_failed(state: &mut WorldState, conn_id: u64, outbound: &mut Vec<OutboundCmd>) {
    let fail = l2_c4_protocol::game_responses::encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
}

fn send_system_speak(
    state: &mut WorldState,
    conn_id: u64,
    text: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        return;
    };
    let pkt = l2_c4_protocol::game_responses::encode_speak(char_wire_id(char_id), 0, "Harbor", text);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

fn broadcast_to_boat(
    state: &mut WorldState,
    boat_id: i32,
    pkt: &[u8],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(boat) = state.sim.vehicles.boats.get(&boat_id) else {
        return;
    };
    let mut recipients: Vec<u64> = boat.viewers.iter().copied().collect();
    for p in boat.passengers.values() {
        if !recipients.contains(&p.conn_id) {
            recipients.push(p.conn_id);
        }
    }
    recipients.sort_unstable();
    for conn_id in recipients {
        queue_send(&mut state.sessions, conn_id, pkt, outbound);
    }
}

fn sync_passenger_world_pos(
    state: &mut WorldState,
    store: Option<&Arc<Mutex<WorldStore>>>,
    char_id: i64,
    x: i32,
    y: i32,
    z: i32,
    persist: bool,
) {
    let entity_id = char_entity_id(char_id);
    let _ = state.hot_world.set_position(entity_id, x as f32, y as f32, z as f32);
    state.aoi_grid.upsert(entity_id, f64::from(x), f64::from(y));
    if persist {
        let head = state
            .char_to_conn
            .get(&char_id)
            .and_then(|cid| state.sessions.get(cid))
            .and_then(|s| s.actor.as_ref().map(|a| a.head))
            .unwrap_or(0);
        if let Some(store_arc) = store {
            if let Ok(mut st) = store_arc.lock() {
                let _ = st.record_location(char_id, x, y, z, head, true);
            }
        }
        state.last_committed_pos.insert(char_id, (x, y, z));
    }
}

fn emit_player_boat_identity_refresh(
    world_data: &super::LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    send_items_list: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let _ = refresh_actor_equipment_and_stats(
        world_data,
        store,
        state,
        conn_id,
        true,
        true,
        send_items_list,
        outbound,
    );
}

fn is_player_move_blocked(state: &WorldState, conn_id: u64, now_ms: u64) -> bool {
    let Some(session) = state.sessions.get(&conn_id) else {
        return true;
    };
    if session.phase != ConnPhase::InWorld {
        return true;
    }
    let Some(actor) = session.actor.as_ref() else {
        return true;
    };
    let alive = state
        .hot_world
        .get_entity(char_entity_id(actor.char_id))
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
    let effects_can_move =
        l2_hot_combat_core::can_move(&super::effects::player_impairments(session, now_ms));
    !alive
        || actor.seated
        || actor.private_store_type != 0
        || session.combat.active_cast.is_some()
        || session.combat.swing_end_ms > now_ms
        || super::toggle_skills::is_fake_dead(session)
        || !effects_can_move
        || super::stat_sources::weight_penalty_blocks_move_for(state, conn_id)
}

fn is_player_eligible_to_board(state: &WorldState, conn_id: u64, now_ms: u64) -> Option<(i64, i32, i32, i32)> {
    if is_player_move_blocked(state, conn_id, now_ms) {
        return None;
    }
    let session = state.sessions.get(&conn_id)?;
    let actor = session.actor.as_ref()?;
    let snap = state.hot_world.get_entity(char_entity_id(actor.char_id))?;
    if session.active_trade.is_some()
        || session.fishing.is_some()
        || session.in_rift
        || super::olympiad::is_queued(state, actor.char_id)
        || super::olympiad::is_in_active_olympiad_match(state, actor.char_id)
        || state
            .arena_duel
            .as_ref()
            .is_some_and(|d| d.char_id == actor.char_id)
        || state.sim.vehicles.boat_id_for_char(actor.char_id) != 0
    {
        return None;
    }
    Some((
        actor.char_id,
        f64_to_i32(f64::from(snap.x)),
        f64_to_i32(f64::from(snap.y)),
        f64_to_i32(f64::from(snap.z)),
    ))
}

fn remove_passenger_internal(
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
) -> Option<(i32, Waypoint)> {
    let boat_id = state.sim.vehicles.char_to_boat.remove(&char_id)?;
    let boat = state.sim.vehicles.boats.get_mut(&boat_id)?;
    boat.passengers.remove(&char_id);
    boat.viewers.remove(&conn_id);
    Some((boat_id, boat.active_leg().kick_pos))
}

pub(super) fn on_session_removed(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let char_id = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id));
    for boat in state.sim.vehicles.boats.values_mut() {
        boat.viewers.remove(&conn_id);
    }
    if let Some(cid) = char_id {
        if let Some((boat_id, kick)) = remove_passenger_internal(state, conn_id, cid) {
            sync_passenger_world_pos(state, Some(store), cid, kick.x, kick.y, kick.z, true);
            let pkt = encode_get_off_vehicle(char_wire_id(cid), boat_id, kick.x, kick.y, kick.z);
            broadcast_to_boat(state, boat_id, &pkt, outbound);
        }
    }
}

pub(super) fn on_player_died(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<(i32, i32, i32)> {
    let char_id = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))?;
    let (boat_id, kick) = remove_passenger_internal(state, conn_id, char_id)?;
    sync_passenger_world_pos(state, Some(store), char_id, kick.x, kick.y, kick.z, true);
    let pkt = encode_get_off_vehicle(char_wire_id(char_id), boat_id, kick.x, kick.y, kick.z);
    broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
    Some((kick.x, kick.y, kick.z))
}

pub(super) fn on_player_teleported(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<(i32, i32, i32)> {
    for boat in state.sim.vehicles.boats.values_mut() {
        boat.viewers.remove(&conn_id);
    }
    let char_id = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))?;
    let (boat_id, kick) = remove_passenger_internal(state, conn_id, char_id)?;
    let pkt = encode_get_off_vehicle(char_wire_id(char_id), boat_id, kick.x, kick.y, kick.z);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    broadcast_to_boat(state, boat_id, &pkt, outbound);
    Some((kick.x, kick.y, kick.z))
}

pub(super) fn send_nearby_vehicles_on_enter(
    state: &mut WorldState,
    conn_id: u64,
    x: i32,
    y: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let px = f64::from(x);
    let py = f64::from(y);
    let mut to_send = Vec::new();
    for boat in state.sim.vehicles.boats.values_mut() {
        if dist_2d(px, py, boat.x, boat.y) <= VEHICLE_AOI_RADIUS {
            boat.viewers.insert(conn_id);
            let (bx, by, bz) = boat.int_pos();
            to_send.push(encode_vehicle_info(boat.def.object_id, bx, by, bz, boat.heading));
            if boat.phase == BoatPhase::Moving {
                let wp = boat.active_leg().waypoints[boat.next_wp_idx];
                to_send.push(encode_vehicle_departure(
                    boat.def.object_id,
                    BOAT_MOVE_SPEED,
                    BOAT_ROTATION_SPEED,
                    wp.x,
                    wp.y,
                    wp.z,
                ));
            }
        }
    }
    for pkt in to_send {
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}

/// Handles `ValidatePosition` while aboard a boat: replies with
/// `ValidateLocationInVehicle (0x73)` at the authoritative deck offset without
/// letting the client overwrite world coordinates.
pub(super) fn validate_position_in_vehicle(
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    head: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((boat_id, rel_x, rel_y, rel_z)) = state.sim.vehicles.passenger_rel_pos(char_id) else {
        return false;
    };
    let pkt = encode_validate_location_in_vehicle(
        char_wire_id(char_id),
        boat_id,
        rel_x,
        rel_y,
        rel_z,
        head,
    );
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    true
}

/// Handles `StopMove (0x36)` while aboard a boat: replies with
/// `StopMoveInVehicle (0x72)` at the authoritative deck offset without writing
/// mid-ocean coordinates to SQLite, broadcasting land `StopMove`, or triggering
/// `sync_water_state`.
pub(super) fn stop_move_in_vehicle_at_current(
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    head: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((boat_id, rel_x, rel_y, rel_z)) = state.sim.vehicles.passenger_rel_pos(char_id) else {
        return false;
    };
    let now_ms = state.wall_clock.now_ms();
    let reply_head = if is_player_move_blocked(state, conn_id, now_ms) {
        state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.head))
            .unwrap_or(0)
    } else {
        let norm_head = head.rem_euclid(65_536);
        if let Some(actor) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
            actor.head = norm_head;
        }
        norm_head
    };
    let pkt = encode_stop_move_in_vehicle(
        char_wire_id(char_id),
        boat_id,
        rel_x,
        rel_y,
        rel_z,
        reply_head,
    );
    broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
    true
}

impl GameRuntime {
    pub(super) fn on_get_on_vehicle(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        vehicle_id: i32,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let now_ms = state.wall_clock.now_ms();
        let Some((char_id, px, py, pz)) = is_player_eligible_to_board(state, conn_id, now_ms) else {
            if state.sessions.get(&conn_id).is_some_and(|s| s.phase == ConnPhase::InWorld) {
                send_action_failed(state, conn_id, outbound);
            }
            return;
        };
        let Some((bx, by, bz)) = state.sim.vehicles.boats.get(&vehicle_id).and_then(|boat| {
            if boat.phase != BoatPhase::Docked {
                return None;
            }
            if dist_2d(f64::from(px), f64::from(py), boat.x, boat.y) > BOARDING_RADIUS
                || (f64::from(pz) - boat.z).abs() > BOARDING_MAX_Z_DELTA
            {
                return None;
            }
            Some(boat.int_pos())
        }) else {
            send_action_failed(state, conn_id, outbound);
            return;
        };
        let (rel_x, rel_y, rel_z) = clamp_deck_offset(loc_x, loc_y, loc_z);
        super::combat::cancel_player_attack_and_approach(state, conn_id);
        let _ = state.hot_world.stop_movement(char_entity_id(char_id));
        super::movement::clear_water_state(state, conn_id, outbound);
        if let Some(boat) = state.sim.vehicles.boats.get_mut(&vehicle_id) {
            boat.viewers.insert(conn_id);
            boat.passengers.insert(
                char_id,
                PassengerState {
                    conn_id,
                    char_id,
                    rel_x,
                    rel_y,
                    rel_z,
                },
            );
            state.sim.vehicles.char_to_boat.insert(char_id, vehicle_id);
        } else {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        sync_passenger_world_pos(
            state,
            None,
            char_id,
            bx.saturating_add(rel_x),
            by.saturating_add(rel_y),
            bz.saturating_add(rel_z),
            false,
        );
        let pkt = encode_get_on_vehicle(char_wire_id(char_id), vehicle_id, rel_x, rel_y, rel_z);
        broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
        emit_player_boat_identity_refresh(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            false,
            outbound,
        );
    }

    pub(super) fn on_get_off_vehicle(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        vehicle_id: i32,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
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
        let now_ms = state.wall_clock.now_ms();
        let active_boat = state.sim.vehicles.boat_id_for_char(char_id);
        if active_boat == 0
            || active_boat != vehicle_id
            || is_player_move_blocked(state, conn_id, now_ms)
        {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        if !coords_within_world_bounds(loc_x, loc_y, loc_z) {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        let docked_in_range = state.sim.vehicles.boats.get(&vehicle_id).is_some_and(|b| {
            b.phase == BoatPhase::Docked
                && dist_2d(f64::from(loc_x), f64::from(loc_y), b.x, b.y) <= BOARDING_RADIUS
                && (f64::from(loc_z) - b.z).abs() <= BOARDING_MAX_Z_DELTA
        });
        if !docked_in_range {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        state.sim.vehicles.char_to_boat.remove(&char_id);
        if let Some(boat) = state.sim.vehicles.boats.get_mut(&vehicle_id) {
            boat.passengers.remove(&char_id);
        }
        sync_passenger_world_pos(
            state,
            Some(&self.store),
            char_id,
            loc_x,
            loc_y,
            loc_z,
            true,
        );
        let pkt = encode_get_off_vehicle(char_wire_id(char_id), vehicle_id, loc_x, loc_y, loc_z);
        broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
        refresh_all_aoi(
            state,
            self.opts.aoi_radius,
            self.opts.show_monster_level,
            outbound,
        );
        emit_player_boat_identity_refresh(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            false,
            outbound,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn on_move_to_location_in_vehicle(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        vehicle_id: i32,
        dst_x: i32,
        dst_y: i32,
        dst_z: i32,
        _orig_x: i32,
        _orig_y: i32,
        _orig_z: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let now_ms = state.wall_clock.now_ms();
        let Some(char_id) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        else {
            return;
        };
        if is_player_move_blocked(state, conn_id, now_ms)
            || state.sim.vehicles.boat_id_for_char(char_id) != vehicle_id
            || vehicle_id == 0
        {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        let (clamped_x, clamped_y, clamped_z) = clamp_deck_offset(dst_x, dst_y, dst_z);
        let Some((orig_x, orig_y, orig_z, wx, wy, wz)) =
            state.sim.vehicles.boats.get_mut(&vehicle_id).and_then(|boat| {
                let (bx, by, bz) = boat.int_pos();
                let p = boat.passengers.get_mut(&char_id)?;
                let orig = (p.rel_x, p.rel_y, p.rel_z);
                p.rel_x = clamped_x;
                p.rel_y = clamped_y;
                p.rel_z = clamped_z;
                Some((
                    orig.0,
                    orig.1,
                    orig.2,
                    bx.saturating_add(clamped_x),
                    by.saturating_add(clamped_y),
                    bz.saturating_add(clamped_z),
                ))
            })
        else {
            send_action_failed(state, conn_id, outbound);
            return;
        };
        sync_passenger_world_pos(state, None, char_id, wx, wy, wz, false);
        let pkt = encode_move_to_location_in_vehicle(
            char_wire_id(char_id),
            vehicle_id,
            clamped_x,
            clamped_y,
            clamped_z,
            orig_x,
            orig_y,
            orig_z,
        );
        broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
    }

    pub(super) fn on_cannot_move_anymore_in_vehicle(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        vehicle_id: i32,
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
        let now_ms = state.wall_clock.now_ms();
        if vehicle_id == 0
            || state.sim.vehicles.boat_id_for_char(char_id) != vehicle_id
            || is_player_move_blocked(state, conn_id, now_ms)
        {
            send_action_failed(state, conn_id, outbound);
            return;
        }
        let (clamped_x, clamped_y, clamped_z) = clamp_deck_offset(loc_x, loc_y, loc_z);
        let norm_head = head.rem_euclid(65_536);
        let Some((wx, wy, wz)) = state.sim.vehicles.boats.get_mut(&vehicle_id).and_then(|boat| {
            let (bx, by, bz) = boat.int_pos();
            let p = boat.passengers.get_mut(&char_id)?;
            p.rel_x = clamped_x;
            p.rel_y = clamped_y;
            p.rel_z = clamped_z;
            Some((
                bx.saturating_add(clamped_x),
                by.saturating_add(clamped_y),
                bz.saturating_add(clamped_z),
            ))
        }) else {
            send_action_failed(state, conn_id, outbound);
            return;
        };
        if let Some(actor) = state.sessions.get_mut(&conn_id).and_then(|s| s.actor.as_mut()) {
            actor.head = norm_head;
        }
        sync_passenger_world_pos(state, None, char_id, wx, wy, wz, false);
        let pkt = encode_stop_move_in_vehicle(
            char_wire_id(char_id),
            vehicle_id,
            clamped_x,
            clamped_y,
            clamped_z,
            norm_head,
        );
        broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
    }
}

fn render_wharf_html(
    vehicles: &VehicleManager,
    npc_self_id: u32,
    offers: &[TicketOffer],
    has_quest: bool,
) -> String {
    let mut html = String::from(
        "<html><body><font color=\"LEVEL\">Wharf Manager</font><br>Select a boat ticket to purchase:<br>",
    );
    for offer in offers {
        let status = vehicles
            .boats
            .get(&offer.boat_id)
            .map_or("unavailable", |b| match b.phase {
                BoatPhase::Docked => "docked",
                BoatPhase::Moving => "sailing",
            });
        html.push_str(&format!(
            "<a action=\"bypass boat-buy-ticket {}\">{} ({} Adena) [{}]</a><br>",
            offer.ticket_id, offer.route_label, offer.price, status
        ));
    }
    if has_quest {
        html.push_str(&format!(
            "<br><a action=\"bypass -h html {npc_self_id}-quest\">Quest</a>"
        ));
    }
    html.push_str("</body></html>");
    html
}

pub(super) fn on_npc_talk_wharf(
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(offers) = offers_for_wharf_npc(npc_self_id) else {
        return false;
    };
    let html = render_wharf_html(
        &state.sim.vehicles,
        npc_self_id,
        offers,
        super::quests::handles_npc(npc_self_id),
    );
    npc_dialog::send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
    true
}

pub(super) fn handle_bypass_boat_buy_ticket(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(ticket_id) = parts.get(1).and_then(|v| v.trim().parse::<u32>().ok()) else {
        send_action_failed(state, conn_id, outbound);
        return;
    };
    let Some((char_id, talk_self_id, talk_obj_id, expand_inv_level, max_load)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            let talk = s.active_npc_talk.as_ref()?;
            let alive = state
                .hot_world
                .get_entity(char_entity_id(actor.char_id))
                .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
            if !alive
                || actor.seated
                || actor.private_store_type != 0
                || s.active_trade.is_some()
                || super::toggle_skills::is_fake_dead(s)
            {
                return None;
            }
            Some((
                actor.char_id,
                talk.self_id,
                talk.object_id,
                actor.expand_inventory_level,
                actor.max_load,
            ))
        })
    else {
        send_action_failed(state, conn_id, outbound);
        return;
    };
    if super::teleport::refuse_karma_town_service(
        &runtime.world_data,
        state,
        conn_id,
        talk_obj_id,
        outbound,
    ) {
        return;
    }
    let Some(offer) = offers_for_wharf_npc(talk_self_id)
        .and_then(|offers| offers.iter().copied().find(|o| o.ticket_id == ticket_id))
    else {
        send_action_failed(state, conn_id, outbound);
        return;
    };
    let in_range = match (
        state.hot_world.get_entity(char_entity_id(char_id)),
        state.npc_world.npcs.get(&talk_obj_id),
    ) {
        (Some(snap), Some(npc)) if !npc.dead => {
            dist_2d(
                f64::from(snap.x),
                f64::from(snap.y),
                f64::from(npc.home_x),
                f64::from(npc.home_y),
            ) <= WHARF_TALK_RADIUS
                && (f64::from(snap.z) - f64::from(npc.home_z)).abs() <= WHARF_TALK_RADIUS
        }
        _ => false,
    };
    if !in_range {
        send_action_failed(state, conn_id, outbound);
        return;
    }

    let ticket_mass = runtime
        .world_data
        .item_wire
        .get(&offer.ticket_id)
        .map_or(0.0, |w| if w.mass.is_finite() && w.mass > 0.0 { w.mass } else { 0.0 });
    enum BuyReject {
        InsufficientAdena,
        InventoryFull,
        Overweight,
        StorageError,
    }
    let outcome: Result<(), BuyReject> = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return;
        };
        let total_adena: i64 = ch
            .items
            .iter()
            .filter(|it| it.self_id == ADENA_ITEM_ID && !it.equipped && it.amount > 0)
            .fold(0i64, |acc, it| acc.saturating_add(it.amount));
        let mut current_load = 0.0f64;
        for item in &ch.items {
            if item.amount <= 0 {
                continue;
            }
            if let Some(w) = runtime.world_data.item_wire.get(&item.self_id)
                && w.mass.is_finite()
                && w.mass > 0.0
            {
                current_load += (item.amount as f64) * w.mass;
            }
        }
        let has_ticket_stack = ch
            .items
            .iter()
            .any(|it| it.self_id == offer.ticket_id && it.amount > 0);
        let slot_limit = usize::try_from(super::inventory_limit(ch.race, expand_inv_level).max(0))
            .unwrap_or(0);
        if total_adena < offer.price {
            Err(BuyReject::InsufficientAdena)
        } else if !has_ticket_stack && ch.items.len() >= slot_limit {
            Err(BuyReject::InventoryFull)
        } else if ticket_mass > 0.0 && max_load > 0.0 && current_load + ticket_mass > max_load {
            Err(BuyReject::Overweight)
        } else {
            st.purchase_from_npc(
                char_id,
                offer.price,
                &[AddItemSpec {
                    self_id: offer.ticket_id,
                    name: offer.name.to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                }],
            )
            .map(|_| ())
            .map_err(|_| BuyReject::StorageError)
        }
    };

    if let Err(reason) = outcome {
        let msg = match reason {
            BuyReject::InsufficientAdena => "You do not have enough Adena.",
            BuyReject::InventoryFull => "Your inventory is full.",
            BuyReject::Overweight => "You have exceeded the weight limit.",
            BuyReject::StorageError => "Unable to complete boat ticket purchase.",
        };
        send_system_speak(state, conn_id, msg, outbound);
        send_action_failed(state, conn_id, outbound);
        return;
    }
    emit_player_boat_identity_refresh(
        &runtime.world_data,
        &runtime.store,
        state,
        conn_id,
        true,
        outbound,
    );
    send_system_speak(
        state,
        conn_id,
        &format!("Purchased {}.", offer.name),
        outbound,
    );
}

fn depart_boat(
    world_data: &super::LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    boat_id: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((leg, passenger_list)) = state.sim.vehicles.boats.get(&boat_id).and_then(|boat| {
        if boat.phase != BoatPhase::Docked {
            return None;
        }
        let list: Vec<PassengerState> = boat.passengers.values().copied().collect();
        Some((*boat.active_leg(), list))
    }) else {
        return false;
    };

    for p in passenger_list {
        let consumed = store
            .lock()
            .ok()
            .and_then(|mut st| st.consume_item_across_stacks(p.char_id, leg.ticket_id, 1).ok())
            .is_some();
        if consumed {
            emit_player_boat_identity_refresh(
                world_data,
                store,
                state,
                p.conn_id,
                true,
                outbound,
            );
        } else {
            state.sim.vehicles.char_to_boat.remove(&p.char_id);
            if let Some(boat) = state.sim.vehicles.boats.get_mut(&boat_id) {
                boat.passengers.remove(&p.char_id);
            }
            sync_passenger_world_pos(
                state,
                Some(store),
                p.char_id,
                leg.kick_pos.x,
                leg.kick_pos.y,
                leg.kick_pos.z,
                true,
            );
            let off_pkt = encode_get_off_vehicle(
                char_wire_id(p.char_id),
                boat_id,
                leg.kick_pos.x,
                leg.kick_pos.y,
                leg.kick_pos.z,
            );
            broadcast_to_player_and_viewers(state, p.conn_id, &off_pkt, outbound);
            emit_player_boat_identity_refresh(
                world_data,
                store,
                state,
                p.conn_id,
                false,
                outbound,
            );
            send_system_speak(
                state,
                p.conn_id,
                "You do not have the required boat ticket and were returned to the dock.",
                outbound,
            );
        }
    }

    let first_wp = leg.waypoints[1];
    if let Some(boat) = state.sim.vehicles.boats.get_mut(&boat_id) {
        boat.phase = BoatPhase::Moving;
        boat.next_wp_idx = 1;
        boat.heading = heading_towards(boat.x, boat.y, f64::from(first_wp.x), f64::from(first_wp.y));
        boat.last_check_ms = now_ms;
    } else {
        return false;
    }
    let dep_pkt = encode_vehicle_departure(
        boat_id,
        BOAT_MOVE_SPEED,
        BOAT_ROTATION_SPEED,
        first_wp.x,
        first_wp.y,
        first_wp.z,
    );
    broadcast_to_boat(state, boat_id, &dep_pkt, outbound);
    true
}

fn arrive_boat(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    boat_id: i32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((dest, next_heading, next_kick, passengers)) =
        state.sim.vehicles.boats.get_mut(&boat_id).and_then(|boat| {
            if boat.phase != BoatPhase::Moving {
                return None;
            }
            let leg = *boat.active_leg();
            let last_wp = *leg.waypoints.last()?;
            boat.x = f64::from(last_wp.x);
            boat.y = f64::from(last_wp.y);
            boat.z = f64::from(last_wp.z);
            boat.direction = boat.direction.flip();
            let next_leg = *boat.active_leg();
            boat.heading = next_leg.dock_heading;
            boat.phase = BoatPhase::Docked;
            boat.next_wp_idx = 1;
            boat.dock_until_ms = now_ms.saturating_add(DOCK_WAIT_MS);
            boat.last_check_ms = now_ms;
            let ps: Vec<PassengerState> = boat.passengers.values().copied().collect();
            Some((last_wp, next_leg.dock_heading, next_leg.kick_pos, ps))
        })
    else {
        return false;
    };

    // Keep live deck position at `dest + rel`, but persist dry-land `next_kick`
    // so a crash/restart never reloads docked passengers over water.
    for p in passengers {
        sync_passenger_world_pos(
            state,
            None,
            p.char_id,
            dest.x.saturating_add(p.rel_x),
            dest.y.saturating_add(p.rel_y),
            dest.z.saturating_add(p.rel_z),
            false,
        );
        let head = state
            .char_to_conn
            .get(&p.char_id)
            .and_then(|cid| state.sessions.get(cid))
            .and_then(|s| s.actor.as_ref().map(|a| a.head))
            .unwrap_or(0);
        if let Ok(mut st) = store.lock() {
            let _ = st.record_location(p.char_id, next_kick.x, next_kick.y, next_kick.z, head, true);
        }
        state.last_committed_pos.insert(p.char_id, (next_kick.x, next_kick.y, next_kick.z));
    }

    let chk_pkt = encode_vehicle_check_location(boat_id, dest.x, dest.y, dest.z, next_heading);
    broadcast_to_boat(state, boat_id, &chk_pkt, outbound);
    true
}

pub(super) fn tick_vehicles(
    world_data: &super::LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    dt_sec: f32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let mut any_passenger_moved = false;
    let boat_ids: Vec<i32> = state.sim.vehicles.boats.keys().copied().collect();
    let online_players: Vec<(u64, f64, f64)> = state
        .sessions
        .iter()
        .filter_map(|(&cid, s)| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            let snap = state.hot_world.get_entity(char_entity_id(actor.char_id))?;
            Some((cid, f64::from(snap.x), f64::from(snap.y)))
        })
        .collect();

    for boat_id in boat_ids {
        // 1. Refresh boat AOI viewers.
        let mut arrived_viewers: Vec<(u64, Vec<u8>, Option<Vec<u8>>)> = Vec::new();
        if let Some(boat) = state.sim.vehicles.boats.get_mut(&boat_id) {
            let mut next_viewers = HashSet::new();
            for &(cid, px, py) in &online_players {
                let is_passenger = boat.passengers.values().any(|p| p.conn_id == cid);
                if is_passenger || dist_2d(px, py, boat.x, boat.y) <= VEHICLE_AOI_RADIUS {
                    next_viewers.insert(cid);
                    if !boat.viewers.contains(&cid) {
                        let (bx, by, bz) = boat.int_pos();
                        let info = encode_vehicle_info(boat_id, bx, by, bz, boat.heading);
                        let dep = (boat.phase == BoatPhase::Moving).then(|| {
                            let wp = boat.active_leg().waypoints[boat.next_wp_idx];
                            encode_vehicle_departure(
                                boat_id,
                                BOAT_MOVE_SPEED,
                                BOAT_ROTATION_SPEED,
                                wp.x,
                                wp.y,
                                wp.z,
                            )
                        });
                        arrived_viewers.push((cid, info, dep));
                    }
                }
            }
            boat.viewers = next_viewers;
        }
        for (cid, info, dep) in arrived_viewers {
            queue_send(&mut state.sessions, cid, &info, outbound);
            if let Some(d) = dep {
                queue_send(&mut state.sessions, cid, &d, outbound);
            }
        }

        // 2. Advance docked/moving state.
        let action = state.sim.vehicles.boats.get(&boat_id).map(|b| (b.phase, b.dock_until_ms));
        match action {
            Some((BoatPhase::Docked, dock_until_ms)) => {
                if now_ms >= dock_until_ms {
                    if depart_boat(world_data, store, state, boat_id, now_ms, outbound) {
                        any_passenger_moved = true;
                    }
                }
            }
            Some((BoatPhase::Moving, _)) => {
                let step = f64::from(dt_sec.max(0.0)) * f64::from(BOAT_MOVE_SPEED);
                let mut arrived_dock = false;
                let mut check_pkt: Option<Vec<u8>> = None;
                let mut dep_pkt: Option<Vec<u8>> = None;
                let mut moved_passengers: Vec<(i64, i32, i32, i32)> = Vec::new();
                if let Some(boat) = state.sim.vehicles.boats.get_mut(&boat_id) {
                    let leg = *boat.active_leg();
                    let mut remaining = step;
                    while remaining > 0.0 && boat.next_wp_idx < leg.waypoints.len() {
                        let target = leg.waypoints[boat.next_wp_idx];
                        let tx = f64::from(target.x);
                        let ty = f64::from(target.y);
                        let tz = f64::from(target.z);
                        let dx = tx - boat.x;
                        let dy = ty - boat.y;
                        let dz = tz - boat.z;
                        let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                        boat.heading = heading_towards(boat.x, boat.y, tx, ty);
                        if dist <= remaining || dist < 1e-3 {
                            boat.x = tx;
                            boat.y = ty;
                            boat.z = tz;
                            remaining -= dist;
                            boat.next_wp_idx += 1;
                            if boat.next_wp_idx >= leg.waypoints.len() {
                                arrived_dock = true;
                                break;
                            }
                            let next_wp = leg.waypoints[boat.next_wp_idx];
                            boat.heading = heading_towards(
                                boat.x,
                                boat.y,
                                f64::from(next_wp.x),
                                f64::from(next_wp.y),
                            );
                            dep_pkt = Some(encode_vehicle_departure(
                                boat_id,
                                BOAT_MOVE_SPEED,
                                BOAT_ROTATION_SPEED,
                                next_wp.x,
                                next_wp.y,
                                next_wp.z,
                            ));
                        } else {
                            let ratio = remaining / dist;
                            boat.x += dx * ratio;
                            boat.y += dy * ratio;
                            boat.z += dz * ratio;
                            remaining = 0.0;
                        }
                    }
                    let (bx, by, bz) = boat.int_pos();
                    for p in boat.passengers.values() {
                        moved_passengers.push((
                            p.char_id,
                            bx.saturating_add(p.rel_x),
                            by.saturating_add(p.rel_y),
                            bz.saturating_add(p.rel_z),
                        ));
                    }
                    if !arrived_dock
                        && now_ms.saturating_sub(boat.last_check_ms) >= CHECK_LOCATION_INTERVAL_MS
                    {
                        boat.last_check_ms = now_ms;
                        check_pkt = Some(encode_vehicle_check_location(
                            boat_id,
                            bx,
                            by,
                            bz,
                            boat.heading,
                        ));
                    }
                }
                if !moved_passengers.is_empty() {
                    any_passenger_moved = true;
                }
                for (cid, x, y, z) in moved_passengers {
                    sync_passenger_world_pos(state, None, cid, x, y, z, false);
                }
                if let Some(pkt) = check_pkt {
                    broadcast_to_boat(state, boat_id, &pkt, outbound);
                }
                if let Some(pkt) = dep_pkt {
                    broadcast_to_boat(state, boat_id, &pkt, outbound);
                }
                if arrived_dock {
                    if arrive_boat(store, state, boat_id, now_ms, outbound) {
                        any_passenger_moved = true;
                    }
                }
            }
            None => {}
        }
    }
    any_passenger_moved
}

fn dock_boat(
    world_data: &super::LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    boat_id: i32,
    direction: BoatDirection,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((dock_wp, dock_head, kick, passengers)) =
        state.sim.vehicles.boats.get_mut(&boat_id).map(|boat| {
            boat.direction = direction;
            let leg = *boat.active_leg();
            let wp = leg.waypoints[0];
            boat.x = f64::from(wp.x);
            boat.y = f64::from(wp.y);
            boat.z = f64::from(wp.z);
            boat.heading = leg.dock_heading;
            boat.phase = BoatPhase::Docked;
            boat.next_wp_idx = 1;
            boat.dock_until_ms = now_ms.saturating_add(DOCK_WAIT_MS);
            boat.last_check_ms = now_ms;
            let ps: Vec<PassengerState> = boat.passengers.values().copied().collect();
            boat.passengers.clear();
            (wp, leg.dock_heading, leg.kick_pos, ps)
        })
    else {
        return false;
    };
    for p in passengers {
        state.sim.vehicles.char_to_boat.remove(&p.char_id);
        sync_passenger_world_pos(state, Some(store), p.char_id, kick.x, kick.y, kick.z, true);
        let off_pkt = encode_get_off_vehicle(char_wire_id(p.char_id), boat_id, kick.x, kick.y, kick.z);
        broadcast_to_player_and_viewers(state, p.conn_id, &off_pkt, outbound);
        emit_player_boat_identity_refresh(world_data, store, state, p.conn_id, false, outbound);
    }
    let chk_pkt = encode_vehicle_check_location(boat_id, dock_wp.x, dock_wp.y, dock_wp.z, dock_head);
    broadcast_to_boat(state, boat_id, &chk_pkt, outbound);
    true
}

/// Handles `bypass admin-boat status | depart <id> | arrive <id> | dock <id> [ab|ba]` (GM-gated).
pub(super) fn handle_bypass_admin_boat(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let authorized = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .is_some_and(|s| s.active_admin_panel || s.gm_duty);
    if !authorized {
        send_action_failed(state, conn_id, outbound);
        return;
    }
    let now_ms = state.wall_clock.now_ms();
    match parts.get(1).copied().unwrap_or("status") {
        "status" => {
            let lines: Vec<String> = state
                .sim
                .vehicles
                .boats
                .values()
                .map(BoatState::status_label)
                .collect();
            send_system_speak(state, conn_id, &lines.join(" | "), outbound);
        }
        "depart" => {
            let Some(boat_id) = parts.get(2).and_then(|v| v.trim().parse::<i32>().ok()) else {
                send_action_failed(state, conn_id, outbound);
                return;
            };
            if depart_boat(
                &runtime.world_data,
                &runtime.store,
                state,
                boat_id,
                now_ms,
                outbound,
            ) {
                refresh_all_aoi(
                    state,
                    runtime.opts.aoi_radius,
                    runtime.opts.show_monster_level,
                    outbound,
                );
                send_system_speak(
                    state,
                    conn_id,
                    &format!("Boat {boat_id} departed."),
                    outbound,
                );
            } else {
                send_action_failed(state, conn_id, outbound);
            }
        }
        "arrive" => {
            let Some(boat_id) = parts.get(2).and_then(|v| v.trim().parse::<i32>().ok()) else {
                send_action_failed(state, conn_id, outbound);
                return;
            };
            if arrive_boat(&runtime.store, state, boat_id, now_ms, outbound) {
                refresh_all_aoi(
                    state,
                    runtime.opts.aoi_radius,
                    runtime.opts.show_monster_level,
                    outbound,
                );
                send_system_speak(
                    state,
                    conn_id,
                    &format!("Boat {boat_id} arrived."),
                    outbound,
                );
            } else {
                send_action_failed(state, conn_id, outbound);
            }
        }
        "dock" => {
            let Some(boat_id) = parts.get(2).and_then(|v| v.trim().parse::<i32>().ok()) else {
                send_action_failed(state, conn_id, outbound);
                return;
            };
            let target_dir = match parts.get(3).copied().unwrap_or("ab") {
                "ab" => BoatDirection::Ab,
                "ba" => BoatDirection::Ba,
                _ => {
                    send_action_failed(state, conn_id, outbound);
                    return;
                }
            };
            if dock_boat(
                &runtime.world_data,
                &runtime.store,
                state,
                boat_id,
                target_dir,
                now_ms,
                outbound,
            ) {
                refresh_all_aoi(
                    state,
                    runtime.opts.aoi_radius,
                    runtime.opts.show_monster_level,
                    outbound,
                );
                send_system_speak(
                    state,
                    conn_id,
                    &format!("Boat {boat_id} docked."),
                    outbound,
                );
            } else {
                send_action_failed(state, conn_id, outbound);
            }
        }
        _ => send_action_failed(state, conn_id, outbound),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use l2_c4_protocol::entity_responses::{
        encode_char_info, encode_user_info, CHAR_INFO_F64S_LEN, CHAR_INFO_INTS_LEN,
        USER_INFO_F64S_LEN, USER_INFO_INTS_LEN,
    };
    use l2_c4_protocol::wire::PacketReader;

    #[test]
    fn patch_entity_boat_id_updates_exact_dword_offset() {
        let mut ui = encode_user_info(
            &[0i32; USER_INFO_INTS_LEN],
            &[0.0; USER_INFO_F64S_LEN],
            "Sailor",
            "",
            &[],
        );
        patch_entity_boat_id(&mut ui, BOAT_TI_GLUDIN_ID);
        let mut r = PacketReader::new(&ui);
        assert_eq!(r.opcode(), Some(0x04));
        let _x = r.read_d().unwrap();
        let _y = r.read_d().unwrap();
        let _z = r.read_d().unwrap();
        assert_eq!(r.read_d().unwrap(), BOAT_TI_GLUDIN_ID);

        let mut ci = encode_char_info(
            &[0i32; CHAR_INFO_INTS_LEN],
            &[0.0; CHAR_INFO_F64S_LEN],
            "Sailor",
            "",
            &[],
        );
        patch_entity_boat_id(&mut ci, BOAT_TI_GIRAN_ID);
        let mut cr = PacketReader::new(&ci);
        assert_eq!(cr.opcode(), Some(0x03));
        let _cx = cr.read_d().unwrap();
        let _cy = cr.read_d().unwrap();
        let _cz = cr.read_d().unwrap();
        assert_eq!(cr.read_d().unwrap(), BOAT_TI_GIRAN_ID);
    }

    #[test]
    fn wharf_offers_and_routes_match_canonical_tickets() {
        let mgr = VehicleManager::default();
        assert!(mgr.boats.contains_key(&BOAT_TI_GLUDIN_ID));
        assert!(mgr.boats.contains_key(&BOAT_TI_GIRAN_ID));
        assert_eq!(offers_for_wharf_npc(WHARF_FIRON_TI_NPC_ID).unwrap().len(), 2);
        assert_eq!(
            offers_for_wharf_npc(WHARF_CLANCY_GLUDIN_NPC_ID).unwrap()[0].ticket_id,
            TICKET_GLUDIN_TO_TI
        );
        assert_eq!(
            offers_for_wharf_npc(WHARF_FELTON_GIRAN_NPC_ID).unwrap()[0].ticket_id,
            TICKET_GIRAN_TO_TI
        );
        assert!(offers_for_wharf_npc(99999).is_none());
    }

    #[test]
    fn clamp_deck_offset_and_heading_are_bounded() {
        assert_eq!(clamp_deck_offset(999, -999, 500), (400, -400, 200));
        assert_eq!(clamp_deck_offset(10, -20, -300), (10, -20, -200));
        assert_eq!(heading_towards(0.0, 0.0, 100.0, 0.0), 0);
        assert_eq!(heading_towards(0.0, 0.0, 0.0, 100.0), 16_384);
        assert_eq!(heading_towards(0.0, 0.0, -100.0, 0.0), 32_768);
        assert_eq!(heading_towards(0.0, 0.0, 0.0, -100.0), 49_152);
    }

    #[test]
    fn wharf_html_preserves_quest_link_when_npc_has_registered_quests() {
        let mgr = VehicleManager::default();
        let with_quest = render_wharf_html(&mgr, WHARF_FELTON_GIRAN_NPC_ID, FELTON_OFFERS, true);
        assert!(with_quest.contains("boat-buy-ticket 3946"));
        assert!(with_quest.contains("bypass -h html 7879-quest"));

        let without_quest = render_wharf_html(&mgr, WHARF_FELTON_GIRAN_NPC_ID, FELTON_OFFERS, false);
        assert!(without_quest.contains("boat-buy-ticket 3946"));
        assert!(!without_quest.contains("7879-quest"));
    }
}
