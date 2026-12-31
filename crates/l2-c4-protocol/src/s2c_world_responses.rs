//! Canonical Lineage 2 Chronicle 4 (protocol 656) standard `S->C` encoders (`0x96..=0xfd`).
//!
//! Covers missing party-room, tutorial, radar, alliance, pet inventory, vehicle start, camera,
//! castle siege, event controller, monster race, manor sell-seed, GM henna view, preview,
//! agit decoration, and friend messaging packets.
//!
//! Frames are finalized with `finish(true)` (4-byte alignment plus trailing checksum
//! slot and 8-byte Blowfish block alignment), matching canonical C4 protocol 656 framing.

use crate::s2c_core_responses::InventoryUpdateEntry;
use crate::wire::PacketWriter;

/// One room entry in `PartyMatchList` (`0x96`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyMatchRoomEntry<'a> {
    pub room_id: i32,
    pub title: &'a str,
    pub location: i32,
    pub min_level: i32,
    pub max_level: i32,
    pub member_count: i32,
    pub max_members: i32,
    pub leader_name: &'a str,
}

/// Full payload for `PartyMatchDetail` (`0x97`, `cddddddS`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyMatchDetail<'a> {
    pub room_id: i32,
    pub max_members: i32,
    pub min_level: i32,
    pub max_level: i32,
    pub loot_type: i32,
    pub location: i32,
    pub title: &'a str,
}

/// One allied clan entry in `AllianceInfo` (`0xb4`, `SddSdd`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllianceClanEntry<'a> {
    pub clan_name: &'a str,
    pub crest_id: i32,
    pub level: i32,
    pub leader_name: &'a str,
    pub member_count: i32,
    pub online_count: i32,
}

/// Full payload for `AllianceInfo` (`0xb4`, `cSddSSdb`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllianceInfo<'a> {
    pub ally_name: &'a str,
    pub total_members: i32,
    pub online_members: i32,
    pub leader_clan_name: &'a str,
    pub leader_name: &'a str,
    pub clans: &'a [AllianceClanEntry<'a>],
}

/// Full payload for `SpecialCamera` (`0xc7`, `cddddddddd`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpecialCameraParams {
    pub object_id: i32,
    pub distance: i32,
    pub yaw: i32,
    pub pitch: i32,
    pub time_ms: i32,
    pub duration_ms: i32,
    pub turn_angle: i32,
    pub rise_angle: i32,
    pub widescreen: i32,
}

/// Full payload for `SiegeInfo` (`0xc9`, `cdddSSdSdddb`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiegeInfo<'a> {
    pub castle_id: i32,
    pub is_owner: i32,
    pub owner_clan_id: i32,
    pub owner_clan_name: &'a str,
    pub owner_leader_name: &'a str,
    pub ally_id: i32,
    pub ally_name: &'a str,
    pub now_time_sec: i32,
    pub siege_time_sec: i32,
    pub selectable_times_sec: &'a [i32],
}

/// One attacker clan entry in `SiegeAttackerList` (`0xca`, `dSSdddSSd`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiegeAttackerEntry<'a> {
    pub clan_id: i32,
    pub clan_name: &'a str,
    pub leader_name: &'a str,
    pub crest_id: i32,
    pub registered_time: i32,
    pub ally_id: i32,
    pub ally_name: &'a str,
    pub ally_leader_name: &'a str,
    pub ally_crest_id: i32,
}

/// One defender clan entry in `SiegeDefenderList` (`0xcb`, `dSSddddSSd`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiegeDefenderEntry<'a> {
    pub clan_id: i32,
    pub clan_name: &'a str,
    pub leader_name: &'a str,
    pub crest_id: i32,
    pub registered_time: i32,
    pub defender_type: i32,
    pub ally_id: i32,
    pub ally_name: &'a str,
    pub ally_leader_name: &'a str,
    pub ally_crest_id: i32,
}

/// One racer row in `MonRaceInfo` (`0xdd`, `ddddddddffd` + 20 `c` + `d`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonRaceEntry {
    pub object_id: i32,
    pub npc_id: i32,
    pub origin_x: i32,
    pub origin_y: i32,
    pub origin_z: i32,
    pub end_x: i32,
    pub end_y: i32,
    pub end_z: i32,
    pub collision_height: f64,
    pub collision_radius: f64,
    pub lane_id: i32,
    pub speeds: [u8; 20],
    pub trailer: i32,
}

/// One sellable seed row in `SellSeedList` (`0xe8`, `hdddhhdhhhd`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SellSeedEntry {
    pub item_type1: i16,
    pub object_id: i32,
    pub item_id: i32,
    pub count: i32,
    pub item_type2: i16,
    pub custom_type1: i16,
    pub body_part: i32,
    pub enchant_level: i16,
    pub custom_type2: i16,
    pub unknown_flag: i16,
    pub price: i32,
}

/// One henna symbol entry in `GMViewHennaInfo` (`0xea`, `dd`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GmViewHennaEntry {
    pub symbol_id: i32,
    pub allowed: i32,
}

/// Full payload for `GMViewHennaInfo` (`0xea`, `cccccccdd|cccccccddb`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GmViewHennaInfo<'a> {
    pub mod_int: u8,
    pub mod_str: u8,
    pub mod_con: u8,
    pub mod_men: u8,
    pub mod_dex: u8,
    pub mod_wit: u8,
    pub max_slots: i32,
    pub symbols: &'a [GmViewHennaEntry],
}

/// One previewable item row in `SellPreviewList` (`0xef`, `dhhd`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SellPreviewEntry {
    pub item_id: i32,
    pub item_type2: i16,
    pub body_part: i16,
    pub price: i32,
}

