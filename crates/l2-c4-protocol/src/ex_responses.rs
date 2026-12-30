//! Canonical Lineage 2 Chronicle 4 (protocol 656) extended `S->C` (`0xfe:*`) encoders.
//!
//! Covers the 32 extended server-to-client sub-opcodes (`0xfe:0x0001..=0x0030`) outside the
//! existing fishing, storage, enchant-skill, manor-setting, auto-shot, and Olympiad codecs.
//! Every encoder uses typed parameter structs and writes the exact wire field widths
//! (`c`, `h`, `d`, `f`, `S`, `b`) without unsafe code or external dependencies.
//!
//! Frames are finalized with `finish(true)` (4-byte alignment plus trailing checksum
//! slot and 8-byte Blowfish block alignment), matching canonical C4 protocol 656 framing.

use crate::wire::PacketWriter;

/// One match entry in `ExEventMatchList` (`0xfe:0x0002`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventMatchListEntry<'a> {
    pub match_id: i32,
    pub team1_name: &'a str,
    pub team2_name: &'a str,
}

/// One participant row in `ExEventMatchTeamInfo` (`0xfe:0x0006`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventMatchTeamMember<'a> {
    pub object_id: i32,
    pub name: &'a str,
    pub cur_cp: i32,
    pub max_cp: i32,
    pub cur_hp: i32,
    pub max_hp: i32,
    pub cur_mp: i32,
    pub max_mp: i32,
    pub level: i32,
    pub class_id: i32,
    pub sex: i32,
    pub race: i32,
}

/// One effect row in `ExEventMatchSpelledInfo` (`0xfe:0x000a`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventMatchSpellEffect {
    pub skill_id: i32,
    pub level: i16,
    pub duration_sec: i32,
}

/// Full payload for `ExEventMatchUserInfo` (`0xfe:0x0008`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventMatchUserInfo<'a> {
    pub object_id: i32,
    pub name: &'a str,
    pub cur_cp: i32,
    pub max_cp: i32,
    pub cur_hp: i32,
    pub max_hp: i32,
    pub cur_mp: i32,
    pub max_mp: i32,
    pub level: i32,
    pub class_id: i32,
}

/// Full payload for `ExEventMatchInfo` (`0xfe:0x0009`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventMatchInfo {
    pub match_id: i32,
    pub match_state: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub fence_width: i32,
    pub fence_height: i32,
}

/// Full payload for `ExEventMatchObserver` ON (`0xfe:0x0003`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventMatchObserverOn<'a> {
    pub match_id: i32,
    pub match_rule: u8,
    pub team1_name: &'a str,
    pub team2_name: &'a str,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// One member row in `ExPartyRoomMember` (`0xfe:0x000e`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyRoomMemberEntry<'a> {
    pub object_id: i32,
    pub name: &'a str,
    pub class_id: i32,
    pub level: i32,
    pub location: i32,
    pub member_role: i32,
}

/// Full payload for `ExManagePartyRoomMember` (`0xfe:0x0010`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagePartyRoomMember<'a> {
    pub update_type: i32,
    pub object_id: i32,
    pub name: &'a str,
    pub class_id: i32,
    pub level: i32,
    pub location: i32,
    pub member_role: i32,
}

/// One manor row in `ExShowManorList` (`0xfe:0x001b`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManorListEntry<'a> {
    pub manor_id: i32,
    pub name: &'a str,
}

/// One seed entry in `ExShowSeedInfo` (`0xfe:0x001c`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedInfoEntry<'a> {
    pub seed_id: i32,
    pub can_produce: i32,
    pub start_produce: i32,
    pub price: i32,
    pub level: i32,
    pub reward1_items: &'a [i32],
    pub reward2_items: &'a [i32],
}

/// One crop entry in `ExShowCropInfo` (`0xfe:0x001d`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CropInfoEntry<'a> {
    pub crop_id: i32,
    pub can_purchase: i32,
    pub start_purchase: i32,
    pub price: i32,
    pub reward_type: u8,
    pub level: i32,
    pub reward1_items: &'a [i32],
    pub reward2_items: &'a [i32],
}

/// One default manor entry in `ExShowManorDefaultInfo` (`0xfe:0x001e`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManorDefaultInfoEntry<'a> {
    pub crop_id: i32,
    pub level: i32,
    pub seed_price: i32,
    pub crop_price: i32,
    pub reward1_items: &'a [i32],
    pub reward2_items: &'a [i32],
}

/// One procured crop row in `ExShowProcureCropList` (`0xfe:0x0021`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcureCropListEntry<'a> {
    pub object_id: i32,
    pub item_id: i32,
    pub level: i32,
    pub reward1_items: &'a [i32],
    pub reward2_items: &'a [i32],
    pub manor_id: i32,
    pub amount: i32,
    pub price: i32,
    pub reward_type: u8,
    pub seed_id: i32,
}

/// One castle row in `ExShowProcureCropDetail` (`0xfe:0x0022`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcureCropDetailEntry {
    pub manor_id: i32,
    pub amount: i32,
    pub price: i32,
    pub reward_type: u8,
}

/// One hero row in `ExHeroList` (`0xfe:0x0023`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeroListEntry<'a> {
    pub name: &'a str,
    pub class_id: i32,
    pub clan_name: &'a str,
    pub clan_crest_id: i32,
    pub ally_name: &'a str,
    pub ally_crest_id: i32,
    pub count: i32,
}

