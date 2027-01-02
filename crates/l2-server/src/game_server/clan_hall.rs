//! C4 Clan Hall auctions, ownership, weekly rent collection, functions, doors,
//! and clan-hall restart coordinates (`clan_hall.auction_and_rent`).
//!
//! All pure decision logic lives in `l2_clan_core::clan_hall`.

use l2_c4_protocol::door_packets::{encode_door_info, encode_door_status_update};
use l2_c4_protocol::game_responses::{
    encode_delete_ob, encode_magic_skill_launched, encode_skill_started,
};
use l2_skills_core::skill_rules::resolve_rule;
use l2_clan_core::clan_hall::{
    clan_hall_auction_end, clan_hall_auto_sale_triggered, clan_hall_bid_allowed,
    clan_hall_can_banish, clan_hall_can_toggle_door, clan_hall_cancel_refund,
    plan_clan_hall_door_packets,
    clan_hall_contains_point, clan_hall_deco_for_function, clan_hall_deposit_outcome,
    clan_hall_function_billing_spec, clan_hall_function_due_sec, clan_hall_multi_bid_blocked,
    clan_hall_products, clan_hall_rent_fail_outcome, clan_hall_sale_cancel_locked,
    clan_hall_should_banish, clan_hall_teleport_destinations,
    evaluate_clan_hall_function_advance_charge, evaluate_clan_hall_function_set,
    evaluate_clan_hall_item_purchase, evaluate_clan_hall_regen, evaluate_clan_hall_rent,
    evaluate_clan_hall_reserve, evaluate_clan_hall_teleport, settle_clan_hall_auction,
    ClanHallBid, ClanHallBidInput,
};
use l2_clan_core::lifecycle::CLAN_PRIV_CH_OPEN_DOOR;
use l2_hot_world_core::FLAG_ALIVE;
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::{ClanHallDef, LoadedWorldData};
use crate::persistence::{ClanHallFunctionRow, ClanHallRow, WorldStore};

use super::npc_dialog::send_npc_html;
use super::*;

pub(super) const AUCTIONEER_NPC_ID: u32 = 7767;
const INITIAL_CLAN_HALL_DOOR_OBJECT_ID: u32 = 600_000;
const MAX_CLAN_HALL_DOOR_OBJECT_ID: u32 = 699_999;
const INITIAL_WORLD_DOOR_OBJECT_ID: u32 = 700_000;
const MAX_WORLD_DOOR_OBJECT_ID: u32 = 799_999;
pub(super) const ZAKEN_DOOR_ID: u32 = 21_240_006;

/// Control class for a non-castle world door catalog entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WorldDoorControl {
    /// Contestable clan hall door bound to `clan_halls.hall_id`.
    ClanHall(i64),
    /// Zaken's raid door (`21240006`), driven by the midnight game-time schedule.
    ZakenSchedule,
    /// Four Sepulchers chamber door (`25150001..=25150036`), driven by Sepulcher state.
    SepulcherScript,
    /// Aden Colosseum gate (`24190001..=24190004`), open by default.
    ColosseumOpen,
    /// Protected dungeon/border/agit door with no unauthorized open or siege attack path.
    ProtectedWorld,
}

/// Maps contestable clan-hall world doors to their `data/ClanHalls/catalog.json` `hall_id`.
#[inline]
pub(super) const fn world_door_clan_hall_id(door_id: u32) -> Option<i64> {
    match door_id {
        21_210_001..=21_210_002 => Some(21), // Partisan's Hideaway
        25_170_001..=25_170_006 => Some(34), // Devastated Castle
        22_170_001..=22_170_004 => Some(35), // Bandits' Stronghold
        _ => None,
    }
}

/// Classifies the authoritative L1 controller for a non-castle world door.
#[inline]
pub(super) const fn world_door_control(door_id: u32) -> WorldDoorControl {
    if let Some(hall_id) = world_door_clan_hall_id(door_id) {
        WorldDoorControl::ClanHall(hall_id)
    } else if door_id == ZAKEN_DOOR_ID {
        WorldDoorControl::ZakenSchedule
    } else if door_id >= 25_150_001 && door_id <= 25_150_036 {
        WorldDoorControl::SepulcherScript
    } else if door_id >= 24_190_001 && door_id <= 24_190_004 {
        WorldDoorControl::ColosseumOpen
    } else {
        WorldDoorControl::ProtectedWorld
    }
}

/// Returns whether an actor may directly toggle a non-castle world door.
#[cfg_attr(not(test), allow(dead_code))]
#[inline]
pub(super) fn can_actor_toggle_world_door(
    door: &ClanHallDoorState,
    actor_clan_id: i64,
    is_leader: bool,
    privs: i32,
    owner_clan_id: i64,
) -> bool {
    let WorldDoorControl::ClanHall(expected_hall) = world_door_control(door.door_id) else {
        return false;
    };
    if door.hall_id != Some(expected_hall) {
        return false;
    }
    let has_door_priv = is_leader || (privs & CLAN_PRIV_CH_OPEN_DOOR) == CLAN_PRIV_CH_OPEN_DOOR;
    let is_owner = actor_clan_id > 0 && owner_clan_id == actor_clan_id && has_door_priv;
    clan_hall_can_toggle_door(is_owner)
}

/// Non-castle clan-hall and world doors are protected from player siege attacks.
#[inline]
pub(super) const fn can_actor_attack_non_castle_door(door: &ClanHallDoorState) -> bool {
    match world_door_control(door.door_id) {
        WorldDoorControl::ClanHall(_)
        | WorldDoorControl::ZakenSchedule
        | WorldDoorControl::SepulcherScript
        | WorldDoorControl::ColosseumOpen
        | WorldDoorControl::ProtectedWorld => false,
    }
}

#[inline]
const fn initial_world_door_open(door_id: u32, open_by_default: bool) -> bool {
    // Zaken's door (`Devil_006`) always starts closed and opens only
    // during the midnight game-time schedule window via `tick_zaken_door`.
    match world_door_control(door_id) {
        WorldDoorControl::ZakenSchedule => false,
        WorldDoorControl::ColosseumOpen
        | WorldDoorControl::ClanHall(_)
        | WorldDoorControl::SepulcherScript
        | WorldDoorControl::ProtectedWorld => open_by_default,
    }
}
const DAY_SEC: i64 = 86_400;
const WEEK_SEC: i64 = 604_800;
const CH_TICK_INTERVAL_MS: i64 = 60_000;
const AUCTION_LIST_PAGE_SIZE: usize = 10;
const MIN_AUCTION_DAYS: i64 = 1;
const MAX_AUCTION_DAYS: i64 = 30;

/// Live runtime state for a C4 clan hall or non-castle world door.
#[derive(Clone, Debug)]
pub(super) struct ClanHallDoorState {
    pub object_id: u32,
    pub door_id: u32,
    pub hall_id: Option<i64>,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub max_hp: i64,
    pub open: bool,
}

/// Populates `npc_world.clan_hall_doors` from `world_data.clan_hall_doors`
/// (`600_000..=699_999`) and `world_data.world_doors` (`700_000..=799_999`),
/// initializing clan hall doors from the persisted `clan_halls` rows.
pub(super) fn hydrate_clan_hall_doors(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    npc_world: &mut NpcWorld,
    geodata: &mut super::geodata::NativeGeodata,
) {
    let open_by_hall: HashMap<i64, bool> = store
        .lock()
        .map(|st| {
            st.fetch_clan_halls()
                .into_iter()
                .map(|r| (r.hall_id, r.door_open))
                .collect()
        })
        .unwrap_or_default();
    npc_world.clan_hall_doors.clear();
    let mut next_oid = INITIAL_CLAN_HALL_DOOR_OBJECT_ID;
    for def in &world_data.clan_hall_doors {
        if next_oid > MAX_CLAN_HALL_DOOR_OBJECT_ID {
            eprintln!("clan_hall_doors: object ID pool exhausted at {next_oid}");
            break;
        }
        let oid = next_oid;
        next_oid = next_oid.saturating_add(1);
        let open = open_by_hall.get(&def.hall_id).copied().unwrap_or(false);
        npc_world.clan_hall_doors.insert(
            oid,
            ClanHallDoorState {
                object_id: oid,
                door_id: def.id,
                hall_id: Some(def.hall_id),
                x: f64::from(def.loc_x),
                y: f64::from(def.loc_y),
                z: f64::from(def.loc_z),
                max_hp: def.max_hp,
                open,
            },
        );
    }
    let mut next_world_oid = INITIAL_WORLD_DOOR_OBJECT_ID;
    // Non-castle world doors share the 700_000..=799_999 object ID pool and
    // geodata's 128-bit `clan_hall_closed_mask` (99/128 bits occupied across
    // 27 auctionable clan halls and all 72 cataloged world doors). The 12
    // contestable clan-hall doors bind directly to halls 21/34/35 for owner
    // toggle; `21240006` (`Devil_006`) is controlled by `tick_zaken_door`, the
    // 24 Four Sepulchers doors by `sepulchers.rs`, and the 4 Colosseum doors
    // start open. Remaining dungeon/border/agit doors (including `23180005`,
    // `23180006`, `24140003`, and `24140004`) stay hydrated, barrier-closed,
    // and protected from unauthorized open/attack requests.
    for def in &world_data.world_doors {
        if next_world_oid > MAX_WORLD_DOOR_OBJECT_ID {
            eprintln!("world_doors: object ID pool exhausted at {next_world_oid}");
            break;
        }
        let oid = next_world_oid;
        next_world_oid = next_world_oid.saturating_add(1);
        let hall_id = world_door_clan_hall_id(def.id);
        let open = match hall_id {
            Some(hid) => open_by_hall.get(&hid).copied().unwrap_or(def.open_by_default),
            None => initial_world_door_open(def.id, def.open_by_default),
        };
        npc_world.clan_hall_doors.insert(
            oid,
            ClanHallDoorState {
                object_id: oid,
                door_id: def.id,
                hall_id,
                x: f64::from(def.loc_x),
                y: f64::from(def.loc_y),
                z: f64::from(def.loc_z),
                max_hp: def.max_hp,
                open,
            },
        );
    }
    geodata.hydrate_clan_hall_barriers_with_sepulcher(
        &world_data.clan_hall_doors,
        &open_by_hall,
        &world_data.world_doors,
    );
    // Zaken's door (`Devil_006`) always starts closed even if source data sets `openByDefault=true`.
    geodata.set_world_door_open(ZAKEN_DOOR_ID, false);
    let _ = geodata.stamp_water_zone_static_fields(&world_data.water_zones);
}

/// Syncs Zaken's door (`Devil_006`, ID `21240006`) to the canonical C4 midnight
/// game-time schedule (`00:00..00:12` game time / first 2 real minutes of each
/// 4-hour cycle), updates `state.geodata` `DynamicBarriers`, and emits
/// `DoorStatusUpdate` (`0x4d`) to known AOI viewers on open/close transitions.
/// Returns `true` when the door flipped state.
pub(super) fn tick_zaken_door(
    state: &mut WorldState,
    now_ms: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    apply_zaken_door_state(
        state,
        super::world_time::is_zaken_door_open(now_ms),
        outbound,
    )
}

#[cfg(test)]
pub(super) fn tick_zaken_door_with_offset(
    state: &mut WorldState,
    now_ms: i64,
    offset_secs: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    apply_zaken_door_state(
        state,
        super::world_time::is_zaken_door_open_with_offset(now_ms, offset_secs),
        outbound,
    )
}

fn apply_zaken_door_state(
    state: &mut WorldState,
    target_open: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    set_world_door_open_with_broadcast(state, ZAKEN_DOOR_ID, target_open, outbound)
}

/// Applies an authoritative open/closed transition for a registered world door,
/// updating `state.geodata` `DynamicBarriers` and emitting `DoorStatusUpdate`
/// (`0x4d`) to `InWorld` sessions with that door in `known_ch_doors`.
/// Returns `true` when at least one door flipped state.
pub(super) fn set_world_door_open_with_broadcast(
    state: &mut WorldState,
    door_id: u32,
    target_open: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let mut packets = Vec::new();
    for door in state.npc_world.clan_hall_doors.values_mut() {
        if door.door_id != door_id {
            continue;
        }
        let prev_open = door.open;
        door.open = target_open;
        let plan = plan_clan_hall_door_packets(false, prev_open, target_open);
        if !plan.send_status_update_0x4d {
            continue;
        }
        let max_hp = door.max_hp.clamp(0, i64::from(i32::MAX)) as i32;
        let pkt = encode_door_status_update(
            door.object_id as i32,
            target_open,
            0,
            false,
            door.door_id as i32,
            max_hp,
            max_hp,
        );
        packets.push((door.object_id, pkt));
    }
    if packets.is_empty() {
        return false;
    }
    state.geodata.set_world_door_open(door_id, target_open);
    for (oid, pkt) in packets {
        for (&cid, session) in state.sessions.iter_mut() {
            if session.phase != ConnPhase::InWorld || !session.known_ch_doors.contains(&oid) {
                continue;
            }
            if let Some(framed) = session.frame_outbound(&pkt) {
                outbound.push(OutboundCmd::Send(cid, framed));
            }
        }
    }
    true
}

/// Syncs clan hall doors into/out of a player's AOI via `DoorInfo` (`0x4c`)
/// and `DeleteObject` (`0x12`), kept separate from siege castle doors.
pub(super) fn sync_clan_hall_door_aoi(
    state: &mut WorldState,
    conn_id: u64,
    px: f64,
    py: f64,
    pz: f64,
    aoi_radius: f64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.npc_world.clan_hall_doors.is_empty() {
        return;
    }
    let radius_sq = aoi_radius * aoi_radius;
    let mut arrived = Vec::new();
    let mut departed = Vec::new();
    let Some(session) = state.sessions.get(&conn_id) else {
        return;
    };
    for door in state.npc_world.clan_hall_doors.values() {
        let dx = door.x - px;
        let dy = door.y - py;
        let dz = (door.z - pz).abs();
        let in_range = dx * dx + dy * dy <= radius_sq && dz <= 1200.0;
        let known = session.known_ch_doors.contains(&door.object_id);
        if in_range && !known {
            arrived.push(door.clone());
        } else if !in_range && known {
            departed.push(door.object_id);
        }
    }
    for door in arrived {
        let plan = plan_clan_hall_door_packets(true, door.open, door.open);
        let max_hp = door.max_hp.clamp(0, i64::from(i32::MAX)) as i32;
        if plan.send_door_info_0x4c {
            let pkt = encode_door_info(door.object_id as i32, door.door_id as i32);
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
        if plan.send_status_update_0x4d {
            let status = encode_door_status_update(
                door.object_id as i32,
                door.open,
                0,
                false,
                door.door_id as i32,
                max_hp,
                max_hp,
            );
            queue_send(&mut state.sessions, conn_id, &status, outbound);
        }
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.known_ch_doors.insert(door.object_id);
        }
    }
    for oid in departed {
        let del = encode_delete_ob(oid as i32);
        queue_send(&mut state.sessions, conn_id, &del, outbound);
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.known_ch_doors.remove(&oid);
        }
    }
}

fn broadcast_clan_hall_door_status(
    state: &mut WorldState,
    hall_id: i64,
    open: bool,
    extra_conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    state.geodata.set_clan_hall_door_open(hall_id, open);
    let mut packets = Vec::new();
    for door in state.npc_world.clan_hall_doors.values_mut() {
        if door.hall_id != Some(hall_id) {
            continue;
        }
        let prev_open = door.open;
        door.open = open;
        let plan = plan_clan_hall_door_packets(false, prev_open, open);
        if !plan.send_status_update_0x4d {
            continue;
        }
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
        packets.push((door.object_id, pkt));
    }
    for (oid, pkt) in packets {
        for (&cid, session) in state.sessions.iter_mut() {
            if session.phase != ConnPhase::InWorld {
                continue;
            }
            if session.known_ch_doors.contains(&oid) || cid == extra_conn_id {
                if let Some(framed) = session.frame_outbound(&pkt) {
                    outbound.push(OutboundCmd::Send(cid, framed));
                }
            }
        }
    }
}

fn hall_def<'a>(world_data: &'a LoadedWorldData, hall_id: i64) -> Option<&'a ClanHallDef> {
    world_data.clan_halls.iter().find(|h| h.id == hall_id)
}

fn teleport_region_for_hall(def: &ClanHallDef) -> &str {
    match def.name.as_str() {
        "Bandits' Stronghold" | "Partisan's Hideaway" | "Devastated Castle" => &def.name,
        _ => &def.town,
    }
}

fn ensure_hall_row(store: &mut WorldStore, def: &ClanHallDef) -> io::Result<ClanHallRow> {
    if let Some(row) = store.clan_hall_by_id(def.id) {
        return Ok(row);
    }
    let row = ClanHallRow {
        hall_id: def.id,
        owner_clan_id: 0,
        state: i64::from(def.auctionable),
        auction_end_at: 0,
        minimum_bid: def.minimum_bid,
        deposit: 0,
        rent_due_at: 0,
        cost_fail: 0,
        auto_sell_flag: false,
        auto_sell_at: 0,
        last_cancel_at: 0,
        round: 0,
        door_open: false,
        hp_level: 0,
        mp_level: 0,
        exp_level: 0,
        support_level: 0,
        teleport_level: 0,
        item_level: 0,
        service_due_at: 0,
        next_rent_retry_at: 0,
    };
    store.upsert_clan_hall(&row)?;
    Ok(row)
}

fn ch_html(state: &mut WorldState, conn_id: u64, body: &str, outbound: &mut Vec<OutboundCmd>) {
    let npc_obj = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.active_npc_talk.as_ref().map(|t| t.object_id))
        .unwrap_or(0);
    let html = format!("<html><body>Clan Hall:<br>{body}</body></html>");
    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
}

fn ch_fail(
    state: &mut WorldState,
    conn_id: u64,
    msg: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    // `send_npc_html` already emits `ActionFailed (0x25)` right after `NpcHtmlMessage (0x0f)`.
    ch_html(state, conn_id, msg, outbound);
}

/// Validates that the actor is in-world, alive, not busy in combat/store/trade/enchant,
/// and currently talking to a nearby NPC matching `npc_ok`.
fn check_actor_ready_for_clan_hall(
    state: &WorldState,
    conn_id: u64,
    npc_ok: impl FnOnce(u32) -> bool,
) -> Result<(), &'static str> {
    let Some(session) = state.sessions.get(&conn_id) else {
        return Err("Session unavailable.");
    };
    if session.phase != ConnPhase::InWorld {
        return Err("Character is not in the world.");
    }
    let Some(actor) = session.actor.as_ref() else {
        return Err("Character unavailable.");
    };
    let alive = state
        .hot_world
        .get_entity(actor.char_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
    if !alive {
        return Err("You cannot use clan hall services while dead.");
    }
    let busy = session.combat.is_active()
        || actor.private_store_type != 0
        || session.active_trade.is_some()
        || session.active_merchant_trade.is_some()
        || session.active_enchant_item.is_some();
    if busy {
        return Err("You cannot use clan hall services while busy.");
    }
    let Some(talk) = session.active_npc_talk.as_ref() else {
        return Err("Speak with the appropriate NPC first.");
    };
    if !npc_ok(talk.self_id) {
        return Err("This NPC does not offer that clan hall service.");
    }
    if super::teleport::has_nearby_talk_npc(state, conn_id).is_none() {
        return Err("You are too far from the NPC.");
    }
    Ok(())
}

fn actor_clan_context(
    store: &WorldStore,
    state: &WorldState,
    conn_id: u64,
) -> Option<(i64, i64, bool, i32, i64, bool)> {
    let actor = state.sessions.get(&conn_id)?.actor.as_ref()?;
    let char_id = actor.char_id;
    let clan_id = actor.clan_id;
    let privs = actor.clan_privileges;
    if clan_id == 0 {
        return Some((char_id, 0, false, privs, 0, false));
    }
    let clan = store.clan_by_id(clan_id)?;
    let is_leader = clan.leader_id == char_id;
    let dissolving = clan.dissolving_expiry_time > 0;
    Some((char_id, clan_id, is_leader, privs, i64::from(clan.level), dissolving))
}

fn total_character_adena(store: &WorldStore, char_id: i64) -> i64 {
    store
        .character_by_id(char_id)
        .map(|c| {
            c.items
                .iter()
                .filter(|it| it.self_id == ADENA_ITEM_ID && it.amount > 0)
                .fold(0i64, |acc, it| acc.saturating_add(it.amount))
        })
        .unwrap_or(0)
}

/// Returns the clan hall owned by `clan_id`, if any.
pub(super) fn clan_hall_id_for_clan(store: &WorldStore, clan_id: i64) -> i32 {
    store
        .clan_hall_for_clan(clan_id)
        .map(|h| h.hall_id as i32)
        .unwrap_or(0)
}

/// Returns restart coordinates inside `clan_id`'s owned clan hall, if any.
pub(super) fn clan_hall_restart_coords(
    world_data: &LoadedWorldData,
    store: &WorldStore,
    clan_id: i64,
) -> Option<(i32, i32, i32)> {
    let row = store.clan_hall_for_clan(clan_id)?;
    let def = hall_def(world_data, row.hall_id)?;
    Some(def.spawn)
}

/// `service_due_at` stores the paid-through expiry timestamp (`0` = unset / active in fixtures).
#[inline]
pub(super) fn service_is_active(service_due_at: i64, now_sec: i64) -> bool {
    service_due_at == 0 || now_sec < service_due_at
}

/// Returns the EXP-restore percentage (`0..=50`) configured on `clan_id`'s owned clan hall
/// while its paid service period is active.
pub(super) fn clan_hall_exp_restore_pct(store: &WorldStore, clan_id: i64, now_sec: i64) -> i64 {
    let Some(row) = store.clan_hall_for_clan(clan_id) else {
        return 0;
    };
    if !service_is_active(row.service_due_at, now_sec) {
        return 0;
    }
    evaluate_clan_hall_regen("exp", row.exp_level).2
}

/// Real production scope predicate for castle recovery services:
/// `CASTLE_FUNC_EXP_RESTORE` applies across the owning castle's territory, while
/// `CASTLE_FUNC_HP_REGEN` and `CASTLE_FUNC_MP_REGEN` apply only inside castle grounds.
pub fn castle_recovery_scope_matches(
    func_type: i32,
    in_castle_grounds: bool,
    in_territory: bool,
) -> bool {
    match func_type {
        l2_siege_core::rules::CASTLE_FUNC_EXP_RESTORE => in_territory,
        l2_siege_core::rules::CASTLE_FUNC_HP_REGEN
        | l2_siege_core::rules::CASTLE_FUNC_MP_REGEN => in_castle_grounds,
        _ => false,
    }
}

/// Returns the owned castle ID where `func_type` applies for `clan_id` at `(x, y, z)`.
pub(super) fn owned_castle_id_for_recovery(
    state: &WorldState,
    func_type: i32,
    clan_id: i64,
    x: i32,
    y: i32,
    z: i32,
) -> Option<u32> {
    if clan_id <= 0 {
        return None;
    }
    let territory_castle = l2_siege_core::rules::territory_castle_id(x, y)
        .and_then(|id| u32::try_from(id).ok())
        .filter(|&cid| super::siege::is_castle_owner(state, cid, clan_id));
    let grounds_castle = super::siege::owned_castle_id_at(state, clan_id, x, y, z);
    if !castle_recovery_scope_matches(func_type, grounds_castle.is_some(), territory_castle.is_some())
    {
        return None;
    }
    match func_type {
        l2_siege_core::rules::CASTLE_FUNC_EXP_RESTORE => territory_castle,
        l2_siege_core::rules::CASTLE_FUNC_HP_REGEN
        | l2_siege_core::rules::CASTLE_FUNC_MP_REGEN => grounds_castle,
        _ => None,
    }
}

/// Returns the active castle `EXP_RESTORE` percentage (`0..=50`) when a member
/// of `clan_id` dies inside their owned castle's territory (`territory_castle_id`).
/// Returns `0` outside territory, for non-owners, or when disabled/expired.
pub(super) fn castle_exp_restore_pct_at(
    state: &WorldState,
    store: &WorldStore,
    clan_id: i64,
    x: i32,
    y: i32,
    z: i32,
    now_epoch_ms: i64,
) -> i64 {
    let Some(castle_id) = owned_castle_id_for_recovery(
        state,
        l2_siege_core::rules::CASTLE_FUNC_EXP_RESTORE,
        clan_id,
        x,
        y,
        z,
    ) else {
        return 0;
    };
    let (_, _, exp_pct) = super::siege::castle_recovery_bonuses(store, castle_id, now_epoch_ms);
    exp_pct.clamp(0, 100)
}

fn clan_hall_regen_pct(kind: &str, level: i64) -> f64 {
    let (fee, _, _) = evaluate_clan_hall_regen(kind, level);
    if fee.is_some() && level > 0 {
        level as f64
    } else {
        0.0
    }
}