/// Encodes `PartyMatchList` (`0x96`, `cddb` with `dSdddddS` entries).
pub fn encode_party_match_list(
    page: i32,
    total_rooms: i32,
    rooms: &[PartyMatchRoomEntry<'_>],
) -> Vec<u8> {
    let count = i32::try_from(rooms.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(0x96, 16 + rooms.len().min(i32::MAX as usize) * 48);
    w.write_d(page);
    w.write_d(total_rooms);
    w.write_d(count);
    for room in rooms.iter().take(i32::MAX as usize) {
        w.write_d(room.room_id);
        w.write_s(room.title);
        w.write_d(room.location);
        w.write_d(room.min_level);
        w.write_d(room.max_level);
        w.write_d(room.member_count);
        w.write_d(room.max_members);
        w.write_s(room.leader_name);
    }
    w.finish(true)
}

/// Encodes `PartyMatchDetail` (`0x97`, `cddddddS`).
pub fn encode_party_match_detail(detail: &PartyMatchDetail<'_>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x97, 32 + detail.title.len() * 2);
    w.write_d(detail.room_id);
    w.write_d(detail.max_members);
    w.write_d(detail.min_level);
    w.write_d(detail.max_level);
    w.write_d(detail.loot_type);
    w.write_d(detail.location);
    w.write_s(detail.title);
    w.finish(true)
}

/// Encodes `StaticObject` (`0x99`, `cdd`).
pub fn encode_static_object(static_object_id: i32, object_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x99, 12);
    w.write_d(static_object_id);
    w.write_d(object_id);
    w.finish(true)
}

/// Encodes `TutorialShowHtml` (`0xa0`, `cS`).
pub fn encode_tutorial_show_html(html: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xa0, 8 + html.len() * 2);
    w.write_s(html);
    w.finish(true)
}

/// Encodes `TutorialShowQuestionMark` (`0xa1`, `cd`).
pub fn encode_tutorial_show_question_mark(mark_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xa1, 8);
    w.write_d(mark_id);
    w.finish(true)
}

/// Encodes `TutorialEnableClientEvent` (`0xa2`, `cd`).
pub fn encode_tutorial_enable_client_event(event_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xa2, 8);
    w.write_d(event_id);
    w.finish(true)
}

/// Encodes `TutorialCloseHtml` (`0xa3`, `c`).
pub fn encode_tutorial_close_html() -> Vec<u8> {
    PacketWriter::with_capacity(0xa3, 4).finish(true)
}

/// Encodes `ShowRadar` (`0xa4`, `cddd`).
pub fn encode_show_radar(x: i32, y: i32, z: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xa4, 16);
    w.write_d(x);
    w.write_d(y);
    w.write_d(z);
    w.finish(true)
}

/// Encodes `DeleteRadar` (`0xa5`, `cddd`).
pub fn encode_delete_radar(x: i32, y: i32, z: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xa5, 16);
    w.write_d(x);
    w.write_d(y);
    w.write_d(z);
    w.finish(true)
}

/// Encodes `AllyJoinResult` (`0xa9`, `cd`).
pub fn encode_ally_join_result(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xa9, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `AllyWithdrawResult` (`0xaa`, `cd`).
pub fn encode_ally_withdraw_result(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xaa, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `AllyOustResult` (`0xab`, `cd`).
pub fn encode_ally_oust_result(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xab, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `AllyDismissResult` (`0xac`, `cd`).
pub fn encode_ally_dismiss_result(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xac, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `AllyCrestSetResult` (`0xad`, `cd`).
pub fn encode_ally_crest_set_result(result: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xad, 8);
    w.write_d(result);
    w.finish(true)
}

/// Encodes `KickAck` (`0xaf`, `cd`).
pub fn encode_kick_ack(reason: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xaf, 8);
    w.write_d(reason);
    w.finish(true)
}

/// Encodes `PetInventoryUpdate` (`0xb3`, `chb` with `hhdddhhhdhh` rows).
pub fn encode_pet_inventory_update(items: &[InventoryUpdateEntry]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xb3, 8 + items.len() * 30);
    w.write_h_u16(items.len().min(u16::MAX as usize) as u16);
    for it in items.iter().take(u16::MAX as usize) {
        w.write_h(it.change_type);
        w.write_h(it.item_type1);
        w.write_d(it.object_id);
        w.write_d(it.item_id);
        w.write_d(it.count);
        w.write_h(it.item_type2);
        w.write_h(it.custom_type1);
        w.write_h(it.is_equipped);
        w.write_d(it.body_part);
        w.write_h(it.enchant_level);
        w.write_h(it.custom_type2);
    }
    w.finish(true)
}

/// Encodes `AllianceInfo` with zero clans (`0xb4`, `cSddSSd`).
pub fn encode_alliance_info_empty(
    ally_name: &str,
    total_members: i32,
    online_members: i32,
    leader_clan_name: &str,
    leader_name: &str,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(
        0xb4,
        24 + (ally_name.len() + leader_clan_name.len() + leader_name.len()) * 2,
    );
    w.write_s(ally_name);
    w.write_d(total_members);
    w.write_d(online_members);
    w.write_s(leader_clan_name);
    w.write_s(leader_name);
    w.write_d(0);
    w.finish(true)
}

/// Encodes `AllianceInfo` with allied clan entries (`0xb4`, `cSddSSdb` with `SddSdd`).
pub fn encode_alliance_info(info: &AllianceInfo<'_>) -> Vec<u8> {
    let count = i32::try_from(info.clans.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(
        0xb4,
        28 + (info.ally_name.len() + info.leader_clan_name.len() + info.leader_name.len()) * 2
            + info.clans.len().min(i32::MAX as usize) * 48,
    );
    w.write_s(info.ally_name);
    w.write_d(info.total_members);
    w.write_d(info.online_members);
    w.write_s(info.leader_clan_name);
    w.write_s(info.leader_name);
    w.write_d(count);
    for clan in info.clans.iter().take(i32::MAX as usize) {
        w.write_s(clan.clan_name);
        w.write_d(clan.crest_id);
        w.write_d(clan.level);
        w.write_s(clan.leader_name);
        w.write_d(clan.member_count);
        w.write_d(clan.online_count);
    }
    w.finish(true)
}

/// Encodes `VehicleStarted` (`0xba`, `cdd`).
pub fn encode_vehicle_started(object_id: i32, state: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xba, 12);
    w.write_d(object_id);
    w.write_d(state);
    w.finish(true)
}

/// Encodes `Earthquake` (`0xc4`, `cdddddd`).
#[allow(clippy::too_many_arguments)]
pub fn encode_earthquake(
    x: i32,
    y: i32,
    z: i32,
    intensity: i32,
    duration: i32,
    unknown: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xc4, 28);
    w.write_d(x);
    w.write_d(y);
    w.write_d(z);
    w.write_d(intensity);
    w.write_d(duration);
    w.write_d(unknown);
    w.finish(true)
}