/// One primitive shape in `ExServerPrimitive` (`0xfe:0x0024`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerPrimitiveShape {
    Point {
        x: i32,
        y: i32,
        z: i32,
    },
    Line {
        x1: i32,
        y1: i32,
        z1: i32,
        x2: i32,
        y2: i32,
        z2: i32,
    },
}

/// Header + shapes for `ExServerPrimitive` (`0xfe:0x0024`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerPrimitivePacket<'a> {
    pub name: &'a str,
    pub origin_x: i32,
    pub origin_y: i32,
    pub origin_z: i32,
    pub color: i32,
    pub life_or_radius: i32,
    pub shapes: &'a [ServerPrimitiveShape],
}

/// One member row in `ExEventMatchManage` (`0xfe:0x002f`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventMatchManageMember<'a> {
    pub team_index: u8,
    pub is_leader: u8,
    pub object_id: i32,
    pub name: &'a str,
    pub class_id: i32,
    pub level: i32,
}

/// Full payload for `ExEventMatchManage` (`0xfe:0x002f`, `chdccScScdb` with `ccdSdd` entries).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventMatchManage<'a> {
    pub match_id: i32,
    pub match_rule: u8,
    pub match_state: u8,
    pub team1_name: &'a str,
    pub team1_locked: u8,
    pub team2_name: &'a str,
    pub team2_locked: u8,
    pub members: &'a [EventMatchManageMember<'a>],
}

/// One party summary row in `ExMultiPartyCommandChannelInfo` (`0xfe:0x0030`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandChannelPartyEntry<'a> {
    pub leader_name: &'a str,
    pub leader_object_id: i32,
}

fn write_manor_reward_pair(w: &mut PacketWriter, reward1: &[i32], reward2: &[i32]) {
    w.write_c(reward1.len().min(u8::MAX as usize) as u8);
    for &item_id in reward1.iter().take(u8::MAX as usize) {
        w.write_d(item_id);
    }
    w.write_c(reward2.len().min(u8::MAX as usize) as u8);
    for &item_id in reward2.iter().take(u8::MAX as usize) {
        w.write_d(item_id);
    }
}

/// Encodes `ExRegMax` (`0xfe:0x0001`, `chb` with `dddf` body).
pub fn encode_ex_reg_max(count: i32, duration_sec: i32, interval_sec: i32, ratio: f64) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 32);
    w.write_h_u16(0x0001)
        .write_d(count)
        .write_d(duration_sec)
        .write_d(interval_sec)
        .write_f(ratio);
    w.finish(true)
}

/// Encodes `ExEventMatchList` (`0xfe:0x0002`, `chdb` with `dSS` entries).
pub fn encode_ex_event_match_list(entries: &[EventMatchListEntry<'_>]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 16 + entries.len() * 32);
    w.write_h_u16(0x0002);
    w.write_d(entries.len() as i32);
    for entry in entries {
        w.write_d(entry.match_id);
        w.write_s(entry.team1_name);
        w.write_s(entry.team2_name);
    }
    w.finish(true)
}

/// Encodes `ExEventMatchObserver` OFF (`0xfe:0x0003`, `chdc`).
pub fn encode_ex_event_match_observer_off(match_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 16);
    w.write_h_u16(0x0003);
    w.write_d(match_id);
    w.write_c(0);
    w.finish(true)
}

/// Encodes `ExEventMatchObserver` ON (`0xfe:0x0003`, `chdccSSddd`).
pub fn encode_ex_event_match_observer_on(info: &EventMatchObserverOn<'_>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(
        0xfe,
        40 + (info.team1_name.len() + info.team2_name.len()) * 2,
    );
    w.write_h_u16(0x0003);
    w.write_d(info.match_id);
    w.write_c(1);
    w.write_c(info.match_rule);
    w.write_s(info.team1_name);
    w.write_s(info.team2_name);
    w.write_d(info.x);
    w.write_d(info.y);
    w.write_d(info.z);
    w.finish(true)
}

/// Encodes `ExEventMatchMessage` (`0xfe:0x0004`, `chcS`).
pub fn encode_ex_event_match_message(msg_type: u8, message: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 16 + message.len() * 2);
    w.write_h_u16(0x0004);
    w.write_c(msg_type);
    w.write_s(message);
    w.finish(true)
}

/// Encodes `ExEventMatchScore` (`0xfe:0x0005`, `chddd`).
pub fn encode_ex_event_match_score(match_id: i32, team1_score: i32, team2_score: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 20);
    w.write_h_u16(0x0005);
    w.write_d(match_id);
    w.write_d(team1_score);
    w.write_d(team2_score);
    w.finish(true)
}

/// Encodes `ExEventMatchTeamInfo` (`0xfe:0x0006`, `chdcdb` with `dSdddddddddd` entries).
pub fn encode_ex_event_match_team_info(
    match_id: i32,
    team_index: u8,
    members: &[EventMatchTeamMember<'_>],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 24 + members.len() * 64);
    w.write_h_u16(0x0006);
    w.write_d(match_id);
    w.write_c(team_index);
    w.write_d(members.len() as i32);
    for m in members {
        w.write_d(m.object_id);
        w.write_s(m.name);
        w.write_d(m.cur_cp);
        w.write_d(m.max_cp);
        w.write_d(m.cur_hp);
        w.write_d(m.max_hp);
        w.write_d(m.cur_mp);
        w.write_d(m.max_mp);
        w.write_d(m.level);
        w.write_d(m.class_id);
        w.write_d(m.sex);
        w.write_d(m.race);
    }
    w.finish(true)
}

/// Encodes `ExEventMatchCreate` (`0xfe:0x0007`, `chd`).
pub fn encode_ex_event_match_create(match_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 12);
    w.write_h_u16(0x0007);
    w.write_d(match_id);
    w.finish(true)
}