/// Builds a cached regen zone descriptor for an owned clan hall row.
fn regen_zone_from_row(
    world_data: &LoadedWorldData,
    row: &ClanHallRow,
) -> Option<super::simulation::ClanHallRegenZone> {
    if row.owner_clan_id <= 0 {
        return None;
    }
    let def = hall_def(world_data, row.hall_id)?;
    Some(super::simulation::ClanHallRegenZone {
        hall_id: row.hall_id,
        spawn: def.spawn,
        bounds: def.bounds,
        support_level: row.support_level,
        exp_restore_pct: evaluate_clan_hall_regen("exp", row.exp_level).2,
        hp_pct: clan_hall_regen_pct("hp", row.hp_level),
        mp_pct: clan_hall_regen_pct("mp", row.mp_level),
        service_due_at: row.service_due_at,
    })
}

/// Computes `(hp_regen_pct, mp_regen_pct)` for `(x, y, z)` against a cached hall zone.
pub(super) fn regen_pcts_for_zone(
    zone: &super::simulation::ClanHallRegenZone,
    x: i32,
    y: i32,
    z: i32,
    now_sec: i64,
) -> (f64, f64) {
    if !service_is_active(zone.service_due_at, now_sec) {
        return (0.0, 0.0);
    }
    let inside = clan_hall_contains_point(x, y, z, zone.spawn, zone.bounds);
    if !inside {
        return (0.0, 0.0);
    }
    (zone.hp_pct, zone.mp_pct)
}

/// Runtime probe result exercising `scaled_regen_with_clan_hall`,
/// `death::on_player_died`, and `GameRuntime::on_restart_point` across castle
/// grounds, territory-only, and outside coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CastleRecoveryScopeProbe {
    pub exp_in_grounds: bool,
    pub exp_in_territory_only: bool,
    pub exp_outside: bool,
    pub hp_in_grounds: bool,
    pub hp_in_territory_only: bool,
    pub hp_outside: bool,
    pub mp_in_grounds: bool,
    pub mp_in_territory_only: bool,
    pub mp_outside: bool,
}

/// Exercises real `l2-server` recovery entrypoints (`scaled_regen_with_clan_hall`
/// with cache miss forcing `owned_castle_id_for_recovery`, `death::on_player_died`
/// calling `castle_exp_restore_pct_at`, and `GameRuntime::on_restart_point`)
/// against an isolated temp `WorldStore` and `WorldState`.
pub fn probe_castle_recovery_runtime_scope(
    world_data: Arc<LoadedWorldData>,
) -> Result<CastleRecoveryScopeProbe, String> {
    use l2_siege_core::rules::{
        CASTLE_FUNC_EXP_RESTORE, CASTLE_FUNC_HP_REGEN, CASTLE_FUNC_MP_REGEN,
    };
    let (_dir, rt) = new_isolated_probe_runtime(world_data, "castle-recovery-scope")?;
    let mut state = rt
        .state
        .lock()
        .map_err(|_| "runtime state lock poisoned".to_string())?;
    state.sim.epoch_origin_ms = 1_700_000_000_000;
    state.sim.manual_now_ms = Some(1_000);
    let epoch_ms = state.epoch_now_ms();
    let start_exp = 55_000_i64;
    let (char_id, clan_id) = {
        let mut st = rt
            .store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?;
        st.ensure_account("headless_1", "test")
            .map_err(|e| format!("ensure_account failed: {e}"))?;
        let ch = st
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "ScopeHero".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 10,
                hp: 500.0,
                max_hp: 500.0,
                mp: 400.0,
                max_mp: 400.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .map_err(|e| format!("create_character failed: {e:?}"))?;
        let clan = st
            .create_clan("ScopeClan", ch.id)
            .map_err(|e| format!("create_clan failed: {e}"))?;
        st.record_experience(ch.id, 10, start_exp, 0, true)
            .map_err(|e| format!("record_experience failed: {e}"))?;
        for (ft, lvl, lease, rate) in [
            (CASTLE_FUNC_HP_REGEN, 1, 1_000, 80),
            (CASTLE_FUNC_MP_REGEN, 1, 2_000, 5),
            (CASTLE_FUNC_EXP_RESTORE, 4, 30_000, 50),
        ] {
            st.upsert_castle_function(&crate::persistence::CastleFunctionRow {
                castle_id: 1,
                func_type: ft,
                level: lvl,
                lease,
                rate,
                end_time: epoch_ms + 86_400_000,
            })
            .map_err(|e| format!("upsert_castle_function({ft}) failed: {e}"))?;
        }
        (ch.id, clan.id)
    };
    state.sim.sieges_initialized = true;
    state.sim.castle_regen_cache.clear();
    state.sim.sieges.push(super::siege::CastleState {
        id: 1,
        name: "Gludio".to_string(),
        starts_at: 0,
        ends_at: 0,
        active: false,
        owner_clan_id: Some(clan_id),
        attacker_clan_id: None,
        tax_percent: 0,
        treasury: 0,
        registrations: Vec::new(),
        score: 0.0,
        herald_x: 0,
        herald_y: 0,
        herald_z: 0,
        interval_ms: 86_400_000,
        lead_ms: 3_600_000,
        duration_ms: 7_200_000,
        route: None,
        route_requested: false,
    });
    attach_probe_player(&rt, &mut state, 1, char_id)?;

    let g = super::siege::castle_grounds_zone(1)
        .ok_or_else(|| "missing Gludio castle grounds zone".to_string())?;
    let gx = ((g.bounds[0] + g.bounds[3]) * 0.5) as i32;
    let gy = ((g.bounds[1] + g.bounds[4]) * 0.5) as i32;
    let gz = ((g.bounds[2] + g.bounds[5]) * 0.5) as i32;
    let (tx, ty, tz) = (-18_408_i32, 113_250_i32, -3_000_i32);
    let (ox, oy, oz) = (-200_000_i32, -200_000_i32, 0_i32);

    let mut check_point = |x: i32, y: i32, z: i32| -> Result<(bool, bool, bool), String> {
        let base_hp = 10.0;
        let base_mp = 10.0;
        if !state
            .hot_world
            .set_position(char_id as u32, x as f32, y as f32, z as f32)
        {
            return Err("set_position failed".to_string());
        }
        let (eff_hp, eff_mp) = scaled_regen_with_clan_hall(
            &rt.world_data,
            &rt.store,
            &state,
            char_id,
            clan_id,
            base_hp,
            base_mp,
        );
        let hp_boosted = eff_hp > base_hp + 1e-6;
        let mp_boosted = eff_mp > base_mp + 1e-6;

        // Reset vitals/EXP and run real on_player_died + on_restart_point (no CH):
        // first confirm To Village (location=0) gives 0% castle restore, then
        // measure castle EXP_RESTORE on To Castle (location=2).
        let mut die_and_restart = |location: i32| -> Result<bool, String> {
            if !state
                .hot_world
                .set_position(char_id as u32, x as f32, y as f32, z as f32)
            {
                return Err("set_position failed".to_string());
            }
            {
                let mut st = rt
                    .store
                    .lock()
                    .map_err(|_| "store lock poisoned".to_string())?;
                st.record_experience(char_id, 10, start_exp, 0, true)
                    .map_err(|e| format!("reset exp failed: {e}"))?;
            }
            let cur_flags = state
                .hot_world
                .get_entity(char_id as u32)
                .ok_or_else(|| "entity missing".to_string())?
                .flags;
            let _ = state
                .hot_world
                .set_flags(char_id as u32, cur_flags | FLAG_ALIVE);
            let mut out = Vec::new();
            let death = super::death::on_player_died(
                &rt.world_data,
                &rt.store,
                &mut state,
                1,
                char_id as u32,
                0,
                1_010,
                &mut out,
            )
            .ok_or_else(|| "on_player_died returned None".to_string())?;
            if !death.eligible || death.exp_lost <= 0 {
                return Err(format!("expected positive raw death loss, got {death:?}"));
            }
            let exp_after_death = rt
                .store
                .lock()
                .map_err(|_| "store lock poisoned".to_string())?
                .character_by_id(char_id)
                .ok_or_else(|| "character missing after death".to_string())?
                .exp;
            if exp_after_death != start_exp - death.exp_lost {
                return Err(format!(
                    "on_player_died must deduct raw loss (got={exp_after_death}, expected={})",
                    start_exp - death.exp_lost
                ));
            }
            let _ = state
                .hot_world
                .set_flags(char_id as u32, cur_flags & !FLAG_ALIVE);
            rt.on_restart_point(&mut state, 1, location, &mut out);
            let revived = state
                .hot_world
                .get_entity(char_id as u32)
                .is_some_and(|e| (e.flags & FLAG_ALIVE) != 0);
            if !revived {
                return Err(format!(
                    "on_restart_point(location={location}) did not revive player at ({x}, {y}, {z})"
                ));
            }
            let exp_after_restart = rt
                .store
                .lock()
                .map_err(|_| "store lock poisoned".to_string())?
                .character_by_id(char_id)
                .ok_or_else(|| "character missing after restart".to_string())?
                .exp;
            let exp_restored = exp_after_restart > exp_after_death;
            if exp_restored {
                let expected_total = l2_cold_world_core::resurrect::death_restoration(
                    death.exp_lost,
                    start_exp,
                    exp_after_death,
                    50.0,
                )
                .total_exp;
                if exp_after_restart != expected_total {
                    return Err(format!(
                        "unexpected castle EXP_RESTORE on restart (location={location}): got={exp_after_restart} expected={expected_total}"
                    ));
                }
            }
            Ok(exp_restored)
        };

        if die_and_restart(0)? {
            return Err(format!(
                "castle EXP_RESTORE unexpectedly applied on To Village (location=0) at ({x}, {y}, {z})"
            ));
        }
        let exp_restored = die_and_restart(2)?;
        Ok((exp_restored, hp_boosted, mp_boosted))
    };

    let (exp_in_grounds, hp_in_grounds, mp_in_grounds) = check_point(gx, gy, gz)?;
    let (exp_in_territory_only, hp_in_territory_only, mp_in_territory_only) =
        check_point(tx, ty, tz)?;
    let (exp_outside, hp_outside, mp_outside) = check_point(ox, oy, oz)?;
    Ok(CastleRecoveryScopeProbe {
        exp_in_grounds,
        exp_in_territory_only,
        exp_outside,
        hp_in_grounds,
        hp_in_territory_only,
        hp_outside,
        mp_in_grounds,
        mp_in_territory_only,
        mp_outside,
    })
}

/// Evaluates `regen_pcts_for_zone` via `evaluate_clan_hall_regen` for
/// inside/active, outside/active, and inside/expired positions (used by C4
/// conformance for `regen.posture_residence`).
pub fn probe_clan_hall_regen_zone(
    hp_level: i64,
    mp_level: i64,
) -> ((f64, f64), (f64, f64), (f64, f64)) {
    let zone = super::simulation::ClanHallRegenZone {
        hall_id: 22,
        spawn: (0, 0, 0),
        bounds: Some((-100, 100, -100, 100, -100, 100)),
        support_level: 0,
        exp_restore_pct: 0,
        hp_pct: clan_hall_regen_pct("hp", hp_level),
        mp_pct: clan_hall_regen_pct("mp", mp_level),
        service_due_at: 2_000,
    };
    let to_mul = |(hp_p, mp_p)| {
        (
            l2_hot_combat_core::effects::residence_regen_rate(1.0, hp_p, 0.0),
            l2_hot_combat_core::effects::residence_regen_rate(1.0, mp_p, 0.0),
        )
    };
    let inside_active = to_mul(regen_pcts_for_zone(&zone, 0, 0, 0, 1_000));
    let outside_active = to_mul(regen_pcts_for_zone(&zone, 500, 500, 0, 1_000));
    let inside_expired = to_mul(regen_pcts_for_zone(&zone, 0, 0, 0, 2_000));
    (inside_active, outside_active, inside_expired)
}

/// Hydrates `state.sim.clan_hall_regen_zones` once at server boot.
pub(super) fn hydrate_clan_hall_regen_zones(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    zones: &mut std::collections::HashMap<i64, super::simulation::ClanHallRegenZone>,
) {
    zones.clear();
    let Ok(st) = store.lock() else {
        return;
    };
    for def in &world_data.clan_halls {
        if let Some(row) = st.clan_hall_by_id(def.id) {
            if let Some(zone) = regen_zone_from_row(world_data, &row) {
                zones.insert(row.owner_clan_id, zone);
            }
        }
    }
}

/// Updates the cached regen zone after ownership or function-level changes for `row`.
fn sync_clan_hall_regen_zone_from_row(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    row: &ClanHallRow,
    prev_owner: i64,
) {
    if prev_owner > 0 && prev_owner != row.owner_clan_id {
        if state
            .sim
            .clan_hall_regen_zones
            .get(&prev_owner)
            .is_some_and(|z| z.hall_id == row.hall_id)
        {
            state.sim.clan_hall_regen_zones.remove(&prev_owner);
        }
    }
    if let Some(zone) = regen_zone_from_row(world_data, row) {
        state.sim.clan_hall_regen_zones.insert(row.owner_clan_id, zone);
    }
}

fn clan_hall_regen_pcts_for_actor(
    world_data: &LoadedWorldData,
    store: &WorldStore,
    clan_id: i64,
    x: i32,
    y: i32,
    z: i32,
    now_sec: i64,
) -> (f64, f64) {
    if clan_id <= 0 {
        return (0.0, 0.0);
    }
    let Some(row) = store.clan_hall_for_clan(clan_id) else {
        return (0.0, 0.0);
    };
    let Some(zone) = regen_zone_from_row(world_data, &row) else {
        return (0.0, 0.0);
    };
    regen_pcts_for_zone(&zone, x, y, z, now_sec)
}

/// Returns `(hp_regen_mul, mp_regen_mul)` for an actor belonging to `clan_id` standing
/// inside its owned clan hall bounds; returns `(1.0, 1.0)` outside or when unowned.
pub(super) fn clan_hall_regen_multipliers_for_actor(
    world_data: &LoadedWorldData,
    store: &WorldStore,
    clan_id: i64,
    x: i32,
    y: i32,
    z: i32,
    now_sec: i64,
) -> (f64, f64) {
    let (hp_pct, mp_pct) =
        clan_hall_regen_pcts_for_actor(world_data, store, clan_id, x, y, z, now_sec);
    (
        l2_hot_combat_core::effects::residence_regen_rate(1.0, hp_pct, 0.0),
        l2_hot_combat_core::effects::residence_regen_rate(1.0, mp_pct, 0.0),
    )
}

/// Applies residence (clan hall and owned castle grounds) HP/MP regen multipliers for
/// `char_id`. Zero lock when clanless or served from the residence regen caches.
pub(super) fn scaled_regen_with_clan_hall(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    char_id: i64,
    clan_id: i64,
    hp_regen: f64,
    mp_regen: f64,
) -> (f64, f64) {
    if clan_id <= 0 {
        return (hp_regen, mp_regen);
    }
    let Some(snap) = state.hot_world.get_entity(char_id as u32) else {
        return (hp_regen, mp_regen);
    };
    let x = snap.x.round() as i32;
    let y = snap.y.round() as i32;
    let z = snap.z.round() as i32;
    let now_epoch_ms = state.epoch_now_ms();
    let now_sec = now_epoch_ms / 1000;
    let cached_hall = state
        .sim
        .clan_hall_regen_zones
        .get(&clan_id)
        .map(|zone| regen_pcts_for_zone(zone, x, y, z, now_sec));
    let cached_castle =
        super::siege::castle_recovery_pcts_from_cache(state, clan_id, x, y, z, now_epoch_ms);
    let ((hall_hp_pct, hall_mp_pct), (castle_hp_pct, castle_mp_pct)) =
        match (cached_hall, cached_castle) {
            (Some(h), Some(c)) => (h, c),
            _ => {
                let Ok(st) = store.lock() else {
                    return (hp_regen, mp_regen);
                };
                let hall = cached_hall.unwrap_or_else(|| {
                    clan_hall_regen_pcts_for_actor(world_data, &st, clan_id, x, y, z, now_sec)
                });
                let castle = cached_castle.unwrap_or_else(|| {
                    // HP/MP recovery applies only inside owning castle grounds;
                    // EXP recovery applies across owning castle territory via
                    // `castle_exp_restore_pct_at` in `death::on_player_died`.
                    owned_castle_id_for_recovery(
                        state,
                        l2_siege_core::rules::CASTLE_FUNC_HP_REGEN,
                        clan_id,
                        x,
                        y,
                        z,
                    )
                        .map(|castle_id| {
                            let (chp, cmp, _) =
                                super::siege::castle_recovery_bonuses(&st, castle_id, now_epoch_ms);
                            (chp.max(0) as f64, cmp.max(0) as f64)
                        })
                        .unwrap_or((0.0, 0.0))
                });
                (hall, castle)
            }
        };
    (
        l2_hot_combat_core::effects::residence_regen_rate(hp_regen, hall_hp_pct, castle_hp_pct),
        l2_hot_combat_core::effects::residence_regen_rate(mp_regen, hall_mp_pct, castle_mp_pct),
    )
}

/// Lock-free regen sync for one actor against `state.sim.clan_hall_regen_zones` and
/// `state.sim.castle_regen_cache`.
/// Updates `hot_world.set_regen` only when the effective HP or MP regen rate changed.
pub(super) fn sync_actor_clan_hall_regen_from_cache(
    state: &mut WorldState,
    char_id: i64,
    clan_id: i64,
    base_hp_regen: f64,
    base_mp_regen: f64,
    cp_regen: f64,
) {
    let Some(snap) = state.hot_world.get_entity(char_id as u32) else {
        return;
    };
    let x = snap.x.round() as i32;
    let y = snap.y.round() as i32;
    let z = snap.z.round() as i32;
    let now_epoch_ms = state.epoch_now_ms();
    let now_sec = now_epoch_ms / 1000;
    let (hall_hp_pct, hall_mp_pct) = if clan_id > 0 {
        state
            .sim
            .clan_hall_regen_zones
            .get(&clan_id)
            .map(|zone| regen_pcts_for_zone(zone, x, y, z, now_sec))
            .unwrap_or((0.0, 0.0))
    } else {
        (0.0, 0.0)
    };
    let (castle_hp_pct, castle_mp_pct) =
        super::siege::castle_recovery_pcts_from_cache(state, clan_id, x, y, z, now_epoch_ms)
            .unwrap_or((0.0, 0.0));
    let target_hp = l2_hot_combat_core::effects::residence_regen_rate(
        base_hp_regen,
        hall_hp_pct,
        castle_hp_pct,
    ) as f32;
    let target_mp = l2_hot_combat_core::effects::residence_regen_rate(
        base_mp_regen,
        hall_mp_pct,
        castle_mp_pct,
    ) as f32;
    let target_cp = cp_regen as f32;
    let (cur_hp_r, cur_mp_r, cur_cp_r) = state
        .hot_world
        .get_regen(char_id as u32)
        .unwrap_or((0.0, 0.0, 0.0));
    if (cur_hp_r - target_hp).abs() > 1e-4
        || (cur_mp_r - target_mp).abs() > 1e-4
        || (cur_cp_r - target_cp).abs() > 1e-4
    {
        super::effects::set_player_regen_gated(
            state,
            char_id as u32,
            f64::from(target_hp),
            f64::from(target_mp),
            f64::from(target_cp),
        );
    }
}

/// Lock-free tick refresh for all online members of clans owning a clan hall or castle.
/// Short-circuits immediately when no owned clan halls or cached castle bonuses exist.
pub(super) fn refresh_online_clan_hall_regen_from_cache(state: &mut WorldState) {
    if state.sim.clan_hall_regen_zones.is_empty() && state.sim.castle_regen_cache.is_empty() {
        return;
    }
    let candidates: Vec<(i64, i64, f64, f64, f64)> = state
        .sessions
        .values()
        .filter_map(|s| {
            let a = s.actor.as_ref()?;
            let owns_hall = state.sim.clan_hall_regen_zones.contains_key(&a.clan_id);
            let owns_castle = state.sim.sieges.iter().any(|c| {
                c.owner_clan_id == Some(a.clan_id)
                    && state.sim.castle_regen_cache.contains_key(&c.id)
            });
            (s.phase == ConnPhase::InWorld && a.clan_id > 0 && (owns_hall || owns_castle))
                .then_some((
                    a.char_id,
                    a.clan_id,
                    a.hp_regen_per_s,
                    a.mp_regen_per_s,
                    a.cp_regen_per_s,
                ))
        })
        .collect();
    for (char_id, clan_id, base_hp, base_mp, cp_regen) in candidates {
        sync_actor_clan_hall_regen_from_cache(state, char_id, clan_id, base_hp, base_mp, cp_regen);
    }
}

pub(super) fn refresh_clan_hall_owner_regen_from_cache(state: &mut WorldState, clan_id: i64) {
    if clan_id <= 0 {
        return;
    }
    let members: Vec<(i64, f64, f64, f64)> = state
        .sessions
        .values()
        .filter_map(|s| {
            let a = s.actor.as_ref()?;
            (s.phase == ConnPhase::InWorld && a.clan_id == clan_id).then_some((
                a.char_id,
                a.hp_regen_per_s,
                a.mp_regen_per_s,
                a.cp_regen_per_s,
            ))
        })
        .collect();
    for (char_id, base_hp, base_mp, cp_regen) in members {
        sync_actor_clan_hall_regen_from_cache(state, char_id, clan_id, base_hp, base_mp, cp_regen);
    }
}

pub(super) fn refresh_clan_hall_owner_regen(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    clan_id: i64,
) {
    if clan_id <= 0 {
        return;
    }
    let members: Vec<(i64, f64, f64, f64)> = state
        .sessions
        .values()
        .filter_map(|s| {
            let a = s.actor.as_ref()?;
            (s.phase == ConnPhase::InWorld && a.clan_id == clan_id).then_some((
                a.char_id,
                a.hp_regen_per_s,
                a.mp_regen_per_s,
                a.cp_regen_per_s,
            ))
        })
        .collect();
    for (char_id, base_hp, base_mp, cp_regen) in members {
        let (hp_r, mp_r) =
            scaled_regen_with_clan_hall(world_data, store, state, char_id, clan_id, base_hp, base_mp);
        super::effects::set_player_regen_gated(
            state,
            char_id as u32,
            hp_r,
            mp_r,
            cp_regen,
        );
    }
}