/// Encodes `FlyToLocation` (`0xc5`, `cddddddd`).
#[allow(clippy::too_many_arguments)]
pub fn encode_fly_to_location(
    object_id: i32,
    dest_x: i32,
    dest_y: i32,
    dest_z: i32,
    cur_x: i32,
    cur_y: i32,
    cur_z: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xc5, 32);
    w.write_d(object_id);
    w.write_d(dest_x);
    w.write_d(dest_y);
    w.write_d(dest_z);
    w.write_d(cur_x);
    w.write_d(cur_y);
    w.write_d(cur_z);
    w.finish(true)
}

/// Encodes `SpecialCamera` (`0xc7`, `cddddddddd`).
pub fn encode_special_camera(params: &SpecialCameraParams) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xc7, 40);
    w.write_d(params.object_id);
    w.write_d(params.distance);
    w.write_d(params.yaw);
    w.write_d(params.pitch);
    w.write_d(params.time_ms);
    w.write_d(params.duration_ms);
    w.write_d(params.turn_angle);
    w.write_d(params.rise_angle);
    w.write_d(params.widescreen);
    w.finish(true)
}

/// Encodes `NormalCamera` (`0xc8`, `c`).
pub fn encode_normal_camera() -> Vec<u8> {
    PacketWriter::with_capacity(0xc8, 4).finish(true)
}

/// Encodes `SiegeInfo` with no selectable times (`0xc9`, `cdddSSdSddd`).
pub fn encode_siege_info_empty(castle_id: i32, now_time_sec: i32, siege_time_sec: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xc9, 48);
    w.write_d(castle_id);
    w.write_d(0);
    w.write_d(0);
    w.write_s("");
    w.write_s("");
    w.write_d(0);
    w.write_s("");
    w.write_d(now_time_sec);
    w.write_d(siege_time_sec);
    w.write_d(0);
    w.finish(true)
}

/// Encodes `SiegeInfo` with selectable siege times (`0xc9`, `cdddSSdSdddb`).
pub fn encode_siege_info(info: &SiegeInfo<'_>) -> Vec<u8> {
    let count = i32::try_from(info.selectable_times_sec.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(
        0xc9,
        48 + (info.owner_clan_name.len() + info.owner_leader_name.len() + info.ally_name.len()) * 2
            + info.selectable_times_sec.len().min(i32::MAX as usize) * 4,
    );
    w.write_d(info.castle_id);
    w.write_d(info.is_owner);
    w.write_d(info.owner_clan_id);
    w.write_s(info.owner_clan_name);
    w.write_s(info.owner_leader_name);
    w.write_d(info.ally_id);
    w.write_s(info.ally_name);
    w.write_d(info.now_time_sec);
    w.write_d(info.siege_time_sec);
    w.write_d(count);
    for &t in info.selectable_times_sec.iter().take(i32::MAX as usize) {
        w.write_d(t);
    }
    w.finish(true)
}

/// Encodes `NicknameChanged` (`0xcc`, `cdS`).
pub fn encode_nickname_changed(object_id: i32, title: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xcc, 12 + title.len() * 2);
    w.write_d(object_id);
    w.write_s(title);
    w.finish(true)
}

/// Encodes `PledgeStatusChanged` (`0xcd`, `cdddddd`).
#[allow(clippy::too_many_arguments)]
pub fn encode_pledge_status_changed(
    object_id: i32,
    pledge_id: i32,
    crest_id: i32,
    ally_id: i32,
    ally_crest_id: i32,
    crest_large_id: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xcd, 28);
    w.write_d(object_id);
    w.write_d(pledge_id);
    w.write_d(crest_id);
    w.write_d(ally_id);
    w.write_d(ally_crest_id);
    w.write_d(crest_large_id);
    w.finish(true)
}

/// Encodes empty `SiegeAttackerList` (`0xca`, `cdddddd`).
pub fn encode_siege_attacker_list_empty(castle_id: i32, state: i32, page: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xca, 28);
    w.write_d(castle_id);
    w.write_d(state);
    w.write_d(0);
    w.write_d(page);
    w.write_d(0);
    w.write_d(0);
    w.finish(true)
}

/// Encodes `SiegeAttackerList` (`0xca`, `cddddb` with `dSSdddSSd` rows).
pub fn encode_siege_attacker_list(
    castle_id: i32,
    state: i32,
    page_count: i32,
    current_page: i32,
    total_count: i32,
    attackers: &[SiegeAttackerEntry<'_>],
) -> Vec<u8> {
    let count = i32::try_from(attackers.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(0xca, 28 + attackers.len().min(i32::MAX as usize) * 64);
    w.write_d(castle_id);
    w.write_d(state);
    w.write_d(page_count);
    w.write_d(current_page);
    w.write_d(total_count);
    w.write_d(count);
    for a in attackers.iter().take(i32::MAX as usize) {
        w.write_d(a.clan_id);
        w.write_s(a.clan_name);
        w.write_s(a.leader_name);
        w.write_d(a.crest_id);
        w.write_d(a.registered_time);
        w.write_d(a.ally_id);
        w.write_s(a.ally_name);
        w.write_s(a.ally_leader_name);
        w.write_d(a.ally_crest_id);
    }
    w.finish(true)
}

/// Encodes empty `SiegeDefenderList` (`0xcb`, `cdddddd`).
pub fn encode_siege_defender_list_empty(castle_id: i32, state: i32, page: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xcb, 28);
    w.write_d(castle_id);
    w.write_d(state);
    w.write_d(0);
    w.write_d(page);
    w.write_d(0);
    w.write_d(0);
    w.finish(true)
}

/// Encodes `SiegeDefenderList` (`0xcb`, `cddddb` with `dSSddddSSd` rows).
pub fn encode_siege_defender_list(
    castle_id: i32,
    state: i32,
    page_count: i32,
    current_page: i32,
    total_count: i32,
    defenders: &[SiegeDefenderEntry<'_>],
) -> Vec<u8> {
    let count = i32::try_from(defenders.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(0xcb, 28 + defenders.len().min(i32::MAX as usize) * 68);
    w.write_d(castle_id);
    w.write_d(state);
    w.write_d(page_count);
    w.write_d(current_page);
    w.write_d(total_count);
    w.write_d(count);
    for d in defenders.iter().take(i32::MAX as usize) {
        w.write_d(d.clan_id);
        w.write_s(d.clan_name);
        w.write_s(d.leader_name);
        w.write_d(d.crest_id);
        w.write_d(d.registered_time);
        w.write_d(d.defender_type);
        w.write_d(d.ally_id);
        w.write_s(d.ally_name);
        w.write_s(d.ally_leader_name);
        w.write_d(d.ally_crest_id);
    }
    w.finish(true)
}

/// Encodes `EventTrigger` (`0xcf`, `cdc`).
pub fn encode_event_trigger(event_id: i32, active: bool) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xcf, 8);
    w.write_d(event_id);
    w.write_c(u8::from(active));
    w.finish(true)
}

/// Encodes `SummonTimerExpired` (`0xd1`, `cdd`).
pub fn encode_summon_timer_expired(summon_object_id: i32, time_left_sec: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xd1, 12);
    w.write_d(summon_object_id);
    w.write_d(time_left_sec);
    w.finish(true)
}