/// Encodes `ExEventMatchUserInfo` (`0xfe:0x0008`, `chdSdddddddd`).
pub fn encode_ex_event_match_user_info(info: &EventMatchUserInfo<'_>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 48 + info.name.len() * 2);
    w.write_h_u16(0x0008);
    w.write_d(info.object_id);
    w.write_s(info.name);
    w.write_d(info.cur_cp);
    w.write_d(info.max_cp);
    w.write_d(info.cur_hp);
    w.write_d(info.max_hp);
    w.write_d(info.cur_mp);
    w.write_d(info.max_mp);
    w.write_d(info.level);
    w.write_d(info.class_id);
    w.finish(true)
}

/// Encodes `ExEventMatchInfo` (`0xfe:0x0009`, `chddddddd`).
pub fn encode_ex_event_match_info(info: &EventMatchInfo) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 36);
    w.write_h_u16(0x0009);
    w.write_d(info.match_id);
    w.write_d(info.match_state);
    w.write_d(info.x);
    w.write_d(info.y);
    w.write_d(info.z);
    w.write_d(info.fence_width);
    w.write_d(info.fence_height);
    w.finish(true)
}

/// Encodes `ExEventMatchSpelledInfo` (`0xfe:0x000a`, `chdddb` with `dhd` entries).
pub fn encode_ex_event_match_spelled_info(
    match_id: i32,
    object_id: i32,
    effects: &[EventMatchSpellEffect],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 20 + effects.len() * 10);
    w.write_h_u16(0x000a);
    w.write_d(match_id);
    w.write_d(object_id);
    w.write_d(effects.len() as i32);
    for eff in effects {
        w.write_d(eff.skill_id);
        w.write_h(eff.level);
        w.write_d(eff.duration_sec);
    }
    w.finish(true)
}

/// Encodes `ExEventMatchFirecracker` (`0xfe:0x000b`, `chd`).
pub fn encode_ex_event_match_firecracker(object_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 12);
    w.write_h_u16(0x000b);
    w.write_d(object_id);
    w.finish(true)
}

/// Encodes `ExEventMatchTeamUnlocked` (`0xfe:0x000c`, `chdc`).
pub fn encode_ex_event_match_team_unlocked(match_id: i32, team_index: u8) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 16);
    w.write_h_u16(0x000c);
    w.write_d(match_id);
    w.write_c(team_index);
    w.finish(true)
}

/// Encodes `ExEventMatchGMTest` (`0xfe:0x000d`, `ch`).
pub fn encode_ex_event_match_gm_test() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 8);
    w.write_h_u16(0x000d);
    w.finish(true)
}

/// Encodes `ExPartyRoomMember` (`0xfe:0x000e`, `chddb` with `dSdddd` entries).
pub fn encode_ex_party_room_member(
    player_role: i32,
    members: &[PartyRoomMemberEntry<'_>],
) -> Vec<u8> {
    let count = i32::try_from(members.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(0xfe, 20 + members.len().min(i32::MAX as usize) * 36);
    w.write_h_u16(0x000e);
    w.write_d(player_role);
    w.write_d(count);
    for m in members.iter().take(i32::MAX as usize) {
        w.write_d(m.object_id);
        w.write_s(m.name);
        w.write_d(m.class_id);
        w.write_d(m.level);
        w.write_d(m.location);
        w.write_d(m.member_role);
    }
    w.finish(true)
}

/// Encodes `ExClosePartyRoom` (`0xfe:0x000f`, `ch`).
pub fn encode_ex_close_party_room() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 8);
    w.write_h_u16(0x000f);
    w.finish(true)
}

/// Encodes `ExManagePartyRoomMember` (`0xfe:0x0010`, `chddSdddd`).
pub fn encode_ex_manage_party_room_member(member: &ManagePartyRoomMember<'_>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 40 + member.name.len() * 2);
    w.write_h_u16(0x0010);
    w.write_d(member.update_type);
    w.write_d(member.object_id);
    w.write_s(member.name);
    w.write_d(member.class_id);
    w.write_d(member.level);
    w.write_d(member.location);
    w.write_d(member.member_role);
    w.finish(true)
}

/// Encodes `ExShowQuestInfo` (`0xfe:0x0019`, `ch`).
pub fn encode_ex_show_quest_info() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 8);
    w.write_h_u16(0x0019);
    w.finish(true)
}

/// Encodes `ExShowQuestMark` (`0xfe:0x001a`, `chd`).
pub fn encode_ex_show_quest_mark(quest_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 12);
    w.write_h_u16(0x001a);
    w.write_d(quest_id);
    w.finish(true)
}