/// Handles `on_npc_talk` for Auctioneers (`7767`), Clan Hall Managers, and Doormen.
pub(super) fn on_npc_talk_clan_hall(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if npc_self_id == AUCTIONEER_NPC_ID {
        let html = render_auction_list_html(world_data, store, 0);
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    let Some(def) = world_data
        .clan_halls
        .iter()
        .find(|h| h.manager_ids.contains(&npc_self_id) || h.doorman_ids.contains(&npc_self_id))
    else {
        return false;
    };
    let is_doorman = def.doorman_ids.contains(&npc_self_id);
    let body = if let Ok(st) = store.lock() {
        let actor_clan_id = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .and_then(|a| st.character_by_id(a.char_id))
            .map_or(0, |ch| ch.clan_id);
        let row = st.clan_hall_by_id(def.id).unwrap_or(ClanHallRow {
            hall_id: def.id,
            ..Default::default()
        });
        let active = service_is_active(row.service_due_at, state.epoch_now_ms() / 1000);
        let (_hp_fee, raw_hp_mult, _) = evaluate_clan_hall_regen("hp", row.hp_level);
        let (_mp_fee, raw_mp_mult, _) = evaluate_clan_hall_regen("mp", row.mp_level);
        let (_exp_fee, _, raw_exp_restore) = evaluate_clan_hall_regen("exp", row.exp_level);
        let (hp_mult, mp_mult, exp_restore) = if active {
            (raw_hp_mult, raw_mp_mult, raw_exp_restore)
        } else {
            (1.0, 1.0, 0)
        };
        let status_note = if active { "" } else { " (overdue)" };
        if is_doorman {
            format!(
                "{} ({})<br>Door: {}<br><a action=\"bypass -h clan-hall door {}\">Toggle Door</a>",
                def.name,
                def.town,
                if row.door_open { "open" } else { "closed" },
                def.id
            )
        } else {
            let sell_link = if def.auctionable {
                format!(
                    "<br><a action=\"bypass -h clan-hall sell {} {} 7\">List Hall for Sale</a>",
                    def.id, def.minimum_bid
                )
            } else {
                String::new()
            };
            let is_owner = actor_clan_id > 0 && row.owner_clan_id == actor_clan_id;
            let warehouse_links = if is_owner {
                "<a action=\"bypass -h warehouse clan-deposit\">Clan Warehouse: Deposit item</a><br>\
                 <a action=\"bypass -h warehouse clan-withdraw\">Clan Warehouse: Withdraw item</a><br>"
            } else {
                ""
            };
            format!(
                "{} ({}, Grade {})<br>Owner Clan ID: {}<br>HP Regen x{:.2} (Lv {}){} | MP Regen x{:.2} (Lv {}) | EXP Restore {}% (Lv {}) | Support Lv {} | Teleport Lv {} | Items Lv {}<br>\
                 <a action=\"bypass -h clan-hall support {}\">Support magic</a><br>\
                 <a action=\"bypass -h clan-hall teleport {}\">Teleport destinations</a><br>\
                 <a action=\"bypass -h clan-hall items {}\">Item creation</a><br>\
                 {}{}<a action=\"bypass -h clan-hall banish {}\">Banish outsiders</a><br>\
                 <a action=\"bypass -h clan-hall leave {}\">Teleport to town</a><br>\
                 <a action=\"bypass -h clan-hall door {}\">Toggle Door</a>{}",
                def.name,
                def.town,
                def.grade,
                row.owner_clan_id,
                hp_mult,
                row.hp_level,
                status_note,
                mp_mult,
                row.mp_level,
                exp_restore,
                row.exp_level,
                row.support_level,
                row.teleport_level,
                row.item_level,
                def.id,
                def.id,
                def.id,
                if is_owner
                    && row.item_level > 0
                    && active
                    && i32::try_from(npc_self_id).is_ok_and(|id| {
                        !l2_items_core::npc_shop_buy_lists::fetch_for_npc(id).is_empty()
                    })
                {
                    "<a action=\"bypass -h buy-shop npc\">Buy supplies</a><br>"
                } else {
                    ""
                },
                warehouse_links,
                def.id,
                def.id,
                def.id,
                sell_link
            )
        }
    } else {
        def.name.clone()
    };
    let html = format!("<html><body>{body}</body></html>");
    send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
    true
}

fn render_auction_list_html(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    page: usize,
) -> String {
    let auctionable: Vec<&ClanHallDef> = world_data
        .clan_halls
        .iter()
        .filter(|h| h.auctionable)
        .collect();
    let total = auctionable.len();
    let max_page = total.saturating_sub(1) / AUCTION_LIST_PAGE_SIZE;
    let current = page.min(max_page);
    let start = current * AUCTION_LIST_PAGE_SIZE;
    let end = (start + AUCTION_LIST_PAGE_SIZE).min(total);
    let mut lines = format!(
        "<html><body>Clan Hall Auctions (page {} / {}):<br>",
        current + 1,
        max_page + 1
    );
    let rows = store.lock().map(|s| s.fetch_clan_halls()).unwrap_or_default();
    for def in &auctionable[start..end] {
        let row = rows.iter().find(|r| r.hall_id == def.id);
        let status = match row {
            Some(r) if r.owner_clan_id != 0 => format!("Owned (#{})", r.owner_clan_id),
            Some(r) if r.state == 1 => {
                format!("Auction (min {})", r.minimum_bid.max(def.minimum_bid))
            }
            _ => format!("Available (min {})", def.minimum_bid),
        };
        lines.push_str(&format!(
            "<a action=\"bypass -h clan-hall info {}\">{} ({}) - {}</a><br>",
            def.id, def.name, def.town, status
        ));
    }
    if current > 0 {
        lines.push_str(&format!(
            "<a action=\"bypass -h clan-hall list {}\">Prev</a> ",
            current - 1
        ));
    }
    if current < max_page {
        lines.push_str(&format!(
            "<a action=\"bypass -h clan-hall list {}\">Next</a>",
            current + 1
        ));
    }
    lines.push_str("</body></html>");
    lines
}

/// Dispatches `bypass -h clan-hall <action> ...`.
pub(super) fn handle_bypass_clan_hall(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(action) = parts.get(1).copied() else {
        return;
    };
    let now_sec = state.epoch_now_ms() / 1000;
    match action {
        "list" => {
            if let Err(msg) =
                check_actor_ready_for_clan_hall(state, conn_id, |id| id == AUCTIONEER_NPC_ID)
            {
                ch_fail(state, conn_id, msg, outbound);
                return;
            }
            let page = parts
                .get(2)
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            let html = render_auction_list_html(&runtime.world_data, &runtime.store, page);
            let npc_obj = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.active_npc_talk.as_ref().map(|t| t.object_id))
                .unwrap_or(0);
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "info" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            show_hall_info(runtime, state, conn_id, hall_id, outbound);
        }
        "bid" => {
            let (Some(hall_id), Some(amount)) = (
                parts.get(2).and_then(|s| s.parse::<i64>().ok()),
                parts.get(3).and_then(|s| s.parse::<i64>().ok()),
            ) else {
                return;
            };
            place_bid(runtime, state, conn_id, hall_id, amount, now_sec, outbound);
        }
        "cancel-bid" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            cancel_bid(runtime, state, conn_id, hall_id, outbound);
        }
        "open" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            let days = parts
                .get(3)
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(7);
            open_auction(runtime, state, conn_id, hall_id, days, now_sec, outbound);
        }
        "sell" => {
            let (Some(hall_id), Some(min_bid), Some(days)) = (
                parts.get(2).and_then(|s| s.parse::<i64>().ok()),
                parts.get(3).and_then(|s| s.parse::<i64>().ok()),
                parts.get(4).and_then(|s| s.parse::<i64>().ok()),
            ) else {
                return;
            };
            list_for_sale(runtime, state, conn_id, hall_id, min_bid, days, now_sec, outbound);
        }
        "cancel-sale" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            cancel_sale(runtime, state, conn_id, hall_id, now_sec, outbound);
        }
        "door" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            toggle_door(runtime, state, conn_id, hall_id, outbound);
        }
        "func" => {
            let (Some(hall_id), Some(kind), Some(level)) = (
                parts.get(2).and_then(|s| s.parse::<i64>().ok()),
                parts.get(3).copied(),
                parts.get(4).and_then(|s| s.parse::<i64>().ok()),
            ) else {
                return;
            };
            set_function(runtime, state, conn_id, hall_id, kind, level, now_sec, outbound);
        }
        "support" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            show_support_menu(runtime, state, conn_id, hall_id, now_sec, outbound);
        }
        "buff" => {
            let (Some(hall_id), Some(skill_id)) = (
                parts.get(2).and_then(|s| s.parse::<i64>().ok()),
                parts.get(3).and_then(|s| s.parse::<u32>().ok()),
            ) else {
                return;
            };
            cast_support_buff(runtime, state, conn_id, hall_id, skill_id, now_sec, outbound);
        }
        "teleport" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            show_teleport_menu(runtime, state, conn_id, hall_id, now_sec, outbound);
        }
        "tp" => {
            let (Some(hall_id), Some(dest_id)) = (
                parts.get(2).and_then(|s| s.parse::<i64>().ok()),
                parts.get(3).and_then(|s| s.parse::<u32>().ok()),
            ) else {
                return;
            };
            execute_clan_hall_teleport(runtime, state, conn_id, hall_id, dest_id, now_sec, outbound);
        }
        "items" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            show_items_menu(runtime, state, conn_id, hall_id, now_sec, outbound);
        }
        "buy" => {
            let (Some(hall_id), Some(item_id)) = (
                parts.get(2).and_then(|s| s.parse::<i64>().ok()),
                parts.get(3).and_then(|s| s.parse::<u32>().ok()),
            ) else {
                return;
            };
            let qty = match parts.get(4) {
                None => 1,
                Some(raw) => match raw.parse::<i64>() {
                    Ok(v) => v,
                    Err(_) => {
                        ch_fail(state, conn_id, "Item purchase rejected: invalid_quantity.", outbound);
                        return;
                    }
                },
            };
            buy_clan_hall_item(runtime, state, conn_id, hall_id, item_id, qty, now_sec, outbound);
        }
        "banish" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            banish_outsiders(runtime, state, conn_id, hall_id, outbound);
        }
        "leave" => {
            let Some(hall_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
                return;
            };
            leave_clan_hall(runtime, state, conn_id, hall_id, outbound);
        }
        _ => {}
    }
}

fn show_hall_info(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| id == AUCTIONEER_NPC_ID) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if !def.auctionable {
        ch_fail(
            state,
            conn_id,
            "This clan hall is contestable and not available for auction.",
            outbound,
        );
        return;
    }
    let body = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Ok(row) = ensure_hall_row(&mut st, def) else {
            drop(st);
            ch_fail(state, conn_id, "Unable to read clan hall state.", outbound);
            return;
        };
        let bids = st.clan_hall_bids(hall_id);
        let top = bids.first().map(|b| b.amount).unwrap_or(0);
        format!(
            "{} ({}, Grade {})<br>Min Bid: {}<br>Top Bid: {} ({} bids)<br>Weekly Rent: {}<br>Owner Clan: {}<br>Door: {}",
            def.name,
            def.town,
            def.grade,
            row.minimum_bid.max(def.minimum_bid),
            top,
            bids.len(),
            def.weekly_rent,
            row.owner_clan_id,
            if row.door_open { "open" } else { "closed" }
        )
    };
    ch_html(state, conn_id, &body, outbound);
}

fn open_auction(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    days: i64,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| id == AUCTIONEER_NPC_ID) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    if !(MIN_AUCTION_DAYS..=MAX_AUCTION_DAYS).contains(&days) {
        ch_fail(
            state,
            conn_id,
            "Auction duration must be between 1 and 30 days.",
            outbound,
        );
        return;
    }
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if !def.auctionable {
        ch_fail(
            state,
            conn_id,
            "This clan hall is contestable and not available for auction.",
            outbound,
        );
        return;
    }
    let end_at = clan_hall_auction_end(now_sec, days);
    let result = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        match ensure_hall_row(&mut st, def) {
            Err(_) => Err("Unable to read clan hall state."),
            Ok(row) if row.owner_clan_id != 0 => Err("Clan hall is already owned."),
            Ok(row) if row.state != 0 => Err("An auction is already active for this clan hall."),
            Ok(mut row) => {
                row.state = 1;
                row.auction_end_at = end_at;
                row.minimum_bid = def.minimum_bid;
                st.upsert_clan_hall(&row)
                    .map_err(|_| "Failed to open clan hall auction.")
            }
        }
    };
    match result {
        Ok(()) => ch_html(
            state,
            conn_id,
            &format!("Auction opened for {} (ends at {end_at}).", def.name),
            outbound,
        ),
        Err(msg) => ch_fail(state, conn_id, msg, outbound),
    }
}

pub(super) fn place_bid(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    amount: i64,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| id == AUCTIONEER_NPC_ID) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if !def.auctionable {
        ch_fail(
            state,
            conn_id,
            "This clan hall is contestable and not available for auction.",
            outbound,
        );
        return;
    }
    let result = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((char_id, clan_id, is_leader, _privs, level, dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let Ok(row) = ensure_hall_row(&mut st, def) else {
            drop(st);
            ch_fail(state, conn_id, "Unable to read clan hall state.", outbound);
            return;
        };
        let already_owns = clan_id > 0 && st.clan_hall_for_clan(clan_id).is_some();
        let previous = if clan_id > 0 {
            st.clan_hall_bid_for_clan(hall_id, clan_id)
                .map(|b| b.amount)
                .unwrap_or(0)
        } else {
            0
        };
        let has_any_bid = clan_id > 0 && st.clan_hall_has_bid_for_clan(clan_id);
        let auction_open = row.state == 1 && (row.auction_end_at == 0 || now_sec < row.auction_end_at);
        let minimum = row.minimum_bid.max(def.minimum_bid);
        let allowed = !clan_hall_multi_bid_blocked(previous, has_any_bid)
            && clan_hall_bid_allowed(&ClanHallBidInput {
                level,
                has_clan: clan_id > 0,
                is_leader,
                dissolving,
                already_owns,
                auction_open,
                amount,
                minimum,
                previous,
            });
        if clan_hall_multi_bid_blocked(previous, has_any_bid) {
            Err("Your clan already has an active bid on another clan hall.")
        } else if !allowed {
            Err("Bid rejected (requires clan leader Lv2+, open auction, no owned hall, and bid >= min and > previous).")
        } else {
            let mut updated_row = row;
            if updated_row.auction_end_at == 0 {
                updated_row.auction_end_at = clan_hall_auction_end(now_sec, 7);
            }
            st.place_clan_hall_bid_atomic(&updated_row, clan_id, char_id, amount, previous, now_sec)
                .map(|()| amount)
                .map_err(|_| "Not enough Adena to cover the bid.")
        }
    };
    match result {
        Ok(bid_amount) => ch_html(
            state,
            conn_id,
            &format!("Placed bid of {bid_amount} Adena on {}.", def.name),
            outbound,
        ),
        Err(msg) => ch_fail(state, conn_id, msg, outbound),
    }
}

pub(super) fn cancel_bid(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| id == AUCTIONEER_NPC_ID) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    let result = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((char_id, clan_id, is_leader, _privs, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        if clan_id == 0 || !is_leader {
            Err("Only the clan leader may cancel a bid.")
        } else {
            let mut fee_out = 0i64;
            match st.cancel_clan_hall_bid_atomic(hall_id, clan_id, char_id, |amt| {
                let (refund, fee) = clan_hall_cancel_refund(amt);
                fee_out = fee;
                refund
            }) {
                Ok(Some((_bid, refund))) => Ok((refund, fee_out)),
                Ok(None) => Err("No active bid found for your clan."),
                Err(_) => Err("Failed to cancel clan hall bid."),
            }
        }
    };
    match result {
        Ok((refund, fee)) => ch_html(
            state,
            conn_id,
            &format!("Bid cancelled. Refunded {refund} Adena (cancellation fee {fee})."),
            outbound,
        ),
        Err(msg) => ch_fail(state, conn_id, msg, outbound),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn list_for_sale(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    min_bid: i64,
    days: i64,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| {
        id == AUCTIONEER_NPC_ID || def.manager_ids.contains(&id)
    }) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    if !(MIN_AUCTION_DAYS..=MAX_AUCTION_DAYS).contains(&days) {
        ch_fail(
            state,
            conn_id,
            "Auction duration must be between 1 and 30 days.",
            outbound,
        );
        return;
    }
    if !def.auctionable {
        ch_fail(
            state,
            conn_id,
            "This clan hall is contestable and not available for auction.",
            outbound,
        );
        return;
    }
    let result = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((char_id, clan_id, is_leader, _privs, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let Ok(mut row) = ensure_hall_row(&mut st, def) else {
            drop(st);
            ch_fail(state, conn_id, "Unable to read clan hall state.", outbound);
            return;
        };
        if clan_id == 0 || !is_leader || row.owner_clan_id != clan_id {
            Err("Only the owning clan leader may list this clan hall for sale.")
        } else if row.state == 1 {
            Err("This clan hall is already listed for auction.")
        } else if row.last_cancel_at > 0 && clan_hall_sale_cancel_locked(row.last_cancel_at, now_sec)
        {
            Err("Cannot re-list this clan hall during the 7-day cancellation lockout.")
        } else {
            row.state = 1;
            row.minimum_bid = min_bid.max(def.minimum_bid);
            row.auction_end_at = clan_hall_auction_end(now_sec, days);
            row.deposit = def.weekly_rent;
            st.list_clan_hall_for_sale_atomic(&row, char_id, row.deposit)
                .map(|()| row.auction_end_at)
                .map_err(|_| "Not enough Adena for the listing deposit.")
        }
    };
    match result {
        Ok(end_at) => ch_html(
            state,
            conn_id,
            &format!("{} listed for auction (ends at {end_at}).", def.name),
            outbound,
        ),
        Err(msg) => ch_fail(state, conn_id, msg, outbound),
    }
}

pub(super) fn cancel_sale(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if !def.auctionable {
        ch_fail(
            state,
            conn_id,
            "This clan hall is contestable and not available for auction.",
            outbound,
        );
        return;
    }
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| {
        id == AUCTIONEER_NPC_ID || def.manager_ids.contains(&id)
    }) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    let result = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((_char_id, clan_id, is_leader, _privs, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let Ok(mut row) = ensure_hall_row(&mut st, def) else {
            drop(st);
            ch_fail(state, conn_id, "Unable to read clan hall state.", outbound);
            return;
        };
        if clan_id == 0 || !is_leader || row.owner_clan_id != clan_id {
            Err("Only the owning clan leader may cancel the sale.")
        } else if row.state != 1 {
            Err("This clan hall is not currently listed for sale.")
        } else {
            let outcome = clan_hall_deposit_outcome(false, true);
            row.state = 0;
            row.auction_end_at = 0;
            row.deposit = 0;
            row.last_cancel_at = now_sec;
            st.cancel_clan_hall_sale_atomic(&row)
                .map(|refunded| (outcome, refunded))
                .map_err(|_| "Failed to cancel clan hall sale.")
        }
    };
    match result {
        Ok((outcome, refunded)) => ch_html(
            state,
            conn_id,
            &format!(
                "Sale cancelled (deposit {outcome}; refunded {refunded} bidder(s); 7-day re-list lockout active)."
            ),
            outbound,
        ),
        Err(msg) => ch_fail(state, conn_id, msg, outbound),
    }
}

pub(super) fn toggle_door(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| {
        def.manager_ids.contains(&id) || def.doorman_ids.contains(&id)
    }) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    let result = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((_char_id, clan_id, is_leader, privs, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let Ok(mut row) = ensure_hall_row(&mut st, def) else {
            drop(st);
            ch_fail(state, conn_id, "Unable to read clan hall state.", outbound);
            return;
        };
        let has_door_priv = is_leader || (privs & CLAN_PRIV_CH_OPEN_DOOR) == CLAN_PRIV_CH_OPEN_DOOR;
        let is_owner = clan_id > 0 && row.owner_clan_id == clan_id && has_door_priv;
        if !clan_hall_can_toggle_door(is_owner) {
            Err("Only authorized members of the owning clan may toggle clan hall doors.")
        } else {
            row.door_open = !row.door_open;
            st.upsert_clan_hall(&row)
                .map(|()| row.door_open)
                .map_err(|_| "Failed to update clan hall door state.")
        }
    };
    match result {
        Ok(open) => {
            broadcast_clan_hall_door_status(state, hall_id, open, conn_id, outbound);
            ch_html(
                state,
                conn_id,
                &format!("Clan hall door is now {}.", if open { "open" } else { "closed" }),
                outbound,
            );
        }
        Err(msg) => ch_fail(state, conn_id, msg, outbound),
    }
}

#[allow(clippy::too_many_arguments)]
fn set_hall_func_level(row: &mut ClanHallRow, kind: &str, level: i64) -> bool {
    match kind {
        "hp" => row.hp_level = level,
        "mp" => row.mp_level = level,
        "exp" => row.exp_level = level,
        "support" => row.support_level = level,
        "teleport" => row.teleport_level = level,
        "item" => row.item_level = level,
        _ => return false,
    }
    true
}

fn hall_func_level(row: &ClanHallRow, kind: &str) -> i64 {
    match kind {
        "hp" => row.hp_level,
        "mp" => row.mp_level,
        "exp" => row.exp_level,
        "support" => row.support_level,
        "teleport" => row.teleport_level,
        "item" => row.item_level,
        _ => 0,
    }
}

pub(super) fn set_function(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    kind: &str,
    level: i64,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| {
        def.manager_ids.contains(&id)
    }) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    let result = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((_char_id, clan_id, is_leader, _privs, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let leader_id = st.clan_by_id(clan_id).map(|c| c.leader_id).unwrap_or(0);
        let manager_npc = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.active_npc_talk.as_ref())
            .is_some_and(|t| def.manager_ids.contains(&t.self_id));
        let Ok(mut row) = ensure_hall_row(&mut st, def) else {
            drop(st);
            ch_fail(state, conn_id, "Unable to read clan hall state.", outbound);
            return;
        };
        let owner_clan = clan_id > 0 && row.owner_clan_id == clan_id;
        let service_due = service_is_active(row.service_due_at, now_sec);
        let out = evaluate_clan_hall_function_set(
            manager_npc,
            owner_clan,
            is_leader,
            service_due,
            def.grade,
            kind,
            level,
        );
        if !out.ok {
            Err(out.error.unwrap_or("function_rejected"))
        } else if level == 0 {
            if !set_hall_func_level(&mut row, kind, 0) {
                return;
            }
            st.apply_clan_hall_function_atomic(leader_id, 0, &row, None, Some(kind))
                .map(|_| (clan_id, row, 0_i64, 0_i64))
                .map_err(|_| "Failed to disable clan hall function.")
        } else {
            let Some((advance_fee, period_days)) = clan_hall_function_billing_spec(kind, level)
            else {
                return;
            };
            let spendable = if leader_id > 0 {
                total_character_adena(&st, leader_id)
            } else {
                0
            };
            let (payable, _) =
                evaluate_clan_hall_function_advance_charge(spendable, advance_fee);
            if !payable {
                Err("insufficient_adena")
            } else {
                if !set_hall_func_level(&mut row, kind, level) {
                    return;
                }
                let func_row = ClanHallFunctionRow {
                    hall_id: row.hall_id,
                    kind: kind.to_string(),
                    level,
                    lease: advance_fee,
                    period_days,
                    end_time: clan_hall_function_due_sec(now_sec, period_days),
                };
                st.apply_clan_hall_function_atomic(
                    leader_id,
                    advance_fee,
                    &row,
                    Some(&func_row),
                    None,
                )
                .map(|_| (clan_id, row, advance_fee, period_days))
                .map_err(|_| "Failed to update clan hall function.")
            }
        }
    };
    match result {
        Ok((owner_clan_id, updated_row, fee, period_days)) => {
            if fee > 0 {
                let leader_conn = runtime
                    .store
                    .lock()
                    .ok()
                    .and_then(|st| st.clan_by_id(owner_clan_id).map(|c| c.leader_id))
                    .and_then(|lid| state.char_to_conn.get(&lid).copied());
                if let Some(lconn) = leader_conn {
                    super::items::refresh_actor_equipment_and_stats(
                        &runtime.world_data,
                        &runtime.store,
                        state,
                        lconn,
                        true,
                        false,
                        true,
                        outbound,
                    );
                }
            }
            sync_clan_hall_regen_zone_from_row(&runtime.world_data, state, &updated_row, owner_clan_id);
            refresh_clan_hall_owner_regen(&runtime.world_data, &runtime.store, state, owner_clan_id);
            let deco_note = clan_hall_deco_for_function(kind, level)
                .map(|d| format!(" [{}]", d.name))
                .unwrap_or_default();
            let msg = if level == 0 {
                format!("Function {kind} disabled.")
            } else {
                format!(
                    "Function {kind} set to level {level} (advance fee {fee} Adena / {period_days}d).{deco_note}"
                )
            };
            ch_html(state, conn_id, &msg, outbound);
        }
        Err(msg) => ch_fail(state, conn_id, &format!("Function update rejected: {msg}."), outbound),
    }
}

fn show_support_menu(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| {
        def.manager_ids.contains(&id)
    }) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    let body = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((_char_id, clan_id, _is_leader, _privs, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let Ok(row) = ensure_hall_row(&mut st, def) else {
            drop(st);
            ch_fail(state, conn_id, "Unable to read clan hall state.", outbound);
            return;
        };
        if clan_id == 0 || row.owner_clan_id != clan_id {
            Err("Only members of the owning clan can use this hall.")
        } else if !service_is_active(row.service_due_at, now_sec) {
            Err("Support magic is unavailable because clan hall service is overdue.")
        } else if row.support_level <= 0 {
            Ok(format!("{}<br>Support magic is not enabled.", def.name))
        } else {
            let mut html = format!("{}<br>Support Magic (Lv {}):<br>", def.name, row.support_level);
            if let Some(buffs) = runtime.world_data.clan_hall_support.get(&row.support_level) {
                for b in buffs {
                    html.push_str(&format!(
                        "<a action=\"bypass -h clan-hall buff {} {}\">{}</a><br>",
                        def.id, b.id, b.name
                    ));
                }
            }
            Ok(html)
        }
    };
    match body {
        Ok(html) => ch_html(state, conn_id, &html, outbound),
        Err(msg) => ch_fail(state, conn_id, msg, outbound),
    }
}

fn cast_support_buff(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    skill_id: u32,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| {
        def.manager_ids.contains(&id)
    }) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    let Some((npc_obj_id, nx, ny, nz)) = state.sessions.get(&conn_id).and_then(|s| {
        let talk = s.active_npc_talk.as_ref()?;
        let (x, y, z) = state
            .hot_world
            .get_entity(talk.object_id)
            .map(|snap| (super::f64_to_i32(f64::from(snap.x).round()), super::f64_to_i32(f64::from(snap.y).round()), super::f64_to_i32(f64::from(snap.z).round())))
            .unwrap_or(def.spawn);
        Some((talk.object_id, x, y, z))
    }) else {
        ch_fail(state, conn_id, "Speak to the clan hall manager.", outbound);
        return;
    };
    let lookup = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((char_id, clan_id, _is_leader, _privs, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let Ok(row) = ensure_hall_row(&mut st, def) else {
            drop(st);
            ch_fail(state, conn_id, "Unable to read clan hall state.", outbound);
            return;
        };
        if clan_id == 0 || row.owner_clan_id != clan_id {
            Err("not_authorized")
        } else if !service_is_active(row.service_due_at, now_sec) {
            Err("service_not_due")
        } else if row.support_level <= 0 {
            Err("invalid_function")
        } else if let Some(entry) = runtime
            .world_data
            .clan_hall_support
            .get(&row.support_level)
            .and_then(|list| list.iter().find(|b| b.id == skill_id))
        {
            Ok((char_id, entry.id, entry.level, entry.name.clone()))
        } else {
            Err("invalid_function")
        }
    };
    let (char_id, buff_id, buff_level, buff_name) = match lookup {
        Ok(v) => v,
        Err(code) => {
            ch_fail(state, conn_id, &format!("Support buff rejected: {code}."), outbound);
            return;
        }
    };
    let Some(skill_def) = runtime.world_data.skill_def(buff_id) else {
        ch_fail(state, conn_id, "Support buff rejected: invalid_function.", outbound);
        return;
    };
    let Some(level_def) = skill_def.resolve_level_def(buff_level) else {
        ch_fail(state, conn_id, "Support buff rejected: invalid_function.", outbound);
        return;
    };
    let semantic = resolve_rule(
        buff_id as i32,
        level_def.level,
        &skill_def.name,
        level_def.power,
        f64::from(skill_def.buff),
        skill_def.spell,
        f64::from(skill_def.distance),
    );
    let fallback_ms = u64::try_from(skill_def.buff)
        .ok()
        .filter(|&ms| ms > 0)
        .unwrap_or(1_200_000);
    let duration_ms = semantic
        .duration_ms
        .filter(|&d| d.is_finite() && d > 0.0)
        .and_then(|d| {
            let rounded = d.round();
            if rounded >= 1.0 && rounded <= (u64::MAX as f64) {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                Some(rounded as u64)
            } else {
                None
            }
        })
        .unwrap_or(fallback_ms);
    let now_wall_ms = state.wall_clock.now_ms();
    let Some(mut effect) = super::effects::build_effect_from_semantic(
        buff_id,
        level_def.level,
        &skill_def.name,
        duration_ms,
        &semantic,
        now_wall_ms,
    ) else {
        ch_fail(state, conn_id, "Support buff rejected: invalid_function.", outbound);
        return;
    };
    let (Ok(char_u32), Ok(char_i32)) = (u32::try_from(char_id), i32::try_from(char_id)) else {
        ch_fail(state, conn_id, "Support buff rejected: unavailable.", outbound);
        return;
    };
    effect.source_id = npc_obj_id;
    let recipients: Vec<u64> = state
        .sessions
        .get(&conn_id)
        .map(|s| {
            let mut ids = Vec::with_capacity(s.known_actors.len() + 1);
            ids.push(conn_id);
            for other_id in &s.known_actors {
                if let Some(&other_conn) = state.char_to_conn.get(other_id) {
                    ids.push(other_conn);
                }
            }
            ids
        })
        .unwrap_or_else(|| vec![conn_id]);
    let cast_pkt = encode_skill_started(
        npc_obj_id as i32,
        char_i32,
        buff_id as i32,
        level_def.level,
        skill_def.hit_time.max(0),
        skill_def.reuse.max(0),
        nx,
        ny,
        nz,
    );
    let launch_pkt = encode_magic_skill_launched(
        npc_obj_id as i32,
        buff_id as i32,
        level_def.level,
        &[char_i32],
    );
    if !super::effects::apply_direct_effect_to_player(
        &runtime.world_data,
        &runtime.store,
        state,
        char_u32,
        effect,
        now_wall_ms,
        outbound,
    ) {
        ch_fail(state, conn_id, "Support buff rejected: unavailable.", outbound);
        return;
    }
    for rc in recipients {
        queue_send(&mut state.sessions, rc, &cast_pkt, outbound);
        queue_send(&mut state.sessions, rc, &launch_pkt, outbound);
    }
    if let Some(effects_json) = state
        .sessions
        .get(&conn_id)
        .map(|s| super::effects::serialize_effects_json(&s.effects, now_wall_ms))
    {
        if let Ok(mut st) = runtime.store.lock() {
            let _ = st.save_character_effects(char_id, &effects_json);
        }
    }
    ch_html(
        state,
        conn_id,
        &format!("Support buff applied: {buff_name}."),
        outbound,
    );
}

fn leave_clan_hall(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| {
        def.manager_ids.contains(&id)
    }) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    let allowed = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((char_id, clan_id, _is_leader, _privs, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let Ok(row) = ensure_hall_row(&mut st, def) else {
            drop(st);
            ch_fail(state, conn_id, "Unable to read clan hall state.", outbound);
            return;
        };
        if clan_id > 0 && row.owner_clan_id == clan_id {
            Some(char_id)
        } else {
            None
        }
    };
    let Some(char_id) = allowed else {
        ch_fail(
            state,
            conn_id,
            "Only members of the owning clan may use this clan hall teleport.",
            outbound,
        );
        return;
    };
    let (px, py, pz) = u32::try_from(char_id)
        .ok()
        .and_then(|cid| state.hot_world.get_entity(cid))
        .map(|s| (super::f64_to_i32(f64::from(s.x).round()), super::f64_to_i32(f64::from(s.y).round()), super::f64_to_i32(f64::from(s.z).round())))
        .unwrap_or(def.spawn);
    let dest = l2_world_data::restart::respawn_coords(px, py, Some(pz));
    let _ = super::teleport::teleport_to(
        runtime,
        state,
        conn_id,
        dest.loc_x,
        dest.loc_y,
        dest.loc_z,
        0,
        false,
        outbound,
    );
}

fn show_teleport_menu(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| {
        def.manager_ids.contains(&id)
    }) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    let body = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((_char_id, clan_id, _is_leader, _privs, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let Ok(row) = ensure_hall_row(&mut st, def) else {
            drop(st);
            ch_fail(state, conn_id, "Unable to read clan hall state.", outbound);
            return;
        };
        if clan_id == 0 || row.owner_clan_id != clan_id {
            Err("Teleport rejected: not_authorized.")
        } else if !service_is_active(row.service_due_at, now_sec) {
            Err("Teleport rejected: service_not_due.")
        } else if row.teleport_level <= 0 {
            Err("Teleport rejected: invalid_function.")
        } else {
            let mut html = format!("{}<br>Teleport (Lv {}):<br>", def.name, row.teleport_level);
            for d in clan_hall_teleport_destinations(teleport_region_for_hall(def), row.teleport_level) {
                html.push_str(&format!(
                    "<a action=\"bypass -h clan-hall tp {} {}\">{} ({} Adena)</a><br>",
                    def.id, d.id, d.name, d.fee
                ));
            }
            Ok(html)
        }
    };
    match body {
        Ok(html) => ch_html(state, conn_id, &html, outbound),
        Err(msg) => ch_fail(state, conn_id, msg, outbound),
    }
}

fn execute_clan_hall_teleport(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    dest_id: u32,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| {
        def.manager_ids.contains(&id)
    }) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    let resolved = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((char_id, clan_id, _is_leader, _privs, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let Ok(row) = ensure_hall_row(&mut st, def) else {
            drop(st);
            ch_fail(state, conn_id, "Unable to read clan hall state.", outbound);
            return;
        };
        let owner_clan = clan_id > 0 && row.owner_clan_id == clan_id;
        let active = service_is_active(row.service_due_at, now_sec);
        let dest = match evaluate_clan_hall_teleport(
            owner_clan,
            active,
            row.teleport_level,
            teleport_region_for_hall(def),
            dest_id,
        ) {
            Ok(d) => d,
            Err(code) => {
                drop(st);
                ch_fail(state, conn_id, &format!("Teleport rejected: {code}."), outbound);
                return;
            }
        };
        if !coords_within_world_bounds(dest.x, dest.y, dest.z) {
            drop(st);
            ch_fail(state, conn_id, "Teleport rejected: invalid_destination.", outbound);
            return;
        }
        if dest.fee > 0 {
            if let Err(err) = st.debit_character_adena_atomic(char_id, dest.fee) {
                drop(st);
                ch_fail(state, conn_id, &format!("Teleport rejected: {err}."), outbound);
                return;
            }
        }
        (char_id, dest)
    };
    let (char_id, dest) = resolved;
    if dest.fee > 0 {
        super::items::refresh_actor_equipment_and_stats(
            &runtime.world_data,
            &runtime.store,
            state,
            conn_id,
            true,
            false,
            true,
            outbound,
        );
    }
    if !super::teleport::teleport_to(
        runtime,
        state,
        conn_id,
        dest.x,
        dest.y,
        dest.z,
        0,
        false,
        outbound,
    ) {
        if dest.fee > 0 {
            let refund_res = runtime
                .store
                .lock()
                .map_err(|_| io::Error::other("store lock poisoned"))
                .and_then(|mut st| st.credit_character_adena_atomic(char_id, dest.fee));
            if let Err(err) = refund_res {
                eprintln!(
                    "l2-server: failed to refund {} Adena to char {char_id} after failed CH teleport: {err}",
                    dest.fee
                );
            } else {
                super::items::refresh_actor_equipment_and_stats(
                    &runtime.world_data,
                    &runtime.store,
                    state,
                    conn_id,
                    true,
                    false,
                    true,
                    outbound,
                );
            }
        }
        ch_fail(state, conn_id, "Teleport rejected: unavailable.", outbound);
    }
}

fn show_items_menu(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| {
        def.manager_ids.contains(&id)
    }) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    let body = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((_char_id, clan_id, _is_leader, _privs, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let Ok(row) = ensure_hall_row(&mut st, def) else {
            drop(st);
            ch_fail(state, conn_id, "Unable to read clan hall state.", outbound);
            return;
        };
        if clan_id == 0 || row.owner_clan_id != clan_id {
            Err("Item creation rejected: not_authorized.")
        } else if !service_is_active(row.service_due_at, now_sec) {
            Err("Item creation rejected: service_not_due.")
        } else if row.item_level <= 0 {
            Err("Item creation rejected: invalid_function.")
        } else {
            let mut html = format!("{}<br>Item Creation (Lv {}):<br>", def.name, row.item_level);
            for p in clan_hall_products(row.item_level) {
                html.push_str(&format!(
                    "<a action=\"bypass -h clan-hall buy {} {} 1\">{} ({} Adena)</a><br>",
                    def.id, p.item_id, p.name, p.price
                ));
            }
            Ok(html)
        }
    };
    match body {
        Ok(html) => ch_html(state, conn_id, &html, outbound),
        Err(msg) => ch_fail(state, conn_id, msg, outbound),
    }
}

#[allow(clippy::too_many_arguments)]
fn buy_clan_hall_item(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    item_id: u32,
    qty: i64,
    now_sec: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| {
        def.manager_ids.contains(&id)
    }) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    let Some((max_load, expand_inv_level)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|a| (a.max_load, a.expand_inventory_level))
    else {
        ch_fail(state, conn_id, "Character unavailable.", outbound);
        return;
    };
    let res = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((char_id, clan_id, _is_leader, _privs, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let Ok(row) = ensure_hall_row(&mut st, def) else {
            drop(st);
            ch_fail(state, conn_id, "Unable to read clan hall state.", outbound);
            return;
        };
        let owner_clan = clan_id > 0 && row.owner_clan_id == clan_id;
        let active = service_is_active(row.service_due_at, now_sec);
        let (prod, total_cost) = match evaluate_clan_hall_item_purchase(
            owner_clan,
            active,
            row.item_level,
            item_id,
            qty,
        ) {
            Ok(v) => v,
            Err(code) => {
                drop(st);
                ch_fail(state, conn_id, &format!("Item purchase rejected: {code}."), outbound);
                return;
            }
        };
        let Some(wire) = runtime.world_data.item_wire.get(&item_id).filter(|w| w.stackable) else {
            drop(st);
            ch_fail(state, conn_id, "Item purchase rejected: invalid_item.", outbound);
            return;
        };
        let item_name = if wire.name.is_empty() {
            prod.name.to_string()
        } else {
            wire.name.clone()
        };
        match st.purchase_clan_hall_item_atomic(
            char_id,
            prod.item_id,
            qty,
            total_cost,
            max_load,
            expand_inv_level,
        ) {
            Ok(_) => Ok((item_name, total_cost)),
            Err(err) => Err(err.to_string()),
        }
    };
    match res {
        Ok((item_name, total_cost)) => {
            super::items::refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                true,
                false,
                true,
                outbound,
            );
            ch_html(
                state,
                conn_id,
                &format!("Purchased {qty}x {item_name} for {total_cost} Adena."),
                outbound,
            );
        }
        Err(msg) => ch_fail(state, conn_id, &format!("Item purchase rejected: {msg}."), outbound),
    }
}