/// Encodes `SendInSight` (`0xd2`, `cddddddd`).
#[allow(clippy::too_many_arguments)]
pub fn encode_send_in_sight(
    object_id: i32,
    kind: i32,
    param1: i32,
    param2: i32,
    radius_milli: i32,
    height_milli: i32,
    newly_created: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xd2, 32);
    w.write_d(object_id);
    w.write_d(kind);
    w.write_d(param1);
    w.write_d(param2);
    w.write_d(radius_milli);
    w.write_d(height_milli);
    w.write_d(newly_created);
    w.finish(true)
}

/// Encodes `NetPing` / auto-logout timestamp (`0xd3`, `cd`).
pub fn encode_net_ping(server_time_sec: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xd3, 8);
    w.write_d(server_time_sec);
    w.finish(true)
}

/// Encodes `HearSay` (`0xd5`, `cdSddSS`).
pub fn encode_hear_say(
    speaker_object_id: i32,
    speaker_name: &str,
    listener_object_id: i32,
    message_type: i32,
    text: &str,
    extra: &str,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(
        0xd5,
        24 + (speaker_name.len() + text.len() + extra.len()) * 2,
    );
    w.write_d(speaker_object_id);
    w.write_s(speaker_name);
    w.write_d(listener_object_id);
    w.write_d(message_type);
    w.write_s(text);
    w.write_s(extra);
    w.finish(true)
}

/// Encodes `MonRaceInfo` (`0xdd`, `cddb` with `d` count + `ddddddddffd` + 20 `c` + `d` per racer).
pub fn encode_mon_race_info(unknown1: i32, unknown2: i32, racers: &[MonRaceEntry]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xdd, 16 + racers.len() * 76);
    w.write_d(unknown1);
    w.write_d(unknown2);
    w.write_d(racers.len() as i32);
    for r in racers {
        w.write_d(r.object_id);
        w.write_d(r.npc_id);
        w.write_d(r.origin_x);
        w.write_d(r.origin_y);
        w.write_d(r.origin_z);
        w.write_d(r.end_x);
        w.write_d(r.end_y);
        w.write_d(r.end_z);
        w.write_f(r.collision_height);
        w.write_f(r.collision_radius);
        w.write_d(r.lane_id);
        w.write_b(&r.speeds);
        w.write_d(r.trailer);
    }
    w.finish(true)
}

/// Encodes `NpcHtmlMessage2` (`0xde`, `cSdd`).
pub fn encode_npc_html_message2(html: &str, param1: i32, param2: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xde, 16 + html.len() * 2);
    w.write_s(html);
    w.write_d(param1);
    w.write_d(param2);
    w.finish(true)
}

/// Encodes `StaticObjectState` (`0xe1`, `cdd`).
pub fn encode_static_object_state(state: i32, static_object_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xe1, 12);
    w.write_d(state);
    w.write_d(static_object_id);
    w.finish(true)
}

/// Encodes `SellSeedList` (`0xe8`, `cddhb` with tagged rows: `item_type2 < 3` => 11-field
/// `hdddhhdhhhd`, `3..=5` => compact 7-field `hdddhhd`).
pub fn encode_sell_seed_list(adena: i32, castle_id: i32, entries: &[SellSeedEntry]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xe8, 16 + entries.len() * 30);
    w.write_d(adena);
    w.write_d(castle_id);
    w.write_h_u16(entries.len().min(u16::MAX as usize) as u16);
    for e in entries.iter().take(u16::MAX as usize) {
        w.write_h(e.item_type1);
        w.write_d(e.object_id);
        w.write_d(e.item_id);
        w.write_d(e.count);
        w.write_h(e.item_type2);
        w.write_h(e.custom_type1);
        if (0..3).contains(&e.item_type2) {
            w.write_d(e.body_part);
            w.write_h(e.enchant_level);
            w.write_h(e.custom_type2);
            w.write_h(e.unknown_flag);
        }
        w.write_d(e.price);
    }
    w.finish(true)
}

/// Encodes `GMViewHennaInfo` with zero symbols (`0xea`, `cccccccdd`).
pub fn encode_gm_view_henna_info_empty(
    mod_int: u8,
    mod_str: u8,
    mod_con: u8,
    mod_men: u8,
    mod_dex: u8,
    mod_wit: u8,
    max_slots: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xea, 20);
    w.write_c(mod_int);
    w.write_c(mod_str);
    w.write_c(mod_con);
    w.write_c(mod_men);
    w.write_c(mod_dex);
    w.write_c(mod_wit);
    w.write_d(max_slots);
    w.write_d(0);
    w.finish(true)
}