/// Encodes `ExShowManorList` (`0xfe:0x001b`, `chdb` with `dS` entries).
pub fn encode_ex_show_manor_list(entries: &[ManorListEntry<'_>]) -> Vec<u8> {
    let count = i32::try_from(entries.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(0xfe, 16 + entries.len().min(i32::MAX as usize) * 24);
    w.write_h_u16(0x001b);
    w.write_d(count);
    for entry in entries.iter().take(i32::MAX as usize) {
        w.write_d(entry.manor_id);
        w.write_s(entry.name);
    }
    w.finish(true)
}

/// Encodes `ExShowSeedInfo` (`0xfe:0x001c`, `chcdddb` with `ddddd` + reward pairs).
pub fn encode_ex_show_seed_info(
    hide_buttons: bool,
    manor_id: i32,
    next_period: i32,
    seeds: &[SeedInfoEntry<'_>],
) -> Vec<u8> {
    let count = i32::try_from(seeds.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(0xfe, 24 + seeds.len().min(i32::MAX as usize) * 32);
    w.write_h_u16(0x001c);
    w.write_c(u8::from(hide_buttons));
    w.write_d(manor_id);
    w.write_d(next_period);
    w.write_d(count);
    for s in seeds.iter().take(i32::MAX as usize) {
        w.write_d(s.seed_id);
        w.write_d(s.can_produce);
        w.write_d(s.start_produce);
        w.write_d(s.price);
        w.write_d(s.level);
        write_manor_reward_pair(&mut w, s.reward1_items, s.reward2_items);
    }
    w.finish(true)
}

/// Encodes `ExShowCropInfo` (`0xfe:0x001d`, `chcdddb` with `ddddcd` + reward pairs).
pub fn encode_ex_show_crop_info(
    hide_buttons: bool,
    manor_id: i32,
    next_period: i32,
    crops: &[CropInfoEntry<'_>],
) -> Vec<u8> {
    let count = i32::try_from(crops.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(0xfe, 24 + crops.len().min(i32::MAX as usize) * 32);
    w.write_h_u16(0x001d);
    w.write_c(u8::from(hide_buttons));
    w.write_d(manor_id);
    w.write_d(next_period);
    w.write_d(count);
    for c in crops.iter().take(i32::MAX as usize) {
        w.write_d(c.crop_id);
        w.write_d(c.can_purchase);
        w.write_d(c.start_purchase);
        w.write_d(c.price);
        w.write_c(c.reward_type);
        w.write_d(c.level);
        write_manor_reward_pair(&mut w, c.reward1_items, c.reward2_items);
    }
    w.finish(true)
}

/// Encodes `ExShowManorDefaultInfo` (`0xfe:0x001e`, `chcdb` with `dddd` + reward pairs).
pub fn encode_ex_show_manor_default_info(
    hide_buttons: bool,
    entries: &[ManorDefaultInfoEntry<'_>],
) -> Vec<u8> {
    let count = i32::try_from(entries.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(0xfe, 16 + entries.len().min(i32::MAX as usize) * 28);
    w.write_h_u16(0x001e);
    w.write_c(u8::from(hide_buttons));
    w.write_d(count);
    for e in entries.iter().take(i32::MAX as usize) {
        w.write_d(e.crop_id);
        w.write_d(e.level);
        w.write_d(e.seed_price);
        w.write_d(e.crop_price);
        write_manor_reward_pair(&mut w, e.reward1_items, e.reward2_items);
    }
    w.finish(true)
}

/// Encodes `ExShowProcureCropList` (`0xfe:0x0021`, `chddb` with `ddd` + reward pairs + `dddcd`).
pub fn encode_ex_show_procure_crop_list(
    manor_id: i32,
    entries: &[ProcureCropListEntry<'_>],
) -> Vec<u8> {
    let count = i32::try_from(entries.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(0xfe, 16 + entries.len().min(i32::MAX as usize) * 44);
    w.write_h_u16(0x0021);
    w.write_d(manor_id);
    w.write_d(count);
    for e in entries.iter().take(i32::MAX as usize) {
        w.write_d(e.object_id);
        w.write_d(e.item_id);
        w.write_d(e.level);
        write_manor_reward_pair(&mut w, e.reward1_items, e.reward2_items);
        w.write_d(e.manor_id);
        w.write_d(e.amount);
        w.write_d(e.price);
        w.write_c(e.reward_type);
        w.write_d(e.seed_id);
    }
    w.finish(true)
}

/// Encodes `ExShowProcureCropDetail` (`0xfe:0x0022`, `chddb` with `dddc` entries).
pub fn encode_ex_show_procure_crop_detail(
    crop_id: i32,
    details: &[ProcureCropDetailEntry],
) -> Vec<u8> {
    let count = i32::try_from(details.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(0xfe, 16 + details.len().min(i32::MAX as usize) * 13);
    w.write_h_u16(0x0022);
    w.write_d(crop_id);
    w.write_d(count);
    for d in details.iter().take(i32::MAX as usize) {
        w.write_d(d.manor_id);
        w.write_d(d.amount);
        w.write_d(d.price);
        w.write_c(d.reward_type);
    }
    w.finish(true)
}

/// Encodes `ExHeroList` (`0xfe:0x0023`, `chdb` with `SdSdSdd` entries).
pub fn encode_ex_hero_list(heroes: &[HeroListEntry<'_>]) -> Vec<u8> {
    let count = i32::try_from(heroes.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(0xfe, 16 + heroes.len().min(i32::MAX as usize) * 48);
    w.write_h_u16(0x0023);
    w.write_d(count);
    for h in heroes.iter().take(i32::MAX as usize) {
        w.write_s(h.name);
        w.write_d(h.class_id);
        w.write_s(h.clan_name);
        w.write_d(h.clan_crest_id);
        w.write_s(h.ally_name);
        w.write_d(h.ally_crest_id);
        w.write_d(h.count);
    }
    w.finish(true)
}

/// Encodes `ExServerPrimitive` (`0xfe:0x0024`, `chSddddddb`).
pub fn encode_ex_server_primitive(packet: &ServerPrimitivePacket<'_>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(
        0xfe,
        40 + packet.name.len() * 2 + packet.shapes.len() * 25,
    );
    w.write_h_u16(0x0024);
    w.write_s(packet.name);
    w.write_d(packet.origin_x);
    w.write_d(packet.origin_y);
    w.write_d(packet.origin_z);
    w.write_d(packet.color);
    w.write_d(packet.life_or_radius);
    w.write_d(packet.shapes.len() as i32);
    for shape in packet.shapes {
        match *shape {
            ServerPrimitiveShape::Point { x, y, z } => {
                w.write_c(1);
                w.write_d(x);
                w.write_d(y);
                w.write_d(z);
            }
            ServerPrimitiveShape::Line {
                x1,
                y1,
                z1,
                x2,
                y2,
                z2,
            } => {
                w.write_c(2);
                w.write_d(x1);
                w.write_d(y1);
                w.write_d(z1);
                w.write_d(x2);
                w.write_d(y2);
                w.write_d(z2);
            }
        }
    }
    w.finish(true)
}

/// Encodes `ExOpenMPCC` (`0xfe:0x0025`, `ch`).
pub fn encode_ex_open_mpcc() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 8);
    w.write_h_u16(0x0025);
    w.finish(true)
}

/// Encodes `ExCloseMPCC` (`0xfe:0x0026`, `ch`).
pub fn encode_ex_close_mpcc() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 8);
    w.write_h_u16(0x0026);
    w.finish(true)
}

/// Encodes `ExAskJoinMPCC` (`0xfe:0x0027`, `chS`).
pub fn encode_ex_ask_join_mpcc(requestor_name: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 12 + requestor_name.len() * 2);
    w.write_h_u16(0x0027);
    w.write_s(requestor_name);
    w.finish(true)
}

/// Encodes `ExPledgeCrest` when the requested emblem is missing (`0xfe:0x0028`, `chddd`).
pub fn encode_ex_pledge_crest_missing(pledge_id: i32, crest_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 20);
    w.write_h_u16(0x0028);
    w.write_d(pledge_id);
    w.write_d(crest_id);
    w.write_d(0);
    w.finish(true)
}

/// Encodes `ExPledgeCrest` with emblem payload bytes (`0xfe:0x0028`, `chdddb`).
pub fn encode_ex_pledge_crest(pledge_id: i32, crest_id: i32, emblem_bytes: &[u8]) -> Vec<u8> {
    let len = i32::try_from(emblem_bytes.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(0xfe, 24 + emblem_bytes.len().min(i32::MAX as usize));
    w.write_h_u16(0x0028);
    w.write_d(pledge_id);
    w.write_d(crest_id);
    w.write_d(len);
    w.write_b(&emblem_bytes[..emblem_bytes.len().min(i32::MAX as usize)]);
    w.finish(true)
}

/// Encodes `ExMailArrived` (`0xfe:0x002d`, `ch`).
pub fn encode_ex_mail_arrived() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 8);
    w.write_h_u16(0x002d);
    w.finish(true)
}

/// Encodes `ExEventMatchManage` (`0xfe:0x002f`, `chdccScScdb` with `ccdSdd` entries).
pub fn encode_ex_event_match_manage(manage: &EventMatchManage<'_>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(
        0xfe,
        40 + (manage.team1_name.len() + manage.team2_name.len()) * 2 + manage.members.len() * 32,
    );
    w.write_h_u16(0x002f);
    w.write_d(manage.match_id);
    w.write_c(manage.match_rule);
    w.write_c(manage.match_state);
    w.write_s(manage.team1_name);
    w.write_c(manage.team1_locked);
    w.write_s(manage.team2_name);
    w.write_c(manage.team2_locked);
    w.write_d(manage.members.len() as i32);
    for m in manage.members {
        w.write_c(m.team_index);
        w.write_c(m.is_leader);
        w.write_d(m.object_id);
        w.write_s(m.name);
        w.write_d(m.class_id);
        w.write_d(m.level);
    }
    w.finish(true)
}

/// Encodes `ExMultiPartyCommandChannelInfo` (`0xfe:0x0030`, `chSddb` with `Sd` entries).
pub fn encode_ex_multi_party_command_channel_info(
    leader_name: &str,
    total_members: i32,
    parties: &[CommandChannelPartyEntry<'_>],
) -> Vec<u8> {
    let count = i32::try_from(parties.len()).unwrap_or(i32::MAX);
    let mut w = PacketWriter::with_capacity(
        0xfe,
        24 + leader_name.len() * 2 + parties.len().min(i32::MAX as usize) * 24,
    );
    w.write_h_u16(0x0030);
    w.write_s(leader_name);
    w.write_d(total_members);
    w.write_d(count);
    for p in parties.iter().take(i32::MAX as usize) {
        w.write_s(p.leader_name);
        w.write_d(p.leader_object_id);
    }
    w.finish(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::PacketReader;

    fn read_ex_header(buf: &[u8]) -> (PacketReader<'_>, u16) {
        let mut r = PacketReader::new(buf);
        assert_eq!(r.opcode(), Some(0xfe));
        let sub = r.read_h().unwrap() as u16;
        (r, sub)
    }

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
    fn simple_empty_and_scalar_ex_packets() {
        let p = encode_ex_event_match_gm_test();
        let (mut r, sub) = read_ex_header(&p);
        assert_eq!(sub, 0x000d);
        assert_eof_checksum_padded(&mut r);

        let p = encode_ex_close_party_room();
        let (mut r, sub) = read_ex_header(&p);
        assert_eq!(sub, 0x000f);
        assert_eof_checksum_padded(&mut r);

        let p = encode_ex_show_quest_info();
        let (mut r, sub) = read_ex_header(&p);
        assert_eq!(sub, 0x0019);
        assert_eof_checksum_padded(&mut r);

        let p = encode_ex_show_quest_mark(105);
        let (mut r, sub) = read_ex_header(&p);
        assert_eq!(sub, 0x001a);
        assert_eq!(r.read_d().unwrap(), 105);
        assert_eof_checksum_padded(&mut r);

        let p = encode_ex_open_mpcc();
        let (mut r, sub) = read_ex_header(&p);
        assert_eq!(sub, 0x0025);
        assert_eof_checksum_padded(&mut r);

        let p = encode_ex_close_mpcc();
        let (mut r, sub) = read_ex_header(&p);
        assert_eq!(sub, 0x0026);
        assert_eof_checksum_padded(&mut r);

        let p = encode_ex_ask_join_mpcc("Leader");
        let (mut r, sub) = read_ex_header(&p);
        assert_eq!(sub, 0x0027);
        assert_eq!(r.read_s().unwrap(), "Leader");
        assert_eof_checksum_padded(&mut r);

        let p = encode_ex_mail_arrived();
        let (mut r, sub) = read_ex_header(&p);
        assert_eq!(sub, 0x002d);
        assert_eof_checksum_padded(&mut r);
    }

    #[test]
    fn ex_reg_max_and_event_match_fixed_packets() {
        let pkt = encode_ex_reg_max(1, 30, 3, 1.5);
        let (mut r, sub) = read_ex_header(&pkt);
        assert_eq!(sub, 0x0001);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 30);
        assert_eq!(r.read_d().unwrap(), 3);
        assert_eq!(r.read_f().unwrap(), 1.5);
        assert_eof_checksum_padded(&mut r);

        let off = encode_ex_event_match_observer_off(7);
        let (mut r, sub) = read_ex_header(&off);
        assert_eq!(sub, 0x0003);
        assert_eq!(r.read_d().unwrap(), 7);
        assert_eq!(r.read_c().unwrap(), 0);
        assert_eof_checksum_padded(&mut r);

        let on = encode_ex_event_match_observer_on(&EventMatchObserverOn {
            match_id: 7,
            match_rule: 2,
            team1_name: "Red",
            team2_name: "Blue",
            x: 100,
            y: -200,
            z: -3000,
        });
        let (mut r, sub) = read_ex_header(&on);
        assert_eq!(sub, 0x0003);
        assert_eq!(r.read_d().unwrap(), 7);
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_c().unwrap(), 2);
        assert_eq!(r.read_s().unwrap(), "Red");
        assert_eq!(r.read_s().unwrap(), "Blue");
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (100, -200, -3000)
        );
        assert_eof_checksum_padded(&mut r);

        let msg = encode_ex_event_match_message(3, "Start!");
        let (mut r, sub) = read_ex_header(&msg);
        assert_eq!(sub, 0x0004);
        assert_eq!(r.read_c().unwrap(), 3);
        assert_eq!(r.read_s().unwrap(), "Start!");
        assert_eof_checksum_padded(&mut r);

        let score = encode_ex_event_match_score(7, 5, 4);
        let (mut r, sub) = read_ex_header(&score);
        assert_eq!(sub, 0x0005);
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (7, 5, 4)
        );
        assert_eof_checksum_padded(&mut r);

        let create = encode_ex_event_match_create(42);
        let (mut r, sub) = read_ex_header(&create);
        assert_eq!(sub, 0x0007);
        assert_eq!(r.read_d().unwrap(), 42);
        assert_eof_checksum_padded(&mut r);

        let ui = encode_ex_event_match_user_info(&EventMatchUserInfo {
            object_id: 1001,
            name: "Fighter",
            cur_cp: 10,
            max_cp: 20,
            cur_hp: 30,
            max_hp: 40,
            cur_mp: 50,
            max_mp: 60,
            level: 75,
            class_id: 88,
        });
        let (mut r, sub) = read_ex_header(&ui);
        assert_eq!(sub, 0x0008);
        assert_eq!(r.read_d().unwrap(), 1001);
        assert_eq!(r.read_s().unwrap(), "Fighter");
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (10, 20, 30)
        );
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (40, 50, 60)
        );
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (75, 88));
        assert_eof_checksum_padded(&mut r);

        let info = encode_ex_event_match_info(&EventMatchInfo {
            match_id: 9,
            match_state: 1,
            x: 1,
            y: 2,
            z: 3,
            fence_width: 400,
            fence_height: 300,
        });
        let (mut r, sub) = read_ex_header(&info);
        assert_eq!(sub, 0x0009);
        assert_eq!(r.read_d().unwrap(), 9);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (1, 2, 3)
        );
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (400, 300));
        assert_eof_checksum_padded(&mut r);

        let fc = encode_ex_event_match_firecracker(12345);
        let (mut r, sub) = read_ex_header(&fc);
        assert_eq!(sub, 0x000b);
        assert_eq!(r.read_d().unwrap(), 12345);
        assert_eof_checksum_padded(&mut r);

        let unlocked = encode_ex_event_match_team_unlocked(9, 2);
        let (mut r, sub) = read_ex_header(&unlocked);
        assert_eq!(sub, 0x000c);
        assert_eq!(r.read_d().unwrap(), 9);
        assert_eq!(r.read_c().unwrap(), 2);
        assert_eof_checksum_padded(&mut r);
    }

    #[test]
    fn event_match_list_team_spelled_and_manage_roundtrip() {
        let list = encode_ex_event_match_list(&[EventMatchListEntry {
            match_id: 3,
            team1_name: "Alpha",
            team2_name: "Beta",
        }]);
        let (mut r, sub) = read_ex_header(&list);
        assert_eq!(sub, 0x0002);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 3);
        assert_eq!(r.read_s().unwrap(), "Alpha");
        assert_eq!(r.read_s().unwrap(), "Beta");
        assert_eof_checksum_padded(&mut r);

        let team = encode_ex_event_match_team_info(
            3,
            1,
            &[EventMatchTeamMember {
                object_id: 50,
                name: "P1",
                cur_cp: 1,
                max_cp: 2,
                cur_hp: 3,
                max_hp: 4,
                cur_mp: 5,
                max_mp: 6,
                level: 78,
                class_id: 92,
                sex: 0,
                race: 1,
            }],
        );
        let (mut r, sub) = read_ex_header(&team);
        assert_eq!(sub, 0x0006);
        assert_eq!(r.read_d().unwrap(), 3);
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 50);
        assert_eq!(r.read_s().unwrap(), "P1");
        for expected in [1, 2, 3, 4, 5, 6, 78, 92, 0, 1] {
            assert_eq!(r.read_d().unwrap(), expected);
        }
        assert_eof_checksum_padded(&mut r);

        let spelled = encode_ex_event_match_spelled_info(
            3,
            50,
            &[EventMatchSpellEffect {
                skill_id: 1204,
                level: 2,
                duration_sec: 1200,
            }],
        );
        let (mut r, sub) = read_ex_header(&spelled);
        assert_eq!(sub, 0x000a);
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (3, 50, 1)
        );
        assert_eq!(r.read_d().unwrap(), 1204);
        assert_eq!(r.read_h().unwrap(), 2);
        assert_eq!(r.read_d().unwrap(), 1200);
        assert_eof_checksum_padded(&mut r);

        let manage = encode_ex_event_match_manage(&EventMatchManage {
            match_id: 3,
            match_rule: 1,
            match_state: 2,
            team1_name: "T1",
            team1_locked: 1,
            team2_name: "T2",
            team2_locked: 0,
            members: &[EventMatchManageMember {
                team_index: 1,
                is_leader: 1,
                object_id: 50,
                name: "Cap",
                class_id: 88,
                level: 78,
            }],
        });
        let (mut r, sub) = read_ex_header(&manage);
        assert_eq!(sub, 0x002f);
        assert_eq!(r.read_d().unwrap(), 3);
        assert_eq!((r.read_c().unwrap(), r.read_c().unwrap()), (1, 2));
        assert_eq!(r.read_s().unwrap(), "T1");
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_s().unwrap(), "T2");
        assert_eq!(r.read_c().unwrap(), 0);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!((r.read_c().unwrap(), r.read_c().unwrap()), (1, 1));
        assert_eq!(r.read_d().unwrap(), 50);
        assert_eq!(r.read_s().unwrap(), "Cap");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (88, 78));
        assert_eof_checksum_padded(&mut r);
    }

    #[test]
    fn party_room_manor_hero_primitive_crest_and_mpcc_roundtrip() {
        let members = encode_ex_party_room_member(
            1,
            &[PartyRoomMemberEntry {
                object_id: 11,
                name: "M1",
                class_id: 15,
                level: 40,
                location: 2,
                member_role: 1,
            }],
        );
        let (mut r, sub) = read_ex_header(&members);
        assert_eq!(sub, 0x000e);
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (1, 1));
        assert_eq!(r.read_d().unwrap(), 11);
        assert_eq!(r.read_s().unwrap(), "M1");
        assert_eq!(
            (
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap()
            ),
            (15, 40, 2, 1)
        );
        assert_eof_checksum_padded(&mut r);

        let managed = encode_ex_manage_party_room_member(&ManagePartyRoomMember {
            update_type: 2,
            object_id: 11,
            name: "M1",
            class_id: 15,
            level: 41,
            location: 2,
            member_role: 0,
        });
        let (mut r, sub) = read_ex_header(&managed);
        assert_eq!(sub, 0x0010);
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (2, 11));
        assert_eq!(r.read_s().unwrap(), "M1");
        assert_eq!(
            (
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap()
            ),
            (15, 41, 2, 0)
        );
        assert_eof_checksum_padded(&mut r);

        let manor = encode_ex_show_manor_list(&[ManorListEntry {
            manor_id: 1,
            name: "gludio",
        }]);
        let (mut r, sub) = read_ex_header(&manor);
        assert_eq!(sub, 0x001b);
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (1, 1));
        assert_eq!(r.read_s().unwrap(), "gludio");
        assert_eof_checksum_padded(&mut r);

        let seed = encode_ex_show_seed_info(
            true,
            1,
            0,
            &[SeedInfoEntry {
                seed_id: 5000,
                can_produce: 10,
                start_produce: 20,
                price: 5,
                level: 10,
                reward1_items: &[1864],
                reward2_items: &[1865, 1866],
            }],
        );
        let (mut r, sub) = read_ex_header(&seed);
        assert_eq!(sub, 0x001c);
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (1, 0, 1)
        );
        assert_eq!(
            (
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap()
            ),
            (5000, 10, 20, 5, 10)
        );
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 1864);
        assert_eq!(r.read_c().unwrap(), 2);
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (1865, 1866));
        assert_eof_checksum_padded(&mut r);

        let crop = encode_ex_show_crop_info(
            false,
            1,
            1,
            &[CropInfoEntry {
                crop_id: 5068,
                can_purchase: 5,
                start_purchase: 6,
                price: 9,
                reward_type: 1,
                level: 12,
                reward1_items: &[],
                reward2_items: &[1872],
            }],
        );
        let (mut r, sub) = read_ex_header(&crop);
        assert_eq!(sub, 0x001d);
        assert_eq!(r.read_c().unwrap(), 0);
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (1, 1, 1)
        );
        assert_eq!(
            (
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap()
            ),
            (5068, 5, 6, 9)
        );
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 12);
        assert_eq!(r.read_c().unwrap(), 0);
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 1872);
        assert_eof_checksum_padded(&mut r);

        let def = encode_ex_show_manor_default_info(
            false,
            &[ManorDefaultInfoEntry {
                crop_id: 5068,
                level: 12,
                seed_price: 100,
                crop_price: 200,
                reward1_items: &[1864],
                reward2_items: &[],
            }],
        );
        let (mut r, sub) = read_ex_header(&def);
        assert_eq!(sub, 0x001e);
        assert_eq!(r.read_c().unwrap(), 0);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(
            (
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap()
            ),
            (5068, 12, 100, 200)
        );
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 1864);
        assert_eq!(r.read_c().unwrap(), 0);
        assert_eof_checksum_padded(&mut r);

        let proc_list = encode_ex_show_procure_crop_list(
            1,
            &[ProcureCropListEntry {
                object_id: 9001,
                item_id: 5068,
                level: 12,
                reward1_items: &[1864],
                reward2_items: &[1865],
                manor_id: 1,
                amount: 30,
                price: 400,
                reward_type: 2,
                seed_id: 5000,
            }],
        );
        let (mut r, sub) = read_ex_header(&proc_list);
        assert_eq!(sub, 0x0021);
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (1, 1));
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (9001, 5068, 12)
        );
        assert_eq!((r.read_c().unwrap(), r.read_d().unwrap()), (1, 1864));
        assert_eq!((r.read_c().unwrap(), r.read_d().unwrap()), (1, 1865));
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (1, 30, 400)
        );
        assert_eq!((r.read_c().unwrap(), r.read_d().unwrap()), (2, 5000));
        assert_eof_checksum_padded(&mut r);

        let detail = encode_ex_show_procure_crop_detail(
            5068,
            &[ProcureCropDetailEntry {
                manor_id: 1,
                amount: 50,
                price: 600,
                reward_type: 1,
            }],
        );
        let (mut r, sub) = read_ex_header(&detail);
        assert_eq!(sub, 0x0022);
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (5068, 1, 1)
        );
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (50, 600));
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eof_checksum_padded(&mut r);

        let heroes = encode_ex_hero_list(&[HeroListEntry {
            name: "HeroOne",
            class_id: 88,
            clan_name: "ClanA",
            clan_crest_id: 123,
            ally_name: "AllyA",
            ally_crest_id: 456,
            count: 2,
        }]);
        let (mut r, sub) = read_ex_header(&heroes);
        assert_eq!(sub, 0x0023);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_s().unwrap(), "HeroOne");
        assert_eq!(r.read_d().unwrap(), 88);
        assert_eq!(r.read_s().unwrap(), "ClanA");
        assert_eq!(r.read_d().unwrap(), 123);
        assert_eq!(r.read_s().unwrap(), "AllyA");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (456, 2));
        assert_eof_checksum_padded(&mut r);

        let prim = encode_ex_server_primitive(&ServerPrimitivePacket {
            name: "debug",
            origin_x: 1,
            origin_y: 2,
            origin_z: 3,
            color: 0xff00,
            life_or_radius: 32000,
            shapes: &[
                ServerPrimitiveShape::Point {
                    x: 10,
                    y: 20,
                    z: 30,
                },
                ServerPrimitiveShape::Line {
                    x1: 1,
                    y1: 2,
                    z1: 3,
                    x2: 4,
                    y2: 5,
                    z2: 6,
                },
            ],
        });
        let (mut r, sub) = read_ex_header(&prim);
        assert_eq!(sub, 0x0024);
        assert_eq!(r.read_s().unwrap(), "debug");
        assert_eq!(
            (
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap()
            ),
            (1, 2, 3, 0xff00, 32000, 2)
        );
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (10, 20, 30)
        );
        assert_eq!(r.read_c().unwrap(), 2);
        assert_eq!(
            (
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap(),
                r.read_d().unwrap()
            ),
            (1, 2, 3, 4, 5, 6)
        );
        assert_eof_checksum_padded(&mut r);

        let crest_missing = encode_ex_pledge_crest_missing(10, 20);
        let (mut r, sub) = read_ex_header(&crest_missing);
        assert_eq!(sub, 0x0028);
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (10, 20, 0)
        );
        assert_eof_checksum_padded(&mut r);

        let crest = encode_ex_pledge_crest(10, 20, &[1, 2, 3, 4]);
        let (mut r, sub) = read_ex_header(&crest);
        assert_eq!(sub, 0x0028);
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            (10, 20, 4)
        );
        assert_eq!(r.read_b(4).unwrap(), &[1, 2, 3, 4]);
        assert_eof_checksum_padded(&mut r);

        let mpcc = encode_ex_multi_party_command_channel_info(
            "CmdLead",
            14,
            &[CommandChannelPartyEntry {
                leader_name: "PartyA",
                leader_object_id: 99,
            }],
        );
        let (mut r, sub) = read_ex_header(&mpcc);
        assert_eq!(sub, 0x0030);
        assert_eq!(r.read_s().unwrap(), "CmdLead");
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap()), (14, 1));
        assert_eq!(r.read_s().unwrap(), "PartyA");
        assert_eq!(r.read_d().unwrap(), 99);
        assert_eof_checksum_padded(&mut r);
    }
}