fn banish_outsiders(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    hall_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(def) = hall_def(&runtime.world_data, hall_id) else {
        ch_fail(state, conn_id, "Unknown clan hall.", outbound);
        return;
    };
    if let Err(msg) = check_actor_ready_for_clan_hall(state, conn_id, |id| {
        def.manager_ids.contains(&id)
    }) {
        ch_fail(state, conn_id, msg, outbound);
        return;
    }
    let owner_clan_id = {
        let Ok(mut st) = runtime.store.lock() else {
            return;
        };
        let Some((_char_id, clan_id, is_leader, _privs, _level, _dissolving)) =
            actor_clan_context(&st, state, conn_id)
        else {
            return;
        };
        let Ok(row) = ensure_hall_row(&mut st, def) else {
            drop(st);
            ch_fail(state, conn_id, "Unable to read clan hall state.", outbound);
            return;
        };
        let owner_clan = clan_id > 0 && row.owner_clan_id == clan_id;
        if !clan_hall_can_banish(owner_clan, is_leader) {
            drop(st);
            ch_fail(state, conn_id, "Banish rejected: not_authorized.", outbound);
            return;
        }
        row.owner_clan_id
    };
    let targets: Vec<u64> = state
        .sessions
        .iter()
        .filter_map(|(&target_conn, session)| {
            if session.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = session.actor.as_ref()?;
            let cid = u32::try_from(actor.char_id).ok()?;
            let snap = state.hot_world.get_entity(cid)?;
            let x = super::f64_to_i32(f64::from(snap.x).round());
            let y = super::f64_to_i32(f64::from(snap.y).round());
            let z = super::f64_to_i32(f64::from(snap.z).round());
            clan_hall_should_banish(owner_clan_id, actor.clan_id, x, y, z, def.spawn, def.bounds)
                .then_some(target_conn)
        })
        .collect();
    let town_dest = l2_world_data::restart::respawn_coords(def.spawn.0, def.spawn.1, Some(def.spawn.2));
    let mut banished = 0usize;
    for target_conn in targets {
        if super::teleport::teleport_to(
            runtime,
            state,
            target_conn,
            town_dest.loc_x,
            town_dest.loc_y,
            town_dest.loc_z,
            0,
            true,
            outbound,
        ) {
            banished += 1;
        }
    }
    ch_html(
        state,
        conn_id,
        &format!("Banished {banished} outsider(s) from {}.", def.name),
        outbound,
    );
}