/// Encodes `GMViewHennaInfo` (`0xea`, `cccccccddb` with `dd` entries).
pub fn encode_gm_view_henna_info(info: &GmViewHennaInfo<'_>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xea, 20 + info.symbols.len() * 8);
    w.write_c(info.mod_int);
    w.write_c(info.mod_str);
    w.write_c(info.mod_con);
    w.write_c(info.mod_men);
    w.write_c(info.mod_dex);
    w.write_c(info.mod_wit);
    w.write_d(info.max_slots);
    w.write_d(info.symbols.len() as i32);
    for sym in info.symbols {
        w.write_d(sym.symbol_id);
        w.write_d(sym.allowed);
    }
    w.finish(true)
}

/// Encodes `SellPreviewList` (`0xef`, `cdddhb` with `dhhd` rows).
pub fn encode_sell_preview_list(
    unknown: i32,
    adena: i32,
    list_id: i32,
    entries: &[SellPreviewEntry],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xef, 20 + entries.len() * 12);
    w.write_d(unknown);
    w.write_d(adena);
    w.write_d(list_id);
    w.write_h_u16(entries.len().min(u16::MAX as usize) as u16);
    for e in entries.iter().take(u16::MAX as usize) {
        w.write_d(e.item_id);
        w.write_h(e.item_type2);
        w.write_h(e.body_part);
        w.write_d(e.price);
    }
    w.finish(true)
}

/// Encodes `ShowPreview` (`0xf0`, `cb` with fixed 18 `d` item slots = 72 payload bytes, no count).
pub fn encode_show_preview(item_ids: &[i32; 18]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xf0, 80);
    for &item_id in item_ids {
        w.write_d(item_id);
    }
    w.finish(true)
}

/// Encodes `CameraMode` (`0xf1`, `cd`).
pub fn encode_camera_mode(enabled: bool) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xf1, 8);
    w.write_d(i32::from(enabled));
    w.finish(true)
}

/// Encodes `PetitionCheckIn` (`0xf6`, `c`).
pub fn encode_petition_check_in() -> Vec<u8> {
    PacketWriter::with_capacity(0xf6, 4).finish(true)
}

/// Encodes `AgitDecoVisibleInfo` (`0xf7`, `cdb` with fixed 32-byte payload).
pub fn encode_agit_deco_visible_info(agit_id: i32, decorations: &[u8; 32]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xf7, 40);
    w.write_d(agit_id);
    w.write_b(decorations);
    w.finish(true)
}

/// Encodes user timer/status quad (`0xf9`, `cdddd`).
pub fn encode_user_timer_state(p0: i32, p1: i32, p2: i32, p3: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xf9, 20);
    w.write_d(p0);
    w.write_d(p1);
    w.write_d(p2);
    w.write_d(p3);
    w.finish(true)
}

/// Encodes `FriendStatusUpdate` (`0xfb`, `cddSdd`).
pub fn encode_friend_status_update(
    action: i32,
    char_db_id: i32,
    name: &str,
    online: i32,
    object_id: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfb, 24 + name.len() * 2);
    w.write_d(action);
    w.write_d(char_db_id);
    w.write_s(name);
    w.write_d(online);
    w.write_d(object_id);
    w.finish(true)
}

/// Encodes `FriendLoginStatus` (`0xfc`, `cdSd`).
pub fn encode_friend_login_status(is_online: bool, name: &str, object_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfc, 16 + name.len() * 2);
    w.write_d(i32::from(is_online));
    w.write_s(name);
    w.write_d(object_id);
    w.finish(true)
}