/// Periodic clan-hall tick: triggers unowned auto-sales, settles expired auctions
/// (refunding losing bidders and paying sellers atomically), and collects weekly rent
/// plus active function fees with a daily retry over the full grace week.
/// Returns `true` when the 60-second tick interval elapsed and work ran.
pub(super) fn tick_clan_halls(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: i64,
) -> bool {
    if now_ms < state.sim.next_clan_hall_tick_ms {
        return false;
    }
    // Do not advance the rent/war deadline until this tick can process it.
    // A population checkpoint can hold the store across several world frames.
    let Ok(mut st) = store.try_lock() else { return false; };
    state.sim.next_clan_hall_tick_ms = now_ms.saturating_add(CH_TICK_INTERVAL_MS);
    let now_sec = now_ms / 1000;
    let mut regen_refresh_clans = Vec::new();
    let mut cache_updates: Vec<(ClanHallRow, i64)> = Vec::new();
    for def in &world_data.clan_halls {
        if !def.auctionable {
            continue;
        }
        let Ok(mut row) = ensure_hall_row(&mut st, def) else {
            continue;
        };

        // 1. Unowned auto-sale trigger.
        if clan_hall_auto_sale_triggered(
            row.owner_clan_id,
            row.state,
            row.auto_sell_flag,
            row.auto_sell_at,
            now_sec,
        ) && row.auction_end_at == 0
        {
            row.state = 1;
            row.auction_end_at = clan_hall_auction_end(now_sec, 7);
            row.minimum_bid = def.minimum_bid;
            if let Err(err) = st.upsert_clan_hall(&row) {
                eprintln!("clan_hall auto-sale tick error (hall {}): {err}", row.hall_id);
            }
        }

        // 2. Atomic auction settlement when expired.
        if row.state == 1 && row.auction_end_at > 0 && now_sec >= row.auction_end_at {
            let db_bids = st.clan_hall_bids(row.hall_id);
            let core_bids: Vec<ClanHallBid> = db_bids
                .iter()
                .map(|b| ClanHallBid {
                    clan_id: b.clan_id,
                    amount: b.amount,
                    placed_at: b.placed_at,
                })
                .collect();
            let (winner, win_amt, no_sale) = settle_clan_hall_auction(&core_bids);
            let deposit_outcome = clan_hall_deposit_outcome(!no_sale, false);
            let prev_owner = row.owner_clan_id;
            let prev_deposit = row.deposit;
            let winner_pair = winner.zip(win_amt);
            if let Some((winner_clan_id, _)) = winner_pair {
                row.owner_clan_id = winner_clan_id;
                row.state = 0;
                row.auction_end_at = 0;
                row.deposit = 0;
                row.cost_fail = 0;
                row.rent_due_at = now_sec.saturating_add(WEEK_SEC);
                row.service_due_at = now_sec.saturating_add(WEEK_SEC);
                // Autonomous bids carry their payer in escrow. Rent starts
                // on acquisition even if the server missed the auction end.
                if db_bids.iter().any(|b| b.clan_id == winner_clan_id && b.from_warehouse) {
                    row.install(Default::default());
                    row.rent_due_at = now_sec;
                    row.service_due_at = now_sec.saturating_add(DAY_SEC);
                }
                row.next_rent_retry_at = 0;
                if prev_owner != winner_clan_id {
                    row.teleport_level = 0;
                    row.item_level = 0;
                }
            } else if prev_owner > 0 {
                // Player-listed hall with no bids returns to owned idle state (deposit forfeited).
                row.state = 0;
                row.auction_end_at = 0;
                row.deposit = 0;
            } else {
                row.state = 1;
                row.round = row.round.saturating_add(1);
                row.auction_end_at = clan_hall_auction_end(now_sec, 7);
                row.deposit = 0;
            }
            let return_deposit_on_no_sale = deposit_outcome == "returned";
            if let Err(err) = st.settle_clan_hall_auction_atomic(
                row.hall_id,
                winner_pair,
                &row,
                prev_owner,
                prev_deposit,
                return_deposit_on_no_sale,
            ) {
                eprintln!("clan_hall settlement tick error (hall {}): {err}", row.hall_id);
            } else {
                if prev_owner > 0 && prev_owner != row.owner_clan_id {
                    regen_refresh_clans.push(prev_owner);
                }
                if row.owner_clan_id > 0 {
                    regen_refresh_clans.push(row.owner_clan_id);
                }
                cache_updates.push((row.clone(), prev_owner));
                if row.rent_due_at == now_sec && row.owner_clan_id > 0 {
                    match st.bill_bot_hall(&row, def, now_ms) {
                        Ok(Some(paid)) => cache_updates.push((paid, row.owner_clan_id)),
                        Ok(None) => (),
                        Err(err) => eprintln!("clan_hall initial rent (hall {}): {err}", row.hall_id),
                    }
                }
            }
            continue;
        }

        // 3. An autonomous clan uses warehouse rent and daily functions.
        // A refused or failed debit must never fall through to the leader.
        let retry_ready = row.next_rent_retry_at == 0 || now_sec >= row.next_rent_retry_at;
        let rent_due = row.rent_due_at > 0 && now_sec >= row.rent_due_at && retry_ready;
        let fees_due = row.service_due_at > 0 && now_sec >= row.service_due_at;
        if row.owner_clan_id > 0 && row.state == 0 && (rent_due || fees_due) {
            match st.bill_bot_hall(&row, def, now_ms) {
                Ok(Some(paid)) => {
                    regen_refresh_clans.push(row.owner_clan_id);
                    cache_updates.push((paid, row.owner_clan_id));
                    continue;
                }
                Ok(None) => (),
                Err(err) => {
                    eprintln!("clan_hall clan treasury (hall {}): {err}", row.hall_id);
                    continue;
                }
            }
        }
        let mut repossessed_now = false;
        if row.owner_clan_id > 0 && row.rent_due_at > 0 && now_sec >= row.rent_due_at && retry_ready {
            let leader_id = st
                .clan_by_id(row.owner_clan_id)
                .map(|c| c.leader_id)
                .unwrap_or(0);
            let spendable = if leader_id > 0 {
                total_character_adena(&st, leader_id)
            } else {
                0
            };
            let total_due = def.weekly_rent;
            let (payable, repossessed, owner_cleared, round_bump) = evaluate_clan_hall_rent(
                spendable,
                total_due,
                1,
                row.rent_due_at,
                now_sec,
                WEEK_SEC,
            );
            if payable {
                row.cost_fail = 0;
                row.next_rent_retry_at = 0;
                row.rent_due_at = row.rent_due_at.saturating_add(WEEK_SEC);
                row.service_due_at = row.service_due_at.max(row.rent_due_at);
                // Pass pre-debit `spendable` because `evaluate_clan_hall_reserve` checks `spendable >= due + 2 * weekly_rent`.
                let (disable_funcs, _reserve) =
                    evaluate_clan_hall_reserve(spendable, total_due, def.weekly_rent);
                if disable_funcs {
                    row.hp_level = 0;
                    row.mp_level = 0;
                    row.exp_level = 0;
                    row.support_level = 0;
                    row.teleport_level = 0;
                    row.item_level = 0;
                }
                if let Err(err) = st.collect_clan_hall_rent_atomic(leader_id, total_due, &row) {
                    eprintln!("clan_hall rent collect tick error (hall {}): {err}", row.hall_id);
                } else {
                    if disable_funcs {
                        if let Err(err) = st.clear_clan_hall_functions(row.hall_id) {
                            eprintln!("clan_hall clear functions error (hall {}): {err}", row.hall_id);
                        }
                    }
                    let owner_clan_id = row.owner_clan_id;
                    regen_refresh_clans.push(owner_clan_id);
                    cache_updates.push((row.clone(), owner_clan_id));
                }
            } else {
                row.cost_fail = row.cost_fail.saturating_add(1);
                let (next_cost_active, auto_sale) = clan_hall_rent_fail_outcome(row.cost_fail);
                let repossessing = repossessed || owner_cleared || auto_sale || !next_cost_active;
                let prev_owner = row.owner_clan_id;
                if repossessing {
                    repossessed_now = true;
                    row.owner_clan_id = 0;
                    row.state = 1;
                    row.auction_end_at = clan_hall_auction_end(now_sec, 7);
                    row.round = row.round.saturating_add(round_bump.max(1));
                    row.cost_fail = 0;
                    row.next_rent_retry_at = 0;
                    row.hp_level = 0;
                    row.mp_level = 0;
                    row.exp_level = 0;
                    row.support_level = 0;
                    row.teleport_level = 0;
                    row.item_level = 0;
                } else {
                    // Retry at most once per day across the 7-day grace window.
                    row.next_rent_retry_at = now_sec.saturating_add(DAY_SEC);
                }
                if let Err(err) = st.upsert_clan_hall(&row) {
                    eprintln!("clan_hall rent failure tick error (hall {}): {err}", row.hall_id);
                } else {
                    if repossessing {
                        if let Err(err) = st.clear_clan_hall_functions(row.hall_id) {
                            eprintln!("clan_hall clear functions on repossess error (hall {}): {err}", row.hall_id);
                        }
                    }
                    if repossessing || !service_is_active(row.service_due_at, now_sec) {
                        regen_refresh_clans.push(prev_owner);
                        cache_updates.push((row.clone(), prev_owner));
                    }
                }
            }
        }

        // 4. Independent per-function 1/2/3/7-day advance billing renewal.
        if !repossessed_now && row.owner_clan_id > 0 {
            let funcs = match st.fetch_clan_hall_functions(row.hall_id) {
                Ok(rows) => rows,
                Err(err) => {
                    eprintln!("clan_hall fetch functions error (hall {}): {err}", row.hall_id);
                    continue;
                }
            };
            let leader_id = st
                .clan_by_id(row.owner_clan_id)
                .map(|c| c.leader_id)
                .unwrap_or(0);
            let mut func_changed = false;
            for func in funcs {
                if func.end_time == 0 || now_sec < func.end_time {
                    continue;
                }
                if hall_func_level(&row, &func.kind) != func.level || func.level <= 0 {
                    if let Err(err) = st.apply_clan_hall_function_atomic(
                        leader_id,
                        0,
                        &row,
                        None,
                        Some(&func.kind),
                    ) {
                        eprintln!("clan_hall prune stale function error (hall {}, kind {}): {err}", row.hall_id, func.kind);
                    }
                    continue;
                }
                let spendable = if leader_id > 0 {
                    total_character_adena(&st, leader_id)
                } else {
                    0
                };
                let (payable, _remaining) =
                    evaluate_clan_hall_function_advance_charge(spendable, func.lease);
                // Pass pre-debit `spendable` because `evaluate_clan_hall_reserve` checks `spendable >= due + 2 * weekly_rent`.
                let (reserve_short, _) =
                    evaluate_clan_hall_reserve(spendable, func.lease, def.weekly_rent);
                if payable && !reserve_short {
                    // Anchor next due date to `now_sec` so downtime cannot drain multiple cycles back-to-back.
                    let next_func = ClanHallFunctionRow {
                        end_time: clan_hall_function_due_sec(now_sec, func.period_days),
                        ..func.clone()
                    };
                    match st.apply_clan_hall_function_atomic(
                        leader_id,
                        func.lease,
                        &row,
                        Some(&next_func),
                        None,
                    ) {
                        Ok(_) => func_changed = true,
                        Err(err) => {
                            eprintln!("clan_hall renew function error (hall {}, kind {}): {err}", row.hall_id, func.kind);
                        }
                    }
                } else {
                    let mut updated_row = row.clone();
                    let _ = set_hall_func_level(&mut updated_row, &func.kind, 0);
                    match st.apply_clan_hall_function_atomic(
                        leader_id,
                        0,
                        &updated_row,
                        None,
                        Some(&func.kind),
                    ) {
                        Ok(_) => {
                            row = updated_row;
                            func_changed = true;
                        }
                        Err(err) => {
                            eprintln!("clan_hall deactivate function error (hall {}, kind {}): {err}", row.hall_id, func.kind);
                        }
                    }
                }
            }
            if func_changed {
                let owner_clan_id = row.owner_clan_id;
                regen_refresh_clans.push(owner_clan_id);
                cache_updates.push((row, owner_clan_id));
            }
        }
    }
    #[cfg(feature = "bots")]
    if state.sim.config.bot_population.enabled && state.sim.config.clan_simulation.enabled {
        let cap = state.sim.config.effective_max_level().max(1);
        for upgraded in state.sim.living.plan_halls(world_data, &mut st, cap, now_ms) {
            let owner = upgraded.owner_clan_id;
            regen_refresh_clans.push(owner);
            cache_updates.push((upgraded, owner));
        }
    }
    drop(st);
    for (updated_row, prev_owner) in cache_updates {
        sync_clan_hall_regen_zone_from_row(world_data, state, &updated_row, prev_owner);
    }
    regen_refresh_clans.sort_unstable();
    regen_refresh_clans.dedup();
    for clan_id in regen_refresh_clans {
        refresh_clan_hall_owner_regen(world_data, store, state, clan_id);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::AddItemSpec;

    fn spawn_talk_npc(
        runtime: &GameRuntime,
        state: &mut WorldState,
        obj_id: u32,
        self_id: u32,
    ) {
        let tmpl = Arc::clone(
            runtime
                .world_data
                .npc_templates
                .get(&self_id)
                .unwrap_or_else(|| panic!("npc {self_id}")),
        );
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: obj_id,
            flags: FLAG_ALIVE,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: 10.0,
            y: 10.0,
            z: 0.0,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.npc_world.npcs.insert(
            obj_id,
            NpcInstance {
                id: obj_id,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 10,
                home_y: 10,
                home_z: 0,
            },
        );
    }

    fn set_talk(state: &mut WorldState, conn_id: u64, obj_id: u32, self_id: u32) {
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk =
            Some(super::super::npc_dialog::ActiveNpcTalk {
                self_id,
                object_id: obj_id,
                name: "TestNpc".to_string(),
                title: String::new(),
            });
    }

    #[test]
    fn rent_review_stays_due_while_a_background_commit_owns_the_store() {
        let (_dir, rt) = super::super::clan::tests::setup_clan_runtime("rent-retry");
        let mut state = rt.state.lock().unwrap();
        let now = state.epoch_now_ms();
        state.sim.next_clan_hall_tick_ms = now;
        let writer = rt.store.lock().unwrap();
        assert!(!tick_clan_halls(&rt.world_data, &rt.store, &mut state, now));
        assert_eq!(state.sim.next_clan_hall_tick_ms, now);
        drop(writer);
        assert!(tick_clan_halls(&rt.world_data, &rt.store, &mut state, now + 1));
        assert_eq!(state.sim.next_clan_hall_tick_ms, now + 1 + CH_TICK_INTERVAL_MS);
        assert!(!tick_clan_halls(&rt.world_data, &rt.store, &mut state, now + 2));
    }

    #[test]
    fn clan_hall_auction_bid_refund_settle_dissolve_guard_door_func_and_rent() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("clan_hall_contract");
        assert!(
            runtime.world_data.clan_halls.len() >= 20,
            "expected catalog.json clan halls loaded, got {}",
            runtime.world_data.clan_halls.len()
        );
        let def = runtime.world_data.clan_halls[0].clone();
        let mut state = runtime.state.lock().unwrap();
        let leader_a = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            1,
            "headless-account-1",
            "HeadlessHallA",
            50,
        );
        let leader_b = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            2,
            "headless-account-2",
            "HeadlessHallB",
            50,
        );
        let (clan_a, clan_b) = {
            let mut st = runtime.store.lock().unwrap();
            let a = st.create_clan("HallClanA", leader_a).unwrap();
            let b = st.create_clan("HallClanB", leader_b).unwrap();
            st.set_clan_level(a.id, 1).unwrap();
            st.set_clan_level(b.id, 3).unwrap();
            // Seed leader_a across two split Adena stacks to verify multi-stack debit.
            st.insert_adena_stack_for_test(leader_a, def.minimum_bid);
            st.insert_adena_stack_for_test(leader_a, def.minimum_bid * 2);
            st.add_item(
                leader_b,
                AddItemSpec {
                    self_id: ADENA_ITEM_ID,
                    name: "Adena".to_string(),
                    amount: def.minimum_bid * 3,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            (a.id, b.id)
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = clan_a;
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = clan_b;
        state.sim.epoch_origin_ms = 1_700_000_000_000;
        let now_sec = state.epoch_now_ms() / 1000;
        let mut out = Vec::new();

        // Negative control: open_auction without Auctioneer talk rejected.
        handle_bypass_clan_hall(
            &runtime,
            &mut state,
            1,
            &["clan-hall", "open", &def.id.to_string(), "7"],
            &mut out,
        );
        assert!(runtime.store.lock().unwrap().clan_hall_by_id(def.id).is_none());

        // Set nearby Auctioneer talk for both players.
        let auc_obj = 776701u32;
        let mgr_obj = 1285101u32;
        spawn_talk_npc(&runtime, &mut state, auc_obj, AUCTIONEER_NPC_ID);
        spawn_talk_npc(&runtime, &mut state, mgr_obj, def.manager_ids[0]);
        set_talk(&mut state, 1, auc_obj, AUCTIONEER_NPC_ID);
        set_talk(&mut state, 2, auc_obj, AUCTIONEER_NPC_ID);

        // Auctioneer list paginates across all auctionable halls (all pages reachable, zero contestable halls).
        let auctionable_halls: Vec<_> = runtime
            .world_data
            .clan_halls
            .iter()
            .filter(|h| h.auctionable)
            .collect();
        let last_page = (auctionable_halls.len() - 1) / AUCTION_LIST_PAGE_SIZE;
        let all_pages: String = (0..=last_page)
            .map(|p| render_auction_list_html(&runtime.world_data, &runtime.store, p))
            .collect();
        let html_last = render_auction_list_html(&runtime.world_data, &runtime.store, last_page);
        assert!(html_last.contains(&auctionable_halls.last().unwrap().name));
        let any_html_contains = |cmds: &[OutboundCmd], needle: &str| -> bool {
            cmds.iter().any(|c| match c {
                OutboundCmd::Send(_, payload)
                    if payload.get(2) == Some(&0x0f) && payload.len() >= 7 =>
                {
                    let s = String::from_utf16_lossy(
                        &payload[7..]
                            .chunks_exact(2)
                            .map(|b| u16::from_le_bytes([b[0], b[1]]))
                            .collect::<Vec<_>>(),
                    );
                    s.contains(needle)
                }
                _ => false,
            })
        };
        // Contestable halls (21, 34, 35) are loaded but excluded from auctioneer listing, info, open, bid, sell, cancel-sale, and ticks.
        for contestable_id in [21_i64, 34, 35] {
            let contestable = runtime
                .world_data
                .clan_halls
                .iter()
                .find(|h| h.id == contestable_id)
                .expect("contestable hall loaded from catalog.json");
            assert!(!contestable.auctionable);
            assert!(!all_pages.contains(&contestable.name));
            let id_s = contestable_id.to_string();
            for bypass in [
                vec!["clan-hall", "info", &id_s],
                vec!["clan-hall", "open", &id_s, "7"],
                vec!["clan-hall", "bid", &id_s, "1000"],
                vec!["clan-hall", "sell", &id_s, "1000", "7"],
                vec!["clan-hall", "cancel-sale", &id_s],
            ] {
                out.clear();
                handle_bypass_clan_hall(&runtime, &mut state, 1, &bypass, &mut out);
                assert!(
                    any_html_contains(&out, "contestable"),
                    "expected contestable rejection for {bypass:?}"
                );
                assert!(runtime.store.lock().unwrap().clan_hall_by_id(contestable_id).is_none());
            }
        }
        // Bandits' Stronghold (35) resolves teleports by hall name and hides List Hall for Sale on talk.
        let bandits = runtime
            .world_data
            .clan_halls
            .iter()
            .find(|h| h.id == 35)
            .expect("Bandits' Stronghold loaded")
            .clone();
        assert_eq!(teleport_region_for_hall(&bandits), "Bandits' Stronghold");
        let bandits_mgr_obj = 1256201u32;
        spawn_talk_npc(&runtime, &mut state, bandits_mgr_obj, bandits.manager_ids[0]);
        set_talk(&mut state, 1, bandits_mgr_obj, bandits.manager_ids[0]);
        out.clear();
        assert!(on_npc_talk_clan_hall(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            bandits_mgr_obj,
            bandits.manager_ids[0],
            &mut out,
        ));
        assert!(
            !any_html_contains(&out, "List Hall for Sale"),
            "contestable hall talk HTML must hide List Hall for Sale"
        );
        assert_eq!(clan_hall_teleport_destinations(teleport_region_for_hall(&bandits), 2).len(), 9);
        assert_eq!(
            evaluate_clan_hall_teleport(true, true, 1, "Gludio", 1).unwrap().fee,
            0
        );
        assert_eq!(
            evaluate_clan_hall_teleport(true, true, 1, "Gludio", 9),
            Err("invalid_destination")
        );
        let roa = evaluate_clan_hall_teleport(true, true, 2, "Gludio", 9).unwrap();
        assert_eq!((roa.x, roa.y, roa.z, roa.fee), (-41055, 122647, -2889, 500));
        // Restore Auctioneer talk for subsequent auction steps.
        set_talk(&mut state, 1, auc_obj, AUCTIONEER_NPC_ID);

        // Negative control: out-of-range days (0 and 999) rejected.
        handle_bypass_clan_hall(
            &runtime,
            &mut state,
            1,
            &["clan-hall", "open", &def.id.to_string(), "0"],
            &mut out,
        );
        assert!(runtime.store.lock().unwrap().clan_hall_by_id(def.id).is_none());

        // Seed hall as idle unowned (state 0), then open auction cleanly (positive control).
        {
            let mut st = runtime.store.lock().unwrap();
            let mut row = ensure_hall_row(&mut st, &def).unwrap();
            row.state = 0;
            st.upsert_clan_hall(&row).unwrap();
        }
        handle_bypass_clan_hall(
            &runtime,
            &mut state,
            1,
            &["clan-hall", "open", &def.id.to_string(), "7"],
            &mut out,
        );
        assert_eq!(runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap().state, 1);
        // Tick never puts contestable halls into auction state (while auctionable halls run normally).
        let prev_next_tick = state.sim.next_clan_hall_tick_ms;
        state.sim.next_clan_hall_tick_ms = 0;
        assert!(tick_clan_halls(&runtime.world_data, &runtime.store, &mut state, 1_700_000_000_000));
        for contestable_id in [21_i64, 34, 35] {
            assert!(runtime.store.lock().unwrap().clan_hall_by_id(contestable_id).is_none());
        }
        state.sim.next_clan_hall_tick_ms = prev_next_tick;

        // Negative control: Lv1 clan cannot bid.
        out.clear();
        place_bid(&runtime, &mut state, 1, def.id, def.minimum_bid, now_sec, &mut out);
        assert!(runtime.store.lock().unwrap().clan_hall_bids(def.id).is_empty());

        // Raise clan_a to Lv2; positive control: bid accepted across split stacks.
        runtime.store.lock().unwrap().set_clan_level(clan_a, 2).unwrap();
        let bid_a = def.minimum_bid;
        out.clear();
        place_bid(&runtime, &mut state, 1, def.id, bid_a, now_sec, &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_hall_bids(def.id).len(), 1);
        assert_eq!(total_character_adena(&runtime.store.lock().unwrap(), leader_a), def.minimum_bid * 2);

        // Cancel bid refunds 90% and keeps 10% fee.
        out.clear();
        cancel_bid(&runtime, &mut state, 1, def.id, &mut out);
        let (expected_refund, _) = clan_hall_cancel_refund(bid_a);
        assert_eq!(
            total_character_adena(&runtime.store.lock().unwrap(), leader_a),
            def.minimum_bid * 2 + expected_refund
        );

        // Competing bids: clan_b wins higher bid, clan_a MUST be refunded in full.
        let a_before_bid = total_character_adena(&runtime.store.lock().unwrap(), leader_a);
        place_bid(&runtime, &mut state, 1, def.id, def.minimum_bid, now_sec, &mut out);
        place_bid(&runtime, &mut state, 2, def.id, def.minimum_bid + 100, now_sec + 1, &mut out);

        // Bidding clan cannot dissolve.
        out.clear();
        super::super::clan::handle_bypass_clan(&runtime, &mut state, 2, &["clan", "dissolve"], &mut out);
        assert!(runtime.store.lock().unwrap().clan_by_id(clan_b).is_some());

        // Force auction expiry and tick settlement -> clan_b owns hall, clan_a refunded.
        let end_ms = {
            let mut st = runtime.store.lock().unwrap();
            let mut row = st.clan_hall_by_id(def.id).unwrap();
            row.auction_end_at = now_sec - 10;
            st.upsert_clan_hall(&row).unwrap();
            (now_sec + 5) * 1000
        };
        state.sim.next_clan_hall_tick_ms = 0;
        tick_clan_halls(&runtime.world_data, &runtime.store, &mut state, end_ms);
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(st.clan_hall_by_id(def.id).unwrap().owner_clan_id, clan_b);
            assert_eq!(total_character_adena(&st, leader_a), a_before_bid, "loser must be refunded");
            assert_eq!(clan_hall_restart_coords(&runtime.world_data, &st, clan_b), Some(def.spawn));
            assert_eq!(clan_hall_restart_coords(&runtime.world_data, &st, clan_a), None);
        }

        // Manager/door checks: non-owner rejected, owner allowed.
        set_talk(&mut state, 1, mgr_obj, def.manager_ids[0]);
        set_talk(&mut state, 2, mgr_obj, def.manager_ids[0]);
        toggle_door(&runtime, &mut state, 1, def.id, &mut out);
        assert!(!runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap().door_open);
        toggle_door(&runtime, &mut state, 2, def.id, &mut out);
        assert!(runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap().door_open);

        // Function set: overdue (now_sec >= service_due_at) rejected, active paid service allowed
        // with advance 1/2/3/7-day billing recorded in `clan_hall_functions`.
        let valid_hp = l2_clan_core::clan_hall::clan_hall_grade_levels(def.grade, "hp")[0];
        let (hp_fee, hp_days) =
            l2_clan_core::clan_hall::clan_hall_function_billing_spec("hp", valid_hp)
                .expect("hp billing spec");
        let b_before_func = total_character_adena(&runtime.store.lock().unwrap(), leader_b);
        set_function(&runtime, &mut state, 2, def.id, "hp", valid_hp, now_sec + WEEK_SEC + 10, &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap().hp_level, 0);
        set_function(&runtime, &mut state, 2, def.id, "hp", valid_hp, now_sec + 10, &mut out);
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(st.clan_hall_by_id(def.id).unwrap().hp_level, valid_hp);
            assert_eq!(
                total_character_adena(&st, leader_b),
                b_before_func - hp_fee,
                "set_function must charge advance fee immediately"
            );
            let funcs = st.fetch_clan_hall_functions(def.id).unwrap();
            assert_eq!(funcs.len(), 1);
            assert_eq!(funcs[0].kind, "hp");
            assert_eq!(funcs[0].level, valid_hp);
            assert_eq!(funcs[0].lease, hp_fee);
            assert_eq!(funcs[0].period_days, hp_days);
            assert_eq!(funcs[0].end_time, now_sec + 10 + hp_days * DAY_SEC);
        }

        // Player-listed sale -> bidder places bid -> cancel_sale refunds bidder & enforces 7-day lockout.
        let b_before_sell = total_character_adena(&runtime.store.lock().unwrap(), leader_b);
        list_for_sale(&runtime, &mut state, 2, def.id, def.minimum_bid, 7, now_sec, &mut out);
        assert_eq!(
            total_character_adena(&runtime.store.lock().unwrap(), leader_b),
            b_before_sell - def.weekly_rent,
            "listing deposit must be deducted"
        );
        set_talk(&mut state, 1, auc_obj, AUCTIONEER_NPC_ID);
        let a_before_cancel_sale = total_character_adena(&runtime.store.lock().unwrap(), leader_a);
        place_bid(&runtime, &mut state, 1, def.id, def.minimum_bid, now_sec + 2, &mut out);
        cancel_sale(&runtime, &mut state, 2, def.id, now_sec + 3, &mut out);
        assert_eq!(
            total_character_adena(&runtime.store.lock().unwrap(), leader_a),
            a_before_cancel_sale,
            "cancel_sale must refund all active bidders"
        );
        assert_eq!(runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap().state, 0);
        list_for_sale(&runtime, &mut state, 2, def.id, def.minimum_bid, 7, now_sec + 100, &mut out);
        assert_eq!(runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap().state, 0);

        // Player-listed sale settles to winner -> seller receives winning bid + deposit.
        let seller_before = total_character_adena(&runtime.store.lock().unwrap(), leader_b);
        list_for_sale(&runtime, &mut state, 2, def.id, def.minimum_bid, 7, now_sec + WEEK_SEC + 10, &mut out);
        place_bid(&runtime, &mut state, 1, def.id, def.minimum_bid, now_sec + WEEK_SEC + 11, &mut out);
        {
            let mut st = runtime.store.lock().unwrap();
            let mut row = st.clan_hall_by_id(def.id).unwrap();
            row.auction_end_at = now_sec + WEEK_SEC + 12;
            st.upsert_clan_hall(&row).unwrap();
        }
        state.sim.next_clan_hall_tick_ms = 0;
        tick_clan_halls(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            (now_sec + WEEK_SEC + 20) * 1000,
        );
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(st.clan_hall_by_id(def.id).unwrap().owner_clan_id, clan_a);
            assert_eq!(
                total_character_adena(&st, leader_b),
                seller_before + def.minimum_bid,
                "seller must receive win_amt + deposit back (net +win_amt)"
            );
        }

        // Grace-week timing: 10 ticks within 1 hour increment cost_fail ONLY ONCE (no 8-minute repo).
        {
            let mut st = runtime.store.lock().unwrap();
            let adena = total_character_adena(&st, leader_a);
            let cur_row = st.clan_hall_by_id(def.id).unwrap();
            st.collect_clan_hall_rent_atomic(leader_a, adena, &cur_row)
                .unwrap();
            let mut row = st.clan_hall_by_id(def.id).unwrap();
            row.rent_due_at = now_sec + WEEK_SEC + 30;
            row.next_rent_retry_at = 0;
            st.upsert_clan_hall(&row).unwrap();
        }
        for step in 0..10 {
            state.sim.next_clan_hall_tick_ms = 0;
            tick_clan_halls(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                (now_sec + WEEK_SEC + 35 + step * 60) * 1000,
            );
        }
        {
            let row = runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap();
            assert_eq!(row.owner_clan_id, clan_a, "grace week must not collapse to 8 minutes");
            assert_eq!(row.cost_fail, 1, "cost_fail increments at most once per day");
        }

        // Advancing past grace week repossesses hall and clears functions.
        state.sim.next_clan_hall_tick_ms = 0;
        tick_clan_halls(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            (now_sec + WEEK_SEC * 2 + 100) * 1000,
        );
        let after = runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap();
        assert_eq!(after.owner_clan_id, 0);
        assert_eq!(after.hp_level, 0);

        // Restart routing location==1 (clan hall): positive when owned, negative when not owned or under active siege.
        assert!(!l2_world_data::restart::resolve_restart_location(1, false, false, false, false, false, false, false).accepted);
        assert!(l2_world_data::restart::resolve_restart_location(1, false, true, false, false, false, false, false).accepted);
        assert!(!l2_world_data::restart::resolve_restart_location(1, true, true, false, false, false, false, false).accepted);
    }

    #[test]
    fn clan_hall_payout_overflows_i32_max_stack_cleanly_and_no_sale_returns_player_hall_idle() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("clan_hall_overflow");
        let def = runtime.world_data.clan_halls[0].clone();
        let mut state = runtime.state.lock().unwrap();
        let seller = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            1,
            "headless-account-1",
            "HeadlessOverA",
            50,
        );
        let buyer = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            2,
            "headless-account-2",
            "HeadlessOverB",
            50,
        );
        let (seller_clan, buyer_clan) = {
            let mut st = runtime.store.lock().unwrap();
            let s = st.create_clan("OverSeller", seller).unwrap();
            let b = st.create_clan("OverBuyer", buyer).unwrap();
            st.set_clan_level(s.id, 3).unwrap();
            st.set_clan_level(b.id, 3).unwrap();
            // Seller holds (i32::MAX - 10) in a single Adena stack; payout of 1_000 must split cleanly.
            st.insert_adena_stack_for_test(seller, i64::from(i32::MAX) - 10);
            let mut row = ensure_hall_row(&mut st, &def).unwrap();
            row.owner_clan_id = s.id;
            row.state = 1;
            row.auction_end_at = 1_700_000_000;
            row.deposit = 200;
            st.upsert_clan_hall(&row).unwrap();
            st.upsert_clan_hall_bid(def.id, b.id, 800, 1_699_999_990).unwrap();
            (s.id, b.id)
        };

        state.sim.next_clan_hall_tick_ms = 0;
        tick_clan_halls(&runtime.world_data, &runtime.store, &mut state, 1_700_000_010_000);
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(st.clan_hall_by_id(def.id).unwrap().owner_clan_id, buyer_clan);
            assert_eq!(
                total_character_adena(&st, seller),
                i64::from(i32::MAX) - 10 + 1_000,
                "seller payout must overflow into a new Adena stack without error"
            );
            let seller_ch = st.character_by_id(seller).unwrap();
            assert!(
                seller_ch.items.iter().filter(|i| i.self_id == ADENA_ITEM_ID).all(|i| i.amount <= i64::from(i32::MAX)),
                "every Adena stack row must remain <= i32::MAX"
            );
        }

        // Player-owned hall with zero bids on expiry must return to state=0 (idle owned), not loop state=1.
        {
            let mut st = runtime.store.lock().unwrap();
            let mut row = st.clan_hall_by_id(def.id).unwrap();
            row.owner_clan_id = seller_clan;
            row.state = 1;
            row.auction_end_at = 1_700_000_020;
            row.deposit = 500;
            st.upsert_clan_hall(&row).unwrap();
        }
        state.sim.next_clan_hall_tick_ms = 0;
        tick_clan_halls(&runtime.world_data, &runtime.store, &mut state, 1_700_000_030_000);
        let after = runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap();
        assert_eq!(after.owner_clan_id, seller_clan);
        assert_eq!(after.state, 0, "player-listed no-sale must return to idle owned state");
        assert_eq!(after.auction_end_at, 0);
        assert_eq!(after.deposit, 0);
    }

    #[test]
    fn clan_hall_multi_bid_guard_regen_html_and_exp_restore() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("clan_hall_multibid");
        assert!(runtime.world_data.clan_halls.len() >= 2);
        let def_a = runtime.world_data.clan_halls[0].clone();
        let def_b = runtime.world_data.clan_halls[1].clone();
        let mut state = runtime.state.lock().unwrap();
        let leader = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "HeadlessBidA",
            50,
        );
        let clan_id = {
            let mut st = runtime.store.lock().unwrap();
            let c = st.create_clan("MultiBidClan", leader).unwrap();
            st.set_clan_level(c.id, 3).unwrap();
            st.insert_adena_stack_for_test(leader, def_a.minimum_bid + def_b.minimum_bid * 2);
            let mut row_a = ensure_hall_row(&mut st, &def_a).unwrap();
            row_a.state = 1;
            row_a.auction_end_at = 1_700_086_400;
            st.upsert_clan_hall(&row_a).unwrap();
            let mut row_b = ensure_hall_row(&mut st, &def_b).unwrap();
            row_b.state = 1;
            row_b.auction_end_at = 1_700_086_400;
            st.upsert_clan_hall(&row_b).unwrap();
            c.id
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = clan_id;
        let auc_obj = 776709u32;
        let mgr_obj = 1285109u32;
        spawn_talk_npc(&runtime, &mut state, auc_obj, AUCTIONEER_NPC_ID);
        spawn_talk_npc(&runtime, &mut state, mgr_obj, def_a.manager_ids[0]);
        set_talk(&mut state, 1, auc_obj, AUCTIONEER_NPC_ID);
        let mut out = Vec::new();

        // First bid succeeds; second hall bid rejected; raising first hall bid succeeds.
        place_bid(&runtime, &mut state, 1, def_a.id, def_a.minimum_bid, 1_700_000_000, &mut out);
        assert!(runtime.store.lock().unwrap().clan_hall_bid_for_clan(def_a.id, clan_id).is_some());
        place_bid(&runtime, &mut state, 1, def_b.id, def_b.minimum_bid, 1_700_000_001, &mut out);
        assert!(
            runtime.store.lock().unwrap().clan_hall_bid_for_clan(def_b.id, clan_id).is_none(),
            "clan must not hold active bids on multiple halls"
        );
        place_bid(&runtime, &mut state, 1, def_a.id, def_a.minimum_bid + 100, 1_700_000_002, &mut out);
        assert_eq!(
            runtime.store.lock().unwrap().clan_hall_bid_for_clan(def_a.id, clan_id).unwrap().amount,
            def_a.minimum_bid + 100
        );

        // Assign hall A to clan with HP/MP/EXP functions and check bounds-gated regen & HTML & EXP restore.
        let hp_lvl = l2_clan_core::clan_hall::clan_hall_grade_levels(def_a.grade, "hp")[0];
        let mp_lvl = l2_clan_core::clan_hall::clan_hall_grade_levels(def_a.grade, "mp")[0];
        let exp_lvl = l2_clan_core::clan_hall::clan_hall_grade_levels(def_a.grade, "exp")[0];
        {
            let mut st = runtime.store.lock().unwrap();
            let mut row = st.clan_hall_by_id(def_a.id).unwrap();
            row.owner_clan_id = clan_id;
            row.state = 0;
            row.hp_level = hp_lvl;
            row.mp_level = mp_lvl;
            row.exp_level = exp_lvl;
            st.upsert_clan_hall(&row).unwrap();
            assert_eq!(
                clan_hall_regen_multipliers_for_actor(
                    &runtime.world_data,
                    &st,
                    clan_id,
                    def_a.spawn.0,
                    def_a.spawn.1,
                    def_a.spawn.2,
                    1_700_000_000
                ),
                (1.0 + hp_lvl as f64 / 100.0, 1.0 + mp_lvl as f64 / 100.0)
            );
            assert_eq!(
                clan_hall_regen_multipliers_for_actor(
                    &runtime.world_data,
                    &st,
                    clan_id,
                    def_a.spawn.0 + 50_000,
                    def_a.spawn.1 + 50_000,
                    def_a.spawn.2,
                    1_700_000_000
                ),
                (1.0, 1.0)
            );
            assert_eq!(clan_hall_exp_restore_pct(&st, clan_id, 1_700_000_000), exp_lvl);

            // Overdue service_due_at disables regen multipliers and EXP restore immediately.
            row.service_due_at = 1_699_999_999;
            st.upsert_clan_hall(&row).unwrap();
            assert_eq!(
                clan_hall_regen_multipliers_for_actor(
                    &runtime.world_data,
                    &st,
                    clan_id,
                    def_a.spawn.0,
                    def_a.spawn.1,
                    def_a.spawn.2,
                    1_700_000_000
                ),
                (1.0, 1.0)
            );
            assert_eq!(clan_hall_exp_restore_pct(&st, clan_id, 1_700_000_000), 0);
            row.service_due_at = 0;
            st.upsert_clan_hall(&row).unwrap();
        }

        // Manager NPC HTML displays HP mult, MP mult, and EXP restore %.
        out.clear();
        assert!(on_npc_talk_clan_hall(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            mgr_obj,
            def_a.manager_ids[0],
            &mut out
        ));
        let html = out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(1, framed) => {
                    let body = l2_c4_protocol::framing::unframe_body(framed).ok()?;
                    (body.first() == Some(&0x0f))
                        .then(|| {
                            let mut r = l2_c4_protocol::wire::PacketReader::new(body);
                            let _ = r.read_d().ok()?;
                            r.read_s().ok()
                        })
                        .flatten()
                }
                _ => None,
            })
            .next()
            .expect("manager HTML");
        assert!(html.contains(&format!("HP Regen x{:.2}", 1.0 + hp_lvl as f64 / 100.0)), "html={html}");
        assert!(html.contains(&format!("MP Regen x{:.2}", 1.0 + mp_lvl as f64 / 100.0)), "html={html}");
        assert!(html.contains(&format!("EXP Restore {exp_lvl}%")), "html={html}");
        // Owner sees Clan Warehouse links only (no personal warehouse links).
        assert!(html.contains("bypass -h warehouse clan-deposit"), "owner html={html}");
        assert!(html.contains("bypass -h warehouse clan-withdraw"), "owner html={html}");
        assert!(!html.contains("bypass -h warehouse deposit"), "CH manager must not show personal deposit: {html}");
        assert!(!html.contains("bypass -h warehouse withdraw"), "CH manager must not show personal withdraw: {html}");

        // Non-owner does not see Clan Warehouse or personal warehouse links.
        let other_leader_view = {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account("headless_ch_no", "pw").unwrap();
            let other_leader = st
                .create_character(NewCharacterSpec {
                    username: "headless_ch_no".to_string(),
                    name: "NonOwnerLead".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 20,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 50.0,
                    max_mp: 50.0,
                    cp: 50.0,
                    max_cp: 50.0,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            let _ = st.create_clan("OtherNonOwner", other_leader.id).unwrap();
            let rec = st.character_by_id(other_leader.id).unwrap();
            build_user_info_and_view(&rec, &runtime.world_data, 0).1
        };
        let non_owner_conn = 99u64;
        let mut s_no = ConnSession::new([0u8; 8]);
        s_no.phase = ConnPhase::InWorld;
        s_no.actor = Some(other_leader_view);
        state.sessions.insert(non_owner_conn, s_no);
        out.clear();
        assert!(on_npc_talk_clan_hall(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            non_owner_conn,
            mgr_obj,
            def_a.manager_ids[0],
            &mut out
        ));
        let non_owner_html = out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(99, framed) => {
                    let body = l2_c4_protocol::framing::unframe_body(framed).ok()?;
                    (body.first() == Some(&0x0f))
                        .then(|| {
                            let mut r = l2_c4_protocol::wire::PacketReader::new(body);
                            let _ = r.read_d().ok()?;
                            r.read_s().ok()
                        })
                        .flatten()
                }
                _ => None,
            })
            .next()
            .expect("non-owner manager HTML");
        state.sessions.remove(&non_owner_conn);
        assert!(!non_owner_html.contains("bypass -h warehouse clan-deposit"), "non-owner must not see clan deposit: {non_owner_html}");
        assert!(!non_owner_html.contains("bypass -h warehouse clan-withdraw"), "non-owner must not see clan withdraw: {non_owner_html}");
        assert!(!non_owner_html.contains("bypass -h warehouse deposit"), "non-owner must not see personal deposit: {non_owner_html}");
        assert!(!non_owner_html.contains("bypass -h warehouse withdraw"), "non-owner must not see personal withdraw: {non_owner_html}");

        // Verify all 30 C4 Clan Hall Manager NPC IDs are loaded and unique.
        let mut mgr_ids: Vec<u32> = runtime
            .world_data
            .clan_halls
            .iter()
            .flat_map(|h| h.manager_ids.iter().copied())
            .collect();
        mgr_ids.sort_unstable();
        mgr_ids.dedup();
        assert_eq!(mgr_ids.len(), 30, "expected 30 unique C4 clan hall managers");
        assert!(mgr_ids.contains(&12562) && mgr_ids.contains(&12844) && mgr_ids.contains(&12887));
        for id in (12833..=12837)
            .chain(12846..=12854)
            .chain(12861..=12863)
            .chain(12889..=12898)
        {
            assert!(mgr_ids.contains(&id), "missing CH manager {id}");
        }
    }

    #[test]
    fn clan_hall_regen_movement_restart_arena_and_expired_dissolve_guards() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("clan_hall_r1_fixes");
        assert!(runtime.world_data.clan_halls.len() >= 2);
        let def_a = runtime.world_data.clan_halls[0].clone();
        let def_b = runtime.world_data.clan_halls[1].clone();
        let hp_lvl = l2_clan_core::clan_hall::clan_hall_grade_levels(def_a.grade, "hp")[0];
        let mp_lvl = l2_clan_core::clan_hall::clan_hall_grade_levels(def_a.grade, "mp")[0];
        let exp_lvl = l2_clan_core::clan_hall::clan_hall_grade_levels(def_a.grade, "exp")[0];
        let exp_hp_mul = 1.0 + hp_lvl as f64 / 100.0;
        let exp_mp_mul = 1.0 + mp_lvl as f64 / 100.0;

        let mut state = runtime.state.lock().unwrap();
        let lead_a = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "HallOwnerA",
            20,
        );
        let lead_b = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            2,
            "headless_2",
            "HallWinnerB",
            20,
        );
        let lead_c = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            3,
            "headless_3",
            "HallExpireC",
            20,
        );
        let (clan_a, clan_b, clan_c) = {
            let mut st = runtime.store.lock().unwrap();
            let ca = st.create_clan("HallClanA", lead_a).unwrap();
            st.set_clan_level(ca.id, 3).unwrap();
            let cb = st.create_clan("HallClanB", lead_b).unwrap();
            st.set_clan_level(cb.id, 3).unwrap();
            let cc = st.create_clan("HallClanC", lead_c).unwrap();
            st.set_clan_level(cc.id, 3).unwrap();
            st.insert_adena_stack_for_test(lead_c, def_b.minimum_bid + 50_000);
            let mut row_a = ensure_hall_row(&mut st, &def_a).unwrap();
            row_a.owner_clan_id = ca.id;
            row_a.state = 0;
            row_a.hp_level = hp_lvl;
            row_a.mp_level = mp_lvl;
            row_a.exp_level = exp_lvl;
            row_a.rent_due_at = i64::MAX / 2;
            row_a.service_due_at = i64::MAX / 2;
            st.upsert_clan_hall(&row_a).unwrap();
            let mut row_b = ensure_hall_row(&mut st, &def_b).unwrap();
            row_b.state = 1;
            row_b.auction_end_at = 1_700_086_400;
            st.upsert_clan_hall(&row_b).unwrap();
            (ca.id, cb.id, cc.id)
        };
        for (cid, clan_id) in [(1, clan_a), (2, clan_b), (3, clan_c)] {
            let a = state.sessions.get_mut(&cid).unwrap().actor.as_mut().unwrap();
            a.clan_id = clan_id;
            a.hp_condition_thresholds.clear();
        }
        hydrate_clan_hall_regen_zones(
            &runtime.world_data,
            &runtime.store,
            &mut state.sim.clan_hall_regen_zones,
        );

        let (base_hp_r, base_mp_r, base_cp_r) = {
            let a = state.sessions[&1].actor.as_ref().unwrap();
            (a.hp_regen_per_s, a.mp_regen_per_s, a.cp_regen_per_s)
        };
        let _ = state.hot_world.set_regen(
            lead_a as u32,
            base_hp_r as f32,
            base_mp_r as f32,
            base_cp_r as f32,
        );

        // 1. Movement into & out of hall refreshes hot_world regen directly via cache.
        let _ = state.hot_world.set_position(
            lead_a as u32,
            def_a.spawn.0 as f32,
            def_a.spawn.1 as f32,
            def_a.spawn.2 as f32,
        );
        refresh_online_clan_hall_regen_from_cache(&mut state);
        let (in_hp_r, in_mp_r, _) = state.hot_world.get_regen(lead_a as u32).unwrap();
        assert!((in_hp_r - (base_hp_r * exp_hp_mul) as f32).abs() < 1e-3);
        assert!((in_mp_r - (base_mp_r * exp_mp_mul) as f32).abs() < 1e-3);
        let _ = state.hot_world.set_position(
            lead_a as u32,
            (def_a.spawn.0 + 50_000) as f32,
            (def_a.spawn.1 + 50_000) as f32,
            def_a.spawn.2 as f32,
        );
        refresh_online_clan_hall_regen_from_cache(&mut state);
        let (out_hp_r, out_mp_r, _) = state.hot_world.get_regen(lead_a as u32).unwrap();
        assert!((out_hp_r - base_hp_r as f32).abs() < 1e-3);
        assert!((out_mp_r - base_mp_r as f32).abs() < 1e-3);

        // 2. Expired-but-unfinalized dissolve blocks place_bid; defensive finalize refunds residual bids & frees hall.
        state.sim.epoch_origin_ms = 1_700_000_000_000;
        let now_epoch = state.epoch_now_ms();
        {
            let mut st = runtime.store.lock().unwrap();
            st.schedule_clan_dissolve(
                clan_c,
                lead_c,
                now_epoch - 10 * 86_400_000,
                now_epoch - 1_000,
                now_epoch + 3 * 86_400_000,
            )
            .unwrap()
            .unwrap();
        }
        let auc_obj = 776711u32;
        spawn_talk_npc(&runtime, &mut state, auc_obj, AUCTIONEER_NPC_ID);
        set_talk(&mut state, 3, auc_obj, AUCTIONEER_NPC_ID);
        let mut out = Vec::new();
        place_bid(&runtime, &mut state, 3, def_b.id, def_b.minimum_bid, 1_700_000_000, &mut out);
        assert!(runtime.store.lock().unwrap().clan_hall_bid_for_clan(def_b.id, clan_c).is_none());
        // Insert a residual bid row directly alongside a stale PendingHot Adena write,
        // and verify finalize_expired_dissolving_clans refunds the bid, clears self.pending,
        // and survives a subsequent flush_hot_wal() without overwriting the refund.
        let adena_before = {
            let mut st = runtime.store.lock().unwrap();
            let b_before = total_character_adena(&st, lead_c);
            let adena_item_id = st
                .character_by_id(lead_c)
                .unwrap()
                .items
                .iter()
                .find(|it| it.self_id == ADENA_ITEM_ID)
                .unwrap()
                .id;
            st.record_item_amount(lead_c, adena_item_id, b_before, false)
                .unwrap();
            st.upsert_clan_hall_bid(def_b.id, clan_c, 12_345, 1_700_000_000).unwrap();
            b_before
        };
        let finalized = runtime
            .store
            .lock()
            .unwrap()
            .finalize_expired_dissolving_clans(now_epoch)
            .unwrap();
        assert!(finalized.iter().any(|f| f.clan_id == clan_c));
        {
            let mut st = runtime.store.lock().unwrap();
            let _ = st.flush_hot_wal();
            assert!(st.clan_hall_bid_for_clan(def_b.id, clan_c).is_none());
            assert_eq!(total_character_adena(&st, lead_c), adena_before + 12_345);
        }

        // 3. Auction settlement refreshes regen for BOTH prev_owner (drops to 1.0x) and winner (gains multiplier).
        let _ = state.hot_world.set_position(
            lead_a as u32,
            def_a.spawn.0 as f32,
            def_a.spawn.1 as f32,
            def_a.spawn.2 as f32,
        );
        let _ = state.hot_world.set_position(
            lead_b as u32,
            def_a.spawn.0 as f32,
            def_a.spawn.1 as f32,
            def_a.spawn.2 as f32,
        );
        refresh_online_clan_hall_regen_from_cache(&mut state);
        {
            let mut st = runtime.store.lock().unwrap();
            let mut row = st.clan_hall_by_id(def_a.id).unwrap();
            row.state = 1;
            row.auction_end_at = (now_epoch / 1000) - 10;
            st.upsert_clan_hall(&row).unwrap();
            st.upsert_clan_hall_bid(def_a.id, clan_b, def_a.minimum_bid + 1, (now_epoch / 1000) - 60)
                .unwrap();
        }
        state.sim.next_clan_hall_tick_ms = 0;
        assert!(tick_clan_halls(&runtime.world_data, &runtime.store, &mut state, now_epoch));
        let (b_base_hp_r, b_base_mp_r) = {
            let a = state.sessions[&2].actor.as_ref().unwrap();
            (a.hp_regen_per_s, a.mp_regen_per_s)
        };
        assert!((state.hot_world.get_regen(lead_a as u32).unwrap().0 - base_hp_r as f32).abs() < 1e-3);
        assert!((state.hot_world.get_regen(lead_b as u32).unwrap().0 - (b_base_hp_r * exp_hp_mul) as f32).abs() < 1e-3);
        assert!((state.hot_world.get_regen(lead_b as u32).unwrap().1 - (b_base_mp_r * exp_mp_mul) as f32).abs() < 1e-3);

        // 4. Arena-duel death with location=1 does NOT trigger CH EXP restoration.
        let exp_lv20 = runtime
            .world_data
            .static_world
            .experience()
            .exp_for_level(20)
            .unwrap() as i64;
        let exp_lost = 20_000i64;
        let exp_after_death = exp_lv20 - exp_lost;
        {
            let mut st = runtime.store.lock().unwrap();
            let _ = st.record_experience(lead_b, 19, exp_after_death, 0, true);
            st.apply_death_experience(&crate::persistence::DeathExperienceApplySpec {
                character_id: lead_b,
                level: 19,
                exp_before_death: exp_lv20,
                exp_lost,
                exp_after_death,
                death_context: "arena".to_string(),
                penalty_applied_at: now_epoch,
                sp: None,
                karma: None,
            })
            .unwrap();
        }
        let b_snap = state.hot_world.get_entity(lead_b as u32).unwrap();
        let _ = state.hot_world.set_flags(lead_b as u32, b_snap.flags & !FLAG_ALIVE);
        let _ = state.hot_world.set_vitals(lead_b as u32, 0.0, b_snap.max_hp, b_snap.mp, b_snap.max_mp, b_snap.cp, b_snap.max_cp);
        state.arena_duel = Some(super::super::arena::ActiveArenaDuel {
            state: l2_hot_world_core::arena::ArenaDuelState::Fighting,
            player_id: lead_b as u32,
            char_id: lead_b,
            opponent_id: 999_999,
            opponent_name: "DuelBot".to_string(),
            opponent_level: 20,
            opponent_class_id: 0,
            opponent_race: 0,
            opponent_sex: 0,
            opponent_max_hp: 100.0,
            opponent_max_mp: 100.0,
            opponent_max_cp: 100.0,
            opponent_cp: 100.0,
            entered_arena: true,
            prepared_at_ms: 0,
            buff_mode: super::super::arena::ArenaBuffMode::None,
            arena_death: true,
            return_pos: None,
        });
        out.clear();
        runtime.on_restart_point(&mut state, 2, 1, &mut out);
        assert_eq!(
            runtime.store.lock().unwrap().character_by_id(lead_b).unwrap().exp,
            exp_after_death,
            "arena-duel release with location=1 must not restore CH EXP"
        );

        // 5. Non-arena CH restart restores lost level/EXP, preserves recomputed max_hp/max_mp
        //    across DB/hot_world/UserInfo (single post-revive UserInfo, zero premature hp=0 UserInfo),
        //    and refreshes CH regen multiplier even with empty hp_condition_thresholds.
        let (old_max_hp, old_max_mp) = {
            let mut st = runtime.store.lock().unwrap();
            let ch_lv19 = st.character_by_id(lead_b).unwrap();
            let stale_hp = ch_lv19.max_hp - 150.0;
            let stale_mp = ch_lv19.max_mp - 80.0;
            let _ = st.record_vitals(lead_b, 0.0, stale_hp, stale_mp, stale_mp, 0.0, false);
            let _ = st.record_experience(lead_b, 19, exp_after_death, 0, true);
            st.apply_death_experience(&crate::persistence::DeathExperienceApplySpec {
                character_id: lead_b,
                level: 19,
                exp_before_death: exp_lv20,
                exp_lost,
                exp_after_death,
                death_context: "pve".to_string(),
                penalty_applied_at: now_epoch + 1,
                sp: None,
                karma: None,
            })
            .unwrap();
            (stale_hp, stale_mp)
        };
        let b_snap2 = state.hot_world.get_entity(lead_b as u32).unwrap();
        let _ = state.hot_world.set_flags(lead_b as u32, b_snap2.flags & !FLAG_ALIVE);
        let _ = state.hot_world.set_position(
            lead_b as u32,
            (def_a.spawn.0 + 40_000) as f32,
            (def_a.spawn.1 + 40_000) as f32,
            def_a.spawn.2 as f32,
        );
        let _ = state.hot_world.set_vitals(
            lead_b as u32,
            0.0,
            old_max_hp as f32,
            old_max_mp as f32,
            old_max_mp as f32,
            b_snap2.cp,
            b_snap2.max_cp,
        );
        let _ = state.hot_world.set_regen(lead_b as u32, b_base_hp_r as f32, b_base_mp_r as f32, 1.0);
        out.clear();
        runtime.on_restart_point(&mut state, 2, 1, &mut out);
        let b_after_ch = runtime.store.lock().unwrap().character_by_id(lead_b).unwrap();
        assert!(b_after_ch.exp > exp_after_death, "CH restart must restore lost EXP");
        let b_hot = state.hot_world.get_entity(lead_b as u32).unwrap();
        assert!(
            b_hot.max_hp > old_max_hp as f32,
            "recomputed max_hp must replace stale pre-restore cap (got {} vs old {})",
            b_hot.max_hp,
            old_max_hp
        );
        assert!(
            b_hot.max_mp > old_max_mp as f32,
            "recomputed max_mp must replace stale pre-restore cap (got {} vs old {})",
            b_hot.max_mp,
            old_max_mp
        );
        assert!(
            (state.hot_world.get_regen(lead_b as u32).unwrap().0 - (state.sessions[&2].actor.as_ref().unwrap().hp_regen_per_s * exp_hp_mul) as f32).abs() < 1e-2,
            "CH restart must apply hall HP regen multiplier without hp_condition_thresholds"
        );
        assert!(
            !out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(2, framed) if l2_c4_protocol::framing::unframe_body(framed).ok().is_some_and(|b| b.first() == Some(&0x04)))),
            "UserInfo must not be emitted before Appearing (0x30)"
        );
        runtime.on_appeared(&mut state, 2, &mut out);
        let user_infos: Vec<Vec<u8>> = out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(2, framed) => {
                    let body = l2_c4_protocol::framing::unframe_body(framed).ok()?;
                    (body.first() == Some(&0x04)).then(|| body.to_vec())
                }
                _ => None,
            })
            .collect();
        assert_eq!(user_infos.len(), 1, "must emit exactly one post-revive UserInfo (no premature hp=0 UserInfo)");
    }

    #[test]
    fn clan_hall_door_aoi_emits_0x4c_and_owner_toggle_emits_0x4d() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("clan_hall_doors");
        let def = runtime
            .world_data
            .clan_halls
            .iter()
            .find(|h| h.id == 44)
            .expect("Giran hall 44 present")
            .clone();
        let manager_npc_id = def.manager_ids[0];
        let mut state = runtime.state.lock().unwrap();
        let mgr_oid = 900_444u32;
        spawn_talk_npc(&runtime, &mut state, mgr_oid, manager_npc_id);
        {
            let ws = &mut *state;
            hydrate_clan_hall_doors(
                &runtime.world_data,
                &runtime.store,
                &mut ws.npc_world,
                &mut ws.geodata,
            );
        }
        assert!(!state.npc_world.clan_hall_doors.is_empty());

        let owner_id = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            1,
            "headless-ch-own",
            "HeadlessChOwn",
            50,
        );
        let non_owner_id = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            2,
            "headless-ch-no",
            "HeadlessChNo",
            50,
        );
        let owner_clan = {
            let mut st = runtime.store.lock().unwrap();
            let clan = st.create_clan("DoorClan", owner_id).unwrap();
            st.set_clan_level(clan.id, 3).unwrap();
            let mut row = ensure_hall_row(&mut st, &def).unwrap();
            row.owner_clan_id = clan.id;
            row.state = 0;
            row.door_open = false;
            st.upsert_clan_hall(&row).unwrap();
            clan.id
        };
        if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.clan_id = owner_clan;
        }
        let _ = non_owner_id;
        set_talk(&mut state, 1, mgr_oid, manager_npc_id);
        set_talk(&mut state, 2, mgr_oid, manager_npc_id);

        // AOI enter emits DoorInfo (0x4c) for Giran CH door 22220012.
        let mut mgr_out = Vec::new();
        sync_clan_hall_door_aoi(&mut state, 1, 83_618.0, 145_382.0, -3_360.0, 3200.0, &mut mgr_out);
        let saw_door_info = mgr_out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(1, raw) if raw.len() >= 11 => {
                raw[2] == 0x4c && i32::from_le_bytes([raw[7], raw[8], raw[9], raw[10]]) == 22_220_012
            }
            _ => false,
        });
        assert!(saw_door_info, "expected DoorInfo 0x4c for Giran CH door 22220012");

        // Non-owner toggle must NOT emit DoorStatusUpdate (0x4d).
        let mut deny_out = Vec::new();
        toggle_door(&runtime, &mut state, 2, def.id, &mut deny_out);
        assert!(
            !deny_out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, raw) if raw.len() >= 3 && raw[2] == 0x4d)),
            "non-owner toggle must not emit 0x4d"
        );

        // Owner toggle emits DoorStatusUpdate (0x4d) open=true (wire 0), then open=false (wire 1).
        let mut open_out = Vec::new();
        toggle_door(&runtime, &mut state, 1, def.id, &mut open_out);
        let saw_open = open_out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(1, raw) if raw.len() >= 23 && raw[2] == 0x4d => {
                let open_wire = i32::from_le_bytes([raw[7], raw[8], raw[9], raw[10]]);
                let door_id = i32::from_le_bytes([raw[19], raw[20], raw[21], raw[22]]);
                door_id == 22_220_012 && open_wire == 0
            }
            _ => false,
        });
        assert!(saw_open, "owner toggle must emit 0x4d open (wire 0) for 22220012");

        let mut close_out = Vec::new();
        toggle_door(&runtime, &mut state, 1, def.id, &mut close_out);
        let saw_closed = close_out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(1, raw) if raw.len() >= 23 && raw[2] == 0x4d => {
                let open_wire = i32::from_le_bytes([raw[7], raw[8], raw[9], raw[10]]);
                let door_id = i32::from_le_bytes([raw[19], raw[20], raw[21], raw[22]]);
                door_id == 22_220_012 && open_wire == 1
            }
            _ => false,
        });
        assert!(saw_closed, "second owner toggle must emit 0x4d closed (wire 1) for 22220012");
    }

    #[test]
    fn clan_hall_rent_renewal_refreshes_regen_zone_cache_and_recovers_overdue() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("clan_hall_renew_cache");
        let def = runtime.world_data.clan_halls[0].clone();
        let hp_lvl = l2_clan_core::clan_hall::clan_hall_grade_levels(def.grade, "hp")[0];
        let mp_lvl = l2_clan_core::clan_hall::clan_hall_grade_levels(def.grade, "mp")[0];
        let hp_mul = 1.0 + hp_lvl as f64 / 100.0;
        let mp_mul = 1.0 + mp_lvl as f64 / 100.0;

        let mut state = runtime.state.lock().unwrap();
        let leader = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            1,
            "headless-ch-ren",
            "HeadlessChRen",
            50,
        );
        let now_sec = 1_700_000_000i64;
        state.sim.epoch_origin_ms = now_sec * 1000 - state.wall_clock.now_ms() as i64;
        let expired_due = now_sec - 10;
        let clan_id = {
            let mut st = runtime.store.lock().unwrap();
            let clan = st.create_clan("RenewCacheClan", leader).unwrap();
            st.set_clan_level(clan.id, 3).unwrap();
            // Enough Adena to pay rent + functions AND keep > total_due + 2*weekly_rent reserve.
            st.insert_adena_stack_for_test(leader, def.weekly_rent.saturating_mul(10));
            let mut row = ensure_hall_row(&mut st, &def).unwrap();
            row.owner_clan_id = clan.id;
            row.state = 0;
            row.hp_level = hp_lvl;
            row.mp_level = mp_lvl;
            row.rent_due_at = expired_due;
            row.service_due_at = expired_due;
            st.upsert_clan_hall(&row).unwrap();
            clan.id
        };
        let (base_hp, base_mp, base_cp) = {
            let a = state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap();
            a.clan_id = clan_id;
            a.hp_condition_thresholds.clear();
            (a.hp_regen_per_s, a.mp_regen_per_s, a.cp_regen_per_s)
        };
        let _ = state.hot_world.set_position(
            leader as u32,
            def.spawn.0 as f32,
            def.spawn.1 as f32,
            def.spawn.2 as f32,
        );
        let _ = state.hot_world.set_regen(leader as u32, base_hp as f32, base_mp as f32, base_cp as f32);

        // Simulate boot hydrating the stale/expired service_due_at BEFORE tick_clan_halls renews it.
        hydrate_clan_hall_regen_zones(
            &runtime.world_data,
            &runtime.store,
            &mut state.sim.clan_hall_regen_zones,
        );
        assert_eq!(state.sim.clan_hall_regen_zones[&clan_id].service_due_at, expired_due);

        // 1. Normal renewal (payable && !disable_funcs) must advance cached service_due_at and keep boosted regen.
        state.sim.next_clan_hall_tick_ms = 0;
        let eff_now_sec = state.epoch_now_ms() / 1000;
        assert!(tick_clan_halls(&runtime.world_data, &runtime.store, &mut state, eff_now_sec * 1000));
        let renewed = runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap();
        assert_eq!(renewed.hp_level, hp_lvl);
        assert_eq!(renewed.mp_level, mp_lvl);
        assert_eq!(renewed.cost_fail, 0);
        assert!(renewed.service_due_at > eff_now_sec);
        assert_eq!(
            state.sim.clan_hall_regen_zones[&clan_id].service_due_at,
            renewed.service_due_at,
            "regen zone cache must refresh service_due_at on normal rent renewal"
        );
        refresh_online_clan_hall_regen_from_cache(&mut state);
        let (got_hp, got_mp, _) = state.hot_world.get_regen(leader as u32).unwrap();
        assert!((got_hp - (base_hp * hp_mul) as f32).abs() < 1e-2, "expected boosted hp regen after renewal, got {got_hp}");
        assert!((got_mp - (base_mp * mp_mul) as f32).abs() < 1e-2, "expected boosted mp regen after renewal, got {got_mp}");

        // 2. Recovery from unpaid grace week (cost_fail == 1, expired cache) must also restore cache & boosted regen.
        {
            let mut st = runtime.store.lock().unwrap();
            let mut row = st.clan_hall_by_id(def.id).unwrap();
            row.cost_fail = 1;
            row.rent_due_at = expired_due;
            row.service_due_at = expired_due;
            row.next_rent_retry_at = 0;
            st.upsert_clan_hall(&row).unwrap();
        }
        hydrate_clan_hall_regen_zones(
            &runtime.world_data,
            &runtime.store,
            &mut state.sim.clan_hall_regen_zones,
        );
        refresh_online_clan_hall_regen_from_cache(&mut state);
        let (od_hp, od_mp, _) = state.hot_world.get_regen(leader as u32).unwrap();
        assert!((od_hp - base_hp as f32).abs() < 1e-2, "overdue hall must drop hp regen to 1.0x, got {od_hp}");
        assert!((od_mp - base_mp as f32).abs() < 1e-2, "overdue hall must drop mp regen to 1.0x, got {od_mp}");

        let eff_now_sec2 = state.epoch_now_ms() / 1000;
        state.sim.next_clan_hall_tick_ms = 0;
        assert!(tick_clan_halls(&runtime.world_data, &runtime.store, &mut state, eff_now_sec2 * 1000));
        let recovered = runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap();
        assert_eq!(recovered.cost_fail, 0);
        assert_eq!(
            state.sim.clan_hall_regen_zones[&clan_id].service_due_at,
            recovered.service_due_at,
            "regen zone cache must refresh service_due_at after overdue recovery payment"
        );
        refresh_online_clan_hall_regen_from_cache(&mut state);
        let (rec_hp, rec_mp, _) = state.hot_world.get_regen(leader as u32).unwrap();
        assert!((rec_hp - (base_hp * hp_mul) as f32).abs() < 1e-2, "recovered hall must restore boosted hp regen, got {rec_hp}");
        assert!((rec_mp - (base_mp * mp_mul) as f32).abs() < 1e-2, "recovered hall must restore boosted mp regen, got {rec_mp}");
    }

    #[test]
    fn clan_hall_dissolve_transfer_reset_and_item_weight_slot_bounds() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("clan_hall_r2");
        let def = runtime.world_data.clan_halls[0].clone();
        let mut state = runtime.state.lock().unwrap();
        let lead_a = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "HeadlessR2A",
            40,
        );
        let lead_b = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            2,
            "headless_2",
            "HeadlessR2B",
            40,
        );
        let (clan_a, clan_b) = {
            let mut st = runtime.store.lock().unwrap();
            let ca = st.create_clan("R2ClanA", lead_a).unwrap();
            st.set_clan_level(ca.id, 3).unwrap();
            let cb = st.create_clan("R2ClanB", lead_b).unwrap();
            st.set_clan_level(cb.id, 3).unwrap();
            st.insert_adena_stack_for_test(lead_a, def.minimum_bid * 2);
            st.insert_adena_stack_for_test(lead_b, def.minimum_bid * 2);
            let mut row = ensure_hall_row(&mut st, &def).unwrap();
            row.owner_clan_id = ca.id;
            row.state = 0;
            row.hp_level = l2_clan_core::clan_hall::clan_hall_grade_levels(def.grade, "hp")[0];
            row.teleport_level = 2;
            row.item_level = 2;
            row.service_due_at = 1_800_000_000;
            st.upsert_clan_hall(&row).unwrap();
            (ca.id, cb.id)
        };

        // 1. Defensive clan dissolution resets teleportLevel and itemLevel alongside hp/mp/exp/support.
        state.sim.epoch_origin_ms = 1_700_000_000_000;
        let now_ms = state.epoch_now_ms();
        {
            let mut st = runtime.store.lock().unwrap();
            let mut row = st.clan_hall_by_id(def.id).unwrap();
            row.owner_clan_id = 0;
            st.upsert_clan_hall(&row).unwrap();
            st.schedule_clan_dissolve(
                clan_a,
                lead_a,
                now_ms - 10 * 86_400_000,
                now_ms - 1_000,
                now_ms + 3 * 86_400_000,
            )
            .unwrap()
            .unwrap();
            // Simulate a hall still owned by the dissolving clan when finalize runs.
            row.owner_clan_id = clan_a;
            row.teleport_level = 2;
            row.item_level = 2;
            st.upsert_clan_hall(&row).unwrap();
            let _ = st.finalize_expired_dissolving_clans(now_ms).unwrap();
            let released = st.clan_hall_by_id(def.id).unwrap();
            assert_eq!(released.owner_clan_id, 0);
            assert_eq!(released.hp_level, 0);
            assert_eq!(released.mp_level, 0);
            assert_eq!(released.exp_level, 0);
            assert_eq!(released.support_level, 0);
            assert_eq!(released.teleport_level, 0);
            assert_eq!(released.item_level, 0);
        }

        // 2. Auction ownership transfer resets teleport_level and item_level so Clan B never inherits them.
        {
            let mut st = runtime.store.lock().unwrap();
            let mut row = st.clan_hall_by_id(def.id).unwrap();
            row.owner_clan_id = clan_b;
            row.state = 1;
            row.auction_end_at = now_ms / 1000 - 10;
            row.teleport_level = 2;
            row.item_level = 2;
            st.upsert_clan_hall(&row).unwrap();
            st.upsert_clan_hall_bid(def.id, clan_b, def.minimum_bid, now_ms / 1000 - 20).unwrap();
        }
        // Transfer from a distinct dummy prev_owner -> winner_clan_id = clan_b.
        {
            let mut st = runtime.store.lock().unwrap();
            let mut row = st.clan_hall_by_id(def.id).unwrap();
            row.owner_clan_id = clan_a; // distinct prev_owner id
            st.upsert_clan_hall(&row).unwrap();
        }
        state.sim.next_clan_hall_tick_ms = 0;
        assert!(tick_clan_halls(&runtime.world_data, &runtime.store, &mut state, now_ms));
        let won = runtime.store.lock().unwrap().clan_hall_by_id(def.id).unwrap();
        assert_eq!(won.owner_clan_id, clan_b);
        assert_eq!(won.teleport_level, 0, "new owner must not inherit prior teleport_level");
        assert_eq!(won.item_level, 0, "new owner must not inherit prior item_level");

        // 3. Re-enable item=1 for Clan B and verify weight limit, slot limit, and UserInfo/cur_load refresh.
        {
            let mut st = runtime.store.lock().unwrap();
            let mut row = st.clan_hall_by_id(def.id).unwrap();
            row.item_level = 1;
            row.service_due_at = now_ms / 1000 + WEEK_SEC;
            st.upsert_clan_hall(&row).unwrap();
        }
        let mgr_obj = 1285199u32;
        spawn_talk_npc(&runtime, &mut state, mgr_obj, def.manager_ids[0]);
        set_talk(&mut state, 2, mgr_obj, def.manager_ids[0]);
        {
            let actor = state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap();
            actor.clan_id = clan_b;
            actor.max_load = 500.0;
            actor.cur_load = 0.0;
        }
        let adena_before = total_character_adena(&runtime.store.lock().unwrap(), lead_b);
        let mut out = Vec::new();
        // 5x Scroll of Escape (736, mass 120 => 600 > max_load 500) must reject and roll back Adena.
        buy_clan_hall_item(&runtime, &mut state, 2, def.id, 736, 5, now_ms / 1000, &mut out);
        assert_eq!(total_character_adena(&runtime.store.lock().unwrap(), lead_b), adena_before);
        assert!(
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(lead_b)
                .unwrap()
                .items
                .iter()
                .all(|it| it.self_id != 736)
        );

        // 3x Scroll of Escape (mass 360 <= 500) succeeds, updates actor.cur_load, emits UserInfo (0x04) + ItemsList (0x1b).
        out.clear();
        buy_clan_hall_item(&runtime, &mut state, 2, def.id, 736, 3, now_ms / 1000, &mut out);
        assert_eq!(
            total_character_adena(&runtime.store.lock().unwrap(), lead_b),
            adena_before - 1_200
        );
        let cur_load = state.sessions[&2].actor.as_ref().unwrap().cur_load;
        assert!((cur_load - 360.0).abs() < 1e-6, "expected cur_load=360 after buying 3x 736, got {cur_load}");
        let mut saw_ui = false;
        let mut saw_items = false;
        for cmd in &out {
            if let OutboundCmd::Send(2, framed) = cmd {
                if let Ok(body) = l2_c4_protocol::framing::unframe_body(framed) {
                    if body.first() == Some(&0x04) {
                        saw_ui = true;
                    } else if body.first() == Some(&0x1b) {
                        saw_items = true;
                    }
                }
            }
        }
        assert!(saw_ui && saw_items, "buy_clan_hall_item must emit both UserInfo (0x04) and ItemsList (0x1b)");

        // Fill inventory to capacity with distinct non-stackables and confirm new item kind 1061 rejects with rollback.
        {
            let mut st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(lead_b).unwrap();
            let cap = crate::warehouse_limits::inventory_capacity(ch.race, 0);
            let need = cap.saturating_sub(ch.items.len());
            for i in 0..need {
                st.add_item(
                    lead_b,
                    AddItemSpec {
                        self_id: 90_000 + u32::try_from(i).unwrap_or(0),
                        name: "Filler".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            }
        }
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().max_load = 100_000.0;
        let adena_pre_full = total_character_adena(&runtime.store.lock().unwrap(), lead_b);
        out.clear();
        buy_clan_hall_item(&runtime, &mut state, 2, def.id, 1061, 1, now_ms / 1000, &mut out);
        assert_eq!(
            total_character_adena(&runtime.store.lock().unwrap(), lead_b),
            adena_pre_full,
            "full inventory must reject purchase and roll back Adena"
        );
        assert!(
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(lead_b)
                .unwrap()
                .items
                .iter()
                .all(|it| it.self_id != 1061)
        );
    }

    #[test]
    fn clan_hall_advance_billing_renews_by_deco_period_and_deactivates_on_shortfall() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("ch_adv_billing");
        let def = runtime
            .world_data
            .clan_halls
            .iter()
            .find(|h| h.grade == 3)
            .cloned()
            .expect("grade 3 clan hall");
        let mut state = runtime.state.lock().unwrap();
        let leader_b = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            2,
            "headless-account-b",
            "HeadlessAdvB",
            60,
        );
        let now_sec = 1_700_000_000_i64;
        let clan_b = {
            let mut st = runtime.store.lock().unwrap();
            let c = st.create_clan("headless-adv-clan", leader_b).unwrap();
            st.set_clan_level(c.id, 3).unwrap();
            let mut row = ensure_hall_row(&mut st, &def).unwrap();
            row.owner_clan_id = c.id;
            row.state = 2;
            row.rent_due_at = now_sec + WEEK_SEC;
            row.service_due_at = now_sec + WEEK_SEC;
            st.upsert_clan_hall(&row).unwrap();
            let target = def.weekly_rent * 4;
            let have = total_character_adena(&st, leader_b);
            if have < target {
                st.insert_adena_stack_for_test(leader_b, target - have);
            }
            c.id
        };
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = clan_b;
        let mgr_obj = 999_111_u32;
        spawn_talk_npc(&runtime, &mut state, mgr_obj, def.manager_ids[0]);
        set_talk(&mut state, 2, mgr_obj, def.manager_ids[0]);
        let mut out = Vec::new();
        // mp=30 uses a 2-day decoration cycle (`rug_130`: 27,500 / 2d).
        set_function(&runtime, &mut state, 2, def.id, "mp", 30, now_sec, &mut out);
        let (mp_fee, mp_days) =
            l2_clan_core::clan_hall::clan_hall_function_billing_spec("mp", 30).unwrap();
        assert_eq!((mp_fee, mp_days), (27_500, 2));
        let after_set = total_character_adena(&runtime.store.lock().unwrap(), leader_b);
        // Before 2 days elapse: no renewal charge.
        state.sim.next_clan_hall_tick_ms = 0;
        tick_clan_halls(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            (now_sec + 2 * DAY_SEC - 1) * 1000,
        );
        assert_eq!(total_character_adena(&runtime.store.lock().unwrap(), leader_b), after_set);
        // At 2 days: renews for another 2 days, decoupled from the 7-day rent cycle.
        state.sim.next_clan_hall_tick_ms = 0;
        tick_clan_halls(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            (now_sec + 2 * DAY_SEC) * 1000,
        );
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(total_character_adena(&st, leader_b), after_set - mp_fee);
            let f = st.fetch_clan_hall_functions(def.id).unwrap();
            assert_eq!(f.len(), 1);
            assert_eq!(f[0].end_time, now_sec + 4 * DAY_SEC);
            assert_eq!(st.clan_hall_by_id(def.id).unwrap().mp_level, 30);
        }
        // Multi-day downtime renewal (jump to +10d) charges exactly once and re-anchors to now_sec + period_days.
        // Push rent_due_at past +10d to isolate function renewal, and set leader Adena to exact reserve boundary
        // `mp_fee + 2 * weekly_rent` (no double-subtraction!).
        let downtime_sec = now_sec + 10 * DAY_SEC;
        {
            let mut st = runtime.store.lock().unwrap();
            let mut row = st.clan_hall_by_id(def.id).unwrap();
            row.rent_due_at = downtime_sec + WEEK_SEC;
            row.service_due_at = downtime_sec + WEEK_SEC;
            st.upsert_clan_hall(&row).unwrap();
            let target = mp_fee + 2 * def.weekly_rent;
            let have = total_character_adena(&st, leader_b);
            if have > target {
                let mut rem = have - target;
                let stacks: Vec<(i64, i64)> = st
                    .character_by_id(leader_b)
                    .unwrap()
                    .items
                    .iter()
                    .filter(|it| it.self_id == ADENA_ITEM_ID && it.amount > 0)
                    .map(|it| (it.id, it.amount))
                    .collect();
                for (row_id, amt) in stacks {
                    if rem <= 0 {
                        break;
                    }
                    let take = amt.min(rem);
                    st.consume_item(leader_b, row_id, take, true).unwrap();
                    rem -= take;
                }
            } else if have < target {
                st.insert_adena_stack_for_test(leader_b, target - have);
            }
        }
        state.sim.next_clan_hall_tick_ms = 0;
        tick_clan_halls(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            downtime_sec * 1000,
        );
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(total_character_adena(&st, leader_b), 2 * def.weekly_rent);
            let f = st.fetch_clan_hall_functions(def.id).unwrap();
            assert_eq!(f.len(), 1);
            assert_eq!(f[0].end_time, downtime_sec + 2 * DAY_SEC);
            assert_eq!(st.clan_hall_by_id(def.id).unwrap().mp_level, 30);
        }
        // Drain leader Adena below 2-week reserve -> next 2-day cycle disables function cleanly.
        {
            let mut st = runtime.store.lock().unwrap();
            let mut remaining = total_character_adena(&st, leader_b) - 100;
            let stacks: Vec<(i64, i64)> = st
                .character_by_id(leader_b)
                .unwrap()
                .items
                .iter()
                .filter(|it| it.self_id == ADENA_ITEM_ID && it.amount > 0)
                .map(|it| (it.id, it.amount))
                .collect();
            for (row_id, amt) in stacks {
                if remaining <= 0 {
                    break;
                }
                let take = amt.min(remaining);
                st.consume_item(leader_b, row_id, take, true).unwrap();
                remaining -= take;
            }
        }
        state.sim.next_clan_hall_tick_ms = 0;
        tick_clan_halls(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            (downtime_sec + 2 * DAY_SEC) * 1000,
        );
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(st.clan_hall_by_id(def.id).unwrap().mp_level, 0);
            assert!(st.fetch_clan_hall_functions(def.id).unwrap().is_empty());
        }
    }

    #[test]
    fn clan_hall_step3_rent_reserve_uses_pre_debit_spendable_boundary() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("clan_hall_step3_reserve");
        let def = runtime.world_data.clan_halls[0].clone();
        let hp_lvl = l2_clan_core::clan_hall::clan_hall_grade_levels(def.grade, "hp")[0];
        let mut state = runtime.state.lock().unwrap();
        let now_sec = 1_700_000_000i64;
        state.sim.epoch_origin_ms = now_sec * 1000 - state.wall_clock.now_ms() as i64;
        let expired_due = now_sec - 10;

        let setup_case = |label: &str, name: &str, conn_id: u64, adena: i64, state: &mut WorldState| -> (i64, i64) {
            let leader = super::super::clan::tests::spawn_clan_player(
                &runtime, state, conn_id, label, name, 50,
            );
            let mut st = runtime.store.lock().unwrap();
            let clan = st.create_clan(name, leader).unwrap();
            st.set_clan_level(clan.id, 3).unwrap();
            st.insert_adena_stack_for_test(leader, adena);
            let mut row = ensure_hall_row(&mut st, &def).unwrap();
            row.owner_clan_id = clan.id;
            row.state = 0;
            row.hp_level = hp_lvl;
            row.cost_fail = 0;
            row.next_rent_retry_at = 0;
            row.rent_due_at = expired_due;
            row.service_due_at = expired_due;
            let func = ClanHallFunctionRow {
                hall_id: def.id,
                kind: "hp".to_string(),
                level: hp_lvl,
                lease: 1000,
                period_days: 3,
                end_time: now_sec + 3 * DAY_SEC,
            };
            st.apply_clan_hall_function_atomic(leader, 0, &row, Some(&func), None).unwrap();
            (leader, clan.id)
        };

        // Positive control: spendable == 3 * weekly_rent retains functions after paying weekly rent.
        let (leader_ok, _clan_ok) = setup_case(
            "headless_ch_r1", "HeadlessChResOk", 1, def.weekly_rent.saturating_mul(3), &mut state,
        );
        state.sim.next_clan_hall_tick_ms = 0;
        let eff_now_sec = state.epoch_now_ms() / 1000;
        assert!(tick_clan_halls(&runtime.world_data, &runtime.store, &mut state, eff_now_sec * 1000));
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(total_character_adena(&st, leader_ok), def.weekly_rent.saturating_mul(2));
            let row = st.clan_hall_by_id(def.id).unwrap();
            assert_eq!(row.hp_level, hp_lvl, "3 * weekly_rent pre-debit must retain hall functions");
            assert_eq!(st.fetch_clan_hall_functions(def.id).unwrap().len(), 1);
        }

        // Negative control: spendable == 3 * weekly_rent - 1 pays rent and disables functions.
        let (leader_short, _clan_short) = setup_case(
            "headless_ch_r2", "HeadlessChResLo", 2, def.weekly_rent.saturating_mul(3).saturating_sub(1), &mut state,
        );
        state.sim.next_clan_hall_tick_ms = 0;
        let eff_now_sec2 = state.epoch_now_ms() / 1000;
        assert!(tick_clan_halls(&runtime.world_data, &runtime.store, &mut state, eff_now_sec2 * 1000));
        {
            let st = runtime.store.lock().unwrap();
            assert_eq!(
                total_character_adena(&st, leader_short),
                def.weekly_rent.saturating_mul(2).saturating_sub(1)
            );
            let row = st.clan_hall_by_id(def.id).unwrap();
            assert_eq!(row.hp_level, 0, "3 * weekly_rent - 1 pre-debit must disable hall functions");
            assert!(st.fetch_clan_hall_functions(def.id).unwrap().is_empty());
        }
    }

    #[test]
    fn zaken_door_devil_006_opens_only_during_midnight_window() {
        // Negative control: even if data marked Devil_006 open_by_default=true,
        // hydration keeps it closed until the midnight window opens it.
        assert!(!initial_world_door_open(ZAKEN_DOOR_ID, true));
        assert!(!initial_world_door_open(ZAKEN_DOOR_ID, false));
        // Positive control: unrelated world doors keep their configured default.
        assert!(initial_world_door_open(21_240_001, true));
        assert!(!initial_world_door_open(21_240_001, false));

        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("zaken_door");
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let geo_dir = data_dir.join("Geodata");
        let has_real_zaken_geo = geo_dir.join("21_24.l2j").exists();
        let z_west = (52_360, 219_103, -3_224);
        let z_east = (52_488, 219_103, -3_224);
        let register_flat_zaken_region = |geo: &mut super::super::geodata::NativeGeodata| {
            let zb = (-3_224i16).to_le_bytes();
            geo.register_test_region(
                l2_geodata_core::region_x_of(z_west.0),
                l2_geodata_core::region_y_of(z_west.1),
                vec![0i32; l2_geodata_core::L2J_REGION_BLOCKS],
                vec![0u8, zb[0], zb[1]],
            )
            .expect("register flat 21_24 region");
        };

        // Negative control: even if data marked Devil_006 openByDefault=true,
        // hydrate_clan_hall_doors forces both door state and geodata barrier closed.
        let mut open_default_data =
            LoadedWorldData::load_from_dir(&data_dir).expect("load data for override check");
        open_default_data
            .world_doors
            .iter_mut()
            .find(|d| d.id == ZAKEN_DOOR_ID)
            .expect("world_doors.json must include Devil_006 (21240006)")
            .open_by_default = true;
        let mut override_npc_world = NpcWorld::new(0);
        let mut override_geodata = super::super::geodata::NativeGeodata::new(geo_dir.clone());
        hydrate_clan_hall_doors(
            &open_default_data,
            &runtime.store,
            &mut override_npc_world,
            &mut override_geodata,
        );
        let override_door = override_npc_world
            .clan_hall_doors
            .values()
            .find(|d| d.door_id == ZAKEN_DOOR_ID)
            .expect("override Devil_006 door");
        assert!(!override_door.open, "Devil_006 must boot closed even when openByDefault=true");
        if !has_real_zaken_geo {
            register_flat_zaken_region(&mut override_geodata);
        }
        assert!(
            !override_geodata.can_walk_straight(z_west, z_east),
            "Devil_006 walk barrier must boot closed even when openByDefault=true"
        );
        assert!(
            !override_geodata.has_line_of_sight(z_west, z_east),
            "Devil_006 LOS barrier must boot closed even when openByDefault=true"
        );

        let mut state = runtime.state.lock().unwrap();
        {
            let ws = &mut *state;
            assert!(
                runtime
                    .world_data
                    .world_doors
                    .iter()
                    .any(|d| d.id == ZAKEN_DOOR_ID),
                "world_doors.json must include Devil_006 (21240006)"
            );
            ws.geodata = super::super::geodata::NativeGeodata::new(geo_dir);
            hydrate_clan_hall_doors(
                &runtime.world_data,
                &runtime.store,
                &mut ws.npc_world,
                &mut ws.geodata,
            );
            if !has_real_zaken_geo {
                register_flat_zaken_region(&mut ws.geodata);
            }
        }
        let zaken_oid = state
            .npc_world
            .clan_hall_doors
            .values()
            .find(|d| d.door_id == ZAKEN_DOOR_ID)
            .expect("hydrated Devil_006 door")
            .object_id;
        assert!(!state.npc_world.clan_hall_doors[&zaken_oid].open);
        let closed_mask = state.geodata.shared_barriers().snapshot().2;
        assert!(!state.geodata.can_walk_straight(z_west, z_east));
        assert!(!state.geodata.has_line_of_sight(z_west, z_east));

        // Negative control: unrelated world door remains untouched across transitions.
        let other_oid = state
            .npc_world
            .clan_hall_doors
            .values()
            .find(|d| d.door_id == 21_240_001)
            .expect("Devil_001 door")
            .object_id;
        assert!(!state.npc_world.clan_hall_doors[&other_oid].open);

        let _near_id = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            1,
            "headless-zk-near",
            "HeadlessZkNear",
            60,
        );
        let _far_id = super::super::clan::tests::spawn_clan_player(
            &runtime,
            &mut state,
            2,
            "headless-zk-far",
            "HeadlessZkFar",
            60,
        );
        state.sessions.get_mut(&1).unwrap().known_ch_doors.insert(zaken_oid);

        let decode_0x4d = |out: &[OutboundCmd], conn: u64| -> Vec<(i32, i32, i32)> {
            out.iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(c, raw) if *c == conn && raw.len() >= 23 && raw[2] == 0x4d => {
                        let oid = i32::from_le_bytes([raw[3], raw[4], raw[5], raw[6]]);
                        let closed_flag = i32::from_le_bytes([raw[7], raw[8], raw[9], raw[10]]);
                        let door_id = i32::from_le_bytes([raw[19], raw[20], raw[21], raw[22]]);
                        Some((oid, closed_flag, door_id))
                    }
                    _ => None,
                })
                .collect()
        };

        // 2026-12-15 00:00 local at UTC+2 (2026-12-14 22:00 UTC).
        let local_midnight = 1_797_285_600_000i64;
        let offset = 2 * 3600;

        // 1ms before midnight -> stays closed, no packet, barrier stays blocked.
        let mut out = Vec::new();
        assert!(!tick_zaken_door_with_offset(&mut state, local_midnight - 1, offset, &mut out));
        assert!(!state.npc_world.clan_hall_doors[&zaken_oid].open);
        assert!(out.is_empty());
        assert_eq!(state.geodata.shared_barriers().snapshot().2, closed_mask);
        assert!(!state.geodata.can_walk_straight(z_west, z_east));
        assert!(!state.geodata.has_line_of_sight(z_west, z_east));

        // Exact midnight -> opens, clears exactly Devil_006's barrier bit, unblocks walk/LOS,
        // and broadcasts 0x4d (status=0 means open) only to viewer knowing Devil_006.
        out.clear();
        assert!(tick_zaken_door_with_offset(&mut state, local_midnight, offset, &mut out));
        assert!(state.npc_world.clan_hall_doors[&zaken_oid].open);
        assert!(!state.npc_world.clan_hall_doors[&other_oid].open);
        assert_eq!(decode_0x4d(&out, 1), vec![(zaken_oid as i32, 0, ZAKEN_DOOR_ID as i32)]);
        assert!(decode_0x4d(&out, 2).is_empty(), "viewer without Devil_006 in AOI must not receive 0x4d");
        let open_mask = state.geodata.shared_barriers().snapshot().2;
        let flipped_bit = closed_mask ^ open_mask;
        assert_eq!(flipped_bit.count_ones(), 1, "exactly Devil_006's barrier bit must flip");
        assert_eq!(open_mask, closed_mask & !flipped_bit);
        assert!(state.geodata.can_walk_straight(z_west, z_east));
        assert!(state.geodata.has_line_of_sight(z_west, z_east));

        // 1ms before close -> remains open, no duplicate packet, barrier remains passable.
        out.clear();
        assert!(!tick_zaken_door_with_offset(&mut state, local_midnight + 119_999, offset, &mut out));
        assert!(state.npc_world.clan_hall_doors[&zaken_oid].open);
        assert!(out.is_empty());
        assert_eq!(state.geodata.shared_barriers().snapshot().2, open_mask);
        assert!(state.geodata.can_walk_straight(z_west, z_east));
        assert!(state.geodata.has_line_of_sight(z_west, z_east));

        // Exact close boundary (+120s real / 00:12 game time) -> closes, re-blocks barrier,
        // and broadcasts 0x4d (status=1 means closed).
        out.clear();
        assert!(tick_zaken_door_with_offset(&mut state, local_midnight + 120_000, offset, &mut out));
        assert!(!state.npc_world.clan_hall_doors[&zaken_oid].open);
        assert!(!state.npc_world.clan_hall_doors[&other_oid].open);
        assert_eq!(decode_0x4d(&out, 1), vec![(zaken_oid as i32, 1, ZAKEN_DOOR_ID as i32)]);
        assert_eq!(state.geodata.shared_barriers().snapshot().2, closed_mask);
        assert!(!state.geodata.can_walk_straight(z_west, z_east));
        assert!(!state.geodata.has_line_of_sight(z_west, z_east));

        // Later night (+30m) and daytime (+1h) stay closed.
        for delta in [30 * 60_000i64, 60 * 60_000, 4 * 3_600_000 - 1] {
            out.clear();
            assert!(!tick_zaken_door_with_offset(&mut state, local_midnight + delta, offset, &mut out));
            assert!(!state.npc_world.clan_hall_doors[&zaken_oid].open);
            assert!(out.is_empty());
            assert_eq!(state.geodata.shared_barriers().snapshot().2, closed_mask);
        }

        // Next 4-hour cycle midnight reopens.
        out.clear();
        assert!(tick_zaken_door_with_offset(&mut state, local_midnight + 4 * 3_600_000, offset, &mut out));
        assert!(state.npc_world.clan_hall_doors[&zaken_oid].open);
        assert_eq!(decode_0x4d(&out, 1), vec![(zaken_oid as i32, 0, ZAKEN_DOOR_ID as i32)]);
        assert_eq!(state.geodata.shared_barriers().snapshot().2, open_mask);
        assert!(state.geodata.can_walk_straight(z_west, z_east));
        assert!(state.geodata.has_line_of_sight(z_west, z_east));

        // Zero-viewer transitions still sync door.open and DynamicBarriers.
        state.sessions.get_mut(&1).unwrap().known_ch_doors.remove(&zaken_oid);
        out.clear();
        assert!(tick_zaken_door_with_offset(
            &mut state,
            local_midnight + 4 * 3_600_000 + 120_000,
            offset,
            &mut out
        ));
        assert!(!state.npc_world.clan_hall_doors[&zaken_oid].open);
        assert!(out.is_empty());
        assert_eq!(state.geodata.shared_barriers().snapshot().2, closed_mask);
        assert!(!state.geodata.can_walk_straight(z_west, z_east));
        assert!(!state.geodata.has_line_of_sight(z_west, z_east));

        out.clear();
        assert!(tick_zaken_door_with_offset(
            &mut state,
            local_midnight + 8 * 3_600_000,
            offset,
            &mut out
        ));
        assert!(state.npc_world.clan_hall_doors[&zaken_oid].open);
        assert!(out.is_empty());
        assert_eq!(state.geodata.shared_barriers().snapshot().2, open_mask);
        assert!(state.geodata.can_walk_straight(z_west, z_east));
        assert!(state.geodata.has_line_of_sight(z_west, z_east));

        // `tick_clan_halls` no longer flips Devil_006 with a discarded outbound buffer;
        // `tick_zaken_door` drives both the 0x4d emission and DynamicBarriers sync directly.
        state.sessions.get_mut(&1).unwrap().known_ch_doors.insert(zaken_oid);
        state.sim.next_clan_hall_tick_ms = i64::MAX;
        let closed_now = if super::super::world_time::is_zaken_door_open(local_midnight + 60 * 60_000) {
            local_midnight + 3 * 60 * 60_000
        } else {
            local_midnight + 60 * 60_000
        };
        assert!(!super::super::world_time::is_zaken_door_open(closed_now));
        assert!(!tick_clan_halls(&runtime.world_data, &runtime.store, &mut state, closed_now));
        assert!(state.npc_world.clan_hall_doors[&zaken_oid].open);
        assert_eq!(state.geodata.shared_barriers().snapshot().2, open_mask);
        assert!(state.geodata.can_walk_straight(z_west, z_east));

        out.clear();
        assert!(tick_zaken_door(&mut state, closed_now, &mut out));
        assert!(!state.npc_world.clan_hall_doors[&zaken_oid].open);
        assert_eq!(decode_0x4d(&out, 1), vec![(zaken_oid as i32, 1, ZAKEN_DOOR_ID as i32)]);
        assert_eq!(state.geodata.shared_barriers().snapshot().2, closed_mask);
        assert!(!state.geodata.can_walk_straight(z_west, z_east));
        assert!(!state.geodata.has_line_of_sight(z_west, z_east));
    }

    #[test]
    fn world_door_permissions_stats_and_contestable_ch_toggle_emit_0x4d() {
        let (_temp, runtime) = super::super::clan::tests::setup_clan_runtime("world_door_ctrl");
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let raw_json: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(data_dir.join("World/world_doors.json")).unwrap(),
        )
        .unwrap();
        let door_rows = raw_json["doors"].as_array().unwrap();
        let check_catalog_stats = |id: u32, hp: i64, p_def: i64, m_def: i64| {
            let entry = door_rows
                .iter()
                .find(|r| r["id"].as_u64() == Some(u64::from(id)))
                .unwrap_or_else(|| panic!("missing door {id} in world_doors.json"));
            assert_eq!(entry["maxHp"].as_i64(), Some(hp), "door {id} maxHp");
            assert_eq!(entry["pDef"].as_i64(), Some(p_def), "door {id} pDef");
            assert_eq!(entry["mDef"].as_i64(), Some(m_def), "door {id} mDef");
        };
        check_catalog_stats(23_180_005, 150_000, 476, 383);
        check_catalog_stats(23_180_006, 150_000, 476, 383);
        check_catalog_stats(24_140_003, 126_600, 644, 518);
        check_catalog_stats(24_140_004, 126_600, 644, 518);
        check_catalog_stats(21_240_006, 150_000, 1_000_000, 383);
        for id in [21_210_001, 21_210_002, 22_170_001, 22_170_002, 22_170_003, 22_170_004] {
            check_catalog_stats(id, 126_600, 644, 518);
        }
        for id in 25_170_001u32..=25_170_006 {
            check_catalog_stats(id, 126_600, 644, 518);
        }

        let dev_def = runtime
            .world_data
            .clan_halls
            .iter()
            .find(|h| h.id == 34)
            .expect("Devastated Castle (34)")
            .clone();
        let manager_npc_id = dev_def.manager_ids[0];
        let mgr_oid = 900_034u32;
        let mut state = runtime.state.lock().unwrap();
        spawn_talk_npc(&runtime, &mut state, mgr_oid, manager_npc_id);
        {
            let ws = &mut *state;
            hydrate_clan_hall_doors(
                &runtime.world_data,
                &runtime.store,
                &mut ws.npc_world,
                &mut ws.geodata,
            );
        }
        assert_eq!(state.npc_world.clan_hall_doors.len(), 58 + 72);
        for did in 25_170_001u32..=25_170_006 {
            let door = state
                .npc_world
                .clan_hall_doors
                .values()
                .find(|d| d.door_id == did)
                .unwrap();
            assert_eq!(door.hall_id, Some(34));
            assert!(!door.open);
            assert!(!can_actor_attack_non_castle_door(door));
            assert!(state.geodata.world_door_barrier_bit(did).unwrap() >= 64);
        }
        for did in [23_180_005u32, 23_180_006, 24_140_003, 24_140_004] {
            let door = state
                .npc_world
                .clan_hall_doors
                .values()
                .find(|d| d.door_id == did)
                .unwrap();
            assert_eq!(door.hall_id, None);
            assert_eq!(world_door_control(did), WorldDoorControl::ProtectedWorld);
            assert!(!can_actor_toggle_world_door(door, 99, true, !0, 99));
            assert!(!can_actor_attack_non_castle_door(door));
        }
        assert_eq!(world_door_control(21_240_006), WorldDoorControl::ZakenSchedule);
        assert_eq!(world_door_control(25_150_001), WorldDoorControl::SepulcherScript);
        assert_eq!(world_door_control(24_190_001), WorldDoorControl::ColosseumOpen);

        let owner_id = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 1, "dev-own", "DevOwner", 60,
        );
        let _outsider_id = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 2, "dev-out", "DevOutsider", 60,
        );
        let owner_clan = {
            let mut st = runtime.store.lock().unwrap();
            let clan = st.create_clan("DevClan", owner_id).unwrap();
            let mut row = ensure_hall_row(&mut st, &dev_def).unwrap();
            row.owner_clan_id = clan.id;
            row.door_open = false;
            st.upsert_clan_hall(&row).unwrap();
            clan.id
        };
        if let Some(a) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            a.clan_id = owner_clan;
        }
        set_talk(&mut state, 1, mgr_oid, manager_npc_id);
        set_talk(&mut state, 2, mgr_oid, manager_npc_id);

        let d34_oid = state
            .npc_world
            .clan_hall_doors
            .values()
            .find(|d| d.door_id == 25_170_006)
            .unwrap()
            .object_id;
        let d2318_oid = state
            .npc_world
            .clan_hall_doors
            .values()
            .find(|d| d.door_id == 23_180_005)
            .unwrap()
            .object_id;
        let d34_bit = state.geodata.world_door_barrier_bit(25_170_006).unwrap();
        let d2318_bit = state.geodata.world_door_barrier_bit(23_180_005).unwrap();
        state.sessions.get_mut(&1).unwrap().known_ch_doors.insert(d34_oid);
        state.sessions.get_mut(&1).unwrap().known_ch_doors.insert(d2318_oid);

        let d34_ref = state.npc_world.clan_hall_doors[&d34_oid].clone();
        assert!(!can_actor_toggle_world_door(&d34_ref, owner_clan, false, 0, owner_clan));
        assert!(!can_actor_toggle_world_door(&d34_ref, owner_clan + 1, true, !0, owner_clan));
        assert!(can_actor_toggle_world_door(&d34_ref, owner_clan, false, CLAN_PRIV_CH_OPEN_DOOR, owner_clan));

        // Negative: outsider toggle denied, emits no 0x4d, door & high barrier bit stay closed.
        let mut deny_out = Vec::new();
        toggle_door(&runtime, &mut state, 2, dev_def.id, &mut deny_out);
        assert!(!deny_out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(_, raw) if raw.len() >= 3 && raw[2] == 0x4d)));
        assert!(!state.npc_world.clan_hall_doors[&d34_oid].open);
        assert_ne!(state.geodata.shared_barriers().snapshot().2 & (1u128 << d34_bit), 0);

        // Positive: owner toggle opens all 6 Devastated Castle doors (high u128 bits) and emits 0x4d.
        let mut open_out = Vec::new();
        toggle_door(&runtime, &mut state, 1, dev_def.id, &mut open_out);
        let saw_open = open_out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(1, raw) if raw.len() >= 23 && raw[2] == 0x4d => {
                let open_wire = i32::from_le_bytes([raw[7], raw[8], raw[9], raw[10]]);
                let door_id = i32::from_le_bytes([raw[19], raw[20], raw[21], raw[22]]);
                door_id == 25_170_006 && open_wire == 0
            }
            _ => false,
        });
        assert!(saw_open, "owner toggle on hall 34 must emit 0x4d open for 25170006");
        for did in 25_170_001u32..=25_170_006 {
            assert!(state.npc_world.clan_hall_doors.values().find(|d| d.door_id == did).unwrap().open);
            let b = state.geodata.world_door_barrier_bit(did).unwrap();
            assert_eq!(state.geodata.shared_barriers().snapshot().2 & (1u128 << b), 0);
        }

        // Direct world-door controller emits 0x4d only to known viewers, updates u128 bit, and is a no-op when unchanged.
        let mut wd_out = Vec::new();
        assert!(set_world_door_open_with_broadcast(&mut state, 23_180_005, true, &mut wd_out));
        assert_eq!(state.geodata.shared_barriers().snapshot().2 & (1u128 << d2318_bit), 0);
        assert!(wd_out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(1, raw) if raw.len() >= 23 && raw[2] == 0x4d => {
                let open_wire = i32::from_le_bytes([raw[7], raw[8], raw[9], raw[10]]);
                let door_id = i32::from_le_bytes([raw[19], raw[20], raw[21], raw[22]]);
                door_id == 23_180_005 && open_wire == 0
            }
            _ => false,
        }));
        assert!(!wd_out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(2, _))));
        wd_out.clear();
        assert!(!set_world_door_open_with_broadcast(&mut state, 23_180_005, true, &mut wd_out));
        assert!(!set_world_door_open_with_broadcast(&mut state, 99_999_999, true, &mut wd_out));
        assert!(set_world_door_open_with_broadcast(&mut state, 23_180_005, false, &mut wd_out));
        assert_ne!(state.geodata.shared_barriers().snapshot().2 & (1u128 << d2318_bit), 0);
    }

    #[test]
    fn castle_recovery_scope_matches_grounds_for_regen_and_territory_for_exp() {
        use l2_siege_core::rules::{
            CASTLE_FUNC_EXP_RESTORE, CASTLE_FUNC_HP_REGEN, CASTLE_FUNC_MP_REGEN,
            CASTLE_FUNC_SUPPORT,
        };
        assert!(!castle_recovery_scope_matches(CASTLE_FUNC_HP_REGEN, false, true));
        assert!(castle_recovery_scope_matches(CASTLE_FUNC_HP_REGEN, true, false));
        assert!(!castle_recovery_scope_matches(CASTLE_FUNC_MP_REGEN, false, true));
        assert!(castle_recovery_scope_matches(CASTLE_FUNC_MP_REGEN, true, false));
        assert!(castle_recovery_scope_matches(CASTLE_FUNC_EXP_RESTORE, false, true));
        assert!(!castle_recovery_scope_matches(CASTLE_FUNC_EXP_RESTORE, true, false));
        assert!(!castle_recovery_scope_matches(CASTLE_FUNC_SUPPORT, true, true));

        let wall_clock = WallClock::new();
        let now_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: super::super::simulation::WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: super::super::npc_world::NpcWorld::new(now_ms),
            ground_items: super::super::ground_items::GroundItemWorld::new(),
            geodata: super::super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(now_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: now_ms,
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
        state.sim.sieges.push(super::super::siege::CastleState {
            id: 1,
            name: "Gludio".to_string(),
            starts_at: 0,
            ends_at: 0,
            active: false,
            owner_clan_id: Some(100),
            attacker_clan_id: None,
            tax_percent: 0,
            treasury: 0,
            registrations: Vec::new(),
            score: 0.0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            interval_ms: 86_400_000,
            lead_ms: 3_600_000,
            duration_ms: 7_200_000,
            route: None,
            route_requested: false,
        });

        let g = super::super::siege::castle_grounds_zone(1).expect("Gludio grounds zone");
        let gx = ((g.bounds[0] + g.bounds[3]) * 0.5) as i32;
        let gy = ((g.bounds[1] + g.bounds[4]) * 0.5) as i32;
        let gz = ((g.bounds[2] + g.bounds[5]) * 0.5) as i32;
        assert_eq!(owned_castle_id_for_recovery(&state, CASTLE_FUNC_HP_REGEN, 100, gx, gy, gz), Some(1));
        assert_eq!(owned_castle_id_for_recovery(&state, CASTLE_FUNC_MP_REGEN, 100, gx, gy, gz), Some(1));
        assert_eq!(owned_castle_id_for_recovery(&state, CASTLE_FUNC_EXP_RESTORE, 100, gx, gy, gz), Some(1));

        // Gludio territory point outside Gludio castle grounds: EXP applies, HP/MP do not.
        let (tx, ty, tz) = (-18_408, 113_250, -3_000);
        assert_eq!(l2_siege_core::rules::territory_castle_id(tx, ty), Some(1));
        assert_eq!(super::super::siege::owned_castle_id_at(&state, 100, tx, ty, tz), None);
        assert_eq!(owned_castle_id_for_recovery(&state, CASTLE_FUNC_HP_REGEN, 100, tx, ty, tz), None);
        assert_eq!(owned_castle_id_for_recovery(&state, CASTLE_FUNC_MP_REGEN, 100, tx, ty, tz), None);
        assert_eq!(owned_castle_id_for_recovery(&state, CASTLE_FUNC_EXP_RESTORE, 100, tx, ty, tz), Some(1));

        // Outside territory and non-owner return None for every recovery function.
        assert_eq!(owned_castle_id_for_recovery(&state, CASTLE_FUNC_EXP_RESTORE, 100, -200_000, -200_000, 0), None);
        assert_eq!(owned_castle_id_for_recovery(&state, CASTLE_FUNC_EXP_RESTORE, 200, tx, ty, tz), None);
        assert_eq!(owned_castle_id_for_recovery(&state, CASTLE_FUNC_EXP_RESTORE, 0, tx, ty, tz), None);
        assert_eq!(owned_castle_id_for_recovery(&state, CASTLE_FUNC_SUPPORT, 100, gx, gy, gz), None);
    }
}