/// Encodes `FriendSay` (`0xfd`, `cdSSS`).
pub fn encode_friend_say(
    error_code: i32,
    recipient: &str,
    sender: &str,
    message: &str,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(
        0xfd,
        16 + (recipient.len() + sender.len() + message.len()) * 2,
    );
    w.write_d(error_code);
    w.write_s(recipient);
    w.write_s(sender);
    w.write_s(message);
    w.finish(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::PacketReader;

    fn assert_eof_checksum_padded(r: &mut PacketReader<'_>) {
        let off = r.offset();
        let aligned4 = (off + 3) & !3;
        let expected_total = aligned4 + 4 + ((aligned4 + 4) % 8);
        assert_eq!(expected_total % 8, 0);
        assert_eq!(
            off + r.remaining(),
            expected_total,
            "unexpected trailing checksum padding"
        );
        let rem = r.remaining();
        assert!(r.read_b(rem).unwrap().iter().all(|&b| b == 0));
    }

    #[test]
    fn party_match_tutorial_radar_ally_and_camera_packets() {
        let pm = encode_party_match_list(
            1,
            2,
            &[PartyMatchRoomEntry {
                room_id: 10,
                title: "LFP",
                location: 4,
                min_level: 20,
                max_level: 40,
                member_count: 3,
                max_members: 9,
                leader_name: "Lead",
            }],
        );
        let mut r = PacketReader::new(&pm);
        assert_eq!(r.opcode(), Some(0x96));
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (1, 2, 1)
        );
        assert_eq!(r.read_d().unwrap(), 10);
        assert_eq!(r.read_s().unwrap(), "LFP");
        for expected in [4, 20, 40, 3, 9] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(r.read_s().unwrap(), "Lead");
        assert_eof_checksum_padded(&mut r);

        let pd = encode_party_match_detail(&PartyMatchDetail {
            room_id: 10,
            max_members: 9,
            min_level: 20,
            max_level: 40,
            loot_type: 1,
            location: 4,
            title: "Raid",
        });
        let mut r = PacketReader::new(&pd);
        assert_eq!(r.opcode(), Some(0x97));
        for expected in [10, 9, 20, 40, 1, 4] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(r.read_s().unwrap(), "Raid");
        assert_eof_checksum_padded(&mut r);

        let sobj = encode_static_object(100, 200);
        let mut r = PacketReader::new(&sobj);
        assert_eq!(r.opcode(), Some(0x99));
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (100, 200));
        assert_eof_checksum_padded(&mut r);

        let tut = encode_tutorial_show_html("<html>ok</html>");
        let mut r = PacketReader::new(&tut);
        assert_eq!(r.opcode(), Some(0xa0));
        assert_eq!(r.read_s().unwrap(), "<html>ok</html>");
        assert_eof_checksum_padded(&mut r);

        for (pkt, op) in [
            (encode_tutorial_close_html(), 0xa3),
            (encode_normal_camera(), 0xc8),
            (encode_petition_check_in(), 0xf6),
        ] {
            let mut r = PacketReader::new(&pkt);
            assert_eq!(r.opcode(), Some(op));
            assert_eq!(pkt.len(), 8);
            assert_eof_checksum_padded(&mut r);
        }

        for (pkt, op, val) in [
            (encode_tutorial_show_question_mark(5), 0xa1, 5),
            (encode_tutorial_enable_client_event(8), 0xa2, 8),
            (encode_ally_join_result(1), 0xa9, 1),
            (encode_ally_withdraw_result(0), 0xaa, 0),
            (encode_ally_oust_result(0), 0xab, 0),
            (encode_ally_dismiss_result(0), 0xac, 0),
            (encode_ally_crest_set_result(1), 0xad, 1),
            (encode_kick_ack(1), 0xaf, 1),
            (encode_net_ping(12345), 0xd3, 12345),
            (encode_camera_mode(true), 0xf1, 1),
        ] {
            let mut r = PacketReader::new(&pkt);
            assert_eq!(r.opcode(), Some(op));
            assert_eq!(r.read_d().unwrap(), val);
            assert_eof_checksum_padded(&mut r);
        }

        for (pkt, op) in [(encode_show_radar(1, 2, 3), 0xa4), (encode_delete_radar(1, 2, 3), 0xa5)] {
            let mut r = PacketReader::new(&pkt);
            assert_eq!(r.opcode(), Some(op));
            assert_eq!(
                (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
                (1, 2, 3)
            );
            assert_eof_checksum_padded(&mut r);
        }

        let cam = encode_special_camera(&SpecialCameraParams {
            object_id: 1,
            distance: 2,
            yaw: 3,
            pitch: 4,
            time_ms: 5,
            duration_ms: 6,
            turn_angle: 7,
            rise_angle: 8,
            widescreen: 0,
        });
        let mut r = PacketReader::new(&cam);
        assert_eq!(r.opcode(), Some(0xc7));
        for expected in [1, 2, 3, 4, 5, 6, 7, 8, 0] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);
    }

    #[test]
    fn pet_ally_vehicle_siege_monrace_henna_and_friend_packets() {
        let pet = encode_pet_inventory_update(&[InventoryUpdateEntry {
            change_type: 1,
            item_type1: 1,
            object_id: 20,
            item_id: 30,
            count: 1,
            item_type2: 1,
            custom_type1: 0,
            is_equipped: 1,
            body_part: 256,
            enchant_level: 7,
            custom_type2: 9,
        }]);
        let mut r = PacketReader::new(&pet);
        assert_eq!(r.opcode(), Some(0xb3));
        assert_eq!(r.read_h().unwrap(), 1);
        assert_eq!((r.read_h().unwrap(), r.read_h().unwrap()), (1, 1));
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (20, 30, 1)
        );
        assert_eq!(
            (r.read_h().unwrap(), r.read_h().unwrap(), r.read_h().unwrap()),
            (1, 0, 1)
        );
        assert_eq!(r.read_d().unwrap(), 256);
        assert_eq!((r.read_h().unwrap(), r.read_h().unwrap()), (7, 9));
        assert_eof_checksum_padded(&mut r);

        let ally = encode_alliance_info(&AllianceInfo {
            ally_name: "Ally",
            total_members: 20,
            online_members: 10,
            leader_clan_name: "LeadClan",
            leader_name: "Lead",
            clans: &[AllianceClanEntry {
                clan_name: "C1",
                crest_id: 99,
                level: 5,
                leader_name: "L1",
                member_count: 20,
                online_count: 10,
            }],
        });
        let mut r = PacketReader::new(&ally);
        assert_eq!(r.opcode(), Some(0xb4));
        assert_eq!(r.read_s().unwrap(), "Ally");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (20, 10));
        assert_eq!(r.read_s().unwrap(), "LeadClan");
        assert_eq!(r.read_s().unwrap(), "Lead");
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_s().unwrap(), "C1");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (99, 5));
        assert_eq!(r.read_s().unwrap(), "L1");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (20, 10));
        assert_eof_checksum_padded(&mut r);

        let ally_empty = encode_alliance_info_empty("Ally", 0, 0, "C", "L");
        let mut r = PacketReader::new(&ally_empty);
        assert_eq!(r.opcode(), Some(0xb4));
        assert_eq!(r.read_s().unwrap(), "Ally");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (0, 0));
        assert_eq!(r.read_s().unwrap(), "C");
        assert_eq!(r.read_s().unwrap(), "L");
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eof_checksum_padded(&mut r);

        let veh = encode_vehicle_started(70, 1);
        let mut r = PacketReader::new(&veh);
        assert_eq!(r.opcode(), Some(0xba));
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (70, 1));
        assert_eof_checksum_padded(&mut r);

        let fly = encode_fly_to_location(1, 2, 3, 4, 5, 6, 7);
        let mut r = PacketReader::new(&fly);
        assert_eq!(r.opcode(), Some(0xc5));
        for expected in [1, 2, 3, 4, 5, 6, 7] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        let s_info = encode_siege_info(&SiegeInfo {
            castle_id: 3,
            is_owner: 1,
            owner_clan_id: 50,
            owner_clan_name: "GiranClan",
            owner_leader_name: "Lord",
            ally_id: 1,
            ally_name: "GiranAlly",
            now_time_sec: 1000,
            siege_time_sec: 2000,
            selectable_times_sec: &[2100, 2200],
        });
        let mut r = PacketReader::new(&s_info);
        assert_eq!(r.opcode(), Some(0xc9));
        for expected in [3, 1, 50] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(r.read_s().unwrap(), "GiranClan");
        assert_eq!(r.read_s().unwrap(), "Lord");
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_s().unwrap(), "GiranAlly");
        for expected in [1000, 2000, 2, 2100, 2200] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        let s_empty = encode_siege_info_empty(1, 10, 20);
        let mut r = PacketReader::new(&s_empty);
        assert_eq!(r.opcode(), Some(0xc9));
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()), (1, 0, 0));
        assert_eq!(r.read_s().unwrap(), "");
        assert_eq!(r.read_s().unwrap(), "");
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_s().unwrap(), "");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()), (10, 20, 0));
        assert_eof_checksum_padded(&mut r);

        let att_empty = encode_siege_attacker_list_empty(1, 1, 2);
        let mut r = PacketReader::new(&att_empty);
        assert_eq!(r.opcode(), Some(0xca));
        for expected in [1, 1, 0, 2, 0, 0] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        let def_empty = encode_siege_defender_list_empty(4, 1, 3);
        let mut r = PacketReader::new(&def_empty);
        assert_eq!(r.opcode(), Some(0xcb));
        for expected in [4, 1, 0, 3, 0, 0] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        let att = encode_siege_attacker_list(
            3,
            1,
            2,
            0,
            65,
            &[SiegeAttackerEntry {
                clan_id: 9,
                clan_name: "Att",
                leader_name: "AL",
                crest_id: 1,
                registered_time: 2,
                ally_id: 3,
                ally_name: "AA",
                ally_leader_name: "AAL",
                ally_crest_id: 4,
            }],
        );
        let mut r = PacketReader::new(&att);
        assert_eq!(r.opcode(), Some(0xca));
        for expected in [3, 1, 2, 0, 65, 1, 9] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(r.read_s().unwrap(), "Att");
        assert_eq!(r.read_s().unwrap(), "AL");
        for expected in [1, 2, 3] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(r.read_s().unwrap(), "AA");
        assert_eq!(r.read_s().unwrap(), "AAL");
        assert_eq!(r.read_d().unwrap(), 4);
        assert_eof_checksum_padded(&mut r);

        let def = encode_siege_defender_list(
            3,
            1,
            2,
            1,
            66,
            &[SiegeDefenderEntry {
                clan_id: 10,
                clan_name: "Def",
                leader_name: "DL",
                crest_id: 1,
                registered_time: 2,
                defender_type: 1,
                ally_id: 3,
                ally_name: "DA",
                ally_leader_name: "DAL",
                ally_crest_id: 4,
            }],
        );
        let mut r = PacketReader::new(&def);
        assert_eq!(r.opcode(), Some(0xcb));
        for expected in [3, 1, 2, 1, 66, 1, 10] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(r.read_s().unwrap(), "Def");
        assert_eq!(r.read_s().unwrap(), "DL");
        for expected in [1, 2, 1, 3] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(r.read_s().unwrap(), "DA");
        assert_eq!(r.read_s().unwrap(), "DAL");
        assert_eq!(r.read_d().unwrap(), 4);
        assert_eof_checksum_padded(&mut r);

        let trig = encode_event_trigger(55, true);
        let mut r = PacketReader::new(&trig);
        assert_eq!(r.opcode(), Some(0xcf));
        assert_eq!(r.read_d().unwrap(), 55);
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eof_checksum_padded(&mut r);

        let sum_t = encode_summon_timer_expired(7, 30);
        let mut r = PacketReader::new(&sum_t);
        assert_eq!(r.opcode(), Some(0xd1));
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (7, 30));
        assert_eof_checksum_padded(&mut r);

        let insight = encode_send_in_sight(1, 2, 3, 4, 500, 600, 1);
        let mut r = PacketReader::new(&insight);
        assert_eq!(r.opcode(), Some(0xd2));
        for expected in [1, 2, 3, 4, 500, 600, 1] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        let hear = encode_hear_say(1, "Sp", 2, 0, "Hi", "");
        let mut r = PacketReader::new(&hear);
        assert_eq!(r.opcode(), Some(0xd5));
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_s().unwrap(), "Sp");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (2, 0));
        assert_eq!(r.read_s().unwrap(), "Hi");
        assert_eq!(r.read_s().unwrap(), "");
        assert_eof_checksum_padded(&mut r);

        let race = encode_mon_race_info(
            1,
            2,
            &[MonRaceEntry {
                object_id: 90,
                npc_id: 1003003,
                origin_x: 1,
                origin_y: 2,
                origin_z: 3,
                end_x: 4,
                end_y: 5,
                end_z: 6,
                collision_height: 15.0,
                collision_radius: 10.0,
                lane_id: 0,
                speeds: [5; 20],
                trailer: 0,
            }],
        );
        let mut r = PacketReader::new(&race);
        assert_eq!(r.opcode(), Some(0xdd));
        for expected in [1, 2, 1, 90, 1003003, 1, 2, 3, 4, 5, 6] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(r.read_f().unwrap(), 15.0);
        assert_eq!(r.read_f().unwrap(), 10.0);
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_b(20).unwrap(), &[5; 20]);
        assert_eq!(r.read_d().unwrap(), 0);
        // Header + 1 racer = 89B -> finish(true) pads to 96B (8B checksum alignment, all zeros).
        let expected_finish = ((r.offset() + 4) + 7) & !7;
        assert_eq!(race.len(), expected_finish);
        assert_eq!(race.len() % 8, 0);
        let pad_len = r.remaining();
        assert!(r.read_b(pad_len).unwrap().iter().all(|&b| b == 0));

        let html2 = encode_npc_html_message2("hi", 1, 2);
        let mut r = PacketReader::new(&html2);
        assert_eq!(r.opcode(), Some(0xde));
        assert_eq!(r.read_s().unwrap(), "hi");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (1, 2));
        assert_eof_checksum_padded(&mut r);

        let sstate = encode_static_object_state(1, 200);
        let mut r = PacketReader::new(&sstate);
        assert_eq!(r.opcode(), Some(0xe1));
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (1, 200));
        assert_eof_checksum_padded(&mut r);

        let seeds = encode_sell_seed_list(
            1000,
            3,
            &[
                SellSeedEntry {
                    item_type1: 4,
                    object_id: 11,
                    item_id: 5000,
                    count: 5,
                    item_type2: 5,
                    custom_type1: 0,
                    body_part: 0,
                    enchant_level: 0,
                    custom_type2: 0,
                    unknown_flag: 0,
                    price: 25,
                },
                SellSeedEntry {
                    item_type1: 0,
                    object_id: 12,
                    item_id: 2369,
                    count: 1,
                    item_type2: 0,
                    custom_type1: 1,
                    body_part: 128,
                    enchant_level: 3,
                    custom_type2: 2,
                    unknown_flag: 4,
                    price: 99,
                },
            ],
        );
        let mut r = PacketReader::new(&seeds);
        assert_eq!(r.opcode(), Some(0xe8));
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (1000, 3));
        // Compact 7-field row for type2 == 5
        assert_eq!((r.read_h().unwrap(), r.read_h().unwrap()), (2, 4));
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (11, 5000, 5)
        );
        assert_eq!((r.read_h().unwrap(), r.read_h().unwrap()), (5, 0));
        assert_eq!(r.read_d().unwrap(), 25);
        // Full 11-field row for type2 == 0
        assert_eq!(r.read_h().unwrap(), 0);
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (12, 2369, 1)
        );
        assert_eq!((r.read_h().unwrap(), r.read_h().unwrap()), (0, 1));
        assert_eq!(r.read_d().unwrap(), 128);
        assert_eq!(
            (r.read_h().unwrap(), r.read_h().unwrap(), r.read_h().unwrap()),
            (3, 2, 4)
        );
        assert_eq!(r.read_d().unwrap(), 99);
        assert_eof_checksum_padded(&mut r);

        let henna_empty = encode_gm_view_henna_info_empty(1, 2, 3, 4, 5, 6, 3);
        let mut r = PacketReader::new(&henna_empty);
        assert_eq!(r.opcode(), Some(0xea));
        assert_eq!(r.read_b(6).unwrap(), &[1, 2, 3, 4, 5, 6]);
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (3, 0));
        assert_eof_checksum_padded(&mut r);

        let henna = encode_gm_view_henna_info(&GmViewHennaInfo {
            mod_int: 1,
            mod_str: 2,
            mod_con: 3,
            mod_men: 4,
            mod_dex: 5,
            mod_wit: 6,
            max_slots: 3,
            symbols: &[GmViewHennaEntry {
                symbol_id: 7,
                allowed: 1,
            }],
        });
        let mut r = PacketReader::new(&henna);
        assert_eq!(r.opcode(), Some(0xea));
        assert_eq!(r.read_b(6).unwrap(), &[1, 2, 3, 4, 5, 6]);
        for expected in [3, 1, 7, 1] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        let prev = encode_sell_preview_list(
            0,
            1000,
            40,
            &[SellPreviewEntry {
                item_id: 1,
                item_type2: 0,
                body_part: 128,
                price: 50,
            }],
        );
        let mut r = PacketReader::new(&prev);
        assert_eq!(r.opcode(), Some(0xef));
        for expected in [0, 1000, 40] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eq!(r.read_h().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!((r.read_h().unwrap(), r.read_h().unwrap()), (0, 128));
        assert_eq!(r.read_d().unwrap(), 50);
        assert_eof_checksum_padded(&mut r);

        let slots: [i32; 18] = core::array::from_fn(|i| 100 + i as i32);
        let show_prev = encode_show_preview(&slots);
        let mut r = PacketReader::new(&show_prev);
        assert_eq!(r.opcode(), Some(0xf0));
        for &expected in &slots {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);
        assert_eq!(show_prev.len(), 80);

        let deco = [0xabu8; 32];
        let agit = encode_agit_deco_visible_info(44, &deco);
        let mut r = PacketReader::new(&agit);
        assert_eq!(r.opcode(), Some(0xf7));
        assert_eq!(r.read_d().unwrap(), 44);
        assert_eq!(r.read_b(32).unwrap(), &deco);
        assert_eof_checksum_padded(&mut r);

        let ut = encode_user_timer_state(1, 2, 3, 4);
        let mut r = PacketReader::new(&ut);
        assert_eq!(r.opcode(), Some(0xf9));
        for expected in [1, 2, 3, 4] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        let fsu = encode_friend_status_update(1, 9, "F", 1, 77);
        let mut r = PacketReader::new(&fsu);
        assert_eq!(r.opcode(), Some(0xfb));
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (1, 9));
        assert_eq!(r.read_s().unwrap(), "F");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (1, 77));
        assert_eof_checksum_padded(&mut r);

        let fls = encode_friend_login_status(true, "F", 77);
        let mut r = PacketReader::new(&fls);
        assert_eq!(r.opcode(), Some(0xfc));
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_s().unwrap(), "F");
        assert_eq!(r.read_d().unwrap(), 77);
        assert_eof_checksum_padded(&mut r);

        let eq = encode_earthquake(100, -200, -300, 20, 3, 1);
        let mut r = PacketReader::new(&eq);
        assert_eq!(r.opcode(), Some(0xc4));
        for expected in [100, -200, -300, 20, 3, 1] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        let nick = encode_nickname_changed(42, "Knight");
        let mut r = PacketReader::new(&nick);
        assert_eq!(r.opcode(), Some(0xcc));
        assert_eq!(r.read_d().unwrap(), 42);
        assert_eq!(r.read_s().unwrap(), "Knight");
        assert_eof_checksum_padded(&mut r);

        let ps = encode_pledge_status_changed(1, 2, 3, 4, 5, 6);
        let mut r = PacketReader::new(&ps);
        assert_eq!(r.opcode(), Some(0xcd));
        for expected in [1, 2, 3, 4, 5, 6] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        let fsay = encode_friend_say(0, "Dst", "Src", "Hey");
        let mut r = PacketReader::new(&fsay);
        assert_eq!(r.opcode(), Some(0xfd));
        assert_eq!(r.read_d().unwrap(), 0);
        assert_eq!(r.read_s().unwrap(), "Dst");
        assert_eq!(r.read_s().unwrap(), "Src");
        assert_eq!(r.read_s().unwrap(), "Hey");
        assert_eof_checksum_padded(&mut r);
    }
}
